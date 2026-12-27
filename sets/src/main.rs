#![windows_subsystem = "windows"]
//! Smooth Settings: os ajustes do Windows que mais se usam, e um caminho direto para os outros.
mod links;
mod more;
mod power;
mod show;
mod sys;
mod time;
mod tint;
mod hands;
mod looks;
mod tunes;
mod vpn;
mod who;

use smooth_base::lang::t;
use smooth_base::tr;
use links::{LINKS, OWN};
use smooth_base::art::{Job, Key, Studio};
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{boss, files, moment, ops, pic, pick, style};
use smooth_compose::painter::Bitmap;
use smooth_compose::parts::Frame;
use smooth_compose::{Align, Gfx, Painter};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;
use more::{Aid, Button};
use show::Scale;
use sys::{App, Dial, Flag, Machine, Monitor, Net, Radios, Side};
use windows::core::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const POLL: usize = MINE;
const BACK: usize = MINE + 1;
const ICONS: usize = MINE + 2;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Screen,
    Sound,
    Network,
    Look,
    Apps,
    Startup,
    Power,
    Input,
    Toasts,
    Privacy,
    Time,
    Access,
    System,
}
const PAGES: [(Page, char, &str, &str); 13] = [
    (Page::Screen, '\u{E7F4}', "Tela", "Tamanho, escala, frequência e brilho de cada monitor"),
    (Page::Sound, '\u{E767}', "Som", "Por onde o som sai e por onde entra"),
    (Page::Network, '\u{E774}', "Rede e Bluetooth", "Conexões, endereços, proxy e aparelhos"),
    (Page::Look, '\u{E771}', "Aparência", "Tema, cor de destaque, papel de parede e efeitos"),
    (Page::Apps, '\u{E71D}', "Programas", "O que está instalado"),
    (Page::Startup, '\u{E7E8}', "Inicialização", "O que abre junto com o Windows"),
    (Page::Power, '\u{E945}', "Energia", "Quando a tela apaga, o computador dorme e o que os botões fazem"),
    (Page::Input, '\u{E962}', "Mouse e teclado", "Ponteiro, rolagem, repetição e correção"),
    (Page::Toasts, '\u{EA8F}', "Avisos", "Quem pode avisar, e por quanto tempo"),
    (Page::Privacy, '\u{E72E}', "Privacidade", "O que os programas podem usar e o que fica guardado"),
    (Page::Time, '\u{E787}', "Data e região", "Fuso, formatos, país e teclados"),
    (Page::Access, '\u{E776}', "Acessibilidade", "Ajudas para ver, ouvir e digitar"),
    (Page::System, '\u{E770}', "Sistema", "Este computador, discos, janelas e arquivos"),
];
/// A página pelo começo do nome, com ou sem acento: `som`, `aparencia`.
fn named(ask: &str) -> Option<Page> {
    let a = files::plain(ask);
    let at = |f: &dyn Fn(&str) -> bool| PAGES.iter().find(|p| !a.is_empty() && (f(&files::plain(p.2)) || f(&files::plain(t(p.2))))).map(|p| p.0);
    // O nome guardado por uma versão antiga pode ser maior, como "Avisos e privacidade".
    at(&|p| p.starts_with(a.as_str())).or_else(|| at(&|p| a.starts_with(p)))
}

/// A página pedida ou, pelo nome inteiro de uma permissão, como "Câmera", a lista de quem pode usar.
fn asked(ask: &str) -> Option<Act> {
    let a = files::plain(ask);
    let kind = who::KINDS.iter().position(|k| files::plain(k.name) == a || files::plain(t(k.name)) == a);
    kind.map(|i| Act::Open(Sub::Perm(i))).or_else(|| named(ask).map(Act::Page))
}

/// Uma escolha que abre uma lista.
#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    Out,
    In,
    Size(usize),
    Hertz(usize),
    Plan,
    /// Dormir ou só apagar a tela; na bateria ou na tomada.
    Idle(bool, bool),
    Scale(usize),
    /// O perfil de cor desta tela.
    Tint(usize),
    /// Deitada ou de pé.
    Turn(usize),
    /// Estender, duplicar ou usar uma só.
    Show,
    /// A placa de vídeo de um programa.
    Card(usize),
    /// Quem escolhe o endereço e o DNS desta conexão.
    Ip(usize),
    Dns(usize),
    Press(Button, bool),
    Stay,
    Form(time::Way),
    Board(usize),
    Cursor,
    /// O conjunto de sons, e o som de uma coisa só.
    Scheme,
    Tune(usize),
    /// A limpeza sozinha: quando, a Lixeira e Downloads.
    Every,
    Bin,
    Down,
    /// Pausar as atualizações.
    Pause,
    /// O tamanho da memória em disco.
    Swap,
    /// O começo e o fim do horário em que o Windows não reinicia sozinho.
    From,
    Till,
    /// O conjunto de ponteiros, e o desenho de um só.
    Hands,
    Hand(usize),
    /// Como a VPN nova chega ao servidor.
    Way,
    /// Uma opção avançada de energia, na tomada ou na bateria.
    Opt(usize, bool),
}
/// Uma lista que abre dentro da página, com o caminho de volta.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Sub {
    /// Quem pode usar uma destas coisas: a posição em `who::KINDS`.
    Perm(usize),
    Zone,
    Country,
    Board,
    Tunes,
    /// Uma VPN da lista, e a que se está criando.
    Vpn(usize),
    NewVpn,
    /// As opções avançadas do plano de energia.
    Power,
    /// Os desenhos do ponteiro.
    Hands,
    Looks,
    /// Como este da lista avisa.
    Teller(usize),
}
impl Sub {
    fn page(self) -> Page {
        match self {
            Sub::Perm(_) => Page::Privacy,
            Sub::Zone | Sub::Country | Sub::Board => Page::Time,
            Sub::Tunes => Page::Sound,
            Sub::Vpn(_) | Sub::NewVpn => Page::Network,
            Sub::Power => Page::Power,
            Sub::Hands => Page::Input,
            Sub::Looks => Page::Look,
            Sub::Teller(_) => Page::Toasts,
        }
    }
}
/// O que se faz com uma VPN.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Tunnel {
    Dial,
    Leave,
    /// Guardar a senha, ou não.
    Keep,
    Ask,
    Delete,
}
/// Um lugar para escrever no meio da página.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Slot {
    Server,
    Skip,
    Script,
    Dns(usize),
    Ip(usize),
    Mask(usize),
    Gate(usize),
    Name,
    Hex,
    /// A cor do ponteiro, e o nome de um tema novo.
    Ink,
    Title,
    When,
    VpnName,
    VpnServer,
    VpnKey,
    VpnUser,
    VpnPass,
}
/// Os que são gravados juntos.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Group {
    Proxy,
    Dns(usize),
    Ip(usize),
    Name,
    Hex,
    Ink,
    Title,
    When,
    /// Criar uma VPN, e entrar nela.
    Vpn,
    Login,
}
impl Slot {
    /// O que se escreve aqui não aparece nem se copia.
    fn secret(self) -> bool {
        matches!(self, Slot::VpnPass | Slot::VpnKey)
    }
    fn group(self) -> Group {
        match self {
            Slot::Server | Slot::Skip | Slot::Script => Group::Proxy,
            Slot::Dns(i) => Group::Dns(i),
            Slot::Ip(i) | Slot::Mask(i) | Slot::Gate(i) => Group::Ip(i),
            Slot::Name => Group::Name,
            Slot::Hex => Group::Hex,
            Slot::Ink => Group::Ink,
            Slot::Title => Group::Title,
            Slot::When => Group::When,
            Slot::VpnName | Slot::VpnServer | Slot::VpnKey => Group::Vpn,
            Slot::VpnUser | Slot::VpnPass => Group::Login,
        }
    }
}
impl Group {
    fn slots(self) -> Vec<Slot> {
        match self {
            Group::Proxy => vec![Slot::Server, Slot::Skip, Slot::Script],
            Group::Dns(i) => vec![Slot::Dns(i)],
            Group::Ip(i) => vec![Slot::Ip(i), Slot::Mask(i), Slot::Gate(i)],
            Group::Name => vec![Slot::Name],
            Group::Hex => vec![Slot::Hex],
            Group::Ink => vec![Slot::Ink],
            Group::Title => vec![Slot::Title],
            Group::When => vec![Slot::When],
            Group::Vpn => vec![Slot::VpnName, Slot::VpnServer, Slot::VpnKey],
            Group::Login => vec![Slot::VpnUser, Slot::VpnPass],
        }
    }
}
/// O que a versão de teste finge ter mudado.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Fake {
    Stay,
    Perm(usize),
    Form(time::Way),
    Press(Button, bool),
    Look,
    Online,
}
/// A mudança de tela que ainda espera confirmação, e como desfazer.
enum Trial {
    Mode(String, (u32, u32), u32, u32),
    /// O jeito de antes.
    Show(usize),
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    /// A imagem da tela de bloqueio.
    Lock,
    /// Reiniciar nas opções avançadas: perguntar, e fazer.
    Rescue,
    RescueNow,
    Page(Page),
    Search,
    Clear,
    Flip(Flag),
    Dial(Dial),
    Mute(bool),
    Radio(bool),
    Drop(What),
    Choose(What, usize),
    Link(usize),
    Copy(usize),
    Dark(bool),
    Wall,
    Remove(usize),
    RemoveNow(usize),
    Start(usize),
    /// Um que abre para todos os usuários: o Windows pede a permissão.
    Admin(usize),
    KeepMode,
    UndoMode,
    Open(Sub),
    Back,
    /// Uma linha da lista aberta.
    Take(usize),
    /// O tipo todo (0), os programas comuns (1), ou um da Loja.
    Allow(usize),
    Hush(usize),
    Slot(Slot),
    Save(Group),
    Hdr(usize),
    Main(usize),
    /// Arrastar uma tela para o outro lado da mesa.
    Pull(usize),
    AddCard,
    Accent(u32),
    Proxy,
    Help(Aid, bool),
    Online,
    Sync,
    /// Ouvir o som desta linha.
    Hear(usize),
    /// Trazer um pacote de ponteiros, e apagar o que está em uso.
    Bring,
    Shed,
    ShedNow,
    /// Usar este tema, e apagar um dos nossos.
    Dress(usize),
    Burn(usize),
    BurnNow(usize),
    /// O quadro (0), a lista (1) ou o som (2) dos avisos deste programa.
    Notice(usize),
    /// O ponteiro nesta cor.
    Ink(u32),
    /// Criar um ponto de restauração, e voltar a um.
    Point,
    Return,
    Vpn(Tunnel),
}

enum Ctl {
    None,
    Switch(bool, Act),
    /// Liga e desliga à direita; o resto da linha abre os detalhes.
    Both(bool, Act, Act),
    Pick(String, Act),
    /// Um som: ouvir, e trocar.
    Tune(String, usize),
    Button(&'static str, Act),
    Slide(Dial, f32, String),
    /// Um texto que se copia com um clique.
    Text(String),
    Go(Act),
    /// Leva a uma lista; à esquerda da seta, o que está escolhido.
    Into(String, Act),
    Write(Slot, &'static str),
    Meter(f32, String),
}
struct Line {
    icon: char,
    art: Option<PathBuf>,
    name: String,
    sub: String,
    ctl: Ctl,
}
enum Piece {
    Head(String),
    Note(String),
    Line(Line),
    Screens,
    Modes,
    Wall,
    Colors,
    /// As cores do ponteiro.
    Inks,
    Looks,
    Clock,
}
fn line(icon: char, name: impl Into<String>, sub: impl Into<String>, ctl: Ctl) -> Piece {
    Piece::Line(Line { icon, art: None, name: name.into(), sub: sub.into(), ctl })
}

enum Got {
    Lights(Vec<Option<f32>>),
    Radios(Radios),
    Paired(Vec<(String, bool)>),
    Apps(Vec<App>),
    Art(PathBuf, u32, u32, Vec<u8>),
    Wall(Option<pic::Image>),
    Cards(Vec<Card>),
    Rule(usize, who::Rule),
    Tellers(Vec<who::Who>),
    Rows(Sub, Vec<time::Row>),
    Tunes(Vec<tunes::Tune>),
    Opts(Vec<power::Opt>),
    Hands(Vec<String>, Vec<hands::Set>),
    Looks(looks::Look, Vec<looks::Look>),
    /// Os da Loja que abrem com o Windows.
    Starts(Vec<sys::Startup>),
    Vpns(Vec<vpn::Vpn>),
    /// Uma VPN foi criada ou apagada: volta para a página.
    Home(&'static str),
    /// A VPN não ligou, e por quê.
    Snag(String),
    /// Deu certo: o que dizer.
    Did(&'static str),
    /// A pessoa disse não ao Windows.
    No,
    Failed(String),
}
/// Um programa com placa de vídeo escolhida.
struct Card {
    app: String,
    at: usize,
    name: String,
    icon: PathBuf,
}

struct Sets {
    gfx: Rc<Gfx>,
    page: Page,
    mark: Option<Frame>,
    query: Field,
    typing: bool,
    selecting: bool,
    from: f32,
    found: Vec<Piece>,
    monitors: Vec<Monitor>,
    lights: Vec<Option<f32>>,
    out: Side,
    mic: Side,
    nets: Vec<Net>,
    radios: Radios,
    paired: Option<Vec<(String, bool)>>,
    apps: Option<Vec<App>>,
    starts: Vec<sys::Startup>,
    machine: Machine,
    drives: Vec<files::Drive>,
    plans: (Vec<(GUID, String)>, usize),
    wall: Option<Rc<Bitmap>>,
    art: HashMap<PathBuf, Rc<Bitmap>>,
    asked: HashSet<PathBuf>,
    studio: Studio,
    /// O que está sendo arrastado, ou, nas versões de teste, o que fingiu mudar.
    dials: Vec<(Dial, f32)>,
    flags: Vec<(Flag, bool)>,
    idles: Vec<((bool, bool), u32)>,
    trial: Option<Trial>,
    /// A escala e o HDR de cada monitor, e o que se faz com mais de um.
    scales: Vec<Option<Scale>>,
    tints: Vec<Option<tint::Tint>>,
    hdrs: Vec<Option<bool>>,
    show: Option<usize>,
    /// A tela que está sendo arrastada, de onde e até onde.
    pull: Option<(usize, (f32, f32), (f32, f32))>,
    cards: Vec<Card>,
    accent: Option<u32>,
    proxy: more::Proxy,
    buttons: (Vec<Button>, Vec<u32>),
    fakes: HashMap<Fake, u32>,
    tellers: Option<Vec<who::Who>>,
    boards: Vec<time::Row>,
    online: bool,
    helps: Vec<(Aid, (bool, bool))>,
    tunes: Option<Vec<tunes::Tune>>,
    opts: Option<Vec<power::Opt>>,
    /// O visual de agora, e os temas que há.
    looks: Option<(looks::Look, Vec<looks::Look>)>,
    way_now: Option<who::Way>,
    sweep: more::Sweep,
    swap: more::Swap,
    /// Até quando as atualizações estão pausadas.
    paused: Option<u64>,
    /// De que hora a que hora o Windows não reinicia sozinho.
    hours: (u32, u32),
    /// O arquivo de cada ponteiro, e os conjuntos que há.
    hands: Option<(Vec<String>, Vec<hands::Set>)>,
    schemes: Vec<(String, String)>,
    scheme: Option<String>,
    vpns: Vec<vpn::Vpn>,
    /// O tipo da VPN nova, se guarda a senha, se está ligando e o que deu errado.
    way: usize,
    hold: bool,
    dialing: bool,
    snag: String,
    sub: Option<Sub>,
    /// Quem pode o quê, na lista aberta.
    rule: Option<who::Rule>,
    rows: Option<Vec<time::Row>>,
    /// O que está sendo escrito em cada lugar, e em qual está o cursor.
    drafts: HashMap<Slot, Field>,
    at: Option<Slot>,
    /// Onde começa o texto de cada um, da última vez que apareceu.
    lefts: RefCell<HashMap<Slot, f32>>,
    /// Os formulários que a pessoa abriu e ainda não gravou.
    opened: Vec<Group>,
    into: Sender<Got>,
    news: Receiver<Got>,
    /// Quem conversa com os monitores, um pedido de cada vez.
    lamp: Sender<(isize, f32)>,
    pieces: Vec<Piece>,
    active: bool,
    /// Há ícones novos esperando a próxima leva.
    due: bool,
}

/// Os menus pedem textos que durem; cada um é guardado uma vez só.
fn kept(s: &str) -> &'static str {
    thread_local! { static ALL: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new()); }
    ALL.with_borrow_mut(|a| match a.get(s) {
        Some(s) => s,
        None => {
            let s: &'static str = Box::leak(s.to_string().into_boxed_str());
            a.insert(s);
            s
        }
    })
}
fn shows() -> [&'static str; 4] {
    [tr!("Estender"), tr!("Duplicar"), tr!("Só a primeira"), tr!("Só a segunda")]
}
fn turns() -> [&'static str; 4] {
    [tr!("Deitada"), tr!("De pé"), tr!("Deitada, ao contrário"), tr!("De pé, ao contrário")]
}
fn cards() -> [&'static str; 3] {
    [tr!("O Windows decide"), tr!("Economia"), tr!("Alto desempenho")]
}
fn looks() -> [&'static str; 3] {
    [tr!("Branco"), tr!("Preto"), tr!("Inverte o fundo")]
}
/// Do roteador, os conhecidos e o escrito à mão, na ordem de `more::dns_at`.
fn lookups() -> Vec<&'static str> {
    std::iter::once(tr!("Automático")).chain(more::DNS.iter().map(|d| d.0)).chain([tr!("Outro")]).collect()
}
fn does(n: u32) -> &'static str {
    match n {
        0 => tr!("Nada"),
        1 => tr!("Dormir"),
        2 => tr!("Hibernar"),
        3 => tr!("Desligar"),
        _ => tr!("Desligar a tela"),
    }
}
const STAYS: [u32; 6] = [5, 7, 15, 30, 60, 300];
fn seconds(n: u32) -> String {
    if n >= 60 { minutes(n / 60) } else { tr!("{} segundos", n) }
}
const IDLES: [u32; 11] = [1, 3, 5, 10, 15, 20, 30, 60, 120, 300, 0];
fn swap(gb: u32) -> String {
    if gb == 0 { tr!("O Windows escolhe").into() } else { tr!("Até {} GB", gb) }
}
fn every(n: u32) -> String {
    match n {
        0 => tr!("Quando falta espaço").into(),
        1 => tr!("Todo dia").into(),
        7 => tr!("Toda semana").into(),
        30 => tr!("Todo mês").into(),
        n => tr!("A cada {} dias", n),
    }
}
fn age(n: u32) -> String {
    match n {
        0 => tr!("Nunca").into(),
        1 => tr!("Depois de 1 dia").into(),
        n => tr!("Depois de {} dias", n),
    }
}
fn oclock(h: u32) -> String {
    if smooth_base::lang::english() { format!("{} {}", (h + 11) % 12 + 1, if h < 12 { "AM" } else { "PM" }) } else { format!("{h}:00") }
}
fn minutes(n: u32) -> String {
    match n {
        0 => tr!("Nunca").into(),
        1 => tr!("1 minuto").into(),
        60 => tr!("1 hora").into(),
        n if n % 60 == 0 => tr!("{} horas", n / 60),
        n => tr!("{} minutos", n),
    }
}
fn speed(mbps: u64) -> String {
    if mbps >= 1000 { format!("{} Gbps", format!("{:.1}", mbps as f64 / 1000.0).trim_end_matches(".0").replace('.', smooth_base::lang::comma())) } else { format!("{mbps} Mbps") }
}
fn uptime(s: u64) -> String {
    let (d, h, m) = (s / 86400, s / 3600 % 24, s / 60 % 60);
    let n = |n: u64, a: &str| if n == 1 { format!("1 {a}") } else { format!("{n} {a}s") };
    if d > 0 { tr!("{} e {}", n(d, tr!("dia")), n(h, tr!("hora"))) } else if h > 0 { tr!("{} e {}", n(h, tr!("hora")), n(m, tr!("minuto"))) } else { n(m, tr!("minuto")) }
}

