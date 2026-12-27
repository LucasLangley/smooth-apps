//! Mostra um arquivo sem abrir o programa dele. Aparece por cima de quem pediu, sem tirar dele o
//! teclado, e some com espaço, Esc ou quando a pessoa vai para outro programa.
#![windows_subsystem = "windows"]
#[allow(dead_code)]
#[path = "../../notes/src/doc.rs"]
mod doc;
#[allow(dead_code)]
#[path = "../../play/src/list.rs"]
mod list;
mod open;
#[allow(dead_code)]
#[path = "../../photos/src/read.rs"]
mod read;
#[allow(dead_code)]
#[path = "../../pdf/src/sheet.rs"]
mod sheet;

use smooth_base::tr;
use open::{Ask, Said, Thing};
use smooth_base::art::{self, Picture, Studio};
use smooth_base::files::{self, Entry};
use smooth_base::shell::{self, About, Desk, Program, Ui, BAR, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{peek, style};
use smooth_compose::{Align, Bitmap, Painter, TextStyle};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;
use windows::core::*;
use windows::Foundation::{Size, TypedEventHandler};
use windows::Media::Core::MediaSource;
use windows::Media::Playback::*;
use windows::Storage::StorageFile;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Open,
    Play,
    Seek,
}
struct Film {
    player: MediaPlayer,
    _surface: MediaPlayerSurface,
}
struct Look {
    /// De quem são as teclas e o lugar na tela.
    from: HWND,
    asks: Sender<Ask>,
    said: Receiver<Said>,
    now: Arc<AtomicU64>,
    e: Option<Entry>,
    thing: Option<Thing>,
    photo: Option<Rc<Bitmap>>,
    icon: Option<Rc<Bitmap>>,
    pages: HashMap<usize, Rc<Bitmap>>,
    asked: HashSet<usize>,
    film: Option<Film>,
    /// O Windows não soube tocar.
    bad: Arc<AtomicBool>,
    black: SpriteVisual,
    clip: RectangleClip,
    studio: Studio,
    art: Receiver<Picture>,
    away: Instant,
}
const TICK: usize = shell::MINE;
const LINE: f32 = 19.0;
const ROW: f32 = 30.0;
const GAP: f32 = 12.0;

fn clock(t: f64) -> String {
    let t = t.max(0.0) as u64;
    format!("{}:{:02}", t / 60, t % 60)
}

