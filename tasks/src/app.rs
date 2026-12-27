//! O programa: os gráficos de cima, a lista que se rearruma sozinha, e o que se pode fazer com ela.
use smooth_base::tr;
use crate::end::{self, Done};
use crate::group::{compare, group, matches, percent, rate, since, vital, By, Group};
use crate::read::{Proc, Reader, Sample, Total};
use smooth_base::art::{Job, Key, Picture, Studio};
use smooth_base::field::{text_field, Did, Field};
use smooth_base::files;
use smooth_base::ground::ground;
use smooth_base::halo::Halo;
use smooth_base::menu::{Item, Menu, Row};
use smooth_base::theme::{self, Theme};
use smooth_base::win::{self, Cursor, Ev};
use smooth_base::{ops, style};
use smooth_compose::glass::{fade, go, put, span, ui_color};
use smooth_compose::parts::Caret;
use smooth_compose::{Align, Backdrop, Bitmap, Gfx, Glass, GlassStyle, Layer, Painter, Shape};
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

const BAR: f32 = win::CAPTION;
const PAD: f32 = 10.0;
/// Altura dos gráficos de cima, do cabeçalho da lista e de cada linha.
const CARD: f32 = 116.0;
const HEAD: f32 = 46.0;
const ROW: f32 = 42.0;
const COL: f32 = 112.0;
/// Espaço embaixo da última linha, para a barra de ações não cobrir nada.
const FOOT: f32 = 72.0;
/// Quantos instantes cada gráfico guarda.
const PAST: usize = 60;
const EVERY: Duration = Duration::from_millis(1000);

const CLEAN: usize = 1;
const NOTE: usize = 2;
const TIP: usize = 3;

enum Msg {
    Sample(Sample),
    Art(Picture),
    Ended(String, Vec<Done>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Front,
    Close,
    End,
    Reveal,
    CopyPath,
    About,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Search,
    Clear,
    Shield,
    Min,
    Max,
    Quit,
    Card(usize),
    /// Todos, ou só os que têm janela.
    Only(bool),
    Sort(By),
    Do(Do),
    Cancel,
    Sure,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Id {
    Group(String),
    Kid(u32, i64),
}
/// Uma linha da lista: o programa, e qual processo dele se não for ele todo.
#[derive(Clone, Debug)]
struct Spot {
    id: Id,
    g: usize,
    kid: Option<usize>,
    many: bool,
}
/// O desenho de uma linha à vista.
struct Line {
    root: ContainerVisual,
    base: Layer,
    nums: Layer,
    /// O que está desenhado, para só refazer o que mudou.
    was: (String, String),
    y: f32,
    leaving: Option<Instant>,
}

struct Card {
    halo: Halo,
    hold: ContainerVisual,
    chart: Layer,
    text: Layer,
    past: VecDeque<f32>,
}
struct Panel {
    glass: Glass,
    layer: Layer,
    hits: Vec<(Rect, Act)>,
    r: Rect,
}
struct Chrome {
    cards: Vec<Card>,
    list: Halo,
    head: Layer,
    chosen: Halo,
    hold: ContainerVisual,
    clip: RectangleClip,
    scroller: ContainerVisual,
    hover: Halo,
    sel: Halo,
    rail: Halo,
    empty: Layer,
    bar: Layer,
    btn: Halo,
    danger: Halo,
    caret: Caret,
    dim: SpriteVisual,
    tip: Layer,
}

pub struct App {
    pub hwnd: HWND,
    /// Mostrar as propriedades deste arquivo.
    pub about: Option<PathBuf>,
    gfx: Rc<Gfx>,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    theme: Theme,
    ch: Chrome,
    k: f32,
    size: (f32, f32),
    max: bool,
    admin: bool,

    hits: Vec<(Rect, Act)>,
    over: Option<Act>,
    pressed: Option<Act>,
    mouse: Option<(f32, f32)>,
    moved: Instant,
    rail: Option<f32>,
    query: Field,
    focus: bool,
    marking: bool,
    query_x: f32,
    note: Option<String>,

    groups: Vec<Group>,
    total: Total,
    count: usize,
    rows: Vec<Spot>,
    lines: HashMap<Id, Line>,
    open: HashSet<String>,
    icons: HashMap<PathBuf, Option<Rc<Bitmap>>>,
    /// Quantas vezes um ícone não veio.
    tries: HashMap<PathBuf, u8>,
    by: By,
    only: bool,
    chosen: Option<Id>,
    scroll: Animated,

    pill: Option<Panel>,
    ask: Option<(Panel, String, Vec<Proc>)>,
    menu: Option<Menu<Do>>,
    closing: Vec<(ContainerVisual, Box<dyn std::any::Any>, Instant)>,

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
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Smooth Tasks").join("estado.txt"))
}
fn px(r: Rect, k: f32) -> RECT {
    RECT { left: (r.x * k) as i32, top: (r.y * k) as i32, right: (r.right() * k) as i32, bottom: (r.bottom() * k) as i32 }
}
fn at(v: &impl Interface, x: f32, y: f32) -> Result<()> {
    v.cast::<Visual>()?.SetOffset(Vector3 { X: x.round(), Y: y.round(), Z: 0.0 })
}
fn code(b: By) -> &'static str {
    match b {
        By::Name => "nome",
        By::Cpu => "processador",
        By::Mem => "memoria",
        By::Gpu => "video",
        By::Io => "disco",
    }
}
/// "1 processo", "38 processos".
fn many(n: usize) -> String {
    format!("{n} {}", if n == 1 { tr!("processo") } else { tr!("processos") })
}

/// Lê tudo a cada segundo, numa thread só para isso; com a janela minimizada, descansa.
fn watch(h: isize, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let mut r = Reader::new();
        let mut first = 2;
        loop {
            let t = Instant::now();
            if !unsafe { IsIconic(HWND(h as _)).as_bool() } {
                if tx.send(Msg::Sample(r.read())).is_err() {
                    return;
                }
                post(h);
            }
            // As primeiras leituras vêm juntas: o uso só existe da segunda em diante.
            let wait = if first > 0 { Duration::from_millis(350) } else { EVERY };
            first -= (first > 0) as i32;
            std::thread::sleep(wait.saturating_sub(t.elapsed()).max(Duration::from_millis(100)));
        }
    });
}

impl Chrome {
    fn new(gfx: &Rc<Gfx>, root: &ContainerVisual, t: &Theme, k: f32) -> Result<Chrome> {
        let c = &gfx.compositor;
        let p = &t.pal;
        root.Children()?.RemoveAll()?;
        ground(gfx, root, t)?;
        let none = Color::WHITE.alpha(0.0);
        let halo = |q: f32, fill: Color, line: Color| Halo::new(gfx, q * k, fill, line);
        let card = p.card.alpha(p.card.a * 0.62);
        let mut cards = vec![];
        for _ in 0..5 {
            let hold = c.CreateContainerVisual()?;
            hold.SetClip(&c.CreateInsetClip()?)?;
            let chart = gfx.layer()?;
            hold.Children()?.InsertAtTop(&chart.visual)?;
            cards.push(Card { halo: halo(16.0, card, p.line)?, hold, chart, text: gfx.layer()?, past: VecDeque::new() });
        }
        let dim = c.CreateSpriteVisual()?;
        dim.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        dim.SetBrush(&c.CreateColorBrushWithColor(ui_color(rgb(0)))?)?;
        dim.SetOpacity(0.0)?;
        let ch = Chrome {
            cards,
            list: halo(16.0, card, p.line)?,
            head: gfx.layer()?,
            chosen: halo(9.0, p.raised, none)?,
            hold: c.CreateContainerVisual()?,
            clip: c.CreateRectangleClip()?,
            scroller: c.CreateContainerVisual()?,
            hover: halo(10.0, p.glow, none)?,
            sel: halo(10.0, p.accent.alpha(0.2), p.accent.alpha(0.5))?,
            rail: halo(3.0, p.faint.alpha(p.faint.a * 0.7), none)?,
            empty: gfx.layer()?,
            bar: gfx.layer()?,
            btn: halo(9.0, p.glow, none)?,
            danger: halo(9.0, rgb(0xe5484d), none)?,
            caret: Caret::new(gfx, p.accent)?,
            dim,
            tip: gfx.layer()?,
        };
        ch.hold.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        ch.hold.SetClip(&ch.clip)?;
        ch.hold.Children()?.InsertAtTop(&ch.scroller)?;
        ch.scroller.Children()?.InsertAtTop(&ch.sel.visual)?;
        ch.scroller.Children()?.InsertAtTop(&ch.hover.visual)?;
        ch.caret.visual.SetIsVisible(false)?;
        ch.tip.visual.SetOpacity(0.0)?;
        let kids = root.Children()?;
        for c in &ch.cards {
            kids.InsertAtTop(&c.halo.visual)?;
            kids.InsertAtTop(&c.hold)?;
            kids.InsertAtTop(&c.text.visual)?;
        }
        kids.InsertAtTop(&ch.list.visual)?;
        kids.InsertAtTop(&ch.chosen.visual)?;
        kids.InsertAtTop(&ch.hold)?;
        for v in [&ch.head.visual, &ch.rail.visual, &ch.empty.visual, &ch.danger.visual] {
            kids.InsertAtTop(v)?;
        }
        kids.InsertAtTop(&ch.btn.visual)?;
        for v in [&ch.bar.visual, &ch.caret.visual, &ch.tip.visual, &ch.dim] {
            kids.InsertAtTop(v)?;
        }
        Ok(ch)
    }
}

