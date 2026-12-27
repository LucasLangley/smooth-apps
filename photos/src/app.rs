//! O programa: a foto na tela, a fileira de miniaturas, e o que o ponteiro e o teclado fazem.
use smooth_base::tr;
use crate::read::{self, Ask, Frame, Got, Px, Reader, Want};
use crate::view::{depth, Pose, View};
use smooth_base::art::{self, Key, Picture, Studio};
use smooth_base::files::{self, Entry, Sort};
use smooth_base::ground::ground;
use smooth_base::halo::Halo;
use smooth_base::theme::{self, Theme};
use smooth_base::win::{self, Cursor, Ev};
use smooth_base::{ops, style};
use smooth_compose::glass::{drive, fade, go, put, scale, ui_color};
use smooth_compose::{Align, Backdrop, Bitmap, Gfx, Glass, GlassStyle, Layer, Shape};
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

const BAR: f32 = win::CAPTION;
const PAD: f32 = 10.0;
/// A fileira: altura, e o espaço de cada miniatura.
const STRIP: f32 = 60.0;
const STEP: f32 = 52.0;
const THUMB: f32 = 44.0;
/// O lado de cada pedaço da foto em tamanho real.
const TILE: u32 = 1024;

const CLEAN: usize = 1;
const SHARP: usize = 2;
const TILES: usize = 3;
const REEL: usize = 4;
const IDLE: usize = 5;
const TIP: usize = 6;
const RETRY: usize = 7;
const FRESH: usize = 8;
const NOTE: usize = 9;

enum Msg {
    Photo(Got),
    Art(Picture),
    Listed(PathBuf, Vec<Entry>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Open,
    Other,
    Out,
    In,
    Real,
    Turn,
    Full,
    Prev,
    Next,
    Min,
    Max,
    Close,
}

/// Uma foto lida no tamanho em que cabe na janela.
struct Fit {
    size: (f32, f32),
    px: Rc<Bitmap>,
    clear: bool,
    moves: bool,
    time: u64,
}

/// A foto com mais detalhe, em pedaços que só são pintados quando aparecem.
struct Deep {
    by: u32,
    px: Px,
    root: ContainerVisual,
    tiles: HashMap<(u32, u32), Layer>,
}

/// A foto na tela. `root` desliza de uma para outra; `body` põe no lugar e no tamanho; `turn` gira.
struct Shown {
    path: PathBuf,
    time: u64,
    size: (f32, f32),
    turns: i32,
    root: ContainerVisual,
    _body: ContainerVisual,
    turn: ContainerVisual,
    fit: Layer,
    /// A largura do que está pintado em `fit`.
    wide: f32,
    clear: bool,
    deep: Option<Deep>,
    /// O detalhe anterior fica até o novo cobrir tudo.
    old: Option<Deep>,
    props: CompositionPropertySet,
    at: [Animated; 3],
    reel: Option<Receiver<Frame>>,
    square: bool,
}

impl Shown {
    fn new(gfx: &Rc<Gfx>, path: PathBuf, f: &Fit, radius: f32, home: Pose) -> Result<Shown> {
        let c = &gfx.compositor;
        let props = c.CreatePropertySet()?;
        for (n, v) in [(h!("x"), home.x), (h!("y"), home.y), (h!("s"), home.s * 1000.0)] {
            props.InsertScalar(n, v)?;
        }
        let (root, body, turn) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        for (n, e) in [(h!("Offset"), h!("Vector3(p.x, p.y, 0)")), (h!("Scale"), h!("Vector3(p.s / 1000, p.s / 1000, 1)"))] {
            let x = c.CreateExpressionAnimationWithExpression(e)?;
            x.SetReferenceParameter(h!("p"), &props)?;
            body.StartAnimation(n, &x)?;
        }
        root.Children()?.InsertAtTop(&body)?;
        body.Children()?.InsertAtTop(&turn)?;
        let fit = gfx.layer()?;
        turn.Children()?.InsertAtTop(&fit.visual)?;
        let at = [home.x, home.y, home.s * 1000.0].map(Animated::new);
        let mut s = Shown { path, time: f.time, size: f.size, turns: 0, root, _body: body, turn, fit, wide: 0.0, clear: f.clear, deep: None, old: None, props, at, reel: None, square: false };
        s.paint(&f.px, radius)?;
        if f.moves {
            s.reel = Some(read::reel(&s.path));
        }
        Ok(s)
    }
    fn place(&self, v: &Visual, w: f32, h: f32) -> Result<()> {
        v.SetOffset(Vector3 { X: -self.size.0 / 2.0, Y: -self.size.1 / 2.0, Z: 0.0 })?;
        v.SetScale(Vector3 { X: self.size.0 / w, Y: self.size.1 / h, Z: 1.0 })
    }
    fn paint(&mut self, b: &Bitmap, radius: f32) -> Result<()> {
        let (w, h) = (b.w as f32, b.h as f32);
        // Ícones e desenhos pequenos ficam com os cantos que têm.
        let q = if self.clear || w.min(h) < 200.0 { 0.0 } else { radius };
        self.fit.paint(w, h, 1.0, |p| p.image(b, p.area(), q, 1.0))?;
        self.wide = w;
        self.place(&self.fit.visual.cast()?, w, h)
    }
    fn pose(&mut self, gfx: &Gfx, p: Pose, on: Option<Spring>) -> Result<()> {
        let now = Instant::now();
        for (i, (n, v)) in [(h!("x"), p.x), (h!("y"), p.y), (h!("s"), p.s * 1000.0)].into_iter().enumerate() {
            if on.is_none() || self.at[i].target() != v {
                drive(&gfx.compositor, &self.props, n, &mut self.at[i], v, on, now)?;
            }
        }
        Ok(())
    }
    fn target(&self) -> Pose {
        Pose { x: self.at[0].target(), y: self.at[1].target(), s: self.at[2].target() / 1000.0 }
    }
    fn now(&self) -> Pose {
        let t = Instant::now();
        Pose { x: self.at[0].value(t), y: self.at[1].value(t), s: self.at[2].value(t) / 1000.0 }
    }
    /// Bem de perto, cada ponto da foto é um quadrado nítido.
    fn grain(&mut self) -> Result<()> {
        let square = self.target().s >= 3.0;
        if square != self.square {
            self.square = square;
            self.each(|l| l.brush().SetBitmapInterpolationMode(grain(square)))?;
        }
        Ok(())
    }
    /// Inteira na tela, a foto já lida na medida basta; o detalhe fica guardado para o próximo zoom.
    fn detail(&self, on: bool) -> Result<()> {
        self.deep.iter().chain(&self.old).try_for_each(|d| d.root.SetIsVisible(on))
    }
    fn each(&self, f: impl Fn(&Layer) -> Result<()>) -> Result<()> {
        f(&self.fit)?;
        self.deep.iter().flat_map(|d| d.tiles.values()).try_for_each(f)
    }
}
fn grain(square: bool) -> CompositionBitmapInterpolationMode {
    if square { CompositionBitmapInterpolationMode::NearestNeighbor } else { CompositionBitmapInterpolationMode::Linear }
}

struct Hold {
    from: (f32, f32),
    pose: Pose,
    /// Com a foto inteira na tela, arrastar passa para outra.
    swipe: bool,
    trail: VecDeque<(Instant, f32, f32)>,
}

struct Chrome {
    card: Halo,
    dark: SpriteVisual,
    stage: ContainerVisual,
    clip: RectangleClip,
    message: Layer,
    glass: Glass,
    row: ContainerVisual,
    ring: Halo,
    arrows: [(Halo, Layer); 2],
    /// Por trás da barra em tela cheia.
    slab: Halo,
    hover: Halo,
    danger: Halo,
    bar: Layer,
    percent: Layer,
    tip: Layer,
}

struct Thumb {
    layer: Layer,
    key: Option<Key>,
    done: bool,
}

pub struct App {
    pub hwnd: HWND,
    /// Pediram a janela de escolher uma foto.
    pub choosing: bool,
    gfx: Rc<Gfx>,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    theme: Theme,
    ch: Chrome,
    k: f32,
    size: (f32, f32),
    max: bool,
    hits: Vec<(Rect, Act)>,
    hover: Option<Act>,
    pressed: Option<Act>,
    hold: Option<Hold>,
    mouse: Option<(f32, f32)>,
    /// A barra e a fileira estão à vista; em tela cheia elas se escondem.
    awake: bool,
    arrows: [bool; 2],
    note: Option<String>,

