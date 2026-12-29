//! O esqueleto de um programa: janela, barra, botões que brilham, conteúdo que rola, menus,
//! perguntas, dicas e o que fica guardado. Cada programa diz só o que desenha e o que faz.
use crate::lang::t;
use crate::tr;
use crate::field::Field;
use crate::ground::ground;
use crate::halo::Halo;
use crate::menu::{Menu, Row};
use crate::theme::{self, Theme};
use crate::win::{self, Cursor, Ev};
use crate::{ops, style};
use smooth_compose::glass::{fade, go, put, ui_color};
use smooth_compose::parts::Caret;
use smooth_compose::{Align, Backdrop, Gfx, Glass, GlassStyle, Layer, Painter, Shape};
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::{rgb, Color, Palette};
use smooth_shapes::{rect, Rect};
use std::any::Any;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

pub const BAR: f32 = win::CAPTION;
pub const PAD: f32 = 10.0;

const CLEAN: usize = 1;
const NOTE: usize = 2;
const TIP: usize = 3;
/// Daqui em diante os cronômetros são do programa.
pub const MINE: usize = 100;

pub struct About {
    pub class: &'static str,
    pub name: &'static str,
    /// Pasta dentro de `%LOCALAPPDATA%`.
    pub folder: &'static str,
    pub icon: char,
    pub size: (f32, f32),
    pub min: (f32, f32),
}

pub trait Program: Sized + 'static {
    type Act: Copy + PartialEq + 'static;
    const ABOUT: About;
    /// Sem moldura nem fundo: só o que o programa desenha, sobre o que estiver atrás.
    const BARE: bool = false;
    fn new(d: &mut Desk<Self>) -> Result<Self>;
    /// Desenha a janela toda e diz onde se pode clicar.
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Self::Act>);
    fn act(&mut self, d: &mut Desk<Self>, a: Self::Act) -> Result<()>;
    /// O que a moldura não tratou: teclas, roda, cliques fora de botões, cronômetros.
    fn event(&mut self, _d: &mut Desk<Self>, _e: Ev) -> Result<()> {
        Ok(())
    }
    /// Segurando um botão feito com `Ui::drag`; `end` quando solta.
    fn drag(&mut self, _d: &mut Desk<Self>, _a: Self::Act, _at: (f32, f32), _end: bool) -> Result<()> {
        Ok(())
    }
    /// Mudou o tamanho. `fresh`: também as cores ou a placa de vídeo, e o que é próprio se refaz.
    fn placed(&mut self, _d: &mut Desk<Self>, _fresh: bool) -> Result<()> {
        Ok(())
    }
    /// A parte que rola: onde aparece e a altura toda.
    fn body(&mut self, _size: (f32, f32)) -> Option<(Rect, f32)> {
        None
    }
    fn draw_body(&mut self, _p: &mut Painter, _ui: &mut Ui<Self::Act>) {}
    /// Se pode fechar já.
    fn closing(&mut self, _d: &mut Desk<Self>) -> bool {
        true
    }
    /// Só para quem é `BARE`: se `draw` não tem nada a desenhar agora.
    fn blank(&self) -> bool {
        false
    }
    /// O que guardar para a próxima vez.
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![]
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Glow(f32),
    /// Já tem cor própria, ou não se destaca.
    Still,
    Text,
    Quit,
}
#[derive(Clone, Copy, PartialEq)]
enum What<A> {
    Min,
    Max,
    Quit,
    Mine(A),
}
#[derive(Clone, Copy)]
struct Hit<A> {
    r: Rect,
    what: What<A>,
    way: Way,
    drag: bool,
    tip: &'static str,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Plain,
    Accent,
    Red,
}

/// O que o programa usa para desenhar: as cores, o tamanho e os lugares clicáveis.
pub struct Ui<A> {
    pub pal: Palette,
    pub size: (f32, f32),
    /// Na barra, o espaço livre entre o nome e os botões da janela.
    pub bar: Rect,
    /// Onde pisca o cursor de texto.
    pub caret: Option<Rect>,
    /// O aviso de agora (`say`), para quem não tem a barra em que ele aparece.
    pub said: Option<String>,
    hits: Vec<Hit<A>>,
}
impl<A: Copy> Ui<A> {
    fn push(&mut self, r: Rect, a: A, way: Way, drag: bool, tip: &'static str) {
        self.hits.push(Hit { r, what: What::Mine(a), way, drag, tip });
    }
    pub fn hit(&mut self, r: Rect, a: A) {
        self.push(r, a, Way::Glow(10.0), false, "");
    }
    pub fn round(&mut self, r: Rect, radius: f32, a: A) {
        self.push(r, a, Way::Glow(radius), false, "");
    }
    pub fn still(&mut self, r: Rect, a: A) {
        self.push(r, a, Way::Still, false, "");
    }
    pub fn drag(&mut self, r: Rect, a: A) {
        self.push(r, a, Way::Still, true, "");
    }
    /// Um botão que também se arrasta: `Program::drag` recebe tudo, até o clique parado.
    pub fn pull(&mut self, r: Rect, radius: f32, a: A) {
        self.push(r, a, Way::Glow(radius), true, "");
    }
    /// Um botão qualquer que explica o que faz.
    pub fn push_tip(&mut self, r: Rect, a: A, tip: &'static str) {
        self.push(r, a, Way::Glow(10.0), false, tip);
    }
    /// Um campo de texto: o ponteiro vira a barrinha, e arrastar marca.
    pub fn text(&mut self, r: Rect, a: A) {
        self.push(r, a, Way::Text, true, "");
    }
    /// Um botão só com o desenho; o nome aparece quando o ponteiro para em cima.
    pub fn icon(&mut self, p: &Painter, r: Rect, glyph: char, on: bool, tip: &'static str, a: A) {
        if on {
            p.fill(r, 10.0, self.pal.accent.alpha(0.22));
        }
        p.icon(glyph, r, 14.0, if on { self.pal.accent } else { self.pal.text });
        self.push(r, a, Way::Glow(10.0), false, tip);
    }
    pub fn button(&mut self, p: &Painter, r: Rect, text: &str, tone: Tone, a: A) {
        paint_button(p, &self.pal, r, text, tone);
        self.push(r, a, Way::Glow(11.0), false, "");
    }
    /// Uma escolha entre poucas, lado a lado.
    pub fn choice(&mut self, p: &Painter, r: Rect, all: &[(&str, A)], on: usize) {
        p.fill(r, 11.0, self.pal.well);
        p.stroke(r, 11.0, 1.0, self.pal.line);
        let w = (r.w - 6.0) / all.len() as f32;
        for (i, (s, a)) in all.iter().enumerate() {
            let c = rect(r.x + 3.0 + i as f32 * w, r.y + 3.0, w, r.h - 6.0);
            if i == on {
                p.fill(c, 9.0, self.pal.raised);
            }
            p.text(s, c, style(12.5, if i == on { 600 } else { 500 }, if i == on { self.pal.text } else { self.pal.dim }, Align::Center));
            self.hit(c, *a);
        }
    }
    pub fn switch(&mut self, p: &Painter, x: f32, y: f32, on: bool, a: A) {
        let r = rect(x, y, 44.0, 24.0);
        p.fill(r, 12.0, if on { self.pal.accent } else { self.pal.track });
        p.stroke(r, 12.0, 1.0, self.pal.line);
        p.circle(if on { r.right() - 12.0 } else { r.x + 12.0 }, r.cy(), 8.0, if on { self.pal.on_accent } else { self.pal.dim });
        self.still(r, a);
    }
    /// Um valor de 0 a 1 que se arrasta; `at` diz quanto é em cada ponto.
    pub fn slider(&mut self, p: &Painter, r: Rect, v: f32, a: A) {
        let v = v.clamp(0.0, 1.0);
        let y = r.cy();
        p.fill(rect(r.x, y - 2.5, r.w, 5.0), 2.5, self.pal.track);
        p.fill(rect(r.x, y - 2.5, r.w * v, 5.0), 2.5, self.pal.accent);
        p.circle(r.x + r.w * v, y, 8.0, self.pal.accent);
        p.circle(r.x + r.w * v, y, 3.5, self.pal.on_accent);
        self.drag(r.inset(-8.0, 0.0), a);
    }
    pub fn card(&self, p: &Painter, r: Rect) {
        p.fill(r, 16.0, self.pal.card.alpha(self.pal.card.a * 0.62));
        p.stroke(r, 16.0, 1.0, self.pal.line);
    }
    /// Um campo de uma linha com o desenho dele. Devolve onde começa o texto.
    #[allow(clippy::too_many_arguments)]
    pub fn field(&mut self, p: &mut Painter, r: Rect, glyph: char, hint: &str, f: &Field, focus: bool, a: A) -> f32 {
        let pal = self.pal;
        p.fill(r, 11.0, pal.well);
        p.stroke(r, 11.0, if focus { 1.4 } else { 1.0 }, if focus { pal.accent.alpha(0.85) } else { pal.line });
        let left = if glyph == '\0' { 12.0 } else { 34.0 };
        if glyph != '\0' {
            p.icon(glyph, rect(r.x + 8.0, r.y, 22.0, r.h), 13.0, pal.dim);
        }
        let t = rect(r.x + left, r.y, r.w - left - 10.0, r.h);
        let (mut caret, mut from) = (t.x, t.x);
        if f.is_empty() {
            p.text(hint, t, style(13.0, 400, pal.faint, Align::Left));
        } else {
            (caret, from) = crate::field::text_field(p, f, t, 400, &pal, false);
        }
        if focus {
            self.caret = Some(rect(caret, r.cy() - 9.0, 1.4, 18.0));
        }
        self.text(r, a);
        from
    }
}
fn paint_button(p: &Painter, pal: &Palette, r: Rect, text: &str, tone: Tone) {
    let (back, ink) = match tone {
        Tone::Plain => (pal.track, pal.text),
        Tone::Accent => (pal.accent, pal.on_accent),
        Tone::Red => (rgb(0xd93d42), Color::WHITE),
    };
    p.fill(r, 11.0, back);
    p.text(text, r, style(13.0, 600, ink, Align::Center));
}