impl App {
    pub fn new() -> Result<App> {
        let saved = memory().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        let word = |k: &str| saved.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).unwrap_or("");
        let num = |k: &str, d: f32| word(k).parse().unwrap_or(d);
        let size = (num("largura", 1100.0).clamp(760.0, 4000.0), num("altura", 780.0).clamp(480.0, 3000.0));
        let hwnd = win::create(win::Kind { class: w!("SmoothTasks"), title: smooth_base::shell::wide(tr!("Tarefas")), size, min: (760.0, 480.0), pump: crate::pump })?;
        let gfx = Gfx::new()?;
        let theme = theme::read();
        gfx.shared.set_locale(smooth_base::lang::locale());
        gfx.shared.set_family(&theme.font);
        let target = unsafe { gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)? };
        let root = gfx.compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        target.SetRoot(&root)?;
        let k = win::scale(hwnd);
        let ch = Chrome::new(&gfx, &root, &theme, k)?;
        let (tx, rx) = channel();
        let id = hwnd.0 as isize;
        let out = std::sync::Mutex::new(tx.clone());
        let studio = Studio::new(move |p| {
            let _ = out.lock().unwrap().send(Msg::Art(p));
            post(id);
        });
        let by = [By::Name, By::Mem, By::Gpu, By::Io].into_iter().find(|b| code(*b) == word("ordem")).unwrap_or(By::Cpu);
        let mut a = App {
            hwnd,
            about: None,
            gfx,
            _target: target,
            root,
            theme,
            ch,
            k,
            size: (0.0, 0.0),
            max: false,
            admin: end::elevated(),
            hits: vec![],
            over: None,
            pressed: None,
            mouse: None,
            moved: Instant::now(),
            rail: None,
            query: Field::default(),
            focus: false,
            marking: false,
            query_x: 0.0,
            note: None,
            groups: vec![],
            total: Total::default(),
            count: 0,
            rows: vec![],
            lines: HashMap::new(),
            open: HashSet::new(),
            icons: HashMap::new(),
            tries: HashMap::new(),
            by,
            only: word("vista") == "janelas",
            chosen: None,
            scroll: Animated::new(0.0),
            pill: None,
            ask: None,
            menu: None,
            closing: vec![],
            studio,
            tx: tx.clone(),
            rx,
        };
        a.frame();
        a.measure()?;
        a.layout()?;
        unsafe {
            if !cfg!(test) {
                let _ = ShowWindow(hwnd, SW_SHOWDEFAULT);
            }
        }
        watch(id, tx);
        Ok(a)
    }
    pub fn save(&self) {
        let Some(f) = memory() else { return };
        let old = std::fs::read_to_string(&f).unwrap_or_default();
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let mut s = format!("ordem={}\nvista={}\n", code(self.by), if self.only { "janelas" } else { "tudo" });
        if self.max {
            // Maximizada, continua valendo o tamanho de antes.
            old.lines().filter(|l| l.starts_with("largura=") || l.starts_with("altura=")).for_each(|l| s += &format!("{l}\n"));
        } else {
            s += &format!("largura={:.0}\naltura={:.0}\n", self.size.0, self.size.1);
        }
        let _ = std::fs::write(f, s);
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
    fn measure(&mut self) -> Result<()> {
        let mut c = RECT::default();
        unsafe { GetClientRect(self.hwnd, &mut c)? };
        self.size = (c.right as f32 / self.k, c.bottom as f32 / self.k);
        Ok(())
    }
    fn rebuild(&mut self) -> Result<()> {
        let past: Vec<_> = self.ch.cards.iter().map(|c| c.past.clone()).collect();
        self.lines.clear();
        self.closing.clear();
        (self.pill, self.ask, self.menu, self.over, self.pressed, self.rail) = (None, None, None, None, None, None);
        self.ch = Chrome::new(&self.gfx, &self.root, &self.theme, self.k)?;
        for (c, p) in self.ch.cards.iter_mut().zip(past) {
            c.past = p;
        }
        self.layout()
    }

    // ---- medidas ---------------------------------------------------------------------------

    fn list(&self) -> Rect {
        let y = BAR + CARD + PAD;
        rect(PAD, y, self.size.0 - PAD * 2.0, self.size.1 - y - PAD)
    }
    /// Onde as linhas aparecem.
    fn view(&self) -> Rect {
        let l = self.list();
        rect(l.x + 8.0, l.y + HEAD, l.w - 16.0, l.h - HEAD - 1.0)
    }
    fn card(&self, i: usize) -> Rect {
        let w = (self.size.0 - PAD * 6.0) / 5.0;
        rect(PAD + i as f32 * (w + PAD), BAR, w, CARD)
    }
    /// As colunas que cabem, da esquerda para a direita.
    fn columns(&self) -> &'static [By] {
        match self.size.0 {
            w if w < 840.0 => &[By::Cpu, By::Mem, By::Gpu],
            _ => &[By::Cpu, By::Mem, By::Gpu, By::Io],
        }
    }
    fn tall(&self) -> f32 {
        self.rows.len() as f32 * ROW + FOOT
    }
    fn most(&self) -> f32 {
        (self.tall() - self.view().h).max(0.0)
    }

    // ---- desenho ---------------------------------------------------------------------------

    fn layout(&mut self) -> Result<()> {
        let k = self.k;
        self.max = unsafe { IsZoomed(self.hwnd).as_bool() };
        for i in 0..5 {
            let r = self.card(i);
            let c = &self.ch.cards[i];
            c.halo.go(r.scale(k), None, Duration::ZERO)?;
            let g = rect(r.x + 1.0, r.bottom() - 42.0, r.w - 2.0, 41.0).scale(k);
            at(&c.hold, g.x, g.y)?;
            c.hold.SetSize(Vector2 { X: g.w.round(), Y: g.h.round() })?;
            at(&c.text.visual, r.x * k, r.y * k)?;
        }
        self.ch.list.go(self.list().scale(k), None, Duration::ZERO)?;
        let v = self.view().scale(k);
        self.ch.clip.SetLeft(v.x)?;
        self.ch.clip.SetTop(v.y)?;
        self.ch.clip.SetRight(v.right())?;
        self.ch.clip.SetBottom(v.bottom())?;
        let q = Vector2 { X: 10.0 * k, Y: 10.0 * k };
        self.ch.clip.SetBottomLeftRadius(q)?;
        self.ch.clip.SetBottomRightRadius(q)?;
        put(&self.ch.scroller, h!("Offset.X"), v.x.round())?;
        self.scroll_to(self.scroll.target(), None)?;
        self.cards(false)?;
        self.bar()?;
        self.arrange(true)?;
        if let Some((_, name, v)) = self.ask.take() {
            // A pergunta é refeita no meio da janela nova.
            self.question(name, v, false)?;
        }
        Ok(())
    }

    /// Os cinco gráficos. `slide`: chegou um instante novo, e a linha anda até ele.
    fn cards(&mut self, slide: bool) -> Result<()> {
        let (k, pal, t) = (self.k, self.theme.pal, self.total.clone());
        let part = |a: u64, b: u64| if b == 0 { 0.0 } else { (a as f32 / b as f32).min(1.0) };
        let gb = |v: u64| format!("{:.1}", v as f64 / (1u64 << 30) as f64).replace('.', smooth_base::lang::comma());
        let net = t.net.0 + t.net.1;
        let texts = [
            ('\u{E950}', tr!("Processador"), percent(t.cpu), many(self.count)),
            ('\u{E964}', tr!("Memória"), format!("{} GB", gb(t.mem.0)), tr!("de {} GB", gb(t.mem.1))),
            ('\u{E7F4}', tr!("Placa de vídeo"), percent(t.gpu), if t.video.1 > 0 { tr!("{} de {} GB", gb(t.video.0), gb(t.video.1)) } else { String::new() }),
            ('\u{EDA2}', tr!("Disco"), percent(t.disk.0), tr!("{} por segundo", files::size((t.disk.1 + t.disk.2) as u64))),
            ('\u{E968}', tr!("Rede"), rate(net), format!("↓ {}   ↑ {}", rate(t.net.0), rate(t.net.1))),
        ];
        if slide {
            let now = [t.cpu / 100.0, part(t.mem.0, t.mem.1), t.gpu / 100.0, t.disk.0 / 100.0, net];
            for (c, v) in self.ch.cards.iter_mut().zip(now) {
                c.past.push_back(v);
                if c.past.len() > PAST {
                    c.past.pop_front();
                }
            }
        }
        let sorted = [Some(By::Cpu), Some(By::Mem), Some(By::Gpu), Some(By::Io), None];
        for (i, (icon, name, value, about)) in texts.into_iter().enumerate() {
            let r = self.card(i);
            let c = &self.ch.cards[i];
            // A rede não tem um máximo conhecido: vale o maior do último minuto.
            let top = if i == 4 { c.past.iter().fold(100_000.0, |a: f32, b| a.max(*b)) * 1.1 } else { 1.0 };
            let v: Vec<f32> = c.past.iter().map(|v| v / top).collect();
            let hot = i != 4 && c.past.back().is_some_and(|v| *v > 0.9);
            let col = if hot { pal.bad } else { pal.accent };
            let step = (r.w - 2.0) / (PAST - 2) as f32;
            let w = (PAST - 1) as f32 * step;
            // O que veio antes de abrir ninguém mediu: a linha começa onde começou a leitura.
            let from = (PAST - v.len().max(1)) as f32 * step;
            c.chart.paint(w, 41.0, k, |p| p.chart(rect(from, 3.0, w - from, 37.0), &v, 1.6, col, true))?;
            if slide && !self.theme.motion.reduced {
                let a = self.gfx.compositor.CreateScalarKeyFrameAnimation()?;
                let line = self.gfx.compositor.CreateLinearEasingFunction()?;
                a.InsertKeyFrame(0.0, 0.0)?;
                a.InsertKeyFrameWithEasingFunction(1.0, -step * k, &line)?;
                a.SetDuration(span(EVERY))?;
                c.chart.visual.StartAnimation(h!("Offset.X"), &a)?;
            } else {
                put(&c.chart.visual, h!("Offset.X"), -step * k)?;
            }
            let on = sorted[i].is_some_and(|b| b == self.by);
            c.text.paint(r.w, r.h, k, |p| {
                p.icon(icon, rect(12.0, 10.0, 18.0, 18.0), 13.0, if on { pal.accent } else { pal.dim });
                p.text(name, rect(36.0, 9.0, r.w - 44.0, 20.0), style(12.0, 550, if on { pal.text } else { pal.dim }, Align::Left));
                p.text(&value, rect(13.0, 29.0, r.w - 20.0, 30.0), style(21.0, 650, if hot { pal.bad } else { pal.text }, Align::Left));
                p.text(&about, rect(13.0, 57.0, r.w - 20.0, 16.0), style(11.0, 450, pal.dim, Align::Left));
            })?;
        }
        Ok(())
    }

    /// A barra de cima, o cabeçalho da lista e onde se pode clicar.
    fn bar(&mut self) -> Result<()> {
        let (k, pal, w) = (self.k, self.theme.pal, self.size.0);
        let mut hits: Vec<(Rect, Act)> = vec![];
        let about = self.note.clone().unwrap_or_else(|| if self.count == 0 { tr!("Lendo…").into() } else { tr!("{}  ·  ligado há {}", many(self.count), since(self.total.up)) });
        let find = (w * 0.26).clamp(190.0, 300.0);
        let (max, admin, focus, query) = (self.max, self.admin, self.focus, self.query.clone());
        let (mut caret, mut from) = (0.0, 0.0);
        self.ch.bar.paint(w, BAR, k, |p| {
            let mut x = w - PAD - 34.0;
            for (icon, act) in [('\u{E8BB}', Act::Quit), (if max { '\u{E923}' } else { '\u{E922}' }, Act::Max), ('\u{E921}', Act::Min)] {
                let r = rect(x, 11.0, 34.0, 34.0);
                p.icon(icon, r, 10.0, pal.text);
                hits.push((r, act));
                x -= 36.0;
            }
            if !admin {
                x -= 6.0;
                let r = rect(x, 11.0, 34.0, 34.0);
                p.icon('\u{E7EF}', r, 14.0, pal.dim);
                hits.push((r, Act::Shield));
                x -= 36.0;
            }
            let s = rect(x + 34.0 - 8.0 - find, 11.0, find, 34.0);
            p.fill(s, 11.0, pal.well);
            p.stroke(s, 11.0, if focus { 1.4 } else { 1.0 }, if focus { pal.accent.alpha(0.85) } else { pal.line });
            p.icon('\u{E721}', rect(s.x + 8.0, s.y, 22.0, s.h), 13.0, pal.dim);
            let t = rect(s.x + 34.0, s.y, s.w - 66.0, s.h);
            (caret, from) = (t.x, t.x);
            if query.is_empty() {
                p.text(if find < 260.0 { tr!("Procurar") } else { tr!("Programa, serviço ou número") }, rect(t.x, t.y, t.w + 26.0, t.h), style(13.0, 400, pal.faint, Align::Left));
            } else {
                (caret, from) = text_field(p, &query, t, 400, &pal, false);
                let c = rect(s.right() - 29.0, s.y + 5.0, 24.0, 24.0);
                p.icon('\u{E711}', c, 10.0, pal.dim);
                hits.push((c, Act::Clear));
            }
            hits.push((s, Act::Search));
            p.icon('\u{E9D9}', rect(18.0, 16.0, 24.0, 24.0), 16.0, pal.accent);
            let room = s.x - 48.0 - 12.0;
            p.text(tr!("Tarefas"), rect(48.0, 9.0, room, 22.0), style(14.0, 650, pal.text, Align::Left));
            p.text(&about, rect(48.0, 30.0, room, 17.0), style(11.5, 400, pal.dim, Align::Left));
        })?;
        self.query_x = from;
        self.ch.caret.visual.SetIsVisible(focus)?;
        if focus {
            self.ch.caret.place(rect(caret, 19.0, 1.4, 18.0).scale(k))?;
        }
        let in_bar = hits.iter().filter(|h| h.1 != Act::Max).map(|h| px(h.0, k)).collect();
        win::spots(in_bar, hits.iter().find(|h| h.1 == Act::Max).map(|h| px(h.0, k)).unwrap_or_default());

        // Cabeçalho.
        let l = self.list();
        let (by, only, cols) = (self.by, self.only, self.columns());
        let well = rect(8.0, 7.0, 196.0, 32.0);
        let (a, b) = (rect(10.0, 9.0, 74.0, 28.0), rect(84.0, 9.0, 118.0, 28.0));
        self.ch.head.paint(l.w, HEAD, k, |p| {
            p.stroke(well, 10.0, 1.0, pal.line);
            p.text(tr!("Todos"), a, style(12.5, 550, if only { pal.dim } else { pal.text }, Align::Center));
            p.text(tr!("Com janela"), b, style(12.5, 550, if only { pal.text } else { pal.dim }, Align::Center));
            hits.push((a.offset(l.x, l.y), Act::Only(false)));
            hits.push((b.offset(l.x, l.y), Act::Only(true)));
            let mut title = |p: &mut Painter, r: Rect, s: &str, c: By| {
                let on = c == by;
                let col = if on { pal.text } else { pal.dim };
                p.text(s, rect(r.x, r.y, r.w - 14.0, r.h), style(12.0, if on { 650 } else { 500 }, col, Align::Right));
                if on {
                    p.fill(rect(r.right() - 14.0 - p.measure(s, 12.0, 650), r.bottom() - 9.0, p.measure(s, 12.0, 650), 2.0), 1.0, pal.accent);
                }
                hits.push((r.offset(l.x, l.y), Act::Sort(c)));
            };
            title(p, rect(212.0, 0.0, 64.0, HEAD), tr!("Nome"), By::Name);
            let mut x = l.w - 8.0 - cols.len() as f32 * COL;
            for c in cols {
                let s = match c {
                    By::Cpu => tr!("Processador"),
                    By::Mem => tr!("Memória"),
                    By::Gpu => tr!("Placa de vídeo"),
                    _ => tr!("Lê e grava"),
                };
                title(p, rect(x, 0.0, COL, HEAD), s, *c);
                x += COL;
            }
        })?;
        at(&self.ch.head.visual, l.x * k, l.y * k)?;
        self.ch.chosen.go(if only { b } else { a }.offset(l.x, l.y).scale(k), self.theme.motion.follow(), Duration::ZERO)?;
        for i in 0..4 {
            hits.push((self.card(i), Act::Card(i)));
        }
        hits.push((self.card(4), Act::Card(4)));
        self.hits = hits;
        Ok(())
    }

    // ---- a lista ---------------------------------------------------------------------------

    /// Enquanto o ponteiro passeia pela lista a ordem não muda, para o clique cair onde se mirou.
    fn still(&self) -> bool {
        let on = self.mouse.is_some_and(|(x, y)| self.view().contains(x, y)) && self.moved.elapsed() < Duration::from_secs(4);
        self.menu.is_some() || self.ask.is_some() || on
    }
    /// Refaz as linhas com os dados de agora. `sort`: põe em ordem mesmo com o ponteiro em cima.
    fn arrange(&mut self, sort: bool) -> Result<()> {
        let was: HashMap<Id, usize> = self.rows.iter().enumerate().map(|(i, r)| (r.id.clone(), i)).collect();
        let keep = !sort && self.still();
        let q = files::plain(self.query.string().trim());
        let place = |id: &Id| if keep { was.get(id).copied().unwrap_or(usize::MAX) } else { 0 };
        let by = self.by;
        let mut show: Vec<(usize, Vec<usize>, Id)> = vec![];
        for (i, g) in self.groups.iter().enumerate() {
            if self.only && !g.window {
                continue;
            }
            if let Some(kids) = matches(g, &q) {
                show.push((i, kids, Id::Group(g.key.clone())));
            }
        }
        let of = |g: &Group| (g.cpu, g.mem, g.gpu, g.io);
        show.sort_by(|a, b| {
            let (x, y) = (&self.groups[a.0], &self.groups[b.0]);
            let (m, n) = (of(x), of(y));
            place(&a.2).cmp(&place(&b.2)).then_with(|| compare(by, (&x.name, m.0, m.1, m.2, m.3), (&y.name, n.0, n.1, n.2, n.3)))
        });
        let mut rows = vec![];
        for (i, mut kids, id) in show {
            let g = &self.groups[i];
            let many = g.kids.len() > 1;
            rows.push(Spot { id, g: i, kid: None, many });
            // A busca achou só alguns: mostra quais.
            if many && (self.open.contains(&g.key) || kids.len() < g.kids.len()) {
                let id = |k: usize| Id::Kid(g.kids[k].pid, g.kids[k].born);
                kids.sort_by(|a, b| {
                    let (x, y) = (&g.kids[*a], &g.kids[*b]);
                    place(&id(*a)).cmp(&place(&id(*b))).then_with(|| compare(by, (&x.services, x.cpu, x.mem, x.gpu, x.io), (&y.services, y.cpu, y.mem, y.gpu, y.io))).then(x.pid.cmp(&y.pid))
                });
                rows.extend(kids.into_iter().map(|k| Spot { id: id(k), g: i, kid: Some(k), many: false }));
            }
        }
        self.rows = rows;
        if let Some(c) = &self.chosen {
            if !self.rows.iter().any(|r| r.id == *c) {
                self.chosen = None;
            }
        }
        if self.scroll.target() > self.most() {
            self.scroll_to(self.most(), self.theme.motion.sink())?;
        }
        self.fill(&was)?;
        self.pick()?;
        self.void()
    }
    fn line_text(&self, s: &Spot) -> (String, String, String, bool) {
        let g = &self.groups[s.g];
        match s.kid {
            None => (g.name.clone(), if s.many { g.kids.len().to_string() } else { String::new() }, String::new(), g.hung),
            Some(k) => {
                let p = &g.kids[k];
                let name = if p.services.is_empty() { p.exe.clone() } else { p.services.clone() };
                (name, String::new(), p.pid.to_string(), p.hung)
            }
        }
    }
    /// Desenha as linhas à vista. `was` é onde cada uma estava, para deslizarem de lá.
    fn fill(&mut self, was: &HashMap<Id, usize>) -> Result<()> {
        let (k, m, pal) = (self.k, self.theme.motion, self.theme.pal);
        let v = self.view();
        let now = Instant::now();
        let (a, b) = (self.scroll.value(now), self.scroll.target());
        let first = ((a.min(b) / ROW).floor() - 2.0).max(0.0) as usize;
        let last = (((a.max(b) + v.h) / ROW).ceil() + 2.0) as usize;
        let cols = self.columns();
        let nw = cols.len() as f32 * COL;
        let mem = self.total.mem.1.max(1) as f32;
        let kids = self.ch.scroller.Children()?;
        let mut seen: HashSet<Id> = HashSet::new();
        let mut want = vec![];
        for i in first..last.min(self.rows.len()) {
            let s = self.rows[i].clone();
            let g = &self.groups[s.g];
            let y = i as f32 * ROW;
            let (name, count, pid, hung) = self.line_text(&s);
            let open = s.many && self.rows.get(i + 1).is_some_and(|n| n.kid.is_some());
            let icon = g.path.as_ref().and_then(|p| self.icons.get(p));
            if let (Some(p), None, None) = (&g.path, icon, s.kid) {
                want.push(Job { key: Key::Own(p.clone(), 0), path: p.clone(), thumb: false, px: (24.0 * k).round() as i32 });
            }
            let icon = icon.and_then(|i| i.clone());
            let vals = match s.kid {
                None => (g.cpu, g.mem, g.gpu, g.io),
                Some(j) => (g.kids[j].cpu, g.kids[j].mem, g.kids[j].gpu, g.kids[j].io),
            };
            let cells: Vec<(String, f32, bool)> = cols
                .iter()
                .map(|c| match c {
                    By::Cpu => (percent(vals.0), vals.0 / 30.0, vals.0 >= 0.05),
                    By::Mem => (files::size(vals.1), vals.1 as f32 / mem / 0.12, true),
                    By::Gpu => (percent(vals.2), vals.2 / 50.0, vals.2 >= 0.05),
                    _ => (rate(vals.3), vals.3 / 60e6, vals.3 >= 100.0),
                })
                .collect();
            let base = format!("{name}|{count}|{pid}|{hung}|{open}|{}|{}", icon.is_some(), v.w);
            let nums = cells.iter().map(|c| format!("{}/{:.0}|", c.0, c.1.clamp(0.0, 1.0) * 20.0)).collect::<String>();
            if !self.lines.contains_key(&s.id) {
                let l = Line { root: self.gfx.compositor.CreateContainerVisual()?, base: self.gfx.layer()?, nums: self.gfx.layer()?, was: Default::default(), y, leaving: None };
                l.root.Children()?.InsertAtTop(&l.base.visual)?;
                l.root.Children()?.InsertAtTop(&l.nums.visual)?;
                kids.InsertAtTop(&l.root)?;
                // Veio de fora da vista: entra pela beira. É nova: aparece no lugar.
                let from = was.get(&s.id).map(|w| (*w as f32 * ROW).clamp(b - ROW * 2.0, b + v.h + ROW));
                put(&l.root, h!("Offset.Y"), (from.unwrap_or(y) * k).round())?;
                if let Some(f) = from.filter(|f| *f != y) {
                    // Diz de onde parte: uma linha recém-criada ainda está no zero para o compositor.
                    go(&l.root, h!("Offset.Y"), Some((f * k).round()), (y * k).round(), m.follow(), Duration::ZERO)?;
                } else if from.is_none() && !was.is_empty() {
                    fade(&l.root, Some(0.0), 1.0, m.content_in(), Duration::ZERO)?;
                }
                self.lines.insert(s.id.clone(), l);
            }
            let l = self.lines.get_mut(&s.id).unwrap();
            if l.leaving.take().is_some() {
                fade(&l.root, None, 1.0, m.content_in(), Duration::ZERO)?;
            }
            if l.y != y {
                l.y = y;
                go(&l.root, h!("Offset.Y"), None, (y * k).round(), m.follow(), Duration::ZERO)?;
            }
            if l.was.0 != base {
                let kid = s.kid.is_some();
                let many = s.many;
                l.base.paint(v.w - nw, ROW, k, |p| {
                    let end = v.w - nw - 6.0;
                    if kid {
                        let n = p.measure(&pid, 11.5, 400);
                        p.text(&name, rect(68.0, 0.0, end - 68.0 - n - 12.0, ROW), style(12.5, 400, pal.dim, Align::Left));
                        p.text(&pid, rect(end - n - 4.0, 0.0, n + 6.0, ROW), style(11.5, 400, pal.faint, Align::Left));
                        return;
                    }
                    if many {
                        p.icon(if open { '\u{E70D}' } else { '\u{E76C}' }, rect(6.0, 0.0, 20.0, ROW), 9.0, pal.dim);
                    }
                    let r = rect(32.0, ROW / 2.0 - 12.0, 24.0, 24.0);
                    match &icon {
                        Some(b) => p.image_fit(b, r, 1.0),
                        None => {
                            p.fill(r, 7.0, pal.track);
                            p.icon('\u{E9F5}', r, 12.0, pal.dim);
                        }
                    }
                    let tag = if hung { p.measure(tr!("Não responde"), 11.0, 600) + 16.0 } else { 0.0 };
                    let c = if count.is_empty() { 0.0 } else { p.measure(&count, 11.0, 550) + 14.0 };
                    let n = p.measure(&name, 13.5, 500).min(end - 68.0 - tag - c - 16.0);
                    p.text(&name, rect(68.0, 0.0, n + 1.0, ROW), style(13.5, 500, pal.text, Align::Left));
                    let mut x = 68.0 + n + 8.0;
                    if c > 0.0 {
                        let r = rect(x, ROW / 2.0 - 9.0, c, 18.0);
                        p.fill(r, 9.0, pal.track);
                        p.text(&count, r, style(11.0, 550, pal.dim, Align::Center));
                        x += c + 6.0;
                    }
                    if hung {
                        let r = rect(x, ROW / 2.0 - 9.0, tag, 18.0);
                        p.fill(r, 9.0, pal.bad.alpha(0.18));
                        p.text(tr!("Não responde"), r, style(11.0, 600, pal.bad, Align::Center));
                    }
                })?;
                l.was.0 = base;
                put(&l.nums.visual, h!("Offset.X"), ((v.w - nw) * k).round())?;
            }
            if l.was.1 != nums {
                let kid = s.kid.is_some();
                l.nums.paint(nw, ROW, k, |p| {
                    for (i, (t, heat, on)) in cells.iter().enumerate() {
                        let r = rect(i as f32 * COL, 0.0, COL, ROW);
                        let h = heat.clamp(0.0, 1.0).sqrt();
                        if h > 0.08 {
                            p.fill(rect(r.x + 14.0, 6.0, COL - 18.0, ROW - 12.0), 8.0, pal.accent.alpha(h * 0.38));
                        }
                        let c = if !*on { pal.faint } else if kid { pal.dim } else { pal.text };
                        p.text(t, rect(r.x, 0.0, COL - 14.0, ROW), style(12.5, if kid { 400 } else { 500 }, c, Align::Right));
                    }
                })?;
                l.was.1 = nums;
            }
            seen.insert(s.id);
        }
        // As que saíram: do lugar, deslizam para fora; da lista, somem.
        let here: HashMap<&Id, usize> = self.rows.iter().enumerate().map(|(i, r)| (&r.id, i)).collect();
        let mut left = false;
        for (id, l) in self.lines.iter_mut().filter(|l| !seen.contains(l.0) && l.1.leaving.is_none()) {
            left = true;
            l.leaving = Some(now + Duration::from_millis(420));
            match here.get(id) {
                Some(i) => {
                    let y = (*i as f32 * ROW).clamp(b - ROW * 3.0, b + v.h + ROW * 2.0);
                    if l.y != *i as f32 * ROW {
                        // Se voltar antes de sumir, desliza de novo para o lugar.
                        l.y = f32::NAN;
                        go(&l.root, h!("Offset.Y"), None, (y * k).round(), m.follow(), Duration::ZERO)?;
                    }
                }
                None => fade(&l.root, None, 0.0, m.content_in(), Duration::ZERO)?,
            }
        }
        if left {
            self.later(CLEAN, 120);
        }
        if !want.is_empty() {
            self.studio.want(want);
        }
        self.point()
    }
    /// Rolou: mostra o que entrou na vista.
    fn refill(&mut self) -> Result<()> {
        let was = self.rows.iter().enumerate().map(|(i, r)| (r.id.clone(), i)).collect();
        self.fill(&was)
    }
    /// A mensagem quando a lista está vazia.
    fn void(&mut self) -> Result<()> {
        let on = self.rows.is_empty() && self.count > 0;
        self.ch.empty.visual.SetIsVisible(on)?;
        if !on {
            return Ok(());
        }
        let (pal, q) = (self.theme.pal, self.query.string());
        let r = self.view().center(420.0, 90.0);
        self.ch.empty.paint(r.w, r.h, self.k, |p| {
            p.icon('\u{E721}', rect(0.0, 0.0, r.w, 40.0), 26.0, pal.faint);
            p.text(&tr!("Nada rodando com “{}”", q), rect(0.0, 50.0, r.w, 26.0), style(14.0, 550, pal.dim, Align::Center));
        })?;
        at(&self.ch.empty.visual, r.x * self.k, r.y * self.k)
    }
    fn scroll_to(&mut self, y: f32, on: Option<Spring>) -> Result<()> {
        let (k, v, now) = (self.k, self.view(), Instant::now());
        let y = y.clamp(0.0, self.most());
        self.scroll.go(now, y, on);
        let to = ((v.y - y) * k).round();
        go(&self.ch.scroller, h!("Offset.Y"), None, to, on, Duration::ZERO)?;
        match self.thumb() {
            Some(r) => self.ch.rail.go(r.scale(k), on, self.theme.motion.content_in()),
            None => self.ch.rail.hide(Duration::ZERO),
        }
    }
    fn thumb(&self) -> Option<Rect> {
        let (l, v, all) = (self.list(), self.view(), self.tall());
        let room = v.h - 12.0;
        let h = (v.h / all * room).max(36.0);
        (self.most() > 0.0).then(|| rect(l.right() - 7.0, v.y + 4.0 + (room - h) * self.scroll.target() / self.most(), 5.0, h))
    }

    /// O realce da linha escolhida e a barra de ações.
    fn pick(&mut self) -> Result<()> {
        let (k, m, w) = (self.k, self.theme.motion, self.view().w);
        let i = self.chosen.as_ref().and_then(|c| self.rows.iter().position(|r| r.id == *c));
        match i {
            Some(i) => self.ch.sel.go(rect(0.0, i as f32 * ROW + 1.0, w, ROW - 2.0).scale(k), m.follow(), m.content_in())?,
            None => self.ch.sel.hide(m.content_in())?,
        }
        self.pill(i)
    }
    /// O programa ou o processo escolhido: o nome e os processos dele.
    fn target(&self) -> Option<(String, Vec<Proc>)> {
        let r = self.rows.iter().find(|r| Some(&r.id) == self.chosen.as_ref())?;
        let g = &self.groups[r.g];
        Some(match r.kid {
            None => (g.name.clone(), g.kids.clone()),
            Some(i) => {
                let p = &g.kids[i];
                (if p.services.is_empty() { format!("{} ({})", p.exe, p.pid) } else { p.services.clone() }, vec![p.clone()])
            }
        })
    }
    /// Se dá para encerrar: nem peças do Windows, nem todos os serviços de uma vez.
    fn may_end(v: &[Proc]) -> bool {
        !v.iter().any(vital) && !(v.len() > 1 && v[0].exe.eq_ignore_ascii_case("svchost.exe"))
    }
    fn panel(&self, r: Rect, radius: f32, from: (f32, f32), pop: bool) -> Result<Panel> {
        let (k, t) = (self.k, &self.theme);
        let glass = Glass::new(&self.gfx, (self.size.0 * k, self.size.1 * k))?;
        glass.over()?;
        glass.style(&GlassStyle::new(&self.gfx, if t.glass { Backdrop::Live } else { Backdrop::Solid }, k, if t.pal.dark { 0.92 } else { 0.5 })?, &t.pal)?;
        glass.move_to(Shape { rect: r.scale(k), radius: radius * k }, None)?;
        let layer = self.gfx.layer()?;
        at(&layer.visual, r.x * k, r.y * k)?;
        glass.content.Children()?.InsertAtTop(&layer.visual)?;
        self.root.Children()?.InsertAtTop(&glass.root)?;
        if pop {
            glass.pop_in((from.0 * k, from.1 * k), t.motion.popover())?;
        } else {
            glass.show()?;
        }
        Ok(Panel { glass, layer, hits: vec![], r })
    }
    fn drop_panel(&mut self, p: Panel) -> Result<()> {
        let t = self.theme.motion.content_out();
        p.glass.pop_out(t)?;
        self.closing.push((p.glass.root.clone(), Box::new(p), Instant::now() + t + Duration::from_millis(30)));
        self.later(CLEAN, 120);
        Ok(())
    }
    fn pill(&mut self, i: Option<usize>) -> Result<()> {
        let (k, pal, l) = (self.k, self.theme.pal, self.list());
        let Some((name, v)) = self.target().filter(|_| i.is_some()) else {
            if let Some(p) = self.pill.take() {
                self.drop_panel(p)?;
            }
            return Ok(());
        };
        let window = v.iter().any(|p| !p.windows.is_empty());
        let about = if v.iter().any(vital) {
            tr!("O Windows precisa dele para funcionar").to_string()
        } else if !Self::may_end(&v) {
            tr!("Dá para encerrar um serviço por vez").into()
        } else if v.len() > 1 {
            many(v.len())
        } else {
            tr!("processo {}", v[0].pid)
        };
        let mut buttons: Vec<(&str, Act, bool)> = vec![];
        if window {
            buttons.push((tr!("Mostrar"), Act::Do(Do::Front), false));
            buttons.push((tr!("Fechar"), Act::Do(Do::Close), false));
        }
        if Self::may_end(&v) {
            buttons.push((tr!("Encerrar"), Act::Do(Do::End), true));
        }
        let fonts = &self.gfx.shared;
        let widths: Vec<f32> = buttons.iter().map(|b| fonts.measure(b.0, 12.5, 600, None).0 + 28.0).collect();
        let text = fonts.measure(&name, 13.0, 620, None).0.max(fonts.measure(&about, 11.5, 400, None).0) + 4.0;
        let tail: f32 = widths.iter().map(|w| w + 6.0).sum::<f32>();
        let text = text.min(l.w - 60.0 - tail - 34.0).max(80.0);
        let w = (18.0 + text + 14.0 + tail + 4.0).ceil();
        let r = rect((l.cx() - w / 2.0).round(), l.bottom() - 52.0 - 12.0, w, 52.0);
        let on = self.theme.motion.panel();
        let mut p = match self.pill.take() {
            Some(p) => {
                p.glass.resize_overlay(self.size.0 * k, self.size.1 * k)?;
                p.glass.move_to(Shape { rect: r.scale(k), radius: 17.0 * k }, on)?;
                at(&p.layer.visual, r.x * k, r.y * k)?;
                p
            }
            None => self.panel(r, 17.0, (r.cx(), r.bottom()), true)?,
        };
        p.r = r;
        p.hits.clear();
        let hits = &mut p.hits;
        p.layer.paint(r.w, r.h, k, |q| {
            q.text(&name, rect(18.0, 8.0, text, 20.0), style(13.0, 620, pal.text, Align::Left));
            q.text(&about, rect(18.0, 27.0, text, 16.0), style(11.5, 400, pal.dim, Align::Left));
            let mut x = 18.0 + text + 14.0;
            for ((s, act, red), w) in buttons.iter().zip(&widths) {
                let b = rect(x, 9.0, *w, 34.0);
                q.fill(b, 11.0, if *red { pal.bad.alpha(0.2) } else { pal.track });
                q.text(s, b, style(12.5, 600, if *red { pal.bad } else { pal.text }, Align::Center));
                hits.push((b.offset(r.x, r.y), *act));
                x += w + 6.0;
            }
        })?;
        self.pill = Some(p);
        Ok(())
    }

    /// Pergunta antes de encerrar.
    fn question(&mut self, name: String, v: Vec<Proc>, pop: bool) -> Result<()> {
        if let Some((p, ..)) = self.ask.take() {
            self.drop_panel(p)?;
        }
        let (k, pal) = (self.k, self.theme.pal);
        let short = if name.chars().count() > 34 { name.chars().take(33).collect::<String>() + "…" } else { name.clone() };
        let title = tr!("Encerrar {}?", short);
        let body = match v.len() {
            1 => tr!("Ele fecha na hora, e o que não foi salvo se perde.").to_string(),
            n => tr!("Os {} processos fecham na hora, e o que não foi salvo se perde.", n),
        };
        let hint = if v.iter().any(|p| p.exe.eq_ignore_ascii_case("explorer.exe")) { tr!("A área de trabalho some até o Windows abrir de novo.") } else { "" };
        let h = if hint.is_empty() { 158.0 } else { 178.0 };
        let r = rect(0.0, 0.0, self.size.0, self.size.1).center(420.0, h);
        let r = rect(r.x.round(), r.y.round(), r.w, r.h);
        // O escuro cobre também a barra de ações.
        let kids = self.root.Children()?;
        kids.Remove(&self.ch.dim)?;
        kids.InsertAtTop(&self.ch.dim)?;
        let mut p = self.panel(r, 20.0, (r.cx(), r.cy()), pop)?;
        let hits = &mut p.hits;
        p.layer.paint(r.w, r.h, k, |q| {
            q.text(&title, rect(24.0, 20.0, r.w - 48.0, 26.0), style(17.0, 650, pal.text, Align::Left));
            q.text(&body, rect(24.0, 50.0, r.w - 48.0, 38.0), smooth_compose::TextStyle { wrap: true, ..style(13.0, 400, pal.dim, Align::Left) });
            q.text(hint, rect(24.0, 88.0, r.w - 48.0, 18.0), style(12.0, 500, pal.warn, Align::Left));
            let (a, b) = (rect(r.w - 24.0 - 116.0, h - 56.0, 116.0, 36.0), rect(r.w - 24.0 - 116.0 - 8.0 - 104.0, h - 56.0, 104.0, 36.0));
            q.fill(b, 11.0, pal.track);
            q.text(tr!("Cancelar"), b, style(13.0, 600, pal.text, Align::Center));
            q.fill(a, 11.0, rgb(0xd93d42));
            q.text(tr!("Encerrar"), a, style(13.0, 650, Color::WHITE, Align::Center));
            hits.push((a.offset(r.x, r.y), Act::Sure));
            hits.push((b.offset(r.x, r.y), Act::Cancel));
        })?;
        fade(&self.ch.dim, None, if pal.dark { 0.42 } else { 0.22 }, self.theme.motion.content_in(), Duration::ZERO)?;
        self.ask = Some((p, name, v));
        self.over(None)
    }
    fn unask(&mut self) -> Result<()> {
        if let Some((p, ..)) = self.ask.take() {
            self.drop_panel(p)?;
            fade(&self.ch.dim, None, 0.0, self.theme.motion.content_in(), Duration::ZERO)?;
            self.over(None)?;
        }
        Ok(())
    }
    fn say(&mut self, s: &str) -> Result<()> {
        self.note = Some(s.into());
        self.later(NOTE, 4200);
        self.bar()
    }

    // ---- ponteiro --------------------------------------------------------------------------

    fn find(&self, x: f32, y: f32) -> Option<(Rect, Act)> {
        let of = |v: &[(Rect, Act)]| v.iter().find(|h| h.0.contains(x, y)).copied();
        if let Some((p, ..)) = &self.ask {
            return of(&p.hits);
        }
        if let Some(p) = self.pill.as_ref().filter(|p| p.r.contains(x, y)) {
            return of(&p.hits);
        }
        of(&self.hits)
    }
    fn row(&self, x: f32, y: f32) -> Option<usize> {
        let v = self.view();
        let free = self.ask.is_none() && !self.pill.as_ref().is_some_and(|p| p.r.contains(x, y));
        let i = ((y - v.y + self.scroll.value(Instant::now())) / ROW) as usize;
        (free && v.contains(x, y) && i < self.rows.len()).then_some(i)
    }
    fn over(&mut self, act: Option<(Rect, Act)>) -> Result<()> {
        let m = self.theme.motion;
        let t = m.content_in();
        match act {
            Some((r, Act::Quit)) => {
                self.ch.btn.hide(t)?;
                self.ch.danger.go(r.scale(self.k), None, t)?;
            }
            // Estes já têm cor própria.
            Some((_, Act::Search | Act::Sure | Act::Cancel | Act::Do(_) | Act::Card(_))) | None => {
                self.ch.btn.hide(t)?;
                self.ch.danger.hide(t)?;
            }
            Some((r, a)) => {
                self.ch.danger.hide(t)?;
                let r = if matches!(a, Act::Sort(_)) { r.inset(3.0, 8.0) } else { r };
                self.ch.btn.go(r.scale(self.k), m.follow(), t)?;
            }
        }
        let act = act.map(|a| a.1);
        if self.over != act {
            self.over = act;
            win::cursor(if act == Some(Act::Search) { Cursor::Text } else { Cursor::Arrow });
            fade(&self.ch.tip.visual, None, 0.0, m.content_out(), Duration::ZERO)?;
            if act.is_some() {
                self.later(TIP, 600);
            }
        }
        Ok(())
    }
    /// Realça a linha sob o ponteiro.
    fn point(&mut self) -> Result<()> {
        let i = self.mouse.filter(|_| self.menu.is_none() && self.rail.is_none()).and_then(|(x, y)| self.row(x, y));
        let (t, w) = (self.theme.motion.content_in(), self.view().w);
        match i {
            Some(i) => self.ch.hover.go(rect(0.0, i as f32 * ROW + 1.0, w, ROW - 2.0).scale(self.k), self.theme.motion.feedback(), t),
            None => self.ch.hover.hide(t),
        }
    }
    fn tip(&mut self) -> Result<()> {
        let Some((r, a)) = self.mouse.and_then(|(x, y)| self.find(x, y)).filter(|h| Some(h.1) == self.over) else { return Ok(()) };
        let text = match a {
            Act::Shield => tr!("Abrir como administrador, para encerrar programas do sistema"),
            Act::Sort(By::Io) | Act::Card(3) if a != Act::Card(3) => tr!("Tudo o que o programa lê e grava, contando o que vem da memória"),
            Act::Card(3) => tr!("Quanto do tempo o disco está ocupado"),
            Act::Card(4) => tr!("Só o total: por programa, o Windows exige administrador"),
            Act::Sort(By::Gpu) => tr!("O motor mais usado da placa"),
            _ => return Ok(()),
        };
        let (k, pal) = (self.k, self.theme.pal);
        let w = (self.gfx.shared.measure(text, 12.0, 500, None).0 + 24.0).ceil();
        self.ch.tip.paint(w, 28.0, k, |p| {
            p.fill(p.area(), 9.0, pal.solid.alpha(0.97));
            p.stroke(p.area(), 9.0, 1.0, pal.line);
            p.text(text, rect(12.0, 0.0, w - 20.0, 28.0), style(12.0, 500, pal.text, Align::Left));
        })?;
        let x = (r.cx() - w / 2.0).clamp(8.0, self.size.0 - w - 8.0);
        at(&self.ch.tip.visual, x * k, (r.bottom() + 8.0) * k)?;
        fade(&self.ch.tip.visual, Some(0.0), 1.0, self.theme.motion.popover(), Duration::ZERO)
    }

    fn down(&mut self, x: f32, y: f32, double: bool) -> Result<()> {
        if let Some(m) = &self.menu {
            return match m.find(x, y) {
                Some(i) => self.choose_menu(i),
                None if m.r.contains(x, y) => Ok(()),
                None => self.unmenu(),
            };
        }
        let hit = self.find(x, y);
        if let Some((_, a)) = hit {
            if a == Act::Search {
                let i = self.gfx.shared.char_at(&self.query.string(), 13.0, 400, x - self.query_x);
                (self.focus, self.marking) = (true, true);
                if double { self.query.mark_all() } else { self.query.mark(i, i) }
                return self.bar();
            }
            self.pressed = Some(a);
            return self.ch.btn.squeeze(1.5 * self.k, self.theme.motion.feedback());
        }
        if self.ask.is_some() {
            return Ok(());
        }
        if std::mem::take(&mut self.focus) {
            self.bar()?;
        }
        if let Some(t) = self.thumb().filter(|t| x >= t.x - 6.0 && y > self.view().y) {
            self.rail = Some(if t.inset(-6.0, 0.0).contains(x, y) { y - t.y } else { t.h / 2.0 });
            return self.slide(y);
        }
        let Some(i) = self.row(x, y) else {
            if self.view().contains(x, y) && !self.pill.as_ref().is_some_and(|p| p.r.contains(x, y)) {
                self.chosen = None;
                return self.pick();
            }
            return Ok(());
        };
        let arrow = self.rows[i].many && x < self.view().x + 30.0;
        self.chosen = Some(self.rows[i].id.clone());
        if arrow || double {
            return if self.rows[i].many { self.toggle(i) } else { self.act(Act::Do(Do::Front)) };
        }
        self.pick()
    }
    fn toggle(&mut self, i: usize) -> Result<()> {
        let key = self.groups[self.rows[i].g].key.clone();
        if !self.open.remove(&key) {
            self.open.insert(key);
        }
        self.arrange(false)?;
        self.scroll_to(self.scroll.target(), None)
    }
    fn slide(&mut self, y: f32) -> Result<()> {
        let (Some(grip), Some(t)) = (self.rail, self.thumb()) else { return Ok(()) };
        let v = self.view();
        let s = (y - grip - v.y - 4.0) / (v.h - 12.0 - t.h).max(1.0);
        self.scroll_to(s * self.most(), None)?;
        self.refill()
    }
    fn unmenu(&mut self) -> Result<()> {
        if let Some(m) = self.menu.take() {
            let t = self.theme.motion;
            m.close(&t)?;
            self.closing.push((m.root().clone(), Box::new(m), Instant::now() + t.content_out() + Duration::from_millis(30)));
            self.later(CLEAN, 120);
        }
        Ok(())
    }
    fn choose_menu(&mut self, i: usize) -> Result<()> {
        let Some(d) = self.menu.as_ref().map(|m| m.act(i)) else { return Ok(()) };
        self.unmenu()?;
        self.act(Act::Do(d))
    }
    fn open_menu(&mut self, x: f32, y: f32) -> Result<()> {
        self.unmenu()?;
        let Some((_, v)) = self.target() else { return Ok(()) };
        let window = v.iter().any(|p| !p.windows.is_empty());
        let file = v[0].path.is_some();
        let item = |icon: char, text: &'static str, keys: &'static str, on: bool, act: Do| Row::Item(Item { icon, text, keys, on, red: act == Do::End, act });
        let rows = [
            item('\u{E8A7}', tr!("Mostrar a janela"), "Enter", window, Do::Front),
            item('\u{E711}', tr!("Fechar"), "", window, Do::Close),
            item('\u{E74D}', tr!("Encerrar"), "Del", Self::may_end(&v), Do::End),
            Row::Line,
            item('\u{E838}', tr!("Abrir a pasta dele"), "", file, Do::Reveal),
            item('\u{E8C8}', tr!("Copiar caminho"), "Ctrl+C", file, Do::CopyPath),
            item('\u{E946}', tr!("Propriedades"), "Alt+Enter", file, Do::About),
        ];
        let t = &self.theme;
        let menu = Menu::new(&self.gfx, &t.pal, &t.motion, t.glass, self.k, self.size, (x, y), &rows)?;
        self.root.Children()?.InsertAtTop(menu.root())?;
        self.menu = Some(menu);
        self.over(None)?;
        self.point()
    }

    // ---- o que se faz ----------------------------------------------------------------------

    fn act(&mut self, a: Act) -> Result<()> {
        match a {
            Act::Search => Ok(()),
            Act::Clear => {
                self.query = Field::default();
                self.focus = true;
                self.searched()
            }
            Act::Shield => {
                if end::elevate(self.hwnd) {
                    return self.act(Act::Quit);
                }
                Ok(())
            }
            Act::Min => {
                let _ = unsafe { ShowWindow(self.hwnd, SW_MINIMIZE) };
                Ok(())
            }
            Act::Max => {
                let _ = unsafe { ShowWindow(self.hwnd, if self.max { SW_RESTORE } else { SW_MAXIMIZE }) };
                Ok(())
            }
            Act::Quit => {
                unsafe { PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))? };
                Ok(())
            }
            Act::Card(i) => match [By::Cpu, By::Mem, By::Gpu, By::Io].get(i) {
                Some(b) if self.columns().contains(b) => self.act(Act::Sort(*b)),
                _ => Ok(()),
            },
            Act::Only(on) => {
                self.only = on;
                self.bar()?;
                self.scroll_to(0.0, None)?;
                self.arrange(true)?;
                self.scroll_to(0.0, None)
            }
            Act::Sort(b) => {
                self.by = b;
                self.bar()?;
                self.cards(false)?;
                self.arrange(true)?;
                self.scroll_to(0.0, self.theme.motion.sink())?;
                self.refill()
            }
            Act::Cancel => self.unask(),
            Act::Sure => {
                let Some((_, name, v)) = self.ask.as_ref() else { return Ok(()) };
                let (name, v, tx, h) = (name.clone(), v.clone(), self.tx.clone(), self.hwnd.0 as isize);
                std::thread::spawn(move || {
                    let r = v.iter().map(end::end).collect();
                    let _ = tx.send(Msg::Ended(name, r));
                    post(h);
                });
                self.unask()
            }
            Act::Do(d) => {
                let Some((name, v)) = self.target() else { return Ok(()) };
                let path = v[0].path.clone();
                match (d, path) {
                    (Do::Front, _) => {
                        if let Some(p) = v.iter().find(|p| !p.windows.is_empty()) {
                            end::front(p);
                        }
                        Ok(())
                    }
                    (Do::Close, _) => {
                        v.iter().for_each(end::close);
                        self.say(&tr!("Pedi para {} fechar", name))
                    }
                    (Do::End, _) if Self::may_end(&v) => self.question(name, v, true),
                    (Do::Reveal, Some(p)) => {
                        end::reveal(&p);
                        Ok(())
                    }
                    (Do::CopyPath, Some(p)) => {
                        if ops::put_text(self.hwnd, &p.to_string_lossy()).is_ok() { self.say(tr!("Caminho copiado")) } else { Ok(()) }
                    }
                    (Do::About, p) => {
                        self.about = p;
                        Ok(())
                    }
                    _ => Ok(()),
                }
            }
        }
    }
    fn ended(&mut self, name: String, r: Vec<Done>) -> Result<()> {
        let n = |d: Done| r.iter().filter(|x| **x == d).count();
        let s = match (n(Done::Ended), n(Done::Denied), n(Done::Vital)) {
            (_, 0, 0) => tr!("{} foi encerrado", name),
            (0, _, 0) => tr!("O Windows não deixou: abra como administrador no escudo").into(),
            (0, _, _) => tr!("O Windows precisa de {}; nada foi encerrado", name),
            (a, ..) => tr!("Encerrei {} de {}; o resto pede administrador", a, r.len()),
        };
        self.say(&s)
    }
    fn searched(&mut self) -> Result<()> {
        self.bar()?;
        self.scroll_to(0.0, None)?;
        self.arrange(true)?;
        self.scroll_to(0.0, None)
    }
    fn move_by(&mut self, d: isize) -> Result<()> {
        if self.rows.is_empty() {
            return Ok(());
        }
        let last = self.rows.len() as isize - 1;
        let i = match self.chosen.as_ref().and_then(|c| self.rows.iter().position(|r| r.id == *c)) {
            Some(i) => (i as isize + d).clamp(0, last),
            None => if d > last { last } else { 0 },
        } as usize;
        self.chosen = Some(self.rows[i].id.clone());
        // Das setas em diante o teclado é da lista; voltar a digitar volta à busca.
        if std::mem::take(&mut self.focus) {
            self.bar()?;
        }
        let (y, t, h) = (i as f32 * ROW, self.scroll.target(), self.view().h - FOOT);
        let to = if y < t { y } else if y + ROW > t + h { y + ROW - h } else { t };
        if to != t {
            self.scroll_to(to, self.theme.motion.sink())?;
            self.refill()?;
        }
        self.pick()
    }
    fn key(&mut self, c: u16) -> Result<()> {
        let k = VIRTUAL_KEY(c);
        let (ctrl, shift, alt) = (win::held(VK_CONTROL), win::held(VK_SHIFT), win::held(VK_MENU));
        if self.ask.is_some() {
            return match k {
                VK_RETURN => self.act(Act::Sure),
                VK_ESCAPE => self.act(Act::Cancel),
                _ => Ok(()),
            };
        }
        if let Some(m) = &mut self.menu {
            let t = self.theme.motion;
            return match k {
                VK_UP | VK_DOWN => {
                    let i = m.step(k == VK_DOWN);
                    m.over(i, &t)
                }
                VK_RETURN => match m.at {
                    Some(i) => self.choose_menu(i),
                    None => Ok(()),
                },
                VK_ESCAPE => self.unmenu(),
                _ => Ok(()),
            };
        }
        match k {
            VK_F if ctrl => {
                self.focus = true;
                self.query.mark_all();
                return self.bar();
            }
            VK_W if ctrl => return self.act(Act::Quit),
            VK_C if ctrl && !self.focus => return self.act(Act::Do(Do::CopyPath)),
            VK_UP => return self.move_by(-1),
            VK_DOWN => return self.move_by(1),
            VK_PRIOR => return self.move_by(-((self.view().h / ROW) as isize - 2)),
            VK_NEXT => return self.move_by((self.view().h / ROW) as isize - 2),
            VK_RETURN if alt => return self.act(Act::Do(Do::About)),
            VK_RETURN => return self.act(Act::Do(Do::Front)),
            VK_F10 | VK_APPS => {
                let v = self.view();
                let Some(i) = self.chosen.as_ref().and_then(|c| self.rows.iter().position(|r| r.id == *c)) else { return Ok(()) };
                return self.open_menu(v.x + 90.0, (v.y + (i as f32 + 0.7) * ROW - self.scroll.target()).clamp(v.y, v.bottom()));
            }
            VK_ESCAPE => {
                if !self.query.is_empty() {
                    self.query = Field::default();
                    self.focus = false;
                    return self.searched();
                }
                (self.focus, self.chosen) = (false, None);
                self.bar()?;
                return self.pick();
            }
            _ => {}
        }
        if self.focus && !(k == VK_DELETE && self.query.caret == self.query.string().chars().count() && self.chosen.is_some()) {
            return match self.query.key(k, ctrl, shift) {
                Did::Changed => self.searched(),
                Did::Moved => self.bar(),
                Did::Nothing => Ok(()),
            };
        }
        match k {
            VK_DELETE => self.act(Act::Do(Do::End)),
            VK_HOME => self.move_by(-1_000_000),
            VK_END => self.move_by(1_000_000),
            VK_LEFT | VK_RIGHT => {
                let Some(i) = self.chosen.as_ref().and_then(|c| self.rows.iter().position(|r| r.id == *c)) else { return Ok(()) };
                let r = &self.rows[i];
                let open = self.open.contains(&self.groups[r.g].key);
                if k == VK_RIGHT && r.many && !open {
                    return self.toggle(i);
                }
                if k == VK_LEFT && open {
                    // De um processo, volta para o programa dele e fecha.
                    let up = (0..=i).rev().find(|j| self.rows[*j].kid.is_none()).unwrap_or(i);
                    self.chosen = Some(self.rows[up].id.clone());
                    return self.toggle(up);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn mail(&mut self) -> Result<()> {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Sample(s) => {
                    self.count = s.all.len();
                    self.total = s.total;
                    self.groups = group(s.all);
                    self.cards(true)?;
                    self.bar()?;
                    self.arrange(false)?;
                    self.scroll_to(self.scroll.target(), None)?;
                }
                Msg::Art(p) => {
                    let Key::Own(path, _) = p.key else { continue };
                    // Com tudo começando junto, o Windows às vezes não responde: a próxima leitura pede de novo.
                    if p.image.is_none() {
                        let n = self.tries.entry(path.clone()).or_default();
                        *n += 1;
                        if *n < 6 {
                            continue;
                        }
                    }
                    self.icons.insert(path, p.image.map(|(w, h, b)| Bitmap::new(w, h, b)));
                    self.refill()?;
                }
                Msg::Ended(name, r) => self.ended(name, r)?,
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
                if self.mouse.replace(at) == Some(at) {
                    return Ok(());
                }
                self.moved = Instant::now();
                if self.marking {
                    self.query.caret = self.gfx.shared.char_at(&self.query.string(), 13.0, 400, at.0 - self.query_x);
                    return self.bar();
                }
                if self.rail.is_some() {
                    return self.slide(at.1);
                }
                if let Some(m) = &mut self.menu {
                    let i = m.find(at.0, at.1);
                    return m.over(i, &self.theme.motion);
                }
                if self.pressed.is_some() {
                    return Ok(());
                }
                self.over(self.find(at.0, at.1))?;
                self.point()
            }
            Ev::Leave => {
                self.mouse = None;
                self.over(None)?;
                self.point()
            }
            Ev::Down(x, y) | Ev::Double(x, y) => {
                let at = dip(x, y);
                (self.mouse, self.moved) = (Some(at), Instant::now());
                self.down(at.0, at.1, matches!(e, Ev::Double(..)))
            }
            Ev::Up(x, y) => {
                let (x, y) = dip(x, y);
                (self.rail, self.marking) = (None, false);
                let Some(a) = self.pressed.take() else { return Ok(()) };
                self.ch.btn.squeeze(0.0, self.theme.motion.bounce())?;
                if self.find(x, y).is_some_and(|h| h.1 == a) {
                    self.act(a)?;
                }
                Ok(())
            }
            Ev::Right(x, y) => {
                let (x, y) = dip(x, y);
                self.mouse = Some((x, y));
                self.unmenu()?;
                if let Some(i) = self.row(x, y) {
                    self.chosen = Some(self.rows[i].id.clone());
                    self.pick()?;
                }
                Ok(())
            }
            Ev::Menu(x, y) => {
                let (x, y) = dip(x, y);
                if self.row(x, y).is_some() { self.open_menu(x, y) } else { Ok(()) }
            }
            Ev::Away => self.unmenu(),
            Ev::Lost => {
                (self.rail, self.marking, self.pressed) = (None, false, None);
                Ok(())
            }
            Ev::Wheel(d, ..) => {
                if self.ask.is_some() {
                    return Ok(());
                }
                self.unmenu()?;
                self.scroll_to(self.scroll.target() - d as f32 / 120.0 * ROW * 3.0, self.theme.motion.sink())?;
                self.later(CLEAN, 450);
                self.refill()
            }
            Ev::Key(c) => self.key(c),
            Ev::Char(c) => {
                if c.is_control() || win::held(VK_CONTROL) && !win::held(VK_MENU) || self.menu.is_some() || self.ask.is_some() || !self.focus && c == ' ' {
                    return Ok(());
                }
                // Começar a digitar já é procurar.
                if !self.focus {
                    self.focus = true;
                    self.query = Field::new(&self.query.string());
                }
                self.query.insert(c.encode_utf8(&mut [0; 4]));
                self.searched()
            }
            Ev::Size(w, h) => {
                let s = (w as f32 / k, h as f32 / k);
                if s == self.size && self.max == unsafe { IsZoomed(self.hwnd).as_bool() } {
                    return Ok(());
                }
                self.size = s;
                self.unmenu()?;
                self.layout()
            }
            Ev::Dpi(d) => {
                self.k = d as f32 / 96.0;
                self.icons.clear();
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
            Ev::Wake => self.mail(),
            Ev::MaxHover(on) => {
                if !on && self.over != Some(Act::Max) {
                    return Ok(());
                }
                self.over(self.hits.iter().find(|h| on && h.1 == Act::Max).copied())
            }
            Ev::MaxClick => self.act(Act::Max),
            Ev::Timer(id) => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), id);
                }
                match id {
                    CLEAN => {
                        let now = Instant::now();
                        let kids = self.ch.scroller.Children()?;
                        for l in self.lines.values().filter(|l| l.leaving.is_some_and(|t| t <= now)) {
                            kids.Remove(&l.root)?;
                        }
                        self.lines.retain(|_, l| l.leaving.is_none_or(|t| t > now));
                        let kids = self.root.Children()?;
                        for c in self.closing.iter().filter(|c| c.2 <= now) {
                            kids.Remove(&c.0)?;
                        }
                        self.closing.retain(|c| c.2 > now);
                        if !self.closing.is_empty() || self.lines.values().any(|l| l.leaving.is_some()) {
                            self.later(CLEAN, 120);
                        }
                        self.point()?;
                    }
                    TIP => self.tip()?,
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