    list: Vec<Entry>,
    i: usize,
    /// Para que lado foi a última troca.
    way: f32,
    watch: u32,
    shown: Option<Shown>,
    leaving: Vec<(Shown, Instant)>,
    /// A foto cabe inteira e acompanha o tamanho da janela.
    fitted: bool,
    fits: HashMap<PathBuf, Option<Fit>>,
    thumbs: HashMap<usize, Thumb>,
    /// A fileira já tem um lugar; antes disso ela não desliza.
    rowed: bool,

    reader: Reader,
    studio: Studio,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

fn post(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(h as _)), win::WAKE, WPARAM(0), LPARAM(0));
    }
}
fn memory() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Smooth Photos").join("estado.txt"))
}
fn px(r: Rect, k: f32) -> RECT {
    RECT { left: (r.x * k) as i32, top: (r.y * k) as i32, right: (r.right() * k) as i32, bottom: (r.bottom() * k) as i32 }
}

/// Pergunta que foto abrir.
pub fn choose(h: HWND) -> Option<PathBuf> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let types = [COMDLG_FILTERSPEC { pszName: smooth_base::shell::wide(tr!("Fotos e imagens")), pszSpec: w!("*.jpg;*.jpeg;*.jpe;*.jfif;*.png;*.bmp;*.dib;*.gif;*.tif;*.tiff;*.ico;*.webp;*.heic;*.heif;*.avif;*.jxl") }];
        d.SetFileTypes(&types).ok()?;
        d.Show(Some(h)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = PathBuf::from(p.to_hstring().to_os_string());
        CoTaskMemFree(Some(p.0 as _));
        Some(path)
    }
}

impl Chrome {
    fn new(gfx: &Rc<Gfx>, root: &ContainerVisual, t: &Theme, k: f32, size: (f32, f32)) -> Result<Chrome> {
        let c = &gfx.compositor;
        let p = &t.pal;
        root.Children()?.RemoveAll()?;
        ground(gfx, root, t)?;
        let none = Color::WHITE.alpha(0.0);
        let halo = |q: f32, fill: Color, line: Color| Halo::new(gfx, q * k, fill, line);
        let dark = c.CreateSpriteVisual()?;
        dark.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        dark.SetBrush(&c.CreateColorBrushWithColor(ui_color(rgb(0)))?)?;
        dark.SetOpacity(0.0)?;
        let glass = Glass::new(gfx, (size.0 * k, size.1 * k))?;
        glass.over()?;
        glass.style(&GlassStyle::new(gfx, if t.glass { Backdrop::Live } else { Backdrop::Solid }, k, if p.dark { 0.8 } else { 0.4 })?, p)?;
        let float = p.solid.alpha(0.78);
        let arrow = |icon: char| -> Result<(Halo, Layer)> {
            let l = gfx.layer()?;
            l.paint(40.0, 40.0, k, |x| x.icon(icon, x.area(), 14.0, p.text))?;
            l.visual.SetOpacity(0.0)?;
            Ok((halo(20.0, float, p.line)?, l))
        };
        let ch = Chrome {
            card: halo(16.0, p.card.alpha(p.card.a * 0.62), p.line)?,
            dark,
            stage: c.CreateContainerVisual()?,
            clip: c.CreateRectangleClip()?,
            message: gfx.layer()?,
            glass,
            row: c.CreateContainerVisual()?,
            ring: halo(10.0, p.accent, none)?,
            arrows: [arrow('\u{E76B}')?, arrow('\u{E76C}')?],
            slab: halo(14.0, float, p.line)?,
            hover: halo(9.0, p.glow, none)?,
            danger: halo(9.0, rgb(0xe5484d), none)?,
            bar: gfx.layer()?,
            percent: gfx.layer()?,
            tip: gfx.layer()?,
        };
        ch.stage.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        ch.stage.SetClip(&ch.clip)?;
        ch.row.Children()?.InsertAtBottom(&ch.ring.visual)?;
        ch.glass.content.Children()?.InsertAtTop(&ch.row)?;
        ch.tip.visual.SetOpacity(0.0)?;
        let kids = root.Children()?;
        kids.InsertAtTop(&ch.card.visual)?;
        kids.InsertAtTop(&ch.dark)?;
        kids.InsertAtTop(&ch.stage)?;
        kids.InsertAtTop(&ch.message.visual)?;
        for (h, l) in &ch.arrows {
            kids.InsertAtTop(&h.visual)?;
            kids.InsertAtTop(&l.visual)?;
        }
        kids.InsertAtTop(&ch.glass.root)?;
        for v in [&ch.slab.visual, &ch.hover.visual, &ch.danger.visual, &ch.bar.visual, &ch.percent.visual, &ch.tip.visual] {
            kids.InsertAtTop(v)?;
        }
        Ok(ch)
    }
}