/// Um botão de uma pergunta. Sem ação, só fecha.
pub struct Reply<A> {
    pub text: &'static str,
    pub tone: Tone,
    pub act: Option<A>,
}
struct Ask<A> {
    glass: Glass,
    _layer: Layer,
    hits: Vec<(Rect, Option<A>)>,
    title: String,
    body: String,
    replies: Vec<Reply<A>>,
}

/// Uma superfície com o brilho que segue o ponteiro.
struct Face<A> {
    layer: Layer,
    glow: [Halo; 3],
    danger: Halo,
    hits: Vec<Hit<A>>,
}
/// Que trecho de uma lista desenhar: o que se vê, com folga dos dois lados, e o caminho até lá se ela ainda anda.
fn slice(to: f32, now: f32, high: f32, tall: f32, k: f32) -> (f32, f32) {
    let long = tall.min(high * 4.0).clamp(1.0, 15000.0 / k);
    let near = (now - to).clamp(-high * 0.9, high * 0.9);
    let from = to + (near + high - long) / 2.0;
    // Em pontos inteiros da tela, para o texto não borrar.
    ((from.clamp(0.0, (tall - long).max(0.0)) * k).floor() / k, long)
}
const ROUND: [f32; 3] = [10.0, 14.0, 20.0];
impl<A: Copy + PartialEq> Face<A> {
    fn new(gfx: &Rc<Gfx>, t: &Theme, k: f32, into: &ContainerVisual) -> Result<Face<A>> {
        let none = Color::WHITE.alpha(0.0);
        let g = |r: f32| Halo::new(gfx, r * k, t.pal.glow, none);
        let f = Face { layer: gfx.layer()?, glow: [g(ROUND[0])?, g(ROUND[1])?, g(ROUND[2])?], danger: Halo::new(gfx, 9.0 * k, rgb(0xe5484d), none)?, hits: vec![] };
        let c = into.Children()?;
        c.InsertAtTop(&f.danger.visual)?;
        c.InsertAtTop(&f.layer.visual)?;
        for h in &f.glow {
            c.InsertAtTop(&h.visual)?;
        }
        Ok(f)
    }
    fn light(&self, h: Option<&Hit<A>>, t: &Theme, k: f32) -> Result<()> {
        let time = t.motion.content_in();
        let on = match h.map(|h| (h.r, h.way)) {
            Some((r, Way::Glow(q))) => ROUND.iter().position(|x| *x >= q - 1.5).or(Some(2)).map(|i| (i, r)),
            Some((r, Way::Quit)) => {
                self.danger.go(r.scale(k), None, time)?;
                None
            }
            _ => None,
        };
        if !h.is_some_and(|h| h.way == Way::Quit) {
            self.danger.hide(time)?;
        }
        for (i, g) in self.glow.iter().enumerate() {
            match on {
                Some((j, r)) if i == j => g.go(r.scale(k), t.motion.follow(), time)?,
                _ => g.hide(time)?,
            }
        }
        Ok(())
    }
}

type After<P> = Box<dyn FnOnce(&mut P, &mut Desk<P>) -> Result<()>>;
type Modal<P> = Box<dyn FnOnce(HWND) -> After<P>>;

