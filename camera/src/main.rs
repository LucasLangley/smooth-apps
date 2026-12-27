#![windows_subsystem = "windows"]
//! Smooth Camera: tira fotos e grava vídeos com a câmera. A luz dela só fica acesa com a janela à vista.
mod eye;
mod real;
mod reel;
mod set;
mod sums;

use eye::{Fault, Knobs, PRETEND};
use reel::{Reel, Want};
use set::{Ask, Set, Tell};
use smooth_base::menu::{Item, Row};
use smooth_base::ops::{self, Op};
use smooth_base::pic::{Format, Image};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{lang, style, tr};
use smooth_compose::glass::{fade, go, put, scale, ui_color};
use smooth_compose::play::fly;
use smooth_compose::{Align, Bitmap, Layer, Painter, TextStyle};
use smooth_shapes::color::{rgb, Color, Palette};
use smooth_shapes::{rect, Rect};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use sums::Mode;
use windows::core::*;
use windows::Win32::Graphics::Dxgi::IDXGISwapChain1;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::WinRT::Composition::ICompositorInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{FOLDERID_Pictures, FOLDERID_Videos, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

const TICK: usize = MINE;
/// Um aparelho entrou ou saiu; o Windows avisa várias vezes seguidas.
const AGAIN: usize = MINE + 1;
/// A faixa dos botões, embaixo.
const FOOT: f32 = 96.0;
/// O desenho do disparo, com folga para crescer.
const KEY: f32 = 84.0;
const RING: f32 = 32.0;
const NUMBER: f32 = 190.0;
const WAITS: [u32; 4] = [0, 3, 5, 10];
const DRAFT: &str = "gravando.mp4.parte";
const RED: Color = rgb(0xe5484d);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Shoot,
    Film(bool),
    Pause,
    Cams,
    Cam(usize),
    Sizes,
    Size(usize),
    Mirror,
    Grid,
    Wait,
    Sound,
    Twin,
    More,
    Folder(bool),
    Tune,
    Knob(usize),
    /// O painel dos ajustes segura o clique.
    Panel,
    Plain,
    Near(bool),
    Whole,
    Last,
    LastMenu,
    Reveal,
    Copy,
    Trash,
    Trashed,
    Retry,
    Privacy,
}
#[derive(Clone, Debug, PartialEq)]
enum State {
    Waking,
    Live,
    Bad(Fault),
    /// A janela não está à vista, e a câmera está desligada.
    Asleep,
}
struct Take {
    path: PathBuf,
    film: bool,
    pic: Rc<Bitmap>,
}
struct Saved {
    path: PathBuf,
    film: bool,
    small: Image,
    secs: f64,
    note: Option<String>,
}
enum News {
    Set(u32, Tell),
    Saved(std::result::Result<Saved, String>, bool),
    /// A gravação parou sozinha.
    Over,
}
/// O que o compositor move sozinho.
struct Stage {
    pane: ContainerVisual,
    clip: RectangleClip,
    flip: ContainerVisual,
    video: SpriteVisual,
    flash: SpriteVisual,
    number: Layer,
    key: Layer,
}
/// Do que depende o desenho do disparo.
type Look = (bool, bool, bool, bool);

struct Camera {
    stage: Stage,
    look: Option<Look>,
    swap: Option<IDXGISwapChain1>,
    set: Option<Set>,
    old: Option<JoinHandle<()>>,
    /// Qual abertura da câmera vale; os avisos das outras são velhos.
    turn: u32,
    state: State,
    cams: Vec<(String, String)>,
    cam: String,
    modes: Vec<Mode>,
    at: usize,
    size: Option<(u32, u32)>,
    shape: (u32, u32),
    knobs: Knobs,
    /// Os ajustes estão abertos, e em qual o teclado mexe.
    tune: Option<usize>,
    film: bool,
    mirror: bool,
    /// Salvar espelhado também.
    twin: bool,
    grid: bool,
    wait: usize,
    sound: bool,
    zoom: f32,
    count: Option<Instant>,
    said: u32,
    /// A foto pedida, com o zoom daquela hora.
    shooting: Option<f32>,
    reel: Option<Reel>,
    paused: bool,
    saving: bool,
    second: u64,
    takes: Vec<Take>,
    jobs: Vec<JoinHandle<()>>,
    flights: Vec<(ContainerVisual, Instant)>,
    hover: bool,
    /// A tecla do disparo ainda está apertada: a repetição dela não conta.
    down: bool,
    rest: Option<Instant>,
    tx: Sender<News>,
    rx: Receiver<News>,
}