/// Nas versões de teste, nomes inventados no lugar do que é da pessoa.
mod sample {
    use super::*;
    pub fn apps() -> Vec<App> {
        let a = |name: &str, maker: &str, version: &str, mb: u64| App { name: name.into(), maker: maker.into(), version: version.into(), size: mb << 20, icon: None, remove: "x.exe".into() };
        let mut v = vec![a("Editor de Vídeo Aurora", "Aurora", "12.4.1", 2480), a("Navegador Farol", "Farol Labs", "131.0.2", 512), a("Jogo das Ilhas: Edição Completa com Trilha Sonora e Todos os Mapas", "Estúdio Maré", "1.0", 48200), a("Zíper", "", "24.08", 5)];
        v[1].icon = Some(r"C:\Windows\notepad.exe".into());
        v
    }
    pub fn nets() -> Vec<Net> {
        vec![Net { name: "Ethernet".into(), what: "Placa de rede de 2,5 Gbps".into(), wifi: false, ip: "192.0.2.15".into(), gate: "192.0.2.1".into(), dns: "192.0.2.1, 198.51.100.7".into(), mbps: 1000, mac: "00-00-5E-00-53-01".into(), id: String::new(), index: 0, mask: "255.255.255.0".into(), auto: true, own: String::new() }]
    }
    pub fn paired() -> Vec<(String, bool)> {
        vec![("Fone da sala".into(), true), ("Controle".into(), false)]
    }
    pub fn starts() -> Vec<sys::Startup> {
        sys::sample()
    }
    pub fn cards() -> Vec<(String, usize)> {
        vec![(r"C:\Windows\notepad.exe".into(), 2), (r"C:\Windows\regedit.exe".into(), 0)]
    }
    /// Uma segunda tela, para ver as duas lado a lado.
    pub fn second(m: &Monitor) -> Monitor {
        Monitor { dev: "2".into(), name: "Tela de exemplo".into(), r: (m.r.0 + m.r.2, 120, 1280, 1024), hz: 60, main: false, turn: 0, modes: vec![((1280, 1024), vec![60])], handle: 0 }
    }
}