/// A mesa em que o programa trabalha.
pub struct Desk<P: Program> {
    pub hwnd: HWND,
    pub gfx: Rc<Gfx>,
    pub theme: Theme,
    pub k: f32,
    /// Sem escala.
    pub size: (f32, f32),
    /// Numa janela que cobre várias telas, a parte em que a pessoa está.
    pub place: Option<Rect>,
    pub max: bool,
    /// Para o que o programa quiser mover por conta própria: atrás e na frente do desenho.
    pub back: ContainerVisual,
    pub front: ContainerVisual,
    pub title: String,
    pub sub: String,
    /// Largura que o programa quer livre na barra; o nome encolhe para dar lugar.
    pub free: f32,
    pub mouse: Option<(f32, f32)>,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    mid: ContainerVisual,
    /// O desenho está escondido, com `conceal`.
    pub hidden: bool,
    /// O que `over` dizia da última vez que o programa soube.
    covered: Option<Rect>,
    face: Face<P::Act>,
    inner: Face<P::Act>,
    hold: ContainerVisual,
    clip: RectangleClip,
    scroller: ContainerVisual,
    view: Option<(Rect, f32)>,
    scroll: Animated,
    rail: Halo,
    /// Segurando a barra de rolagem: a que distância do topo dela.
    grip: Option<f32>,
    caret: Caret,
    dim: SpriteVisual,
    tip: Layer,
    over: Option<What<P::Act>>,
    pressed: Option<Hit<P::Act>>,
    note: Option<String>,
    menu: Option<Menu<P::Act>>,
    ask: Option<Ask<P::Act>>,
    closing: Vec<(ContainerVisual, Box<dyn Any>, Instant)>,
    modal: Option<Modal<P>>,
    dirty: bool,
    /// Que trecho da parte que rola está desenhado: onde começa e quanto mede.
    leap: Option<f32>,
    told: f32,
    /// O conteúdo também anda para os lados: Shift com a roda vai para o programa.
    pub wide: bool,
    slice: (f32, f32),
    quit: bool,
    /// A janela começa escondida; quem a mostra é o programa.
    pub late: bool,
    /// Um painel que aparece por cima e some quando se clica fora: sem nome nem botões de janela.
    pub panel: bool,
    store: bool,
    saved: BTreeMap<String, String>,
}

struct Parts<A> {
    back: ContainerVisual,
    mid: ContainerVisual,
    front: ContainerVisual,
    face: Face<A>,
    inner: Face<A>,
    hold: ContainerVisual,
    clip: RectangleClip,
    scroller: ContainerVisual,
    rail: Halo,
    caret: Caret,
    dim: SpriteVisual,
    tip: Layer,
}
fn parts<A: Copy + PartialEq>(gfx: &Rc<Gfx>, root: &ContainerVisual, t: &Theme, k: f32, bare: bool) -> Result<Parts<A>> {
    let c = &gfx.compositor;
    root.Children()?.RemoveAll()?;
    if !bare {
        ground(gfx, root, t)?;
    }
    let full = || -> Result<ContainerVisual> {
        let v = c.CreateContainerVisual()?;
        v.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        root.Children()?.InsertAtTop(&v)?;
        Ok(v)
    };
    let back = full()?;
    let mid = full()?;
    let face = Face::new(gfx, t, k, &mid)?;
    let hold = full()?;
    let clip = c.CreateRectangleClip()?;
    hold.SetClip(&clip)?;
    let scroller = c.CreateContainerVisual()?;
    hold.Children()?.InsertAtTop(&scroller)?;
    let inner = Face::new(gfx, t, k, &scroller)?;
    let front = full()?;
    let none = Color::WHITE.alpha(0.0);
    let rail = Halo::new(gfx, 3.0 * k, t.pal.faint.alpha(t.pal.faint.a * 0.7), none)?;
    let caret = Caret::new(gfx, t.pal.accent)?;
    caret.visual.SetIsVisible(false)?;
    let dim = c.CreateSpriteVisual()?;
    dim.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
    dim.SetBrush(&c.CreateColorBrushWithColor(ui_color(rgb(0)))?)?;
    dim.SetOpacity(0.0)?;
    let tip = gfx.layer()?;
    tip.visual.SetOpacity(0.0)?;
    let kids = root.Children()?;
    kids.InsertAtTop(&rail.visual)?;
    kids.InsertAtTop(&caret.visual)?;
    kids.InsertAtTop(&tip.visual)?;
    kids.InsertAtTop(&dim)?;
    Ok(Parts { back, mid, front, face, inner, hold, clip, scroller, rail, caret, dim, tip })
}

pub fn folder(name: &str) -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(name))
}
fn px(r: Rect, k: f32) -> RECT {
    RECT { left: (r.x * k) as i32, top: (r.y * k) as i32, right: (r.right() * k) as i32, bottom: (r.bottom() * k) as i32 }
}
pub fn wide(s: &str) -> PCWSTR {
    // Vive até o programa fechar.
    PCWSTR(Box::leak(s.encode_utf16().chain([0]).collect::<Vec<u16>>().into_boxed_slice()).as_ptr())
}