fn stage(d: &Desk<Camera>) -> Result<Stage> {
    let c = &d.gfx.compositor;
    let s = Stage {
        pane: c.CreateContainerVisual()?,
        clip: c.CreateRectangleClip()?,
        flip: c.CreateContainerVisual()?,
        video: c.CreateSpriteVisual()?,
        flash: c.CreateSpriteVisual()?,
        number: d.gfx.layer()?,
        key: d.gfx.layer()?,
    };
    s.pane.SetClip(&s.clip)?;
    s.pane.Children()?.InsertAtTop(&s.flip)?;
    s.flip.Children()?.InsertAtTop(&s.video)?;
    s.flash.SetBrush(&c.CreateColorBrushWithColor(ui_color(Color::WHITE))?)?;
    s.flash.SetOpacity(0.0)?;
    s.pane.Children()?.InsertAtTop(&s.flash)?;
    s.pane.SetOpacity(0.0)?;
    s.number.visual.SetOpacity(0.0)?;
    d.back.Children()?.InsertAtTop(&s.pane)?;
    d.front.Children()?.InsertAtTop(&s.number.visual)?;
    d.front.Children()?.InsertAtTop(&s.key.visual)?;
    Ok(s)
}
/// Onde as fotos ou os vídeos ficam.
fn home(film: bool) -> PathBuf {
    if PRETEND {
        return shell::folder(Camera::ABOUT.folder).unwrap_or_default().join(if film { "videos" } else { "fotos" });
    }
    let id = if film { &FOLDERID_Videos } else { &FOLDERID_Pictures };
    unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok().and_then(|p| p.to_string().ok()) }.map(PathBuf::from).unwrap_or_default().join(tr!("Câmera"))
}
fn now() -> String {
    let t = unsafe { GetLocalTime() };
    sums::stamp(t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}
fn small(i: &Image) -> Image {
    let h = 180;
    i.resize((i.w * h / i.h.max(1)).max(1), h).unwrap_or_else(|_| Image::new(1, 1, [0, 0, 0, 255]))
}
/// Grava sem nunca escrever por cima, e sem deixar um arquivo pela metade.
fn store(b: &[u8], dir: &Path, stem: &str) -> std::result::Result<PathBuf, String> {
    let sad = |e: std::io::Error| tr!("Não consegui guardar a foto: {}", e);
    std::fs::create_dir_all(dir).map_err(sad)?;
    loop {
        let to = ops::free(dir, stem, ".jpg");
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&to) {
            Ok(mut f) => {
                if let Err(e) = f.write_all(b).and_then(|_| f.sync_all()) {
                    drop(f);
                    let _ = std::fs::remove_file(&to);
                    return Err(sad(e));
                }
                return Ok(to);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(sad(e)),
        }
    }
}
fn keep_photo(i: &Image, zoom: f32, mirror: bool, dir: &Path, stem: &str) -> std::result::Result<Saved, String> {
    let sad = |e: Error| tr!("Não consegui guardar a foto: {}", e.message());
    let i = sums::develop(i, zoom, mirror, None).map_err(sad)?;
    let path = store(&i.encode(Format::Jpeg).map_err(sad)?, dir, stem)?;
    Ok(Saved { path, film: false, small: small(&i), secs: 0.0, note: None })
}
/// Um texto que o menu guarda até o programa fechar; são poucos.
fn forever(s: String) -> &'static str {
    s.leak()
}
fn item(icon: char, text: &'static str, keys: &'static str, act: Act) -> Row<Act> {
    Row::Item(Item { icon, text, keys, on: true, red: false, act })
}
fn tick(on: bool) -> char {
    if on { '\u{E73E}' } else { ' ' }
}
/// O que dizer de cada problema: desenho, título, explicação.
fn words(f: &Fault) -> (char, &'static str, &str) {
    match f {
        Fault::Missing => ('\u{E722}', tr!("Nenhuma câmera ligada"), tr!("Ligue uma câmera no computador. Ela aparece aqui sozinha.")),
        Fault::Busy => ('\u{E722}', tr!("A câmera está em uso"), tr!("Outro programa está com ela. Feche esse programa e tente de novo.")),
        Fault::Blocked => ('\u{E72E}', tr!("O Windows está bloqueando a câmera"), tr!("Nas configurações de privacidade, ligue o acesso à câmera e também o dos aplicativos da área de trabalho.")),
        Fault::Gone => ('\u{E722}', tr!("A câmera foi desconectada"), tr!("Ligue a câmera de novo. A imagem volta sozinha.")),
        Fault::Quiet => ('\u{E722}', tr!("A câmera parou de mandar imagem"), tr!("Tente de novo. Se não voltar, desligue a câmera do computador e ligue outra vez.")),
        Fault::Other(s) => ('\u{E783}', tr!("Não consegui abrir a câmera"), s),
    }
}

// ---- lugares -------------------------------------------------------------------------------

fn area((w, h): (f32, f32)) -> Rect {
    rect(PAD, BAR, w - PAD * 2.0, (h - BAR - FOOT).max(10.0))
}
/// A imagem inteira, com a forma dela, no meio do espaço.
fn frame(size: (f32, f32), (w, h): (u32, u32)) -> Rect {
    let a = area(size);
    let z = (a.w / w.max(1) as f32).min(a.h / h.max(1) as f32);
    let r = a.center((w as f32 * z).round(), (h as f32 * z).round());
    rect(r.x.round(), r.y.round(), r.w, r.h)
}
fn key((w, h): (f32, f32)) -> Rect {
    rect(0.0, h - FOOT, w, FOOT).center(RING * 2.0, RING * 2.0)
}
fn thumb((_, h): (f32, f32)) -> Rect {
    rect(PAD, h - FOOT / 2.0 - 22.0, 58.0, 44.0)
}
fn panel((w, h): (f32, f32), n: usize) -> Rect {
    let t = 52.0 + n as f32 * 44.0;
    rect(w - PAD * 2.0 - 260.0, h - FOOT - 10.0 - t, 260.0, t)
}
fn slot(size: (f32, f32), n: usize, i: usize) -> Rect {
    let r = panel(size, n);
    rect(r.x + 100.0, r.y + 50.0 + i as f32 * 44.0, r.w - 122.0, 24.0)
}

impl Camera {
    fn live(&self) -> bool {
        self.state == State::Live
    }
    /// Quais ajustes esta câmera tem.
    fn tools(&self) -> Vec<usize> {
        (0..self.knobs.len()).filter(|i| self.knobs[*i].is_some()).collect()
    }
    fn name(&self) -> &str {
        self.cams.iter().find(|c| c.0 == self.cam).map_or("", |c| &c.1)
    }

    // ---- ligar e desligar ------------------------------------------------------------------

    fn open(&mut self, d: &Desk<Self>) {
        self.shut();
        self.turn += 1;
        let (turn, tx, bell) = (self.turn, self.tx.clone(), d.bell());
        self.set = Some(Set::start(self.cam.clone(), self.size, self.old.take(), move |t| {
            let _ = tx.send(News::Set(turn, t));
            bell();
        }));
        // Um problema fica na tela até a câmera responder, para não piscar.
        if !matches!(self.state, State::Bad(_)) {
            self.state = State::Waking;
        }
    }
    fn shut(&mut self) {
        if let Some(s) = self.set.take() {
            self.old = Some(s.leave());
        }
    }
    fn sleep(&mut self, d: &mut Desk<Self>) -> Result<()> {
        self.uncount(d)?;
        self.finish(d);
        self.shut();
        (self.state, self.tune) = (State::Asleep, None);
        self.dark(d)
    }
    /// A imagem some, e a memória dela volta.
    fn dark(&mut self, d: &mut Desk<Self>) -> Result<()> {
        self.swap = None;
        self.stage.video.SetBrush(None::<&CompositionBrush>)?;
        fade(&self.stage.pane, None, 0.0, Duration::ZERO, Duration::ZERO)?;
        self.title(d);
        Ok(())
    }
    /// Liga quando a janela aparece, desliga quando ela some.
    fn watch(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let seen = win::seen(d.hwnd);
        if !seen && self.state != State::Asleep {
            return self.sleep(d);
        }
        if seen && self.state == State::Asleep && self.rest.is_none_or(|t| t <= Instant::now()) {
            self.rest = None;
            self.open(d);
            self.title(d);
        }
        Ok(())
    }
    fn fail(&mut self, d: &mut Desk<Self>, f: Fault) -> Result<()> {
        self.uncount(d)?;
        self.shooting = None;
        self.finish(d);
        self.shut();
        // Tentou de novo sozinha e continua sem câmera: o que se sabe é que ela foi desligada.
        let f = if f == Fault::Missing && self.state == State::Bad(Fault::Gone) { Fault::Gone } else { f };
        (self.state, self.tune) = (State::Bad(f), None);
        self.dark(d)
    }
    fn title(&self, d: &mut Desk<Self>) {
        d.sub = match &self.state {
            State::Live if self.shape.0 > 0 => format!("{}  ·  {} × {}", self.name(), self.shape.0, self.shape.1),
            State::Waking => tr!("Abrindo a câmera…").into(),
            _ => String::new(),
        };
        d.free = if self.cams.len() > 1 { 122.0 } else { 80.0 };
        d.paint();
    }