impl Sets {
    /// Faz algo demorado sem parar a janela.
    fn work(&self, d: &Desk<Self>, f: impl FnOnce() -> Got + Send + 'static) {
        let (into, bell) = (self.into.clone(), d.bell());
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let _ = into.send(f());
            bell();
        });
    }
    fn on(&self, f: Flag) -> bool {
        self.flags.iter().find(|x| x.0 == f).map_or_else(|| sys::is(f), |x| x.1)
    }
    fn dial(&self, d: Dial) -> f32 {
        if let Some(x) = self.dials.iter().find(|x| x.0 == d) {
            return x.1;
        }
        match d {
            Dial::Volume => self.out.level,
            Dial::Mic => self.mic.level,
            Dial::Light(i) => self.lights.get(i).copied().flatten().unwrap_or(0.0),
            d => sys::dial(d),
        }
    }
    fn idle(&self, sleep: bool, battery: bool) -> Option<u32> {
        self.idles.iter().find(|x| x.0 == (sleep, battery)).map(|x| x.1).or_else(|| sys::idle(sleep, battery))
    }
    /// Lê de novo o que a página mostra.
    fn load(&mut self, d: &mut Desk<Self>) {
        d.stop(POLL);
        match self.page {
            Page::Screen => {
                self.monitors = sys::monitors();
                self.scales = self.monitors.iter().map(|m| show::scale(&m.dev)).collect();
                self.hdrs = self.monitors.iter().map(|m| show::hdr(&m.dev)).collect();
                self.tints = self.monitors.iter().map(|m| tint::read(&m.dev)).collect();
                self.show = show::way();
                if !sys::REAL && std::env::var_os("TELAS").is_some() {
                    self.monitors[0].name = "Monitor da mesa".into();
                    self.monitors.push(sample::second(&self.monitors[0]));
                    self.scales.push(Some(Scale { all: vec![100, 125, 150], at: 0, best: 0 }));
                    self.hdrs = vec![Some(false), None];
                    self.show = Some(0);
                }
                self.work(d, || {
                    let all = if sys::REAL { show::cards() } else { sample::cards() };
                    Got::Cards(all.into_iter().map(|(app, at)| { let (name, icon) = who::named(&app); Card { app, at, name, icon } }).collect())
                });
                let all: Vec<isize> = self.monitors.iter().map(|m| m.handle).collect();
                self.work(d, move || Got::Lights(all.into_iter().map(sys::light).collect()));
            }
            Page::Sound => {
                (self.out, self.mic) = (sys::side(false), sys::side(true));
                d.timer(POLL, 1000);
            }
            Page::Network => {
                self.nets = if sys::REAL { sys::nets() } else { sample::nets() };
                self.proxy = if sys::REAL { more::proxy() } else { more::Proxy { on: true, server: "proxy.exemplo:8080".into(), skip: "*.casa;<local>".into(), ..Default::default() } };
                self.work(d, || Got::Radios(if sys::REAL { sys::radios() } else { Radios { wifi: Some(false), blue: Some(true) } }));
                self.work(d, || Got::Vpns(if sys::REAL { vpn::list(None) } else { vpn::sample() }));
                self.work(d, || Got::Paired(if sys::REAL { sys::paired() } else { sample::paired() }));
                d.timer(POLL, 3000);
            }
            Page::Look => {
                self.accent = more::accent();
                self.work(d, || {
                    let p = if sys::REAL { sys::wallpaper() } else { std::env::var_os("PAPEL").map(PathBuf::from) };
                    let i = p.and_then(|p| pic::Image::load(&p).ok()).and_then(|i| {
                        let k = (480.0 / i.w as f32).max(270.0 / i.h as f32).min(1.0);
                        i.resize(((i.w as f32 * k) as u32).max(1), ((i.h as f32 * k) as u32).max(1)).ok()
                    });
                    Got::Wall(i)
                });
            }
            Page::Apps => self.list(d),
            Page::Startup => {
                self.starts = if sys::REAL { sys::startups() } else { sample::starts() };
                // O nome dos da Loja demora mais a sair.
                self.work(d, || Got::Starts(if sys::REAL { sys::store_starts() } else { vec![] }));
            }
            Page::Power => {
                self.plans = sys::plans();
                self.buttons = if sys::REAL { more::buttons() } else { (vec![Button::Power, Button::Lid], vec![0, 1, 2, 3]) };
            }
            Page::System => {
                self.machine = sys::machine();
                if sys::REAL {
                    self.hours = more::hours();
                    self.sweep = more::sweep();
                    self.paused = more::paused();
                    self.swap = more::swap();
                } else {
                    self.machine.name = "COMPUTADOR".into();
                }
                self.drives = files::drives();
            }
            Page::Toasts => self.work(d, || Got::Tellers(if sys::REAL { who::tellers() } else { who::sample::tellers() })),
            Page::Time => {
                self.boards = time::boards();
                self.online = self.fake(Fake::Online).map_or_else(time::online, |n| n == 1);
                d.timer(POLL, 1000);
            }
            Page::Access => self.helps = [Aid::Sticky, Aid::Filter, Aid::Toggle, Aid::Mouse].into_iter().map(|a| (a, more::helps(a))).collect(),
            Page::Input | Page::Privacy => {}
        }
        if let Some(s) = self.sub {
            self.fetch(d, s);
        }
        self.build();
        d.paint();
    }
    /// Lê o que a lista aberta mostra.
    fn fetch(&self, d: &Desk<Self>, s: Sub) {
        if matches!(s, Sub::Vpn(_) | Sub::NewVpn | Sub::Teller(_)) {
            return;
        }
        self.work(d, move || match s {
            Sub::Looks | Sub::Teller(_) => Got::Looks(looks::now(), looks::all()),
            Sub::Tunes | Sub::Vpn(_) | Sub::NewVpn => Got::Tunes(tunes::all()),
            Sub::Power => Got::Opts(power::all()),
            Sub::Hands => Got::Hands(hands::now(), hands::sets()),
            Sub::Perm(i) => Got::Rule(i, if sys::REAL { who::rule(who::KINDS[i].id) } else { who::sample::rule(who::KINDS[i].id) }),
            Sub::Zone => Got::Rows(s, time::zones()),
            Sub::Country => Got::Rows(s, time::countries()),
            Sub::Board => Got::Rows(s, time::all_boards()),
        });
    }
    fn list(&self, d: &Desk<Self>) {
        self.work(d, || Got::Apps(if sys::REAL { sys::every() } else { sample::apps() }));
    }
    /// Pede ao Windows a permissão e faz, sem parar a janela.
    fn boss(&self, d: &mut Desk<Self>, op: Vec<String>, done: &'static str) {
        d.say(tr!("O Windows vai pedir a permissão"));
        self.work(d, move || match more::ask_boss(&op) {
            Ok(()) => Got::Did(done),
            Err(e) if boss::refused(&e) => Got::No,
            Err(e) => Got::Failed(e.message()),
        });
    }
    // O que se escreve.
    /// O que está valendo agora neste lugar.
    fn saved(&self, s: Slot) -> String {
        let net = |i: usize, f: fn(&Net) -> &String| self.nets.get(i).map(|n| f(n).clone()).unwrap_or_default();
        match s {
            Slot::Server => self.proxy.server.clone(),
            Slot::Skip => self.proxy.skip.clone(),
            Slot::Script => self.proxy.script.clone(),
            Slot::Dns(i) => net(i, |n| &n.own).replace(',', ", "),
            Slot::Ip(i) => net(i, |n| &n.ip),
            Slot::Mask(i) => net(i, |n| &n.mask),
            Slot::Gate(i) => net(i, |n| &n.gate),
            Slot::Name => self.machine.name.clone(),
            Slot::Hex => self.accent.map(|c| format!("#{c:06X}")).unwrap_or_default(),
            Slot::Ink => self.ink().map(|c| format!("#{c:06X}")).unwrap_or_default(),
            Slot::VpnUser => self.tunnel().map(|v| v.user.clone()).unwrap_or_default(),
            Slot::VpnName | Slot::VpnServer | Slot::VpnKey | Slot::VpnPass | Slot::When | Slot::Title => String::new(),
        }
    }
    fn written(&self, s: Slot) -> String {
        self.drafts.get(&s).map_or_else(|| self.saved(s), Field::string)
    }
    /// Há o que gravar neste grupo.
    fn dirty(&self, g: Group) -> bool {
        self.opened.contains(&g) || g.slots().into_iter().any(|s| self.written(s).trim() != self.saved(s))
    }
    fn begin(&mut self, s: Slot) {
        if !self.drafts.contains_key(&s) {
            let f = Field::new(&self.saved(s));
            self.drafts.insert(s, f);
        }
        (self.at, self.typing) = (Some(s), false);
    }
    fn forget(&mut self, g: Group) {
        for s in g.slots() {
            if let Some(mut f) = self.drafts.remove(&s).filter(|_| s.secret()) {
                f.wipe();
            }
        }
        self.opened.retain(|o| *o != g);
        self.at = self.at.filter(|s| s.group() != g);
    }
    /// A VPN da lista aberta.
    fn tunnel(&self) -> Option<&vpn::Vpn> {
        match self.sub {
            Some(Sub::Vpn(i)) => self.vpns.get(i),
            _ => None,
        }
    }
    fn save(&mut self, d: &mut Desk<Self>, g: Group) -> Result<()> {
        let w = |s| self.written(s).trim().to_string();
        match g {
            Group::Proxy => {
                let (raw, skip, script) = (w(Slot::Server), w(Slot::Skip), w(Slot::Script));
                let server = more::server(&raw);
                if server.is_none() && !(raw.is_empty() && !self.proxy.on) {
                    d.say(tr!("Escreva assim: servidor:porta"));
                    return Ok(());
                }
                let p = more::Proxy { server: server.unwrap_or_default(), skip, script, ..self.proxy.clone() };
                let r = more::set_proxy(&p);
                if r.is_ok() {
                    self.proxy = p;
                    self.forget(g);
                    d.say(tr!("Proxy guardado"));
                }
                self.changed(d, r);
            }
            Group::Dns(i) => {
                let (Some(n), Some(list)) = (self.nets.get(i), more::servers(&w(Slot::Dns(i)))) else {
                    d.say(tr!("Isso não é um endereço, como 1.1.1.1"));
                    return Ok(());
                };
                self.boss(d, vec!["dns".into(), n.id.clone(), list], tr!("DNS trocado"));
            }
            Group::Ip(i) => {
                let Some(n) = self.nets.get(i) else { return Ok(()) };
                let v = [w(Slot::Ip(i)), w(Slot::Mask(i)), w(Slot::Gate(i))];
                if let Err(e) = more::check(&v[0], &v[1], &v[2]) {
                    d.say(match e {
                        more::Wrong::Ip => tr!("O endereço IP não serve"),
                        more::Wrong::Mask => tr!("A máscara não serve"),
                        more::Wrong::Gate => tr!("O endereço do roteador não serve"),
                        more::Wrong::Far => tr!("O roteador está fora dessa rede"),
                    });
                    return Ok(());
                }
                let op = ["ip".to_string(), n.index.to_string()].into_iter().chain(v).collect();
                self.boss(d, op, tr!("Endereço fixo guardado"));
            }
            Group::Name => {
                let n = w(Slot::Name);
                if !more::good_name(&n) {
                    d.say(tr!("Até 15 letras, números e hífen"));
                    return Ok(());
                }
                self.boss(d, vec!["nome".into(), n], tr!("O nome muda quando reiniciar"));
            }
            Group::Hex => match more::hex(&w(Slot::Hex)) {
                Some(c) => return self.act(d, Act::Accent(c)),
                None => d.say(tr!("Escreva assim: #0078D4")),
            },
            Group::Title => {
                let n = w(Slot::Title);
                match looks::keep(&n) {
                    Ok(l) => {
                        self.forget(Group::Title);
                        if let Some((_, all)) = &mut self.looks {
                            all.insert(0, l);
                        }
                        d.say(tr!("Tema guardado"));
                        self.changed(d, Ok(()));
                        self.fetch(d, Sub::Looks);
                    }
                    Err(_) if looks::good(&n).is_none() => d.say(tr!("Até 40 letras, sem sinais como / : ou ?")),
                    Err(e) if e.code() == windows::Win32::Foundation::ERROR_ALREADY_EXISTS.to_hresult() => d.say(tr!("Já existe um tema com esse nome")),
                    Err(e) => self.changed(d, Err(e)),
                }
            }
            Group::Ink => match more::hex(&w(Slot::Ink)) {
                Some(c) => return self.act(d, Act::Ink(c)),
                None => d.say(tr!("Escreva assim: #0078D4")),
            },
            Group::When => match moment::parse(&w(Slot::When), time::month_first()) {
                Some(t) => self.boss(d, vec!["hora".into(), "por".into(), moment::plain(&t)], tr!("Relógio acertado")),
                None => d.say(tr!("Escreva assim: {}", time::written())),
            },
            Group::Vpn => {
                let (name, to, key, way) = (w(Slot::VpnName), w(Slot::VpnServer), w(Slot::VpnKey), self.way);
                let book = vpn::home();
                if let Err(e) = vpn::check(&book, &name, &to) {
                    d.say(match e {
                        vpn::Wrong::Name => tr!("Falta um nome para ela"),
                        vpn::Wrong::Taken => tr!("Já existe uma com esse nome"),
                        vpn::Wrong::Server => tr!("O servidor é assim: vpn.exemplo.com"),
                    });
                    return Ok(());
                }
                if way == vpn::L2TP && key.is_empty() {
                    d.say(tr!("Falta a chave, que veio com o servidor"));
                    return Ok(());
                }
                self.work(d, move || match if sys::REAL { vpn::add(&book, &name, &to, way, &key) } else { Ok(()) } {
                    Ok(()) => Got::Home(tr!("VPN criada")),
                    Err(e) => Got::Failed(e.message()),
                });
            }
            Group::Login => return self.act(d, Act::Vpn(Tunnel::Dial)),
        }
        Ok(())
    }
    fn go(&mut self, d: &mut Desk<Self>, p: Page) -> Result<()> {
        let same = p == self.page && self.query.is_empty() && self.sub.is_none();
        self.page = p;
        self.query = Field::default();
        self.typing = false;
        self.dials.clear();
        self.leave();
        self.load(d);
        self.point(d)?;
        if same { Ok(()) } else { d.scroll_to(0.0, None) }
    }
    /// Fecha a lista e esquece o que não foi gravado.
    fn leave(&mut self) {
        (self.sub, self.rule, self.rows, self.at, self.pull) = (None, None, None, None, None);
        [Group::Vpn, Group::Login].into_iter().for_each(|g| self.forget(g));
        self.drafts.clear();
        self.snag.clear();
        self.opened.clear();
    }
    /// Leva a marca até a página escolhida.
    fn point(&mut self, d: &Desk<Self>) -> Result<()> {
        let Some(m) = &self.mark else { return Ok(()) };
        // Numa lista a busca procura só nela, e a página continua a mesma.
        if !self.query.is_empty() && self.sub.is_none() {
            return m.hide(d.theme.motion.content_out());
        }
        let i = PAGES.iter().position(|p| p.0 == self.page).unwrap_or(0);
        m.go(self.tab(i, d.size).scale(d.k), 11.0 * d.k, d.theme.motion.follow(), d.theme.motion.content_in())
    }
    fn side(size: (f32, f32)) -> f32 {
        if size.0 < 780.0 { 46.0 } else { 214.0 }
    }
    fn tab(&self, i: usize, size: (f32, f32)) -> Rect {
        // Numa janela baixa as páginas ficam mais juntas.
        let step = ((size.1 - BAR - 12.0) / PAGES.len() as f32).min(42.0);
        rect(PAD, BAR + 4.0 + i as f32 * step, Self::side(size), step - 3.0)
    }

    fn links(&self, v: &mut Vec<Piece>) {
        for (ours, head) in [(true, tr!("Nos programas do Smooth")), (false, tr!("Mais no Windows"))] {
            let mine: Vec<usize> = (0..LINKS.len()).filter(|i| LINKS[*i].page == self.page && LINKS[*i].uri.starts_with("smooth:") == ours).collect();
            if !mine.is_empty() {
                v.push(Piece::Head(head.into()));
                v.extend(mine.into_iter().map(|i| line(LINKS[i].icon, t(LINKS[i].name), "", Ctl::Go(Act::Link(i)))));
            }
        }
    }
    fn flip(&self, icon: char, name: &str, sub: &str, f: Flag) -> Piece {
        line(icon, name, sub, Ctl::Switch(self.on(f), Act::Flip(f)))
    }
    fn slide(&self, icon: char, name: &str, sub: &str, d: Dial, say: impl Fn(f32) -> String) -> Piece {
        let v = self.dial(d);
        line(icon, name, sub, Ctl::Slide(d, v, say(v)))
    }
    fn app(&self, i: usize, a: &App) -> Piece {
        let mut s: Vec<String> = [&a.maker, &a.version].into_iter().filter(|s| !s.is_empty()).cloned().collect();
        if a.size > 0 {
            s.push(files::size(a.size));
        }
        Piece::Line(Line { icon: '\u{E71D}', art: a.icon.clone(), name: a.name.clone(), sub: s.join("  ·  "), ctl: Ctl::Button(tr!("Desinstalar"), Act::Remove(i)) })
    }
    fn build(&mut self) {
        self.pieces = self.make();
        if !self.query.is_empty() {
            self.found = self.search();
        }
    }
    fn make(&self) -> Vec<Piece> {
        let mut v = vec![];
        let percent = |x: f32| format!("{x:.0}%");
        if let Some(s) = self.sub {
            self.make_sub(s, &mut v);
            return v;
        }
        // O botão de gravar só aparece quando há o que gravar.
        let save = |v: &mut Vec<Piece>, g, name| if self.dirty(g) {
            v.push(line(' ', "", "", Ctl::Button(name, Act::Save(g))));
        };
        match self.page {
            Page::Screen => {
                v.push(Piece::Screens);
                if let Some(w) = self.show {
                    v.push(line('\u{E7C4}', tr!("Várias telas"), tr!("Arraste uma no desenho para mudar o lado"), Ctl::Pick(shows()[w].into(), Act::Drop(What::Show))));
                }
                for (i, m) in self.monitors.iter().enumerate() {
                    let n = self.monitors.len();
                    v.push(Piece::Head(if n == 1 { m.name.clone() } else { format!("{}  {}{}", i + 1, m.name, if m.main { tr!(", principal") } else { "" }) }));
                    v.push(line('\u{E740}', tr!("Resolução"), "", Ctl::Pick(format!("{} × {}", m.r.2, m.r.3), Act::Drop(What::Size(i)))));
                    v.push(line('\u{E72C}', tr!("Frequência"), tr!("Quantas vezes por segundo a imagem se renova"), Ctl::Pick(format!("{} Hz", m.hz), Act::Drop(What::Hertz(i)))));
                    if self.lights.get(i).copied().flatten().is_some() {
                        v.push(self.slide('\u{E706}', tr!("Brilho"), tr!("Direto no monitor"), Dial::Light(i), percent));
                    }
                    if let Some(s) = self.scales.get(i).and_then(Option::as_ref) {
                        v.push(line('\u{E8E9}', tr!("Escala"), tr!("O tamanho dos textos e dos botões"), Ctl::Pick(percent(s.all[s.at] as f32), Act::Drop(What::Scale(i)))));
                    }
                    v.push(line('\u{E7AD}', tr!("Orientação"), "", Ctl::Pick(turns()[m.turn as usize % 4].into(), Act::Drop(What::Turn(i)))));
                    if let Some(on) = self.hdrs.get(i).copied().flatten() {
                        v.push(line('\u{E706}', "HDR", tr!("Brancos mais claros em filmes e jogos"), Ctl::Switch(on, Act::Hdr(i))));
                    }
                    if let Some(t) = self.tints.get(i).and_then(Option::as_ref) {
                        let now = t.at.map_or(tr!("O do Windows"), |i| &t.all[i].1);
                        v.push(line('\u{E790}', tr!("Perfil de cor"), tr!("Como as cores desta tela saem, para fotos e vídeos"), Ctl::Pick(now.into(), Act::Drop(What::Tint(i)))));
                    }
                    if n > 1 && !m.main {
                        v.push(line('\u{E718}', tr!("Tela principal"), tr!("Onde os programas abrem primeiro"), Ctl::Button(tr!("Usar esta"), Act::Main(i))));
                    }
                }
                v.push(Piece::Head(tr!("Placa de vídeo por programa").into()));
                for (i, c) in self.cards.iter().enumerate() {
                    v.push(Piece::Line(Line { icon: '\u{E71D}', art: Some(c.icon.clone()), name: c.name.clone(), sub: String::new(), ctl: Ctl::Pick(cards()[c.at].into(), Act::Drop(What::Card(i))) }));
                }
                v.push(line('\u{E710}', tr!("Escolher um programa"), tr!("Vale a partir da próxima vez que ele abrir"), Ctl::Button(tr!("Procurar…"), Act::AddCard)));
            }
            Page::Sound => {
                for (mic, s, dial) in [(false, &self.out, Dial::Volume), (true, &self.mic, Dial::Mic)] {
                    v.push(Piece::Head(if mic { tr!("Entrada") } else { tr!("Saída") }.into()));
                    let Some(dev) = s.all.get(s.at) else {
                        v.push(Piece::Note(if mic { tr!("Nenhum microfone ligado.") } else { tr!("Nenhuma caixa ou fone ligado.") }.into()));
                        continue;
                    };
                    v.push(line(if mic { '\u{E720}' } else { '\u{E7F5}' }, if mic { tr!("Microfone") } else { tr!("Aparelho") }, "", Ctl::Pick(dev.1.clone(), Act::Drop(if mic { What::In } else { What::Out }))));
                    v.push(self.slide('\u{E767}', tr!("Volume"), "", dial, percent));
                    v.push(line('\u{E74F}', if mic { tr!("Microfone mudo") } else { tr!("Sem som") }, "", Ctl::Switch(s.mute, Act::Mute(mic))));
                }
                v.push(Piece::Head(tr!("Sons do Windows").into()));
                v.push(line('\u{E8D6}', tr!("O que toca em cada coisa"), tr!("Aviso, erro, bateria fraca, aparelho ligado…"), Ctl::Go(Act::Open(Sub::Tunes))));
            }
            Page::Network => {
                let r = self.radios;
                if r.wifi.is_some() || r.blue.is_some() {
                    v.push(Piece::Head(tr!("Sem fio").into()));
                    if let Some(on) = r.wifi {
                        v.push(line('\u{E701}', "Wi-Fi", "", Ctl::Switch(on, Act::Radio(false))));
                    }
                    if let Some(on) = r.blue {
                        v.push(line('\u{E702}', "Bluetooth", "", Ctl::Switch(on, Act::Radio(true))));
                    }
                }
                if self.nets.is_empty() {
                    v.push(Piece::Note(tr!("Sem conexão com a internet.").into()));
                }
                for (i, n) in self.nets.iter().enumerate() {
                    v.push(Piece::Head(n.name.clone()));
                    v.push(line(if n.wifi { '\u{E701}' } else { '\u{E839}' }, tr!("Conectado"), n.what.clone(), if n.mbps > 0 { Ctl::Text(speed(n.mbps)) } else { Ctl::None }));
                    let fixed = !n.auto || self.opened.contains(&Group::Ip(i));
                    v.push(line(' ', tr!("Endereço"), tr!("Quem escolhe o número deste computador na rede"), Ctl::Pick(if fixed { tr!("Fixo") } else { tr!("Automático") }.into(), Act::Drop(What::Ip(i)))));
                    if fixed {
                        v.push(line(' ', tr!("Endereço IP"), "", Ctl::Write(Slot::Ip(i), "192.168.0.20")));
                        v.push(line(' ', tr!("Máscara"), "", Ctl::Write(Slot::Mask(i), "255.255.255.0")));
                        v.push(line(' ', tr!("Roteador"), "", Ctl::Write(Slot::Gate(i), "192.168.0.1")));
                        save(&mut v, Group::Ip(i), tr!("Guardar o endereço"));
                    }
                    let own = if self.opened.contains(&Group::Dns(i)) { more::DNS.len() + 1 } else { more::dns_at(&n.own) };
                    v.push(line(' ', "DNS", tr!("Quem acha o endereço dos sites"), Ctl::Pick(lookups()[own].into(), Act::Drop(What::Dns(i)))));
                    if own > more::DNS.len() {
                        v.push(line(' ', tr!("Servidores"), tr!("Separados por vírgula"), Ctl::Write(Slot::Dns(i), "192.168.0.1")));
                        save(&mut v, Group::Dns(i), tr!("Guardar o DNS"));
                    }
                    let skip = if fixed { 2 } else { 0 };
                    for (name, s) in [(tr!("Endereço IP"), &n.ip), (tr!("Roteador"), &n.gate), (tr!("DNS em uso"), &n.dns), (tr!("Endereço físico (MAC)"), &n.mac)].into_iter().skip(skip) {
                        if !s.is_empty() {
                            v.push(line(' ', name, "", Ctl::Text(s.clone())));
                        }
                    }
                }
                v.push(Piece::Head(tr!("Proxy").into()));
                v.push(line('\u{E774}', tr!("Passar por um proxy"), tr!("Só quando a sua rede pede um"), Ctl::Switch(self.proxy.on, Act::Proxy)));
                if self.proxy.on || self.dirty(Group::Proxy) {
                    v.push(line(' ', tr!("Servidor e porta"), "", Ctl::Write(Slot::Server, "proxy.exemplo:8080")));
                    v.push(line(' ', tr!("Não usar para"), tr!("Separados por ponto e vírgula"), Ctl::Write(Slot::Skip, "*.casa;<local>")));
                }
                v.push(line(' ', tr!("Script de configuração"), tr!("O endereço que a empresa ou a escola deu"), Ctl::Write(Slot::Script, "http://…/proxy.pac")));
                save(&mut v, Group::Proxy, tr!("Guardar o proxy"));
                v.push(Piece::Head("VPN".into()));
                for (i, n) in self.vpns.iter().enumerate() {
                    v.push(line('\u{E705}', n.name.clone(), n.server.clone(), Ctl::Into(if n.on { tr!("Conectada") } else { "" }.into(), Act::Open(Sub::Vpn(i)))));
                }
                v.push(line('\u{E710}', tr!("Adicionar uma VPN"), tr!("Com o servidor, o usuário e a senha que você recebeu"), Ctl::Go(Act::Open(Sub::NewVpn))));
                if let Some(p) = self.paired.as_ref().filter(|p| !p.is_empty()) {
                    v.push(Piece::Head(tr!("Aparelhos Bluetooth").into()));
                    v.extend(p.iter().map(|(n, on)| line('\u{E702}', n.clone(), if *on { tr!("Conectado") } else { tr!("Pareado") }, Ctl::None)));
                }
            }
            Page::Look => {
                v.push(Piece::Modes);
                v.push(line('\u{E771}', tr!("Temas"), tr!("Papel de parede, cores, ponteiros e sons de uma vez"), Ctl::Go(Act::Open(Sub::Looks))));
                v.push(self.flip('\u{E737}', tr!("Barra e Iniciar escuros"), tr!("Separado do tema dos programas"), Flag::SystemDark));
                v.push(self.flip('\u{E81E}', tr!("Transparência"), tr!("O efeito de vidro das janelas"), Flag::Glass));
                v.push(self.flip('\u{E805}', tr!("Animações"), tr!("Desligar faz tudo aparecer de uma vez"), Flag::Animations));
                v.push(Piece::Head(tr!("Cor de destaque").into()));
                v.push(self.flip('\u{E771}', tr!("Tirar do papel de parede"), tr!("A cor muda junto com a imagem"), Flag::AutoAccent));
                v.push(self.flip('\u{E737}', tr!("Nas barras de título"), tr!("Nas janelas dos programas comuns"), Flag::Titles));
                v.push(line('\u{E790}', tr!("Outra cor"), "", Ctl::Write(Slot::Hex, "#0078D4")));
                save(&mut v, Group::Hex, tr!("Usar esta cor"));
                v.push(Piece::Colors);
                v.push(Piece::Head(tr!("Papel de parede").into()));
                v.push(Piece::Wall);
                v.push(line('\u{E72E}', tr!("Imagem da tela de bloqueio"), tr!("A que aparece antes de entrar"), Ctl::Button(tr!("Escolher"), Act::Lock)));
                v.push(Piece::Head(tr!("Ícones da área de trabalho").into()));
                for (i, icon) in ['\u{E74D}', '\u{E977}', '\u{E8B7}', '\u{E968}', '\u{E713}'].into_iter().enumerate() {
                    v.push(self.flip(icon, t(sys::ICONS[i].0), "", Flag::Icon(i)));
                }
            }
            Page::Apps => match &self.apps {
                None => v.push(Piece::Note(tr!("Lendo a lista…").into())),
                Some(a) => {
                    v.push(Piece::Head(tr!("{} programas, {}", a.len(), files::size(a.iter().map(|a| a.size).sum()))));
                    v.extend(a.iter().enumerate().map(|(i, a)| self.app(i, a)));
                }
            },
            Page::Startup => {
                let on = self.starts.iter().filter(|s| s.on).count();
                v.push(Piece::Head(match on {
                    0 => tr!("Nenhum abre com o Windows").into(),
                    1 => tr!("1 abre com o Windows").into(),
                    n => tr!("{} abrem com o Windows", n),
                }));
                for (i, s) in self.starts.iter().enumerate() {
                    let exe = PathBuf::from(sys::split(&s.line).0);
                    let sub = if s.admin { tr!("Vale para todos os usuários").into() } else if s.key == sys::STORE { tr!("Da Microsoft Store").into() } else { exe.to_string_lossy().into_owned() };
                    v.push(Piece::Line(Line { icon: '\u{E71D}', art: Some(exe).filter(|e| s.key == sys::STORE || e.exists()), name: s.name.clone(), sub, ctl: Ctl::Switch(s.on, if s.admin { Act::Admin(i) } else { Act::Start(i) }) }));
                }
            }
            Page::Power => {
                let bat = sys::battery();
                if let Some((n, plug)) = bat {
                    v.push(line('\u{E83F}', tr!("Bateria"), if plug { tr!("Na tomada") } else { tr!("Fora da tomada") }, Ctl::Meter(1.0 - n as f32 / 100.0, format!("{n}%"))));
                }
                for (battery, head) in [(false, tr!("Na tomada")), (true, tr!("Na bateria"))] {
                    if battery && bat.is_none() {
                        continue;
                    }
                    v.push(Piece::Head(if bat.is_none() { tr!("Depois de um tempo parado").into() } else { head.into() }));
                    for (sleep, icon, name) in [(false, '\u{E7F4}', tr!("Desligar a tela")), (true, '\u{E708}', tr!("Dormir"))] {
                        if let Some(m) = self.idle(sleep, battery) {
                            v.push(line(icon, name, "", Ctl::Pick(minutes(m), Act::Drop(What::Idle(sleep, battery)))));
                        }
                    }
                }
                for (battery, head) in [(false, tr!("Botões, na tomada")), (true, tr!("Botões, na bateria"))] {
                    if battery && bat.is_none() {
                        continue;
                    }
                    v.push(Piece::Head(if bat.is_none() { tr!("O que os botões fazem").into() } else { head.into() }));
                    for b in &self.buttons.0 {
                        let (icon, name) = match b {
                            Button::Power => ('\u{E7E8}', tr!("Botão de ligar")),
                            Button::Sleep => ('\u{E708}', tr!("Botão de dormir")),
                            Button::Lid => ('\u{E7F8}', tr!("Fechar a tampa")),
                        };
                        if let Some(n) = self.press(*b, battery) {
                            v.push(line(icon, name, "", Ctl::Pick(does(n).into(), Act::Drop(What::Press(*b, battery)))));
                        }
                    }
                }
                if let Some(p) = self.plans.0.get(self.plans.1) {
                    v.push(Piece::Head(tr!("Desempenho").into()));
                    v.push(line('\u{E9F5}', tr!("Plano de energia"), "", if self.plans.0.len() > 1 { Ctl::Pick(p.1.clone(), Act::Drop(What::Plan)) } else { Ctl::Text(p.1.clone()) }));
                    v.push(line('\u{E713}', tr!("Opções avançadas"), tr!("Disco, USB, processador, placa e o que mais o plano controla"), Ctl::Go(Act::Open(Sub::Power))));
                }
            }
            Page::Input => {
                v.push(Piece::Head("Mouse".into()));
                let n = |x: f32| format!("{x:.0}");
                v.push(self.slide('\u{E962}', tr!("Velocidade do ponteiro"), "", Dial::Pointer, n));
                v.push(self.flip('\u{E7C9}', tr!("Precisão do ponteiro"), tr!("Anda mais quando a mão vai mais rápido"), Flag::Precise));
                v.push(self.slide('\u{E8CB}', tr!("Rolagem"), tr!("Linhas a cada passo da roda"), Dial::Wheel, n));
                v.push(self.slide('\u{E8B0}', tr!("Duplo clique"), tr!("Tempo máximo entre os dois cliques"), Dial::Double, |x| format!("{:.1} s", x / 1000.0).replace('.', smooth_base::lang::comma())));
                v.push(self.flip('\u{E8AB}', tr!("Trocar os botões"), tr!("Para usar com a mão esquerda"), Flag::Swap));
                v.push(self.flip('\u{E7C9}', tr!("Rolar o que está embaixo do ponteiro"), tr!("Mesmo sem clicar na janela"), Flag::Under));
                v.push(Piece::Head(tr!("Ponteiro").into()));
                v.push(self.slide('\u{E740}', tr!("Tamanho"), "", Dial::Size, n));
                v.push(line('\u{E790}', tr!("Cor"), "", Ctl::Pick(self.cursor().map_or(tr!("Outra"), |i| looks()[i]).into(), Act::Drop(What::Cursor))));
                v.push(line('\u{E8B0}', tr!("Desenhos"), tr!("Conjuntos prontos, os que você baixar, ou um por um"), Ctl::Go(Act::Open(Sub::Hands))));
                v.push(self.flip('\u{E707}', tr!("Mostrar onde está com Ctrl"), tr!("Círculos em volta do ponteiro"), Flag::Sonar));
                v.push(self.flip('\u{ED1A}', tr!("Esconder enquanto se escreve"), "", Flag::Vanish));
                v.push(Piece::Head(tr!("Teclado").into()));
                v.push(self.slide('\u{E765}', tr!("Espera para repetir"), tr!("Segurando uma tecla"), Dial::Delay, |x| [tr!("Curta"), tr!("Média"), tr!("Longa"), tr!("Maior")][(x.round() as usize).min(3)].into()));
                v.push(self.slide('\u{E8EE}', tr!("Velocidade da repetição"), "", Dial::Repeat, |x| format!("{:.0}/s", 2.5 + x * 27.5 / 31.0)));
                v.push(Piece::Head(tr!("Ao digitar").into()));
                v.push(self.flip('\u{E8D3}', tr!("Mostrar palavras erradas"), "", Flag::Spelling));
                v.push(self.flip('\u{E73E}', tr!("Corrigir sozinho"), "", Flag::Correct));
                v.push(self.flip('\u{E8BD}', tr!("Sugerir palavras"), tr!("Com o teclado comum"), Flag::Predict));
                v.push(Piece::Head(tr!("Pendrives e aparelhos").into()));
                v.push(self.flip('\u{E88E}', tr!("Perguntar o que fazer ao ligar"), tr!("A reprodução automática"), Flag::AutoPlay));
            }
            Page::Toasts => {
                v.push(self.flip('\u{EA8F}', tr!("Notificações"), tr!("De todos os programas"), Flag::Toasts));
                v.push(self.flip('\u{E734}', tr!("Sugestões no menu Iniciar"), tr!("Propagandas de aplicativos"), Flag::Suggestions));
                v.push(line('\u{E916}', tr!("Tempo na tela"), "", Ctl::Pick(seconds(self.fake(Fake::Stay).unwrap_or_else(sys::stay)), Act::Drop(What::Stay))));
                match &self.tellers {
                    None => v.push(Piece::Note(tr!("Lendo a lista…").into())),
                    Some(t) => {
                        v.push(Piece::Head(tr!("Quem pode avisar").into()));
                        v.extend(t.iter().enumerate().map(|(i, w)| self.who(w, String::new(), Ctl::Both(w.on, Act::Hush(i), Act::Open(Sub::Teller(i))))));
                    }
                }
            }
            Page::Privacy => {
                v.push(Piece::Head(tr!("O que os programas podem usar").into()));
                for (i, k) in who::KINDS.iter().enumerate() {
                    let on = self.fake(Fake::Perm(i)).map_or_else(|| who::open(k.id), |x| x == 1);
                    v.push(line(k.icon, t(k.name), "", Ctl::Into(if on { tr!("Permitido") } else { tr!("Desligado") }.into(), Act::Open(Sub::Perm(i)))));
                }
                v.push(Piece::Head(tr!("O que o Windows guarda").into()));
                v.push(self.flip('\u{E77F}', tr!("Histórico do que foi copiado"), tr!("Abre com Win+V"), Flag::ClipHistory));
                v.push(self.flip('\u{E81C}', tr!("Programas mais usados"), tr!("O Iniciar lembra o que você abre"), Flag::LaunchTracking));
                v.push(self.flip('\u{E789}', tr!("Anúncios personalizados"), tr!("Um número que identifica você para os anunciantes"), Flag::AdId));
            }
            Page::Time => {
                v.push(Piece::Clock);
                let (name, off) = time::zone();
                v.push(line('\u{E909}', tr!("Fuso horário"), off, Ctl::Into(name, Act::Open(Sub::Zone))));
                v.push(line('\u{E774}', tr!("Acertar pela internet"), tr!("O relógio se corrige sozinho"), Ctl::Switch(self.online, Act::Online)));
                if self.online {
                    v.push(line('\u{E895}', tr!("O relógio está errado?"), "", Ctl::Button(tr!("Acertar agora"), Act::Sync)));
                } else {
                    v.push(line('\u{E823}', tr!("Acertar à mão"), tr!("A data e a hora certas"), Ctl::Write(Slot::When, if time::month_first() { "12/27/2026 14:30" } else { "27/12/2026 14:30" })));
                    save(&mut v, Group::When, tr!("Acertar agora"));
                }
                v.push(Piece::Head(tr!("Região").into()));
                v.push(line('\u{E909}', tr!("País"), tr!("Notícias, preços e lojas usam este"), Ctl::Into(time::country(), Act::Open(Sub::Country))));
                for (icon, name, w) in [('\u{E787}', tr!("Data"), time::Way::Date), ('\u{E823}', tr!("Hora"), time::Way::Clock), ('\u{E8C0}', tr!("A semana começa"), time::Way::Week), ('\u{E8EF}', tr!("Números"), time::Way::Dot), ('\u{ECC6}', tr!("Medidas"), time::Way::Units)] {
                    let (all, at) = self.forms(w);
                    v.push(line(icon, name, "", Ctl::Pick(all[at].1.clone(), Act::Drop(What::Form(w)))));
                }
                v.push(Piece::Head(tr!("Teclados").into()));
                for (i, b) in self.boards.iter().enumerate() {
                    v.push(line('\u{E765}', b.name.clone(), b.sub.clone(), if self.boards.len() > 1 { Ctl::Pick(if b.on { tr!("Padrão") } else { tr!("Ligado") }.into(), Act::Drop(What::Board(i))) } else { Ctl::None }));
                }
                v.push(line('\u{E710}', tr!("Pôr outro teclado"), tr!("Win+Espaço troca entre eles"), Ctl::Into(String::new(), Act::Open(Sub::Board))));
            }
            Page::Access => {
                v.push(Piece::Head(tr!("Ver melhor").into()));
                v.push(self.slide('\u{E8D3}', tr!("Cursor de texto"), tr!("A grossura da barrinha que pisca"), Dial::Caret, |x| format!("{x:.0}")));
                v.push(self.flip('\u{E7A1}', tr!("Alto contraste"), tr!("Poucas cores, bem fortes, com o último tema que você usou"), Flag::HighContrast));
                v.push(self.flip('\u{E8D2}', tr!("Suavizar as letras"), tr!("As bordas dos textos ficam menos serrilhadas"), Flag::Smooth));
                if self.on(Flag::Smooth) {
                    v.push(self.flip(' ', tr!("ClearType"), tr!("Usa as cores de cada ponto da tela para deixar mais nítido"), Flag::Clear));
                    v.push(self.slide(' ', tr!("Força das letras"), tr!("De 1,0 a 2,2; o comum é 1,4"), Dial::Contrast, |x| format!("{:.1}", x / 1000.0).replace('.', smooth_base::lang::comma())));
                }
                v.push(self.flip('\u{E76F}', tr!("Barras de rolagem sempre à vista"), "", Flag::ScrollBars));
                v.push(self.flip('\u{E8DC}', tr!("Sublinhar os atalhos nos menus"), tr!("A letra que abre cada item com Alt"), Flag::Cues));
                v.push(Piece::Head(tr!("Digitar com mais calma").into()));
                for (a, (on, _)) in &self.helps {
                    let (icon, name, sub) = match a {
                        Aid::Sticky => ('\u{E765}', tr!("Teclas de aderência"), tr!("Ctrl, Shift e Alt uma de cada vez, sem segurar")),
                        Aid::Filter => ('\u{E71C}', tr!("Teclas de filtragem"), tr!("Ignora toques rápidos ou repetidos")),
                        Aid::Toggle => ('\u{E767}', tr!("Teclas de alternância"), tr!("Um som ao ligar o Caps Lock e o Num Lock")),
                        Aid::Mouse => ('\u{E962}', tr!("Mover o ponteiro pelo teclado"), tr!("Com os números da direita")),
                    };
                    v.push(line(icon, name, sub, Ctl::Switch(*on, Act::Help(*a, false))));
                }
                v.push(Piece::Head(tr!("Atalhos que ligam essas ajudas").into()));
                for (a, (_, hot)) in &self.helps {
                    let name = match a {
                        Aid::Sticky => tr!("Apertar Shift cinco vezes"),
                        Aid::Filter => tr!("Segurar o Shift direito por 8 segundos"),
                        Aid::Toggle => tr!("Segurar o Num Lock por 5 segundos"),
                        Aid::Mouse => tr!("Alt, Shift e Num Lock juntos"),
                    };
                    v.push(line('\0', name, "", Ctl::Switch(*hot, Act::Help(*a, true))));
                }
            }
            Page::System => {
                let m = &self.machine;
                v.push(Piece::Head(m.name.clone()));
                v.push(line('\u{E8AC}', tr!("Nome do computador"), tr!("Como ele aparece na rede"), Ctl::Write(Slot::Name, "")));
                save(&mut v, Group::Name, tr!("Mudar o nome"));
                v.push(line('\u{E950}', tr!("Processador"), "", Ctl::Text(m.cpu.trim().into())));
                v.push(line('\u{E7F4}', tr!("Placa de vídeo"), "", Ctl::Text(m.gpu.join(", "))));
                v.push(line('\u{E964}', tr!("Memória"), "", Ctl::Text(format!("{:.0} GB", m.ram as f64 / (1u64 << 30) as f64))));
                if !m.board.is_empty() {
                    v.push(line('\u{E9F5}', tr!("Placa-mãe"), "", Ctl::Text(m.board.clone())));
                }
                v.push(line('\u{E770}', "Windows", tr!("Compilação {}", m.build), Ctl::Text(m.windows.clone())));
                v.push(line('\u{E823}', tr!("Ligado há"), "", Ctl::Text(uptime(m.up))));
                v.push(Piece::Head(tr!("Discos").into()));
                for d in &self.drives {
                    if let Some((free, total)) = d.room {
                        v.push(line(d.icon, d.name.clone(), tr!("{} livres de {}", files::size(free), files::size(total)), Ctl::Meter(1.0 - free as f32 / total as f32, String::new())));
                    }
                }
                v.push(self.flip('\u{E74D}', tr!("Limpar sozinho"), tr!("Os arquivos temporários do Windows e dos programas"), Flag::StorageSense));
                if self.on(Flag::StorageSense) {
                    v.push(line(' ', tr!("Quando"), "", Ctl::Pick(every(self.sweep.every), Act::Drop(What::Every))));
                    v.push(line(' ', tr!("Esvaziar a Lixeira"), tr!("Só o que está lá há mais tempo que isso"), Ctl::Pick(age(self.sweep.bin), Act::Drop(What::Bin))));
                    v.push(line(' ', tr!("Apagar de Downloads"), tr!("Só o que você não abre há mais tempo que isso"), Ctl::Pick(age(self.sweep.down), Act::Drop(What::Down))));
                }
                let s = &self.swap;
                let now = match s.most {
                    Some(g) => swap(g),
                    None => tr!("Do seu jeito").into(),
                };
                let note = if s.size == 0 { tr!("Para quando a memória do computador acaba").into() } else { tr!("Reserva {} do disco; usa {} agora", files::size(s.size), files::size(s.used)) };
                v.push(line('\u{E964}', tr!("Memória em disco"), &note, Ctl::Pick(now, Act::Drop(What::Swap))));
                v.push(Piece::Head(tr!("Reiniciar e voltar atrás").into()));
                let to = self.paused.map(|t| files::when(t).split(' ').next().unwrap_or_default().to_string());
                v.push(line('\u{E769}', tr!("Pausar atualizações"), tr!("As correções de segurança também param"), Ctl::Pick(to.map_or_else(|| tr!("Não").into(), |t| tr!("Até {}", t)), Act::Drop(What::Pause))));
                v.push(line('\u{E777}', tr!("Não reiniciar sozinho a partir das"), tr!("O horário em que você costuma usar"), Ctl::Pick(oclock(self.hours.0), Act::Drop(What::From))));
                v.push(line(' ', tr!("Até as"), tr!("No máximo 18 horas depois"), Ctl::Pick(oclock(self.hours.1), Act::Drop(What::Till))));
                v.push(line('\u{E81C}', tr!("Ponto de restauração"), tr!("Guarda como o Windows está agora; seus arquivos não entram"), Ctl::Button(tr!("Criar"), Act::Point)));
                v.push(line(' ', tr!("Voltar a um ponto"), tr!("Desfaz programas e drivers instalados depois dele"), Ctl::Button(tr!("Escolher"), Act::Return)));
                v.push(line('\u{E90F}', tr!("Reiniciar nas opções avançadas"), tr!("Modo de segurança, reparo e a tela da placa-mãe"), Ctl::Button(tr!("Reiniciar…"), Act::Rescue)));
                v.push(Piece::Head(tr!("Janelas lado a lado").into()));
                v.push(self.flip('\u{E7C4}', tr!("Encaixar nas bordas"), tr!("Arrastar a janela até a borda, ou Win+setas"), Flag::Snap));
                if self.on(Flag::Snap) {
                    v.push(self.flip(' ', tr!("Sugerir o que pôr ao lado"), "", Flag::SnapAssist));
                    v.push(self.flip(' ', tr!("Modelos no botão de maximizar"), tr!("Ao parar o ponteiro em cima dele, ou Win+Z"), Flag::SnapMenu));
                    v.push(self.flip(' ', tr!("Modelos no alto da tela"), tr!("Ao arrastar uma janela para cima"), Flag::SnapBar));
                }
                v.push(self.flip('\u{E7C2}', tr!("Sacudir para esconder as outras"), tr!("Segurando a janela pelo título"), Flag::Shake));
                v.push(Piece::Head(tr!("Arquivos e jogos").into()));
                v.push(self.flip('\u{E8A5}', tr!("Mostrar a extensão dos arquivos"), tr!("Como .txt e .jpg, no Explorador"), Flag::Extensions));
                v.push(self.flip('\u{E7B3}', tr!("Mostrar arquivos ocultos"), tr!("No Explorador"), Flag::Hidden));
                v.push(self.flip('\u{E7FC}', tr!("Modo de jogo"), tr!("Dá preferência ao jogo aberto"), Flag::GameMode));
            }
        }
        self.links(&mut v);
        v
    }
    /// Quem aparece numa lista de permissões ou de avisos.
    fn who(&self, w: &who::Who, sub: String, ctl: Ctl) -> Piece {
        Piece::Line(Line { icon: '\u{E71D}', art: w.icon.clone(), name: w.name.clone(), sub, ctl })
    }
    fn make_tunes(&self, v: &mut Vec<Piece>) {
        let Some(all) = &self.tunes else { return v.push(Piece::Note(tr!("Lendo a lista…").into())) };
        let now = self.schemes.iter().find(|s| Some(&s.0) == self.scheme.as_ref()).map_or(tr!("Do seu jeito"), |s| &s.1);
        v.push(line('\u{E8D6}', tr!("Conjunto de sons"), tr!("Troca todos de uma vez"), Ctl::Pick(now.into(), Act::Drop(What::Scheme))));
        let mut long = None;
        for (i, t) in all.iter().enumerate() {
            if long != Some(t.long) {
                v.push(Piece::Head(if t.long { tr!("Alarmes e chamadas") } else { tr!("Quando acontece") }.into()));
                long = Some(t.long);
            }
            let f = t.file();
            v.push(line('\0', t.name.clone(), "", Ctl::Tune(if f.is_empty() { tr!("Nenhum").into() } else { f }, i)));
        }
    }
    fn make_looks(&self, v: &mut Vec<Piece>) {
        v.push(line('\u{E74E}', tr!("Guardar o visual de agora"), tr!("Dê um nome para voltar a ele depois"), Ctl::Write(Slot::Title, tr!("Nome do tema"))));
        if self.dirty(Group::Title) {
            v.push(line('\0', "", "", Ctl::Button(tr!("Guardar"), Act::Save(Group::Title))));
        }
        v.push(match self.looks {
            Some(_) => Piece::Looks,
            None => Piece::Note(tr!("Lendo a lista…").into()),
        });
    }
    fn make_teller(&self, i: usize, v: &mut Vec<Piece>) {
        let (Some(w), Some(n)) = (self.tellers.as_ref().and_then(|t| t.get(i)), self.way_now) else { return v.push(Piece::Note(tr!("Lendo a lista…").into())) };
        v.push(self.who(w, String::new(), Ctl::Switch(w.on, Act::Hush(i))));
        if !w.on {
            return v.push(Piece::Note(tr!("Desligado, este programa não avisa de jeito nenhum.").into()));
        }
        v.push(Piece::Head(tr!("Quando ele avisa").into()));
        for (k, (icon, name, sub, on)) in [('\u{E7F4}', tr!("Quadro na tela"), tr!("O aviso aparece por cima do que você está fazendo"), n.banner), ('\u{E8FD}', tr!("Guardar na lista"), tr!("Fica com os outros avisos até você ver"), n.list), ('\u{E767}', tr!("Tocar um som"), "", n.sound)].into_iter().enumerate() {
            v.push(line(icon, name, sub, Ctl::Switch(on, Act::Notice(k))));
        }
    }
    fn make_hands(&self, v: &mut Vec<Piece>) {
        let Some((now, sets)) = &self.hands else { return v.push(Piece::Note(tr!("Lendo a lista…").into())) };
        let at = hands::which(now, sets).and_then(|i| sets.get(i));
        v.push(line('\u{E8B0}', tr!("Conjunto"), tr!("Troca todos de uma vez"), Ctl::Pick(at.map_or(tr!("Do seu jeito"), |s| &s.name).into(), Act::Drop(What::Hands))));
        v.push(line('\u{E790}', tr!("De uma cor só"), tr!("Escolha embaixo, ou escreva a cor"), Ctl::Write(Slot::Ink, "#FFD000")));
        if self.dirty(Group::Ink) {
            v.push(line('\0', "", "", Ctl::Button(tr!("Usar esta cor"), Act::Save(Group::Ink))));
        }
        v.push(Piece::Inks);
        v.push(line('\u{E710}', tr!("Trazer um conjunto"), tr!("Depois de extrair o pacote, escolha um arquivo dele"), Ctl::Button(tr!("Escolher"), Act::Bring)));
        if at.is_some_and(|s| s.mine) {
            v.push(line('\u{E74D}', tr!("Apagar este conjunto"), tr!("Os do Windows voltam no lugar"), Ctl::Button(tr!("Apagar"), Act::Shed)));
        }
        v.push(Piece::Head(tr!("Um por um").into()));
        for (i, name) in hands::names().into_iter().enumerate() {
            let f = now.get(i).map(PathBuf::from).unwrap_or_default();
            let own = f.as_os_str().is_empty() || f.as_os_str().eq_ignore_ascii_case(hands::theirs(i, sets));
            let s = f.file_stem().filter(|_| !own).map_or(tr!("O do Windows").to_string(), |s| s.to_string_lossy().into_owned());
            let s = hands::color(&now[i..]).map_or(s, |c| format!("#{c:06X}"));
            v.push(Piece::Line(Line { icon: ' ', art: Some(f).filter(|f| f.is_file()), name: name.into(), sub: String::new(), ctl: Ctl::Pick(s, Act::Drop(What::Hand(i))) }));
        }
    }
    /// A cor do ponteiro, se é um dos que pintamos.
    fn ink(&self) -> Option<u32> {
        hands::color(&self.hands.as_ref()?.0)
    }
    /// Lê de novo os ponteiros, depois de uma mudança.
    fn regrip(&mut self, d: &mut Desk<Self>, r: windows::core::Result<()>) {
        if sys::REAL {
            self.hands = Some((hands::now(), hands::sets()));
        }
        self.changed(d, r);
    }
    fn make_power(&self, v: &mut Vec<Piece>) {
        let Some(all) = &self.opts else { return v.push(Piece::Note(tr!("Lendo a lista…").into())) };
        if let Some(p) = self.plans.0.get(self.plans.1) {
            v.push(Piece::Note(tr!("Estas mudanças valem só para o plano {}.", p.1)));
        }
        let bat = sys::battery().is_some();
        let mut head = "";
        for (i, o) in all.iter().enumerate() {
            if head != o.group {
                head = &o.group;
                v.push(Piece::Head(o.group.clone()));
            }
            for (b, sub) in [(false, tr!("Na tomada")), (true, tr!("Na bateria"))] {
                if bat || !b {
                    v.push(line('\0', o.name.clone(), if bat { sub } else { "" }, Ctl::Pick(power::say(&o.kind, o.now[b as usize]), Act::Drop(What::Opt(i, b)))));
                }
            }
        }
    }
    fn make_vpn(&self, new: bool, v: &mut Vec<Piece>) {
        if new {
            v.push(line('\u{E8AC}', tr!("Nome"), tr!("Como você quer ver na lista"), Ctl::Write(Slot::VpnName, "")));
            v.push(line('\u{E774}', tr!("Servidor"), "", Ctl::Write(Slot::VpnServer, "vpn.exemplo.com")));
            v.push(line('\u{E72E}', tr!("Tipo"), tr!("Se ninguém disse qual, deixe no automático"), Ctl::Pick(vpn::ways()[self.way].into(), Act::Drop(What::Way))));
            if self.way == vpn::L2TP {
                v.push(line('\u{E8D7}', tr!("Chave"), tr!("A mesma para todos que usam o servidor"), Ctl::Write(Slot::VpnKey, "")));
            }
            v.push(line(' ', "", "", Ctl::Button(tr!("Criar"), Act::Save(Group::Vpn))));
            return v.push(Piece::Note(tr!("O usuário e a senha você escreve na hora de conectar.").into()));
        }
        let Some(n) = self.tunnel() else { return };
        if n.on {
            v.push(line('\u{E705}', tr!("Conectada"), tr!("Tudo o que este computador faz na rede passa por ela"), Ctl::Button(tr!("Desconectar"), Act::Vpn(Tunnel::Leave))));
        } else {
            v.push(line('\u{E77B}', tr!("Usuário"), "", Ctl::Write(Slot::VpnUser, "")));
            v.push(line('\u{E8D7}', tr!("Senha"), "", Ctl::Write(Slot::VpnPass, if n.kept { tr!("Guardada no Windows") } else { "" })));
            v.push(line('\u{E74E}', tr!("Guardar para a próxima vez"), tr!("Quem guarda e cifra é o Windows"), Ctl::Switch(self.hold, Act::Vpn(Tunnel::Keep))));
            v.push(line(' ', "", "", if self.dialing { Ctl::Text(tr!("Conectando…").into()) } else { Ctl::Button(tr!("Conectar"), Act::Vpn(Tunnel::Dial)) }));
        }
        if !self.snag.is_empty() {
            v.push(Piece::Note(tr!("Não conectou: {}", self.snag)));
        }
        v.push(Piece::Head(tr!("Sobre ela").into()));
        v.push(line('\u{E774}', tr!("Servidor"), "", Ctl::Text(n.server.clone())));
        v.push(line('\u{E72E}', tr!("Tipo"), "", Ctl::Text(n.way.clone())));
        v.push(line('\u{E74D}', tr!("Tirar deste computador"), tr!("Some da lista, com a senha guardada"), Ctl::Button(tr!("Apagar"), Act::Vpn(Tunnel::Ask))));
    }
    fn make_sub(&self, s: Sub, v: &mut Vec<Piece>) {
        match s {
            Sub::Tunes => return self.make_tunes(v),
            Sub::Power => return self.make_power(v),
            Sub::Hands => return self.make_hands(v),
            Sub::Looks => return self.make_looks(v),
            Sub::Teller(i) => return self.make_teller(i, v),
            Sub::Vpn(_) | Sub::NewVpn => return self.make_vpn(s == Sub::NewVpn, v),
            _ => {}
        }
        let Sub::Perm(i) = s else {
            match &self.rows {
                None => v.push(Piece::Note(tr!("Lendo a lista…").into())),
                Some(r) => v.extend(r.iter().enumerate().map(|(i, r)| line(if r.on { '\u{E73E}' } else { ' ' }, r.name.clone(), r.sub.clone(), if r.on { Ctl::None } else { Ctl::Go(Act::Take(i)) }))),
            }
            return;
        };
        let Some(r) = &self.rule else { return v.push(Piece::Note(tr!("Lendo a lista…").into())) };
        let k = &who::KINDS[i];
        if r.shut {
            v.push(Piece::Note(tr!("Um administrador desligou isto para o computador todo.").into()));
        }
        v.push(line(k.icon, tr!("Deixar os programas usarem"), tr!("Desligado, nenhum da lista usa"), Ctl::Switch(r.on, Act::Allow(0))));
        if let Some(p) = r.plain {
            v.push(line('\u{E71D}', tr!("Programas comuns"), tr!("Os que não vieram da Microsoft Store, todos juntos"), Ctl::Switch(p && r.on, Act::Allow(1))));
        }
        let now = who::now();
        let mut last = None;
        for (n, w) in r.apps.iter().enumerate() {
            let plain = w.key.is_empty();
            if last != Some(plain) {
                v.push(Piece::Head(if plain { tr!("Comuns que já usaram") } else { tr!("Da Microsoft Store") }.into()));
                last = Some(plain);
            }
            v.push(self.who(w, who::ago(w.used, now), if plain { Ctl::None } else { Ctl::Switch(w.on && r.on, Act::Allow(n + 2)) }));
        }
        if r.apps.is_empty() {
            v.push(Piece::Note(tr!("Nenhum programa pediu isto ainda.").into()));
        }
    }
    fn press(&self, b: Button, battery: bool) -> Option<u32> {
        self.fake(Fake::Press(b, battery)).or_else(|| more::press(b, battery))
    }
    /// As formas de escrever, com a escolhida; nas versões de teste, a que se fingiu escolher.
    fn forms(&self, w: time::Way) -> (Vec<(String, String)>, usize) {
        let (all, at) = time::ways(w);
        let at = self.fake(Fake::Form(w)).map_or(at, |x| x as usize);
        (all, at)
    }
    fn cursor(&self) -> Option<usize> {
        self.fake(Fake::Look).map(|i| i as usize).or_else(more::look)
    }
    fn fake(&self, k: Fake) -> Option<u32> {
        self.fakes.get(&k).copied()
    }
    fn feign(&mut self, k: Fake, v: u32) {
        if !sys::REAL {
            self.fakes.insert(k, v);
        }
    }
    /// Todas as palavras têm de aparecer, em qualquer ordem e sem ligar para acento.
    fn search(&self) -> Vec<Piece> {
        let q = files::plain(&self.query.string());
        let words: Vec<&str> = q.split_whitespace().collect();
        let has = |s: &str| {
            let s = files::plain(s);
            words.iter().all(|w| s.contains(w))
        };
        if self.sub.is_some() {
            let mut v: Vec<Piece> = self.make().into_iter().filter(|p| matches!(p, Piece::Line(l) if has(&format!("{} {}", l.name, l.sub)))).collect();
            if v.is_empty() {
                v.push(Piece::Note(tr!("Nada com esse nome.").into()));
            }
            return v;
        }
        let title = |p: Page| PAGES.iter().find(|x| x.0 == p).map(|x| (x.1, t(x.2))).unwrap();
        let mut v = vec![];
        for (name, page, more) in OWN {
            let (at, name, more) = (title(*page), t(name), t(more));
            if has(&format!("{name} {more} {}", at.1)) {
                v.push(line(at.0, name, at.1, Ctl::Go(Act::Page(*page))));
            }
        }
        for (i, k) in who::KINDS.iter().enumerate() {
            if has(&format!("{} {} {}", t(k.name), t(k.words), tr!("Quem pode usar permissão"))) {
                v.push(line(k.icon, t(k.name), tr!("Quem pode usar"), Ctl::Go(Act::Open(Sub::Perm(i)))));
            }
        }
        for (i, l) in LINKS.iter().enumerate() {
            if has(&format!("{} {} {}", t(l.name), t(l.words), title(l.page).1)) {
                v.push(line(l.icon, t(l.name), if l.uri.starts_with("smooth:") { tr!("Abre outro programa do Smooth") } else { tr!("Abre a tela do Windows") }, Ctl::Go(Act::Link(i))));
            }
        }
        let apps: Vec<Piece> = self.apps.iter().flatten().enumerate().filter(|(_, a)| has(&a.name)).take(12).map(|(i, a)| self.app(i, a)).collect();
        if !apps.is_empty() {
            v.push(Piece::Head(tr!("Programas instalados").into()));
            v.extend(apps);
        }
        if v.is_empty() {
            v.push(Piece::Note(tr!("Nada com esse nome.").into()));
        }
        v
    }
    fn view(&self) -> &Vec<Piece> {
        if self.query.is_empty() { &self.pieces } else { &self.found }
    }
    fn wide(w: f32) -> f32 {
        (w - 14.0).clamp(200.0, 900.0)
    }
    fn tall(&self, p: &Piece, first: bool, w: f32) -> f32 {
        match p {
            Piece::Head(_) => if first { 30.0 } else { 44.0 },
            Piece::Note(s) => self.gfx.shared.measure(s, 13.0, 400, Some(w - 8.0)).1 + 18.0,
            Piece::Line(l) => if l.sub.is_empty() { 50.0 } else { 58.0 },
            Piece::Screens => 208.0,
            Piece::Modes => 158.0,
            Piece::Wall => 158.0,
            Piece::Looks => {
                let (n, _, h) = Self::cards(w);
                self.looks.as_ref().map_or(0, |l| l.1.len()).div_ceil(n) as f32 * (h + 14.0) + 14.0
            }
            Piece::Inks => (hands::INKS.len() as f32 / Self::across(w).min(12.0)).ceil() * 44.0 + 14.0,
            Piece::Colors => (more::COLORS.len() as f32 / Self::across(w)).ceil() * 44.0 + 14.0,
            Piece::Clock => 92.0,
        }
    }
    /// Os cartões dos temas: quantos por fileira, a largura e a altura de cada um.
    fn cards(w: f32) -> (usize, f32, f32) {
        let n = ((w + 14.0) / 214.0).floor().clamp(2.0, 4.0);
        let c = (w - 14.0 * (n - 1.0)) / n;
        (n as usize, c, c * 0.6 + 34.0)
    }
    /// Quantas cores cabem numa fileira, sempre em fileiras cheias.
    fn across(w: f32) -> f32 {
        [24.0, 12.0, 8.0, 6.0].into_iter().find(|n| n * 44.0 <= w).unwrap_or(4.0)
    }
    fn undo(&mut self) {
        match self.trial.take() {
            Some(Trial::Mode(dev, ..)) => sys::undo_mode(&dev),
            Some(Trial::Show(was)) => drop(show::set_way(was)),
            None => {}
        }
    }
    fn changed(&mut self, d: &mut Desk<Self>, r: Result<()>) {
        if let Err(e) = r {
            let m = e.message();
            d.say(tr!("O Windows não deixou mudar: {}", if m.is_empty() { tr!("sem explicação").into() } else { m }));
        }
        self.build();
        d.paint();
    }
    /// Troca o perfil de cor de uma tela e lê de novo o que ficou valendo.
    fn tint(&mut self, d: &mut Desk<Self>, n: usize, to: Option<String>) {
        let (Some(m), Some(Some(t))) = (self.monitors.get(n), self.tints.get_mut(n)) else { return };
        let was = t.at.map(|i| t.all[i].0.clone());
        let r = tint::set(&m.dev, was.as_deref(), to.as_deref());
        if sys::REAL {
            if let Some(now) = tint::read(&m.dev) {
                *t = now;
            }
        } else {
            t.at = to.and_then(|f| t.all.iter().position(|x| x.0 == f));
        }
        self.changed(d, r);
    }
    fn typed(&mut self, d: &mut Desk<Self>) -> Result<()> {
        self.build();
        self.point(d)?;
        d.paint();
        d.scroll_to(0.0, None)
    }
    /// Pede os ícones do que está na lista.
    fn icons(&mut self) {
        if let Some((_, all)) = self.looks.as_ref().filter(|_| self.view().iter().any(|p| matches!(p, Piece::Looks))) {
            let walls: Vec<PathBuf> = all.iter().filter_map(|l| l.wall.clone()).filter(|p| !self.asked.contains(p)).collect();
            self.asked.extend(walls.iter().cloned());
            if !walls.is_empty() {
                self.studio.want(walls.into_iter().map(|p| Job { key: Key::Own(p.clone(), 0), path: p, thumb: true, px: 480 }).collect());
            }
        }
        let all: Vec<PathBuf> = self.view().iter().filter_map(|p| if let Piece::Line(l) = p { l.art.clone() } else { None }).filter(|p| !self.asked.contains(p)).collect();
        if !all.is_empty() {
            self.asked.extend(all.iter().cloned());
            let hand = |p: &PathBuf| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("cur") || e.eq_ignore_ascii_case("ani"));
            let (hands, all): (Vec<_>, Vec<_>) = all.into_iter().partition(hand);
            for p in hands {
                if let Some(px) = hands::picture(&p, 48) {
                    self.art.insert(p, Bitmap::new(48, 48, px));
                }
            }
            self.studio.want(all.into_iter().map(|p| Job { key: Key::Own(p.clone(), 0), path: p, thumb: false, px: 48 }).collect());
        }
    }
}

