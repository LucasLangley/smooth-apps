//! O programa: o que está na tela, o que o ponteiro e o teclado fazem, e por onde se andou.
use smooth_base::tr;
use crate::art::{self, Key, Picture, Studio};
use crate::field::{Did, Field};
use crate::files::{self, Drive, Entry, Place, Sort};
use crate::halo::Halo;
use smooth_base::menu::{Item, Menu, Row};
use crate::ops::{self, Op};
use smooth_base::field::text_field;
use crate::page::{style, Art, Look, Page};
use crate::theme::{self, Theme};
use smooth_base::ground::ground;
use smooth_base::sheet::Sheet;
use smooth_base::stand;
use crate::win::{self, Ev};
use smooth_compose::parts::{glide as slide, Caret};
use smooth_compose::{Align, Bitmap, Gfx, Layer, Painter};
use smooth_shapes::color::{rgb, Color};
use smooth_motion::Spring;
use smooth_shapes::{rect, Rect};
use smooth_base::native::{self, Shell};
use smooth_ask::Request;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

mod choose;
mod more;
mod pair;
mod way;
mod work;
use choose::Pick;
use pair::{Pair, Side};
use work::{Ask, Fruit, Past, Then, Told, Work, DONE};

const SIDE: f32 = 212.0;
const BAR: f32 = win::CAPTION;
const PAD: f32 = 10.0;
const HEAD: f32 = 58.0;
const CLEAN: usize = 1;
const SEEK: usize = 2;
const RETRY: usize = 3;
const NOTE: usize = 4;
const FRESH: usize = 5;
const EDGE: usize = 6;
/// O que o Smooth Clip abre como vídeo.
const FILMS: [&str; 7] = ["mp4", "mov", "m4v", "mkv", "avi", "wmv", "webm"];
/// Altura da fileira de abas, que só aparece com duas ou mais.
const TABS: f32 = 42.0;
const WAIT: Duration = Duration::from_millis(700);
const MOST: usize = 1000;

enum Msg {
    Listed(u64, std::io::Result<Vec<Entry>>),
    Again(PathBuf, Vec<Entry>),
    Found(u64, Vec<Entry>, bool),
    Drives(Vec<Drive>),
    /// Há uma versão nova dos programas.
    News(String),
    Art(Picture),
    Done(Wish, Option<u32>, &'static str, Result<Told>),
    /// Um trabalho nosso acabou.
    Fruit(Wish, std::io::Result<Fruit>),
    /// Os nomes novos que a pessoa escolheu para vários.
    Names(Vec<(PathBuf, String)>),
    Rewound(Wish, &'static str, bool, Result<Told>),
    /// Quem pediu um arquivo respondeu.
    Heard,
    /// A imagem de disco ficou nesta letra; e se o disco saiu.
    Mounted(Option<PathBuf>),
    Ejected(bool),
    /// Se a imagem foi para o papel de parede.
    Walled(bool),
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Back,
    Forward,
    Up,
    Go(PathBuf),
    Search,
    /// Escrever o caminho.
    Way,
    Clear,
    NewTab,
    Tab(usize),
    CloseTab(usize),
    Sort(Sort),
    List(bool),
    Min,
    Max,
    Close,
    NewFolder,
    Name,
    Kinds,
    Accept,
    Cancel,
    Swap(bool),
    /// Parar o trabalho em andamento.
    Halt,
    /// O campo da senha, e tentar com ela.
    Key,
    Unlock,
    Update,
    /// Um lado só, ou dois.
    Split,
    /// Escolher a ordem numa lista, quando não cabem os três botões.
    Sorts,
}
#[derive(Clone)]
struct Hit {
    r: Rect,
    act: Act,
}

/// O que vem na linha de comando: uma pasta, ou um arquivo para mostrar já escolhido na pasta dele.
fn aim(arg: &Path) -> Option<(PathBuf, Option<PathBuf>)> {
    let t = arg.to_string_lossy();
    let t = t.strip_prefix("/select,").unwrap_or(&t);
    // O Windows escreve "C:\", e a barra antes das aspas faz delas parte do nome.
    let t = t.trim_matches('"');
    let p = if t.ends_with(':') { PathBuf::from(format!("{t}\\")) } else { std::path::absolute(t).ok()? };
    if p.is_dir() || files::zipped(&p).is_some() {
        return Some((p, None));
    }
    let up = p.parent().filter(|u| u.is_dir())?.to_path_buf();
    Some((up, p.exists().then_some(p)))
}
/// Como a próxima pasta entra em cena.
#[derive(Clone, Copy, PartialEq)]
enum How {
    /// Para dentro de um item; o ponto é relativo à área das pastas, em pixels.
    Dive(Option<(f32, f32)>),
    /// Para fora, de volta à pasta de cima.
    Climb,
    Aside,
}
/// Um lugar por onde se passou.
#[derive(Clone)]
struct Spot {
    path: PathBuf,
    scroll: f32,
    chosen: Option<PathBuf>,
}
enum Trail {
    /// Outra aba: o histórico já foi trocado.
    Tab,
    New,
    Back,
    Forward,
}
struct Trip {
    to: Spot,
    how: How,
    trail: Trail,
}

struct Tab {
    spot: Spot,
    back: Vec<Spot>,
    forward: Vec<Spot>,
}

/// O que o botão apertado está fazendo.
enum Hold {
    /// Sobre um item. `was`: já era um de vários escolhidos; `band`: arrastar daqui escolhe.
    Item { i: usize, at: (f32, f32), was: bool, band: bool },
    /// Um retângulo de seleção, do ponto onde começou no conteúdo.
    Band { from: (f32, f32), base: BTreeSet<usize> },
    /// A barra de rolagem: distância do ponteiro ao topo dela.
    Rail(f32),
    /// Marcando texto na busca ou no nome.
    Text,
}

/// O que escolher quando a pasta for lida de novo, depois de uma operação.
pub struct Wish {
    dir: PathBuf,
    after: Vec<PathBuf>,
    was: HashSet<PathBuf>,
    rename: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Open,
    OpenTab,
    /// Do outro lado da janela.
    Beside,
    CopyOver,
    MoveOver,
    Cut,
    Copy,
    Paste,
    CopyPath,
    Rename,
    /// Procurar vírus aqui.
    Guard,
    Clip,
    Resize,
    Compare,
    Mount,
    Eject,
    Edit,
    With,
    Terminal,
    Recycle,
    Send,
    Properties,
    More,
    NewFolder,
    NewText,
    /// Criar um atalho ao lado.
    Link,
    /// Pôr a imagem no papel de parede.
    Wall,
    /// Abrir como administrador.
    Boss,
    All,
    Refresh,
    Pack,
    Unpack,
    Undo,
    Redo,
}

/// Trabalhos do Windows com um laço só deles; rodam quando o programa não está ocupado.
pub enum Job {
    Drag(Vec<PathBuf>),
    More(Vec<PathBuf>),
    /// O que há dentro de um item do menu do Windows.
    Deeper(Rc<Shell>, native::Entry),
    Run(Rc<Shell>, native::Entry),
    Properties(Vec<PathBuf>),
}
pub fn perform(h: HWND, j: Job) {
    let r = match &j {
        Job::Drag(v) if files::zipped(&v[0]).is_some_and(|z| !z.1.is_empty()) => crate::with(|a| a.carry(v)).flatten().map_or(Ok(()), |v| ops::drag(h, &v)),
        Job::Drag(v) => ops::drag(h, v),
        // Montar o menu chama os outros programas, que podem demorar ou mandar mensagens.
        Job::More(v) => Shell::open(h, v, win::held(VK_SHIFT)).and_then(|s| {
            let s = Rc::new(s);
            let all = s.read(None);
            crate::with(|a| a.lay_shell(s, vec![(String::new(), all)])).unwrap_or(Ok(()))
        }),
        Job::Deeper(s, e) => {
            let v = s.read(Some(e));
            crate::with(|a| a.deeper(e.text.clone(), v)).unwrap_or(Ok(()))
        }
        Job::Run(s, e) => s.run(e),
        Job::Properties(v) => ops::properties(h, v),
    };
    crate::with(|a| {
        let gave_up = r.as_ref().is_err_and(|e| e.code() == HRESULT::from_win32(ERROR_CANCELLED.0));
        if r.is_err() && !gave_up && !matches!(j, Job::Drag(_)) {
            a.say(tr!("O Windows não conseguiu abrir isso"));
        }
        a.undrag();
        a.again();
    });
}

/// Tudo o que é desenhado em volta das pastas. Refeito quando mudam as cores ou a escala.
struct Chrome {
    card: Halo,
    place: Halo,
    sort: Halo,
    list: Halo,
    hover: Halo,
    danger: Halo,
    /// Onde os arquivos arrastados vão cair, fora das pastas.
    drop: Halo,
    tab: Halo,
    tabs: Layer,
    side: Layer,
    bar: Layer,
    head: Layer,
    foot: Layer,
    pill: Layer,
    stage: ContainerVisual,
    clip: RectangleClip,
    thumb: Halo,
    caret: Caret,
    /// O lado que não está ativo.
    other: Side,
}

pub struct App {
    pub hwnd: HWND,
    gfx: Rc<Gfx>,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    theme: Theme,
    ch: Chrome,
    k: f32,
    /// Tamanho da janela, sem escala.
    size: (f32, f32),
    max: bool,
    hits: Vec<Hit>,
    hover: Option<Act>,
    pressed: Option<Act>,
    hold: Option<Hold>,
    menu: Option<Menu<Do>>,
    /// Em que o menu aberto age.
    subject: Vec<PathBuf>,
    /// Menus que ainda estão sumindo.
    closing: Vec<(Menu<Do>, Instant)>,
    sheet: Option<(Sheet, more::Deck)>,
    fading: Vec<(Sheet, Instant)>,
    /// Onde nasceu o último menu.
    origin: (f32, f32),
    pub job: Option<Job>,
    mouse: Option<(f32, f32)>,

    places: Vec<Place>,
    /// A versão nova dos programas, se houver.
    news: Option<String>,
    peek: smooth_base::peek::Peek,
    drives: Vec<Drive>,
    path: PathBuf,
    all: Vec<Entry>,
    failed: Option<String>,
    /// O zip em que estamos, quando a pasta à vista fica dentro de um.
    zip: Option<PathBuf>,
    work: Option<Work>,
    undo: Vec<Past>,
    redo: Vec<Past>,
    back: Vec<Spot>,
    forward: Vec<Spot>,
    tabs: Vec<Tab>,
    tab: usize,
    /// O aviso do Windows para a pasta à vista.
    watch: u32,
    hope: Option<Wish>,
    /// Já há uma leitura marcada por causa de uma mudança.
    stale: bool,
    cut: HashSet<PathBuf>,
    note: Option<String>,
    nudged: Instant,
    trip: Option<Trip>,
    page: Option<Page>,
    /// Com duas pastas lado a lado, a que não está ativa, e se a ativa é a da direita.
    pair: Option<Pair>,
    right: bool,
    leaving: Vec<(Page, Instant)>,
    list: bool,
    sort: (Sort, bool),

    query: Field,
    /// Onde o texto da busca começa na janela.
    query_x: f32,
    focus: bool,
    /// O caminho enquanto é escrito, e onde o texto começa na janela.
    way: Option<Field>,
    way_x: f32,
    /// A senha de um zip, enquanto é pedida; e a última que serviu, só na memória.
    ask: Option<Ask>,
    key: Option<(PathBuf, String)>,
    pick: Option<Pick>,
    seeking: bool,
    found: Vec<Entry>,

    art: HashMap<Key, Art>,
    clock: u64,
    studio: Studio,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    gen: Arc<AtomicU64>,
}

fn post(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(h as _)), win::WAKE, WPARAM(0), LPARAM(0));
    }
}
fn memory() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Smooth Files").join("estado.txt"))
}
fn px(r: Rect, k: f32) -> RECT {
    RECT { left: (r.x * k) as i32, top: (r.y * k) as i32, right: (r.right() * k) as i32, bottom: (r.bottom() * k) as i32 }
}

impl Chrome {
    fn new(gfx: &Rc<Gfx>, root: &ContainerVisual, t: &Theme, k: f32) -> Result<Chrome> {
        let c = &gfx.compositor;
        let p = &t.pal;
        root.Children()?.RemoveAll()?;
        let none = Color::WHITE.alpha(0.0);
        ground(gfx, root, t)?;
        let halo = |q: f32, fill: Color, line: Color| Halo::new(gfx, q * k, fill, line);
        let clip = c.CreateRectangleClip()?;
        let ch = Chrome {
            card: halo(16.0, p.card.alpha(p.card.a * 0.62), p.line)?,
            place: halo(10.0, p.raised.alpha(p.raised.a * 0.72), none)?,
            sort: halo(9.0, p.raised, none)?,
            list: halo(9.0, p.raised, none)?,
            hover: halo(9.0, p.glow, none)?,
            danger: halo(9.0, rgb(0xe5484d), none)?,
            drop: halo(10.0, p.accent.alpha(0.30), p.accent)?,
            tab: halo(11.0, p.raised.alpha(p.raised.a * 0.85), p.line)?,
            tabs: gfx.layer()?,
            side: gfx.layer()?,
            bar: gfx.layer()?,
            head: gfx.layer()?,
            foot: gfx.layer()?,
            pill: gfx.layer()?,
            stage: c.CreateContainerVisual()?,
            thumb: halo(3.0, p.dim.alpha(0.45), none)?,
            caret: Caret::new(gfx, p.accent)?,
            clip,
            other: Side { card: halo(16.0, p.card.alpha(p.card.a * 0.62), p.line)?, head: gfx.layer()?, stage: c.CreateContainerVisual()?, clip: c.CreateRectangleClip()?, thumb: halo(3.0, p.dim.alpha(0.45), none)? },
        };
        ch.stage.SetClip(&ch.clip)?;
        ch.other.stage.SetClip(&ch.other.clip)?;
        let kids = root.Children()?;
        for v in [&ch.card.visual, &ch.other.card.visual, &ch.tab.visual, &ch.place.visual, &ch.sort.visual, &ch.list.visual, &ch.hover.visual, &ch.danger.visual, &ch.drop.visual, &ch.side.visual, &ch.tabs.visual, &ch.bar.visual, &ch.head.visual, &ch.other.head.visual] {
            kids.InsertAtTop(v)?;
        }
        kids.InsertAtTop(&ch.other.stage)?;
        kids.InsertAtTop(&ch.stage)?;
        kids.InsertAtTop(&ch.foot.visual)?;
        kids.InsertAtTop(&ch.other.thumb.visual)?;
        kids.InsertAtTop(&ch.thumb.visual)?;
        kids.InsertAtTop(&ch.pill.visual)?;
        kids.InsertAtTop(&ch.caret.visual)?;
        ch.caret.visual.SetIsVisible(false)?;
        Ok(ch)
    }
}