    // ---- o que se move ---------------------------------------------------------------------

    /// Liga a cadeia de imagens da câmera à janela.
    fn hang(&self, d: &Desk<Self>) -> Result<()> {
        let Some(s) = &self.swap else { return Ok(()) };
        let c = &d.gfx.compositor;
        let b = unsafe { c.cast::<ICompositorInterop>()?.CreateCompositionSurfaceForSwapChain(s)? };
        let b = c.CreateSurfaceBrushWithSurface(&b)?;
        b.SetStretch(CompositionStretch::Fill)?;
        self.stage.video.SetBrush(&b)
    }
    fn place(&self, d: &Desk<Self>) -> Result<()> {
        let (s, k) = (&self.stage, d.k);
        let r = frame(d.size, self.shape).scale(k);
        let r = rect(r.x.round(), r.y.round(), r.w.round(), r.h.round());
        let (size, mid) = (Vector2 { X: r.w, Y: r.h }, Vector3 { X: r.w / 2.0, Y: r.h / 2.0, Z: 0.0 });
        s.pane.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0.0 })?;
        s.clip.SetRight(r.w)?;
        s.clip.SetBottom(r.h)?;
        let q = Vector2 { X: 16.0 * k, Y: 16.0 * k };
        s.clip.SetTopLeftRadius(q)?;
        s.clip.SetTopRightRadius(q)?;
        s.clip.SetBottomLeftRadius(q)?;
        s.clip.SetBottomRightRadius(q)?;
        for v in [s.pane.cast::<Visual>()?, s.flip.cast()?, s.video.cast()?, s.flash.cast()?] {
            v.SetSize(size)?;
            v.SetCenterPoint(mid)?;
        }
        for (l, n, at) in [(&s.key, KEY, key(d.size)), (&s.number, NUMBER, frame(d.size, self.shape))] {
            let v = &l.visual;
            let half = (n * k).ceil() / 2.0;
            v.SetCenterPoint(Vector3 { X: half, Y: half, Z: 0.0 })?;
            v.SetOffset(Vector3 { X: (at.cx() * k - half).round(), Y: (at.cy() * k - half).round(), Z: 0.0 })?;
        }
        Ok(())
    }
    fn turn_picture(&self, d: &Desk<Self>, slow: bool) -> Result<()> {
        let on = if slow { d.theme.motion.panel() } else { None };
        go(&self.stage.flip, h!("Scale.X"), None, if self.mirror { -1.0 } else { 1.0 }, on, Duration::ZERO)?;
        let on = if slow { d.theme.motion.follow() } else { None };
        scale(&self.stage.video, None, self.zoom, on, Duration::ZERO)
    }
    /// O botão do disparo muda com o modo.
    fn dress(&mut self, d: &Desk<Self>) -> Result<()> {
        let look = (self.film, self.reel.is_some(), self.count.is_some(), self.live() && !self.saving);
        if self.look == Some(look) {
            return Ok(());
        }
        let changed = self.look.replace(look).is_some();
        let pal = d.theme.pal;
        let (film, rolling, counting, ready) = look;
        self.stage.key.paint(KEY, KEY, d.k, |p| {
            let c = KEY / 2.0;
            let core = if !ready { pal.track } else if film { RED } else { pal.accent };
            p.oval(rect(c - RING, c - RING, RING * 2.0, RING * 2.0).inset(1.5, 1.5), 3.0, if ready { pal.text } else { pal.faint });
            if rolling {
                p.fill(p.area().center(24.0, 24.0), 6.0, RED);
            } else {
                p.circle(c, c, RING - 7.0, core);
            }
            if counting {
                p.icon('\u{E711}', p.area(), 17.0, if film { Color::WHITE } else { pal.on_accent });
            }
        })?;
        if changed {
            scale(&self.stage.key.visual, Some(0.9), 1.0, d.theme.motion.bounce(), Duration::ZERO)?;
        }
        Ok(())
    }
    fn number(&mut self, d: &Desk<Self>, n: u32) -> Result<()> {
        self.said = n;
        let l = &self.stage.number;
        l.paint(NUMBER, NUMBER, d.k, |p| {
            let c = NUMBER / 2.0;
            p.circle(c, c, 84.0, Color::BLACK.alpha(0.42));
            p.text(&n.to_string(), p.area().offset(0.0, -6.0), style(104.0, 700, Color::WHITE, Align::Center));
        })?;
        fade(&l.visual, Some(0.2), 1.0, d.theme.motion.content_in(), Duration::ZERO)?;
        scale(&l.visual, Some(1.3), 1.0, d.theme.motion.bounce(), Duration::ZERO)
    }
    fn uncount(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if self.count.take().is_some() {
            fade(&self.stage.number.visual, None, 0.0, d.theme.motion.content_out(), Duration::ZERO)?;
            d.paint();
        }
        Ok(())
    }

    // ---- disparar --------------------------------------------------------------------------

    fn shoot(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if self.reel.is_some() {
            self.finish(d);
            return Ok(());
        }
        if self.count.is_some() {
            return self.uncount(d);
        }
        if !self.live() || self.saving || self.shooting.is_some() {
            return Ok(());
        }
        self.tune = None;
        let n = WAITS[self.wait];
        if n == 0 {
            return self.fire(d);
        }
        self.count = Some(Instant::now());
        self.number(d, n)
    }
    fn fire(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if self.film {
            return self.roll(d);
        }
        let Some(s) = &self.set else { return Ok(()) };
        s.ask(Ask::Photo);
        self.shooting = Some(self.zoom);
        // Sem animações no Windows, também não há clarão.
        if let Some(m) = d.theme.motion.retreat() {
            go(&self.stage.flash, h!("Opacity"), Some(0.92), 0.0, Some(m), Duration::ZERO)?;
            scale(&self.stage.pane, Some(0.985), 1.0, d.theme.motion.bounce(), Duration::ZERO)?;
        }
        Ok(())
    }
    fn roll(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let Some(s) = &self.set else { return Ok(()) };
        let fps = self.modes.get(self.at).map_or(30.0, |m| m.fps).round().clamp(5.0, 60.0) as u32;
        let (tx, bell) = (self.tx.clone(), d.bell());
        let want = Want { to: home(true).join(DRAFT), size: sums::even(self.shape.0, self.shape.1), fps, sound: self.sound };
        let r = Reel::start(want, self.zoom, self.mirror && self.twin, move || {
            let _ = tx.send(News::Over);
            bell();
        });
        s.ask(Ask::Feed(Some(r.feed())));
        (self.reel, self.paused, self.second) = (Some(r), false, 0);
        awake(true);
        Ok(())
    }
    /// Termina o vídeo, se houver um. O arquivo se fecha em outra thread.
    fn finish(&mut self, d: &mut Desk<Self>) {
        let Some(r) = self.reel.take() else { return };
        if let Some(s) = &self.set {
            s.ask(Ask::Feed(None));
        }
        self.saving = true;
        awake(false);
        let (tx, bell, stem) = (self.tx.clone(), d.bell(), tr!("Vídeo {}", now()));
        self.jobs.push(std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let dir = home(true);
            let made = r.end().and_then(|f| {
                let path = reel::name(&dir.join(DRAFT), &dir, &stem)?;
                Ok(Saved { path, film: true, small: small(&f.still), secs: f.secs, note: f.note })
            });
            let _ = tx.send(News::Saved(made, true));
            bell();
        }));
        d.paint();
    }
    fn took(&mut self, d: &mut Desk<Self>, i: std::result::Result<Image, Fault>) {
        let Some(zoom) = self.shooting.take() else { return };
        let i = match i {
            Ok(i) => i,
            Err(f) => return d.say(tr!("A foto não saiu: {}", words(&f).1)),
        };
        let (tx, bell, twin) = (self.tx.clone(), d.bell(), self.mirror && self.twin);
        let stem = tr!("Foto {}", now());
        self.jobs.push(std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let _ = tx.send(News::Saved(keep_photo(&i, zoom, twin, &home(false), &stem), false));
            bell();
        }));
    }
    fn saved(&mut self, d: &mut Desk<Self>, r: std::result::Result<Saved, String>, film: bool) -> Result<()> {
        if film {
            self.saving = false;
        }
        let s = match r {
            Ok(s) => s,
            Err(e) => {
                d.say(e);
                return Ok(());
            }
        };
        if let Some(n) = s.note {
            d.say(n);
        } else if film {
            d.say(tr!("Vídeo de {} guardado", sums::time(s.secs)));
        }
        let pic = s.small.bitmap();
        let time = d.theme.motion.flight();
        if self.live() && !time.is_zero() {
            let (r, t) = (frame(d.size, self.shape), thumb(d.size));
            let h = (r.h * 0.55).min(r.w * 0.8 * t.h / t.w);
            let v = fly(&d.gfx, &pic, d.k, r.center(h * t.w / t.h, h).scale(d.k), t.scale(d.k), 10.0 * d.k, true, time)?;
            d.front.Children()?.InsertAtTop(&v)?;
            self.flights.push((v, Instant::now() + time));
        }
        self.takes.push(Take { path: s.path, film: s.film, pic });
        Ok(())
    }

    // ---- avisos das outras threads -----------------------------------------------------------

    fn pull(&mut self, d: &mut Desk<Self>) -> Result<()> {
        while let Ok(n) = self.rx.try_recv() {
            match n {
                News::Set(turn, t) if turn == self.turn && self.set.is_some() => self.told(d, t)?,
                // A foto pedida antes de a janela sumir ainda vale.
                News::Set(_, Tell::Photo(p)) => self.took(d, p),
                News::Set(..) => {}
                News::Saved(r, film) => self.saved(d, r, film)?,
                News::Over => {
                    if self.reel.as_ref().is_some_and(|r| r.over()) {
                        self.finish(d);
                    }
                }
            }
        }
        d.paint();
        Ok(())
    }
    fn told(&mut self, d: &mut Desk<Self>, t: Tell) -> Result<()> {
        match t {
            Tell::Cams(v) => self.cams = v,
            Tell::Open { cam, modes, knobs } => (self.cam, self.modes, self.knobs) = (cam, modes, knobs),
            Tell::Size(i) => self.at = i,
            Tell::Knobs(k) => self.knobs = k,
            Tell::Screen(s) => {
                self.swap = Some(s.0);
                self.hang(d)?;
            }
            Tell::Shape(w, h) => {
                self.shape = (w, h);
                self.place(d)?;
                if !self.live() {
                    self.state = State::Live;
                    self.turn_picture(d, false)?;
                    fade(&self.stage.pane, Some(0.0), 1.0, d.theme.motion.content_in(), Duration::ZERO)?;
                    scale(&self.stage.pane, Some(0.97), 1.0, d.theme.motion.panel(), Duration::ZERO)?;
                }
            }
            Tell::Fault(f) => self.fail(d, f)?,
            Tell::Photo(p) => self.took(d, p),
        }
        self.title(d);
        Ok(())
    }
    /// Acerta o que depende do estado depois de qualquer mudança.
    fn settle(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if let Some(r) = &self.reel {
            r.view(self.zoom, self.mirror && self.twin);
        }
        self.dress(d)?;
        let fast = self.count.is_some() || self.reel.is_some() || self.down || !self.flights.is_empty();
        d.timer(TICK, if fast { 90 } else { 400 });
        Ok(())
    }
    fn beat(&mut self, d: &mut Desk<Self>) -> Result<()> {
        self.watch(d)?;
        self.down &= win::held(VK_SPACE) || win::held(VK_RETURN);
        self.jobs.retain(|j| !j.is_finished());
        let now = Instant::now();
        let kids = d.front.Children()?;
        for (v, _) in self.flights.iter().filter(|f| f.1 <= now) {
            // Depois de trocar as cores da janela ela já não está lá.
            let _ = kids.Remove(v);
        }
        self.flights.retain(|f| f.1 > now);
        if let Some(t) = self.count {
            match sums::left(Duration::from_secs(WAITS[self.wait] as u64), t.elapsed()) {
                Some(n) if n != self.said => self.number(d, n)?,
                Some(_) => {}
                None => {
                    self.uncount(d)?;
                    self.fire(d)?;
                }
            }
        }
        if let Some(s) = self.reel.as_ref().map(|r| r.secs() as u64) {
            if std::mem::replace(&mut self.second, s) != s {
                d.paint();
            }
        }
        Ok(())
    }
    fn far(&mut self, d: &Desk<Self>, z: f32) -> Result<()> {
        self.zoom = z;
        self.turn_picture(d, true)
    }
    fn knob(&mut self, i: usize, v: f32) {
        let v = v.clamp(0.0, 1.0);
        self.knobs[i] = Some(v);
        if let Some(s) = &self.set {
            s.ask(Ask::Knob(i, v));
        }
    }

    // ---- desenho ---------------------------------------------------------------------------

    fn trouble(&self, p: &Painter, ui: &mut Ui<Act>, f: &Fault) {
        let (pal, a) = (ui.pal, area(ui.size));
        ui.card(p, a);
        let (icon, title, text) = words(f);
        let w = (a.w - 48.0).min(460.0);
        let tall = p.height(text, 13.5, 450, w).ceil();
        let r = a.center(w, 58.0 + 30.0 + tall + 22.0 + 38.0);
        p.icon(icon, rect(r.x, r.y, r.w, 44.0), 34.0, pal.dim);
        p.text(title, rect(r.x, r.y + 56.0, r.w, 26.0), style(17.0, 650, pal.text, Align::Center));
        p.text(text, rect(r.x, r.y + 88.0, r.w, tall + 2.0), TextStyle { wrap: true, ..style(13.5, 450, pal.dim, Align::Center) });
        let again = (tr!("Tentar de novo"), Act::Retry);
        let all = if *f == Fault::Blocked { vec![(tr!("Abrir as configurações"), Act::Privacy), again] } else { vec![again] };
        let wide: Vec<f32> = all.iter().map(|b| p.measure(b.0, 13.0, 600) + 40.0).collect();
        let mut x = r.cx() - (wide.iter().sum::<f32>() + 8.0 * (all.len() - 1) as f32) / 2.0;
        for (i, ((s, act), w)) in all.into_iter().zip(wide).enumerate() {
            ui.button(p, rect(x, r.bottom() - 38.0, w, 38.0), s, if i == 0 { Tone::Accent } else { Tone::Plain }, act);
            x += w + 8.0;
        }
    }
    fn over(&self, p: &Painter, ui: &mut Ui<Act>) {
        let r = frame(ui.size, self.shape);
        if self.grid {
            for i in [1.0, 2.0] {
                let (x, y) = ((r.x + r.w * i / 3.0).round(), (r.y + r.h * i / 3.0).round());
                // Uma sombra fina, para a linha aparecer também no claro.
                p.fill(rect(x - 1.0, r.y, 3.0, r.h), 0.0, Color::BLACK.alpha(0.16));
                p.fill(rect(r.x, y - 1.0, r.w, 3.0), 0.0, Color::BLACK.alpha(0.16));
                p.fill(rect(x, r.y, 1.0, r.h), 0.0, Color::WHITE.alpha(0.62));
                p.fill(rect(r.x, y, r.w, 1.0), 0.0, Color::WHITE.alpha(0.62));
            }
        }
        p.stroke(r, 16.0, 1.0, Color::WHITE.alpha(0.12));
        let pill = |x: f32, y: f32, w: f32| {
            let q = rect(x - w / 2.0, y, w, 30.0);
            p.fill(q, 15.0, Color::BLACK.alpha(0.58));
            q
        };
        if let Some(reel) = &self.reel {
            let s = if self.paused { tr!("Em pausa  {}", sums::time(reel.secs())) } else { sums::time(reel.secs()) };
            let q = pill(r.cx(), r.y + 12.0, p.measure(&s, 14.0, 650) + 48.0);
            p.circle(q.x + 17.0, q.cy(), 5.0, if self.paused { Color::WHITE.alpha(0.6) } else { RED });
            p.text(&s, rect(q.x + 30.0, q.y, q.w - 34.0, q.h), style(14.0, 650, Color::WHITE, Align::Left));
        } else if self.saving {
            let q = pill(r.cx(), r.y + 12.0, p.measure(tr!("Guardando…"), 13.0, 600) + 32.0);
            p.text(tr!("Guardando…"), q, style(13.0, 600, Color::WHITE, Align::Center));
        }
        if self.zoom > 1.0 {
            let s = format!("{:.1}×", self.zoom).replace('.', lang::comma());
            let q = pill(r.cx(), r.bottom() - 42.0, 58.0);
            p.text(&s, q, style(13.0, 650, Color::WHITE, Align::Center));
            ui.push_tip(q, Act::Whole, tr!("Tirar o zoom (0)"));
        }
    }
    fn sliders(&self, p: &Painter, ui: &mut Ui<Act>, at: usize) {
        let (pal, size, all) = (ui.pal, ui.size, self.tools());
        let r = panel(size, all.len());
        p.fill(r, 16.0, pal.solid.alpha(1.0));
        p.stroke(r, 16.0, 1.0, pal.line);
        ui.still(r, Act::Panel);
        p.text(tr!("Ajustes da câmera"), rect(r.x + 16.0, r.y + 10.0, r.w - 110.0, 30.0), style(13.0, 650, pal.text, Align::Left));
        let w = p.measure(tr!("Zerar"), 12.5, 550) + 20.0;
        let b = rect(r.right() - w - 8.0, r.y + 10.0, w, 30.0);
        p.text(tr!("Zerar"), b, style(12.5, 550, pal.accent, Align::Center));
        ui.push_tip(b, Act::Plain, tr!("Voltar ao normal"));
        for (n, i) in all.iter().enumerate() {
            let s = slot(size, all.len(), n);
            let on = *i == at;
            p.text([tr!("Brilho"), tr!("Contraste")][*i], rect(r.x + 16.0, s.y, 78.0, s.h), style(12.5, if on { 650 } else { 500 }, if on { pal.text } else { pal.dim }, Align::Left));
            ui.slider(p, s, self.knobs[*i].unwrap_or(0.0), Act::Knob(*i));
        }
    }
    fn foot(&self, p: &Painter, ui: &mut Ui<Act>) {
        let (pal, size) = (ui.pal, ui.size);
        let k = key(size);
        if self.live() {
            ui.drag(k, Act::Shoot);
        }
        let t = thumb(size);
        match self.takes.last() {
            Some(l) => {
                p.image(&l.pic, t, 10.0, 1.0);
                p.stroke(t, 10.0, 1.0, pal.line);
                if l.film {
                    p.circle(t.cx(), t.cy(), 12.0, Color::BLACK.alpha(0.5));
                    p.icon('\u{E768}', t.offset(1.0, 0.0), 11.0, Color::WHITE);
                }
                ui.push_tip(t, Act::Last, if l.film { tr!("Abrir o vídeo (O)") } else { tr!("Abrir a foto (O)") });
                ui.icon(p, rect(t.right() + 2.0, t.cy() - 17.0, 24.0, 34.0), '\u{E70E}', false, tr!("O que fazer com a última"), Act::LastMenu);
            }
            None => {
                p.fill(t, 10.0, pal.track);
                p.icon('\u{E8B9}', t, 17.0, pal.faint);
                ui.push_tip(t, Act::Folder(self.film), if self.film { tr!("Abrir a pasta dos vídeos") } else { tr!("Abrir a pasta das fotos") });
            }
        }
        let left = t.right() + 34.0;
        if self.reel.is_some() {
            let s = if self.paused { tr!("Continuar") } else { tr!("Pausar") };
            ui.button(p, rect(left, k.cy() - 18.0, p.measure(s, 13.0, 600) + 36.0, 36.0), s, Tone::Plain, Act::Pause);
        } else {
            ui.choice(p, rect(left, k.cy() - 18.0, 132.0, 36.0), &[(tr!("Foto"), Act::Film(false)), (tr!("Vídeo"), Act::Film(true))], self.film as usize);
        }
        let mut x = size.0 - PAD;
        let mut slot = || {
            x -= 36.0;
            rect(x, k.cy() - 17.0, 34.0, 34.0)
        };
        ui.icon(p, slot(), '\u{E712}', false, tr!("Mais"), Act::More);
        if self.live() && !self.tools().is_empty() {
            ui.icon(p, slot(), '\u{E9E9}', self.tune.is_some(), tr!("Brilho e contraste (A)"), Act::Tune);
        }
        ui.icon(p, slot(), '\u{E80A}', self.grid, tr!("Linhas de guia (G)"), Act::Grid);
        ui.icon(p, slot(), '\u{E8AB}', self.mirror, tr!("Imagem como no espelho (M)"), Act::Mirror);
        if self.reel.is_some() {
            return;
        }
        let r = slot();
        let n = WAITS[self.wait];
        if n == 0 {
            ui.icon(p, r, '\u{E916}', false, tr!("Esperar antes de disparar (T)"), Act::Wait);
        } else {
            p.fill(r, 10.0, pal.accent.alpha(0.22));
            p.text(&tr!("{} s", n), r, style(12.5, 700, pal.accent, Align::Center));
            ui.push_tip(r, Act::Wait, tr!("Esperar antes de disparar (T)"));
        }
        if self.film {
            let r = slot();
            ui.icon(p, r, '\u{E720}', self.sound, if self.sound { tr!("Gravando com som (S)") } else { tr!("Gravando sem som (S)") }, Act::Sound);
            if !self.sound {
                p.line(&[(r.x + 9.0, r.y + 9.0), (r.right() - 9.0, r.bottom() - 9.0)], 1.6, pal.text);
            }
        }
    }
}
/// Uma gravação longa não pode ser cortada porque o computador dormiu.
fn awake(on: bool) {
    if !PRETEND {
        unsafe { SetThreadExecutionState(if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS }) };
    }
}

