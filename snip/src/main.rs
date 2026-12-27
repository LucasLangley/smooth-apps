#![windows_subsystem = "windows"]
//! Smooth Snip: captura a tela, risca por cima, esconde, recorta, lê o texto e copia.
mod bar;
mod grab;
mod ocr;
mod over;
mod rec;

use smooth_base::tr;
use over::{Look, Picked};
use rec::{Film, Target, Want};
use smooth_base::ink::{Stroke, Tool};
use smooth_base::menu::{Item, Row};
use smooth_base::pic::Image;
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, pick, style};
use smooth_compose::{Align, Bitmap, Layer, Painter};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver};
use windows::core::*;
use windows::Win32::Foundation::RECT;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::Vector3;

const SHOOT: usize = MINE;
const FOOT: f32 = 68.0;
const COLORS: [u32; 6] = [0xef4444, 0xf5a524, 0x22c55e, 0x3b82f6, 0xffffff, 0x111318];
const SIZES: [f32; 3] = [3.0, 6.0, 12.0];
const TYPES: [(&str, &str); 3] = [("Imagem PNG", "*.png"), ("Foto JPEG", "*.jpg"), ("Bitmap", "*.bmp")];

#[derive(Clone, Copy, PartialEq, Debug)]
enum With {
    Ink(Tool),
    Hide,
    Crop,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    New,
    Wait,
    SetWait(u32),
    Open,
    Paste,
    Copy,
    Save,
    Text,
    Tool(With),
    Color(usize),
    Size(usize),
    Undo,
    Redo,
    Page,
    /// Gravar um vídeo, e o que entra nele.
    Film,
    Options,
    Computer,
    Mic,
    Fps,
    Watch,
    Reveal,
    CopyFilm,
    Throw,
    Thrown,
    Leave,
}
#[derive(Clone)]
enum Edit {
    Ink(Stroke),
    Hide(Rect, Rc<Bitmap>),
}
#[derive(Clone)]
struct State {
    img: Rc<Image>,
    show: Rc<Bitmap>,
    edits: Vec<Edit>,
}
struct Snip {
    now: Option<State>,
    undo: Vec<State>,
    redo: Vec<State>,
    with: With,
    color: usize,
    size: usize,
    wait: u32,
    /// O que está sendo feito com o botão apertado.
    live: Option<Stroke>,
    pic: Layer,
    ink: Layer,
    /// Onde a imagem aparece e a escala dela, sem a do monitor.
    at: (Rect, f32),
    read: Option<Receiver<std::result::Result<String, String>>>,
    /// A próxima escolha na tela é para um vídeo.
    filming: bool,
    computer: bool,
    mic: bool,
    fps: u32,
    film: Option<(Film, Option<Rc<Bitmap>>)>,
}
fn draw_edits(p: &Painter, all: &[Edit], at: (f32, f32), z: f32) {
    for e in all {
        match e {
            Edit::Ink(s) => s.draw(p, at, z),
            Edit::Hide(r, b) => p.image(b, rect(at.0 + r.x * z, at.1 + r.y * z, r.w * z, r.h * z), 0.0, 1.0),
        }
    }
}
fn stage(size: (f32, f32)) -> Rect {
    rect(PAD, BAR, size.0 - PAD * 2.0, (size.1 - BAR - FOOT).max(20.0))
}
fn layers(d: &Desk<Snip>) -> Result<(Layer, Layer)> {
    let (a, b) = (d.gfx.layer()?, d.gfx.layer()?);
    d.front.Children()?.InsertAtTop(&a.visual)?;
    d.front.Children()?.InsertAtTop(&b.visual)?;
    Ok((a, b))
}