impl Program for Sets {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothSets", name: "Configurações", folder: "Smooth Settings", icon: '\u{E713}', size: (980.0, 680.0), min: (560.0, 500.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (into, news) = channel();
        let (out, bell) = (into.clone(), d.bell());
        let studio = Studio::new(move |p| {
            if let (Key::Own(k, _), Some((w, h, px))) = (p.key, p.image) {
                let _ = out.send(Got::Art(k, w, h, px));
                bell();
            }
        });
        let (lamp, asks) = channel::<(isize, f32)>();
        std::thread::spawn(move || {
            while let Ok(first) = asks.recv() {
                // Arrastando chegam muitos; só o último de cada monitor interessa.
                let mut last = vec![first];
                while let Ok(a) = asks.recv_timeout(Duration::from_millis(40)) {
                    last.retain(|x| x.0 != a.0);
                    last.push(a);
                }
                last.into_iter().for_each(|(h, v)| sys::set_light(h, v));
            }
        });
        let ask = std::env::args().nth(1).or_else(|| d.saved("pagina").map(String::from));
        let (page, sub) = match ask.and_then(|a| asked(&a)) {
            Some(Act::Page(p)) => (p, None),
            Some(Act::Open(s)) => (s.page(), Some(s)),
            _ => (Page::Screen, None),
        };
        let mut s = Sets {
            gfx: d.gfx.clone(),
            page,
            mark: None,
            query: Field::default(),
            typing: false,
            selecting: false,
            from: 0.0,
            found: vec![],
            monitors: vec![],
            lights: vec![],
            out: Side::default(),
            mic: Side::default(),
            nets: vec![],
            radios: Radios::default(),
            paired: None,
            apps: None,
            starts: vec![],
            machine: Machine::default(),
            drives: vec![],
            plans: (vec![], 0),
            wall: None,
            art: HashMap::new(),
            asked: HashSet::new(),
            studio,
            dials: vec![],
            flags: vec![],
            idles: vec![],
            trial: None,
            scales: vec![],
            tints: vec![],
            hdrs: vec![],
            show: None,
            pull: None,
            cards: vec![],
            accent: None,
            proxy: more::Proxy::default(),
            buttons: (vec![], vec![]),
            fakes: HashMap::new(),
            tellers: None,
            boards: vec![],
            online: false,
            helps: vec![],
            tunes: None,
            opts: None,
            looks: None,
            way_now: None,
            sweep: more::Sweep { every: 0, bin: 30, down: 0 },
            swap: more::Swap { most: Some(0), size: 5 << 30, used: 300 << 20 },
            paused: None,
            hours: (8, 17),
            hands: None,
            schemes: vec![],
            scheme: None,
            vpns: vec![],
            way: 0,
            hold: true,
            dialing: false,
            snag: String::new(),
            sub,
            rule: None,
            rows: None,
            drafts: HashMap::new(),
            at: None,
            lefts: RefCell::default(),
            opened: vec![],
            into,
            news,
            lamp,
            pieces: vec![],
            active: true,
            due: false,
        };
        s.load(d);
        // A busca também acha programas.
        if page != Page::Apps {
            s.list(d);
        }
        Ok(s)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("pagina", PAGES.iter().find(|p| p.0 == self.page).map(|p| p.2.to_string()).unwrap_or_default())]
    }
    fn closing(&mut self, _d: &mut Desk<Self>) -> bool {
        // Fechar sem responder é o mesmo que não confirmar.
        self.undo();
        true
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            self.gfx = d.gfx.clone();
        }
        d.back.Children()?.RemoveAll()?;
        let m = Frame::new(&d.gfx, (d.size.0 * d.k, d.size.1 * d.k), 0.0, d.theme.pal.raised)?;
        d.back.Children()?.InsertAtTop(&m.visual)?;
        self.mark = Some(m);
        self.point(d)?;
        d.free = if d.size.0 < 780.0 { 220.0 } else { 300.0 };
        d.paint();
        Ok(())
    }

    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        let x = PAD * 2.0 + Self::side(size) + 6.0;
        let v = rect(x, BAR + 58.0, size.0 - x - 4.0, size.1 - BAR - 58.0 - 6.0);
        let w = Self::wide(v.w);
        let mut y = 0.0;
        for (i, p) in self.view().iter().enumerate() {
            y += self.tall(p, i == 0, w);
        }
        Some((v, y + 12.0))
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let size = ui.size;
        let f = rect((ui.bar.right() - 264.0).max(ui.bar.x), ui.bar.y - 1.0, (ui.bar.w).min(264.0), 36.0);
        self.from = ui.field(p, f, '\u{E721}', if self.sub.is_some() { tr!("Procurar nesta lista") } else { tr!("Procurar um ajuste") }, &self.query, self.typing, Act::Search);
        if !self.query.is_empty() {
            ui.icon(p, rect(f.right() - 33.0, f.y + 3.0, 30.0, 30.0), '\u{E711}', false, tr!("Limpar"), Act::Clear);
        }
        let small = Self::side(size) < 60.0;
        let at = (self.query.is_empty() || self.sub.is_some()).then_some(self.page);
        for (i, (page, icon, name, _)) in PAGES.iter().enumerate() {
            let name = t(name);
            let r = self.tab(i, size);
            let on = at == Some(*page);
            p.icon(*icon, rect(r.x + 4.0, r.y, 38.0, r.h), 16.0, if on { pal.accent } else { pal.text });
            if small {
                ui.push_tip(r, Act::Page(*page), name);
            } else {
                p.text(name, rect(r.x + 46.0, r.y, r.w - 54.0, r.h), style(13.5, if on { 600 } else { 450 }, pal.text, Align::Left));
                ui.hit(r, Act::Page(*page));
            }
        }
        let x = PAD * 2.0 + Self::side(size) + 6.0;
        let (_, _, name, sub) = PAGES.iter().find(|p| p.0 == self.page).unwrap();
        let (name, sub) = (t(name), t(sub));
        let (name, sub) = match self.sub {
            Some(Sub::Perm(i)) => (t(who::KINDS[i].name), tr!("Quem pode usar")),
            Some(Sub::Zone) => (tr!("Fuso horário"), tr!("Do oeste para o leste")),
            Some(Sub::Country) => (tr!("País"), tr!("Onde este computador está")),
            Some(Sub::Board) => (tr!("Teclados"), tr!("O desenho das teclas, em cada idioma")),
            Some(Sub::Tunes) => (tr!("Sons do Windows"), tr!("O que toca em cada coisa")),
            Some(Sub::Power) => (tr!("Opções avançadas de energia"), self.plans.0.get(self.plans.1).map_or("", |p| &p.1)),
            Some(Sub::Looks) => (tr!("Temas"), tr!("Um clique troca tudo")),
            Some(Sub::Teller(i)) => (self.tellers.as_ref().and_then(|t| t.get(i)).map_or("", |w| &w.name), tr!("Como este programa avisa")),
            Some(Sub::Hands) => (tr!("Desenhos do ponteiro"), tr!("Um para cada coisa que ele faz")),
            Some(Sub::NewVpn) => (tr!("VPN nova"), tr!("Um caminho cifrado até outra rede")),
            Some(Sub::Vpn(_)) => (self.tunnel().map_or("VPN", |v| &v.name), "VPN"),
            None if self.query.is_empty() => (name, sub),
            None => (tr!("Resultados"), tr!("Enter abre o primeiro")),
        };
        let mut x = x;
        if self.sub.is_some() {
            ui.icon(p, rect(x, BAR + 6.0, 36.0, 36.0), '\u{E72B}', false, tr!("Voltar"), Act::Back);
            x += 44.0;
        }
        p.text(name, rect(x + 2.0, BAR, size.0 - x - 20.0, 30.0), style(22.0, 700, pal.text, Align::Left));
        p.text(sub, rect(x + 2.0, BAR + 29.0, size.0 - x - 20.0, 20.0), style(12.5, 450, pal.dim, Align::Left));
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        self.icons();
        let pal = ui.pal;
        let w = Self::wide(ui.size.0);
        let all = self.view();
        let mut y = 0.0;
        let is = |i: usize| matches!(all.get(i), Some(Piece::Line(_)));
        // Um cartão atrás de cada grupo de linhas.
        let mut top = None;
        for (i, q) in all.iter().enumerate() {
            let h = self.tall(q, i == 0, w);
            if is(i) && top.is_none() {
                top = Some(y);
            }
            y += h;
            if is(i) && !is(i + 1) {
                let t = top.take().unwrap_or(y);
                ui.card(p, rect(0.0, t, w, y - t));
            }
        }
        y = 0.0;
        for (i, q) in all.iter().enumerate() {
            let h = self.tall(q, i == 0, w);
            let r = rect(0.0, y, w, h);
            y += h;
            match q {
                Piece::Head(s) => p.text(s, rect(4.0, r.bottom() - 28.0, w - 8.0, 20.0), style(13.0, 650, pal.dim, Align::Left)),
                Piece::Note(s) => p.text(s, rect(4.0, r.y + 6.0, w - 8.0, r.h - 12.0), style(13.0, 400, pal.dim, Align::Left)),
                Piece::Line(l) => {
                    if i > 0 && is(i - 1) {
                        p.fill(rect(16.0, r.y, w - 32.0, 1.0), 0.0, pal.line);
                    }
                    self.row(p, ui, i, l, r);
                }
                Piece::Screens => self.screens(p, ui, r),
                Piece::Modes => self.modes(p, ui, r),
                Piece::Colors => {
                    let n = Self::across(w) as usize;
                    for (i, c) in more::COLORS.iter().enumerate() {
                        let a = rect(4.0 + (i % n) as f32 * 44.0, r.y + 10.0 + (i / n) as f32 * 44.0, 34.0, 34.0);
                        p.circle(a.cx(), a.cy(), 15.0, rgb(*c));
                        if self.accent == Some(*c) && !self.on(Flag::AutoAccent) {
                            p.oval(rect(a.cx() - 18.5, a.cy() - 18.5, 37.0, 37.0), 2.0, pal.text);
                        }
                        ui.round(a, 17.0, Act::Accent(*c));
                    }
                }
                Piece::Looks => {
                    let Some((now, all)) = &self.looks else { continue };
                    let (n, cw, ch) = Self::cards(w);
                    for (i, l) in all.iter().enumerate() {
                        let a = rect((i % n) as f32 * (cw + 14.0), r.y + 14.0 + (i / n) as f32 * (ch + 14.0), cw, cw * 0.6);
                        match l.wall.as_ref().and_then(|w| self.art.get(w)) {
                            Some(b) => cover(p, b, a, 14.0),
                            None => p.fill(a, 14.0, pal.well),
                        }
                        // Uma janela em miniatura mostra o claro ou escuro e a cor.
                        let (back, ink) = (|d: bool| rgb(if d { 0x202020 } else { 0xf3f3f3 }), |d: bool| rgb(if d { 0x5a5a5a } else { 0xc4c4c4 }));
                        let m = rect(a.x + 14.0, a.bottom() - 58.0, 72.0, 44.0);
                        p.fill(m, 7.0, back(l.dark[0]));
                        p.fill(rect(m.x + 8.0, m.y + 9.0, 40.0, 4.0), 2.0, ink(l.dark[0]));
                        p.fill(rect(m.x + 8.0, m.y + 18.0, 30.0, 4.0), 2.0, ink(l.dark[0]));
                        p.fill(rect(m.x + 8.0, m.bottom() - 15.0, 26.0, 8.0), 4.0, rgb(l.ink.unwrap_or(0x8e8e93)));
                        p.fill(rect(m.right() + 8.0, m.bottom() - 14.0, 40.0, 14.0), 5.0, back(l.dark[1]));
                        p.fill(rect(m.right() + 15.0, m.bottom() - 9.0, 26.0, 4.0), 2.0, ink(l.dark[1]));
                        let on = looks::same(l, now);
                        p.stroke(a, 14.0, if on { 2.5 } else { 1.0 }, if on { pal.accent } else { pal.line });
                        p.text(&l.name, rect(a.x + 4.0, a.bottom() + 6.0, cw - 8.0, 22.0), style(13.0, if on { 650 } else { 500 }, pal.text, Align::Left));
                        ui.round(a, 14.0, Act::Dress(i));
                        if l.mine {
                            let x = rect(a.right() - 38.0, a.y + 8.0, 30.0, 30.0);
                            p.fill(x, 10.0, pal.track);
                            ui.icon(p, x, '\u{E74D}', false, tr!("Apagar"), Act::Burn(i));
                        }
                    }
                }
                Piece::Inks => {
                    let (n, now) = (Self::across(w).min(12.0) as usize, self.ink());
                    for (i, c) in hands::INKS.iter().enumerate() {
                        let a = rect(4.0 + (i % n) as f32 * 44.0, r.y + 10.0 + (i / n) as f32 * 44.0, 34.0, 34.0);
                        p.circle(a.cx(), a.cy(), 15.0, rgb(*c));
                        if now == Some(*c) {
                            p.oval(rect(a.cx() - 18.5, a.cy() - 18.5, 37.0, 37.0), 2.0, pal.text);
                        }
                        ui.round(a, 17.0, Act::Ink(*c));
                    }
                }
                Piece::Clock => {
                    let (all, at) = self.forms(time::Way::Clock);
                    p.text(&time::clock(&all[at].0.replace("mm", "mm:ss")), rect(4.0, r.y + 4.0, w - 8.0, 46.0), style(38.0, 650, pal.text, Align::Left));
                    p.text(&time::date(if smooth_base::lang::english() { "dddd, MMMM d, yyyy" } else { "dddd, d 'de' MMMM 'de' yyyy" }), rect(4.0, r.y + 52.0, w - 8.0, 22.0), style(14.0, 450, pal.dim, Align::Left));
                }
                Piece::Wall => {
                    let a = rect(0.0, r.y + 2.0, 256.0, 144.0);
                    match &self.wall {
                        Some(b) => cover(p, b, a, 14.0),
                        None => p.fill(a, 14.0, pal.well),
                    }
                    p.stroke(a, 14.0, 1.0, pal.line);
                    ui.button(p, rect(a.right() + 16.0, a.cy() - 18.0, 132.0, 36.0), tr!("Trocar imagem"), Tone::Accent, Act::Wall);
                }
            }
        }
    }

    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Page(p) => self.go(d, p),
            Act::Clear => {
                self.query = Field::default();
                self.typed(d)
            }
            Act::Flip(f) => {
                let on = !self.on(f);
                let r = sys::turn(f, on);
                self.pretend(f, on);
                self.changed(d, r);
                Ok(())
            }
            Act::Dark(on) => {
                let r = sys::turn(Flag::AppsDark, on).and_then(|_| sys::turn(Flag::SystemDark, on));
                self.pretend(Flag::AppsDark, on);
                self.pretend(Flag::SystemDark, on);
                self.changed(d, r);
                Ok(())
            }
            Act::Mute(mic) => {
                let s = if mic { &mut self.mic } else { &mut self.out };
                let on = !s.mute;
                let r = sys::set_mute(mic, on);
                if r.is_ok() {
                    s.mute = on;
                }
                self.changed(d, r);
                Ok(())
            }
            Act::Radio(blue) => {
                let r = if blue { &mut self.radios.blue } else { &mut self.radios.wifi };
                let on = !r.unwrap_or(false);
                *r = Some(on);
                self.work(d, move || match sys::set_radio(blue, on) {
                    Ok(()) => Got::Radios(if sys::REAL { sys::radios() } else if blue { Radios { wifi: Some(false), blue: Some(on) } } else { Radios { wifi: Some(on), blue: Some(true) } }),
                    Err(e) => Got::Failed(e.message()),
                });
                self.changed(d, Ok(()));
                Ok(())
            }
            Act::Drop(w) => {
                let (all, at) = self.options(w);
                let rows: Vec<Row<Act>> = all.iter().enumerate().map(|(i, s)| Row::Item(Item { icon: if Some(i) == at { '\u{E73E}' } else { ' ' }, text: kept(s), keys: "", on: true, red: false, act: Act::Choose(w, i) })).collect();
                d.menu(self.under(d, w), &rows)
            }
            Act::Choose(w, i) => self.choose(d, w, i),
            Act::Link(i) => {
                let done = match LINKS[i].uri.strip_prefix("smooth:") {
                    _ if !sys::REAL => true,
                    Some(n) => {
                        let (n, ask) = n.split_once(' ').map_or((n, None), |x| (x.0, Some(x.1)));
                        ops::sibling(n).is_some_and(|x| std::process::Command::new(x).args(ask).spawn().is_ok())
                    }
                    None => files::open(Path::new(LINKS[i].uri)),
                };
                if !done {
                    d.say(tr!("O Windows não abriu essa tela"));
                }
                Ok(())
            }
            Act::Copy(i) => {
                if let Some(Piece::Line(Line { ctl: Ctl::Text(s), .. })) = self.view().get(i) {
                    if ops::put_text(d.hwnd, s).is_ok() {
                        d.say(tr!("Copiado"));
                    }
                }
                Ok(())
            }
            Act::Lock => {
                d.modal(|h| pick::open(h, &[(tr!("Imagens"), "*.jpg;*.jpeg;*.png;*.bmp")]), |me, d, v: Vec<PathBuf>| {
                    if let Some(p) = v.into_iter().next() {
                        me.work(d, move || match more::set_lock(&p) {
                            Ok(()) => Got::Did(tr!("Imagem trocada")),
                            Err(e) => Got::Failed(e.message()),
                        });
                    }
                    Ok(())
                });
                Ok(())
            }
            Act::Wall => {
                d.modal(|h| pick::open(h, &[(tr!("Imagens"), "*.jpg;*.jpeg;*.png;*.bmp;*.webp;*.heic")]), |me, d, v: Vec<PathBuf>| {
                    if let Some(p) = v.first() {
                        let r = sys::set_wallpaper(p);
                        me.changed(d, r);
                        me.load(d);
                    }
                    Ok(())
                });
                Ok(())
            }
            Act::Remove(i) => {
                let Some(a) = self.apps.as_ref().and_then(|a| a.get(i)) else { return Ok(()) };
                let title = tr!("Desinstalar {}?", a.name);
                let body = if a.remove.starts_with(who::APPX) { tr!("Sai só desta conta, com os dados dele. Dá para instalar de novo pela Microsoft Store.") } else { tr!("Vai abrir o desinstalador do próprio programa, que mostra o que fazer.") };
                d.ask(title, body, vec![Reply { text: tr!("Desinstalar"), tone: Tone::Red, act: Some(Act::RemoveNow(i)) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }])
            }
            Act::RemoveNow(i) => {
                let Some(a) = self.apps.as_ref().and_then(|a| a.get(i)) else { return Ok(()) };
                if let Some(full) = a.remove.strip_prefix(who::APPX) {
                    let full = full.to_string();
                    d.say(tr!("Desinstalando…"));
                    self.work(d, move || match who::uninstall(&full) {
                        Ok(()) => Got::Did(tr!("Desinstalado")),
                        Err(e) => Got::Failed(e.message()),
                    });
                    return Ok(());
                }
                d.say(if sys::remove(d.hwnd, a) { tr!("Abrindo o desinstalador…") } else { tr!("O desinstalador não abriu") });
                Ok(())
            }
            Act::Start(i) => {
                let Some(s) = self.starts.get_mut(i) else { return Ok(()) };
                let r = sys::set_startup(s, !s.on);
                if r.is_ok() {
                    s.on = !s.on;
                }
                self.changed(d, r);
                Ok(())
            }
            Act::Admin(i) => {
                let Some(s) = self.starts.get(i) else { return Ok(()) };
                let op = vec!["inicio".into(), if s.on { "desligar" } else { "ligar" }.into(), s.key.into(), s.value.clone()];
                self.boss(d, op, if s.on { tr!("Não abre mais com o Windows") } else { tr!("Agora abre com o Windows") });
                Ok(())
            }
            Act::KeepMode => {
                d.stop(BACK);
                if let Some(t) = self.trial.take() {
                    if let Trial::Mode(dev, size, hz, turn) = t {
                        sys::set_mode(&dev, size, hz, turn, true);
                    }
                    d.say(tr!("Tela ajustada"));
                }
                Ok(())
            }
            Act::UndoMode => {
                d.stop(BACK);
                d.unask()?;
                self.undo();
                self.load(d);
                Ok(())
            }
            Act::Open(s) => {
                // Veio da busca: a página dona da lista fica marcada.
                self.page = s.page();
                self.query = Field::default();
                self.leave();
                self.sub = Some(s);
                if let Sub::Teller(i) = s {
                    self.way_now = self.tellers.as_ref().and_then(|t| t.get(i)).map(|w| if sys::REAL { who::way(&w.key) } else { who::Way { banner: true, list: true, sound: i % 2 == 0 } });
                }
                self.hold = true;
                self.load(d);
                self.point(d)?;
                d.scroll_to(0.0, None)
            }
            Act::Back => {
                self.query = Field::default();
                self.leave();
                self.load(d);
                self.point(d)?;
                d.scroll_to(0.0, None)
            }
            Act::Take(i) => {
                let (Some(s), Some(r)) = (self.sub, self.rows.as_ref().and_then(|r| r.get(i)).cloned()) else { return Ok(()) };
                let done = match s {
                    Sub::Zone => time::set_zone(&r.id),
                    Sub::Country => time::set_country(&r.id),
                    _ => time::set_board(&r.id, time::Board::Add),
                };
                let good = done.is_ok();
                self.changed(d, done);
                if good {
                    d.say(r.name.clone());
                    return self.act(d, Act::Back);
                }
                Ok(())
            }
            Act::Allow(n) => {
                let (Some(Sub::Perm(i)), Some(r)) = (self.sub, &mut self.rule) else { return Ok(()) };
                let kind = who::KINDS[i].id;
                // Com tudo desligado, mexer em um só não teria efeito.
                if n > 0 && !r.on {
                    d.say(tr!("Primeiro ligue o de cima"));
                    return Ok(());
                }
                let (app, on) = match n {
                    0 => { r.on = !r.on; (String::new(), r.on) }
                    1 => { let on = !r.plain.unwrap_or(true); r.plain = Some(on); ("NonPackaged".into(), on) }
                    _ => { let Some(w) = r.apps.get_mut(n - 2) else { return Ok(()) }; w.on = !w.on; (w.key.clone(), w.on) }
                };
                let done = who::allow(kind, &app, on);
                if n == 0 {
                    self.feign(Fake::Perm(i), on.into());
                }
                self.changed(d, done);
                Ok(())
            }
            Act::Hush(i) => {
                let Some(w) = self.tellers.as_mut().and_then(|t| t.get_mut(i)) else { return Ok(()) };
                w.on = !w.on;
                let done = who::hush(&w.key, w.on);
                self.changed(d, done);
                Ok(())
            }
            Act::Save(g) => self.save(d, g),
            Act::Hdr(i) => {
                let (Some(m), Some(Some(on))) = (self.monitors.get(i), self.hdrs.get_mut(i)) else { return Ok(()) };
                let done = show::set_hdr(&m.dev, !*on);
                if done.is_ok() {
                    *on = !*on;
                }
                self.changed(d, done);
                Ok(())
            }
            Act::Main(i) => {
                let all: Vec<_> = self.monitors.iter().map(|m| m.r).collect();
                self.lay(d, all, i);
                Ok(())
            }
            Act::AddCard => {
                d.modal(|h| pick::open(h, &[(tr!("Programas"), "*.exe")]), |me, d, v: Vec<PathBuf>| {
                    let Some(p) = v.first() else { return Ok(()) };
                    let app = p.to_string_lossy().into_owned();
                    if !me.cards.iter().any(|c| c.app.eq_ignore_ascii_case(&app)) {
                        let r = show::set_card(&app, 2);
                        if r.is_ok() {
                            let (name, icon) = who::named(&app);
                            me.cards.push(Card { app, at: 2, name, icon });
                        }
                        me.changed(d, r);
                    }
                    Ok(())
                });
                Ok(())
            }
            Act::Accent(c) => {
                let r = more::set_accent(c);
                if r.is_ok() {
                    self.accent = Some(c);
                    self.pretend(Flag::AutoAccent, false);
                    self.forget(Group::Hex);
                }
                self.changed(d, r);
                Ok(())
            }
            Act::Proxy => {
                let on = !self.proxy.on;
                // Sem o endereço não há o que ligar: primeiro escreve.
                if on && self.proxy.server.is_empty() {
                    self.proxy.on = true;
                    self.opened.push(Group::Proxy);
                    self.begin(Slot::Server);
                    self.changed(d, Ok(()));
                    return Ok(());
                }
                let p = more::Proxy { on, ..self.proxy.clone() };
                let r = more::set_proxy(&p);
                if r.is_ok() {
                    self.proxy = p;
                    self.forget(Group::Proxy);
                }
                self.changed(d, r);
                Ok(())
            }
            Act::Help(a, hot) => {
                let Some((_, (on, key))) = self.helps.iter_mut().find(|h| h.0 == a) else { return Ok(()) };
                let v = if hot { key } else { on };
                let r = more::set_help(a, hot, !*v);
                if r.is_ok() {
                    *v = !*v;
                }
                self.changed(d, r);
                Ok(())
            }
            Act::Online => {
                self.feign(Fake::Online, (!self.online).into());
                self.boss(d, vec!["hora".into(), if self.online { "desligar" } else { "ligar" }.into()], if self.online { tr!("Agora você acerta o relógio") } else { tr!("Relógio acertado") });
                Ok(())
            }
            Act::Sync => {
                self.boss(d, vec!["hora".into(), "acertar".into()], tr!("Relógio acertado"));
                Ok(())
            }
            Act::Hear(i) => {
                let Some(t) = self.tunes.as_ref().and_then(|t| t.get(i)) else { return Ok(()) };
                if t.now.is_empty() {
                    d.say(tr!("Este não toca nada"));
                } else if !tunes::hear(&t.now) {
                    d.say(tr!("Este arquivo não toca"));
                }
                Ok(())
            }
            Act::Dress(i) => {
                let Some(l) = self.looks.as_ref().and_then(|l| l.1.get(i)).cloned() else { return Ok(()) };
                let r = looks::wear(&l);
                self.pretend(Flag::AppsDark, l.dark[0]);
                self.pretend(Flag::SystemDark, l.dark[1]);
                self.pretend(Flag::AutoAccent, l.ink.is_none());
                if let Some(x) = &mut self.looks {
                    x.0 = l;
                }
                self.load(d);
                self.changed(d, r);
                Ok(())
            }
            Act::Burn(i) => {
                let Some(l) = self.looks.as_ref().and_then(|l| l.1.get(i)) else { return Ok(()) };
                if looks::worn(l) {
                    d.say(tr!("Está em uso. Troque de tema antes"));
                    return Ok(());
                }
                d.ask(tr!("Apagar o tema {}?", l.name), tr!("A cópia do papel de parede que veio com ele também sai."), vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::BurnNow(i)) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }])
            }
            Act::BurnNow(i) => {
                let Some((_, all)) = self.looks.as_mut().filter(|l| i < l.1.len()) else { return Ok(()) };
                let r = looks::drop(&all[i]);
                if r.is_ok() {
                    all.remove(i);
                }
                self.changed(d, r);
                Ok(())
            }
            Act::Notice(k) => {
                let (Some(Sub::Teller(i)), Some(was)) = (self.sub, self.way_now) else { return Ok(()) };
                let Some(w) = self.tellers.as_ref().and_then(|t| t.get(i)) else { return Ok(()) };
                let mut to = was;
                let x = [&mut to.banner, &mut to.list, &mut to.sound].into_iter().nth(k).unwrap();
                *x = !*x;
                let r = who::set_way(&w.key, was, to);
                if r.is_ok() {
                    self.way_now = Some(to);
                }
                self.changed(d, r);
                Ok(())
            }
            Act::Ink(c) => {
                let r = hands::paint(c);
                if let (Ok(s), Some((now, all))) = (&r, &mut self.hands) {
                    *now = s.paths();
                    all.retain(|x| x.id != s.id);
                    all.insert(0, s.clone());
                    self.forget(Group::Ink);
                }
                self.regrip(d, r.map(|_| ()));
                Ok(())
            }
            Act::Rescue => d.ask(tr!("Reiniciar agora?"), tr!("O computador reinicia e mostra as opções do Windows antes de abrir. Salve o que estiver aberto."), vec![Reply { text: tr!("Cancelar"), tone: Tone::Accent, act: None }, Reply { text: tr!("Reiniciar"), tone: Tone::Red, act: Some(Act::RescueNow) }]),
            Act::RescueNow => {
                if let Err(e) = more::rescue() {
                    d.say(e.message());
                }
                Ok(())
            }
            Act::Point => {
                d.say(tr!("Criando. Pode levar uns minutos"));
                self.work(d, || match more::ask_boss(&["ponto".into(), "criar".into()]) {
                    Ok(()) => Got::Did(tr!("Ponto de restauração criado")),
                    Err(e) if boss::refused(&e) => Got::No,
                    Err(e) if more::unguarded(&e) => Got::Failed(tr!("a proteção do sistema está desligada").into()),
                    Err(e) => Got::Failed(e.message()),
                });
                Ok(())
            }
            Act::Return => {
                // Quem mostra os pontos, avisa o que muda e pergunta é o próprio Windows.
                let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
                if sys::REAL && !files::open(&Path::new(&root).join(r"System32\rstrui.exe")) {
                    d.say(tr!("Não consegui abrir"));
                }
                Ok(())
            }
            Act::Bring => {
                d.modal(|h| pick::open(h, &[(tr!("Pacotes de ponteiros"), "*.inf;*.cur;*.ani")]), |me, d, v: Vec<PathBuf>| {
                    let Some(p) = v.first() else { return Ok(()) };
                    match hands::bring(p).and_then(|s| hands::wear(&s).map(|_| s)) {
                        Ok(s) => {
                            if let Some((now, all)) = me.hands.as_mut().filter(|_| !sys::REAL) {
                                all.retain(|x| x.id != s.id);
                                all.insert(0, s);
                                now.fill(String::new());
                            }
                            me.regrip(d, Ok(()));
                        }
                        Err(e) if e.code() == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult() => d.say(tr!("Não achei um conjunto de ponteiros aí")),
                        Err(e) => me.regrip(d, Err(e)),
                    }
                    Ok(())
                });
                Ok(())
            }
            Act::Shed => {
                let Some(n) = self.hands.as_ref().and_then(|(n, s)| Some(s[hands::which(n, s)?].name.clone())) else { return Ok(()) };
                d.ask(tr!("Apagar o conjunto {}?", n), tr!("Para usar de novo, você vai precisar do pacote dele."), vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::ShedNow) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }])
            }
            Act::ShedNow => {
                let Some((now, all)) = &mut self.hands else { return Ok(()) };
                let Some(i) = hands::which(now, all).filter(|i| all[*i].mine) else { return Ok(()) };
                let old = all.remove(i);
                // Primeiro o ponteiro sai de cima dos arquivos, depois eles somem.
                let r = all.iter().find(|s| s.id == hands::OWN).map_or(Ok(()), hands::wear).and_then(|_| hands::drop(&old));
                *now = hands::now();
                self.regrip(d, r);
                Ok(())
            }
            Act::Vpn(t) => {
                let Some(n) = self.tunnel().cloned() else { return Ok(()) };
                match t {
                    Tunnel::Keep => self.hold = !self.hold,
                    Tunnel::Dial if self.dialing => return Ok(()),
                    Tunnel::Dial => {
                        let (user, pass, keep) = (self.written(Slot::VpnUser).trim().to_string(), self.written(Slot::VpnPass), self.hold);
                        if user.is_empty() || pass.is_empty() && !(n.kept && user == n.user) {
                            d.say(tr!("Faltam o usuário e a senha"));
                            return Ok(());
                        }
                        (self.dialing, self.at) = (true, None);
                        self.snag.clear();
                        self.work(d, move || {
                            let r = if sys::REAL { vpn::dial(&n, &user, &pass, keep) } else { std::thread::sleep(Duration::from_millis(500)); Err(Error::new(windows::Win32::Foundation::E_FAIL, "O servidor de exemplo não respondeu.")) };
                            // A senha não fica solta na memória.
                            pass.into_bytes().iter_mut().for_each(|b| unsafe { std::ptr::write_volatile(b, 0) });
                            match r {
                                Ok(()) => Got::Did(tr!("VPN conectada")),
                                Err(e) => Got::Snag(e.message()),
                            }
                        });
                    }
                    Tunnel::Leave => self.work(d, move || {
                        if sys::REAL {
                            vpn::leave(&n);
                        }
                        Got::Did(tr!("VPN desconectada"))
                    }),
                    Tunnel::Ask => return d.ask(tr!("Apagar a VPN {}?", n.name), tr!("Para usar de novo, você vai precisar do servidor, do usuário e da senha."), vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::Vpn(Tunnel::Delete)) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]),
                    Tunnel::Delete => self.work(d, move || match if sys::REAL { vpn::delete(&n) } else { Ok(()) } {
                        Ok(()) => Got::Home(tr!("VPN apagada")),
                        Err(e) => Got::Failed(e.message()),
                    }),
                }
                self.changed(d, Ok(()));
                Ok(())
            }
            Act::Search | Act::Dial(_) | Act::Slot(_) | Act::Pull(_) => Ok(()),
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        match a {
            Act::Search => {
                let to = d.gfx.shared.char_at(&self.query.string(), 13.0, 400, at.0 - self.from);
                let s = self.query.span();
                let from = if !self.selecting { to } else if self.query.caret == s.0 { s.1 } else { s.0 };
                self.query.mark(from, to);
                (self.selecting, self.typing) = (!end, true);
                d.paint();
                Ok(())
            }
            Act::Slot(q) => {
                self.begin(q);
                let x = self.body(d.size).map_or(0.0, |b| b.0.x);
                let left = self.lefts.borrow().get(&q).copied().unwrap_or(0.0);
                let Some(f) = self.drafts.get_mut(&q) else { return Ok(()) };
                let to = d.gfx.shared.char_at(&if q.secret() { f.dots() } else { f.clone() }.string(), 13.0, 400, at.0 - x - left);
                let s = f.span();
                let from = if !self.selecting { to } else if f.caret == s.0 { s.1 } else { s.0 };
                f.mark(from, to);
                self.selecting = !end;
                d.paint();
                Ok(())
            }
            Act::Pull(i) => {
                let from = self.pull.map_or(at, |p| p.1);
                self.pull = Some((i, from, at));
                if end {
                    self.pull = None;
                    let (dx, dy) = (at.0 - from.0, at.1 - from.1);
                    let Some(v) = self.body(d.size).map(|b| b.0).filter(|_| dx.hypot(dy) > 6.0) else {
                        d.paint();
                        return Ok(());
                    };
                    let k = self.table(rect(0.0, 2.0, Self::wide(v.w), 194.0)).0;
                    let all: Vec<_> = self.monitors.iter().map(|m| m.r).collect();
                    let to = (all[i].0 + (dx / k) as i32, all[i].1 + (dy / k) as i32);
                    let main = self.monitors.iter().position(|m| m.main).unwrap_or(0);
                    match show::settle(&all, i, to) {
                        Some(n) if n != all => self.lay(d, n, main),
                        _ => {}
                    }
                }
                d.paint();
                Ok(())
            }
            Act::Dial(q) => {
                let v = self.body(d.size).map(|b| b.0).unwrap_or(rect(0.0, 0.0, 1.0, 1.0));
                let r = Self::track(Self::wide(v.w));
                let (lo, hi) = sys::range(q);
                let mut x = (lo + (hi - lo) * ((at.0 - v.x - r.0) / r.1).clamp(0.0, 1.0)).round();
                if q == Dial::Double {
                    x = (x / 50.0).round() * 50.0;
                }
                let was = self.dial(q);
                self.dials.retain(|d| d.0 != q);
                self.dials.push((q, x));
                let done = match q {
                    Dial::Volume => sys::set_level(false, x),
                    Dial::Mic => sys::set_level(true, x),
                    Dial::Light(i) => {
                        if let (Some(m), true) = (self.monitors.get(i), was != x) {
                            let _ = self.lamp.send((m.handle, x));
                        }
                        Ok(())
                    }
                    // Os outros são guardados pelo Windows a cada vez: só no fim.
                    q if end => sys::slide(q, x),
                    _ => Ok(()),
                };
                if end {
                    match q {
                        Dial::Volume => self.out.level = x,
                        Dial::Mic => self.mic.level = x,
                        Dial::Light(i) => self.lights[i] = Some(x),
                        _ => {}
                    }
                    if sys::REAL {
                        self.dials.clear();
                    }
                }
                self.changed(d, done);
                Ok(())
            }
            _ => Ok(()),
        }
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => {
                let mut art = true;
                while let Ok(g) = self.news.try_recv() {
                    art &= matches!(g, Got::Art(..));
                    match g {
                        Got::Lights(v) => self.lights = v,
                        Got::Radios(r) => self.radios = r,
                        Got::Paired(p) => self.paired = Some(p),
                        Got::Apps(a) => self.apps = Some(a),
                        Got::Art(p, w, h, px) => {
                            self.art.insert(p, Bitmap::new(w, h, px));
                        }
                        Got::Wall(i) => self.wall = i.map(|i| i.bitmap()),
                        Got::Cards(c) => self.cards = c,
                        Got::Rule(i, r) if self.sub == Some(Sub::Perm(i)) => self.rule = Some(r),
                        Got::Tellers(t) => self.tellers = Some(t),
                        Got::Rows(s, r) if self.sub == Some(s) => self.rows = Some(r),
                        Got::Rule(..) | Got::Rows(..) => {}
                        Got::Tunes(t) => {
                            (self.schemes, self.scheme) = (tunes::schemes(), tunes::scheme(&t));
                            self.tunes = Some(t);
                        }
                        Got::Opts(o) => self.opts = Some(o),
                        Got::Hands(n, s) => self.hands = Some((n, s)),
                        Got::Looks(n, s) => self.looks = Some((n, s)),
                        Got::Starts(v) => {
                            self.starts.retain(|s| s.key != sys::STORE);
                            self.starts.extend(v);
                            self.starts.sort_by_key(|s| s.name.to_lowercase());
                        }
                        Got::Vpns(v) => {
                            // Mudou a lista por fora: a que estava aberta pode ser outra.
                            if self.tunnel().is_some() && v.iter().map(|v| &v.name).ne(self.vpns.iter().map(|v| &v.name)) {
                                self.leave();
                            }
                            self.vpns = v;
                        }
                        Got::Home(s) => {
                            d.say(s);
                            self.act(d, Act::Back)?;
                        }
                        Got::Snag(s) => (self.dialing, self.snag) = (false, s),
                        Got::Did(s) => {
                            d.say(s);
                            self.dialing = false;
                            self.snag.clear();
                            // O que foi escrito já está valendo.
                            self.forget(Group::Login);
                            self.drafts.clear();
                            self.opened.clear();
                            self.at = None;
                            self.load(d);
                            if self.page == Page::Apps {
                                self.list(d);
                            }
                        }
                        Got::No => d.say(tr!("Nada mudou")),
                        Got::Failed(s) => {
                            d.say(tr!("O Windows não deixou mudar: {}", s));
                            self.load(d);
                        }
                    }
                }
                // Os ícones chegam às dezenas: mostra em levas.
                if art {
                    if !std::mem::replace(&mut self.due, true) {
                        d.timer(ICONS, 60);
                    }
                    return Ok(());
                }
                self.build();
                d.paint();
                Ok(())
            }
            Ev::Timer(ICONS) => {
                d.stop(ICONS);
                self.due = false;
                d.paint();
                Ok(())
            }
            Ev::Timer(POLL) if self.active && self.dials.is_empty() => {
                if self.page == Page::Sound {
                    let level = |s: &Side| (s.all.len(), s.at, s.level as i32, s.mute);
                    let (a, b) = (sys::side(false), sys::side(true));
                    if sys::REAL && (level(&a), level(&b)) != (level(&self.out), level(&self.mic)) {
                        (self.out, self.mic) = (a, b);
                        self.build();
                        d.paint();
                    }
                } else if self.page == Page::Network && sys::REAL {
                    let n = sys::nets();
                    if n != self.nets {
                        // Entrou ou saiu uma placa: o que se escrevia era para outra posição.
                        if n.iter().map(|n| &n.id).ne(self.nets.iter().map(|n| &n.id)) {
                            (0..self.nets.len()).for_each(|i| [Group::Ip(i), Group::Dns(i)].into_iter().for_each(|g| self.forget(g)));
                        }
                        self.nets = n;
                        self.build();
                        d.paint();
                    }
                } else if self.page == Page::Time && self.sub.is_none() {
                    d.paint();
                }
                Ok(())
            }
            Ev::Timer(BACK) => self.act(d, Act::UndoMode),
            Ev::Active(on) => {
                self.active = on;
                // Pode ter mudado algo no Windows, ou desinstalado, enquanto estava fora.
                if on && self.trial.is_none() {
                    self.load(d);
                }
                Ok(())
            }
            Ev::Display if self.page == Page::Screen => {
                self.load(d);
                Ok(())
            }
            // A segunda cópia manda para cá a página que ia abrir.
            Ev::Drop => {
                let ask = win::dropped().pop();
                match ask.as_deref().and_then(|p| asked(&p.file_name()?.to_string_lossy())) {
                    Some(a) => self.act(d, a),
                    None => Ok(()),
                }
            }
            Ev::Down(..) | Ev::Away if self.typing || self.at.is_some() => {
                (self.typing, self.at) = (false, None);
                d.paint();
                Ok(())
            }
            Ev::Double(..) if self.at.is_some() => {
                if let Some(f) = self.at.and_then(|s| self.drafts.get_mut(&s)) {
                    f.mark_all();
                }
                d.paint();
                Ok(())
            }
            Ev::Double(..) => {
                self.query.mark_all();
                self.typing = true;
                d.paint();
                Ok(())
            }
            Ev::Char(c) if !c.is_control() && (!win::held(VK_CONTROL) || win::held(VK_MENU)) => {
                if let Some(f) = self.at.and_then(|s| self.drafts.get_mut(&s)) {
                    f.insert(c.encode_utf8(&mut [0; 4]));
                    self.changed(d, Ok(()));
                    return Ok(());
                }
                // Começar a digitar já procura.
                self.typing = true;
                self.query.insert(c.encode_utf8(&mut [0; 4]));
                self.typed(d)
            }
            Ev::Key(k) => {
                let (k, ctrl, shift) = (VIRTUAL_KEY(k), win::held(VK_CONTROL), win::held(VK_SHIFT));
                if let Some(s) = self.at {
                    return self.write(d, s, k, ctrl, shift);
                }
                match k {
                    VK_F if ctrl => {
                        self.typing = true;
                        self.query.mark_all();
                        d.paint();
                        Ok(())
                    }
                    VK_ESCAPE if self.typing || !self.query.is_empty() => {
                        self.typing = false;
                        self.act(d, Act::Clear)
                    }
                    VK_ESCAPE | VK_BACK if self.sub.is_some() && !self.typing => self.act(d, Act::Back),
                    VK_LEFT if self.sub.is_some() && win::held(VK_MENU) => self.act(d, Act::Back),
                    VK_RETURN if !self.query.is_empty() => {
                        let a = self.found.iter().find_map(|p| if let Piece::Line(Line { ctl: Ctl::Go(a), .. }) = p { Some(*a) } else { None });
                        a.map_or(Ok(()), |a| self.act(d, a))
                    }
                    VK_TAB if ctrl => {
                        let (i, n) = (PAGES.iter().position(|p| p.0 == self.page).unwrap_or(0), PAGES.len());
                        self.go(d, PAGES[(i + if shift { n - 1 } else { 1 }) % n].0)
                    }
                    VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT if !ctrl => {
                        let by = match k {
                            VK_UP => -58.0,
                            VK_DOWN => 58.0,
                            VK_PRIOR => -d.size.1 * 0.7,
                            _ => d.size.1 * 0.7,
                        };
                        d.scroll_to(d.unrolled() + by, d.theme.motion.sink())
                    }
                    VK_V if ctrl && self.typing => {
                        if let Some(s) = ops::text() {
                            self.query.insert(s.lines().next().unwrap_or(""));
                            return self.typed(d);
                        }
                        Ok(())
                    }
                    _ if self.typing => match self.query.key(k, ctrl, shift) {
                        Did::Nothing => Ok(()),
                        _ => self.typed(d),
                    },
                    _ => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }
}