impl Program for Camera {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothCamera", name: "Câmera", folder: if cfg!(debug_assertions) { "Smooth Camera Teste" } else { "Smooth Camera" }, icon: '\u{E722}', size: (980.0, 680.0), min: (560.0, 420.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, rx) = channel();
        let on = |k: &str, usual: bool| d.saved(k).map_or(usual, |v| v == "1");
        let size = d.saved("tamanho").and_then(|s| s.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
        let mut c = Camera {
            stage: stage(d)?,
            look: None,
            swap: None,
            set: None,
            old: None,
            turn: 0,
            state: State::Waking,
            cams: vec![],
            cam: d.saved("camera").unwrap_or_default().into(),
            modes: vec![],
            at: 0,
            size,
            shape: (16, 9),
            knobs: Knobs::default(),
            tune: None,
            film: on("video", false),
            mirror: on("espelho", true),
            twin: on("salvar_espelhado", false),
            grid: on("linhas", false),
            wait: d.saved("espera").and_then(|s| s.parse().ok()).and_then(|n| WAITS.iter().position(|w| *w == n)).unwrap_or(0),
            sound: on("som", true),
            zoom: 1.0,
            count: None,
            said: 0,
            shooting: None,
            reel: None,
            paused: false,
            saving: false,
            second: 0,
            takes: vec![],
            jobs: vec![],
            flights: vec![],
            hover: false,
            down: false,
            rest: None,
            tx,
            rx,
        };
        // Um rascunho esquecido não abre em lugar nenhum: a luz caiu no meio dele.
        let _ = std::fs::remove_file(home(true).join(DRAFT));
        c.open(d);
        c.title(d);
        c.settle(d)?;
        Ok(c)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let b = |v: bool| if v { "1".to_string() } else { "0".into() };
        vec![
            ("camera", self.cam.clone()),
            ("tamanho", self.size.map_or(String::new(), |(w, h)| format!("{w}x{h}"))),
            ("video", b(self.film)),
            ("espelho", b(self.mirror)),
            ("salvar_espelhado", b(self.twin)),
            ("linhas", b(self.grid)),
            ("espera", WAITS[self.wait].to_string()),
            ("som", b(self.sound)),
        ]
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        // Fechar no meio não perde nada: a foto pedida e o vídeo em andamento ficam prontos antes.
        self.finish(d);
        self.shut();
        let wait = |ok: &mut dyn FnMut() -> bool, secs: u64| {
            let t = Instant::now();
            while !ok() && t.elapsed() < Duration::from_secs(secs) {
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        wait(&mut || { let _ = self.pull(d); self.shooting.is_none() }, 7);
        wait(&mut || self.jobs.iter().all(|j| j.is_finished()), 30);
        // A luz apaga antes de a janela sumir; um driver preso não segura o programa.
        wait(&mut || self.old.as_ref().is_none_or(|t| t.is_finished()), 3);
        true
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            self.stage = stage(d)?;
            (self.look, self.flights) = (None, vec![]);
            self.hang(d)?;
            self.turn_picture(d, false)?;
            if self.live() {
                put(&self.stage.pane, h!("Opacity"), 1.0)?;
            }
            if self.count.is_some() {
                self.number(d, self.said)?;
            }
            self.settle(d)?;
        }
        self.place(d)
    }

    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, size): (Palette, _) = (ui.pal, ui.size);
        if !self.modes.is_empty() && self.live() {
            let mut x = ui.bar.right();
            if self.cams.len() > 1 && self.reel.is_none() {
                x -= 34.0;
                ui.icon(p, rect(x, 11.0, 34.0, 34.0), '\u{E89E}', false, tr!("Escolher a câmera (C)"), Act::Cams);
                x -= 6.0;
            }
            if let Some(m) = self.modes.get(self.at).filter(|_| self.reel.is_none()) {
                let r = rect(x - 72.0, 13.0, 72.0, 30.0);
                p.fill(r, 10.0, pal.track);
                p.text(&format!("{}p", m.h.min(m.w)), rect(r.x + 8.0, r.y, r.w - 28.0, r.h), style(12.5, 600, pal.text, Align::Center));
                p.icon('\u{E70D}', rect(r.right() - 22.0, r.y, 16.0, r.h), 8.0, pal.dim);
                ui.push_tip(r, Act::Sizes, tr!("Resolução (R)"));
            }
        } else if self.cams.len() > 1 {
            ui.icon(p, rect(ui.bar.right() - 34.0, 11.0, 34.0, 34.0), '\u{E89E}', false, tr!("Escolher a câmera (C)"), Act::Cams);
        }
        match &self.state {
            State::Live => self.over(p, ui),
            State::Bad(f) => self.trouble(p, ui, f),
            State::Waking | State::Asleep => {
                let a = area(size);
                ui.card(p, a);
                p.icon('\u{E722}', rect(a.x, a.cy() - 46.0, a.w, 44.0), 34.0, pal.faint);
                p.text(tr!("Abrindo a câmera…"), rect(a.x, a.cy() + 8.0, a.w, 26.0), style(15.0, 600, pal.dim, Align::Center));
            }
        }
        self.foot(p, ui);
        if let Some(i) = self.tune {
            self.sliders(p, ui, i);
        }
    }

    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        d.paint();
        let (w, h) = d.size;
        let top = h - FOOT - 4.0;
        match a {
            Act::Shoot => self.shoot(d)?,
            Act::Film(on) => {
                if self.reel.is_none() && self.film != on {
                    self.uncount(d)?;
                    self.film = on;
                }
            }
            Act::Pause => {
                if let Some(r) = &self.reel {
                    self.paused ^= true;
                    r.pause(self.paused);
                }
            }
            Act::Cams => {
                if self.cams.len() > 1 && self.reel.is_none() {
                    let rows: Vec<_> = self.cams.iter().enumerate().map(|(i, c)| item(tick(c.0 == self.cam), forever(c.1.clone()), "", Act::Cam(i))).collect();
                    d.menu((w - 290.0, BAR - 4.0), &rows)?;
                }
            }
            Act::Cam(i) => {
                if let Some(c) = self.cams.get(i).filter(|c| c.0 != self.cam || !self.live()) {
                    self.cam = c.0.clone();
                    self.uncount(d)?;
                    self.shut();
                    (self.state, self.tune, self.zoom) = (State::Waking, None, 1.0);
                    self.dark(d)?;
                    self.open(d);
                    self.title(d);
                    d.store();
                }
            }
            Act::Sizes => {
                if self.live() && self.reel.is_none() {
                    let name = |m: &Mode| match sums::shape(m.w, m.h) {
                        Some(s) => format!("{} × {}  ({s})", m.w, m.h),
                        None => format!("{} × {}", m.w, m.h),
                    };
                    let rows: Vec<_> = self.modes.iter().enumerate().map(|(i, m)| item(tick(i == self.at), forever(name(m)), "", Act::Size(i))).collect();
                    d.menu((w - 290.0, BAR - 4.0), &rows)?;
                }
            }
            Act::Size(i) => {
                if let (Some(m), Some(s)) = (self.modes.get(i), &self.set) {
                    self.size = Some((m.w, m.h));
                    s.ask(Ask::Size(i));
                    d.store();
                }
            }
            Act::Mirror => {
                self.mirror ^= true;
                self.turn_picture(d, true)?;
            }
            Act::Grid => self.grid ^= true,
            Act::Wait => {
                if self.count.is_none() && self.reel.is_none() {
                    self.wait = (self.wait + 1) % WAITS.len();
                }
            }
            Act::Sound => {
                if self.reel.is_none() {
                    self.sound ^= true;
                }
            }
            Act::Twin => self.twin ^= true,
            Act::More => {
                let mut rows = vec![item(tick(self.twin), tr!("Salvar como no espelho"), "", Act::Twin), item(tick(self.sound), tr!("Som nos vídeos"), "S", Act::Sound), Row::Line];
                if self.live() {
                    rows.push(item('\u{E8A3}', tr!("Aproximar"), "+", Act::Near(true)));
                    rows.push(item('\u{E71F}', tr!("Afastar"), "-", Act::Near(false)));
                    rows.push(Row::Line);
                }
                rows.extend([item('\u{E8B9}', tr!("Abrir a pasta das fotos"), "", Act::Folder(false)), item('\u{E714}', tr!("Abrir a pasta dos vídeos"), "", Act::Folder(true))]);
                d.menu((w - 290.0, top), &rows)?;
            }
            Act::Folder(film) => {
                let dir = home(film);
                let _ = std::fs::create_dir_all(&dir);
                if !PRETEND {
                    ops::open_in("Files", &dir);
                }
            }
            Act::Tune => self.tune = if self.tune.is_some() { None } else { self.tools().first().copied() },
            Act::Knob(_) | Act::Panel => {}
            Act::Plain => {
                if let Some(s) = &self.set {
                    s.ask(Ask::Plain);
                }
            }
            Act::Near(on) => self.far(d, sums::turned(self.zoom, if on { 2.0 } else { -2.0 }))?,
            Act::Whole => self.far(d, 1.0)?,
            Act::LastMenu => {
                if let Some(l) = self.takes.last() {
                    let red = Row::Item(Item { icon: '\u{E74D}', text: tr!("Mandar para a Lixeira"), keys: "Del", on: true, red: true, act: Act::Trash });
                    let rows = [item(if l.film { '\u{E768}' } else { '\u{E8B9}' }, tr!("Abrir"), "O", Act::Last), item('\u{E8B7}', tr!("Mostrar na pasta"), "", Act::Reveal), item('\u{E8C8}', tr!("Copiar"), "Ctrl+C", Act::Copy), Row::Line, red];
                    d.menu((PAD, top), &rows)?;
                }
            }
            Act::Last | Act::Reveal | Act::Copy | Act::Trash | Act::Trashed => {
                let Some((path, film)) = self.takes.last().map(|t| (t.path.clone(), t.film)) else { return Ok(()) };
                if !path.exists() {
                    self.takes.pop();
                    d.say(tr!("Este arquivo já não está mais lá"));
                    return Ok(());
                }
                match a {
                    // A versão de teste não abre outros programas nem mexe no que a pessoa copiou.
                    Act::Last | Act::Reveal | Act::Copy if PRETEND => {}
                    Act::Last => ops::open_in(if film { "Play" } else { "Photos" }, &path),
                    Act::Reveal => ops::reveal(&path),
                    Act::Copy => d.say(if ops::put(&[path], false).is_ok() { tr!("Copiado; é só colar numa pasta ou numa conversa") } else { tr!("Outro programa está usando a área de transferência") }),
                    Act::Trash => {
                        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                        let r = vec![Reply { text: tr!("Mandar para a Lixeira"), tone: Tone::Red, act: Some(Act::Trashed) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }];
                        d.ask(if film { tr!("Apagar este vídeo?") } else { tr!("Apagar esta foto?") }, tr!("{} vai para a Lixeira.", name), r)?;
                    }
                    _ => {
                        // As versões de teste só têm arquivos delas mesmas.
                        let gone = if PRETEND { std::fs::remove_file(&path).is_ok() } else { matches!(ops::run(&Op::Recycle(vec![path]), d.hwnd.0 as isize, true), Ok(true)) };
                        if gone {
                            self.takes.pop();
                            d.say(tr!("Foi para a Lixeira"));
                        } else {
                            d.say(tr!("Não consegui apagar; ele pode estar aberto em outro programa"));
                        }
                    }
                }
            }
            Act::Retry => {
                if self.set.is_none() {
                    self.state = State::Waking;
                    self.open(d);
                    self.title(d);
                }
            }
            Act::Privacy => {
                if !PRETEND {
                    ops::open_in("", Path::new("ms-settings:privacy-webcam"));
                }
            }
        }
        self.settle(d)
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        match a {
            Act::Shoot => {
                let inside = key(d.size).contains(at.0, at.1);
                let m = d.theme.motion;
                let (to, on) = if end || !inside { (1.0, m.bounce()) } else { (0.88, m.feedback()) };
                scale(&self.stage.key.visual, None, to, on, Duration::ZERO)?;
                if end && inside {
                    self.shoot(d)?;
                }
            }
            Act::Knob(i) => {
                let all = self.tools();
                if let Some(n) = all.iter().position(|t| *t == i) {
                    let r = slot(d.size, all.len(), n);
                    self.tune = Some(i);
                    self.knob(i, (at.0 - r.x) / r.w);
                }
            }
            _ => {}
        }
        self.settle(d)
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Timer(TICK) => self.beat(d)?,
            Ev::Timer(AGAIN) => {
                d.stop(AGAIN);
                match self.state {
                    State::Bad(Fault::Missing | Fault::Gone | Fault::Quiet) if self.set.is_none() => self.open(d),
                    // Outra câmera entrou ou saiu: a lista é lida longe da janela.
                    State::Live => {
                        let (turn, tx, bell) = (self.turn, self.tx.clone(), d.bell());
                        std::thread::spawn(move || {
                            unsafe {
                                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                            }
                            let _ = tx.send(News::Set(turn, Tell::Cams(eye::list())));
                            bell();
                        });
                    }
                    _ => {}
                }
            }
            Ev::Devices => d.timer(AGAIN, 900),
            Ev::Wake => self.pull(d)?,
            Ev::Locked => {
                self.sleep(d)?;
                self.rest = Some(Instant::now() + Duration::from_secs(4));
            }
            Ev::Active(on) => {
                self.watch(d)?;
                // Voltou das configurações, ou de fechar o outro programa.
                if on && self.set.is_none() && matches!(self.state, State::Bad(Fault::Blocked | Fault::Busy)) {
                    self.open(d);
                }
            }
            Ev::Move(..) | Ev::Leave => {
                let on = self.live() && d.mouse.is_some_and(|m| key(d.size).contains(m.0, m.1));
                if std::mem::replace(&mut self.hover, on) != on {
                    scale(&self.stage.key.visual, None, if on { 1.05 } else { 1.0 }, d.theme.motion.follow(), Duration::ZERO)?;
                }
                return Ok(());
            }
            Ev::Down(..) if self.tune.is_some() => {
                self.tune = None;
                d.paint();
            }
            Ev::Wheel(n, ..) if self.live() => {
                self.far(d, sums::turned(self.zoom, n as f32 / 120.0))?;
                d.paint();
            }
            Ev::Menu(x, y) => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                let last = !self.takes.is_empty() && thumb(d.size).contains(at.0, at.1);
                return self.act(d, if last { Act::LastMenu } else { Act::More });
            }
            Ev::Key(c) => return self.key(d, VIRTUAL_KEY(c)),
            _ => {}
        }
        self.settle(d)
    }
}
impl Camera {
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        if win::held(VK_CONTROL) {
            return if k == VK_C { self.act(d, Act::Copy) } else { Ok(()) };
        }
        if let Some(i) = self.tune {
            let (all, v) = (self.tools(), self.knobs[i].unwrap_or(0.5));
            match k {
                VK_UP | VK_DOWN => {
                    let n = all.iter().position(|t| *t == i).unwrap_or(0) + if k == VK_DOWN { 1 } else { all.len() - 1 };
                    self.tune = Some(all[n % all.len()]);
                }
                VK_LEFT => self.knob(i, v - 0.05),
                VK_RIGHT => self.knob(i, v + 0.05),
                VK_ESCAPE => self.tune = None,
                _ => return self.shortcut(d, k),
            }
            d.paint();
            return Ok(());
        }
        self.shortcut(d, k)
    }
    fn shortcut(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let a = match k {
            VK_SPACE | VK_RETURN => {
                if std::mem::replace(&mut self.down, true) {
                    return Ok(());
                }
                match &self.state {
                    State::Bad(Fault::Blocked) => Act::Privacy,
                    State::Bad(_) => Act::Retry,
                    _ => {
                        let m = d.theme.motion;
                        scale(&self.stage.key.visual, Some(0.88), 1.0, m.bounce(), Duration::ZERO)?;
                        Act::Shoot
                    }
                }
            }
            VK_ESCAPE => {
                self.uncount(d)?;
                return self.settle(d);
            }
            VK_V => Act::Film(true),
            VK_F => Act::Film(false),
            VK_M => Act::Mirror,
            VK_G => Act::Grid,
            VK_T => Act::Wait,
            VK_S => Act::Sound,
            VK_P => Act::Pause,
            VK_C => Act::Cams,
            VK_R => Act::Sizes,
            VK_A => Act::Tune,
            VK_O => Act::Last,
            VK_L => Act::LastMenu,
            VK_APPS | VK_F10 => Act::More,
            VK_DELETE => Act::Trash,
            VK_ADD | VK_OEM_PLUS if self.live() => Act::Near(true),
            VK_SUBTRACT | VK_OEM_MINUS if self.live() => Act::Near(false),
            VK_0 | VK_NUMPAD0 => Act::Whole,
            _ => return Ok(()),
        };
        self.act(d, a)
    }
}