impl App {
    /// Com `pick`, é a janela de abrir ou salvar de outro programa.
    pub fn new(start: Option<PathBuf>, pick: Option<Request>) -> Result<App> {
        let saved = memory().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        let get = |k: &str| saved.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).map(str::to_string);
        let num = |k: &str, d: f32| get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
        let size = (num("largura", 1120.0).clamp(780.0, 4000.0), num("altura", 720.0).clamp(480.0, 3000.0));
        let size = if pick.is_some() { (1000.0, 640.0) } else { size };
        let hwnd = win::create(win::Kind { class: w!("SmoothFiles"), title: smooth_base::shell::wide(tr!("Arquivos")), size, min: (780.0, 480.0), pump: crate::pump })?;
        if let Some(p) = &pick {
            choose::settle(hwnd, p.owner);
        }
        let _ = unsafe { windows::Win32::System::DataExchange::AddClipboardFormatListener(hwnd) };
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
        let (id, out) = (hwnd.0 as isize, tx.clone());
        let out = std::sync::Mutex::new(out);
        let studio = Studio::new(move |p| {
            let _ = out.lock().unwrap().send(Msg::Art(p));
            post(id);
        });
        let places = files::places();
        let mut c = RECT::default();
        unsafe { GetClientRect(hwnd, &mut c)? };
        let sort = match get("ordem").as_deref() {
            Some("data") => Sort::Time,
            Some("tamanho") => Sort::Size,
            _ => Sort::Name,
        };
        let mut a = App {
            hwnd,
            gfx,
            _target: target,
            root,
            theme,
            ch,
            k,
            size: (c.right as f32 / k, c.bottom as f32 / k),
            max: false,
            hits: vec![],
            hover: None,
            pressed: None,
            hold: None,
            menu: None,
            subject: vec![],
            closing: vec![],
            sheet: None,
            fading: vec![],
            origin: (0.0, 0.0),
            job: None,
            mouse: None,
            path: PathBuf::new(),
            drives: vec![],
            news: None,
            peek: Default::default(),
            all: vec![],
            failed: None,
            zip: None,
            work: None,
            undo: vec![],
            redo: vec![],
            back: vec![],
            forward: vec![],
            tabs: vec![],
            tab: 0,
            watch: 0,
            hope: None,
            stale: false,
            cut: HashSet::new(),
            note: None,
            nudged: Instant::now(),
            trip: None,
            page: None,
            pair: None,
            right: false,
            leaving: vec![],
            list: get("vista").as_deref() == Some("lista"),
            sort: (sort, get("inverso").as_deref() == Some("sim")),
            query: Field::default(),
            query_x: 0.0,
            focus: false,
            way: None,
            way_x: 0.0,
            ask: None,
            key: None,
            pick: None,
            seeking: false,
            found: vec![],
            art: HashMap::new(),
            clock: 0,
            studio,
            tx,
            rx,
            gen: Arc::default(),
            places,
        };
        a.frame();
        let start = match pick {
            Some(r) => {
                let p = Pick::new(r, a.tx.clone(), hwnd.0 as isize);
                let _ = unsafe { SetWindowTextW(hwnd, &HSTRING::from(&p.req.title)) };
                let dir = p.begin();
                a.pick = Some(p);
                dir
            }
            None => start,
        };
        let home = a.places.first().map(|p| p.path.clone()).unwrap_or_else(|| "C:\\".into());
        let (start, chosen) = start.and_then(|p| aim(&p)).unwrap_or((home, None));
        a.tabs.push(Tab { spot: Spot { path: start.clone(), scroll: 0.0, chosen: None }, back: vec![], forward: vec![] });
        let spot = chosen.map(|c| Spot { path: start.clone(), scroll: 0.0, chosen: Some(c) });
        a.go(start, How::Aside, Trail::New, spot);
        a.look_drives();
        if a.pick.is_none() {
            a.look_news();
        }
        work::sweep();
        a.layout(None)?;
        unsafe {
            // Do jeito que o atalho pede: normal, maximizada ou sem tomar o foco.
            // Nos testes ela trabalha escondida.
            if !cfg!(test) {
                let _ = ShowWindow(hwnd, if cfg!(debug_assertions) && a.pick.is_some() { SW_SHOWNA } else { SW_SHOWDEFAULT });
            }
        }
        if a.pick.is_some() {
            choose::ready(hwnd);
        }
        Ok(a)
    }
    pub fn save(&self) {
        let Some(f) = memory().filter(|_| self.pick.is_none()) else { return };
        let old = std::fs::read_to_string(&f).unwrap_or_default();
        let was = |k: &str| old.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).map(str::to_string);
        // Maximizada, fica guardado o tamanho de antes.
        let (w, h) = if self.max { (was("largura").unwrap_or("1120".into()), was("altura").unwrap_or("720".into())) } else { (format!("{:.0}", self.size.0), format!("{:.0}", self.size.1)) };
        let by = match self.sort.0 {
            Sort::Name => "nome",
            Sort::Time => "data",
            Sort::Size => "tamanho",
        };
        let yes = |b: bool| if b { "sim" } else { "nao" };
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, format!("largura={w}\naltura={h}\nvista={}\nordem={by}\ninverso={}\n", if self.list { "lista" } else { "grade" }, yes(self.sort.1)));
    }
    /// Um erro ao desenhar quase sempre é a placa de vídeo que foi trocada: refaz tudo.
    pub fn trouble(&mut self, _e: Error) {
        if self.gfx.recover() {
            let _ = self.rebuild();
        }
    }

    // ---- medidas -------------------------------------------------------------------------

    fn card(&self) -> Rect {
        self.half(false)
    }
    fn stage(&self) -> Rect {
        let c = self.card();
        rect(c.x, c.y + HEAD, c.w, c.h - HEAD - self.foot_tall())
    }
    fn view(&self) -> (f32, f32) {
        let s = self.stage();
        (s.w, s.h)
    }
    /// Durante uma busca os resultados são sempre uma lista.
    fn rows(&self) -> bool {
        self.list || !self.query.is_empty()
    }

    // ---- desenho em volta ------------------------------------------------------------------

    fn frame(&self) {
        let p = &self.theme.pal;
        let c = p.solid.mix(if p.dark { Color::WHITE } else { Color::BLACK }, 0.14);
        let q = |v: f32| (v * 255.0) as u32;
        win::frame(self.hwnd, p.dark, q(c.b) << 16 | q(c.g) << 8 | q(c.r));
    }
    fn rebuild(&mut self) -> Result<()> {
        self.leaving.clear();
        (self.menu, self.hold, self.sheet) = (None, None, None);
        self.closing.clear();
        self.fading.clear();
        self.ch = Chrome::new(&self.gfx, &self.root, &self.theme, self.k)?;
        self.hover = None;
        let old = self.page.take();
        self.layout(None)?;
        if let Some(o) = old {
            let mut p = self.make(o.items.clone())?;
            p.message = o.message.clone();
            p.pick(o.picked.clone(), o.chosen, &self.theme.motion)?;
            p.scroll_to(o.target(), None, Instant::now())?;
            self.ch.stage.Children()?.InsertAtTop(&p.root)?;
            self.page = Some(p);
        }
        if let (Some(s), Some(o)) = (self.far_stage(), self.pair.as_ref().and_then(|o| o.page.as_ref())) {
            let mut p = Page::new(&self.gfx, &self.theme.pal, self.k, (s.w, s.h), self.list, o.items.clone())?;
            p.message = o.message.clone();
            p.pick(o.picked.clone(), o.chosen, &self.theme.motion)?;
            p.scroll_to(o.target(), None, Instant::now())?;
            self.ch.other.stage.Children()?.InsertAtTop(&p.root)?;
            if let Some(o) = &mut self.pair {
                o.page = Some(p);
            }
        }
        self.bind()?;
        self.fill()
    }
    /// Põe tudo no lugar para o tamanho de agora.
    fn layout(&mut self, on: Option<Spring>) -> Result<()> {
        let k = self.k;
        self.unmenu()?;
        self.max = unsafe { IsZoomed(self.hwnd).as_bool() };
        let c = self.card();
        self.ch.card.go(c.scale(k), on, Duration::ZERO)?;
        slide(&self.ch.head.visual, (c.x * k).round(), (c.y * k).round(), on)?;
        let s = self.stage();
        slide(&self.ch.stage, (s.x * k).round(), (s.y * k).round(), on)?;
        self.ch.stage.SetSize(Vector2 { X: s.w * k, Y: s.h * k })?;
        let q = if self.pick.is_some() { Vector2::default() } else { Vector2 { X: 16.0 * k, Y: 16.0 * k } };
        self.ch.clip.SetRight(s.w * k)?;
        self.ch.clip.SetBottom(s.h * k - 1.0)?;
        self.ch.clip.SetBottomLeftRadius(q)?;
        self.ch.clip.SetBottomRightRadius(q)?;
        let (view, list) = (self.view(), self.rows());
        if let Some(p) = &mut self.page {
            p.set(None, list, view)?;
        }
        self.far_layout(on)?;
        self.chrome(on)?;
        self.bind()?;
        self.fill()
    }

    /// O nome de uma pasta para gente.
    fn title(&self, p: &Path) -> String {
        if let Some(x) = self.places.iter().find(|x| x.path == p) {
            return x.name.clone();
        }
        if let Some(d) = self.drives.iter().find(|d| d.path == p) {
            return d.name.clone();
        }
        files::alias(p).or_else(|| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_else(|| p.to_string_lossy().trim_end_matches('\\').to_string())
    }
    /// O caminho em pedaços clicáveis, começando no lugar conhecido mais próximo.
    fn crumbs(&self) -> Vec<(String, PathBuf)> {
        let mut out: Vec<(String, PathBuf)> = vec![];
        for a in self.path.ancestors() {
            out.push((self.title(a), a.to_path_buf()));
            if self.places.iter().any(|x| x.path == a) {
                break;
            }
        }
        out.reverse();
        out
    }
    /// O lugar da barra lateral em que estamos.
    fn here(&self) -> Option<PathBuf> {
        let home = self.places.first().map(|p| p.path.clone());
        if home.as_deref() == Some(&self.path) {
            return home;
        }
        let deep = self.places.iter().skip(1).filter(|p| self.path.starts_with(&p.path)).max_by_key(|p| p.path.as_os_str().len()).map(|p| p.path.clone());
        deep.or_else(|| home.filter(|h| self.path.starts_with(h))).or_else(|| self.drives.iter().find(|d| self.path.starts_with(&d.path)).map(|d| d.path.clone()))
    }

    /// Pinta a barra lateral, a de cima e o cabeçalho, e anota o que é clicável. Os destaques
    /// deslizam quando `glide` é dado.
    fn chrome(&mut self, glide: Option<smooth_motion::Spring>) -> Result<()> {
        self.sync();
        let k = self.k;
        let pal = self.theme.pal;
        let (w, h) = self.size;
        let mut hits: Vec<Hit> = vec![];
        let mut hit = |r: Rect, act: Act| hits.push(Hit { r, act });
        let now = self.theme.motion.content_in();

        // Barra lateral.
        let mut chosen = None;
        let here = self.here();
        // Sem altura para as barras de espaço, os discos ficam só com o nome.
        let tall = BAR + 4.0 + self.places.len() as f32 * 38.0 + 36.0 + self.drives.len() as f32 * 60.0 + 6.0;
        let short = tall > h;
        let name = self.pick.as_ref().map_or(tr!("Arquivos").to_string(), |p| p.req.title.clone());
        let picking = self.pick.is_some();
        let news = self.news.clone();
        self.ch.side.paint(SIDE, h, k, |p| {
            p.icon('\u{E8B7}', rect(18.0, 16.0, 24.0, 24.0), 16.0, pal.accent);
            p.text(&name, rect(48.0, 16.0, 118.0, 24.0), style(15.0, 650, pal.text, Align::Left));
            let plus = rect(SIDE - PAD - 34.0, 11.0, 34.0, 34.0);
            p.icon(if picking { '\u{E8F4}' } else { '\u{E710}' }, plus, if picking { 15.0 } else { 13.0 }, pal.dim);
            hit(plus, if picking { Act::NewFolder } else { Act::NewTab });
            let mut y = BAR + 4.0;
            let mut row = |p: &mut Painter, y: f32, tall: f32, icon: char, name: &str, path: &Path| {
                let r = rect(PAD, y, SIDE - PAD * 2.0, tall);
                let on = here.as_deref() == Some(path);
                if on {
                    chosen = Some(r);
                }
                p.icon(icon, rect(r.x + 10.0, y + 8.0, 20.0, 20.0), 15.0, if on { pal.accent } else { pal.dim });
                p.text(name, rect(r.x + 40.0, y + 7.0, r.w - 48.0, 22.0), style(13.5, if on { 600 } else { 450 }, pal.text, Align::Left));
                hit(r, Act::Go(path.to_path_buf()));
            };
            for x in &self.places {
                row(p, y, 36.0, x.icon, &x.name, &x.path);
                y += 38.0;
            }
            if !self.drives.is_empty() {
                p.text(tr!("Discos"), rect(PAD + 12.0, y + 12.0, 150.0, 18.0), style(11.5, 600, pal.faint, Align::Left));
                y += 36.0;
            }
            for d in &self.drives {
                row(p, y, if d.room.is_some() && !short { 58.0 } else { 36.0 }, d.icon, &d.name, &d.path);
                if let Some((free, total)) = d.room.filter(|_| !short) {
                    let used = 1.0 - free as f32 / total as f32;
                    let b = rect(PAD + 40.0, y + 31.0, SIDE - PAD * 2.0 - 54.0, 4.0);
                    p.fill(b, 2.0, pal.track);
                    p.fill(rect(b.x, b.y, (b.w * used).max(4.0), b.h), 2.0, if used > 0.92 { pal.warn } else { pal.accent });
                    p.text(&tr!("{} livres", files::size(free)), rect(b.x, y + 37.0, b.w, 16.0), style(11.0, 400, pal.dim, Align::Left));
                    y += 60.0;
                } else {
                    y += 38.0;
                }
            }
            // No pé da barra, se sobrar lugar.
            let r = rect(PAD, h - PAD - 36.0, SIDE - PAD * 2.0, 36.0);
            if let Some(v) = news.filter(|_| !picking && y < r.y) {
                p.fill(r, 11.0, pal.accent.alpha(0.16));
                p.icon('\u{E896}', rect(r.x + 10.0, r.y + 8.0, 20.0, 20.0), 14.0, pal.accent);
                p.text(&tr!("Versão {}", v), rect(r.x + 40.0, r.y + 7.0, r.w - 48.0, 22.0), style(13.0, 600, pal.accent, Align::Left));
                hit(r, Act::Update);
            }
        })?;
        match chosen {
            Some(r) => self.ch.place.go(r.scale(k), glide, now)?,
            None => self.ch.place.hide(now)?,
        }

        // Abas.
        let names: Vec<String> = if self.tabs.len() > 1 { self.tabs.iter().map(|t| self.title(&t.spot.path)).collect() } else { vec![] };
        let mut front = None;
        self.ch.tabs.visual.SetOffset(Vector3 { X: (SIDE * k).round(), Y: (BAR * k).round(), Z: 0.0 })?;
        self.ch.tabs.paint(w - SIDE, TABS, k, |p| {
            let gap = 6.0;
            let each = ((p.size.0 - PAD + gap) / names.len().max(1) as f32 - gap).min(196.0);
            for (i, n) in names.iter().enumerate() {
                let r = rect(i as f32 * (each + gap), 0.0, each, 34.0);
                let on = i == self.tab;
                if on {
                    front = Some(r.offset(SIDE, BAR));
                }
                hit(r.offset(SIDE, BAR), Act::Tab(i));
                let mut t = r.inset(12.0, 0.0);
                if each > 84.0 {
                    let c = rect(r.right() - 29.0, r.y + 5.0, 24.0, 24.0);
                    p.icon('\u{E711}', c, 9.0, pal.dim);
                    hit(c.offset(SIDE, BAR), Act::CloseTab(i));
                    t.w -= 20.0;
                }
                p.text(n, t, style(13.0, if on { 600 } else { 450 }, if on { pal.text } else { pal.dim }, Align::Left));
            }
        })?;
        match front {
            Some(r) => self.ch.tab.go(r.scale(k), glide, now)?,
            None => self.ch.tab.hide(now)?,
        }

        // Barra de cima.
        let crumbs = self.crumbs();
        let up = self.path.parent().is_some();
        let two = self.pair.is_some();
        let mut way_at = 0.0;
        let (mut caret_at, mut text_at, find) = (0.0, 0.0, (w * 0.22).clamp(140.0, 260.0) - (900.0 - w).max(0.0) * 0.3);
        let at = SIDE;
        self.ch.bar.visual.SetOffset(Vector3 { X: (at * k).round(), Y: 0.0, Z: 0.0 })?;
        self.ch.bar.paint(w - at, BAR, k, |p| {
            let y = 11.0;
            let mut x = 0.0;
            for (icon, act, on) in [('\u{E72B}', Act::Back, !self.back.is_empty()), ('\u{E72A}', Act::Forward, !self.forward.is_empty()), ('\u{E74A}', Act::Up, up)] {
                let r = rect(x, y, 34.0, 34.0);
                p.icon(icon, r, 14.0, if on { pal.text } else { pal.faint.alpha(pal.faint.a * 0.55) });
                if on {
                    hit(r.offset(at, 0.0), act);
                }
                x += 36.0;
            }
            if !picking {
                let r = rect(x, y, 34.0, 34.0);
                p.icon('\u{E89F}', r, 14.0, if two { pal.accent } else { pal.text });
                hit(r.offset(at, 0.0), Act::Split);
                x += 36.0;
            }
            // Botões da janela.
            let mut b = p.size.0 - PAD - 34.0;
            let square = if self.max { '\u{E923}' } else { '\u{E922}' };
            for (icon, act) in [('\u{E8BB}', Act::Close), (square, Act::Max), ('\u{E921}', Act::Min)].into_iter().take(if picking { 2 } else { 3 }) {
                let r = rect(b, y, 34.0, 34.0);
                p.icon(icon, r, 10.0, pal.text);
                hit(r.offset(at, 0.0), act);
                b -= 36.0;
            }
            // Busca.
            let s = rect(b + 34.0 - 8.0 - find, y, find, 34.0);
            p.fill(s, 11.0, pal.well);
            if self.focus {
                p.stroke(s, 11.0, 1.4, pal.accent.alpha(0.85));
            } else {
                p.stroke(s, 11.0, 1.0, pal.line);
            }
            p.icon('\u{E721}', rect(s.x + 8.0, s.y, 22.0, s.h), 13.0, pal.dim);
            hit(s.offset(at, 0.0), Act::Search);
            let t = rect(s.x + 34.0, s.y, s.w - 34.0 - 32.0, s.h);
            (caret_at, text_at) = (at + t.x, at + t.x);
            if self.query.is_empty() {
                p.text(tr!("Procurar aqui"), rect(t.x, t.y, t.w + 24.0, t.h), style(13.0, 400, pal.faint, Align::Left));
            } else {
                let (c, x) = text_field(p, &self.query, t, 400, &pal, false);
                (caret_at, text_at) = (at + c, at + x);
                let c = rect(s.right() - 29.0, s.y + 5.0, 24.0, 24.0);
                p.icon('\u{E711}', c, 10.0, pal.dim);
                hit(c.offset(at, 0.0), Act::Clear);
            }
            // Caminho.
            let c = rect(x + 6.0, y, s.x - 8.0 - x - 6.0, 34.0);
            p.fill(c, 11.0, pal.well);
            hit(c.offset(at, 0.0), Act::Way);
            if let Some(f) = &self.way {
                p.stroke(c, 11.0, 1.4, pal.accent.alpha(0.85));
                let (a, b) = text_field(p, f, c.inset(14.0, 0.0), 450, &pal, false);
                (caret_at, way_at) = (at + a, at + b);
                return;
            }
            p.stroke(c, 11.0, 1.0, pal.line);
            let widths: Vec<f32> = crumbs.iter().map(|(n, _)| p.measure(n, 13.0, 500).min(180.0) + 16.0).collect();
            let mut from = 0;
            let room = c.w - 12.0;
            while from + 1 < crumbs.len() && widths[from..].iter().sum::<f32>() + (crumbs.len() - from - 1) as f32 * 14.0 + if from > 0 { 20.0 } else { 0.0 } > room {
                from += 1;
            }
            let mut cx = c.x + 6.0;
            if from > 0 {
                p.text("…", rect(cx, c.y, 18.0, c.h), style(13.0, 500, pal.faint, Align::Center));
                cx += 20.0;
            }
            for i in from..crumbs.len() {
                let last = i + 1 == crumbs.len();
                let r = rect(cx, c.y + 4.0, widths[i].min((c.right() - 6.0 - cx).max(0.0)), c.h - 8.0);
                p.text(&crumbs[i].0, r.inset(8.0, 0.0), style(13.0, if last { 600 } else { 450 }, if last { pal.text } else { pal.dim }, Align::Left));
                // A pasta em que já se está não leva a lugar nenhum: clicar nela é escrever o caminho.
                hit(r.offset(at, 0.0), if last { Act::Way } else { Act::Go(crumbs[i].1.clone()) });
                cx = r.right();
                if !last {
                    p.icon('\u{E76C}', rect(cx, c.y, 14.0, c.h), 8.0, pal.faint);
                    cx += 14.0;
                }
            }
        })?;

        self.far_head()?;
        // Cabeçalho das pastas.
        let card = self.card();
        let shown = self.page.as_ref().map_or(0, |p| p.items.len());
        let looking = !self.query.is_empty();
        let title = if looking { format!("“{}”", self.query.string()) } else { self.title(&self.path) };
        let mut count = match (looking, shown) {
            (true, 0) if self.seeking => tr!("Procurando…").to_string(),
            (true, n) => format!("{n}{} {}{}", if n >= MOST { "+" } else { "" }, if n == 1 { tr!("resultado") } else { tr!("resultados") }, if self.seeking { tr!(", procurando…") } else { "" }),
            (_, 1) => tr!("1 item").into(),
            (_, n) => tr!("{} itens", n),
        };
        let picked = self.page.as_ref().map_or(0, |p| p.picked.len());
        if let Some(n) = &self.note {
            count = n.clone();
        } else if let (Some(p), true) = (&self.page, picked > 1) {
            let all = || p.picked.iter().filter_map(|i| p.items.get(*i));
            let total = if all().any(|e| e.dir) { String::new() } else { format!("  ·  {}", files::size(all().map(|e| e.size).sum())) };
            count = tr!("{}  ·  {} selecionados{}", count, picked, total);
        } else if let Some(e) = self.page.as_ref().and_then(|p| p.items.get(p.chosen?)) {
            let about = if e.dir { files::when(e.time) } else { format!("{} · {}", files::size(e.size), files::when(e.time)) };
            count = format!("{count}  ·  {}  ·  {about}", e.shown());
        }
        let (mut on_sort, mut on_list) = (None, None);
        self.ch.head.paint(card.w, HEAD, k, |p| {
            let mut x = p.size.0 - 14.0;
            let y = 13.0;
            let g = rect(x - 72.0, y, 72.0, 32.0);
            p.fill(g, 11.0, pal.well);
            for (i, (icon, list)) in [('\u{E80A}', false), ('\u{EA37}', true)].into_iter().enumerate() {
                let r = rect(g.x + 2.0 + i as f32 * 34.0, y + 2.0, 34.0, 28.0);
                let on = self.list == list;
                p.icon(icon, r, 14.0, if on { pal.text } else { pal.dim });
                if on {
                    on_list = Some(r.offset(card.x, card.y));
                }
                hit(r.offset(card.x, card.y), Act::List(list));
            }
            x = g.x - 10.0;
            let names = [(tr!("Nome"), Sort::Name, 72.0), (tr!("Data"), Sort::Time, 66.0), (tr!("Tamanho"), Sort::Size, 90.0)];
            let slim = card.w < 520.0;
            // Num lado estreito cabe só o que está valendo, que abre a lista.
            let names: Vec<_> = names.into_iter().filter(|n| !slim || n.1 == self.sort.0).collect();
            let wide = names.iter().map(|n| n.2).sum::<f32>() + 4.0;
            let g = rect(x - wide, y, wide, 32.0);
            p.fill(g, 11.0, pal.well);
            let mut sx = g.x + 2.0;
            for (name, by, sw) in names {
                let r = rect(sx, y + 2.0, sw, 28.0);
                let on = self.sort.0 == by;
                let t = style(12.5, if on { 600 } else { 450 }, if on { pal.text } else { pal.dim }, Align::Center);
                if on {
                    let tw = p.measure(name, 12.5, 600);
                    p.text(name, rect(r.x, r.y, r.w - 12.0, r.h), t);
                    p.icon(if self.sort.1 { '\u{E70D}' } else { '\u{E70E}' }, rect(r.x + (r.w - 12.0 + tw) / 2.0 + 3.0, r.y, 12.0, r.h), 8.0, pal.dim);
                    on_sort = Some(r.offset(card.x, card.y)).filter(|_| !slim);
                } else {
                    p.text(name, r, t);
                }
                hit(r.offset(card.x, card.y), if slim { Act::Sorts } else { Act::Sort(by) });
                sx += sw;
            }
            let room = g.x - 12.0 - 20.0;
            p.text(&title, rect(20.0, 9.0, room, 26.0), style(18.0, 650, pal.text, Align::Left));
            p.text(&count, rect(20.0, 33.0, room, 18.0), style(12.0, 400, pal.dim, Align::Left));
        })?;
        for (halo, r) in [(&self.ch.sort, on_sort), (&self.ch.list, on_list)] {
            match r {
                Some(r) => halo.go(r.scale(k), glide, now)?,
                None => halo.hide(now)?,
            }
        }

        // O cursor do campo em que se escreve.
        (self.query_x, self.way_x) = (text_at, way_at);
        let one = |f: &Field| f.span().0 == f.span().1;
        let top = (if let Some(f) = &self.way { one(f) } else { self.focus && one(&self.query) }).then(|| rect(caret_at, 19.0, 1.4, 18.0));
        let caret = self.foot(&mut hits)?.or(top);
        let caret = match self.pill(&mut hits)? {
            Some(r) => r,
            None => caret,
        };
        self.ch.caret.visual.SetIsVisible(caret.is_some())?;
        if let Some(r) = caret {
            self.ch.caret.place(r.scale(k))?;
        }

        let in_bar: Vec<RECT> = hits.iter().filter(|h| h.r.y < BAR && h.act != Act::Max).map(|h| px(h.r, k)).collect();
        let max = hits.iter().find(|h| h.act == Act::Max).map(|h| px(h.r, k)).unwrap_or_default();
        win::spots(in_bar, max);
        self.hits = hits;
        // O que estava sob o ponteiro pode ter sumido ou mudado de lugar.
        let over = self.hover.take();
        self.over(over.filter(|a| self.hits.iter().any(|h| h.act == *a)))
    }

    fn over(&mut self, act: Option<Act>) -> Result<()> {
        let m = self.theme.motion;
        let (ch, t) = (&self.ch, m.content_in());
        match act.as_ref().and_then(|a| self.hits.iter().find(|h| h.act == *a)) {
            Some(h) if h.act == Act::Close => {
                ch.hover.hide(t)?;
                ch.danger.go(h.r.scale(self.k), None, t)?;
            }
            // Os campos e os botões cheios já parecem o que são.
            Some(h) if ![Act::Search, Act::Way, Act::Name, Act::Accept, Act::Swap(true), Act::Key, Act::Unlock].contains(&h.act) => {
                ch.danger.hide(t)?;
                let r = h.r.scale(self.k);
                // Só desliza entre vizinhos; de longe, some aqui e aparece lá.
                let near = ch.hover.at().is_some_and(|o| (o.cx() - r.cx()).abs() < 110.0 * self.k && (o.cy() - r.cy()).abs() < 80.0 * self.k);
                if !near {
                    ch.hover.hide(Duration::ZERO)?;
                }
                ch.hover.go(r, m.follow(), t)?;
            }
            _ => {
                ch.hover.hide(t)?;
                ch.danger.hide(t)?;
            }
        }
        self.hover = act;
        Ok(())
    }

    // ---- pastas ----------------------------------------------------------------------------

    fn make(&self, items: Vec<Entry>) -> Result<Page> {
        Page::new(&self.gfx, &self.theme.pal, self.k, self.view(), self.rows(), items)
    }
    /// Pinta o que falta e pede as imagens que ainda não há.
    fn fill(&mut self) -> Result<()> {
        let now = Instant::now();
        self.clock += 1;
        let ask = (192.0 * self.k) as i32;
        let mut jobs: Vec<art::Job> = vec![];
        let both = [self.page.as_ref(), self.pair.as_ref().and_then(|o| o.page.as_ref())];
        for e in both.into_iter().flatten().flat_map(|p| &p.items[p.visible(now)]) {
            let Some(j) = art::job(e, ask) else { continue };
            match self.art.get_mut(&j.key) {
                Some(a) => {
                    a.used = self.clock;
                    if a.again.is_some_and(|t| t <= now) {
                        a.again = None;
                        jobs.push(j);
                    }
                }
                None if !jobs.iter().any(|o| o.key == j.key) => jobs.push(j),
                None => {}
            }
        }
        self.studio.want(jobs);
        let mut look = Look { pal: &self.theme.pal, art: &self.art, places: &self.places, root: None, cut: &self.cut };
        if let Some(p) = self.pair.as_mut().and_then(|o| o.page.as_mut()) {
            p.paint(&look, now)?;
        }
        look.root = (!self.query.is_empty()).then_some(self.path.as_path());
        match &mut self.page {
            Some(p) => p.paint(&look, now),
            None => Ok(()),
        }
    }
    /// Liga a barra de rolagem à página de agora.
    fn bind(&mut self) -> Result<()> {
        if let (Some(s), Some(o)) = (self.far_stage(), &self.pair) {
            self.tie(&self.ch.other.thumb, o.page.as_ref(), s)?;
        }
        self.tie(&self.ch.thumb, self.page.as_ref(), self.stage())
    }
    fn tie(&self, thumb: &Halo, p: Option<&Page>, s: Rect) -> Result<()> {
        let k = self.k;
        let Some(p) = p.filter(|p| p.max() > 0.5) else { return thumb.hide(Duration::ZERO) };
        let (max, v) = (p.max(), &thumb.visual);
        let (top, tall) = Self::rail_of(p, s);
        thumb.go(rect((s.right() - 9.0) * k, top * k, 5.0 * k, tall * k), None, Duration::ZERO)?;
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("{} + Clamp(-s.Offset.Y / {}, 0, 1) * {}", (s.y + 4.0) * k, max * k, (s.h - 12.0 - tall) * k)))?;
        x.SetReferenceParameter(h!("s"), &p.scroller)?;
        v.StartAnimation(h!("Offset.Y"), &x)
    }
    /// Topo e altura da barra de rolagem.
    fn rail(&self) -> (f32, f32) {
        let s = self.stage();
        self.page.as_ref().map_or((s.y, 0.0), |p| Self::rail_of(p, s))
    }
    fn rail_of(p: &Page, s: Rect) -> (f32, f32) {
        let tall = ((s.h - 12.0) * s.h / p.grid.total()).max(34.0);
        let at = if p.max() > 0.0 { p.target() / p.max() } else { 0.0 };
        (s.y + 4.0 + at * (s.h - 12.0 - tall), tall)
    }
    fn scroll(&mut self, y: f32, glide: bool) -> Result<()> {
        let on = if glide { self.theme.motion.sink() } else { None };
        if let Some(p) = &mut self.page {
            p.scroll_to(y, on, Instant::now())?;
        }
        self.fill()?;
        self.later(CLEAN, 450);
        self.point()
    }
    fn later(&self, id: usize, ms: u32) {
        unsafe {
            SetTimer(Some(self.hwnd), id, ms, None);
        }
    }

    fn go(&mut self, to: PathBuf, how: How, trail: Trail, spot: Option<Spot>) {
        let gen = self.gen.fetch_add(1, Ordering::SeqCst) + 1;
        let to = spot.unwrap_or(Spot { path: to, scroll: 0.0, chosen: None });
        let (tx, h, p) = (self.tx.clone(), self.hwnd.0 as isize, to.path.clone());
        self.trip = Some(Trip { to, how, trail });
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Listed(gen, files::list(&p)));
            post(h);
        });
    }
    fn spot(&self) -> Spot {
        let p = self.page.as_ref();
        Spot { path: self.path.clone(), scroll: p.map_or(0.0, |p| p.target()), chosen: p.and_then(|p| Some(p.items.get(p.chosen?)?.path.clone())) }
    }
    /// A pasta foi lida: troca de cena.
    fn arrive(&mut self, r: std::io::Result<Vec<Entry>>) -> Result<()> {
        let Some(t) = self.trip.take() else { return Ok(()) };
        if !self.path.as_os_str().is_empty() && self.path != t.to.path {
            let s = self.spot();
            match t.trail {
                Trail::Tab => {}
                Trail::New => {
                    self.back.push(s);
                    self.forward.clear();
                }
                Trail::Back => {
                    self.back.pop();
                    self.forward.push(s);
                }
                Trail::Forward => {
                    self.forward.pop();
                    self.back.push(s);
                }
            }
        }
        let closed = r.as_ref().is_err_and(|e| work::want(e).is_some());
        self.failed = r.as_ref().err().map(|e| match e.kind() {
            _ if closed => tr!("Este arquivo pede a senha até para mostrar o que tem dentro").into(),
            _ if e.to_string() == smooth_zip::MISSING => tr!("Falta um pedaço deste arquivo nesta pasta").into(),
            std::io::ErrorKind::PermissionDenied if e.to_string().contains("senha") => tr!("Este arquivo tem uma senha de um tipo que ainda não sei abrir").into(),
            std::io::ErrorKind::PermissionDenied => tr!("O Windows não deixa abrir esta pasta").into(),
            std::io::ErrorKind::NotFound => tr!("Esta pasta não existe mais").into(),
            std::io::ErrorKind::InvalidData | std::io::ErrorKind::UnexpectedEof => tr!("Este arquivo está estragado ou incompleto").into(),
            _ => tr!("Não foi possível abrir esta pasta").to_string(),
        });
        self.all = r.unwrap_or_default();
        let mut all = std::mem::take(&mut self.all);
        self.sift(&mut all);
        self.all = all;
        files::sort(&mut self.all, self.sort.0, self.sort.1);
        self.path = t.to.path.clone();
        self.zip = files::zipped(&self.path).map(|z| z.0);
        self.tabs[self.tab].spot = t.to.clone();
        ops::unwatch(std::mem::replace(&mut self.watch, ops::watch(self.hwnd, &self.path)));
        self.query = Field::default();
        (self.focus, self.seeking, self.way) = (false, false, None);
        self.unmenu()?;
        self.hold = None;
        self.found.clear();
        if self.pick.is_none() {
            let _ = unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(self.title(&self.path))) };
        }
        self.left_book();
        self.swap(self.all.clone(), t.how, Some(&t.to))?;
        match self.zip.clone().filter(|_| closed) {
            Some(z) => self.closed_book(z, false),
            None => Ok(()),
        }
    }
    fn message(&self) -> Option<(char, String)> {
        if let Some(f) = self.failed.clone().filter(|_| self.query.is_empty()) {
            // O cadeado é só do que está fechado; o resto é um problema.
            let hurt = [tr!("Falta um pedaço deste arquivo nesta pasta"), tr!("Este arquivo está estragado ou incompleto"), tr!("Esta pasta não existe mais"), tr!("Não foi possível abrir esta pasta")];
            return Some((if hurt.contains(&f.as_str()) { '\u{E7BA}' } else { '\u{E72E}' }, f));
        }
        if self.query.is_empty() {
            let t = match &self.pick {
                Some(p) if p.req.kind == smooth_ask::Kind::Folder => tr!("Não há outra pasta aqui dentro"),
                Some(p) if !p.req.masks(p.at).is_empty() => tr!("Nenhum arquivo deste tipo aqui"),
                _ if self.packed() => tr!("Não há nada aqui dentro"),
                _ => tr!("Esta pasta está vazia"),
            };
            return Some(('\u{E8B7}', t.into()));
        }
        (!self.seeking).then(|| ('\u{E721}', tr!("Nada com “{}” por aqui", self.query.string())))
    }
    /// A página nova entra e a de agora sai.
    fn swap(&mut self, items: Vec<Entry>, how: How, spot: Option<&Spot>) -> Result<()> {
        let m = self.theme.motion;
        let now = Instant::now();
        let mut p = self.make(items)?;
        if p.items.is_empty() {
            p.message = self.message();
        }
        if let Some(s) = spot {
            p.scroll_to(s.scroll, None, now)?;
            let i = s.chosen.as_ref().and_then(|c| p.items.iter().position(|e| e.path == *c));
            if let Some(i) = i {
                p.choose(Some(i), &m)?;
                p.reveal(i, None, now)?;
            }
        }
        let (vw, vh) = self.view();
        let mid = (vw * self.k / 2.0, vh * self.k / 2.0);
        // O ponto de onde se sai é o mesmo para onde se volta.
        let from = p.chosen.map(|i| p.grid.cell(i).offset(0.0, -p.target()).scale(self.k).center_point());
        let (at, enter, leave) = match how {
            How::Dive(at) => (at.unwrap_or(mid), 0.84, 1.14),
            How::Climb => (from.unwrap_or(mid), 1.12, 0.86),
            How::Aside => (mid, 0.965, 1.0),
        };
        self.ch.stage.Children()?.InsertAtTop(&p.root)?;
        if let Some(o) = self.page.replace(p) {
            o.leave(at, leave, &m)?;
            self.leaving.push((o, now + m.content_out() + Duration::from_millis(40)));
        }
        self.fill()?;
        if let Some(p) = &self.page {
            p.enter(at, enter, &m)?;
        }
        self.bind()?;
        self.chrome(m.follow())?;
        self.later(CLEAN, 200);
        self.point()
    }
    /// Mesma pasta, outra ordem, outros itens ou outra vista, sem mudar de cena.
    fn renew(&mut self, items: Vec<Entry>) -> Result<()> {
        let (view, list) = (self.view(), self.rows());
        let note = items.is_empty().then(|| self.message()).flatten();
        if let Some(p) = &mut self.page {
            p.message = note;
            p.set(Some(items), list, view)?;
        }
        self.bind()?;
        self.fill()?;
        self.chrome(self.theme.motion.follow())?;
        self.point()
    }

    fn open(&mut self, i: usize) -> Result<()> {
        let Some(p) = &self.page else { return Ok(()) };
        let Some(e) = p.items.get(i).cloned() else { return Ok(()) };
        let at = p.grid.cell(i).offset(0.0, -p.offset(Instant::now())).scale(self.k).center_point();
        if e.dir {
            self.go(e.path, How::Dive(Some(at)), Trail::New, None);
            return Ok(());
        }
        if e.ext() == "lnk" {
            if let Some(d) = files::shortcut(&e.path) {
                self.go(d, How::Dive(Some(at)), Trail::New, None);
                return Ok(());
            }
        }
        if self.pick.is_some() {
            if let Some(p) = &mut self.page {
                p.choose(Some(i), &self.theme.motion)?;
            }
            self.fill()?;
            self.chrome(None)?;
            return self.accept();
        }
        if e.packed {
            self.unpack(vec![e.path], Then::Launch);
            return Ok(());
        }
        if smooth_zip::known(&e.path) {
            self.go(e.path, How::Dive(Some(at)), Trail::New, None);
            return Ok(());
        }
        // Ninguém escolheu outro programa para as imagens de disco: abre aqui mesmo.
        if smooth_base::disc::image(&e.path) && stand::windows_own(&e.path) {
            self.mount(e.path);
            return Ok(());
        }
        launch(e.path);
        Ok(())
    }
    /// Põe a imagem de disco numa letra e entra nela.
    fn mount(&mut self, p: PathBuf) {
        self.say(tr!("Montando…"));
        let (tx, h) = (self.tx.clone(), self.hwnd.0 as isize);
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Mounted(smooth_base::disc::mount(&p).ok()));
            post(h);
        });
    }
    fn eject(&mut self, root: PathBuf) {
        // Quem está dentro dele sai antes.
        if self.path.starts_with(&root) {
            if let Some(p) = self.places.first() {
                self.go(p.path.clone(), How::Aside, Trail::New, None);
            }
        }
        let (tx, h) = (self.tx.clone(), self.hwnd.0 as isize);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            let _ = tx.send(Msg::Ejected(smooth_base::disc::eject(&root).is_ok()));
            post(h);
        });
    }
    fn act(&mut self, a: Act) -> Result<()> {
        match a {
            Act::Back => {
                if let Some(s) = self.back.last().cloned() {
                    let how = if self.path.starts_with(&s.path) { How::Climb } else { How::Aside };
                    self.go(s.path.clone(), how, Trail::Back, Some(s));
                }
            }
            Act::Forward => {
                if let Some(s) = self.forward.last().cloned() {
                    let how = if s.path.starts_with(&self.path) { How::Dive(None) } else { How::Aside };
                    self.go(s.path.clone(), how, Trail::Forward, Some(s));
                }
            }
            Act::Up => {
                if let Some(p) = self.path.parent().map(Path::to_path_buf) {
                    let s = Spot { path: p.clone(), scroll: 0.0, chosen: Some(self.path.clone()) };
                    self.go(p, How::Climb, Trail::New, Some(s));
                }
            }
            Act::Go(p) if p == self.path => {
                if !self.query.is_empty() {
                    return self.type_in(Field::default());
                }
                self.scroll(0.0, true)?;
            }
            Act::Go(p) => {
                let above = self.path.starts_with(&p);
                // Subindo pelo caminho, fica escolhida a pasta de onde se veio.
                let from = self.path.ancestors().find(|a| a.parent() == Some(&p)).map(Path::to_path_buf).filter(|_| above);
                let s = Spot { path: p.clone(), scroll: 0.0, chosen: from };
                self.go(p, if above { How::Climb } else { How::Aside }, Trail::New, Some(s));
            }
            Act::Search => {
                self.blur();
                self.focus = true;
                self.chrome(None)?;
            }
            Act::Clear => self.type_in(Field::default())?,
            Act::NewTab => {
                let home = self.places.first().map_or_else(|| self.path.clone(), |p| p.path.clone());
                self.open_tab(home, true)?;
            }
            Act::Tab(i) => self.turn_to(i)?,
            Act::CloseTab(i) => self.close_tab(i)?,
            Act::Sort(by) => {
                // De novo no mesmo, inverte. Datas e tamanhos começam pelo maior.
                self.sort = if self.sort.0 == by { (by, !self.sort.1) } else { (by, by != Sort::Name) };
                files::sort(&mut self.all, self.sort.0, self.sort.1);
                files::sort(&mut self.found, self.sort.0, self.sort.1);
                let v = if self.query.is_empty() { self.all.clone() } else { self.found.clone() };
                self.swap_same(v)?;
                self.far_sort()?;
            }
            Act::List(on) => {
                if self.list != on {
                    self.list = on;
                    self.far_layout(None)?;
                    self.bind()?;
                    if self.query.is_empty() {
                        self.swap_same(self.all.clone())?;
                    } else {
                        self.chrome(self.theme.motion.follow())?;
                    }
                }
            }
            Act::Min => unsafe {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            },
            Act::Max => unsafe {
                let _ = ShowWindow(self.hwnd, if self.max { SW_RESTORE } else { SW_MAXIMIZE });
            },
            Act::Way => self.write_way()?,
            Act::Update => {
                if let Some(x) = std::env::current_exe().ok().map(|e| e.with_file_name("Smooth Update.exe")).filter(|x| x.is_file()) {
                    let _ = std::process::Command::new(x).spawn();
                }
            }
            Act::Split if self.pair.is_some() => self.alone()?,
            Act::Split => self.beside(self.path.clone())?,
            Act::Sorts => {
                if let Some(r) = self.hits.iter().find(|h| h.act == Act::Sorts).map(|h| h.r) {
                    self.lay_sorts(r)?;
                }
            }
            Act::NewFolder => self.act_on(Do::NewFolder, vec![])?,
            // Os campos agem já ao apertar.
            Act::Name => {}
            Act::Kinds => {
                if let Some(r) = self.hits.iter().find(|h| h.act == Act::Kinds).map(|h| h.r) {
                    self.lay_kinds(r)?;
                }
            }
            Act::Halt => {
                self.halt();
                self.unask()?;
            }
            Act::Unlock => self.unlock()?,
            Act::Key => {}
            Act::Accept => self.accept()?,
            Act::Swap(yes) => self.swap_file(yes)?,
            Act::Close | Act::Cancel => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
        }
        Ok(())
    }
    /// Outra ordem ou outra vista: troca suave, mantendo o escolhido.
    fn swap_same(&mut self, v: Vec<Entry>) -> Result<()> {
        let s = Spot { scroll: 0.0, ..self.spot() };
        self.swap(v, How::Aside, Some(&s))
    }

    // ---- busca -----------------------------------------------------------------------------

    fn type_in(&mut self, q: Field) -> Result<()> {
        let same = q.string() == self.query.string();
        self.query = q;
        if same {
            return self.chrome(None);
        }
        // Abandona a busca anterior.
        self.gen.fetch_add(1, Ordering::SeqCst);
        self.trip = None;
        self.found.clear();
        let words = files::plain(self.query.string().trim());
        self.seeking = !words.is_empty();
        if words.is_empty() {
            if self.query.is_empty() {
                return self.swap(self.all.clone(), How::Aside, None);
            }
            return self.chrome(None);
        }
        // O que já está à mão aparece na hora; as subpastas vêm logo depois.
        self.found = self.all.iter().filter(|e| e.has(&words)).cloned().collect();
        self.later(SEEK, 160);
        if let Some(p) = &mut self.page {
            p.choose(None, &self.theme.motion)?;
            p.scroll_to(0.0, None, Instant::now())?;
        }
        self.renew(self.found.clone())
    }
    fn seek(&mut self) {
        let id = self.gen.load(Ordering::SeqCst);
        let (gen, tx, h) = (self.gen.clone(), self.tx.clone(), self.hwnd.0 as isize);
        let (root, q) = (self.path.clone(), self.query.string().trim().to_string());
        std::thread::spawn(move || {
            files::search(&root, &q, |v| {
                if gen.load(Ordering::SeqCst) != id {
                    return false;
                }
                if !v.is_empty() {
                    let _ = tx.send(Msg::Found(id, v, false));
                    post(h);
                }
                true
            });
            let _ = tx.send(Msg::Found(id, vec![], true));
            post(h);
        });
    }
    /// Pergunta se há versão nova, no máximo uma vez por dia, e só se a pessoa não desligou.
    fn look_news(&self) {
        let (tx, h) = (self.tx.clone(), self.hwnd.0 as isize);
        std::thread::spawn(move || {
            // O aviso não disputa com a abertura da janela.
            std::thread::sleep(Duration::from_secs(3));
            if let Some(v) = smooth_base::news::whisper() {
                let _ = tx.send(Msg::News(v));
                post(h);
            }
        });
    }
    fn look_drives(&self) {
        let (tx, h) = (self.tx.clone(), self.hwnd.0 as isize);
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Drives(files::drives()));
            post(h);
        });
    }
    /// Lê a pasta de novo, sem alarde.
    pub fn again(&self) {
        let (tx, h, p) = (self.tx.clone(), self.hwnd.0 as isize, self.path.clone());
        if self.trip.is_some() || p.as_os_str().is_empty() {
            return;
        }
        let far = self.pair.as_ref().map(|o| o.path.clone()).filter(|o| *o != p);
        std::thread::spawn(move || {
            for p in [Some(p), far].into_iter().flatten() {
                if let Ok(v) = files::list(&p) {
                    let _ = tx.send(Msg::Again(p, v));
                    post(h);
                }
            }
        });
    }

    fn mail(&mut self) -> Result<()> {
        let now = Instant::now();
        let mut art = false;
        let mut more = false;
        while let Ok(m) = self.rx.try_recv() {
            let id = self.gen.load(Ordering::SeqCst);
            match m {
                Msg::Listed(g, r) if g == id => self.arrive(r)?,
                Msg::Heard => self.heard(),
                Msg::Mounted(Some(root)) => {
                    self.look_drives();
                    self.go(root, How::Aside, Trail::New, None);
                }
                Msg::Walled(ok) => self.say(if ok { tr!("Papel de parede trocado") } else { tr!("O Windows não quis esta imagem") }),
                Msg::Mounted(None) => self.say(tr!("O Windows não conseguiu montar esta imagem")),
                Msg::Ejected(ok) => {
                    self.look_drives();
                    self.say(if ok { tr!("Pode tirar o disco") } else { tr!("Algum programa ainda usa este disco") });
                }
                Msg::Again(p, v) if p != self.path => self.far_again(&p, &v)?,
                Msg::Again(p, mut v) => {
                    self.far_again(&p, &v)?;
                    self.sift(&mut v);
                    files::sort(&mut v, self.sort.0, self.sort.1);
                    let new = v != self.all;
                    self.all = v;
                    if self.query.is_empty() {
                        if new || self.failed.is_some() {
                            self.failed = None;
                            self.renew(self.all.clone())?;
                        }
                        self.granted()?;
                    }
                }
                Msg::Found(g, v, end) if g == id => {
                    // Os desta pasta já estão na lista.
                    let mut new: Vec<Entry> = v.into_iter().filter(|e| e.path.parent() != Some(&self.path)).collect();
                    self.sift(&mut new);
                    self.found.extend(new);
                    if self.found.len() > MOST {
                        self.found.truncate(MOST);
                        self.gen.fetch_add(1, Ordering::SeqCst);
                        self.seeking = false;
                    }
                    self.seeking &= !end;
                    more = true;
                }
                Msg::News(v) => {
                    self.news = Some(v);
                    self.chrome(None)?;
                }
                Msg::Drives(d) => {
                    if d != self.drives {
                        self.drives = d;
                        self.chrome(None)?;
                    }
                }
                Msg::Done(w, turn, name, r) => self.finish(w, turn, name, r),
                Msg::Fruit(w, r) => self.fruit(w, r)?,
                Msg::Names(v) => self.start(Op::Names(v), None),
                Msg::Rewound(w, name, again, r) => self.rewound(w, name, again, r),
                Msg::Art(p) => {
                    let image = p.image.map(|(w, h, px)| Bitmap::new(w, h, px));
                    for page in [self.page.as_mut(), self.pair.as_mut().and_then(|o| o.page.as_mut())].into_iter().flatten() {
                        page.touch(&p.key, now);
                    }
                    let tries = self.art.get(&p.key).map_or(0, |a| a.tries) + 1;
                    let again = (p.pending && tries < 8).then(|| now + WAIT);
                    if again.is_some() {
                        self.later(RETRY, WAIT.as_millis() as u32 + 30);
                    }
                    self.art.insert(p.key, Art { image, thumb: p.thumb, used: self.clock, again, tries });
                    art = true;
                }
                _ => {}
            }
        }
        if more {
            files::sort(&mut self.found, self.sort.0, self.sort.1);
            self.renew(self.found.clone())?;
        }
        if art {
            if self.art.len() > 360 {
                let old = self.clock.saturating_sub(12);
                self.art.retain(|_, a| a.used >= old);
            }
            self.fill()?;
        }
        Ok(())
    }

    // ---- ponteiro e teclado -------------------------------------------------------------------

    fn find(&self, x: f32, y: f32) -> Option<&Hit> {
        // O último desenhado está por cima.
        self.hits.iter().rev().find(|h| h.r.contains(x, y))
    }
    /// Acende o que está sob o ponteiro.
    fn point(&mut self) -> Result<()> {
        let m = self.theme.motion;
        let now = Instant::now();
        if let Some(menu) = &mut self.menu {
            win::text_cursor(false);
            return match self.mouse.and_then(|(x, y)| menu.find(x, y)) {
                Some(i) => menu.over(Some(i), &m),
                None => Ok(()),
            };
        }
        if let Some((s, _)) = &mut self.sheet {
            win::text_cursor(false);
            return match self.mouse.and_then(|(x, y)| s.find(x, y)) {
                Some(i) => s.over(Some(i), &m),
                None => Ok(()),
            };
        }
        let act = self.mouse.and_then(|(x, y)| self.find(x, y)).map(|h| h.act.clone());
        let s = self.stage();
        let name = self.mouse.zip(self.page.as_ref()).is_some_and(|((x, y), p)| p.letter(x - s.x, y - s.y, now, false).is_some());
        win::text_cursor(name || [Act::Search, Act::Way, Act::Name].iter().any(|a| act.as_ref() == Some(a)));
        if act != self.hover {
            self.over(act.clone())?;
        }
        if let Some(p) = &self.page {
            let i = self.mouse.filter(|_| act.is_none() && self.hold.is_none() && !name).and_then(|(x, y)| p.at(x - s.x, y - s.y, now));
            p.over(i, &m, now)?;
        }
        if let (Some(s), Some(p)) = (self.far_stage(), self.pair.as_ref().and_then(|o| o.page.as_ref())) {
            let i = self.mouse.filter(|_| act.is_none() && self.hold.is_none()).and_then(|(x, y)| p.at(x - s.x, y - s.y, now));
            p.over(i, &m, now)?;
        }
        Ok(())
    }
    fn on_rail(&self, x: f32) -> bool {
        x >= self.stage().right() - 14.0 && self.page.as_ref().is_some_and(|p| p.max() > 0.5)
    }
    /// O ponteiro andou com o botão apertado.
    fn drag_to(&mut self, x: f32, y: f32) -> Result<()> {
        let s = self.stage();
        let now = Instant::now();
        let gfx = self.gfx.clone();
        let shared = &gfx.shared;
        match &self.hold {
            Some(Hold::Rail(grab)) => {
                let (_, tall) = self.rail();
                let max = self.page.as_ref().map_or(0.0, |p| p.max());
                self.scroll((y - grab - s.y - 4.0) / (s.h - 12.0 - tall).max(1.0) * max, false)
            }
            Some(Hold::Text) => {
                if let Some(p) = &mut self.page {
                    if let Some(i) = p.letter(x - s.x, y - s.y, now, true) {
                        if let Some(f) = p.field() {
                            f.caret = i;
                        }
                        return p.write();
                    }
                }
                if let Some((f, at, w)) = self.written() {
                    let i = shared.char_at(&f.string(), 13.0, w, x - at);
                    f.caret = i;
                }
                self.chrome(None)
            }
            Some(Hold::Item { at, band, .. }) => {
                let (at, band) = (*at, *band);
                if (x - at.0).abs().max((y - at.1).abs()) < 5.0 {
                    return Ok(());
                }
                self.hold = None;
                if band {
                    let top = self.page.as_ref().map_or(0.0, |p| p.offset(now));
                    self.hold = Some(Hold::Band { from: (at.0 - s.x, at.1 - s.y + top), base: BTreeSet::new() });
                    return self.stretch();
                }
                if let Some(p) = &self.page {
                    p.sel.squeeze(0.0, self.theme.motion.bounce())?;
                }
                // Sem o botão de fato apertado, o Windows soltaria os arquivos na mesma hora.
                if win::held(VK_LBUTTON) {
                    self.job = Some(Job::Drag(self.picks()));
                }
                Ok(())
            }
            Some(Hold::Band { .. }) => self.stretch(),
            None => Ok(()),
        }
    }
    /// Leva o retângulo de seleção até o ponteiro.
    fn stretch(&mut self) -> Result<()> {
        let (Some(Hold::Band { from, base }), Some((x, y)), s) = (&self.hold, self.mouse, self.stage()) else { return Ok(()) };
        let Some(p) = &mut self.page else { return Ok(()) };
        let (v, max) = (y - s.y, p.max());
        let far = if v < 0.0 { v } else { (v - s.h).max(0.0) };
        let top = (p.target() + far * 0.35).clamp(0.0, max);
        let (x, y) = ((x - s.x).clamp(2.0, s.w - 2.0), v.clamp(0.0, s.h) + top);
        let r = rect(from.0.min(x), from.1.min(y), (from.0 - x).abs().max(1.0), (from.1 - y).abs().max(1.0));
        p.band.go(r.scale(self.k), None, self.theme.motion.feedback().map_or(Duration::ZERO, |_| Duration::from_millis(80)))?;
        let set: BTreeSet<usize> = base.symmetric_difference(&p.grid.touching(r)).copied().collect();
        let new = set != p.picked;
        if new {
            let lead = set.last().copied();
            p.pick(set, lead, &self.theme.motion)?;
        }
        if far != 0.0 {
            // Fora da vista a página rola sozinha, mesmo com o ponteiro parado.
            self.later(EDGE, 16);
            if top != self.page.as_ref().map_or(0.0, |p| p.target()) {
                self.scroll(top, false)?;
            }
        }
        if new {
            self.fill()?;
            self.chrome(None)?;
        }
        Ok(())
    }
    fn down(&mut self, x: f32, y: f32, double: bool) -> Result<()> {
        let m = self.theme.motion;
        let now = Instant::now();
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        self.mouse = Some((x, y));
        if let Some(menu) = &self.menu {
            let i = menu.find(x, y);
            if i.is_none() && menu.r.contains(x, y) {
                return Ok(());
            }
            return match i {
                Some(i) => self.choose_menu(i),
                None => self.unmenu(),
            };
        }
        if let Some((sheet, _)) = &self.sheet {
            return match sheet.find(x, y) {
                Some(i) => self.choose_sheet(i),
                None if sheet.r.contains(x, y) => Ok(()),
                None => self.unmenu(),
            };
        }
        if !self.cross_at(x, y)? {
            return Ok(());
        }
        let s = self.stage();
        if let Some(p) = &mut self.page {
            if let Some(i) = p.letter(x - s.x, y - s.y, now, false) {
                if let Some(f) = p.field() {
                    if double {
                        f.mark_all();
                    } else {
                        f.mark(i, i);
                        self.hold = Some(Hold::Text);
                    }
                }
                return p.write();
            }
        }
        self.commit()?;
        if let Some(a) = &mut self.ask {
            match self.hits.iter().rev().find(|h| h.r.contains(x, y)).map(|h| &h.act) {
                Some(Act::Key) => {
                    if double {
                        a.f.mark_all();
                    } else {
                        let i = self.gfx.shared.char_at(&a.f.dots().string(), 13.0, 450, x - a.x);
                        a.f.mark(i, i);
                    }
                    return self.chrome(None);
                }
                Some(Act::Unlock | Act::Halt | Act::Close | Act::Min | Act::Max) => {}
                // Quem clica em outra coisa desistiu.
                _ => self.unask()?,
            }
        }
        if let Some(h) = self.find(x, y).cloned() {
            if h.act == Act::Way && self.way.is_none() {
                return self.write_way();
            }
            if [Act::Search, Act::Way, Act::Name].contains(&h.act) {
                let way = self.way.take().filter(|_| h.act == Act::Way);
                self.blur();
                (self.way, self.focus) = (way, h.act == Act::Search);
                if let Some(p) = &mut self.pick {
                    p.on = h.act == Act::Name;
                }
                let gfx = self.gfx.clone();
                if let Some((f, at, w)) = self.written() {
                    if double {
                        f.mark_all();
                    } else {
                        let i = gfx.shared.char_at(&f.string(), 13.0, w, x - at);
                        f.mark(i, i);
                        self.hold = Some(Hold::Text);
                    }
                }
                return self.chrome(None);
            }
            self.over(Some(h.act.clone()))?;
            let halo = if h.act == Act::Close { &self.ch.danger } else { &self.ch.hover };
            halo.squeeze(1.5 * self.k, m.feedback())?;
            self.pressed = Some(h.act);
            return Ok(());
        }
        if self.blur() {
            self.chrome(None)?;
        }
        if !s.contains(x, y) {
            return Ok(());
        }
        if self.on_rail(x) {
            let (top, tall) = self.rail();
            self.hold = Some(Hold::Rail(if y >= top && y < top + tall { y - top } else { tall / 2.0 }));
            return self.drag_to(x, y);
        }
        let Some(p) = &mut self.page else { return Ok(()) };
        let i = p.at(x - s.x, y - s.y, now);
        match i {
            Some(i) if double && !ctrl && !shift => return self.open(i),
            Some(i) => {
                let was = p.picked.contains(&i);
                if shift {
                    let a = p.anchor.or(p.chosen).unwrap_or(i);
                    let mut set: BTreeSet<usize> = (a.min(i)..=a.max(i)).collect();
                    if ctrl {
                        set.extend(&p.picked);
                    }
                    p.pick(set, Some(i), &m)?;
                    p.anchor = Some(a);
                } else if ctrl {
                    let mut set = p.picked.clone();
                    if !set.remove(&i) {
                        set.insert(i);
                    }
                    p.pick(set, Some(i), &m)?;
                    p.anchor = Some(i);
                } else if !was {
                    p.choose(Some(i), &m)?;
                } else if p.chosen != Some(i) {
                    // Um de vários: continuam todos, para poderem ser arrastados juntos.
                    p.pick(p.picked.clone(), Some(i), &m)?;
                }
                if p.chosen == Some(i) {
                    p.sel.squeeze(1.5 * self.k, m.feedback())?;
                }
                // Numa lista não há espaço vazio; longe do nome, arrastar escolhe.
                let c = p.grid.cell(i);
                let band = p.grid.list && !was && !ctrl && !shift && x - s.x > c.x + c.w * 0.45;
                if p.picked.contains(&i) {
                    self.hold = Some(Hold::Item { i, at: (x, y), was: was && !ctrl && !shift, band });
                }
            }
            None => {
                let base = if ctrl || shift { p.picked.clone() } else { BTreeSet::new() };
                if base.is_empty() {
                    p.choose(None, &m)?;
                }
                self.hold = Some(Hold::Band { from: (x - s.x, y - s.y + p.offset(now)), base });
            }
        }
        self.fill()?;
        self.chrome(None)
    }
    /// O campo em que se escreve, onde o texto dele começa e o peso da letra.
    fn written(&mut self) -> Option<(&mut Field, f32, u16)> {
        if let Some(f) = &mut self.way {
            return Some((f, self.way_x, 450));
        }
        match &mut self.pick {
            Some(p) if p.on => Some((&mut p.name, p.x, 450)),
            _ => Some((&mut self.query, self.query_x, 400)),
        }
    }
    fn up(&mut self, x: f32, y: f32) -> Result<()> {
        let m = self.theme.motion;
        let hold = self.hold.take();
        if let Some(p) = &mut self.page {
            p.sel.squeeze(0.0, m.bounce())?;
            p.band.hide(m.content_out())?;
        }
        if let Some(Hold::Item { i, was: true, .. }) = hold {
            if let Some(p) = &mut self.page {
                p.choose(Some(i), &m)?;
            }
            self.fill()?;
            self.chrome(None)?;
        }
        if let Some(a) = self.pressed.take() {
            let halo = if a == Act::Close { &self.ch.danger } else { &self.ch.hover };
            halo.squeeze(0.0, m.bounce())?;
            if self.find(x, y).is_some_and(|h| h.act == a) {
                self.act(a)?;
            }
        }
        Ok(())
    }

    // ---- abas ----------------------------------------------------------------------------------

    fn open_tab(&mut self, p: PathBuf, turn: bool) -> Result<()> {
        // Escolhendo um arquivo há uma pasta só à vista.
        if self.pick.is_some() {
            return self.act(Act::Go(p));
        }
        self.tabs.push(Tab { spot: Spot { path: p, scroll: 0.0, chosen: None }, back: vec![], forward: vec![] });
        if self.tabs.len() == 2 {
            self.layout(self.theme.motion.follow())?;
        }
        if turn {
            return self.turn_to(self.tabs.len() - 1);
        }
        self.chrome(self.theme.motion.follow())
    }
    fn turn_to(&mut self, i: usize) -> Result<()> {
        if i == self.tab || i >= self.tabs.len() {
            return Ok(());
        }
        self.commit()?;
        let spot = self.spot();
        let t = &mut self.tabs[self.tab];
        t.spot = spot;
        std::mem::swap(&mut t.back, &mut self.back);
        std::mem::swap(&mut t.forward, &mut self.forward);
        self.enter_tab(i)
    }
    fn enter_tab(&mut self, i: usize) -> Result<()> {
        self.tab = i;
        let t = &mut self.tabs[i];
        (self.back, self.forward) = (std::mem::take(&mut t.back), std::mem::take(&mut t.forward));
        let s = t.spot.clone();
        self.go(s.path.clone(), How::Aside, Trail::Tab, Some(s));
        self.chrome(self.theme.motion.follow())
    }
    fn close_tab(&mut self, i: usize) -> Result<()> {
        if self.tabs.len() < 2 {
            return self.act(Act::Close);
        }
        if i == self.tab {
            self.commit()?;
        }
        self.tabs.remove(i);
        let n = self.tabs.len();
        if i == self.tab {
            self.enter_tab(i.min(n - 1))?;
        } else if i < self.tab {
            self.tab -= 1;
        }
        if n == 1 {
            return self.layout(self.theme.motion.follow());
        }
        self.chrome(self.theme.motion.follow())
    }

    // ---- mexer nos arquivos ----------------------------------------------------------------------

    /// Os escolhidos, na ordem em que aparecem.
    fn picks(&self) -> Vec<PathBuf> {
        self.page.as_ref().map_or(vec![], |p| p.picked.iter().filter_map(|i| Some(p.items.get(*i)?.path.clone())).collect())
    }
    /// Um recado curto no cabeçalho.
    pub fn say(&mut self, s: &str) {
        self.note = Some(s.into());
        self.later(NOTE, 4000);
        let _ = self.chrome(None);
    }
    pub fn wish(&self, op: &Op) -> Wish {
        Wish { dir: self.path.clone(), after: op.after(), was: self.all.iter().map(|e| e.path.clone()).collect(), rename: false }
    }
    /// Faz em outra thread. `turn` é a vez da área de transferência a esvaziar se der certo.
    pub fn start(&mut self, op: Op, turn: Option<u32>) {
        let w = self.wish(&op);
        let (tx, h) = (self.tx.clone(), self.hwnd.0 as isize);
        std::thread::spawn(move || unsafe {
            use windows::Win32::System::Com::*;
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let r = ops::run_noted(&op, h, false);
            let _ = tx.send(Msg::Done(w, turn, Self::called(&op), r));
            post(h);
            CoUninitialize();
        });
    }
    pub fn finish(&mut self, w: Wish, turn: Option<u32>, name: &'static str, r: Result<Told>) {
        let done = matches!(r, Ok((true, _)));
        if done && turn == Some(ops::turn()) {
            ops::drop_held();
        }
        if turn.is_some() {
            self.cut.clear();
        }
        if let Ok((_, steps)) = &r {
            self.past(name, steps.clone());
        }
        // Cancelar não é erro: 0x800704C7 e 0x80270000 são o "Cancelar" do Windows.
        if r.as_ref().is_err_and(|e| ![0x800704C7u32, 0x80270000].contains(&(e.code().0 as u32))) {
            self.say(tr!("O Windows não conseguiu terminar"));
        }
        if w.dir != self.path {
            return;
        }
        if !self.query.is_empty() {
            self.found.retain(|e| ops::exists(&e.path));
            let words = files::plain(self.query.string().trim());
            let new: Vec<Entry> = w.after.iter().filter(|p| p.starts_with(&self.path) && !self.found.iter().any(|e| e.path == **p)).filter_map(|p| files::one(p)).filter(|e| e.has(&words)).collect();
            self.found.extend(new);
            files::sort(&mut self.found, self.sort.0, self.sort.1);
            let _ = self.renew(self.found.clone());
        } else if !done {
            // O nome mostrado já era o novo.
            let _ = self.renew(self.all.clone());
        }
        self.hope = Some(w);
        self.again();
    }
    /// A pasta foi lida depois de uma operação: escolhe o que ela trouxe.
    fn granted(&mut self) -> Result<()> {
        let Some(w) = self.hope.take().filter(|w| w.dir == self.path) else { return Ok(()) };
        let m = self.theme.motion;
        let Some(p) = &mut self.page else { return Ok(()) };
        let find = |f: &dyn Fn(&Entry) -> bool| -> BTreeSet<usize> { p.items.iter().enumerate().filter(|(_, e)| f(e)).map(|(i, _)| i).collect() };
        let mut set = find(&|e| !w.was.contains(&e.path));
        if set.is_empty() {
            set = find(&|e| w.after.contains(&e.path));
        }
        let Some(i) = set.first().copied() else { return Ok(()) };
        p.anchor = Some(i);
        p.pick(set, Some(i), &m)?;
        p.reveal(i, m.sink(), Instant::now())?;
        if w.rename {
            p.rename(i)?;
        }
        self.fill()?;
        self.later(CLEAN, 450);
        self.chrome(None)
    }
    /// Fecha o campo do nome e troca o nome, se mudou.
    fn commit(&mut self) -> Result<()> {
        let Some(p) = self.page.as_mut().filter(|p| p.editing()) else { return Ok(()) };
        let done = p.close()?;
        if let Some((i, name)) = done {
            let name = name.trim().trim_end_matches(['.', ' ']).to_string();
            if let Some(e) = p.items.get_mut(i).filter(|e| !name.is_empty() && e.shown() != name) {
                let op = Op::Rename(e.path.clone(), name.clone());
                e.name = name;
                e.alias = None;
                self.start(op, None);
            }
        }
        self.fill()?;
        self.chrome(None)
    }
    /// Quem pergunta os nomes é o Smooth Rename; a troca, e o voltar atrás, são daqui.
    fn many_names(&mut self, v: Vec<PathBuf>) {
        let Some(x) = ops::sibling("Rename") else { return };
        let (tx, h) = (self.tx.clone(), self.hwnd.0 as isize);
        std::thread::spawn(move || {
            use std::io::Write;
            use std::process::{Command, Stdio};
            let Ok(mut c) = Command::new(x).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn() else { return };
            let all: Vec<_> = v.iter().map(|p| p.to_string_lossy()).collect();
            if let Some(mut i) = c.stdin.take() {
                let _ = i.write_all(all.join("\n").as_bytes());
            }
            let Ok(o) = c.wait_with_output() else { return };
            let said = String::from_utf8_lossy(&o.stdout);
            // Um nome por linha, na mesma ordem; nada é desistir.
            let new: Vec<&str> = said.lines().collect();
            if new.len() == v.len() && new.iter().all(|n| !n.is_empty() && n.chars().all(ops::allowed)) {
                let pairs = v.into_iter().zip(new.iter().map(|n| n.to_string())).collect();
                let _ = tx.send(Msg::Names(pairs));
                post(h);
            }
        });
    }
    fn copy(&mut self, v: Vec<PathBuf>, cut: bool) -> Result<()> {
        if v.is_empty() {
            return Ok(());
        }
        match ops::put(&v, cut) {
            Ok(()) => self.cut = if cut { v.into_iter().collect() } else { HashSet::new() },
            Err(_) => self.say(tr!("Outro programa está usando a área de transferência")),
        }
        self.repaint()
    }
    /// Pinta de novo os itens à vista.
    fn repaint(&mut self) -> Result<()> {
        let (view, list) = (self.view(), self.rows());
        if let Some(p) = &mut self.page {
            p.set(None, list, view)?;
        }
        self.fill()
    }

    fn act_on(&mut self, d: Do, v: Vec<PathBuf>) -> Result<()> {
        // Dentro de um zip só se olha e se tira.
        if v.iter().any(|p| files::zipped(p).is_some_and(|z| !z.1.is_empty())) || self.packed() && [Do::Paste, Do::NewFolder, Do::NewText].contains(&d) {
            match d {
                Do::Cut | Do::Paste | Do::Rename | Do::Recycle | Do::NewFolder | Do::NewText | Do::Link | Do::Pack => {
                    self.say(tr!("Aqui dentro não dá para mudar nada; extraia primeiro"));
                    return Ok(());
                }
                Do::Copy => {
                    self.unpack(v, Then::Hold);
                    return Ok(());
                }
                Do::Open if v.len() > 1 => {
                    self.unpack(v, Then::Launch);
                    return Ok(());
                }
                Do::Properties | Do::More => return Ok(()),
                _ => {}
            }
        }
        match d {
            Do::Pack => self.pack(v),
            Do::Unpack => self.unpack(v, Then::Keep),
            Do::Undo => self.rewind(false),
            Do::Redo => self.rewind(true),
            Do::Open => {
                if let [one] = &v[..] {
                    if let Some(i) = self.page.as_ref().and_then(|p| p.items.iter().position(|e| e.path == *one)) {
                        return self.open(i);
                    }
                }
                if self.pick.is_some() {
                    return self.accept();
                }
                for p in v.into_iter().take(15) {
                    if p.is_dir() || files::zipped(&p).is_some() {
                        self.open_tab(p, false)?;
                    } else {
                        launch(p);
                    }
                }
            }
            Do::OpenTab => {
                for p in v.into_iter().take(15) {
                    self.open_tab(p, false)?;
                }
            }
            Do::Beside => {
                if let Some(p) = v.into_iter().next() {
                    self.beside(p)?;
                }
            }
            Do::CopyOver | Do::MoveOver => {
                if let Some(to) = self.far_path().filter(|_| !v.is_empty()) {
                    self.start(if d == Do::CopyOver { Op::Copy(v, to) } else { Op::Move(v, to) }, None);
                }
            }
            Do::Cut => self.copy(v, true)?,
            Do::Copy => self.copy(v, false)?,
            Do::Paste => match ops::held() {
                Some((v, true)) => self.start(Op::Move(v, self.path.clone()), Some(ops::turn())),
                Some((v, false)) => self.start(Op::Copy(v, self.path.clone()), None),
                None => {}
            },
            Do::CopyPath => {
                let t: Vec<String> = v.iter().map(|p| p.to_string_lossy().into_owned()).collect();
                let said = if ops::put_text(self.hwnd, &t.join("\r\n")).is_ok() { tr!("Caminho copiado") } else { tr!("Outro programa está usando a área de transferência") };
                self.say(said);
            }
            Do::Rename if v.len() > 1 => self.many_names(v),
            Do::Rename => {
                if let Some(p) = &mut self.page {
                    if let Some(i) = p.items.iter().position(|e| Some(&e.path) == v.first()) {
                        p.choose(Some(i), &self.theme.motion)?;
                        p.reveal(i, self.theme.motion.sink(), Instant::now())?;
                        p.rename(i)?;
                    }
                }
                self.focus = false;
                self.fill()?;
                self.chrome(None)?;
            }
            Do::Recycle => {
                if !v.is_empty() {
                    self.start(Op::Recycle(v), None);
                }
            }
            Do::Send => {
                // O Enviar recebe a lista toda de uma vez, aberto ou não.
                if let Some(x) = ops::sibling("Send") {
                    let _ = std::process::Command::new(x).args(v).spawn();
                }
            }
            Do::Clip => {
                if let Some(x) = ops::sibling("Clip") {
                    let _ = std::process::Command::new(x).args(v).spawn();
                }
            }
            Do::Guard => {
                if let Some(p) = v.first() {
                    ops::open_in("Guard", p);
                }
            }
            Do::Resize => {
                // Muitos caminhos não cabem na linha de comando: vão pela entrada.
                use std::io::Write;
                if let Some(mut c) = ops::sibling("Resize").and_then(|x| std::process::Command::new(x).arg("--lista").stdin(std::process::Stdio::piped()).spawn().ok()) {
                    let all: Vec<_> = v.iter().map(|p| p.to_string_lossy()).collect();
                    if let Some(mut i) = c.stdin.take() {
                        let _ = i.write_all(all.join("\n").as_bytes());
                    }
                }
            }
            Do::Mount => {
                if let Some(p) = v.into_iter().next() {
                    self.mount(p);
                }
            }
            Do::Eject => {
                if let Some(p) = v.into_iter().next() {
                    self.eject(p);
                }
            }
            Do::Compare => {
                if let Some(x) = ops::sibling("Compare") {
                    let _ = std::process::Command::new(x).args(v).spawn();
                }
            }
            Do::Edit => {
                if let Some(n) = v.first().and_then(|p| stand::editor(p)) {
                    stand::run(n, &v);
                }
            }
            Do::With => ops::open_with(self.hwnd, &v),
            Do::Terminal => {
                stand::run("Terminal", &v);
            }
            Do::Properties => self.job = Some(Job::Properties(v)),
            Do::More => self.job = Some(Job::More(v)),
            Do::NewFolder => {
                match ops::new_folder(&self.path) {
                    Ok(p) => self.born(tr!("a pasta nova"), vec![p], true),
                    Err(_) => self.say(tr!("O Windows não deixa criar pastas aqui")),
                }
            }
            Do::NewText => match ops::new_text(&self.path) {
                Ok(p) => self.born(tr!("o texto novo"), vec![p], true),
                Err(_) => self.say(tr!("O Windows não deixa criar arquivos aqui")),
            },
            Do::Link => {
                let made: Vec<PathBuf> = v.iter().filter_map(|p| ops::new_link(p).ok()).collect();
                if made.len() < v.len() {
                    self.say(tr!("O Windows não deixa criar atalhos aqui"));
                }
                if !made.is_empty() {
                    self.born(tr!("o atalho novo"), made, false);
                }
            }
            Do::Wall => {
                let (tx, h) = (self.tx.clone(), self.hwnd.0 as isize);
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Walled(v.first().is_some_and(|p| smooth_base::theme::hang(p))));
                    post(h);
                });
            }
            Do::Boss => {
                if let Some(p) = v.into_iter().next() {
                    std::thread::spawn(move || boss(&p));
                }
            }
            Do::All => {
                if let Some(p) = &mut self.page {
                    let n = p.items.len();
                    p.pick((0..n).collect(), p.chosen.or(n.checked_sub(1)), &self.theme.motion)?;
                }
                self.fill()?;
                self.chrome(None)?;
            }
            Do::Refresh => {
                self.look_drives();
                self.again();
            }
        }
        Ok(())
    }

    // ---- menu --------------------------------------------------------------------------------------

    /// Abre o menu num ponto da janela.
    fn show_menu(&mut self, x: f32, y: f32) -> Result<()> {
        self.unmenu()?;
        self.commit()?;
        let s = self.stage();
        let item = |icon: char, text: &'static str, keys: &'static str, act: Do| Row::Item(Item { icon, text, keys, on: true, red: act == Do::Recycle, act });
        let may = |r: Row<Do>, on: bool| match r {
            Row::Item(i) => Row::Item(Item { on, ..i }),
            r => r,
        };
        let side = self.find(x, y).and_then(|h| match &h.act {
            Act::Go(p) => Some(p.clone()),
            _ => None,
        });
        let mut rows = if let Some(p) = side {
            self.subject = vec![p];
            vec![item('\u{E8A7}', tr!("Abrir em nova aba"), "", Do::OpenTab), item('\u{E89F}', tr!("Abrir ao lado"), "", Do::Beside), item('\u{E8C8}', tr!("Copiar caminho"), "", Do::CopyPath), Row::Line, item('\u{F847}', tr!("Ejetar"), "", Do::Eject), item('\u{E946}', tr!("Propriedades"), "", Do::Properties), item('\u{E712}', tr!("Mais opções do Windows"), "", Do::More)]
        } else if !s.contains(x, y) {
            return Ok(());
        } else if self.picks().is_empty() {
            self.subject = vec![self.path.clone()];
            let here = self.query.is_empty() && self.failed.is_none();
            if self.packed() {
                let mut v = vec![may(item('\u{E8B7}', tr!("Extrair tudo"), "", Do::Unpack), self.failed.is_none()), Row::Line, item('\u{E8B3}', tr!("Selecionar tudo"), "Ctrl+A", Do::All)];
                if let Some(z) = &self.zip {
                    self.subject = vec![z.clone()];
                }
                if self.pick.is_some() {
                    v.remove(0);
                }
                v
            } else {
            vec![
                may(item('\u{E8F4}', tr!("Nova pasta"), "Ctrl+Shift+N", Do::NewFolder), here),
                may(item('\u{E8A5}', tr!("Novo arquivo de texto"), "", Do::NewText), here),
                may(item('\u{E77F}', tr!("Colar"), "Ctrl+V", Do::Paste), here && ops::any_held()),
                may(item('\u{E7A7}', tr!("Desfazer"), "Ctrl+Z", Do::Undo), !self.undo.is_empty()),
                Row::Line,
                item('\u{E8B3}', tr!("Selecionar tudo"), "Ctrl+A", Do::All),
                item('\u{E72C}', tr!("Atualizar"), "F5", Do::Refresh),
                item('\u{E8C8}', tr!("Copiar caminho"), "", Do::CopyPath),
                item('\u{E756}', tr!("Abrir o terminal aqui"), "", Do::Terminal),
                Row::Line,
                item('\u{E946}', tr!("Propriedades"), "", Do::Properties),
                item('\u{E712}', tr!("Mais opções do Windows"), "", Do::More),
            ]
            }
        } else if self.packed() {
            self.subject = self.picks();
            let n = self.subject.len();
            vec![
                may(item('\u{E8E5}', tr!("Abrir"), "Enter", Do::Open), n <= 15),
                Row::Line,
                item('\u{E8B7}', tr!("Extrair para fora"), "", Do::Unpack),
                item('\u{E8C8}', tr!("Copiar"), "Ctrl+C", Do::Copy),
                item('\u{E71B}', if n > 1 { tr!("Copiar caminhos") } else { tr!("Copiar caminho") }, "Ctrl+Shift+C", Do::CopyPath),
            ]
        } else {
            self.subject = self.picks();
            let n = self.subject.len();
            let dirs = self.page.as_ref().is_some_and(|p| p.picked.iter().all(|i| p.items[*i].dir));
            let mut v = vec![may(item('\u{E8E5}', tr!("Abrir"), "Enter", Do::Open), n <= 15)];
            if dirs {
                v.push(may(item('\u{E8A7}', tr!("Abrir em nova aba"), "", Do::OpenTab), n <= 15));
                v.push(may(item('\u{E89F}', tr!("Abrir ao lado"), "", Do::Beside), n == 1));
                v.push(may(item('\u{E756}', tr!("Abrir o terminal aqui"), "", Do::Terminal), n == 1));
            } else {
                if n == 1 && commands(&self.subject[0]) {
                    v.push(item('\u{E7EF}', tr!("Executar como administrador"), "", Do::Boss));
                }
                if n == 1 && stand::editor(&self.subject[0]).is_some() {
                    v.push(item('\u{E70F}', tr!("Editar"), "", Do::Edit));
                }
                if n == 1 && smooth_base::disc::image(&self.subject[0]) {
                    v.push(item('\u{E958}', tr!("Montar a imagem de disco"), "", Do::Mount));
                }
                v.push(item('\u{E7AC}', tr!("Abrir com…"), "", Do::With));
            }
            if self.far_path().is_some() {
                v.push(Row::Line);
                v.push(item('\u{E8C8}', tr!("Copiar para o outro lado"), "", Do::CopyOver));
                v.push(item('\u{E8DE}', tr!("Mover para o outro lado"), "", Do::MoveOver));
            }
            let zip = n == 1 && !dirs && smooth_zip::known(&self.subject[0]);
            v.extend([
                Row::Line,
                if zip { item('\u{E8B7}', tr!("Extrair aqui"), "", Do::Unpack) } else { item('\u{F012}', tr!("Compactar em zip"), "", Do::Pack) },
                Row::Line,
                item('\u{E8C6}', tr!("Recortar"), "Ctrl+X", Do::Cut),
                item('\u{E8C8}', tr!("Copiar"), "Ctrl+C", Do::Copy),
                item('\u{E71B}', if n > 1 { tr!("Copiar caminhos") } else { tr!("Copiar caminho") }, "Ctrl+Shift+C", Do::CopyPath),
                Row::Line,
                may(item('\u{E8AC}', if n > 1 { tr!("Renomear vários") } else { tr!("Renomear") }, "F2", Do::Rename), n == 1 || ops::sibling("Rename").is_some()),
                item('\u{E8A7}', if n > 1 { tr!("Criar atalhos") } else { tr!("Criar atalho") }, "", Do::Link),
                item('\u{E74D}', tr!("Mover para a Lixeira"), "Del", Do::Recycle),
                Row::Line,
                item('\u{E8B2}', if n > 1 { tr!("Juntar em um vídeo") } else { tr!("Cortar vídeo") }, "", Do::Clip),
                item('\u{E740}', if n > 1 { tr!("Redimensionar imagens") } else { tr!("Redimensionar imagem") }, "", Do::Resize),
                item('\u{E7F4}', tr!("Usar como papel de parede"), "", Do::Wall),
                item('\u{E89A}', tr!("Comparar"), "", Do::Compare),
                item('\u{E8EA}', tr!("Enviar para o celular"), "", Do::Send),
                item('\u{EA18}', tr!("Procurar vírus"), "", Do::Guard),
                item('\u{E946}', tr!("Propriedades"), "Alt+Enter", Do::Properties),
                item('\u{E712}', tr!("Mais opções do Windows"), "", Do::More),
            ]);
            v
        };
        // Pastas não vão pelo Wi-Fi, e sem o programa não há para onde mandar.
        if ops::sibling("Send").is_none() || self.subject.len() > 50 || !self.subject.iter().all(|p| p.is_file()) {
            rows.retain(|r| !matches!(r, Row::Item(i) if i.act == Do::Send));
        }
        if ops::sibling("Guard").is_none() || self.subject.len() != 1 {
            rows.retain(|r| !matches!(r, Row::Item(i) if i.act == Do::Guard));
        }
        if ops::sibling("Terminal").is_none() {
            rows.retain(|r| !matches!(r, Row::Item(i) if i.act == Do::Terminal));
        }
        // Só quando há um vídeo no meio, e nada que não caiba num vídeo.
        let film = |p: &PathBuf, more: &[&str]| p.extension().is_some_and(|e| FILMS.iter().chain(more).any(|x| e.eq_ignore_ascii_case(x)));
        if ops::sibling("Clip").is_none() || !self.subject.iter().any(|p| film(p, &[])) || !self.subject.iter().all(|p| film(p, &["jpg", "jpeg", "png", "mp3", "m4a", "wav"])) {
            rows.retain(|r| !matches!(r, Row::Item(i) if i.act == Do::Clip));
        }
        let picture = |p: &PathBuf| p.extension().is_some_and(|e| ["jpg", "jpeg", "png", "bmp", "webp", "heic", "heif", "avif", "tif", "tiff"].iter().any(|x| e.eq_ignore_ascii_case(x)));
        if ops::sibling("Resize").is_none() || self.subject.is_empty() || !self.subject.iter().all(picture) {
            rows.retain(|r| !matches!(r, Row::Item(i) if i.act == Do::Resize));
        }
        if self.subject.len() != 1 || !self.subject.iter().all(picture) {
            rows.retain(|r| !matches!(r, Row::Item(i) if i.act == Do::Wall));
        }
        if self.pick.is_some() {
            rows.retain(|r| !matches!(r, Row::Item(i) if [Do::Link, Do::Wall, Do::NewText].contains(&i.act)));
        }
        if !self.subject.first().is_some_and(|p| smooth_base::disc::loose(p)) {
            rows.retain(|r| !matches!(r, Row::Item(i) if i.act == Do::Eject));
        }
        // Dois arquivos, ou duas pastas.
        if ops::sibling("Compare").is_none() || self.subject.len() != 2 || self.subject[0].is_dir() != self.subject[1].is_dir() {
            rows.retain(|r| !matches!(r, Row::Item(i) if i.act == Do::Compare));
        }
        if self.pick.is_some() {
            rows.retain(|r| !matches!(r, Row::Item(i) if [Do::OpenTab, Do::Beside].contains(&i.act)));
        }
        let m = self.theme.motion;
        let menu = Menu::new(&self.gfx, &self.theme.pal, &m, self.theme.glass, self.k, self.size, (x, y), &rows)?;
        self.root.Children()?.InsertAtTop(menu.root())?;
        self.origin = (menu.r.x, menu.r.y);
        self.menu = Some(menu);
        self.over(None)?;
        if let Some(p) = &self.page {
            p.over(None, &m, Instant::now())?;
        }
        Ok(())
    }
    fn unmenu(&mut self) -> Result<()> {
        if let Some(menu) = self.menu.take() {
            let m = self.theme.motion;
            menu.close(&m)?;
            self.closing.push((menu, Instant::now() + m.content_out() + Duration::from_millis(30)));
            self.later(CLEAN, 200);
        }
        if let Some((s, _)) = self.sheet.take() {
            let m = self.theme.motion;
            s.close(&m)?;
            self.fading.push((s, Instant::now() + m.content_out() + Duration::from_millis(30)));
            self.later(CLEAN, 200);
        }
        Ok(())
    }
    fn choose_menu(&mut self, i: usize) -> Result<()> {
        let Some(d) = self.menu.as_ref().map(|m| m.act(i)) else { return Ok(()) };
        self.unmenu()?;
        let v = std::mem::take(&mut self.subject);
        self.act_on(d, v)
    }

    // ---- arquivos arrastados sobre a janela --------------------------------------------------------

    /// Em que pasta os arquivos cairiam, num ponto em pixels. Acende o lugar.
    pub fn dragged(&mut self, x: i32, y: i32, ok: impl Fn(&Path) -> bool) -> Option<PathBuf> {
        let (x, y) = (x as f32 / self.k, y as f32 / self.k);
        let ok = |p: &Path| files::zipped(p).is_none() && ok(p);
        let (m, now, s) = (self.theme.motion, Instant::now(), self.stage());
        let (mut to, mut spot, mut item, mut far) = (None, None, None, None);
        if let Some(h) = self.find(x, y) {
            let p = match &h.act {
                Act::Go(p) => Some(p),
                Act::Tab(i) if *i != self.tab => Some(&self.tabs[*i].spot.path),
                Act::Tab(_) | Act::Way => Some(&self.path),
                _ => None,
            };
            if let Some(p) = p.filter(|p| ok(p)) {
                (to, spot) = (Some(p.clone()), Some(h.r));
            }
        } else if let Some((p, i)) = self.far_drop(x, y).filter(|d| ok(&d.0)) {
            (to, far) = (Some(p), i);
        } else if s.contains(x, y) {
            let i = self.page.as_ref().and_then(|p| p.at(x - s.x, y - s.y, now));
            let dir = i.and_then(|i| self.page.as_ref()?.items.get(i)).filter(|e| e.dir).map(|e| e.path.clone());
            match dir {
                Some(d) if ok(&d) => (to, item) = (Some(d), i),
                Some(_) => {}
                None if self.query.is_empty() && self.failed.is_none() && ok(&self.path) => to = Some(self.path.clone()),
                None => {}
            }
            // Perto da borda de cima ou de baixo, a página anda.
            let by = if y < s.y + 34.0 { -70.0 } else if y > s.bottom() - 34.0 { 70.0 } else { 0.0 };
            if by != 0.0 && self.nudged.elapsed().as_millis() > 90 {
                self.nudged = now;
                let t = self.page.as_ref().map_or(0.0, |p| p.target());
                let _ = self.scroll(t + by, true);
            }
        }
        let _ = match spot {
            Some(r) => self.ch.drop.go(r.scale(self.k), m.follow(), m.content_in()),
            None => self.ch.drop.hide(m.content_out()),
        };
        if let Some(p) = &self.page {
            let _ = p.aim(item, &m);
        }
        if let Some(p) = self.pair.as_ref().and_then(|o| o.page.as_ref()) {
            let _ = p.aim(far, &m);
        }
        to
    }
    /// O meio de um item na tela, em pixels da janela.
    #[cfg(test)]
    pub fn spot_of(&self, name: &str) -> Option<(i32, i32)> {
        let (s, p) = (self.stage(), self.page.as_ref()?);
        let c = p.grid.cell(p.items.iter().position(|e| e.name == name)?).offset(s.x, s.y - p.target());
        Some(((c.cx() * self.k) as i32, (c.cy() * self.k) as i32))
    }
    pub fn undrag(&mut self) {
        let m = self.theme.motion;
        let _ = self.ch.drop.hide(m.content_out());
        if let Some(p) = &self.page {
            let _ = p.aim(None, &m);
        }
        if let Some(p) = self.pair.as_ref().and_then(|o| o.page.as_ref()) {
            let _ = p.aim(None, &m);
        }
    }

    fn step(&mut self, by: isize) -> Result<()> {
        let m = self.theme.motion;
        let Some(p) = &mut self.page else { return Ok(()) };
        if p.items.is_empty() {
            return Ok(());
        }
        let last = p.items.len() as isize - 1;
        let i = match p.chosen {
            // Uma linha acima da primeira não é lugar nenhum.
            Some(i) if (i as isize + by) < 0 && by.abs() > 1 && by != isize::MIN => i as isize,
            Some(i) => (i as isize).saturating_add(by).clamp(0, last),
            None if by == isize::MAX => last,
            None => 0,
        };
        let i = i as usize;
        if win::held(VK_SHIFT) {
            let a = p.anchor.or(p.chosen).unwrap_or(i);
            p.pick((a.min(i)..=a.max(i)).collect(), Some(i), &m)?;
            p.anchor = Some(a);
        } else {
            p.choose(Some(i), &m)?;
        }
        p.reveal(i, m.sink(), Instant::now())?;
        self.fill()?;
        self.later(CLEAN, 450);
        self.chrome(None)
    }
    /// Uma tecla dentro de um campo de texto, com copiar, recortar e colar.
    fn edit(h: HWND, f: &mut Field, k: VIRTUAL_KEY, ok: fn(char) -> bool) -> Did {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        match k {
            VK_C | VK_X if ctrl => {
                let t = f.marked();
                if t.is_empty() || ops::put_text(h, &t).is_err() || k == VK_C {
                    return Did::Nothing;
                }
                f.insert("");
                Did::Changed
            }
            VK_V if ctrl => {
                let t: String = ops::text().unwrap_or_default().chars().filter(|c| ok(*c)).take(2000).collect();
                f.insert(&t);
                Did::Changed
            }
            _ => f.key(k, ctrl, shift),
        }
    }
    fn key(&mut self, key: u16) -> Result<()> {
        let k = VIRTUAL_KEY(key);
        let (ctrl, alt, shift) = (win::held(VK_CONTROL), win::held(VK_MENU), win::held(VK_SHIFT));
        let m = self.theme.motion;
        if [VK_CONTROL, VK_SHIFT, VK_MENU].contains(&k) {
            return Ok(());
        }
        if let Some(menu) = &mut self.menu {
            return match k {
                VK_UP | VK_DOWN => {
                    let i = menu.step(k == VK_DOWN);
                    menu.over(i, &m)
                }
                VK_RETURN => match menu.at {
                    Some(i) => self.choose_menu(i),
                    None => Ok(()),
                },
                _ => self.unmenu(),
            };
        }
        if self.sheet.is_some() {
            return self.sheet_key(k);
        }
        if self.swapping() {
            return match k {
                VK_RETURN => self.swap_file(true),
                VK_ESCAPE => self.swap_file(false),
                _ => Ok(()),
            };
        }
        if let Some(p) = self.page.as_mut().filter(|p| p.editing()) {
            match k {
                VK_RETURN | VK_TAB => return self.commit(),
                VK_ESCAPE => {
                    p.close()?;
                    return self.fill();
                }
                _ => {}
            }
            if let Some(f) = p.field() {
                Self::edit(self.hwnd, f, k, ops::allowed);
            }
            return p.write();
        }
        if self.ask.is_some() {
            return self.ask_key(k);
        }
        if self.way.is_some() {
            return self.way_key(k);
        }
        match k {
            VK_F4 if alt => {}
            VK_L if ctrl => return self.write_way(),
            VK_D if alt => return self.write_way(),
            VK_F4 => return self.write_way(),
            VK_LEFT if alt => return self.act(Act::Back),
            VK_RIGHT if alt => return self.act(Act::Forward),
            VK_UP if alt => return self.act(Act::Up),
            VK_F5 => return self.act_on(Do::Refresh, vec![]),
            VK_F if ctrl => {
                self.blur();
                self.focus = true;
                self.query.mark_all();
                return self.chrome(None);
            }
            VK_1 if ctrl => return self.act(Act::List(false)),
            VK_2 if ctrl => return self.act(Act::List(true)),
            VK_T if ctrl => return self.act(Act::NewTab),
            VK_W if ctrl => return self.close_tab(self.tab),
            VK_TAB if ctrl => {
                let n = self.tabs.len();
                return self.turn_to((self.tab + if shift { n - 1 } else { 1 }) % n);
            }
            VK_F3 if self.pick.is_none() => return self.act(Act::Split),
            VK_TAB if !ctrl && self.pair.is_some() => return self.cross(),
            VK_N if ctrl && shift => {
                if self.query.is_empty() && self.failed.is_none() {
                    return self.act_on(Do::NewFolder, vec![]);
                }
                return Ok(());
            }
            VK_ESCAPE => {
                self.focus = false;
                if !self.query.is_empty() {
                    return self.type_in(Field::default());
                }
                if self.pick.is_some() {
                    return self.act(Act::Cancel);
                }
                if let Some(p) = &mut self.page {
                    p.choose(None, &m)?;
                }
                self.fill()?;
                return self.chrome(None);
            }
            _ => {}
        }
        if self.pick.as_ref().is_some_and(|p| p.on) {
            return self.name_key(k);
        }
        if self.focus {
            if [VK_DOWN, VK_RETURN, VK_UP].contains(&k) {
                // Daqui para as pastas.
                self.focus = false;
                return self.step(0);
            }
            let mut f = self.query.clone();
            return match Self::edit(self.hwnd, &mut f, k, |c| !c.is_control()) {
                Did::Nothing => Ok(()),
                _ => self.type_in(f),
            };
        }
        let picks = self.picks();
        let any = !picks.is_empty();
        match k {
            VK_A if ctrl => return self.act_on(Do::All, vec![]),
            VK_Z if ctrl => return self.act_on(if shift { Do::Redo } else { Do::Undo }, vec![]),
            VK_Y if ctrl => return self.act_on(Do::Redo, vec![]),
            VK_C if ctrl && shift => return self.act_on(Do::CopyPath, if any { picks } else { vec![self.path.clone()] }),
            VK_C if ctrl => return self.act_on(Do::Copy, picks),
            VK_X if ctrl => return self.act_on(Do::Cut, picks),
            VK_V if ctrl && self.query.is_empty() && self.failed.is_none() => return self.act_on(Do::Paste, vec![]),
            VK_DELETE => return self.act_on(Do::Recycle, picks),
            VK_F2 if picks.len() > 1 && ops::sibling("Rename").is_some() => return self.act_on(Do::Rename, picks),
            VK_F2 if any => return self.act_on(Do::Rename, self.page.as_ref().and_then(|p| Some(p.items.get(p.chosen?)?.path.clone())).into_iter().collect()),
            VK_RETURN if alt => return self.act_on(Do::Properties, if any { picks } else { vec![self.path.clone()] }),
            VK_RETURN if picks.len() > 1 => return self.act_on(Do::Open, picks),
            VK_APPS | VK_F10 if k == VK_APPS || shift => {
                let s = self.stage();
                let at = self.page.as_ref().and_then(|p| Some(p.grid.cell(p.chosen?).offset(s.x, s.y - p.target()).center_point()));
                let (x, y) = at.unwrap_or((s.x + 40.0, s.y + 40.0));
                return self.show_menu(x, y.clamp(s.y, s.bottom() - 1.0));
            }
            _ => {}
        }
        let cols = self.page.as_ref().map_or(1, |p| p.grid.cols) as isize;
        let rows = (self.view().1 / if self.rows() { 46.0 } else { 156.0 }).floor().max(1.0) as isize;
        match k {
            VK_RETURN => match self.page.as_ref().and_then(|p| p.chosen) {
                Some(i) => self.open(i),
                None => self.accept(),
            },
            VK_BACK => self.act(if self.back.is_empty() { Act::Up } else { Act::Back }),
            VK_LEFT => self.step(-1),
            VK_RIGHT => self.step(1),
            VK_UP => self.step(-cols),
            VK_DOWN => self.step(cols),
            VK_PRIOR => self.step(-cols * rows),
            VK_NEXT => self.step(cols * rows),
            VK_HOME => self.step(isize::MIN),
            VK_END => self.step(isize::MAX),
            _ => Ok(()),
        }
    }
    /// O que está escolhido e dá para mostrar: dentro de um zip não há arquivo de verdade.
    fn seen(&self) -> Option<PathBuf> {
        let p = self.page.as_ref()?;
        p.items.get(p.chosen?).filter(|e| !e.packed).map(|e| e.path.clone())
    }
    pub fn handle(&mut self, e: Ev) -> Result<()> {
        if e == Ev::Key(VK_ESCAPE.0) && self.peek.on() {
            self.peek.hide(self.hwnd);
            return Ok(());
        }
        let r = self.happen(e);
        let p = self.seen();
        self.peek.follow(self.hwnd, p.as_deref());
        r
    }
    fn happen(&mut self, e: Ev) -> Result<()> {
        let k = self.k;
        let dip = |x: i32, y: i32| (x as f32 / k, y as f32 / k);
        match e {
            Ev::Move(x, y) => {
                let (x, y) = dip(x, y);
                self.mouse = Some((x, y));
                if self.hold.is_some() {
                    return self.drag_to(x, y);
                }
                if self.pressed.is_some() {
                    return Ok(());
                }
                self.point()
            }
            Ev::Leave => {
                self.mouse = None;
                self.point()
            }
            Ev::Down(x, y) => {
                let (x, y) = dip(x, y);
                self.down(x, y, false)
            }
            Ev::Double(x, y) => {
                let (x, y) = dip(x, y);
                self.down(x, y, true)
            }
            Ev::Up(x, y) => {
                let (x, y) = dip(x, y);
                self.up(x, y)
            }
            Ev::Locked => Ok(()),
            Ev::Lost => {
                self.hold = None;
                match &self.page {
                    Some(p) => p.band.hide(self.theme.motion.content_out()),
                    None => Ok(()),
                }
            }
            Ev::Right(x, y) => {
                let (x, y) = dip(x, y);
                self.mouse = Some((x, y));
                self.unmenu()?;
                self.commit()?;
                self.hold = None;
                if let Some(p) = &self.page {
                    p.band.hide(self.theme.motion.content_out())?;
                }
                self.cross_at(x, y)?;
                let (s, now) = (self.stage(), Instant::now());
                if s.contains(x, y) && self.find(x, y).is_none() {
                    if let Some(p) = &mut self.page {
                        let i = p.at(x - s.x, y - s.y, now);
                        if i.is_none_or(|i| !p.picked.contains(&i)) {
                            p.choose(i, &self.theme.motion)?;
                        }
                    }
                    self.fill()?;
                    self.chrome(None)?;
                }
                Ok(())
            }
            Ev::Menu(x, y) => {
                let (x, y) = dip(x, y);
                self.show_menu(x, y)
            }
            Ev::Middle(x, y) => {
                let (x, y) = dip(x, y);
                self.unmenu()?;
                match self.find(x, y).map(|h| h.act.clone()) {
                    Some(Act::Tab(i) | Act::CloseTab(i)) => return self.close_tab(i),
                    Some(Act::Go(p)) => return self.open_tab(p, false),
                    Some(_) => return Ok(()),
                    None => {}
                }
                self.cross_at(x, y)?;
                let s = self.stage();
                let dir = self.page.as_ref().and_then(|p| p.items.get(p.at(x - s.x, y - s.y, Instant::now())?)).filter(|e| e.dir).map(|e| e.path.clone());
                match dir {
                    Some(d) => self.open_tab(d, false),
                    None => Ok(()),
                }
            }
            Ev::Away => {
                self.unmenu()?;
                self.commit()
            }
            Ev::Changed => {
                // Muitas mudanças seguidas valem por uma.
                if !std::mem::replace(&mut self.stale, true) {
                    self.later(FRESH, 180);
                }
                Ok(())
            }
            Ev::Clip => {
                if !self.cut.is_empty() && !ops::ours() {
                    self.cut.clear();
                    return self.repaint();
                }
                Ok(())
            }
            Ev::Side(_) if self.menu.is_some() || self.sheet.is_some() => self.unmenu(),
            Ev::Side(back) => self.act(if back { Act::Back } else { Act::Forward }),
            Ev::Wheel(d, ..) => {
                if let Some((s, _)) = &mut self.sheet {
                    s.roll(-d as f32 / 120.0 * 96.0, self.theme.motion.sink())?;
                    return self.point();
                }
                self.unmenu()?;
                if let Some((x, y)) = self.mouse {
                    if self.far_scroll(x, y, -d as f32 / 120.0 * 132.0)? {
                        return Ok(());
                    }
                }
                let y = self.page.as_ref().map_or(0.0, |p| p.target());
                self.scroll(y - d as f32 / 120.0 * 132.0, true)
            }
            Ev::Key(v) => self.key(v),
            Ev::Char(c) => {
                if c.is_control() || win::held(VK_CONTROL) && !win::held(VK_MENU) {
                    return Ok(());
                }
                if self.menu.is_some() || self.sheet.is_some() || self.swapping() {
                    return Ok(());
                }
                if let Some(a) = &mut self.ask {
                    a.f.insert(c.encode_utf8(&mut [0; 4]));
                    a.wrong = false;
                    return self.chrome(None);
                }
                if let Some(p) = &mut self.page {
                    if let Some(f) = p.field() {
                        if ops::allowed(c) {
                            f.insert(c.encode_utf8(&mut [0; 4]));
                        }
                        return p.write();
                    }
                }
                if let Some(f) = &mut self.way {
                    f.insert(c.encode_utf8(&mut [0; 4]));
                    return self.chrome(None);
                }
                if self.pick.as_ref().is_some_and(|p| p.on) {
                    return self.name_char(c);
                }
                // Começar a digitar já é procurar.
                let mut f = self.query.clone();
                if !self.focus {
                    if c == ' ' {
                        let p = self.seen();
                        self.peek.toggle(self.hwnd, p.as_deref());
                        return Ok(());
                    }
                    self.focus = true;
                    f = Field::new(&f.string());
                }
                f.insert(c.encode_utf8(&mut [0; 4]));
                self.type_in(f)
            }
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
                let mut c = RECT::default();
                unsafe { GetClientRect(self.hwnd, &mut c)? };
                self.size = (c.right as f32 / self.k, c.bottom as f32 / self.k);
                self.art.clear();
                self.rebuild()
            }
            Ev::Active(true) => {
                self.look_drives();
                self.again();
                Ok(())
            }
            Ev::Active(false) => {
                self.unmenu()?;
                self.commit()
            }
            // Só os outros programas usam.
            Ev::Alt(_) | Ev::Drop | Ev::Tray(_) | Ev::Scrolled | Ev::Covered | Ev::Hot(_) | Ev::Dial(..) => Ok(()),
            Ev::Settings => {
                let t = theme::read();
                let same = t.pal == self.theme.pal && t.motion == self.theme.motion && t.glass == self.theme.glass && t.font == self.theme.font;
                if same {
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
            Ev::Devices => {
                self.look_drives();
                Ok(())
            }
            Ev::Wake => self.mail(),
            Ev::Timer(id) => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), id);
                }
                if id == SEEK {
                    if self.seeking {
                        self.seek();
                    }
                    return Ok(());
                }
                match id {
                    RETRY => return self.fill(),
                    FRESH => {
                        self.stale = false;
                        self.again();
                        return Ok(());
                    }
                    NOTE => {
                        self.note = None;
                        return self.chrome(None);
                    }
                    DONE => return self.working(),
                    EDGE => return if matches!(self.hold, Some(Hold::Band { .. })) { self.stretch() } else { Ok(()) },
                    _ => {}
                }
                let now = Instant::now();
                let stage = self.ch.stage.Children()?;
                for (p, _) in self.leaving.iter().filter(|p| p.1 <= now) {
                    stage.Remove(&p.root)?;
                }
                self.leaving.retain(|p| p.1 > now);
                for (g, _) in self.closing.iter().filter(|g| g.1 <= now) {
                    self.root.Children()?.Remove(g.root())?;
                }
                self.closing.retain(|g| g.1 > now);
                for (g, _) in self.fading.iter().filter(|g| g.1 <= now) {
                    self.root.Children()?.Remove(g.root())?;
                }
                self.fading.retain(|g| g.1 > now);
                if !self.leaving.is_empty() || !self.closing.is_empty() || !self.fading.is_empty() {
                    self.later(CLEAN, 60);
                }
                self.fill()?;
                self.point()
            }
            Ev::MaxHover(on) => {
                if on {
                    self.mouse = None;
                }
                self.over(on.then_some(Act::Max))
            }
            Ev::MaxClick => self.act(Act::Max),
            Ev::Closing => Ok(()),
        }
    }
}