impl<P: Program> Desk<P> {
    fn new() -> Result<Desk<P>> {
        let a = P::ABOUT;
        let saved: BTreeMap<String, String> = folder(a.folder)
            .and_then(|f| std::fs::read_to_string(f.join("estado.txt")).ok())
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
            .collect();
        let num = |k: &str, d: f32, min: f32| saved.get(k).and_then(|v| v.parse().ok()).unwrap_or(d).clamp(min, 6000.0);
        let size = (num("largura", a.size.0, a.min.0), num("altura", a.size.1, a.min.1));
        let hwnd = win::create(win::Kind { class: wide(a.class), title: wide(t(a.name)), size, min: a.min, pump })?;
        let gfx = Gfx::new()?;
        let theme = theme::read();
        gfx.shared.set_locale(crate::lang::locale());
        gfx.shared.set_family(&theme.font);
        let target = unsafe { gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)? };
        let root = gfx.compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        target.SetRoot(&root)?;
        let k = win::scale(hwnd);
        let q = parts(&gfx, &root, &theme, k, P::BARE)?;
        let mut d = Desk {
            hwnd,
            gfx,
            theme,
            k,
            size: (0.0, 0.0),
            place: None,
            max: false,
            back: q.back,
            front: q.front,
            title: t(a.name).into(),
            sub: String::new(),
            free: 0.0,
            mouse: None,
            _target: target,
            root,
            mid: q.mid,
            hidden: false,
            covered: None,
            face: q.face,
            inner: q.inner,
            hold: q.hold,
            clip: q.clip,
            scroller: q.scroller,
            view: None,
            scroll: Animated::new(0.0),
            rail: q.rail,
            grip: None,
            caret: q.caret,
            dim: q.dim,
            tip: q.tip,
            over: None,
            pressed: None,
            note: None,
            menu: None,
            ask: None,
            closing: vec![],
            modal: None,
            dirty: true,
            slice: (0.0, 0.0),
            leap: None,
            told: 0.0,
            wide: false,
            quit: false,
            late: false,
            panel: false,
            store: false,
            saved,
        };
        d.frame();
        d.measure()?;
        Ok(d)
    }
    fn frame(&self) {
        if P::BARE {
            return;
        }
        let p = &self.theme.pal;
        let c = p.solid.mix(if p.dark { Color::WHITE } else { Color::BLACK }, 0.14);
        let q = |v: f32| (v * 255.0) as u32;
        win::frame(self.hwnd, p.dark, q(c.b) << 16 | q(c.g) << 8 | q(c.r));
    }
    fn measure(&mut self) -> Result<()> {
        let mut c = RECT::default();
        unsafe { GetClientRect(self.hwnd, &mut c)? };
        self.size = (c.right as f32 / self.k, c.bottom as f32 / self.k);
        if self.panel {
            win::spots(vec![], RECT::default());
        }
        self.max = unsafe { IsZoomed(self.hwnd).as_bool() };
        Ok(())
    }
    /// O que ficou guardado da última vez.
    pub fn saved(&self, k: &str) -> Option<&str> {
        self.saved.get(k).map(|s| s.as_str())
    }
    /// Desenha de novo assim que terminar o que está fazendo.
    pub fn paint(&mut self) {
        self.dirty = true;
    }
    pub fn timer(&self, id: usize, ms: u32) {
        unsafe {
            SetTimer(Some(self.hwnd), id, ms, None);
        }
    }
    pub fn stop(&self, id: usize) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), id);
        }
    }
    /// Para outra thread avisar que terminou: chega como `Ev::Wake`.
    pub fn bell(&self) -> impl Fn() + Send + Sync + Clone + 'static {
        let h = self.hwnd.0 as isize;
        move || unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), win::WAKE, WPARAM(0), LPARAM(0));
        }
    }
    /// Onde avisos, perguntas e menus cabem: a janela toda, a não ser que ela cubra várias telas.
    fn room(&self) -> Rect {
        self.place.unwrap_or(rect(0.0, 0.0, self.size.0, self.size.1))
    }
    /// Uma mensagem curta no lugar do subtítulo.
    pub fn say(&mut self, s: impl Into<String>) {
        self.note = Some(s.into());
        self.timer(NOTE, 4200);
        self.dirty = true;
    }
    /// Grava já o que `Program::keep` diz, sem esperar fechar.
    pub fn store(&mut self) {
        self.store = true;
    }
    pub fn hush(&mut self) {
        self.note = None;
        self.dirty = true;
    }
    pub fn quit(&mut self) {
        self.quit = true;
    }
    /// Uma janela do Windows, como a de escolher arquivo, tem um laço só dela: abre depois, com o
    /// programa livre, e a resposta volta para ele.
    pub fn modal<T: 'static>(&mut self, ask: impl FnOnce(HWND) -> T + 'static, then: impl FnOnce(&mut P, &mut Desk<P>, T) -> Result<()> + 'static) {
        self.modal = Some(Box::new(move |h| {
            let v = ask(h);
            Box::new(move |p, d| then(p, d, v))
        }));
    }
    /// O que o menu aberto cobre, ou a janela toda, com uma pergunta à vista.
    pub fn over(&self) -> Option<Rect> {
        self.ask.as_ref().map(|_| rect(0.0, 0.0, self.size.0, self.size.1)).or(self.menu.as_ref().map(|m| m.r))
    }
    pub fn busy(&self) -> bool {
        self.menu.is_some() || self.ask.is_some()
    }
    pub fn unrolled(&self) -> f32 {
        self.scroll.value(Instant::now())
    }
    fn most(&self) -> f32 {
        self.view.map_or(0.0, |(v, tall)| (tall - v.h).max(0.0))
    }
    /// Rola para `y` já com o conteúdo que vai ser desenhado, que pode ter outra altura.
    pub fn jump(&mut self, y: f32) {
        (self.leap, self.dirty) = (Some(y), true);
    }
    pub fn scroll_to(&mut self, y: f32, on: Option<Spring>) -> Result<()> {
        let Some((v, tall)) = self.view else { return Ok(()) };
        let y = y.clamp(0.0, self.most());
        self.scroll.go(Instant::now(), y, on);
        // Perto do fim do que está desenhado, desenha o trecho seguinte.
        let (from, long) = self.slice;
        if (from > 0.0 && y < from + v.h * 0.5) || (from + long < tall - 0.5 && y + v.h * 1.5 > from + long) {
            self.dirty = true;
        }
        go(&self.scroller, h!("Offset.Y"), None, ((v.y - y) * self.k).round(), on, Duration::ZERO)?;
        if self.most() <= 0.0 {
            return self.rail.hide(Duration::ZERO);
        }
        let h = (v.h / tall * v.h).max(30.0);
        self.rail.go(rect(v.right() - 6.0, v.y + (v.h - h) * y / self.most(), 5.0, h).scale(self.k), on, self.theme.motion.content_in())
    }

    fn slide(&mut self, y: f32) -> Result<()> {
        let (Some(g), Some((v, tall))) = (self.grip, self.view) else { return Ok(()) };
        let h = (v.h / tall * v.h).max(30.0);
        self.scroll_to((y - g - v.y) / (v.h - h).max(1.0) * self.most(), None)
    }

    fn redraw(&mut self, app: &mut P) -> Result<()> {
        self.dirty = false;
        let (k, pal, (w, h)) = (self.k, self.theme.pal, self.size);
        let mut ui = Ui { pal, size: self.size, bar: rect(0.0, 0.0, 0.0, 0.0), caret: None, said: self.note.clone(), hits: vec![] };
        let full = win::is_full();
        let room = self.room();
        // Sem nada para mostrar, uma janela do tamanho das telas não gasta memória com uma figura vazia.
        let (w, h) = if P::BARE && self.note.is_none() && app.blank() { (1.0, 1.0) } else { (w, h) };
        self.face.layer.paint(w, h, k, |p| {
            if P::BARE {
                if let Some(s) = &self.note {
                    let r = rect(room.x, room.bottom() - 78.0, room.w, 42.0).center(p.measure(s, 13.5, 550) + 40.0, 42.0);
                    p.fill(r, 21.0, pal.solid.alpha(0.9));
                    p.stroke(r, 21.0, 1.0, pal.line);
                    p.text(s, r, style(13.5, 550, pal.text, Align::Center));
                }
            } else if self.panel {
                ui.bar = rect(PAD, 11.0, w - PAD * 2.0, 34.0);
            } else if !full {
                let mut x = w - PAD - 34.0;
                for (icon, what) in [('\u{E8BB}', What::Quit), (if self.max { '\u{E923}' } else { '\u{E922}' }, What::Max), ('\u{E921}', What::Min)] {
                    let r = rect(x, 11.0, 34.0, 34.0);
                    p.icon(icon, r, 10.0, pal.text);
                    ui.hits.push(Hit { r, what, way: if what == What::Quit { Way::Quit } else { Way::Glow(10.0) }, drag: false, tip: "" });
                    x -= 36.0;
                }
                let sub = self.note.as_deref().unwrap_or(&self.sub);
                let room = (x + 24.0 - 48.0 - self.free).max(40.0);
                let long = p.measure(&self.title, 14.0, 650).max(p.measure(sub, 11.5, 400)).min(room);
                p.icon(P::ABOUT.icon, rect(18.0, 16.0, 24.0, 24.0), 16.0, pal.accent);
                p.text(&self.title, rect(48.0, if sub.is_empty() { 17.0 } else { 9.0 }, room, 22.0), style(14.0, 650, pal.text, Align::Left));
                p.text(sub, rect(48.0, 30.0, room, 17.0), style(11.5, 400, pal.dim, Align::Left));
                let from = 48.0 + long + 18.0;
                ui.bar = rect(from, 11.0, (x + 26.0 - from).max(0.0), 34.0);
            }
            app.draw(p, &mut ui);
        })?;
        let mut caret = ui.caret;
        self.face.hits = ui.hits;
        let bar: Vec<RECT> = self.face.hits.iter().filter(|h| h.r.y < BAR && h.what != What::Max).map(|h| px(h.r, k)).collect();
        win::spots(bar, self.face.hits.iter().find(|h| h.what == What::Max).map(|h| px(h.r, k)).unwrap_or_default());

        let was = self.view;
        self.view = app.body(self.size);
        self.hold.SetIsVisible(self.view.is_some())?;
        if let Some((v, tall)) = self.view {
            let leap = self.leap.take();
            if let Some(y) = leap {
                self.scroll.go(Instant::now(), y.clamp(0.0, (tall - v.h).max(0.0)), None);
            }
            let c = v.scale(k);
            self.clip.SetLeft(c.x)?;
            self.clip.SetTop(c.y)?;
            self.clip.SetRight(c.right())?;
            self.clip.SetBottom(c.bottom())?;
            put(&self.scroller, h!("Offset.X"), c.x.round())?;
            let mut ui = Ui { pal, size: (v.w, tall), bar: ui.bar, caret: None, said: None, hits: vec![] };
            let (from, long) = slice(self.scroll.target().clamp(0.0, (tall - v.h).max(0.0)), self.unrolled(), v.h, tall, k);
            self.slice = (from, long);
            self.inner.layer.paint(v.w, long, k, |p| p.inner(rect(0.0, -from, v.w, tall), |p| app.draw_body(p, &mut ui)))?;
            put(&self.inner.layer.visual, h!("Offset.Y"), (from * k).round())?;
            self.inner.hits = ui.hits;
            if let Some(c) = ui.caret {
                caret = Some(c.offset(v.x, v.y - self.scroll.target()));
            }
            if was != self.view || leap.is_some() {
                self.scroll_to(self.scroll.target(), None)?;
            }
        } else {
            self.inner.hits.clear();
            self.rail.hide(Duration::ZERO)?;
        }
        self.caret.visual.SetIsVisible(caret.is_some())?;
        if let Some(c) = caret {
            self.caret.place(c.scale(k))?;
        }
        self.point()
    }

    /// O que está sob o ponteiro; `true` se está na parte que rola.
    fn find(&self) -> Option<(Hit<P::Act>, bool)> {
        let (x, y) = self.mouse?;
        if self.busy() {
            return None;
        }
        if let Some((v, _)) = self.view.filter(|v| v.0.contains(x, y)) {
            let (a, b) = (x - v.x, y - v.y + self.unrolled());
            if let Some(h) = self.inner.hits.iter().rev().find(|h| h.r.contains(a, b)) {
                return Some((*h, true));
            }
        }
        // O que foi posto por último está por cima.
        self.face.hits.iter().rev().find(|h| h.r.contains(x, y)).map(|h| (*h, false))
    }
    fn point(&mut self) -> Result<()> {
        let h = match self.pressed {
            Some(h) => self.find().filter(|f| f.0.what == h.what),
            None => self.find(),
        };
        self.face.light(h.as_ref().filter(|h| !h.1).map(|h| &h.0), &self.theme, self.k)?;
        self.inner.light(h.as_ref().filter(|h| h.1).map(|h| &h.0), &self.theme, self.k)?;
        let what = h.map(|h| h.0.what);
        if self.over != what {
            self.over = what;
            if self.pressed.is_none() {
                win::cursor(if h.is_some_and(|h| h.0.way == Way::Text) { Cursor::Text } else { Cursor::Arrow });
            }
            fade(&self.tip.visual, None, 0.0, self.theme.motion.content_out(), Duration::ZERO)?;
            if h.is_some_and(|h| !h.0.tip.is_empty()) {
                self.timer(TIP, 550);
            }
        }
        Ok(())
    }
    fn show_tip(&mut self) -> Result<()> {
        let Some((h, inner)) = self.find().filter(|h| !h.0.tip.is_empty() && self.pressed.is_none()) else { return Ok(()) };
        let r = if inner { self.view.map_or(h.r, |(v, _)| h.r.offset(v.x, v.y - self.unrolled())) } else { h.r };
        let (k, pal) = (self.k, self.theme.pal);
        let w = (self.gfx.shared.measure(h.tip, 12.0, 500, None).0 + 24.0).ceil();
        self.tip.paint(w, 28.0, k, |p| {
            p.fill(p.area(), 9.0, pal.solid.alpha(0.97));
            p.stroke(p.area(), 9.0, 1.0, pal.line);
            p.text(h.tip, rect(12.0, 0.0, w - 20.0, 28.0), style(12.0, 500, pal.text, Align::Left));
        })?;
        let x = (r.cx() - w / 2.0).clamp(6.0, (self.size.0 - w - 6.0).max(6.0));
        let y = if r.bottom() + 40.0 > self.size.1 { r.y - 36.0 } else { r.bottom() + 8.0 };
        self.tip.visual.SetOffset(Vector3 { X: (x * k).round(), Y: (y * k).round(), Z: 0.0 })?;
        fade(&self.tip.visual, Some(0.0), 1.0, self.theme.motion.popover(), Duration::ZERO)
    }
    /// Esconde tudo o que é desenho, e o ponteiro, para só o vídeo ficar à vista.
    pub fn conceal(&mut self, on: bool) -> Result<()> {
        if self.hidden == on {
            return Ok(());
        }
        self.hidden = on;
        win::cursor(if on { Cursor::Hidden } else { Cursor::Arrow });
        fade(&self.tip.visual, None, 0.0, self.theme.motion.content_out(), Duration::ZERO)?;
        let (to, how) = if on { (0.0, self.theme.motion.content_out()) } else { (1.0, self.theme.motion.popover()) };
        fade(&self.mid, None, to, how, Duration::ZERO)
    }
    /// Pisca um botão, para quem usou o teclado ver qual foi.
    pub fn flash(&mut self, a: P::Act) -> Result<()> {
        let Some(h) = self.face.hits.iter().find(|h| h.what == What::Mine(a)) else { return Ok(()) };
        if let Way::Glow(q) = h.way {
            let g = &self.face.glow[ROUND.iter().position(|x| *x >= q - 1.5).unwrap_or(2)];
            g.hide(Duration::ZERO)?;
            g.go(h.r.scale(self.k), None, Duration::ZERO)?;
            g.hide(Duration::from_millis(260))?;
        }
        Ok(())
    }

    fn drop_visual(&mut self, v: ContainerVisual, keep: Box<dyn Any>) {
        self.closing.push((v, keep, Instant::now() + self.theme.motion.content_out() + Duration::from_millis(30)));
        self.timer(CLEAN, 120);
    }
    pub fn unmenu(&mut self) -> Result<()> {
        if let Some(m) = self.menu.take() {
            m.close(&self.theme.motion)?;
            self.drop_visual(m.root().clone(), Box::new(m));
        }
        Ok(())
    }
    pub fn menu(&mut self, at: (f32, f32), rows: &[Row<P::Act>]) -> Result<()> {
        self.unmenu()?;
        let t = &self.theme;
        let m = Menu::new(&self.gfx, &t.pal, &t.motion, t.glass, self.k, (self.room().right(), self.room().bottom()), at, rows)?;
        self.root.Children()?.InsertAtTop(m.root())?;
        self.menu = Some(m);
        self.point()
    }
    /// Pergunta no meio da janela. O primeiro botão é o do Enter.
    pub fn ask(&mut self, title: impl Into<String>, body: impl Into<String>, replies: Vec<Reply<P::Act>>) -> Result<()> {
        self.unask()?;
        self.unmenu()?;
        self.show_ask(title.into(), body.into(), replies, true)
    }
    fn show_ask(&mut self, title: String, body: String, replies: Vec<Reply<P::Act>>, pop: bool) -> Result<()> {
        let (k, pal) = (self.k, self.theme.pal);
        let room = self.room();
        // Três botões compridos pedem uma pergunta mais larga.
        let wide: f32 = replies.iter().map(|q| (self.gfx.shared.measure(q.text, 13.0, 600, None).0 + 34.0).max(92.0) + 8.0).sum::<f32>() + 40.0;
        let w = wide.max(430.0).min(room.w - 32.0);
        let tall = self.gfx.shared.measure(&body, 13.0, 400, Some(w - 48.0)).1.ceil();
        let r = room.center(w, 126.0 + tall);
        let r = rect(r.x.round(), r.y.round(), r.w, r.h);
        let kids = self.root.Children()?;
        kids.Remove(&self.dim)?;
        kids.InsertAtTop(&self.dim)?;
        fade(&self.dim, None, if pal.dark { 0.42 } else { 0.22 }, self.theme.motion.content_in(), Duration::ZERO)?;
        let glass = self.glass(r, 20.0)?;
        let layer = self.gfx.layer()?;
        let mut hits = vec![];
        layer.paint(r.w, r.h, k, |p| {
            p.text(&title, rect(24.0, 20.0, r.w - 48.0, 26.0), style(17.0, 650, pal.text, Align::Left));
            p.text(&body, rect(24.0, 50.0, r.w - 48.0, tall + 2.0), smooth_compose::TextStyle { wrap: true, ..style(13.0, 400, pal.dim, Align::Left) });
            let mut x = r.w - 24.0;
            for q in &replies {
                let bw = (p.measure(q.text, 13.0, 600) + 34.0).max(92.0);
                let b = rect(x - bw, r.h - 56.0, bw, 36.0);
                paint_button(p, &pal, b, q.text, q.tone);
                hits.push((b.offset(r.x, r.y), q.act));
                x -= bw + 8.0;
            }
        })?;
        layer.visual.SetOffset(Vector3 { X: (r.x * k).round(), Y: (r.y * k).round(), Z: 0.0 })?;
        glass.content.Children()?.InsertAtTop(&layer.visual)?;
        if pop {
            glass.pop_in((r.cx() * k, r.cy() * k), self.theme.motion.popover())?;
        } else {
            glass.show()?;
        }
        self.ask = Some(Ask { glass, _layer: layer, hits, title, body, replies });
        self.point()
    }
    /// Uma placa de vidro por cima de tudo, ainda escondida. Quem chama mostra e solta.
    pub fn glass(&self, r: Rect, radius: f32) -> Result<Glass> {
        let (k, t) = (self.k, &self.theme);
        let g = Glass::new(&self.gfx, (self.size.0 * k, self.size.1 * k))?;
        g.over()?;
        g.style(&GlassStyle::new(&self.gfx, if t.glass { Backdrop::Live } else { Backdrop::Solid }, k, if t.pal.dark { 0.92 } else { 0.5 })?, &t.pal)?;
        g.move_to(Shape { rect: r.scale(k), radius: radius * k }, None)?;
        self.root.Children()?.InsertAtTop(&g.root)?;
        Ok(g)
    }
    pub fn unask(&mut self) -> Result<()> {
        if let Some(a) = self.ask.take() {
            a.glass.pop_out(self.theme.motion.content_out())?;
            self.drop_visual(a.glass.root.clone(), Box::new(a));
            fade(&self.dim, None, 0.0, self.theme.motion.content_in(), Duration::ZERO)?;
        }
        Ok(())
    }
    fn rebuild(&mut self) -> Result<()> {
        self.closing.clear();
        self.menu = None;
        let ask = self.ask.take();
        (self.over, self.pressed) = (None, None);
        let q = parts(&self.gfx, &self.root, &self.theme, self.k, P::BARE)?;
        (self.back, self.mid, self.front, self.face, self.inner) = (q.back, q.mid, q.front, q.face, q.inner);
        self.hidden = false;
        (self.hold, self.clip, self.scroller, self.rail) = (q.hold, q.clip, q.scroller, q.rail);
        (self.caret, self.dim, self.tip) = (q.caret, q.dim, q.tip);
        (self.view, self.dirty) = (None, true);
        if let Some(a) = ask {
            self.show_ask(a.title, a.body, a.replies, false)?;
        }
        Ok(())
    }
}