fn main() {
    // Duas cópias disputariam a mesma câmera e o mesmo rascunho.
    if win::hand_over(Camera::ABOUT.class, None) {
        return;
    }
    shell::run::<Camera>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_foto_nunca_cobre_outra() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let dir = std::env::temp_dir().join(format!("smooth-camera-fotos-{}", std::process::id()));
        let px = (0..64 * 32).flat_map(|i| if i % 64 < 32 { [0, 0, 220, 0] } else { [220, 0, 0, 0] }).collect();
        let i = Image { w: 64, h: 32, px };
        let a = keep_photo(&i, 1.0, false, &dir, "Foto x").unwrap();
        let b = keep_photo(&i, 2.0, true, &dir, "Foto x").unwrap();
        assert!(a.path.ends_with("Foto x.jpg") && b.path.ends_with("Foto x (2).jpg"));
        let (a, b) = (Image::load(&a.path).unwrap(), Image::load(&b.path).unwrap());
        assert_eq!((a.w, a.h, b.w, b.h), (64, 32, 32, 16));
        // A primeira como a câmera viu; a segunda com zoom e espelhada.
        assert!(a.px[2] > 180 && a.px[0] < 60 && b.px[0] > 180 && b.px[2] < 60);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn nada_se_sobrepoe() {
        for size in [Camera::ABOUT.min, Camera::ABOUT.size, (1900.0, 1000.0)] {
            for shape in [(1920, 1080), (640, 480), (720, 1280)] {
                let (a, f, k) = (area(size), frame(size, shape), key(size));
                assert!(f.x >= a.x - 1.0 && f.right() <= a.right() + 1.0 && f.y >= a.y - 1.0 && f.bottom() <= a.bottom() + 1.0);
                assert!(k.y >= f.bottom() && k.bottom() <= size.1);
                // À esquerda a miniatura e a escolha; à direita até seis botões.
                assert!(thumb(size).right() + 34.0 + 132.0 < k.x && size.0 - PAD - 6.0 * 36.0 > k.right());
                assert!(panel(size, 2).y > BAR);
            }
        }
    }
}