impl Snip {
    /// A imagem com tudo o que foi posto em cima.
    fn whole(&self, d: &Desk<Self>) -> Option<Image> {
        let s = self.now.as_ref()?;
        if s.edits.is_empty() {
            return Some((*s.img).clone());
        }
        let px = d.gfx.offscreen(s.img.w, s.img.h, 1.0, |p| {
            p.image_fit(&s.show, p.area(), 1.0);
            draw_edits(p, &s.edits, (0.0, 0.0), 1.0);
        });
        Some(Image { w: s.img.w, h: s.img.h, px: px.ok()? })
    }
    fn step(&mut self) {
        if let Some(s) = &self.now {
            self.undo.push(s.clone());
            // Cada recorte guarda uma imagem inteira: o passado tem limite.
            if self.undo.len() > 60 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
    }
    fn set(&mut self, d: &mut Desk<Self>, img: Image) -> Result<()> {
        let show = img.bitmap();
        self.now = Some(State { img: Rc::new(img), show, edits: vec![] });
        self.live = None;
        self.place(d, true)
    }
    fn place(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        let v = stage(d.size);
        let (iw, ih) = self.now.as_ref().map_or((1.0, 1.0), |s| (s.img.w as f32, s.img.h as f32));
        let z = ((v.w - 2.0) / iw).min((v.h - 2.0) / ih).min(1.0 / d.k);
        let r = v.center(iw * z, ih * z);
        let r = rect((r.x * d.k).round() / d.k, (r.y * d.k).round() / d.k, r.w, r.h);
        let new = fresh || self.at != (r, z);
        self.at = (r, z);
        self.pic.visual.SetIsVisible(self.now.is_some())?;
        self.ink.visual.SetIsVisible(self.now.is_some())?;
        if let Some(s) = self.now.as_ref().filter(|_| new) {
            self.pic.paint(r.w, r.h, d.k, |p| p.image(&s.show, p.area(), 6.0, 1.0))?;
            for l in [&self.pic, &self.ink] {
                l.visual.SetOffset(Vector3 { X: (r.x * d.k).round(), Y: (r.y * d.k).round(), Z: 0.0 })?;
            }
        }
        self.inked(d)
    }
    fn inked(&self, d: &Desk<Self>) -> Result<()> {
        let Some(s) = &self.now else { return Ok(()) };
        let (r, z) = self.at;
        let (dark, accent) = (Color::BLACK.alpha(0.5), d.theme.pal.accent);
        self.ink.paint(r.w, r.h, d.k, |p| {
            draw_edits(p, &s.edits, (0.0, 0.0), z);
            let Some(l) = &self.live else { return };
            if matches!(self.with, With::Ink(_)) {
                return l.draw(p, (0.0, 0.0), z);
            }
            let f = l.frame();
            let f = rect(f.x * z, f.y * z, f.w * z, f.h * z);
            if self.with == With::Crop {
                p.fill(rect(0.0, 0.0, r.w, f.y), 0.0, dark);
                p.fill(rect(0.0, f.bottom(), r.w, r.h - f.bottom()), 0.0, dark);
                p.fill(rect(0.0, f.y, f.x, f.h), 0.0, dark);
                p.fill(rect(f.right(), f.y, r.w - f.right(), f.h), 0.0, dark);
            } else {
                p.fill(f, 2.0, dark);
            }
            p.stroke(f, 2.0, 1.5, accent);
        })
    }
    fn shoot(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let shot = if cfg!(debug_assertions) { fake(d) } else { grab::screen() };
        win::unseen(d.hwnd, false);
        let shot = match shot {
            Ok(s) => s,
            Err(e) => {
                win::show(d.hwnd);
                d.say(tr!("O Windows não deixou ler a tela: {}", e.message()));
                return Ok(());
            }
        };
        let gfx = d.gfx.clone();
        let look = Look { pal: d.theme.pal, motion: d.theme.motion, k: d.k };
        if self.filming {
            return self.record(d, shot, look);
        }
        d.modal(
            move |_| match over::pick(&gfx, &shot, look, over::How::Shot) {
                Some(Picked::Area(r) | Picked::Window(r, _)) => (shot.img.crop(r.left, r.top, r.right - r.left, r.bottom - r.top), None),
                Some(Picked::Color(c)) => (None, Some(c)),
                None => (None, None),
            },
            |app, d, (img, color)| {
                // Chamada só para capturar, e a pessoa desistiu: não sobra uma janela vazia.
                if std::mem::take(&mut d.late) && img.is_none() && color.is_none() {
                    let _ = unsafe { PostMessageW(Some(d.hwnd), WM_CLOSE, Default::default(), Default::default()) };
                    return Ok(());
                }
                win::show(d.hwnd);
                if let Some(c) = color {
                    let _ = ops::put_text(d.hwnd, &c);
                    d.say(tr!("Cor {} copiada", c));
                }
                if let Some(i) = img {
                    app.film = None;
                    app.undo.clear();
                    app.redo.clear();
                    let ok = i.copy(d.hwnd).is_ok();
                    d.say(if ok { tr!("Já está copiada; é só colar") } else { tr!("Capturada, mas outro programa segura a área de transferência") });
                    app.set(d, i)?;
                }
                app.label(d);
                Ok(())
            },
        );
        Ok(())
    }
    fn record(&mut self, d: &mut Desk<Self>, shot: grab::Shot, look: Look) -> Result<()> {
        let gfx = d.gfx.clone();
        let (computer, mic, fps) = (self.computer, self.mic, self.fps);
        d.modal(
            move |_| {
                let (r, w) = match over::pick(&gfx, &shot, look, over::How::Film) {
                    Some(Picked::Area(r)) => (r, None),
                    Some(Picked::Window(r, h)) => (r, Some(h)),
                    _ => return Ok(None),
                };
                let r = RECT { left: r.left + shot.x, top: r.top + shot.y, right: r.right + shot.x, bottom: r.bottom + shot.y };
                drop(shot);
                let (target, area) = aim(r, w);
                bar::run(&gfx, look, Want { target, fps, computer, mic, to: film_name() }, area, w.is_none())
            },
            |app, d, film| {
                app.filming = false;
                if std::mem::take(&mut d.late) && matches!(film, Ok(None)) {
                    let _ = unsafe { PostMessageW(Some(d.hwnd), WM_CLOSE, Default::default(), Default::default()) };
                    return Ok(());
                }
                win::show(d.hwnd);
                match film {
                    Err(e) => d.say(e),
                    Ok(None) => {}
                    Ok(Some(f)) => {
                        app.now = None;
                        app.undo.clear();
                        app.redo.clear();
                        d.say(f.note.clone().unwrap_or(tr!("Vídeo guardado").into()));
                        let still = f.still.as_ref().map(|i| i.bitmap());
                        app.film = Some((f, still));
                        app.place(d, true)?;
                    }
                }
                app.label(d);
                Ok(())
            },
        );
        Ok(())
    }
    fn label(&self, d: &mut Desk<Self>) {
        d.sub = match (&self.now, &self.film) {
            (Some(s), _) => format!("{} × {}", s.img.w, s.img.h),
            (_, Some((f, _))) => {
                let size = std::fs::metadata(&f.path).map_or(0, |m| m.len());
                let t = f.time.as_secs();
                format!("{:02}:{:02}   ·   {}", t / 60, t % 60, smooth_base::files::size(size))
            }
            _ => String::new(),
        };
        d.free = if self.now.is_some() { 378.0 } else if self.film.is_some() { 306.0 } else { 110.0 };
        d.paint();
    }
    /// O vídeo que acabou de ser gravado, e o que fazer com ele.
    fn draw_film(&self, p: &mut Painter, ui: &mut Ui<Act>, f: &Film, still: Option<&Rc<Bitmap>>) {
        let pal = ui.pal;
        let (w, h) = ui.size;
        let v = stage(ui.size);
        let v = rect(v.x, v.y, v.w, v.h - 26.0);
        if let Some(b) = still {
            let z = (v.w / b.w as f32).min(v.h / b.h as f32).min(1.0);
            let r = v.center((b.w as f32 * z).round(), (b.h as f32 * z).round());
            p.image(b, r, 12.0, 1.0);
            p.stroke(r, 12.0, 1.0, pal.line);
            ui.still(r, Act::Watch);
        }
        p.circle(v.cx(), v.cy(), 32.0, Color::BLACK.alpha(0.55));
        p.icon('\u{E768}', rect(v.cx() - 28.0, v.cy() - 30.0, 60.0, 60.0), 24.0, Color::WHITE);
        let name = f.path.file_name().unwrap_or_default().to_string_lossy();
        p.text(&name, rect(PAD, v.bottom() + 6.0, w - PAD * 2.0, 20.0), style(12.5, 500, pal.dim, Align::Center));
        let all = [(tr!("Assistir"), 116.0, Tone::Accent, Act::Watch), (tr!("Mostrar na pasta"), 148.0, Tone::Plain, Act::Reveal), (tr!("Copiar"), 92.0, Tone::Plain, Act::CopyFilm), (tr!("Apagar"), 92.0, Tone::Plain, Act::Throw)];
        let mut x = (w - all.iter().map(|b| b.1).sum::<f32>() - 24.0) / 2.0;
        for (t, bw, tone, a) in all {
            ui.button(p, rect(x, h - FOOT + 12.0, bw, 40.0), t, tone, a);
            x += bw + 8.0;
        }
    }
    fn load(&mut self, d: &mut Desk<Self>, all: Vec<PathBuf>) -> Result<()> {
        if let Some(p) = all.first() {
            match Image::load(p) {
                Ok(i) => {
                    self.step();
                    self.set(d, i)?;
                }
                Err(e) => d.say(e),
            }
            self.label(d);
        }
        Ok(())
    }
}
/// O que gravar: a janela, ou a parte do monitor onde está quase toda a área. Um vídeo não junta
/// dois monitores.
fn aim(r: RECT, window: Option<isize>) -> (Target, RECT) {
    #[cfg(debug_assertions)]
    {
        let _ = window;
        (Target::Window(rec::dummy()), r)
    }
    #[cfg(not(debug_assertions))]
    unsafe {
        use windows::Win32::Graphics::Gdi::*;
        if let Some(h) = window {
            return (Target::Window(h), r);
        }
        let m = MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut i);
        let a = i.rcMonitor;
        let c = RECT { left: r.left.max(a.left), top: r.top.max(a.top), right: r.right.min(a.right), bottom: r.bottom.min(a.bottom) };
        (Target::Area(m.0 as isize, RECT { left: c.left - a.left, top: c.top - a.top, right: c.right - a.left, bottom: c.bottom - a.top }), c)
    }
}
/// `Vídeos\Gravações de tela`, com a data e a hora.
fn film_name() -> PathBuf {
    use windows::Win32::UI::Shell::{FOLDERID_Videos, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    let dir = if cfg!(debug_assertions) {
        shell::folder(Snip::ABOUT.folder).unwrap_or_default().join("videos")
    } else {
        unsafe { SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None).ok().and_then(|p| p.to_string().ok()) }.map(PathBuf::from).unwrap_or_default().join(tr!("Gravações de tela"))
    };
    let t = unsafe { GetLocalTime() };
    ops::free(&dir, &tr!("Gravação {}-{}-{} {}-{}-{}", t.wYear, format_args!("{:02}", t.wMonth), format_args!("{:02}", t.wDay), format_args!("{:02}", t.wHour), format_args!("{:02}", t.wMinute), format_args!("{:02}", t.wSecond)), ".mp4")
}
/// Uma tela de mentira: os testes nunca olham a tela de quem está usando o computador.
fn fake(d: &Desk<Snip>) -> Result<grab::Shot> {
    let (w, h) = (1600u32, 900u32);
    let px = d.gfx.offscreen(w, h, 1.0, |p| {
        p.fill_gradient(p.area(), 0.0, &[(0.0, rgb(0x274060)), (1.0, rgb(0xb56576))], false);
        for (x, y, w, h, s) in [(120.0, 110.0, 760.0, 560.0, "Relatório de vendas"), (760.0, 260.0, 640.0, 480.0, "Lista de compras")] {
            p.fill(rect(x, y, w, h), 10.0, rgb(0xf6f7fb));
            p.fill(rect(x, y, w, 44.0), 10.0, rgb(0xdfe4f2));
            p.text(s, rect(x + 20.0, y, w, 44.0), style(18.0, 600, rgb(0x1b2233), Align::Left));
            for i in 0..6 {
                p.text(&format!("Linha {} do texto de teste, com 1{i} itens", i + 1), rect(x + 20.0, y + 70.0 + i as f32 * 40.0, w - 40.0, 30.0), style(17.0, 400, rgb(0x3a4256), Align::Left));
            }
        }
    })?;
    let r = |x: i32, y: i32, w: i32, h: i32| RECT { left: x, top: y, right: x + w, bottom: y + h };
    Ok(grab::Shot { x: -6000, y: -5000, img: Image { w, h, px }, windows: vec![(r(760, 260, 640, 480), 1), (r(120, 110, 760, 560), 2)], screens: vec![r(0, 0, 1600, 900)] })
}