struct Host<P: Program> {
    app: P,
    d: Desk<P>,
}
enum Step {
    Idle,
    /// Uma janela do Windows para abrir, e o que fazer com a resposta.
    Modal(Box<dyn FnOnce() -> Box<dyn FnOnce(&mut dyn Any)>>),
    Close(HWND),
}
trait Drive {
    fn step(&mut self) -> Step;
    fn any(&mut self) -> &mut dyn Any;
}

impl<P: Program> Host<P> {
    fn save(&mut self) {
        let Some(dir) = folder(P::ABOUT.folder) else { return };
        // Maximizada ou em tela cheia, continua valendo o tamanho de antes.
        if !self.d.max && !win::is_full() && !P::BARE {
            self.d.saved.insert("largura".into(), format!("{:.0}", self.d.size.0));
            self.d.saved.insert("altura".into(), format!("{:.0}", self.d.size.1));
        }
        for (k, v) in self.app.keep() {
            self.d.saved.insert(k.into(), v.replace(['\r', '\n'], " "));
        }
        let s: String = self.d.saved.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("estado.txt"), s);
    }
    fn act(&mut self, w: What<P::Act>) -> Result<()> {
        let h = self.d.hwnd;
        self.d.dirty = true;
        match w {
            What::Min => {
                let _ = unsafe { ShowWindow(h, SW_MINIMIZE) };
            }
            What::Max => {
                let _ = unsafe { ShowWindow(h, if self.d.max { SW_RESTORE } else { SW_MAXIMIZE }) };
            }
            What::Quit => self.d.quit = true,
            What::Mine(a) => return self.app.act(&mut self.d, a),
        }
        Ok(())
    }
    fn reply(&mut self, a: Option<P::Act>) -> Result<()> {
        self.d.unask()?;
        match a {
            Some(a) => self.act(What::Mine(a)),
            None => Ok(()),
        }
    }
    fn refresh(&mut self, fresh: bool) -> Result<()> {
        if fresh {
            self.d.rebuild()?;
        }
        self.d.dirty = true;
        self.app.placed(&mut self.d, fresh)
    }
    fn handle(&mut self, e: Ev) -> Result<()> {
        let k = self.d.k;
        let dip = |x: i32, y: i32| (x as f32 / k, y as f32 / k);
        match e {
            Ev::Move(x, y) => {
                let at = dip(x, y);
                if self.d.mouse.replace(at) == Some(at) {
                    return Ok(());
                }
                if let Some(m) = &mut self.d.menu {
                    let i = m.find(at.0, at.1);
                    return m.over(i, &self.d.theme.motion);
                }
                if self.d.grip.is_some() {
                    return self.d.slide(at.1);
                }
                if let Some(Hit { what: What::Mine(a), drag: true, .. }) = self.d.pressed {
                    self.d.dirty = true;
                    return self.app.drag(&mut self.d, a, at, false);
                }
                self.d.point()?;
                if self.d.pressed.is_none() && !self.d.busy() { self.app.event(&mut self.d, e) } else { Ok(()) }
            }
            Ev::Leave => {
                self.d.mouse = None;
                self.d.point()?;
                self.app.event(&mut self.d, e)
            }
            Ev::Down(x, y) | Ev::Double(x, y) => {
                let at = dip(x, y);
                self.d.mouse = Some(at);
                if let Some(m) = &self.d.menu {
                    let (i, on) = (m.find(at.0, at.1), m.r.contains(at.0, at.1));
                    return match i.map(|i| m.act(i)) {
                        Some(a) => {
                            self.d.unmenu()?;
                            self.act(What::Mine(a))
                        }
                        None if on => Ok(()),
                        None => self.d.unmenu(),
                    };
                }
                if let Some(a) = &self.d.ask {
                    return match a.hits.iter().find(|h| h.0.contains(at.0, at.1)).map(|h| h.1) {
                        Some(a) => self.reply(a),
                        None => Ok(()),
                    };
                }
                if let (Some((v, _)), Some(r)) = (self.d.view, self.d.rail.at()) {
                    let r = r.scale(1.0 / k);
                    if v.contains(at.0, at.1) && at.0 >= r.x - 5.0 {
                        self.d.grip = Some(if at.1 >= r.y && at.1 <= r.bottom() { at.1 - r.y } else { r.h / 2.0 });
                        return self.d.slide(at.1);
                    }
                }
                let Some((h, inner)) = self.d.find() else { return self.app.event(&mut self.d, e) };
                self.d.pressed = Some(h);
                if let (What::Mine(a), true) = (h.what, h.drag) {
                    self.d.dirty = true;
                    if h.way == Way::Text && matches!(e, Ev::Double(..)) {
                        return self.app.event(&mut self.d, e);
                    }
                    return self.app.drag(&mut self.d, a, at, false);
                }
                let f = if inner { &self.d.inner } else { &self.d.face };
                f.glow.iter().try_for_each(|g| g.squeeze(1.5 * k, self.d.theme.motion.feedback()))
            }
            Ev::Up(x, y) => {
                self.d.mouse = Some(dip(x, y));
                if self.d.grip.take().is_some() {
                    return Ok(());
                }
                let Some(h) = self.d.pressed.take() else { return self.app.event(&mut self.d, e) };
                for g in self.d.face.glow.iter().chain(&self.d.inner.glow) {
                    g.squeeze(0.0, self.d.theme.motion.bounce())?;
                }
                if let (What::Mine(a), true) = (h.what, h.drag) {
                    self.d.dirty = true;
                    return self.app.drag(&mut self.d, a, dip(x, y), true);
                }
                if self.d.find().is_some_and(|f| f.0.what == h.what) {
                    self.act(h.what)?;
                }
                self.d.point()
            }
            Ev::Lost => {
                self.d.grip = None;
                let h = self.d.pressed.take();
                if let Some(Hit { what: What::Mine(a), drag: true, .. }) = h {
                    let at = self.d.mouse.unwrap_or_default();
                    return self.app.drag(&mut self.d, a, at, true);
                }
                self.app.event(&mut self.d, e)
            }
            Ev::Right(x, y) => {
                self.d.mouse = Some(dip(x, y));
                self.d.unmenu()?;
                if self.d.ask.is_some() { Ok(()) } else { self.app.event(&mut self.d, e) }
            }
            Ev::Away => {
                self.d.unmenu()?;
                self.app.event(&mut self.d, e)
            }
            Ev::Wheel(n, x, y) => {
                if self.d.ask.is_some() {
                    return Ok(());
                }
                self.d.unmenu()?;
                let at = dip(x, y);
                let mine = win::held(VK_CONTROL) || (self.d.wide && win::held(VK_SHIFT));
                if self.d.view.is_some_and(|v| v.0.contains(at.0, at.1)) && self.d.most() > 0.0 && !mine {
                    let to = self.d.scroll.target() - n as f32 / 120.0 * 110.0;
                    let on = self.d.theme.motion.sink();
                    return self.d.scroll_to(to, on);
                }
                self.app.event(&mut self.d, e)
            }
            Ev::Key(c) => {
                let key = VIRTUAL_KEY(c);
                if let Some(a) = &self.d.ask {
                    return match key {
                        VK_RETURN => {
                            let a = a.hits.first().and_then(|h| h.1);
                            self.reply(a)
                        }
                        VK_ESCAPE => self.d.unask(),
                        _ => Ok(()),
                    };
                }
                if let Some(m) = &mut self.d.menu {
                    return match key {
                        VK_UP | VK_DOWN => {
                            let i = m.step(key == VK_DOWN);
                            m.over(i, &self.d.theme.motion)
                        }
                        VK_RETURN => match m.at.map(|i| m.act(i)) {
                            Some(a) => {
                                self.d.unmenu()?;
                                self.act(What::Mine(a))
                            }
                            None => Ok(()),
                        },
                        VK_ESCAPE => self.d.unmenu(),
                        _ => Ok(()),
                    };
                }
                self.app.event(&mut self.d, e)
            }
            Ev::Char(_) | Ev::Alt(_) if self.d.busy() => Ok(()),
            Ev::Size(w, h) => {
                let (s, max) = ((w as f32 / k, h as f32 / k), unsafe { IsZoomed(self.d.hwnd).as_bool() });
                if s == self.d.size && max == self.d.max {
                    return Ok(());
                }
                (self.d.size, self.d.max) = (s, max);
                self.d.unmenu()?;
                if let Some(a) = self.d.ask.take() {
                    self.d.root.Children()?.Remove(&a.glass.root)?;
                    self.d.show_ask(a.title, a.body, a.replies, false)?;
                }
                self.refresh(false)
            }
            Ev::Dpi(n) => {
                self.d.k = n as f32 / 96.0;
                self.d.measure()?;
                self.refresh(true)
            }
            Ev::Settings => {
                let t = theme::read();
                let was = &self.d.theme;
                if t.pal == was.pal && t.motion == was.motion && t.glass == was.glass && t.font == was.font {
                    // Não é das cores: pode ser algo que o programa mostra.
                    return self.app.event(&mut self.d, e);
                }
                self.d.gfx.shared.set_family(&t.font);
                self.d.theme = t;
                self.d.frame();
                self.refresh(true)
            }
            Ev::Display => {
                if self.d.gfx.recover() {
                    self.refresh(true)?;
                }
                self.app.event(&mut self.d, e)
            }
            Ev::MaxHover(on) => {
                let h = self.d.face.hits.iter().find(|h| on && h.what == What::Max).copied();
                self.d.face.light(h.as_ref(), &self.d.theme, k)
            }
            Ev::MaxClick => self.act(What::Max),
            Ev::Timer(CLEAN) => {
                self.d.stop(CLEAN);
                let now = Instant::now();
                let kids = self.d.root.Children()?;
                for c in self.d.closing.iter().filter(|c| c.2 <= now) {
                    kids.Remove(&c.0)?;
                }
                self.d.closing.retain(|c| c.2 > now);
                if !self.d.closing.is_empty() {
                    self.d.timer(CLEAN, 120);
                }
                Ok(())
            }
            Ev::Timer(TIP) => {
                self.d.stop(TIP);
                self.d.show_tip()
            }
            Ev::Timer(NOTE) => {
                self.d.stop(NOTE);
                (self.d.note, self.d.dirty) = (None, true);
                Ok(())
            }
            _ => self.app.event(&mut self.d, e),
        }
    }
}
impl<P: Program> Drive for Host<P> {
    fn any(&mut self) -> &mut dyn Any {
        self
    }
    fn step(&mut self) -> Step {
        loop {
            let Some(e) = win::next() else { break };
            if e == Ev::Closing {
                self.d.quit = true;
            } else if self.handle(e).is_err() && self.d.gfx.recover() {
                // Um erro ao desenhar quase sempre é a placa de vídeo que foi trocada: refaz tudo.
                let _ = self.refresh(true);
            }
            let to = self.d.scroll.target();
            if std::mem::replace(&mut self.d.told, to) != to {
                let _ = self.app.event(&mut self.d, Ev::Scrolled);
            }
            let over = self.d.over();
            if std::mem::replace(&mut self.d.covered, over) != over {
                let _ = self.app.event(&mut self.d, Ev::Covered);
            }
            if std::mem::take(&mut self.d.store) {
                self.save();
            }
            if std::mem::take(&mut self.d.quit) && self.app.closing(&mut self.d) {
                self.save();
                return Step::Close(self.d.hwnd);
            }
            if let Some(m) = self.d.modal.take() {
                let h = self.d.hwnd;
                return Step::Modal(Box::new(move || {
                    let then = m(h);
                    Box::new(move |a| {
                        if let Some(s) = a.downcast_mut::<Host<P>>() {
                            s.d.dirty = true;
                            let _ = then(&mut s.app, &mut s.d);
                        }
                    })
                }));
            }
        }
        if self.d.dirty && self.d.redraw(&mut self.app).is_err() && self.d.gfx.recover() {
            let _ = self.refresh(true);
        }
        Step::Idle
    }
}