/// Abre um arquivo sem segurar a janela.
/// Se é um programa, ou um atalho para um.
fn commands(p: &Path) -> bool {
    let runs = |p: &Path| p.extension().is_some_and(|e| ["exe", "bat", "cmd"].iter().any(|x| e.eq_ignore_ascii_case(x)));
    runs(p) || p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) && files::target(p).is_some_and(|t| runs(&t))
}
/// O Windows pergunta antes; se a pessoa disser não, nada acontece.
fn boss(p: &Path) {
    if cfg!(debug_assertions) {
        return;
    }
    let dir = HSTRING::from(p.parent().unwrap_or(p).as_os_str());
    unsafe {
        use windows::Win32::System::Com::*;
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        windows::Win32::UI::Shell::ShellExecuteW(None, w!("runas"), &HSTRING::from(p.as_os_str()), None, &dir, SW_SHOWNORMAL);
        CoUninitialize();
    }
}
fn launch(p: PathBuf) {
    // Fotos vão sempre para o nosso visualizador, quando ele está na mesma pasta que este programa.
    let ours = ops::sibling("Photos");
    if let Some(x) = ours.filter(|_| files::one(&p).is_some_and(|e| e.photo())) {
        if std::process::Command::new(x).arg(&p).spawn().is_ok() {
            return;
        }
    }
    std::thread::spawn(move || unsafe {
        use windows::Win32::System::Com::*;
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        // Quando não há programa para o tipo, o próprio Windows pergunta qual usar.
        files::open(&p);
        CoUninitialize();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn entende_o_que_o_windows_manda() {
        let c = PathBuf::from("C:\\");
        let win = c.join("Windows");
        for a in ["C:\\", "C:\"", "C:"] {
            assert_eq!(aim(Path::new(a)), Some((c.clone(), None)), "{a}");
        }
        assert_eq!(aim(&win), Some((win.clone(), None)));
        for a in ["C:\\Windows\\explorer.exe", "/select,\"C:\\Windows\\explorer.exe\"", "/select,C:\\Windows\\explorer.exe"] {
            assert_eq!(aim(Path::new(a)), Some((win.clone(), Some(win.join("explorer.exe")))), "{a}");
        }
        assert_eq!(aim(Path::new("C:\\nao existe\\nada")), None);
    }
}