impl Program for Snip {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothSnip", name: "Captura de tela", folder: "Smooth Snip", icon: '\u{E7A8}', size: (900.0, 640.0), min: (730.0, 420.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let n = |k: &str| d.saved(k).and_then(|v| v.parse::<usize>().ok());
        let (pic, ink) = layers(d)?;
        let mut s = Snip {
            now: None,
            undo: vec![],
            redo: vec![],
            with: With::Ink(Tool::Pen),
            color: n("cor").filter(|c| *c < COLORS.len()).unwrap_or(0),
            size: n("espessura").filter(|c| *c < SIZES.len()).unwrap_or(1),
            wait: n("espera").unwrap_or(0).min(10) as u32,
            live: None,
            pic,
            ink,
            at: (rect(0.0, 0.0, 0.0, 0.0), 1.0),
            read: None,
            filming: false,
            computer: d.saved("som") != Some("0"),
            mic: d.saved("microfone") == Some("1"),
            fps: if d.saved("quadros") == Some("30") { 30 } else { 60 },
            film: None,
        };
        win::accept(d.hwnd);
        let arg = std::env::args_os().nth(1);
        match arg {
            Some(a) if a == "--agora" || a == "--gravar" => {
                s.filming = a == "--gravar";
                d.late = true;
                d.timer(SHOOT, 60);
            }
            Some(a) => s.load(d, vec![a.into()])?,
            None => {}
        }
        Ok(s)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("cor", self.color.to_string()), ("espessura", self.size.to_string()), ("espera", self.wait.to_string()), ("som", (self.computer as u8).to_string()), ("microfone", (self.mic as u8).to_string()), ("quadros", self.fps.to_string())]
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            (self.pic, self.ink) = layers(d)?;
        }
        self.place(d, fresh)
    }

    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (w, h) = ui.size;
        let some = self.now.is_some();
        let mut x = ui.bar.right() - 34.0;
        if some {
            for (g, tip, a) in [('\u{E74E}', tr!("Salvar (Ctrl+S)"), Act::Save), ('\u{E8C8}', tr!("Copiar (Ctrl+C)"), Act::Copy), ('\u{E8D2}', tr!("Copiar o texto da imagem (Ctrl+T)"), Act::Text)] {
                ui.icon(p, rect(x, 11.0, 34.0, 34.0), g, false, tip, a);
                x -= 36.0;
            }
        }
        ui.icon(p, rect(x, 11.0, 34.0, 34.0), '\u{E8E5}', false, tr!("Abrir uma imagem (Ctrl+O)"), Act::Open);
        x -= 36.0;
        ui.icon(p, rect(x, 11.0, 34.0, 34.0), '\u{E916}', self.wait > 0, tr!("Esperar antes de capturar"), Act::Wait);
        x -= 36.0;
        ui.icon(p, rect(x, 11.0, 34.0, 34.0), '\u{E713}', false, tr!("Opções do vídeo"), Act::Options);
        x -= 36.0;
        if some || self.film.is_some() {
            let bw = 116.0;
            x -= 36.0;
            ui.icon(p, rect(x + 36.0, 11.0, 34.0, 34.0), '\u{E714}', false, tr!("Gravar vídeo (Ctrl+G)"), Act::Film);
            ui.button(p, rect(x - bw + 30.0, 11.0, bw, 34.0), tr!("Nova captura"), Tone::Accent, Act::New);
        }
        let v = stage(ui.size);
        if let Some((f, still)) = self.film.as_ref().filter(|_| !some) {
            return self.draw_film(p, ui, f, still.as_ref());
        }
        if !some {
            let y = v.cy() - 90.0;
            p.icon('\u{E7A8}', rect(0.0, y, w, 60.0), 42.0, pal.faint);
            ui.button(p, rect(w / 2.0 - 166.0, y + 84.0, 160.0, 44.0), tr!("Nova captura"), Tone::Accent, Act::New);
            ui.button(p, rect(w / 2.0 + 6.0, y + 84.0, 160.0, 44.0), tr!("Gravar vídeo"), Tone::Plain, Act::Film);
            p.text(tr!("Arraste uma área, clique numa janela ou pegue a tela inteira"), rect(PAD, y + 140.0, w - PAD * 2.0, 22.0), style(13.0, 450, pal.dim, Align::Center));
            p.text(tr!("Também dá para colar (Ctrl+V) ou soltar uma imagem aqui"), rect(PAD, y + 162.0, w - PAD * 2.0, 22.0), style(13.0, 450, pal.dim, Align::Center));
            return;
        }
        let (r, _) = self.at;
        p.stroke(r.inset(-1.0, -1.0), 7.0, 1.0, pal.line);
        ui.drag(r, Act::Page);

        // A barra de baixo: ferramentas, cores, espessura e desfazer.
        let all = 8.0 * 36.0 + 18.0 + COLORS.len() as f32 * 28.0 + 18.0 + 3.0 * 30.0 + 18.0 + 72.0 + 16.0;
        let b = rect((w - all) / 2.0, h - FOOT + 10.0, all, 48.0);
        p.fill(b, 16.0, pal.card);
        p.stroke(b, 16.0, 1.0, pal.line);
        let mut x = b.x + 8.0;
        let y = b.y + 7.0;
        for (g, tip, t) in [
            ('\u{E76D}', tr!("Caneta"), With::Ink(Tool::Pen)),
            ('\u{E7E6}', tr!("Marca-texto"), With::Ink(Tool::Marker)),
            ('\0', tr!("Seta"), With::Ink(Tool::Arrow)),
            ('\u{F16B}', tr!("Linha"), With::Ink(Tool::Line)),
            ('\0', tr!("Retângulo"), With::Ink(Tool::Box)),
            ('\0', tr!("Círculo"), With::Ink(Tool::Oval)),
            ('\u{E8B9}', tr!("Esconder em quadradinhos"), With::Hide),
            ('\u{E7A8}', tr!("Recortar"), With::Crop),
        ] {
            let r = rect(x, y, 34.0, 34.0);
            let on = self.with == t;
            let c = if on { pal.accent } else { pal.text };
            // Estes o Windows não tem com um traço que combine.
            let icon = match t {
                With::Ink(Tool::Arrow) => {
                    p.line(&[(r.x + 11.0, r.y + 23.0), (r.x + 23.0, r.y + 11.0)], 1.5, c);
                    p.line(&[(r.x + 15.0, r.y + 11.0), (r.x + 23.0, r.y + 11.0), (r.x + 23.0, r.y + 19.0)], 1.5, c);
                    ' '
                }
                With::Ink(Tool::Line) => {
                    p.line(&[(r.x + 11.0, r.y + 23.0), (r.x + 23.0, r.y + 11.0)], 1.5, c);
                    ' '
                }
                With::Ink(Tool::Box) => {
                    p.stroke(r.center(14.0, 13.0), 3.0, 1.4, c);
                    ' '
                }
                With::Ink(Tool::Oval) => {
                    p.oval(r.center(14.0, 14.0), 1.4, c);
                    ' '
                }
                With::Hide => {
                    for i in 0..9 {
                        let q = rect(r.x + 10.0 + (i % 3) as f32 * 5.0, r.y + 10.0 + (i / 3) as f32 * 5.0, 4.2, 4.2);
                        p.fill(q, 1.0, if i % 2 == 0 { c } else { c.alpha(0.35) });
                    }
                    ' '
                }
                _ => g,
            };
            ui.icon(p, r, icon, on, tip, Act::Tool(t));
            x += 36.0;
        }
        let line = |p: &Painter, x: f32| p.fill(rect(x + 8.0, b.y + 13.0, 1.0, 22.0), 0.0, pal.line);
        line(p, x);
        x += 18.0;
        for (i, c) in COLORS.iter().enumerate() {
            let q = rect(x, y + 3.0, 28.0, 28.0);
            if i == self.color {
                p.oval(q.center(24.0, 24.0), 1.8, pal.accent);
            }
            p.circle(q.cx(), q.cy(), 8.0, rgb(*c));
            p.oval(q.center(16.0, 16.0), 1.0, pal.line);
            ui.round(q, 14.0, Act::Color(i));
            x += 28.0;
        }
        line(p, x);
        x += 18.0;
        for (i, s) in SIZES.iter().enumerate() {
            let q = rect(x, y + 2.0, 30.0, 30.0);
            p.circle(q.cx(), q.cy(), 1.6 + s * 0.42, if i == self.size { pal.accent } else { pal.dim });
            ui.round(q, 10.0, Act::Size(i));
            x += 30.0;
        }
        line(p, x);
        x += 18.0;
        for (g, tip, a, on) in [('\u{E7A7}', tr!("Desfazer (Ctrl+Z)"), Act::Undo, !self.undo.is_empty()), ('\u{E7A6}', tr!("Refazer (Ctrl+Y)"), Act::Redo, !self.redo.is_empty())] {
            let r = rect(x, y, 34.0, 34.0);
            if on { ui.icon(p, r, g, false, tip, a) } else { p.icon(g, r, 14.0, pal.faint) }
            x += 36.0;
        }
    }

    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::New | Act::Film => {
                if self.read.is_some() {
                    return Ok(());
                }
                self.filming = a == Act::Film;
                // Sai da frente e dá tempo de a tela se refazer sem a janela.
                win::unseen(d.hwnd, true);
                let _ = unsafe { ShowWindow(d.hwnd, SW_HIDE) };
                d.timer(SHOOT, 220 + self.wait * 1000);
                Ok(())
            }
            Act::Wait => {
                let v: Vec<_> = [(0, tr!("Capturar na hora")), (3, tr!("Esperar 3 segundos")), (5, tr!("Esperar 5 segundos")), (10, tr!("Esperar 10 segundos"))]
                    .into_iter()
                    .map(|(n, text)| Row::Item(Item { icon: if n == self.wait { '\u{E73E}' } else { ' ' }, text, keys: "", on: true, red: false, act: Act::SetWait(n) }))
                    .collect();
                d.menu(d.mouse.map_or((d.size.0 - 200.0, BAR), |m| (m.0 - 40.0, BAR - 4.0)), &v)
            }
            Act::SetWait(n) => {
                self.wait = n;
                Ok(())
            }
            Act::Open => {
                d.modal(|h| pick::open(h, &[(tr!("Imagens"), "*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.webp;*.tif;*.tiff;*.ico")]), |app, d, all| app.load(d, all));
                Ok(())
            }
            Act::Paste => {
                match Image::paste() {
                    Some(i) => {
                        self.step();
                        self.set(d, i)?;
                    }
                    None => d.say(tr!("Não há imagem copiada")),
                }
                self.label(d);
                Ok(())
            }
            Act::Copy => {
                if let Some(i) = self.whole(d) {
                    d.say(if i.copy(d.hwnd).is_ok() { tr!("Copiada") } else { tr!("Outro programa está usando a área de transferência") });
                }
                Ok(())
            }
            Act::Save => {
                let Some(i) = self.whole(d) else { return Ok(()) };
                let t = unsafe { GetLocalTime() };
                let name = tr!("Captura {}-{}-{} {}-{}-{}.png", t.wYear, format_args!("{:02}", t.wMonth), format_args!("{:02}", t.wDay), format_args!("{:02}", t.wHour), format_args!("{:02}", t.wMinute), format_args!("{:02}", t.wSecond));
                d.modal(move |h| pick::save(h, &TYPES, "png", &name), move |_, d, p| {
                    if let Some(p) = p {
                        d.say(match i.save(&p) {
                            Ok(()) => tr!("Salva").to_string(),
                            Err(e) => e,
                        });
                    }
                    Ok(())
                });
                Ok(())
            }
            Act::Text => {
                if self.read.is_some() {
                    return Ok(());
                }
                let Some(i) = self.whole(d) else { return Ok(()) };
                let (tx, rx) = channel();
                let bell = d.bell();
                std::thread::spawn(move || {
                    let _ = tx.send(ocr::read(&i));
                    bell();
                });
                self.read = Some(rx);
                d.say(tr!("Lendo o texto…"));
                Ok(())
            }
            Act::Tool(t) => {
                self.with = t;
                Ok(())
            }
            Act::Color(i) => {
                self.color = i;
                if !matches!(self.with, With::Ink(_)) {
                    self.with = With::Ink(Tool::Pen);
                }
                Ok(())
            }
            Act::Size(i) => {
                self.size = i;
                Ok(())
            }
            Act::Undo | Act::Redo => {
                let (from, to) = if a == Act::Undo { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
                if let Some(s) = from.pop() {
                    if let Some(n) = self.now.replace(s) {
                        to.push(n);
                    }
                    self.place(d, true)?;
                    self.label(d);
                }
                Ok(())
            }
            Act::Page => Ok(()),
            Act::Options => {
                let on = |b: bool| if b { '\u{E73E}' } else { ' ' };
                let v = [(tr!("Som do computador"), self.computer, Act::Computer), (tr!("Microfone"), self.mic, Act::Mic), (tr!("60 quadros por segundo"), self.fps == 60, Act::Fps)];
                let v: Vec<_> = v.into_iter().map(|(text, b, act)| Row::Item(Item { icon: on(b), text, keys: "", on: true, red: false, act })).collect();
                d.menu(d.mouse.map_or((d.size.0 - 200.0, BAR), |m| (m.0 - 40.0, BAR - 4.0)), &v)
            }
            Act::Computer | Act::Mic | Act::Fps => {
                match a {
                    Act::Computer => self.computer = !self.computer,
                    Act::Mic => self.mic = !self.mic,
                    _ => self.fps = 90 - self.fps,
                }
                d.store();
                Ok(())
            }
            Act::Watch | Act::Reveal | Act::CopyFilm | Act::Throw | Act::Thrown | Act::Leave => {
                let Some(path) = self.film.as_ref().map(|f| f.0.path.clone()) else { return Ok(()) };
                match a {
                    Act::Watch => ops::open_in("Play", &path),
                    Act::Reveal => ops::reveal(&path),
                    Act::CopyFilm => d.say(if ops::put(&[path], false).is_ok() { tr!("Copiado; é só colar numa pasta ou numa conversa") } else { tr!("Outro programa está usando a área de transferência") }),
                    Act::Throw => {
                        let r = vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::Thrown) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }];
                        return d.ask(tr!("Apagar este vídeo?"), tr!("Ele vai para a Lixeira."), r);
                    }
                    Act::Thrown => match ops::run(&ops::Op::Recycle(vec![path]), d.hwnd.0 as isize, true) {
                        Ok(true) => {
                            self.film = None;
                            d.say(tr!("Foi para a Lixeira"));
                        }
                        _ => d.say(tr!("Não consegui apagar; ele pode estar aberto em outro programa")),
                    },
                    _ => self.film = None,
                }
                self.label(d);
                Ok(())
            }
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, _a: Act, at: (f32, f32), end: bool) -> Result<()> {
        let (r, z) = self.at;
        let Some(s) = &self.now else { return Ok(()) };
        let q = ((at.0 - r.x) / z, (at.1 - r.y) / z);
        let q = if matches!(self.with, With::Ink(_)) { q } else { (q.0.clamp(0.0, s.img.w as f32), q.1.clamp(0.0, s.img.h as f32)) };
        match &mut self.live {
            None if end => return Ok(()),
            None => {
                let tool = if let With::Ink(t) = self.with { t } else { Tool::Box };
                // A espessura acompanha a tela, não a imagem: riscar uma foto grande não pode sumir.
                let wide = SIZES[self.size] * if tool == Tool::Marker { 3.4 } else { 1.0 } / z;
                self.live = Some(Stroke::new(tool, rgb(COLORS[self.color]), wide, false, q));
            }
            Some(l) => l.to(q, win::held(VK_SHIFT)),
        }
        if !end {
            return self.inked(d);
        }
        let Some(l) = self.live.take() else { return Ok(()) };
        if l.empty() {
            return self.inked(d);
        }
        let f = l.frame();
        let (x, y) = (f.x.round(), f.y.round());
        let (w, h) = ((f.right().round() - x) as i32, (f.bottom().round() - y) as i32);
        match self.with {
            With::Ink(_) => {
                self.step();
                if let Some(s) = &mut self.now {
                    s.edits.push(Edit::Ink(l));
                }
                self.inked(d)?;
            }
            With::Hide => {
                let side = (14.0 / z).max(8.0) as u32;
                if let Some(b) = self.whole(d).and_then(|i| i.crop(x as i32, y as i32, w, h)) {
                    self.step();
                    let r = rect(x, y, b.w as f32, b.h as f32);
                    if let Some(s) = &mut self.now {
                        s.edits.push(Edit::Hide(r, b.blocks(side).bitmap()));
                    }
                }
                self.inked(d)?;
            }
            With::Crop => {
                if let Some(i) = self.whole(d).and_then(|i| i.crop(x as i32, y as i32, w, h)) {
                    self.step();
                    self.set(d, i)?;
                    self.label(d);
                }
            }
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Timer(SHOOT) => {
                d.stop(SHOOT);
                self.shoot(d)
            }
            Ev::Drop => {
                let all = win::dropped();
                self.load(d, all)
            }
            Ev::Wake => {
                if let Some(r) = self.read.as_ref().and_then(|r| r.try_recv().ok()) {
                    self.read = None;
                    match r {
                        Ok(s) if s.trim().is_empty() => d.say(tr!("Não achei texto nesta imagem")),
                        Ok(s) => {
                            let n = s.split_whitespace().count();
                            let ok = ops::put_text(d.hwnd, &s.replace('\n', "\r\n")).is_ok();
                            d.say(if ok { tr!("Texto copiado: {} {}", n, if n == 1 { tr!("palavra") } else { tr!("palavras") }) } else { tr!("Outro programa está usando a área de transferência").into() });
                        }
                        Err(e) => d.say(e),
                    }
                }
                Ok(())
            }
            Ev::Key(c) => {
                let ctrl = win::held(VK_CONTROL);
                let some = self.now.is_some();
                let a = match VIRTUAL_KEY(c) {
                    VK_N if ctrl => Act::New,
                    VK_G if ctrl => Act::Film,
                    VK_RETURN | VK_SPACE if self.film.is_some() && !some => Act::Watch,
                    VK_C if ctrl && self.film.is_some() && !some => Act::CopyFilm,
                    VK_DELETE if self.film.is_some() && !some => Act::Throw,
                    VK_ESCAPE if self.film.is_some() && !some => Act::Leave,
                    VK_RETURN | VK_SPACE if !some => Act::New,
                    VK_O if ctrl => Act::Open,
                    VK_V if ctrl => Act::Paste,
                    VK_C if ctrl && some => Act::Copy,
                    VK_S if ctrl && some => Act::Save,
                    VK_T if ctrl && some => Act::Text,
                    VK_Z if ctrl && win::held(VK_SHIFT) => Act::Redo,
                    VK_Z if ctrl => Act::Undo,
                    VK_Y if ctrl => Act::Redo,
                    VK_ESCAPE if self.live.is_some() => {
                        self.live = None;
                        return self.inked(d);
                    }
                    _ => return Ok(()),
                };
                d.paint();
                self.act(d, a)
            }
            _ => Ok(()),
        }
    }
}

fn main() {
    shell::run::<Snip>();
}