impl Look {
    fn show(&mut self, d: &mut Desk<Self>, p: PathBuf) {
        let id = self.now.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.asks.send(Ask::Open(id, p, self.room(d)));
    }
    /// Quanto cabe na tela de quem pediu, em pixels.
    fn work(&self) -> RECT {
        unsafe {
            let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(self.from, MONITOR_DEFAULTTOPRIMARY), &mut i);
            i.rcWork
        }
    }
    fn room(&self, d: &Desk<Self>) -> (u32, u32) {
        let w = self.work();
        let (x, y) = ((w.right - w.left) as f32 * 0.78, (w.bottom - w.top) as f32 * 0.82);
        ((x - PAD * 2.0 * d.k) as u32, (y - (BAR + PAD) * d.k) as u32)
    }
    fn stage(&self, (w, h): (f32, f32)) -> Rect {
        rect(PAD, BAR, w - PAD * 2.0, h - BAR - PAD)
    }
    /// O tamanho da janela para o que há nela, sem escala.
    fn fit(&self, d: &Desk<Self>) -> (f32, f32) {
        let r = self.room(d);
        let (rw, rh) = (r.0 as f32 / d.k, r.1 as f32 / d.k);
        let (w, h) = match self.thing.as_ref() {
            Some(Thing::Photo(_, m)) => (m.w as f32 / d.k, m.h as f32 / d.k),
            Some(Thing::Pages(v)) => {
                let (pw, ph) = v.first().copied().unwrap_or((816.0, 1056.0));
                if pw > ph { (rw.min(980.0), (rw.min(980.0) * ph / pw + GAP * 2.0).min(rh)) } else { (760.0, rh) }
            }
            Some(Thing::Text(v, _)) => (780.0, (v.len() as f32 * LINE + 40.0).clamp(220.0, 640.0)),
            Some(Thing::List(v, _)) => (520.0, (v.len() as f32 * ROW + 40.0).clamp(180.0, 560.0)),
            Some(Thing::Film) => {
                let s = self.film.as_ref().and_then(|f| f.player.PlaybackSession().ok());
                let (w, h) = s.map_or((0.0, 0.0), |s| (s.NaturalVideoWidth().unwrap_or(0) as f32, s.NaturalVideoHeight().unwrap_or(0) as f32));
                let (w, h) = if w > 0.0 && h > 0.0 { (w, h) } else { (1280.0, 720.0) };
                // Vídeo pequeno cresce um pouco; grande encolhe até caber.
                let z = (rw / w).min((rh - 44.0) / h).min((900.0 / w).max(1.0 / d.k));
                (w * z, h * z + 44.0)
            }
            _ => (420.0, 236.0),
        };
        (w.clamp(320.0, rw.max(320.0)) + PAD * 2.0, h.clamp(120.0, rh.max(120.0)) + BAR + PAD)
    }
    /// Põe a janela no meio da tela de quem pediu, por cima, sem lhe tirar o teclado.
    fn place(&self, d: &Desk<Self>) {
        let (w, h) = self.fit(d);
        let (w, h) = ((w * d.k).round() as i32, (h * d.k).round() as i32);
        let a = self.work();
        let (x, y) = (a.left + (a.right - a.left - w) / 2, a.top + (a.bottom - a.top - h) / 2);
        unsafe {
            // As fotos dos testes são tiradas fora da tela.
            let x = if cfg!(debug_assertions) && std::env::var_os("SMOOTH_LONGE").is_some() { -6000 } else { x };
            let _ = SetWindowPos(d.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }
    fn hush(&mut self) {
        if let Some(f) = self.film.take() {
            let _ = f.player.Pause();
            let _ = f.player.Close();
        }
        let _ = self.black.SetBrush(None::<&CompositionBrush>);
        let _ = self.black.SetSize(Vector2::default());
    }
    fn leave(&mut self, d: &mut Desk<Self>) {
        self.now.fetch_add(1, Ordering::SeqCst);
        self.hush();
        win::hide(d.hwnd);
        (self.e, self.thing, self.photo, self.icon) = (None, None, None, None);
        self.pages.clear();
        self.asked.clear();
        self.away = Instant::now();
    }
    fn arrive(&mut self, d: &mut Desk<Self>, e: Entry, t: Thing) -> Result<()> {
        self.hush();
        self.pages.clear();
        self.asked.clear();
        (self.photo, self.icon) = (None, None);
        d.title = e.shown().to_string();
        let mut sub = vec![e.kind()];
        if !e.dir {
            sub.push(files::size(e.size));
        }
        match &t {
            Thing::Photo((w, h), m) => {
                sub.push(format!("{w} × {h}"));
                self.photo = Some(m.bitmap());
            }
            Thing::Pages(v) => sub.push(if v.len() == 1 { tr!("1 página").into() } else { tr!("{} páginas", v.len()) }),
            Thing::List(_, n) => sub.push(if *n == 1 { tr!("1 item").into() } else { tr!("{} itens", n) }),
            Thing::Film | Thing::Sound => self.play(d, &e, matches!(t, Thing::Film))?,
            Thing::Text(..) => {}
            Thing::Plain(..) => {
                if let Some(j) = art::job(&e, (256.0 * d.k) as i32) {
                    self.studio.want(vec![j]);
                }
            }
        }
        d.sub = sub.join("  ·  ");
        (self.e, self.thing) = (Some(e), Some(t));
        d.jump(0.0);
        self.place(d);
        d.paint();
        Ok(())
    }
    fn play(&mut self, d: &mut Desk<Self>, e: &Entry, film: bool) -> Result<()> {
        let player = MediaPlayer::new()?;
        // A prévia não aparece no painel de música do Windows.
        player.CommandManager()?.SetIsEnabled(false)?;
        player.SetVolume(if cfg!(debug_assertions) { 0.0 } else { 0.7 })?;
        let bell = d.bell();
        player.MediaOpened(&TypedEventHandler::new(move |_, _| { bell(); Ok(()) }))?;
        let (bell, bad) = (d.bell(), self.bad.clone());
        bad.store(false, Ordering::SeqCst);
        player.MediaFailed(&TypedEventHandler::new(move |_, _| {
            bad.store(true, Ordering::SeqCst);
            bell();
            Ok(())
        }))?;
        let surface = player.GetSurface(&d.gfx.compositor)?;
        if film {
            self.black.SetBrush(&d.gfx.compositor.CreateSurfaceBrushWithSurface(&surface.CompositionSurface()?)?)?;
        }
        let open = || -> Result<()> {
            let f = StorageFile::GetFileFromPathAsync(&HSTRING::from(e.path.as_path()))?.join()?;
            player.SetSource(&MediaSource::CreateFromStorageFile(&f)?)?;
            player.Play()
        };
        if open().is_err() {
            self.bad.store(true, Ordering::SeqCst);
            d.bell()();
        }
        self.film = Some(Film { player, _surface: surface });
        Ok(())
    }
    fn times(&self) -> (f64, f64, bool) {
        let s = self.film.as_ref().and_then(|f| f.player.PlaybackSession().ok());
        s.map_or((0.0, 0.0, false), |s| (s.Position().map_or(0.0, |t| t.Duration as f64 / 1e7), s.NaturalDuration().map_or(0.0, |t| t.Duration as f64 / 1e7), matches!(s.PlaybackState(), Ok(MediaPlaybackState::Playing))))
    }
    fn bar(&self, (w, h): (f32, f32)) -> Rect {
        rect(PAD + 46.0, h - PAD - 38.0, w - PAD * 2.0 - 46.0 - 110.0, 32.0)
    }
    /// O vídeo no lugar dele, inteiro.
    fn screen(&self, d: &Desk<Self>) -> Result<()> {
        let (Some(f), Some(Thing::Film)) = (&self.film, &self.thing) else { return Ok(()) };
        let s = f.player.PlaybackSession()?;
        let (w, h) = (s.NaturalVideoWidth().unwrap_or(0) as f32, s.NaturalVideoHeight().unwrap_or(0) as f32);
        if w < 1.0 || h < 1.0 {
            return Ok(());
        }
        let mut a = self.stage(d.size);
        a.h -= 44.0;
        let a = a.scale(d.k);
        let z = (a.w / w).min(a.h / h);
        let (w, h) = ((w * z).round().max(1.0), (h * z).round().max(1.0));
        self.black.SetOffset(Vector3 { X: (a.x + (a.w - w) / 2.0).round(), Y: (a.y + (a.h - h) / 2.0).round(), Z: 0.0 })?;
        self.black.SetSize(Vector2 { X: w, Y: h })?;
        self.clip.SetRight(w)?;
        self.clip.SetBottom(h)?;
        f.player.SetSurfaceSize(Size { Width: w, Height: h })
    }
    /// Onde fica cada página, e a altura de todas.
    fn page(v: &[(f32, f32)], w: f32) -> (Vec<Rect>, f32) {
        let wide = v.iter().map(|s| s.0).fold(1.0, f32::max);
        let mut y = GAP;
        let r = v.iter().map(|s| {
            let pw = (w - GAP * 2.0) * s.0 / wide;
            let r = rect((w - pw) / 2.0, y, pw, pw * s.1 / s.0);
            y += r.h + GAP;
            r
        });
        (r.collect(), y)
    }
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        match k {
            VK_ESCAPE | VK_SPACE => {
                self.leave(d);
                // Quem pediu volta a ter o teclado.
                unsafe {
                    if !cfg!(debug_assertions) {
                        let _ = SetForegroundWindow(self.from);
                    }
                }
            }
            VK_RETURN => return self.act(d, Act::Open),
            // Andar entre os arquivos é com quem pediu.
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => unsafe {
                let _ = PostMessageW(Some(self.from), WM_KEYDOWN, WPARAM(k.0 as usize), LPARAM(0));
            },
            VK_NEXT => d.scroll_to(d.unrolled() + self.stage(d.size).h * 0.9, d.theme.motion.sink())?,
            VK_PRIOR => d.scroll_to(d.unrolled() - self.stage(d.size).h * 0.9, d.theme.motion.sink())?,
            _ => {}
        }
        Ok(())
    }
}
impl Program for Look {
    type Act = Act;
    const ABOUT: About = About { class: peek::CLASS, name: "Prévia", folder: "Smooth Look", icon: '\u{E7B3}', size: (420.0, 300.0), min: (300.0, 160.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        d.late = true;
        d.free = 40.0;
        // Fora da barra de tarefas: é parte de quem pediu.
        unsafe {
            SetWindowLongPtrW(d.hwnd, GWL_EXSTYLE, GetWindowLongPtrW(d.hwnd, GWL_EXSTYLE) | WS_EX_TOOLWINDOW.0 as isize);
        }
        let (tx, said) = channel();
        let (asks, todo) = channel();
        let now = Arc::new(AtomicU64::new(0));
        let (n, bell) = (now.clone(), d.bell());
        std::thread::spawn(move || open::work(todo, tx, n, bell));
        let (give, art) = channel();
        let bell = d.bell();
        let give = std::sync::Mutex::new(give);
        let studio = Studio::new(move |p| {
            let _ = give.lock().unwrap().send(p);
            bell();
        });
        let (black, clip) = film(d)?;
        let mut s = Look { from: HWND::default(), asks, said, now, e: None, thing: None, photo: None, icon: None, pages: HashMap::new(), asked: HashSet::new(), film: None, bad: Arc::default(), black, clip, studio, art, away: Instant::now() };
        let a: Vec<_> = std::env::args_os().skip(1).collect();
        if let [how, note] = &a[..] {
            if how == "--de" {
                if let Some((h, Some(p))) = peek::read(std::path::Path::new(note)) {
                    s.from = h;
                    s.show(d, p);
                }
            }
        }
        d.timer(TICK, 250);
        Ok(s)
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        // O botão de fechar só esconde: a próxima prévia aparece na hora.
        if win::leaving() || cfg!(debug_assertions) || self.e.is_none() {
            self.hush();
            return true;
        }
        self.leave(d);
        false
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            (self.black, self.clip) = film(d)?;
            if let Some(f) = &mut self.film {
                f._surface = f.player.GetSurface(&d.gfx.compositor)?;
                self.black.SetBrush(&d.gfx.compositor.CreateSurfaceBrushWithSurface(&f._surface.CompositionSurface()?)?)?;
            }
        }
        self.screen(d)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let r = self.stage(ui.size);
        if self.e.is_some() {
            ui.icon(p, rect(ui.bar.right() - 34.0, 11.0, 34.0, 34.0), '\u{E8A7}', false, tr!("Abrir (Enter)"), Act::Open);
        }
        match &self.thing {
            Some(Thing::Photo(..)) => {
                if let Some(m) = &self.photo {
                    p.image_fit(m, r, 1.0);
                }
            }
            Some(Thing::Film | Thing::Sound) => {
                let (t, all, on) = self.times();
                if matches!(self.thing, Some(Thing::Sound)) {
                    p.fill(rect(r.cx() - 48.0, r.y + 30.0, 96.0, 96.0), 48.0, pal.accent.alpha(0.16));
                    p.icon('\u{EC4F}', rect(r.cx() - 48.0, r.y + 30.0, 96.0, 96.0), 38.0, pal.accent);
                }
                let b = self.bar(ui.size);
                ui.icon(p, rect(PAD, b.y - 1.0, 36.0, 34.0), if on { '\u{E769}' } else { '\u{E768}' }, false, if on { tr!("Pausar") } else { tr!("Tocar") }, Act::Play);
                ui.slider(p, b, if all > 0.0 { (t / all) as f32 } else { 0.0 }, Act::Seek);
                p.text(&format!("{} / {}", clock(t), clock(all)), rect(b.right() + 8.0, b.y, 102.0, b.h), style(12.0, 450, pal.dim, Align::Center));
            }
            Some(Thing::Plain(why)) => {
                let b = rect(r.cx() - 60.0, r.y + 14.0, 120.0, 120.0);
                match &self.icon {
                    Some(m) => p.image_fit(m, b, 1.0),
                    None if self.e.as_ref().is_some_and(|e| e.dir) => p.icon('\u{E8B7}', b, 72.0, pal.warn),
                    None => p.icon('\u{E7C3}', b, 64.0, pal.faint),
                }
                let when = self.e.as_ref().map(|e| files::when(e.time)).unwrap_or_default();
                p.text(&if why.is_empty() { tr!("Modificado: {}", when.to_lowercase()) } else { why.clone() }, rect(r.x, b.bottom() + 14.0, r.w, 40.0), TextStyle { wrap: true, ..style(13.0, 450, pal.dim, Align::Center) });
            }
            Some(_) => {
                p.fill(r, 14.0, pal.card.alpha(pal.card.a * 0.62));
                p.stroke(r, 14.0, 1.0, pal.line);
            }
            None => p.text(tr!("Abrindo…"), r, style(13.0, 450, pal.dim, Align::Center)),
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        let r = self.stage(size).inset(1.0, 1.0);
        match self.thing.as_ref()? {
            Thing::Pages(v) => Some((r, Look::page(v, r.w).1)),
            Thing::Text(v, cut) => Some((r, (v.len() + *cut as usize * 2) as f32 * LINE + 24.0)),
            Thing::List(v, n) => Some((r, (v.len() + (*n > v.len()) as usize) as f32 * ROW + 16.0)),
            _ => None,
        }
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let w = ui.size.0;
        match &self.thing {
            Some(Thing::Pages(v)) => {
                let id = self.now.load(Ordering::SeqCst);
                for (i, r) in Look::page(v, w).0.into_iter().enumerate().filter(|(_, r)| p.sees(*r)) {
                    match self.pages.get(&i) {
                        Some(m) => p.image(m, r, 3.0, 1.0),
                        None => p.fill(r, 3.0, Color::WHITE),
                    }
                    if self.asked.insert(i) {
                        let _ = self.asks.send(Ask::Page(id, i, (r.w * 1.5) as u32));
                    }
                }
            }
            Some(Thing::Text(v, cut)) => {
                let y = |i: usize| 12.0 + i as f32 * LINE;
                for (i, l) in v.iter().enumerate().filter(|(i, l)| !l.is_empty() && p.sees(rect(0.0, y(*i), w, LINE))) {
                    p.text(l, rect(16.0, y(i), w - 32.0, LINE), style(13.0, 400, pal.text, Align::Left));
                }
                if *cut {
                    p.text(tr!("O arquivo continua. Abra para ler o resto."), rect(16.0, y(v.len()) + 6.0, w - 32.0, LINE), style(12.5, 550, pal.dim, Align::Left));
                }
            }
            Some(Thing::List(v, n)) => {
                let y = |i: usize| 8.0 + i as f32 * ROW;
                for (i, (name, dir, size)) in v.iter().enumerate().filter(|(i, _)| p.sees(rect(0.0, y(*i), w, ROW))) {
                    p.icon(if *dir { '\u{E8B7}' } else { '\u{E7C3}' }, rect(12.0, y(i), 24.0, ROW), 14.0, if *dir { pal.warn } else { pal.faint });
                    p.text(name, rect(44.0, y(i), w - 140.0, ROW), style(13.0, 450, pal.text, Align::Left));
                    if !dir {
                        p.text(&files::size(*size), rect(w - 96.0, y(i), 82.0, ROW), style(12.0, 400, pal.dim, Align::Right));
                    }
                }
                if *n > v.len() {
                    p.text(&tr!("e mais {}", n - v.len()), rect(44.0, y(v.len()), w - 60.0, ROW), style(12.5, 550, pal.dim, Align::Left));
                }
            }
            _ => {}
        }
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Open => {
                if let Some(e) = self.e.take() {
                    self.leave(d);
                    // Quem pediu sabe o que fazer com cada coisa: entrar na pasta, abrir a foto no lugar certo.
                    unsafe {
                        if !IsWindow(Some(self.from)).as_bool() {
                            files::open(&e.path);
                        } else {
                            if !cfg!(debug_assertions) {
                                let _ = SetForegroundWindow(self.from);
                            }
                            let _ = PostMessageW(Some(self.from), WM_KEYDOWN, WPARAM(VK_RETURN.0 as usize), LPARAM(0));
                        }
                    }
                }
            }
            Act::Play => {
                if let Some(f) = &self.film {
                    if self.times().2 { f.player.Pause()? } else { f.player.Play()? }
                }
            }
            Act::Seek => {}
        }
        d.paint();
        Ok(())
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, (x, _): (f32, f32), _: bool) -> Result<()> {
        if let (Act::Seek, Some(f)) = (a, &self.film) {
            let b = self.bar(d.size);
            let t = self.times().1 * ((x - b.x) / b.w).clamp(0.0, 1.0) as f64;
            f.player.PlaybackSession()?.SetPosition(windows::Foundation::TimeSpan { Duration: (t * 1e7) as i64 })?;
            d.paint();
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Drop => {
                if let Some((h, p)) = win::dropped().last().and_then(|p| peek::read(p)) {
                    self.from = h;
                    match p {
                        Some(p) => self.show(d, p),
                        None => self.leave(d),
                    }
                }
            }
            Ev::Wake => {
                let id = self.now.load(Ordering::SeqCst);
                while let Ok(m) = self.said.try_recv() {
                    match m {
                        Said::Thing(i, e, t) if i == id => self.arrive(d, e, t)?,
                        Said::Page(i, n, m) if i == id => {
                            self.pages.insert(n, m.bitmap());
                        }
                        Said::Gone(i, p) if i == id => {
                            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                            self.arrive(d, Entry { name, alias: None, path: p, dir: false, size: 0, time: 0, cloud: false, packed: true }, Thing::Plain(tr!("Não está mais aqui").into()))?;
                        }
                        _ => {}
                    }
                }
                while let Ok(a) = self.art.try_recv() {
                    let mine = self.e.as_ref().and_then(|e| art::job(e, 0)).is_some_and(|j| j.key == a.key);
                    if let (true, Some((w, h, px))) = (mine, a.image) {
                        self.icon = Some(Bitmap::new(w, h, px));
                    }
                }
                if self.film.is_some() && self.bad.swap(false, Ordering::SeqCst) {
                    self.hush();
                    self.thing = Some(Thing::Plain(tr!("O Windows não sabe tocar este arquivo").into()));
                    if let Some(j) = self.e.as_ref().and_then(|e| art::job(e, (256.0 * d.k) as i32)) {
                        self.studio.want(vec![j]);
                    }
                    self.place(d);
                }
                // O vídeo acabou de dizer de que tamanho é.
                if self.film.is_some() && matches!(self.thing, Some(Thing::Film)) {
                    self.place(d);
                    self.screen(d)?;
                }
                d.paint();
            }
            Ev::Timer(TICK) => {
                if self.e.is_some() {
                    let front = unsafe { GetForegroundWindow() };
                    if !cfg!(debug_assertions) && front != d.hwnd && front != self.from && !front.is_invalid() {
                        self.leave(d);
                    } else if self.film.is_some() {
                        d.paint();
                    }
                } else if self.away.elapsed().as_secs() > 600 {
                    d.quit();
                }
            }
            Ev::Key(k) => self.key(d, VIRTUAL_KEY(k))?,
            _ => {}
        }
        Ok(())
    }
}
fn film(d: &Desk<Look>) -> Result<(SpriteVisual, RectangleClip)> {
    let c = &d.gfx.compositor;
    let (v, clip) = (c.CreateSpriteVisual()?, c.CreateRectangleClip()?);
    let q = Vector2 { X: 14.0 * d.k, Y: 14.0 * d.k };
    clip.SetTopLeftRadius(q)?;
    clip.SetTopRightRadius(q)?;
    clip.SetBottomLeftRadius(q)?;
    clip.SetBottomRightRadius(q)?;
    v.SetClip(&clip)?;
    d.front.Children()?.InsertAtTop(&v)?;
    Ok((v, clip))
}
fn main() {
    // Sozinho não tem o que mostrar.
    if std::env::args_os().len() < 3 {
        return;
    }
    shell::run::<Look>();
}