thread_local! {
    static HOST: RefCell<Option<Box<dyn Drive>>> = const { RefCell::new(None) };
}

/// Trata o que está na fila, a não ser que já estejamos no meio disso.
fn pump() {
    loop {
        let step = HOST.with(|h| match h.try_borrow_mut() {
            Ok(mut h) => {
                let s = h.as_mut().map_or(Step::Idle, |h| h.step());
                if matches!(s, Step::Close(_)) {
                    *h = None;
                }
                s
            }
            Err(_) => Step::Idle,
        });
        match step {
            Step::Idle => return,
            Step::Close(h) => {
                ops::keep();
                unsafe {
                    let _ = DestroyWindow(h);
                }
                return;
            }
            Step::Modal(m) => {
                let then = m();
                HOST.with(|h| {
                    if let Some(h) = h.borrow_mut().as_mut() {
                        then(h.any());
                    }
                });
            }
        }
    }
}

fn start<P: Program>() -> Result<()> {
    unsafe {
        let o = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _queue = CreateDispatcherQueueController(o)?;
        OleInitialize(None)?;
        let mut d = Desk::<P>::new()?;
        let app = P::new(&mut d)?;
        let mut h = Host { app, d };
        h.refresh(false)?;
        h.d.redraw(&mut h.app)?;
        let (hwnd, late) = (h.d.hwnd, h.d.late);
        HOST.with(|a| *a.borrow_mut() = Some(Box::new(h)));
        if !late {
            let _ = ShowWindow(hwnd, SW_SHOWDEFAULT);
        }
        pump();
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
            pump();
        }
        Ok(())
    }
}
/// O `main` de cada programa.
pub fn run<P: Program>() {
    if let Err(e) = start::<P>() {
        let t = HSTRING::from(tr!("Não foi possível abrir a janela.\n\n{}", e));
        unsafe {
            MessageBoxW(None, &t, &HSTRING::from(crate::lang::t(P::ABOUT.name)), MB_ICONERROR);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trecho_da_lista() {
        // Uma lista curta é desenhada inteira.
        assert_eq!(slice(0.0, 0.0, 600.0, 900.0, 1.0), (0.0, 900.0));
        // Numa comprida, o que se vê sempre cabe com folga, parada ou andando.
        for tall in [2500.0, 80_000.0] {
            for k in [1.0, 1.5, 2.0] {
                let most: f32 = tall - 600.0;
                for i in 0..=20 {
                    let to = most * i as f32 / 20.0;
                    for now in [to, (to - 500.0).max(0.0), (to + 500.0).min(most), 0.0, most] {
                        let (from, long) = slice(to, now, 600.0, tall, k);
                        assert!(from >= 0.0 && from + long <= tall + 1.0 && long * k <= 15000.0);
                        assert!(from <= (to - 300.0).max(0.0) + 1.0 && from + long >= (to + 900.0).min(tall) - 1.0, "{to} {now} {from}");
                    }
                }
            }
        }
    }
}