/// A imagem cobrindo o espaço todo, sem esticar.
fn cover(p: &mut Painter, b: &Bitmap, a: Rect, radius: f32) {
    // As imagens de papel de parede já vêm perto desta proporção; o que sobra fica de fora.
    p.image(b, a, radius, 1.0);
}

impl Sets {
    /// Uma tecla enquanto se escreve no meio da página.
    fn write(&mut self, d: &mut Desk<Self>, s: Slot, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Result<()> {
        let Some(f) = self.drafts.get_mut(&s) else { return Ok(()) };
        match k {
            VK_RETURN => return self.save(d, s.group()),
            VK_ESCAPE => {
                f.wipe();
                self.drafts.remove(&s);
                self.at = None;
            }
            // Os campos que são gravados juntos ficam em roda.
            VK_TAB => {
                let all = s.group().slots();
                let i = all.iter().position(|x| *x == s).unwrap_or(0);
                self.begin(all[(i + if shift { all.len() - 1 } else { 1 }) % all.len()]);
            }
            VK_V if ctrl => f.insert(ops::text().unwrap_or_default().lines().next().unwrap_or("").trim()),
            VK_C | VK_X if ctrl && s.secret() => return Ok(()),
            VK_C | VK_X if ctrl && !f.marked().is_empty() => {
                let _ = ops::put_text(d.hwnd, &f.marked());
                if k == VK_X {
                    f.insert("");
                }
            }
            _ if f.key(k, ctrl, shift) == Did::Nothing => return Ok(()),
            _ => {}
        }
        self.changed(d, Ok(()));
        Ok(())
    }
    /// Logo abaixo do botão que abre a lista.
    fn under(&mut self, d: &Desk<Self>, w: What) -> (f32, f32) {
        let Some((v, _)) = self.body(d.size) else { return (0.0, 0.0) };
        let long = Self::wide(v.w);
        let mut y = 0.0;
        for (i, p) in self.view().iter().enumerate() {
            let h = self.tall(p, i == 0, long);
            if matches!(p, Piece::Line(Line { ctl: Ctl::Pick(_, Act::Drop(x)), .. }) if *x == w) || matches!(p, Piece::Line(Line { ctl: Ctl::Tune(_, n), .. }) if w == What::Tune(*n)) {
                return (v.x + long - 16.0 - 275.0, v.y + y + h / 2.0 + 21.0 - d.unrolled());
            }
            y += h;
        }
        d.mouse.unwrap_or_default()
    }
    fn pretend(&mut self, f: Flag, on: bool) {
        if !sys::REAL {
            self.flags.retain(|x| x.0 != f);
            self.flags.push((f, on));
        }
    }
    /// Onde começa e quanto mede o trilho dos que deslizam.
    fn track(w: f32) -> (f32, f32) {
        let long = (w * 0.34).clamp(110.0, 240.0);
        (w - 78.0 - long, long)
    }
    fn options(&self, w: What) -> (Vec<String>, Option<usize>) {
        let own = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        match w {
            What::Out | What::In => {
                let s = if w == What::In { &self.mic } else { &self.out };
                (s.all.iter().map(|d| d.1.clone()).collect(), Some(s.at))
            }
            What::Size(i) => {
                let m = &self.monitors[i];
                (m.modes.iter().take(9).map(|m| format!("{} × {}", m.0 .0, m.0 .1)).collect(), m.modes.iter().position(|x| x.0 == (m.r.2 as u32, m.r.3 as u32)))
            }
            What::Hertz(i) => {
                let m = &self.monitors[i];
                let all = self.hertz(i);
                (all.iter().map(|h| format!("{h} Hz")).collect(), all.iter().position(|h| *h == m.hz))
            }
            What::Plan => (self.plans.0.iter().map(|p| p.1.clone()).collect(), Some(self.plans.1)),
            What::Scale(i) => self.scales.get(i).and_then(Option::as_ref).map(|s| (s.all.iter().enumerate().map(|(n, p)| if n == s.best { tr!("{}% (sugerida)", p) } else { format!("{p}%") }).collect(), Some(s.at))).unwrap_or_default(),
            What::Tint(i) => {
                let t = self.tints.get(i).cloned().flatten().unwrap_or_default();
                let at = t.at.map_or(0, |i| i + 1);
                (std::iter::once(tr!("O do Windows").to_string()).chain(t.all.into_iter().map(|x| x.1)).chain([tr!("Outro arquivo…").to_string()]).collect(), Some(at))
            }
            What::Turn(i) => (own(&turns()), Some(self.monitors[i].turn as usize)),
            What::Show => (own(&shows()), self.show),
            What::Card(i) => (own(&cards()).into_iter().chain([tr!("Tirar da lista").to_string()]).collect(), Some(self.cards[i].at)),
            What::Ip(i) => (vec![tr!("Automático").into(), tr!("Fixo").into()], self.nets.get(i).map(|n| usize::from(!n.auto || self.opened.contains(&Group::Ip(i))))),
            What::Dns(i) => (own(&lookups()), self.nets.get(i).map(|n| if self.opened.contains(&Group::Dns(i)) { more::DNS.len() + 1 } else { more::dns_at(&n.own) })),
            What::Press(b, q) => (self.buttons.1.iter().map(|n| does(*n).to_string()).collect(), self.press(b, q).and_then(|n| self.buttons.1.iter().position(|x| *x == n))),
            What::Stay => (STAYS.iter().map(|n| seconds(*n)).collect(), STAYS.iter().position(|n| *n == self.fake(Fake::Stay).unwrap_or_else(sys::stay))),
            What::Form(w) => { let (all, at) = self.forms(w); (all.into_iter().map(|a| a.1).collect(), Some(at)) }
            What::Board(i) => (vec![tr!("Usar como padrão").into(), tr!("Tirar").into()], self.boards.get(i).filter(|b| b.on).map(|_| 0)),
            What::Cursor => (own(&looks()), self.cursor()),
            What::Scheme => (self.schemes.iter().map(|s| s.1.clone()).collect(), self.schemes.iter().position(|s| Some(&s.0) == self.scheme.as_ref())),
            What::Tune(i) => {
                let t = self.tunes.as_ref().and_then(|t| t.get(i)).cloned().unwrap_or_default();
                let at = if t.now.is_empty() { 0 } else if t.now.eq_ignore_ascii_case(&t.own) { 1 } else { 2 };
                (own(&[tr!("Nenhum"), tr!("O do Windows"), tr!("Outro arquivo…")]), Some(at))
            }
            What::Way => (own(&vpn::ways()), Some(self.way)),
            What::Every => (more::SWEEPS.iter().map(|n| every(*n)).collect(), more::SWEEPS.iter().position(|n| *n == self.sweep.every)),
            What::Bin => (more::AGES.iter().map(|n| age(*n)).collect(), more::AGES.iter().position(|n| *n == self.sweep.bin)),
            What::Down => (more::AGES.iter().map(|n| age(*n)).collect(), more::AGES.iter().position(|n| *n == self.sweep.down)),
            What::Swap => (more::PAGES.iter().map(|g| swap(*g)).collect(), more::PAGES.iter().position(|g| Some(*g) == self.swap.most)),
            What::Pause => {
                let none = if self.paused.is_some() { tr!("Voltar a receber") } else { tr!("Não") };
                (std::iter::once(none.to_string()).chain((1..=more::WEEKS).map(|n| if n == 1 { tr!("Por 1 semana").into() } else { tr!("Por {} semanas", n) })).collect(), self.paused.is_none().then_some(0))
            }
            What::From => ((0..24).map(oclock).collect(), Some(self.hours.0 as usize)),
            What::Till => ((1..=more::SPAN).map(|n| oclock((self.hours.0 + n) % 24)).collect(), (more::span(self.hours) as usize).checked_sub(1)),
            What::Hands => self.hands.as_ref().map(|(n, s)| (s.iter().map(|s| s.name.clone()).collect(), hands::which(n, s))).unwrap_or_default(),
            What::Hand(_) => (own(&[tr!("O do Windows"), tr!("Outro arquivo…")]), None),
            What::Opt(i, b) => self.opts.as_ref().and_then(|o| o.get(i)).map(|o| {
                let (all, now) = (power::steps(&o.kind, o.now[b as usize]), o.now[b as usize]);
                (all.iter().map(|n| power::say(&o.kind, *n)).collect(), all.iter().position(|n| *n == now))
            }).unwrap_or_default(),
            What::Idle(s, b) => (IDLES.iter().map(|n| minutes(*n)).collect(), self.idle(s, b).and_then(|n| IDLES.iter().position(|i| *i == n))),
        }
    }
    /// Troca o desenho de um ponteiro.
    fn grip(&mut self, d: &mut Desk<Self>, n: usize, f: Option<&std::path::Path>) {
        let r = hands::swap(n, f);
        if let (Ok(s), Some((now, _))) = (&r, &mut self.hands) {
            now[n] = s.clone();
        }
        self.regrip(d, r.map(|_| ()));
    }
    /// Troca um som e deixa ouvir o novo.
    fn tune(&mut self, d: &mut Desk<Self>, n: usize, path: String) {
        let Some(t) = self.tunes.as_mut().and_then(|t| t.get_mut(n)) else { return };
        let r = tunes::set(t, &path);
        if r.is_ok() {
            t.now = path;
            if !t.now.is_empty() {
                tunes::hear(&t.now);
            }
        }
        if sys::REAL {
            self.scheme = tunes::scheme(self.tunes.as_deref().unwrap_or_default());
        } else {
            self.scheme = None;
        }
        self.changed(d, r);
    }
    fn hertz(&self, i: usize) -> Vec<u32> {
        let m = &self.monitors[i];
        m.modes.iter().find(|x| x.0 == (m.r.2 as u32, m.r.3 as u32)).map(|x| x.1.iter().copied().take(9).collect()).unwrap_or_default()
    }
    fn choose(&mut self, d: &mut Desk<Self>, w: What, i: usize) -> Result<()> {
        match w {
            What::Out | What::In => {
                let mic = w == What::In;
                let s = if mic { &mut self.mic } else { &mut self.out };
                let Some(dev) = s.all.get(i) else { return Ok(()) };
                let r = sys::set_device(&dev.0);
                if r.is_ok() {
                    s.at = i;
                    if sys::REAL {
                        *s = sys::side(mic);
                    }
                }
                self.changed(d, r);
            }
            What::Size(n) | What::Hertz(n) => {
                let Some(m) = self.monitors.get(n) else { return Ok(()) };
                let now = ((m.r.2 as u32, m.r.3 as u32), m.hz);
                let to = if let What::Size(_) = w {
                    let Some(x) = m.modes.get(i) else { return Ok(()) };
                    // Fica na mesma frequência, se esse tamanho aceita.
                    (x.0, if x.1.contains(&m.hz) { m.hz } else { x.1[0] })
                } else {
                    (now.0, self.hertz(n).get(i).copied().unwrap_or(m.hz))
                };
                if to == now {
                    return Ok(());
                }
                let dev = m.dev.clone();
                let turn = m.turn;
                if !sys::set_mode(&dev, to.0, to.1, turn, false) {
                    d.say(tr!("O monitor não aceitou esse tamanho"));
                    return Ok(());
                }
                return self.doubt(d, Trial::Mode(dev, to.0, to.1, turn));
            }
            What::Turn(n) => {
                let Some(m) = self.monitors.get(n).filter(|m| m.turn as usize != i) else { return Ok(()) };
                // De deitada para de pé, a largura vira altura.
                let size = if (m.turn as usize + i) % 2 == 1 { (m.r.3 as u32, m.r.2 as u32) } else { (m.r.2 as u32, m.r.3 as u32) };
                let (dev, hz) = (m.dev.clone(), m.hz);
                if !sys::set_mode(&dev, size, hz, i as u32, false) {
                    d.say(tr!("O monitor não aceitou esse lado"));
                    return Ok(());
                }
                return self.doubt(d, Trial::Mode(dev, size, hz, i as u32));
            }
            What::Show => {
                let Some(was) = self.show.filter(|w| *w != i) else { return Ok(()) };
                if !show::set_way(i) {
                    d.say(tr!("O Windows não aceitou"));
                    return Ok(());
                }
                return self.doubt(d, Trial::Show(was));
            }
            What::Scale(n) => {
                let Some(m) = self.monitors.get(n) else { return Ok(()) };
                let r = show::set_scale(&m.dev, i);
                if let (Some(Some(s)), true) = (self.scales.get_mut(n), r.is_ok()) {
                    s.at = i;
                }
                self.changed(d, r);
            }
            What::Tint(n) => {
                let Some(t) = self.tints.get(n).cloned().flatten() else { return Ok(()) };
                if i <= t.all.len() {
                    self.tint(d, n, i.checked_sub(1).map(|i| t.all[i].0.clone()));
                    return Ok(());
                }
                d.modal(|h| pick::open(h, &[(tr!("Perfis de cor"), "*.icc;*.icm")]), move |me, d, v: Vec<PathBuf>| {
                    if let Some(p) = v.first() {
                        match tint::install(p) {
                            Ok(f) => me.tint(d, n, Some(f)),
                            Err(e) => me.changed(d, Err(e)),
                        }
                    }
                    Ok(())
                });
            }
            What::Card(n) => {
                let Some(c) = self.cards.get_mut(n) else { return Ok(()) };
                let r = if i < 3 { show::set_card(&c.app, i) } else { show::drop_card(&c.app) };
                match (i < 3, r.is_ok()) {
                    (true, true) => c.at = i,
                    (false, true) => drop(self.cards.remove(n)),
                    _ => {}
                }
                self.changed(d, r);
            }
            What::Ip(n) => {
                let Some(net) = self.nets.get(n) else { return Ok(()) };
                if i == 0 {
                    let (id, auto) = (net.index.to_string(), net.auto);
                    self.forget(Group::Ip(n));
                    if !auto {
                        self.boss(d, vec!["ip".into(), id, "auto".into()], tr!("O roteador escolhe o endereço"));
                    }
                } else if !self.opened.contains(&Group::Ip(n)) {
                    // Já vem preenchido com o endereço de agora.
                    self.opened.push(Group::Ip(n));
                }
                self.changed(d, Ok(()));
            }
            What::Dns(n) => {
                let Some(net) = self.nets.get(n) else { return Ok(()) };
                let (id, now) = (net.id.clone(), more::dns_at(&net.own));
                self.forget(Group::Dns(n));
                if i > more::DNS.len() {
                    self.opened.push(Group::Dns(n));
                    if now != i {
                        self.drafts.insert(Slot::Dns(n), Field::default());
                    }
                    self.begin(Slot::Dns(n));
                } else if i != now {
                    let (four, six) = if i == 0 { ("", "") } else { (more::DNS[i - 1].1, more::DNS[i - 1].2) };
                    self.boss(d, vec!["dns".into(), id, four.into(), six.into()], tr!("DNS trocado"));
                }
                self.changed(d, Ok(()));
            }
            What::Press(b, battery) => {
                let n = self.buttons.1[i];
                let r = more::set_press(b, battery, n);
                self.feign(Fake::Press(b, battery), n);
                self.changed(d, r);
            }
            What::Stay => {
                let r = sys::set_stay(STAYS[i]);
                self.feign(Fake::Stay, STAYS[i]);
                self.changed(d, r);
            }
            What::Form(w) => {
                let r = time::set_way(w, &self.forms(w).0[i].0);
                self.feign(Fake::Form(w), i as u32);
                self.changed(d, r);
            }
            What::Cursor => {
                let r = more::set_look(i);
                self.feign(Fake::Look, i as u32);
                self.changed(d, r);
            }
            What::Scheme => {
                let Some((id, _)) = self.schemes.get(i).cloned() else { return Ok(()) };
                let r = tunes::set_scheme(&id);
                if r.is_ok() {
                    self.scheme = Some(id);
                }
                self.changed(d, r);
                if let Some(s) = self.sub.filter(|_| sys::REAL) {
                    self.fetch(d, s);
                }
            }
            What::Tune(n) if i == 2 => d.modal(|h| pick::open(h, &[(tr!("Sons"), "*.wav")]), move |me, d, v: Vec<PathBuf>| {
                if let Some(p) = v.first() {
                    me.tune(d, n, p.to_string_lossy().into_owned());
                }
                Ok(())
            }),
            What::Tune(n) => {
                let own = self.tunes.as_ref().and_then(|t| t.get(n)).map(|t| t.own.clone()).unwrap_or_default();
                self.tune(d, n, if i == 0 { String::new() } else { own });
            }
            What::Opt(n, b) => {
                let Some(o) = self.opts.as_mut().and_then(|o| o.get_mut(n)) else { return Ok(()) };
                let Some(to) = power::steps(&o.kind, o.now[b as usize]).get(i).copied() else { return Ok(()) };
                let r = power::set(o, b, to);
                if r.is_ok() {
                    o.now[b as usize] = to;
                }
                self.changed(d, r);
            }
            What::Every | What::Bin | What::Down => {
                let mut s = self.sweep;
                match w {
                    What::Every => s.every = more::SWEEPS[i],
                    What::Bin => s.bin = more::AGES[i],
                    _ => s.down = more::AGES[i],
                }
                let r = more::set_sweep(s);
                if r.is_ok() {
                    self.sweep = s;
                }
                self.changed(d, r);
            }
            What::Swap => {
                let g = more::PAGES[i];
                if self.swap.most != Some(g) {
                    if !sys::REAL {
                        self.swap.most = Some(g);
                    }
                    self.boss(d, vec!["memoria".into(), g.to_string()], tr!("Vale depois de reiniciar"));
                    self.changed(d, Ok(()));
                }
            }
            What::Pause => {
                if i > 0 || self.paused.is_some() {
                    if !sys::REAL {
                        self.paused = (i > 0).then(|| who::now() + i as u64 * 7 * 864_000_000_000);
                    }
                    self.boss(d, vec!["pausa".into(), i.to_string()], if i > 0 { tr!("Atualizações pausadas") } else { tr!("Atualizações de volta") });
                    self.changed(d, Ok(()));
                }
            }
            What::From | What::Till => {
                let i = i as u32;
                // Mudar o começo leva o fim junto: o tamanho continua o mesmo.
                let from = if w == What::From { i } else { self.hours.0 };
                let long = if w == What::From { more::span(self.hours).clamp(1, more::SPAN) } else { i + 1 };
                let new = (from, (from + long) % 24);
                if !sys::REAL {
                    self.hours = new;
                }
                self.boss(d, vec!["horario".into(), new.0.to_string(), new.1.to_string()], tr!("Horário mudado"));
                self.changed(d, Ok(()));
            }
            What::Hands => {
                let Some(s) = self.hands.as_ref().and_then(|h| h.1.get(i)) else { return Ok(()) };
                let (r, files) = (hands::wear(s), s.paths());
                if let Some(h) = &mut self.hands {
                    h.0 = files;
                }
                self.regrip(d, r);
            }
            What::Hand(n) if i == 1 => d.modal(|h| pick::open(h, &[(tr!("Ponteiros"), "*.cur;*.ani")]), move |me, d, v: Vec<PathBuf>| {
                if let Some(p) = v.first() {
                    if !hands::good(p) {
                        d.say(tr!("Este arquivo não é um ponteiro"));
                        return Ok(());
                    }
                    me.grip(d, n, Some(p));
                }
                Ok(())
            }),
            What::Hand(n) => self.grip(d, n, None),
            What::Way => {
                self.way = i;
                self.changed(d, Ok(()));
            }
            What::Board(n) => {
                let Some(b) = self.boards.get(n) else { return Ok(()) };
                let r = time::set_board(&b.id, if i == 0 { time::Board::First } else { time::Board::Drop });
                match (sys::REAL, i) {
                    (true, _) => self.boards = time::boards(),
                    (_, 0) => self.boards.iter_mut().enumerate().for_each(|(k, b)| b.on = k == n),
                    _ => drop(self.boards.remove(n)),
                }
                self.changed(d, r);
            }
            What::Plan => {
                let Some(p) = self.plans.0.get(i) else { return Ok(()) };
                let r = sys::set_plan(&p.0);
                if r.is_ok() {
                    self.plans.1 = i;
                }
                self.changed(d, r);
            }
            What::Idle(s, b) => {
                let r = sys::set_idle(s, b, IDLES[i]);
                if !sys::REAL {
                    self.idles.retain(|x| x.0 != (s, b));
                    self.idles.push(((s, b), IDLES[i]));
                }
                self.changed(d, r);
            }
        }
        Ok(())
    }

    /// Pergunta se a tela ficou boa; sem resposta, volta sozinha.
    fn doubt(&mut self, d: &mut Desk<Self>, t: Trial) -> Result<()> {
        self.trial = Some(t);
        self.load(d);
        d.timer(BACK, 15_000);
        // Enter volta: com a tela apagada, é a tecla que alguém apertaria.
        d.ask(tr!("Ficar com a tela assim?"), tr!("Sem resposta, volta como estava em 15 segundos."), vec![Reply { text: tr!("Voltar"), tone: Tone::Accent, act: Some(Act::UndoMode) }, Reply { text: tr!("Manter"), tone: Tone::Plain, act: Some(Act::KeepMode) }])
    }

    fn row(&self, p: &mut Painter, ui: &mut Ui<Act>, i: usize, l: &Line, r: Rect) {
        let pal = ui.pal;
        let w = r.w;
        let mut x = 16.0;
        if let Some(b) = l.art.as_ref().and_then(|a| self.art.get(a)) {
            p.image_fit(b, rect(14.0, r.cy() - 13.0, 26.0, 26.0), 1.0);
            x = 54.0;
        } else if l.icon != '\0' {
            p.icon(l.icon, rect(12.0, r.y, 30.0, r.h), 16.0, pal.text);
            x = 54.0;
        }
        // Quanto o controle ocupa, à direita.
        let long = match &l.ctl {
            Ctl::None => 0.0,
            Ctl::Switch(..) => 44.0,
            Ctl::Both(..) => 72.0,
            Ctl::Pick(s, _) => (p.measure(s, 13.0, 500) + 42.0).min(w * 0.55),
            Ctl::Tune(..) => (w * 0.44).clamp(180.0, 300.0),
            Ctl::Button(s, _) => p.measure(s, 13.0, 600) + 32.0,
            Ctl::Slide(..) => Self::track(w).1 + 62.0,
            Ctl::Text(s) => (p.measure(s, 13.0, 450) + 4.0).min(w * 0.62),
            Ctl::Go(_) => 16.0,
            Ctl::Into(s, _) => (p.measure(s, 13.0, 450) + 24.0).min(w * 0.55),
            Ctl::Write(..) => (w * 0.42).clamp(150.0, 300.0),
            Ctl::Meter(_, s) => (if s.is_empty() { 160.0f32 } else { 210.0 }).min(w * 0.4),
        };
        let room = w - x - 16.0 - long - 14.0;
        let c = rect(w - 16.0 - long, r.y, long, r.h);
        // O que se pega no meio da linha fica por cima do que pega a linha toda.
        if let Ctl::Go(a) | Ctl::Into(_, a) | Ctl::Both(_, _, a) = &l.ctl {
            ui.round(r.inset(3.0, 3.0), 14.0, *a);
        }
        if l.sub.is_empty() {
            p.text(&l.name, rect(x, r.y, room, r.h), style(14.0, 500, pal.text, Align::Left));
        } else {
            p.text(&l.name, rect(x, r.y + 9.0, room, 21.0), style(14.0, 500, pal.text, Align::Left));
            p.text(&l.sub, rect(x, r.y + 30.0, room, 18.0), style(12.0, 400, pal.dim, Align::Left));
        }
        match &l.ctl {
            Ctl::None => {}
            Ctl::Switch(on, a) => ui.switch(p, c.x, r.cy() - 12.0, *on, *a),
            Ctl::Both(on, a, _) => {
                p.icon('\u{E76C}', rect(c.x, r.y, 14.0, r.h), 10.0, pal.dim);
                ui.switch(p, c.right() - 44.0, r.cy() - 12.0, *on, *a);
            }
            Ctl::Pick(s, a) => {
                let b = rect(c.x, r.cy() - 17.0, c.w, 34.0);
                p.fill(b, 10.0, pal.track);
                p.text(s, rect(b.x + 13.0, b.y, b.w - 40.0, b.h), style(13.0, 500, pal.text, Align::Left));
                p.icon('\u{E70D}', rect(b.right() - 28.0, b.y, 20.0, b.h), 9.0, pal.dim);
                ui.hit(b, *a);
            }
            Ctl::Tune(s, i) => {
                let quiet = self.tunes.as_ref().and_then(|t| t.get(*i)).is_none_or(|t| t.now.is_empty());
                if !quiet {
                    ui.icon(p, rect(c.x, r.cy() - 17.0, 34.0, 34.0), '\u{E768}', false, tr!("Ouvir"), Act::Hear(*i));
                }
                let b = rect(c.x + 42.0, r.cy() - 17.0, c.w - 42.0, 34.0);
                p.fill(b, 10.0, pal.track);
                p.text(s, rect(b.x + 13.0, b.y, b.w - 40.0, b.h), style(13.0, 500, if quiet { pal.dim } else { pal.text }, Align::Left));
                p.icon('\u{E70D}', rect(b.right() - 28.0, b.y, 20.0, b.h), 9.0, pal.dim);
                ui.hit(b, Act::Drop(What::Tune(*i)));
            }
            Ctl::Button(s, a) => ui.button(p, rect(c.x, r.cy() - 17.0, c.w, 34.0), s, Tone::Plain, *a),
            Ctl::Slide(d, v, s) => {
                let (lo, hi) = sys::range(*d);
                let t = Self::track(w);
                ui.slider(p, rect(t.0, r.cy() - 14.0, t.1, 28.0), (v - lo) / (hi - lo), Act::Dial(*d));
                p.text(s, rect(w - 70.0, r.y, 54.0, r.h), style(13.0, 500, pal.dim, Align::Right));
            }
            Ctl::Text(s) => {
                p.text(s, c, style(13.0, 450, pal.dim, Align::Right));
                ui.push_tip(rect(c.x - 8.0, r.cy() - 15.0, c.w + 16.0, 30.0), Act::Copy(i), tr!("Copiar"));
            }
            Ctl::Go(_) => p.icon('\u{E76C}', c, 10.0, pal.dim),
            Ctl::Into(s, _) => {
                p.text(s, rect(c.x, c.y, c.w - 22.0, c.h), style(13.0, 450, pal.dim, Align::Right));
                p.icon('\u{E76C}', rect(c.right() - 16.0, c.y, 16.0, c.h), 10.0, pal.dim);
            }
            Ctl::Write(q, hint) => {
                let f = self.drafts.get(q).cloned().unwrap_or_else(|| Field::new(&self.saved(*q)));
                let f = if q.secret() { f.dots() } else { f };
                let from = ui.field(p, rect(c.x, r.cy() - 17.0, c.w, 34.0), '\0', hint, &f, self.at == Some(*q), Act::Slot(*q));
                self.lefts.borrow_mut().insert(*q, from);
            }
            Ctl::Meter(v, s) => {
                let b = rect(c.x, r.cy() - 4.0, if s.is_empty() { c.w } else { c.w - 50.0 }, 8.0);
                p.fill(b, 4.0, pal.track);
                p.fill(rect(b.x, b.y, (b.w * v.clamp(0.0, 1.0)).max(8.0), b.h), 4.0, if *v > 0.9 { pal.bad } else { pal.accent });
                p.text(s, c, style(13.0, 500, pal.dim, Align::Right));
            }
        }
    }
    /// Muda onde cada tela fica, e qual é a principal.
    fn lay(&mut self, d: &mut Desk<Self>, to: Vec<(i32, i32, i32, i32)>, main: usize) {
        if !show::arrange(&self.monitors, &to, main) {
            d.say(tr!("O Windows não aceitou essa posição"));
        } else if !sys::REAL {
            for ((i, m), r) in self.monitors.iter_mut().enumerate().zip(show::anchor(&to, main)) {
                (m.r, m.main) = (r, i == main);
            }
            self.build();
            d.paint();
            return;
        }
        self.load(d);
    }
    /// As telas como estão na mesa, uma em relação à outra.
    fn screens(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect) {
        let pal = ui.pal;
        let a = rect(r.x, r.y + 2.0, r.w, r.h - 14.0);
        ui.card(p, a);
        let (k, ox, oy) = self.table(a);
        let many = self.monitors.len() > 1;
        let last = self.pull.map(|x| x.0);
        // A que está na mão fica por cima.
        for i in (0..self.monitors.len()).filter(|i| Some(*i) != last).chain(last) {
            let m = &self.monitors[i];
            let (dx, dy) = self.pull.filter(|x| x.0 == i).map_or((0.0, 0.0), |x| (x.2 .0 - x.1 .0, x.2 .1 - x.1 .1));
            let s = rect(ox + m.r.0 as f32 * k + dx, oy + m.r.1 as f32 * k + dy, m.r.2 as f32 * k, m.r.3 as f32 * k).inset(2.0, 2.0);
            p.fill(s, 8.0, if last == Some(i) { pal.raised } else if m.main { pal.accent.alpha(0.24) } else { pal.track });
            p.stroke(s, 8.0, 1.4, if m.main { pal.accent } else { pal.line });
            p.text(&(i + 1).to_string(), rect(s.x, s.cy() - 24.0, s.w, 28.0), style(22.0, 700, pal.text, Align::Center));
            p.text(&format!("{} × {}", m.r.2, m.r.3), rect(s.x + 4.0, s.cy() + 4.0, s.w - 8.0, 18.0), style(11.5, 450, pal.dim, Align::Center));
            if many {
                ui.drag(s, Act::Pull(i));
            }
        }
    }
    /// Quanto cada ponto da tela mede no desenho, e onde cai o ponto zero.
    fn table(&self, a: Rect) -> (f32, f32, f32) {
        let m = &self.monitors;
        let min = |f: fn(&Monitor) -> i32| m.iter().map(f).min().unwrap_or(0) as f32;
        let max = |f: fn(&Monitor) -> i32| m.iter().map(f).max().unwrap_or(1) as f32;
        let (x0, y0, x1, y1) = (min(|m| m.r.0), min(|m| m.r.1), max(|m| m.r.0 + m.r.2), max(|m| m.r.1 + m.r.3));
        let k = ((a.w - 60.0) / (x1 - x0)).min((a.h - 36.0) / (y1 - y0));
        (k, a.cx() - (x1 + x0) * k / 2.0, a.cy() - (y1 + y0) * k / 2.0)
    }
    fn modes(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect) {
        let pal = ui.pal;
        let dark = self.on(Flag::AppsDark);
        for (i, (name, on)) in [(tr!("Claro"), !dark), (tr!("Escuro"), dark)].into_iter().enumerate() {
            let a = rect(r.x + i as f32 * 178.0, r.y + 2.0, 166.0, 110.0);
            let (back, card, ink) = if i == 0 { (rgb(0xdfe3ea), Color::WHITE, rgb(0x2a2d34)) } else { (rgb(0x15171c), rgb(0x272a31), rgb(0xe8eaf0)) };
            p.fill(a, 14.0, back);
            p.fill(rect(a.x + 22.0, a.y + 18.0, 122.0, 74.0), 9.0, card);
            p.fill(rect(a.x + 34.0, a.y + 32.0, 46.0, 6.0), 3.0, ink.alpha(0.85));
            p.fill(rect(a.x + 34.0, a.y + 46.0, 92.0, 5.0), 2.5, ink.alpha(0.3));
            p.fill(rect(a.x + 34.0, a.y + 57.0, 74.0, 5.0), 2.5, ink.alpha(0.3));
            p.fill(rect(a.x + 34.0, a.y + 71.0, 34.0, 11.0), 5.5, pal.accent);
            p.stroke(a, 14.0, if on { 2.4 } else { 1.0 }, if on { pal.accent } else { pal.line });
            p.text(name, rect(a.x, a.bottom() + 5.0, a.w, 20.0), style(13.0, if on { 650 } else { 450 }, if on { pal.text } else { pal.dim }, Align::Center));
            ui.still(a, Act::Dark(i == 1));
        }
    }
}

fn main() {
    // A cópia aberta como administrador faz uma coisa e sai.
    let all: Vec<String> = std::env::args().skip(1).collect();
    if all.first().is_some_and(|a| a == boss::DO) {
        std::process::exit(more::serve(&all[1..]));
    }
    // Uma janela só.
    let ask = std::env::args_os().nth(1);
    if win::hand_over(Sets::ABOUT.class, ask.as_ref().map(std::path::Path::new)) {
        return;
    }
    shell::run::<Sets>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn acha_a_pagina_pelo_nome() {
        assert!(named("som") == Some(Page::Sound) && named("Aparência") == Some(Page::Look) && named("inicializacao") == Some(Page::Startup));
        assert!(named("").is_none() && named("xadrez").is_none());
        assert!(asked("câmera") == Some(Act::Open(Sub::Perm(0))) && asked("tela") == Some(Act::Page(Page::Screen)));
        assert!(named("Avisos e privacidade") == Some(Page::Toasts) && named("data") == Some(Page::Time) && named("mouse") == Some(Page::Input));
    }
    #[test]
    fn textos() {
        assert_eq!((minutes(0), minutes(1), minutes(30), minutes(60), minutes(300)), ("Nunca".into(), "1 minuto".into(), "30 minutos".into(), "1 hora".into(), "5 horas".into()));
        assert_eq!((speed(866), speed(1000), speed(2500)), ("866 Mbps".into(), "1 Gbps".into(), "2,5 Gbps".into()));
        assert_eq!((uptime(59), uptime(3660), uptime(90000)), ("0 minutos".into(), "1 hora e 1 minuto".into(), "1 dia e 1 hora".into()));
        assert!(std::ptr::eq(kept("abc"), kept("abc")));
    }
    #[test]
    fn todo_caminho_serve() {
        for l in LINKS {
            assert!(l.uri.contains(':') || l.uri.ends_with(".cpl"), "{}", l.uri);
        }
        // Toda página tem algo que a busca encontra.
        assert!(PAGES.iter().all(|p| OWN.iter().any(|o| o.1 == p.0)));
    }
}