impl App {
    pub fn new(start: Option<PathBuf>) -> Result<App> {
        let saved = memory().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        let num = |k: &str, d: f32| saved.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).and_then(|v| v.parse().ok()).unwrap_or(d);
        let size = (num("largura", 1120.0).clamp(560.0, 4000.0), num("altura", 760.0).clamp(400.0, 3000.0));
        let hwnd = win::create(win::Kind { class: w!("SmoothPhotos"), title: smooth_base::shell::wide(tr!("Fotos")), size, min: (560.0, 400.0), pump: crate::pump })?;
        let gfx = Gfx::new()?;
        let theme = theme::read();
        gfx.shared.set_locale(smooth_base::lang::locale());
        gfx.shared.set_family(&theme.font);
        let target = unsafe { gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)? };
        let root = gfx.compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        target.SetRoot(&root)?;
        let k = win::scale(hwnd);
        let mut c = RECT::default();
        unsafe { GetClientRect(hwnd, &mut c)? };
        let size = (c.right as f32 / k, c.bottom as f32 / k);
        let ch = Chrome::new(&gfx, &root, &theme, k, size)?;
        let (tx, rx) = channel();
        let id = hwnd.0 as isize;
        let out = std::sync::Mutex::new(tx.clone());
        let reader = Reader::new(move |g| {
            let _ = out.lock().unwrap().send(Msg::Photo(g));
            post(id);
        });
        let out = std::sync::Mutex::new(tx.clone());
        let studio = Studio::new(move |p| {
            let _ = out.lock().unwrap().send(Msg::Art(p));
            post(id);
        });
        let mut a = App {
            hwnd,
            choosing: false,
            gfx,
            _target: target,
            root,
            theme,
            ch,
            k,
            size,
            max: false,
            hits: vec![],
            hover: None,
            pressed: None,
            hold: None,
            mouse: None,
            awake: true,
            arrows: [false; 2],
            note: None,
            list: vec![],
            i: 0,
            way: 0.0,
            watch: 0,
            shown: None,
            leaving: vec![],
            fitted: true,
            fits: HashMap::new(),
            thumbs: HashMap::new(),
            rowed: false,
            reader,
            studio,
            tx,
            rx,
        };
        a.frame();
        a.layout(None)?;
        if let Some(p) = start.and_then(|p| std::path::absolute(p).ok()) {
            a.open(&p)?;
        }
        unsafe {
            if !cfg!(test) {
                let _ = ShowWindow(hwnd, SW_SHOWDEFAULT);
            }
        }
        Ok(a)
    }
    pub fn save(&self) {
        let Some(f) = memory() else { return };
        // Maximizada ou em tela cheia, fica guardado o tamanho de antes.
        if self.max || win::is_full() {
            return;
        }
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, format!("largura={:.0}\naltura={:.0}\n", self.size.0, self.size.1));
    }
    /// Um erro ao desenhar quase sempre é a placa de vídeo que foi trocada: refaz tudo.
    pub fn trouble(&mut self) {
        if self.gfx.recover() {
            let _ = self.rebuild();
        }
    }
    fn frame(&self) {
        let p = &self.theme.pal;
        let c = p.solid.mix(if p.dark { Color::WHITE } else { Color::BLACK }, 0.14);
        let q = |v: f32| (v * 255.0) as u32;
        win::frame(self.hwnd, p.dark, q(c.b) << 16 | q(c.g) << 8 | q(c.r));
    }
    fn later(&self, id: usize, ms: u32) {
        unsafe {
            SetTimer(Some(self.hwnd), id, ms, None);
        }
    }

    // ---- medidas ---------------------------------------------------------------------------

    fn card(&self) -> Rect {
        if win::is_full() { rect(0.0, 0.0, self.size.0, self.size.1) } else { rect(PAD, BAR, self.size.0 - PAD * 2.0, self.size.1 - BAR - PAD) }
    }
    fn free(&self) -> Rect {
        let c = self.card();
        if win::is_full() {
            return c;
        }
        let mut f = c.inset(12.0, 12.0);
        if self.list.len() > 1 {
            f.h -= STRIP + 14.0;
        }
        f
    }
    fn strip(&self) -> Rect {
        let c = self.card();
        let w = (self.list.len() as f32 * STEP + 12.0).min(c.w - 48.0);
        rect((c.cx() - w / 2.0).round(), c.bottom() - STRIP - 14.0, w, STRIP)
    }
    /// Onde a fileira começa para a foto de agora ficar no meio, sem sobrar vão nas pontas.
    fn row_x(&self) -> f32 {
        let (r, all) = (self.strip(), self.list.len() as f32 * STEP);
        let (first, last) = (r.x + 6.0, r.right() - 6.0 - all);
        if last >= first { first } else { (r.cx() - (self.i as f32 + 0.5) * STEP).clamp(last, first) }
    }
    fn view(&self) -> Option<View> {
        let s = self.shown.as_ref()?;
        Some(self.view_of(s.size, s.turns))
    }
    fn view_of(&self, size: (f32, f32), turns: i32) -> View {
        View { area: self.card().scale(self.k), free: self.free().scale(self.k), size, turns }
    }

    // ---- desenho em volta ------------------------------------------------------------------

    fn rebuild(&mut self) -> Result<()> {
        self.leaving.clear();
        self.thumbs.clear();
        self.shown = None;
        self.hold = None;
        self.hover = None;
        self.rowed = false;
        self.arrows = [false; 2];
        self.awake = true;
        self.fits.clear();
        self.ch = Chrome::new(&self.gfx, &self.root, &self.theme, self.k, self.size)?;
        self.layout(None)?;
        self.ask();
        Ok(())
    }
    /// Põe tudo no lugar para o tamanho de agora.
    fn layout(&mut self, on: Option<Spring>) -> Result<()> {
        let k = self.k;
        self.max = unsafe { IsZoomed(self.hwnd).as_bool() };
        let full = win::is_full();
        let c = self.card();
        self.ch.card.go(c.scale(k), on, Duration::ZERO)?;
        fade(&self.ch.dark, None, if full { 1.0 } else { 0.0 }, self.theme.motion.content_in(), Duration::ZERO)?;
        let r = c.scale(k);
        self.ch.clip.SetLeft(r.x)?;
        self.ch.clip.SetTop(r.y)?;
        self.ch.clip.SetRight(r.right())?;
        self.ch.clip.SetBottom(r.bottom())?;
        let q = if full { 0.0 } else { 16.0 * k };
        let q = Vector2 { X: q, Y: q };
        self.ch.clip.SetTopLeftRadius(q)?;
        self.ch.clip.SetTopRightRadius(q)?;
        self.ch.clip.SetBottomLeftRadius(q)?;
        self.ch.clip.SetBottomRightRadius(q)?;
        self.ch.glass.resize_overlay(self.size.0 * k, self.size.1 * k)?;
        for (i, (h, l)) in self.ch.arrows.iter().enumerate() {
            let a = rect(if i == 0 { c.x + 16.0 } else { c.right() - 56.0 }, c.cy() - 20.0, 40.0, 40.0).scale(k);
            l.visual.SetOffset(Vector3 { X: a.x.round(), Y: a.y.round(), Z: 0.0 })?;
            if h.at().is_some() {
                h.go(a, None, Duration::ZERO)?;
            }
        }
        self.bar()?;
        self.fileira(on)?;
        if let Some(v) = self.view() {
            let fitted = self.fitted;
            let s = self.shown.as_mut().unwrap();
            let p = if fitted { v.home() } else { v.hold(s.target()) };
            s.pose(&self.gfx, p, on)?;
            s.grain()?;
            self.percent()?;
            self.tiles()?;
        }
        self.later(SHARP, 160);
        Ok(())
    }

    /// O que dizer no lugar da foto.
    fn message(&self) -> Option<(char, &'static str, &'static str, Act)> {
        match self.list.get(self.i) {
            None => Some(('\u{E91B}', tr!("Nenhuma foto aberta"), tr!("Abrir foto"), Act::Open)),
            Some(e) => matches!(self.fits.get(&e.path), Some(None)).then_some(('\u{E7BA}', tr!("Não consegui mostrar esta imagem"), tr!("Abrir com outro programa"), Act::Other)),
        }
    }
    fn arrow(&self, i: usize) -> Rect {
        let c = self.card();
        rect(if i == 0 { c.x + 16.0 } else { c.right() - 56.0 }, c.cy() - 20.0, 40.0, 40.0)
    }

    /// A barra de cima, a mensagem e onde se pode clicar.
    fn bar(&mut self) -> Result<()> {
        let k = self.k;
        let pal = self.theme.pal;
        let w = self.size.0;
        let full = win::is_full();
        let mut hits: Vec<(Rect, Act)> = vec![];
        let (name, about) = match self.list.get(self.i) {
            Some(e) => {
                let mut v = vec![];
                if self.list.len() > 1 {
                    v.push(tr!("{} de {}", self.i + 1, self.list.len()));
                }
                if let Some(Some(f)) = self.fits.get(&e.path) {
                    v.push(format!("{} × {}", f.size.0, f.size.1));
                }
                v.push(files::size(e.size));
                v.push(files::when(e.time));
                v.retain(|s| !s.is_empty());
                (e.name.clone(), v.join("  ·  "))
            }
            None => (tr!("Fotos").into(), String::new()),
        };
        let about = self.note.clone().unwrap_or(about);
        let photo = self.shown.is_some();
        let max = self.max;
        let mut real = None;
        self.ch.bar.paint(w, BAR, k, |p| {
            let mut x = w - PAD - 34.0;
            let mut put = |p: &mut smooth_compose::Painter, x: f32, icon: char, size: f32, act: Act, on: bool| {
                let r = rect(x, 11.0, 34.0, 34.0);
                p.icon(icon, r, size, if on { pal.dim } else { pal.faint.alpha(pal.faint.a * 0.5) });
                if on {
                    hits.push((r, act));
                }
            };
            let square = if max { '\u{E923}' } else { '\u{E922}' };
            put(p, x, '\u{E8BB}', 10.0, Act::Close, true);
            if !full {
                x -= 36.0;
                put(p, x, square, 10.0, Act::Max, true);
                x -= 36.0;
                put(p, x, '\u{E921}', 10.0, Act::Min, true);
            }
            x -= 12.0;
            p.fill(rect(x + 5.0, 19.0, 1.0, 18.0), 0.0, pal.line);
            x -= 36.0;
            put(p, x, if full { '\u{E73F}' } else { '\u{E740}' }, 14.0, Act::Full, true);
            x -= 36.0;
            put(p, x, '\u{E7AD}', 14.0, Act::Turn, photo);
            x -= 36.0;
            put(p, x, '\u{E8A3}', 14.0, Act::In, photo);
            x -= 56.0;
            real = photo.then_some(rect(x + 2.0, 11.0, 52.0, 34.0));
            x -= 36.0;
            put(p, x, '\u{E71F}', 14.0, Act::Out, photo);
            x -= 36.0;
            put(p, x, '\u{E8E5}', 14.0, Act::Open, true);
            p.icon('\u{E91B}', rect(18.0, 16.0, 24.0, 24.0), 16.0, pal.accent);
            let room = x - 48.0 - 12.0;
            if about.is_empty() {
                p.text(&name, rect(48.0, 16.0, room, 24.0), style(15.0, 650, pal.text, Align::Left));
            } else {
                p.text(&name, rect(48.0, 9.0, room, 22.0), style(14.0, 620, pal.text, Align::Left));
                p.text(&about, rect(48.0, 30.0, room, 17.0), style(11.5, 400, pal.dim, Align::Left));
            }
        })?;
        hits.extend(real.map(|r| (r, Act::Real)));
        let say = self.message();
        let card = self.card();
        let m = card.center(380.0, 170.0);
        self.ch.message.visual.SetIsVisible(say.is_some())?;
        if let Some((icon, text, button, act)) = say {
            self.ch.message.paint(m.w, m.h, k, |p| {
                p.icon(icon, rect(0.0, 0.0, m.w, 52.0), 38.0, pal.faint);
                p.text(text, rect(0.0, 66.0, m.w, 26.0), style(15.0, 600, pal.text, Align::Center));
                let bw = p.measure(button, 13.0, 600) + 36.0;
                let b = rect((m.w - bw) / 2.0, 112.0, bw, 36.0);
                p.fill(b, 11.0, pal.accent);
                p.text(button, b, style(13.0, 600, pal.on_accent, Align::Center));
                hits.push((b.offset(m.x, m.y), act));
            })?;
            self.ch.message.visual.SetOffset(Vector3 { X: (m.x * k).round(), Y: (m.y * k).round(), Z: 0.0 })?;
        }
        if full && self.awake {
            self.ch.slab.go(rect(8.0, 6.0, w - 16.0, 44.0).scale(k), None, Duration::ZERO)?;
        } else {
            self.ch.slab.hide(Duration::ZERO)?;
        }
        let in_bar = hits.iter().filter(|h| h.0.y < BAR && h.1 != Act::Max).map(|h| px(h.0, k)).collect();
        win::spots(in_bar, hits.iter().find(|h| h.1 == Act::Max).map(|h| px(h.0, k)).unwrap_or_default());
        self.hits = hits;
        unsafe {
            let t = if self.list.is_empty() { tr!("Fotos").to_string() } else { tr!("{} - Fotos", name) };
            let _ = SetWindowTextW(self.hwnd, &HSTRING::from(t));
        }
        let over = self.hover.take();
        self.over(over.filter(|a| self.hits.iter().any(|h| h.1 == *a)))?;
        self.percent()
    }
    fn percent(&mut self) -> Result<()> {
        let at = self.hits.iter().find(|h| h.1 == Act::Real).map(|h| h.0);
        self.ch.percent.visual.SetIsVisible(at.is_some())?;
        let (Some(r), Some(s)) = (at, &self.shown) else { return Ok(()) };
        let s = s.target().s * 100.0;
        let text = if s < 10.0 { format!("{s:.1}%").replace('.', smooth_base::lang::comma()) } else { format!("{s:.0}%") };
        let dim = self.theme.pal.dim;
        self.ch.percent.paint(r.w, r.h, self.k, |p| p.text(&text, p.area(), style(12.0, 550, dim, Align::Center)))?;
        self.ch.percent.visual.SetOffset(Vector3 { X: (r.x * self.k).round(), Y: (r.y * self.k).round(), Z: 0.0 })
    }

    /// A fileira de miniaturas: o vidro, o lugar dela e o que falta pedir.
    fn fileira(&mut self, on: Option<Spring>) -> Result<()> {
        let k = self.k;
        let n = self.list.len();
        if n < 2 {
            self.ch.glass.hide()?;
            self.rowed = false;
            return Ok(());
        }
        let r = self.strip();
        self.ch.glass.move_to(Shape { rect: r.scale(k), radius: 16.0 * k }, on.filter(|_| self.rowed))?;
        if !self.ch.glass.visible() {
            self.ch.glass.show()?;
        }
        let x = self.row_x();
        let m = self.theme.motion;
        put(&self.ch.row, h!("Offset.Y"), (r.y * k).round())?;
        go(&self.ch.row, h!("Offset.X"), None, (x * k).round(), on.filter(|_| self.rowed), Duration::ZERO)?;
        let ring = rect(self.i as f32 * STEP + 2.0, 6.0, STEP - 4.0, STEP - 4.0);
        self.ch.ring.go(ring.scale(k), on.filter(|_| self.rowed), Duration::ZERO)?;
        self.rowed = true;

        // Só existem as miniaturas à vista e algumas dos lados.
        let first = ((r.x - x) / STEP) as isize - 4;
        let last = ((r.right() - x) / STEP) as isize + 4;
        let (first, last) = (first.max(0) as usize, (last as usize).min(n - 1));
        let away = |i: usize| i + 16 < first || i > last + 16;
        let kids = self.ch.row.Children()?;
        for i in self.thumbs.keys().copied().filter(|i| away(*i)).collect::<Vec<_>>() {
            if let Some(t) = self.thumbs.remove(&i) {
                kids.Remove(&t.layer.visual)?;
            }
        }
        let (solid, track) = (self.theme.pal.solid, self.theme.pal.track);
        for i in first..=last {
            if let std::collections::hash_map::Entry::Vacant(v) = self.thumbs.entry(i) {
                let layer = self.gfx.layer()?;
                layer.paint(THUMB, THUMB, k, |p| [solid, track].into_iter().for_each(|c| p.fill(p.area(), 8.0, c)))?;
                layer.visual.SetOffset(Vector3 { X: ((i as f32 * STEP + 4.0) * k).round(), Y: (8.0 * k).round(), Z: 0.0 })?;
                layer.visual.SetOpacity(if i == self.i { 1.0 } else { 0.62 })?;
                kids.InsertAtTop(&layer.visual)?;
                v.insert(Thumb { layer, key: None, done: false });
            }
        }
        for (i, t) in &self.thumbs {
            fade(&t.layer.visual, None, if *i == self.i { 1.0 } else { 0.62 }, m.content_in(), Duration::ZERO)?;
        }
        self.want_thumbs();
        Ok(())
    }
    fn want_thumbs(&mut self) {
        let mut v: Vec<(usize, art::Job)> = vec![];
        let side = (THUMB * self.k * 1.4).max(96.0) as i32;
        for (i, t) in self.thumbs.iter_mut().filter(|t| !t.1.done) {
            if let Some(j) = self.list.get(*i).and_then(|e| art::job(e, side)) {
                t.key = Some(j.key.clone());
                v.push((i.abs_diff(self.i), j));
            }
        }
        v.sort_by_key(|x| x.0);
        self.studio.want(v.into_iter().map(|x| x.1).collect());
    }

    fn over(&mut self, act: Option<Act>) -> Result<()> {
        let m = self.theme.motion;
        let (ch, t) = (&self.ch, m.content_in());
        // Os botões da mensagem já têm cor.
        match act.and_then(|a| self.hits.iter().find(|h| h.1 == a)).filter(|h| h.0.y < BAR) {
            Some(h) if h.1 == Act::Close => {
                ch.hover.hide(t)?;
                ch.danger.go(h.0.scale(self.k), None, t)?;
            }
            Some(h) => {
                ch.danger.hide(t)?;
                ch.hover.go(h.0.scale(self.k), m.follow(), t)?;
            }
            None => {
                ch.hover.hide(t)?;
                ch.danger.hide(t)?;
            }
        }
        if self.hover != act {
            self.hover = act;
            fade(&self.ch.tip.visual, None, 0.0, m.content_out(), Duration::ZERO)?;
            if act.is_some() {
                self.later(TIP, 550);
            }
        }
        Ok(())
    }
    /// O nome do botão sob o ponteiro, depois de um instante parado.
    fn tip(&mut self) -> Result<()> {
        let Some(h) = self.hover.and_then(|a| self.hits.iter().find(|h| h.1 == a)).filter(|h| h.0.y < BAR) else { return Ok(()) };
        let (text, keys) = match h.1 {
            Act::Open => (tr!("Abrir foto"), "Ctrl+O"),
            Act::Out => (tr!("Diminuir"), "−"),
            Act::In => (tr!("Aumentar"), "+"),
            Act::Real if self.fitted => (tr!("Tamanho real"), "1"),
            Act::Real => (tr!("Ver inteira"), "0"),
            Act::Turn => (tr!("Girar só na tela"), "R"),
            Act::Full if win::is_full() => (tr!("Sair da tela cheia"), "Esc"),
            Act::Full => (tr!("Tela cheia"), "F"),
            _ => return Ok(()),
        };
        let (k, pal, r) = (self.k, self.theme.pal, h.0);
        let fonts = &self.gfx.shared;
        let (a, b) = (fonts.measure(text, 12.0, 500, None).0, fonts.measure(keys, 11.0, 450, None).0);
        let w = (a + b + 34.0).ceil();
        self.ch.tip.paint(w, 28.0, k, |p| {
            p.fill(p.area(), 9.0, pal.solid.alpha(0.96));
            p.stroke(p.area(), 9.0, 1.0, pal.line);
            p.text(text, rect(11.0, 0.0, a + 4.0, 28.0), style(12.0, 500, pal.text, Align::Left));
            p.text(keys, rect(w - b - 13.0, 0.0, b + 4.0, 28.0), style(11.0, 450, pal.dim, Align::Left));
        })?;
        let x = (r.cx() - w / 2.0).clamp(8.0, self.size.0 - w - 8.0);
        self.ch.tip.visual.SetOffset(Vector3 { X: (x * k).round(), Y: ((r.bottom() + 8.0) * k).round(), Z: 0.0 })?;
        fade(&self.ch.tip.visual, Some(0.0), 1.0, self.theme.motion.popover(), Duration::ZERO)
    }
    fn say(&mut self, s: &str) -> Result<()> {
        self.note = Some(s.into());
        self.later(NOTE, 2200);
        self.bar()
    }

    /// Mostra ou esconde a barra e a fileira.
    fn wake(&mut self, on: bool) -> Result<()> {
        if win::is_full() {
            self.later(IDLE, 1800);
        }
        win::cursor(if !on { Cursor::Hidden } else if self.hold.is_some() { Cursor::Carry } else { Cursor::Arrow });
        if self.awake == on {
            return Ok(());
        }
        self.awake = on;
        let m = self.theme.motion;
        let (to, t) = if on { (1.0, m.content_in()) } else { (0.0, m.content_in() * 2) };
        for v in [&self.ch.bar.visual, &self.ch.percent.visual] {
            fade(v, None, to, t, Duration::ZERO)?;
        }
        fade(&self.ch.glass.root, None, to, t, Duration::ZERO)?;
        if on && win::is_full() {
            self.ch.slab.go(rect(8.0, 6.0, self.size.0 - 16.0, 44.0).scale(self.k), None, t)?;
        } else {
            self.ch.slab.hide(t)?;
        }
        if !on {
            self.over(None)?;
            self.point_arrows(None)?;
        }
        Ok(())
    }
    /// As setas aparecem quando o ponteiro chega perto dos lados.
    fn point_arrows(&mut self, at: Option<(f32, f32)>) -> Result<()> {
        let c = self.card();
        let near = |i: usize| {
            let more = if i == 0 { self.i > 0 } else { self.i + 1 < self.list.len() };
            let r = if i == 0 { rect(c.x, c.y, 130.0, c.h) } else { rect(c.right() - 130.0, c.y, 130.0, c.h) };
            more && self.hold.is_none() && at.is_some_and(|(x, y)| r.contains(x, y) && !self.strip().contains(x, y))
        };
        let want = [near(0), near(1)];
        let (m, k) = (self.theme.motion, self.k);
        for (i, on) in want.into_iter().enumerate() {
            if on == self.arrows[i] {
                continue;
            }
            let (h, l) = &self.ch.arrows[i];
            if on { h.go(self.arrow(i).scale(k), None, m.content_in())? } else { h.hide(m.content_in())? }
            fade(&l.visual, None, if on { 1.0 } else { 0.0 }, m.content_in(), Duration::ZERO)?;
        }
        self.arrows = want;
        Ok(())
    }

    // ---- fotos -----------------------------------------------------------------------------

    pub fn open(&mut self, p: &Path) -> Result<()> {
        ops::unwatch(std::mem::take(&mut self.watch));
        self.fits.clear();
        self.clear_row()?;
        let dir = if p.is_dir() { p } else { p.parent().unwrap_or(p) }.to_path_buf();
        self.list = if p.is_dir() {
            Self::photos(&dir, None)
        } else {
            // Um caminho que não existe também aparece, com a mensagem de erro.
            vec![files::one(p).unwrap_or_else(|| Entry { packed: false, alias: None, name: p.file_name().unwrap_or_default().to_string_lossy().into_owned(), path: p.into(), dir: false, size: 0, time: 0, cloud: false })]
        };
        self.i = 0;
        self.way = 0.0;
        self.watch = ops::watch(self.hwnd, &dir);
        self.look();
        self.show()
    }
    fn clear_row(&mut self) -> Result<()> {
        let kids = self.ch.row.Children()?;
        for (_, t) in self.thumbs.drain() {
            kids.Remove(&t.layer.visual)?;
        }
        Ok(())
    }
    /// As fotos da pasta, na ordem dos nomes. `keep` fica mesmo que não pareça uma foto.
    fn photos(dir: &Path, keep: Option<&Path>) -> Vec<Entry> {
        let mut v = files::list(dir).unwrap_or_default();
        v.retain(|e| !e.dir && (e.photo() || Some(e.path.as_path()) == keep));
        files::sort(&mut v, Sort::Name, false);
        v
    }
    /// Lê a pasta sem segurar a janela.
    fn look(&self) {
        let Some(p) = self.list.get(self.i).map(|e| e.path.clone()) else { return };
        let (tx, h) = (self.tx.clone(), self.hwnd.0 as isize);
        std::thread::spawn(move || {
            let v = Self::photos(p.parent().unwrap_or(&p), Some(&p));
            let _ = tx.send(Msg::Listed(p, v));
            post(h);
        });
    }
    fn listed(&mut self, of: PathBuf, v: Vec<Entry>) -> Result<()> {
        // Enquanto a pasta era lida, já se foi para outra foto dela, ou para outra pasta.
        let Some(here) = self.list.get(self.i).map(|e| e.path.clone()) else { return Ok(()) };
        if here.parent() != of.parent() || v == self.list {
            return Ok(());
        }
        let found = v.iter().position(|e| e.path == here);
        if v.is_empty() || found.is_none() && self.list.len() == 1 {
            return Ok(());
        }
        self.clear_row()?;
        // Se a foto sumiu da pasta, a que ocupou o lugar dela aparece.
        self.i = found.unwrap_or(self.i.min(v.len() - 1));
        self.fits.retain(|p, f| v.iter().any(|e| e.path == *p && f.as_ref().is_some_and(|f| f.time == e.time)));
        self.list = v;
        self.rowed = false;
        if found.is_some() {
            self.layout(self.theme.motion.follow())?;
            self.ask();
            Ok(())
        } else {
            self.show()
        }
    }
    /// Vai para a foto `self.i`, já ou assim que ela for lida.
    fn show(&mut self) -> Result<()> {
        self.fitted = true;
        self.hold = None;
        win::cursor(Cursor::Arrow);
        self.fits.retain(|p, _| self.list.iter().skip(self.i.saturating_sub(2)).take(5).any(|e| e.path == *p));
        let ready = self.list.get(self.i).and_then(|e| self.fits.get(&e.path)).is_some();
        if ready {
            self.swap()?;
        }
        self.bar()?;
        self.fileira(self.theme.motion.follow())?;
        self.point_arrows(self.mouse.filter(|_| self.awake))?;
        self.ask();
        Ok(())
    }
    fn step(&mut self, by: isize) -> Result<()> {
        let n = self.list.len() as isize;
        let to = (self.i as isize + by).clamp(0, (n - 1).max(0)) as usize;
        if to == self.i {
            // No fim da fileira, a foto só dá um tranco.
            if let Some(s) = &self.shown {
                let from = if by > 0 { -26.0 } else { 26.0 } * self.k;
                go(&s.root, h!("Offset.X"), Some(from), 0.0, self.theme.motion.bounce(), Duration::ZERO)?;
            }
            return Ok(());
        }
        self.way = if to > self.i { 1.0 } else { -1.0 };
        self.i = to;
        self.show()
    }
    /// Troca a foto na tela pela que já foi lida.
    fn swap(&mut self) -> Result<()> {
        let Some(e) = self.list.get(self.i) else { return Ok(()) };
        let m = self.theme.motion;
        let far = self.card().w * 0.32 * self.k * self.way;
        let t = m.content_in();
        if let Some(old) = self.shown.take() {
            go(&old.root, h!("Offset.X"), None, -far, m.follow(), Duration::ZERO)?;
            fade(&old.root, None, 0.0, t, Duration::ZERO)?;
            self.leaving.push((old, Instant::now() + t + Duration::from_millis(60)));
            self.later(CLEAN, 60);
        }
        let Some(Some(f)) = self.fits.get(&e.path) else { return Ok(()) };
        let q = if win::is_full() { 0.0 } else { 10.0 * self.k };
        let s = Shown::new(&self.gfx, e.path.clone(), f, q, self.view_of(f.size, 0).home())?;
        self.fitted = true;
        self.ch.stage.Children()?.InsertAtTop(&s.root)?;
        fade(&s.root, Some(0.0), 1.0, t, Duration::ZERO)?;
        if self.way == 0.0 {
            let c = self.card().scale(self.k);
            s.root.SetCenterPoint(Vector3 { X: c.cx(), Y: c.cy(), Z: 0.0 })?;
            scale(&s.root, Some(0.94), 1.0, m.panel(), Duration::ZERO)?;
        } else {
            go(&s.root, h!("Offset.X"), Some(far), 0.0, m.follow(), Duration::ZERO)?;
        }
        if s.reel.is_some() {
            self.later(REEL, 10);
        }
        self.shown = Some(s);
        Ok(())
    }

    fn needs(&self, e: &Entry, room: (f32, f32)) -> bool {
        match self.fits.get(&e.path) {
            None => true,
            Some(None) => false,
            Some(Some(f)) => {
                let w = (f.size.0 * read::fit_scale(f.size.0, f.size.1, room.0, room.1)).round();
                f.time != e.time || w != f.px.w as f32
            }
        }
    }
    /// Pede o que falta: a foto de agora, o detalhe dela, e as vizinhas para a troca ser na hora.
    fn ask(&mut self) {
        let Some(e) = self.list.get(self.i) else { return };
        let free = self.free().scale(self.k);
        let cell = 10.0 * self.k;
        let mut v = vec![];
        let fit = |e: &Entry, r: (f32, f32)| Ask::new(e, Want::Fit(r.0 as u32, r.1 as u32), cell);
        let on = self.shown.as_ref().filter(|s| s.path == e.path);
        let room = on.and_then(|_| self.view()).map_or((free.w, free.h), |v| v.room());
        if self.needs(e, (room.0.floor(), room.1.floor())) {
            v.push(fit(e, room));
        }
        if let Some(s) = on.filter(|s| !self.fitted && s.reel.is_none() && s.wide < s.size.0) {
            let z = s.target().s;
            let by = depth(z);
            if z * s.size.0 > s.wide * 1.02 && s.deep.as_ref().is_none_or(|d| d.by > by) {
                v.push(Ask::new(e, Want::Deep(by), cell / (self.view().unwrap().fit() * s.size.0)));
            }
        }
        let sides = if self.way < 0.0 { [-1, 1] } else { [1, -1] };
        for d in sides {
            // Uma foto que está só na nuvem seria baixada; essa espera ser aberta.
            if let Some(e) = self.i.checked_add_signed(d).and_then(|i| self.list.get(i)).filter(|e| !e.cloud) {
                if self.needs(e, (free.w.floor(), free.h.floor())) {
                    v.push(fit(e, (free.w, free.h)));
                }
            }
        }
        self.reader.want(v);
    }
    fn got(&mut self, g: Got) -> Result<()> {
        let Some(e) = self.list.iter().find(|e| e.path == g.ask.path && e.time == g.ask.time) else { return Ok(()) };
        let here = self.list.get(self.i).is_some_and(|x| x.path == e.path);
        match g.ask.want {
            Want::Fit(..) => {
                let f = g.photo.ok().map(|p| Fit { size: (p.w as f32, p.h as f32), clear: p.clear, moves: p.moves, time: g.ask.time, px: Bitmap::new(p.px.w, p.px.h, p.px.bgra) });
                self.fits.insert(g.ask.path.clone(), f);
                if !here {
                    return Ok(());
                }
                let q = if win::is_full() { 0.0 } else { 10.0 * self.k };
                let f = self.fits[&g.ask.path].as_ref();
                match (&mut self.shown, f) {
                    // A mesma foto, agora na medida nova da janela.
                    (Some(s), Some(f)) if s.path == g.ask.path && s.time == f.time => {
                        if s.reel.is_none() {
                            s.paint(&f.px, q)?;
                        }
                        Ok(())
                    }
                    (s, _) => {
                        if s.as_ref().is_some_and(|s| s.path == g.ask.path) {
                            self.way = 0.0;
                        }
                        self.swap()?;
                        self.bar()
                    }
                }
            }
            Want::Deep(_) => {
                let (Some(s), Ok(p)) = (self.shown.as_mut().filter(|s| s.path == g.ask.path && s.time == g.ask.time), g.photo) else { return Ok(()) };
                let root = self.gfx.compositor.CreateContainerVisual()?;
                // Sem suavizar as bordas não aparecem linhas entre os pedaços.
                root.SetBorderMode(CompositionBorderMode::Hard)?;
                s.place(&root.cast()?, p.px.w as f32, p.px.h as f32)?;
                s.turn.Children()?.InsertAtTop(&root)?;
                // O lido pode ser menor que o pedido, se a foto for enorme; não adianta pedir de novo.
                let Want::Deep(by) = g.ask.want else { return Ok(()) };
                if let Some(old) = s.old.take() {
                    s.turn.Children()?.Remove(&old.root)?;
                }
                s.old = s.deep.replace(Deep { by, px: p.px, root, tiles: HashMap::new() });
                self.tiles()
            }
        }
    }
    /// Pinta os pedaços que aparecem, um pouco por vez para a janela não engasgar.
    fn tiles(&mut self) -> Result<()> {
        let Some(v) = self.view() else { return Ok(()) };
        let s = self.shown.as_mut().unwrap();
        let (a, b, square) = (v.shown(s.target()), v.shown(s.now()), s.square);
        let Some(d) = &mut s.deep else { return Ok(()) };
        let start = Instant::now();
        let (w, h) = (d.px.w, d.px.h);
        let (cols, rows) = (w.div_ceil(TILE), h.div_ceil(TILE));
        let mut left = false;
        for r in [a, b] {
            let span = |from: f32, len: f32, side: u32, n: u32| ((from * side as f32) as u32 / TILE).min(n - 1)..=(((from + len) * side as f32) as u32 / TILE).min(n - 1);
            for y in span(r.y, r.h, h, rows) {
                for x in span(r.x, r.w, w, cols) {
                    if d.tiles.contains_key(&(x, y)) {
                        continue;
                    }
                    if start.elapsed().as_millis() > 9 {
                        left = true;
                        continue;
                    }
                    let (px, py) = (x * TILE, y * TILE);
                    // Um ponto a mais, por baixo do vizinho.
                    let (tw, th) = ((TILE + 1).min(w - px), (TILE + 1).min(h - py));
                    let line = |r: u32| ((py + r) as usize * w as usize + px as usize) * 4;
                    let bits = (0..th).flat_map(|r| &d.px.bgra[line(r)..][..tw as usize * 4]).copied().collect();
                    let b = Bitmap::new(tw, th, bits);
                    let l = self.gfx.layer()?;
                    l.paint(tw as f32, th as f32, 1.0, |p| p.image_fit(&b, p.area(), 1.0))?;
                    l.brush().SetBitmapInterpolationMode(grain(square))?;
                    l.visual.SetOffset(Vector3 { X: px as f32, Y: py as f32, Z: 0.0 })?;
                    d.root.Children()?.InsertAtTop(&l.visual)?;
                    d.tiles.insert((x, y), l);
                }
            }
        }
        if left {
            self.later(TILES, 10);
        } else if let Some(old) = s.old.take() {
            s.turn.Children()?.Remove(&old.root)?;
        }
        Ok(())
    }
    fn next_frame(&mut self) -> Result<()> {
        let Some(s) = &mut self.shown else { return Ok(()) };
        let Some(r) = &s.reel else { return Ok(()) };
        if unsafe { IsIconic(self.hwnd).as_bool() } {
            self.later(REEL, 300);
            return Ok(());
        }
        match r.try_recv() {
            Ok(mut f) => {
                if s.clear {
                    read::plate(&mut f.px, 10.0);
                }
                let b = Bitmap::new(f.px.w, f.px.h, f.px.bgra);
                s.paint(&b, 0.0)?;
                self.later(REEL, f.ms.max(10));
            }
            Err(TryRecvError::Empty) => self.later(REEL, 10),
            Err(TryRecvError::Disconnected) => s.reel = None,
        }
        Ok(())
    }

    // ---- zoom ------------------------------------------------------------------------------

    /// Põe a foto numa pose; sem pose, inteira no meio.
    fn pose(&mut self, p: Option<Pose>, on: Option<Spring>) -> Result<()> {
        let Some(v) = self.view() else { return Ok(()) };
        self.fitted = p.is_none();
        let s = self.shown.as_mut().unwrap();
        s.pose(&self.gfx, p.unwrap_or_else(|| v.home()), on)?;
        s.grain()?;
        if self.fitted {
            unsafe { SetTimer(Some(self.hwnd), SHARP, 420, None) };
        } else {
            s.detail(true)?;
        }
        self.percent()?;
        self.ask();
        self.tiles()
    }
    /// `at` em pixels da janela.
    fn zoom(&mut self, at: Option<(f32, f32)>, to: impl Fn(f32) -> f32) -> Result<()> {
        let (Some(v), Some(s)) = (self.view(), &self.shown) else { return Ok(()) };
        let from = s.target();
        let at = at.unwrap_or(v.area.center_point());
        self.pose(v.zoom(from, at, to(from.s)), self.theme.motion.feedback())
    }
    /// Alterna entre inteira e tamanho real.
    fn toggle(&mut self, at: Option<(f32, f32)>) -> Result<()> {
        let Some(v) = self.view() else { return Ok(()) };
        if !self.fitted {
            return self.pose(None, self.theme.motion.retreat());
        }
        // Se inteira já é quase o tamanho real, aproxima mais.
        let to = if v.fit() > 0.75 { v.fit() * 2.0 } else { 1.0 };
        let from = self.shown.as_ref().unwrap().target();
        self.pose(v.zoom(from, at.unwrap_or(v.area.center_point()), to), self.theme.motion.retreat())
    }
    fn turn(&mut self, by: i32) -> Result<()> {
        let on = self.theme.motion.panel();
        let Some(s) = &mut self.shown else { return Ok(()) };
        s.turns += by;
        go(&s.turn, h!("RotationAngleInDegrees"), None, s.turns as f32 * 90.0, on, Duration::ZERO)?;
        self.pose(None, on)?;
        self.later(SHARP, 200);
        Ok(())
    }

    // ---- o que se faz ----------------------------------------------------------------------

    fn act(&mut self, a: Act) -> Result<()> {
        match a {
            Act::Open => {
                self.choosing = true;
                Ok(())
            }
            Act::Other => {
                if let Some(p) = self.list.get(self.i).map(|e| e.path.clone()) {
                    std::thread::spawn(move || unsafe {
                        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
                        files::open(&p);
                        CoUninitialize();
                    });
                }
                Ok(())
            }
            Act::Out => self.zoom(None, |s| s / 1.5),
            Act::In => self.zoom(None, |s| s * 1.5),
            Act::Real => self.toggle(None),
            Act::Turn => self.turn(1),
            Act::Full => self.full(!win::is_full()),
            Act::Prev => self.step(-1),
            Act::Next => self.step(1),
            Act::Min => {
                let _ = unsafe { ShowWindow(self.hwnd, SW_MINIMIZE) };
                Ok(())
            }
            Act::Max => {
                let _ = unsafe { ShowWindow(self.hwnd, if self.max { SW_RESTORE } else { SW_MAXIMIZE }) };
                Ok(())
            }
            Act::Close => {
                unsafe { PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))? };
                Ok(())
            }
        }
    }
    fn full(&mut self, on: bool) -> Result<()> {
        win::full(self.hwnd, on);
        self.over(None)?;
        self.wake(true)?;
        self.measure()?;
        self.layout(None)
    }
    fn measure(&mut self) -> Result<()> {
        let mut c = RECT::default();
        unsafe { GetClientRect(self.hwnd, &mut c)? };
        self.size = (c.right as f32 / self.k, c.bottom as f32 / self.k);
        Ok(())
    }

    fn find(&self, x: f32, y: f32) -> Option<Act> {
        if !self.awake {
            return None;
        }
        if let Some(h) = self.hits.iter().find(|h| h.0.contains(x, y)) {
            return Some(h.1);
        }
        (0..2).find(|i| self.arrows[*i] && self.arrow(*i).inset(-6.0, -6.0).contains(x, y)).map(|i| [Act::Prev, Act::Next][i])
    }
    fn on_strip(&self, x: f32, y: f32) -> bool {
        self.awake && self.list.len() > 1 && self.strip().contains(x, y)
    }

    fn down(&mut self, x: f32, y: f32, double: bool) -> Result<()> {
        self.wake(true)?;
        if let Some(a) = self.find(x, y) {
            self.pressed = Some(a);
            if let Some(i) = [Act::Prev, Act::Next].iter().position(|b| *b == a) {
                self.ch.arrows[i].0.squeeze(2.0 * self.k, self.theme.motion.feedback())?;
            } else {
                self.ch.hover.squeeze(1.5 * self.k, self.theme.motion.feedback())?;
            }
            return Ok(());
        }
        if self.on_strip(x, y) {
            let i = ((x - self.row_x()) / STEP).floor();
            if i >= 0.0 && (i as usize) < self.list.len() && i as usize != self.i {
                return self.step(i as isize - self.i as isize);
            }
            return Ok(());
        }
        // Em tela cheia a barra flutua sobre a foto; clicar nela não é clicar na foto.
        if !self.card().contains(x, y) || y < BAR && win::is_full() {
            return Ok(());
        }
        let at = (x * self.k, y * self.k);
        if double {
            return self.toggle(Some(at));
        }
        if let Some(s) = &mut self.shown {
            // Segurar a foto no meio de um movimento para ela onde está.
            let p = if self.fitted { s.target() } else { s.now() };
            if !self.fitted {
                s.pose(&self.gfx, p, None)?;
            }
            self.hold = Some(Hold { from: at, pose: p, swipe: self.fitted, trail: VecDeque::from([(Instant::now(), at.0, at.1)]) });
            self.point_arrows(None)?;
        }
        Ok(())
    }
    fn drag(&mut self, x: f32, y: f32) -> Result<()> {
        let at = (x * self.k, y * self.k);
        let Some(v) = self.view() else { return Ok(()) };
        let more = [self.i > 0, self.i + 1 < self.list.len()];
        let (Some(h), Some(s)) = (&mut self.hold, &mut self.shown) else { return Ok(()) };
        let now = Instant::now();
        h.trail.push_back((now, at.0, at.1));
        while h.trail.len() > 2 && now - h.trail[0].0 > Duration::from_millis(90) {
            h.trail.pop_front();
        }
        let (dx, dy) = (at.0 - h.from.0, at.1 - h.from.1);
        if h.swipe {
            // Sem outra foto para aquele lado, resiste.
            let free = more[(dx < 0.0) as usize];
            return put(&s.root, h!("Offset.X"), if free { dx } else { dx * 0.25 });
        }
        if dx.hypot(dy) > 4.0 {
            win::cursor(Cursor::Carry);
        }
        s.pose(&self.gfx, v.soft(Pose { x: h.pose.x + dx, y: h.pose.y + dy, s: h.pose.s }), None)?;
        self.tiles()
    }
    fn release(&mut self, x: f32, y: f32) -> Result<()> {
        win::cursor(Cursor::Arrow);
        let Some(h) = self.hold.take() else { return Ok(()) };
        let m = self.theme.motion;
        let at = (x * self.k, y * self.k);
        let (t0, x0, y0) = h.trail[0];
        let t = t0.elapsed().as_secs_f32().max(0.008);
        // Parada antes de soltar, não leva impulso.
        let (vx, vy) = if t > 0.16 { (0.0, 0.0) } else { ((at.0 - x0) / t, (at.1 - y0) / t) };
        if h.swipe {
            let dx = at.0 - h.from.0;
            let far = self.card().w * self.k * 0.14;
            let to: isize = if dx.abs() > far || dx.abs() > 24.0 * self.k && vx.abs() > 700.0 * self.k && vx * dx > 0.0 { if dx < 0.0 { 1 } else { -1 } } else { 0 };
            if to != 0 && self.i.checked_add_signed(to).is_some_and(|i| i < self.list.len()) {
                return self.step(to);
            }
            if let Some(s) = self.shown.as_ref().filter(|_| dx != 0.0) {
                go(&s.root, h!("Offset.X"), None, 0.0, m.panel(), Duration::ZERO)?;
            }
            return Ok(());
        }
        let Some(v) = self.view() else { return Ok(()) };
        let s = self.shown.as_mut().unwrap();
        // Solta com impulso, a foto desacelera sozinha; na beira, volta.
        let glide = Spring::new(8.0, 1.0);
        let p = s.now();
        let now = Instant::now();
        let to = v.hold(Pose { x: p.x + vx / glide.omega, y: p.y + vy / glide.omega, s: p.s });
        if m.reduced {
            s.pose(&self.gfx, to, None)?;
        } else {
            s.at[0].kick(now, vx);
            s.at[1].kick(now, vy);
            s.pose(&self.gfx, to, Some(glide))?;
        }
        self.tiles()
    }
    fn key(&mut self, key: u16) -> Result<()> {
        let k = VIRTUAL_KEY(key);
        if win::held(VK_CONTROL) {
            return match k {
                VK_O => self.act(Act::Open),
                VK_W => self.act(Act::Close),
                VK_C => match self.list.get(self.i).map(|e| e.path.clone()) {
                    Some(p) if ops::put(std::slice::from_ref(&p), false).is_ok() => self.say(tr!("Arquivo copiado")),
                    _ => Ok(()),
                },
                _ => Ok(()),
            };
        }
        let last = self.list.len() as isize - 1;
        match k {
            VK_LEFT | VK_PRIOR | VK_BACK => self.step(-1),
            VK_RIGHT | VK_NEXT | VK_SPACE => self.step(1),
            VK_HOME if self.i > 0 => self.step(-(self.i as isize)),
            VK_END if (self.i as isize) < last => self.step(last - self.i as isize),
            VK_ADD | VK_OEM_PLUS | VK_UP => self.act(Act::In),
            VK_SUBTRACT | VK_OEM_MINUS | VK_DOWN => self.act(Act::Out),
            VK_0 | VK_NUMPAD0 => self.pose(None, self.theme.motion.retreat()),
            VK_1 | VK_NUMPAD1 => self.zoom(None, |_| 1.0),
            VK_R => self.turn(if win::held(VK_SHIFT) { -1 } else { 1 }),
            VK_F | VK_F11 | VK_RETURN => self.act(Act::Full),
            VK_ESCAPE if win::is_full() => self.full(false),
            VK_ESCAPE => self.act(Act::Close),
            _ => Ok(()),
        }
    }

    fn mail(&mut self) -> Result<()> {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Photo(g) => self.got(g)?,
                Msg::Listed(of, v) => self.listed(of, v)?,
                Msg::Art(p) => {
                    let Some(t) = self.thumbs.values_mut().find(|t| t.key.as_ref() == Some(&p.key)) else { continue };
                    if let Some((w, h, bits)) = p.image {
                        let b = Bitmap::new(w, h, bits);
                        let pal = self.theme.pal;
                        t.layer.paint(THUMB, THUMB, self.k, |q| {
                            // Fechado por trás, para a cor da escolhida não atravessar.
                            q.fill(q.area(), 8.0, pal.solid);
                            q.fill(q.area(), 8.0, pal.track);
                            if p.thumb {
                                q.image(&b, q.area(), 8.0, 1.0);
                            } else {
                                q.image_fit(&b, q.area().inset(10.0, 10.0), 1.0);
                            }
                        })?;
                    }
                    t.done = !p.pending;
                    if p.pending {
                        self.later(RETRY, 900);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn handle(&mut self, e: Ev) -> Result<()> {
        let k = self.k;
        let dip = |x: i32, y: i32| (x as f32 / k, y as f32 / k);
        match e {
            Ev::Move(x, y) => {
                let at = dip(x, y);
                // Esconder a barra faz o Windows repetir o último movimento.
                if self.mouse.replace(at) == Some(at) {
                    return Ok(());
                }
                self.wake(true)?;
                if self.hold.is_some() {
                    return self.drag(at.0, at.1);
                }
                if self.pressed.is_some() {
                    return Ok(());
                }
                self.point_arrows(Some(at))?;
                self.over(self.find(at.0, at.1))
            }
            Ev::Leave => {
                self.mouse = None;
                if self.hold.is_none() {
                    self.over(None)?;
                    self.point_arrows(None)?;
                }
                Ok(())
            }
            Ev::Down(x, y) | Ev::Double(x, y) => {
                let at = dip(x, y);
                self.mouse = Some(at);
                self.down(at.0, at.1, matches!(e, Ev::Double(..)))
            }
            Ev::Up(x, y) => {
                let (x, y) = dip(x, y);
                self.release(x, y)?;
                let Some(a) = self.pressed.take() else { return Ok(()) };
                self.ch.hover.squeeze(0.0, self.theme.motion.bounce())?;
                self.ch.arrows.iter().try_for_each(|(h, _)| h.squeeze(0.0, self.theme.motion.bounce()))?;
                if self.find(x, y) == Some(a) {
                    self.act(a)?;
                }
                Ok(())
            }
            Ev::Lost => {
                if let (Some(h), Some(s)) = (&self.hold, &self.shown) {
                    if h.swipe {
                        go(&s.root, h!("Offset.X"), None, 0.0, self.theme.motion.panel(), Duration::ZERO)?;
                    }
                }
                (self.hold, self.pressed) = (None, None);
                win::cursor(Cursor::Arrow);
                Ok(())
            }
            Ev::Wheel(d, x, y) => {
                if self.hold.is_some() {
                    return Ok(());
                }
                let at = dip(x, y);
                if self.on_strip(at.0, at.1) {
                    return self.step(if d > 0 { -1 } else { 1 });
                }
                self.zoom(Some((x as f32, y as f32)), |s| s * (d as f32 / 120.0 * 0.24).exp())
            }
            Ev::Side(back) => self.step(if back { -1 } else { 1 }),
            Ev::Key(c) => self.key(c),
            Ev::Size(w, h) => {
                let s = (w as f32 / k, h as f32 / k);
                if s == self.size && self.max == unsafe { IsZoomed(self.hwnd).as_bool() } {
                    return Ok(());
                }
                self.size = s;
                self.layout(None)
            }
            Ev::Dpi(d) => {
                self.k = d as f32 / 96.0;
                self.measure()?;
                self.rebuild()
            }
            Ev::Settings => {
                let t = theme::read();
                if t.pal == self.theme.pal && t.motion == self.theme.motion && t.glass == self.theme.glass && t.font == self.theme.font {
                    return Ok(());
                }
                self.gfx.shared.set_family(&t.font);
                self.theme = t;
                self.frame();
                self.rebuild()
            }
            Ev::Display => {
                if self.gfx.recover() {
                    return self.rebuild();
                }
                Ok(())
            }
            Ev::Changed => {
                self.later(FRESH, 250);
                Ok(())
            }
            Ev::Wake => self.mail(),
            Ev::MaxHover(on) => {
                if !on && self.hover != Some(Act::Max) {
                    return Ok(());
                }
                self.over(on.then_some(Act::Max))
            }
            Ev::MaxClick => self.act(Act::Max),
            Ev::Timer(id) => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), id);
                }
                match id {
                    CLEAN => {
                        let now = Instant::now();
                        let kids = self.ch.stage.Children()?;
                        for (s, _) in self.leaving.iter().filter(|l| l.1 <= now) {
                            kids.Remove(&s.root)?;
                        }
                        self.leaving.retain(|l| l.1 > now);
                        if !self.leaving.is_empty() {
                            self.later(CLEAN, 60);
                        }
                    }
                    SHARP => {
                        if let Some(s) = self.shown.as_ref().filter(|_| self.fitted) {
                            s.detail(false)?;
                        }
                        self.ask();
                    }
                    TILES => self.tiles()?,
                    REEL => self.next_frame()?,
                    IDLE if win::is_full() => {
                        let busy = self.hold.is_some() || self.pressed.is_some() || self.shown.is_none() || self.mouse.is_some_and(|(x, y)| self.find(x, y).is_some() || self.on_strip(x, y));
                        if busy { self.later(IDLE, 1800) } else { self.wake(false)? }
                    }
                    TIP => self.tip()?,
                    RETRY => self.want_thumbs(),
                    FRESH => self.look(),
                    NOTE => {
                        self.note = None;
                        self.bar()?;
                    }
                    _ => {}
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}
