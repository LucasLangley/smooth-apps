#![windows_subsystem = "windows"]
//! Smooth Settings: os ajustes do Windows que mais se usam, e um caminho direto para os outros.
mod links;
mod sys;

use smooth_base::lang::t;
use smooth_base::tr;
use links::{LINKS, OWN};
use smooth_base::art::{Job, Key, Studio};
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{files, ops, pic, pick, style};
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
    Privacy,
    System,
}
const PAGES: [(Page, char, &str, &str); 10] = [
    (Page::Screen, '\u{E7F4}', "Tela", "Tamanho, frequência e brilho de cada monitor"),
    (Page::Sound, '\u{E767}', "Som", "Por onde o som sai e por onde entra"),
    (Page::Network, '\u{E774}', "Rede e Bluetooth", "Conexões, endereços e aparelhos"),
    (Page::Look, '\u{E771}', "Aparência", "Tema, papel de parede e efeitos"),
    (Page::Apps, '\u{E71D}', "Programas", "O que está instalado"),
    (Page::Startup, '\u{E7E8}', "Inicialização", "O que abre junto com o Windows"),
    (Page::Power, '\u{E945}', "Energia", "Quando a tela apaga e o computador dorme"),
    (Page::Input, '\u{E962}', "Mouse e teclado", "Velocidade, rolagem e repetição"),
    (Page::Privacy, '\u{E72E}', "Avisos e privacidade", "O que aparece e o que fica guardado"),
    (Page::System, '\u{E770}', "Sistema", "Este computador, discos e arquivos"),
];
/// A página pelo começo do nome, com ou sem acento: `som`, `aparencia`.
fn named(ask: &str) -> Option<Page> {
    let a = files::plain(ask);
    PAGES.iter().find(|p| !a.is_empty() && files::plain(p.2).starts_with(a.as_str())).map(|p| p.0)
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
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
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
    Admin,
    KeepMode,
    UndoMode,
}

enum Ctl {
    None,
    Switch(bool, Act),
    Pick(String, Act),
    Button(&'static str, Act),
    Slide(Dial, f32, String),
    /// Um texto que se copia com um clique.
    Text(String),
    Go(Act),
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
    Failed(String),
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
    /// O tamanho de tela que ainda espera confirmação.
    trial: Option<(String, (u32, u32), u32)>,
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
const IDLES: [u32; 11] = [1, 3, 5, 10, 15, 20, 30, 60, 120, 300, 0];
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
        vec![Net { name: "Ethernet".into(), what: "Placa de rede de 2,5 Gbps".into(), wifi: false, ip: "192.0.2.15".into(), gate: "192.0.2.1".into(), dns: "192.0.2.1, 198.51.100.7".into(), mbps: 1000, mac: "00-00-5E-00-53-01".into() }]
    }
    pub fn paired() -> Vec<(String, bool)> {
        vec![("Fone da sala".into(), true), ("Controle".into(), false)]
    }
    pub fn starts() -> Vec<sys::Startup> {
        sys::sample()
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
                let all: Vec<isize> = self.monitors.iter().map(|m| m.handle).collect();
                self.work(d, move || Got::Lights(all.into_iter().map(sys::light).collect()));
            }
            Page::Sound => {
                (self.out, self.mic) = (sys::side(false), sys::side(true));
                d.timer(POLL, 1000);
            }
            Page::Network => {
                self.nets = if sys::REAL { sys::nets() } else { sample::nets() };
                self.work(d, || Got::Radios(if sys::REAL { sys::radios() } else { Radios { wifi: Some(false), blue: Some(true) } }));
                self.work(d, || Got::Paired(if sys::REAL { sys::paired() } else { sample::paired() }));
                d.timer(POLL, 3000);
            }
            Page::Look => {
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
            Page::Startup => self.starts = if sys::REAL { sys::startups() } else { sample::starts() },
            Page::Power => self.plans = sys::plans(),
            Page::System => {
                self.machine = sys::machine();
                if !sys::REAL {
                    self.machine.name = "COMPUTADOR".into();
                }
                self.drives = files::drives();
            }
            Page::Input | Page::Privacy => {}
        }
        self.build();
        d.paint();
    }
    fn list(&self, d: &Desk<Self>) {
        self.work(d, || Got::Apps(if sys::REAL { sys::apps() } else { sample::apps() }));
    }
    fn go(&mut self, d: &mut Desk<Self>, p: Page) -> Result<()> {
        let same = p == self.page && self.query.is_empty();
        self.page = p;
        self.query = Field::default();
        self.typing = false;
        self.dials.clear();
        self.load(d);
        self.point(d)?;
        if same { Ok(()) } else { d.scroll_to(0.0, None) }
    }
    /// Leva a marca até a página escolhida.
    fn point(&mut self, d: &Desk<Self>) -> Result<()> {
        let Some(m) = &self.mark else { return Ok(()) };
        if !self.query.is_empty() {
            return m.hide(d.theme.motion.content_out());
        }
        let i = PAGES.iter().position(|p| p.0 == self.page).unwrap_or(0);
        m.go(self.tab(i, d.size).scale(d.k), 11.0 * d.k, d.theme.motion.follow(), d.theme.motion.content_in())
    }
    fn side(size: (f32, f32)) -> f32 {
        if size.0 < 780.0 { 46.0 } else { 214.0 }
    }
    fn tab(&self, i: usize, size: (f32, f32)) -> Rect {
        rect(PAD, BAR + 4.0 + i as f32 * 42.0, Self::side(size), 39.0)
    }

    fn links(&self, v: &mut Vec<Piece>) {
        let mine: Vec<usize> = (0..LINKS.len()).filter(|i| LINKS[*i].page == self.page).collect();
        if !mine.is_empty() {
            v.push(Piece::Head(tr!("Mais no Windows").into()));
            v.extend(mine.into_iter().map(|i| line(LINKS[i].icon, t(LINKS[i].name), "", Ctl::Go(Act::Link(i)))));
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
        match self.page {
            Page::Screen => {
                v.push(Piece::Screens);
                for (i, m) in self.monitors.iter().enumerate() {
                    let n = self.monitors.len();
                    v.push(Piece::Head(if n == 1 { m.name.clone() } else { format!("{}  {}{}", i + 1, m.name, if m.main { tr!(", principal") } else { "" }) }));
                    v.push(line('\u{E740}', tr!("Resolução"), "", Ctl::Pick(format!("{} × {}", m.r.2, m.r.3), Act::Drop(What::Size(i)))));
                    v.push(line('\u{E72C}', tr!("Frequência"), tr!("Quantas vezes por segundo a imagem se renova"), Ctl::Pick(format!("{} Hz", m.hz), Act::Drop(What::Hertz(i)))));
                    if self.lights.get(i).copied().flatten().is_some() {
                        v.push(self.slide('\u{E706}', tr!("Brilho"), tr!("Direto no monitor"), Dial::Light(i), percent));
                    }
                    v.push(line('\u{E8E9}', tr!("Escala"), "", Ctl::Text(format!("{}%", m.scale))));
                }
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
                for n in &self.nets {
                    v.push(Piece::Head(n.name.clone()));
                    v.push(line(if n.wifi { '\u{E701}' } else { '\u{E839}' }, tr!("Conectado"), n.what.clone(), if n.mbps > 0 { Ctl::Text(speed(n.mbps)) } else { Ctl::None }));
                    for (name, s) in [(tr!("Endereço IP"), &n.ip), (tr!("Roteador"), &n.gate), ("DNS", &n.dns), (tr!("Endereço físico (MAC)"), &n.mac)] {
                        if !s.is_empty() {
                            v.push(line('\0', name, "", Ctl::Text(s.clone())));
                        }
                    }
                }
                if let Some(p) = self.paired.as_ref().filter(|p| !p.is_empty()) {
                    v.push(Piece::Head(tr!("Aparelhos Bluetooth").into()));
                    v.extend(p.iter().map(|(n, on)| line('\u{E702}', n.clone(), if *on { tr!("Conectado") } else { tr!("Pareado") }, Ctl::None)));
                }
            }
            Page::Look => {
                v.push(Piece::Modes);
                v.push(self.flip('\u{E737}', tr!("Barra e Iniciar escuros"), tr!("Separado do tema dos programas"), Flag::SystemDark));
                v.push(self.flip('\u{E81E}', tr!("Transparência"), tr!("O efeito de vidro das janelas"), Flag::Glass));
                v.push(self.flip('\u{E805}', tr!("Animações"), tr!("Desligar faz tudo aparecer de uma vez"), Flag::Animations));
                v.push(Piece::Head(tr!("Papel de parede").into()));
                v.push(Piece::Wall);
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
                    let sub = if s.admin { tr!("Vale para todos os usuários").into() } else { exe.to_string_lossy().into_owned() };
                    v.push(Piece::Line(Line { icon: '\u{E71D}', art: Some(exe).filter(|e| e.exists()), name: s.name.clone(), sub, ctl: Ctl::Switch(s.on, if s.admin { Act::Admin } else { Act::Start(i) }) }));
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
                if let Some(p) = self.plans.0.get(self.plans.1) {
                    v.push(Piece::Head(tr!("Desempenho").into()));
                    v.push(line('\u{E9F5}', tr!("Plano de energia"), "", if self.plans.0.len() > 1 { Ctl::Pick(p.1.clone(), Act::Drop(What::Plan)) } else { Ctl::Text(p.1.clone()) }));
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
                v.push(Piece::Head(tr!("Teclado").into()));
                v.push(self.slide('\u{E765}', tr!("Espera para repetir"), tr!("Segurando uma tecla"), Dial::Delay, |x| [tr!("Curta"), tr!("Média"), tr!("Longa"), tr!("Maior")][(x.round() as usize).min(3)].into()));
                v.push(self.slide('\u{E8EE}', tr!("Velocidade da repetição"), "", Dial::Repeat, |x| format!("{:.0}/s", 2.5 + x * 27.5 / 31.0)));
            }
            Page::Privacy => {
                v.push(Piece::Head(tr!("Avisos").into()));
                v.push(self.flip('\u{EA8F}', tr!("Notificações"), tr!("De todos os programas"), Flag::Toasts));
                v.push(self.flip('\u{E734}', tr!("Sugestões no menu Iniciar"), tr!("Propagandas de aplicativos"), Flag::Suggestions));
                v.push(Piece::Head(tr!("O que o Windows guarda").into()));
                v.push(self.flip('\u{E77F}', tr!("Histórico do que foi copiado"), tr!("Abre com Win+V"), Flag::ClipHistory));
                v.push(self.flip('\u{E81C}', tr!("Programas mais usados"), tr!("O Iniciar lembra o que você abre"), Flag::LaunchTracking));
                v.push(self.flip('\u{E789}', tr!("Anúncios personalizados"), tr!("Um número que identifica você para os anunciantes"), Flag::AdId));
            }
            Page::System => {
                let m = &self.machine;
                v.push(Piece::Head(m.name.clone()));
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
                v.push(self.flip('\u{E74D}', tr!("Limpar sozinho"), tr!("Apaga temporários quando falta espaço"), Flag::StorageSense));
                v.push(Piece::Head(tr!("Arquivos e jogos").into()));
                v.push(self.flip('\u{E8A5}', tr!("Mostrar a extensão dos arquivos"), tr!("Como .txt e .jpg, no Explorador"), Flag::Extensions));
                v.push(self.flip('\u{E7B3}', tr!("Mostrar arquivos ocultos"), tr!("No Explorador"), Flag::Hidden));
                v.push(self.flip('\u{E7FC}', tr!("Modo de jogo"), tr!("Dá preferência ao jogo aberto"), Flag::GameMode));
            }
        }
        self.links(&mut v);
        v
    }
    /// Todas as palavras têm de aparecer, em qualquer ordem e sem ligar para acento.
    fn search(&self) -> Vec<Piece> {
        let q = files::plain(&self.query.string());
        let words: Vec<&str> = q.split_whitespace().collect();
        let has = |s: &str| {
            let s = files::plain(s);
            words.iter().all(|w| s.contains(w))
        };
        let title = |p: Page| PAGES.iter().find(|x| x.0 == p).map(|x| (x.1, t(x.2))).unwrap();
        let mut v = vec![];
        for (name, page, more) in OWN {
            let (at, name, more) = (title(*page), t(name), t(more));
            if has(&format!("{name} {more} {}", at.1)) {
                v.push(line(at.0, name, at.1, Ctl::Go(Act::Page(*page))));
            }
        }
        for (i, l) in LINKS.iter().enumerate() {
            if has(&format!("{} {} {}", t(l.name), t(l.words), title(l.page).1)) {
                v.push(line(l.icon, t(l.name), tr!("Abre a tela do Windows"), Ctl::Go(Act::Link(i))));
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
    fn typed(&mut self, d: &mut Desk<Self>) -> Result<()> {
        self.build();
        self.point(d)?;
        d.paint();
        d.scroll_to(0.0, None)
    }
    /// Pede os ícones do que está na lista.
    fn icons(&mut self) {
        let all: Vec<PathBuf> = self.view().iter().filter_map(|p| if let Piece::Line(l) = p { l.art.clone() } else { None }).filter(|p| !self.asked.contains(p)).collect();
        if !all.is_empty() {
            self.asked.extend(all.iter().cloned());
            self.studio.want(all.into_iter().map(|p| Job { key: Key::Own(p.clone(), 0), path: p, thumb: false, px: 48 }).collect());
        }
    }
}

impl Program for Sets {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothSets", name: "Configurações", folder: "Smooth Settings", icon: '\u{E713}', size: (980.0, 680.0), min: (560.0, 480.0) };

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
        let page = ask.and_then(|a| named(&a)).unwrap_or(Page::Screen);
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
        if let Some(t) = self.trial.take() {
            sys::undo_mode(&t.0);
        }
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
        self.from = ui.field(p, f, '\u{E721}', tr!("Procurar um ajuste"), &self.query, self.typing, Act::Search);
        if !self.query.is_empty() {
            ui.icon(p, rect(f.right() - 33.0, f.y + 3.0, 30.0, 30.0), '\u{E711}', false, tr!("Limpar"), Act::Clear);
        }
        let small = Self::side(size) < 60.0;
        let at = self.query.is_empty().then_some(self.page);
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
        let (name, sub) = if self.query.is_empty() { (name, sub) } else { (tr!("Resultados"), tr!("Enter abre o primeiro")) };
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
                    Some(n) => ops::sibling(n).is_some_and(|x| std::process::Command::new(x).spawn().is_ok()),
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
                d.ask(title, tr!("Vai abrir o desinstalador do próprio programa, que mostra o que fazer."), vec![Reply { text: tr!("Desinstalar"), tone: Tone::Red, act: Some(Act::RemoveNow(i)) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }])
            }
            Act::RemoveNow(i) => {
                let Some(a) = self.apps.as_ref().and_then(|a| a.get(i)) else { return Ok(()) };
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
            Act::Admin => {
                d.say(tr!("Esse vale para todos: mude em Inicialização no Windows"));
                Ok(())
            }
            Act::KeepMode => {
                d.stop(BACK);
                if let Some((dev, size, hz)) = self.trial.take() {
                    sys::set_mode(&dev, size, hz, true);
                    d.say(tr!("Tela ajustada"));
                }
                Ok(())
            }
            Act::UndoMode => {
                d.stop(BACK);
                d.unask()?;
                if let Some(t) = self.trial.take() {
                    sys::undo_mode(&t.0);
                    self.load(d);
                }
                Ok(())
            }
            Act::Search | Act::Dial(_) => Ok(()),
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
                        self.nets = n;
                        self.build();
                        d.paint();
                    }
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
                match ask.as_deref().and_then(|p| named(&p.file_name()?.to_string_lossy())) {
                    Some(p) => self.act(d, Act::Page(p)),
                    None => Ok(()),
                }
            }
            Ev::Down(..) | Ev::Away if self.typing => {
                self.typing = false;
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
                // Começar a digitar já procura.
                self.typing = true;
                self.query.insert(c.encode_utf8(&mut [0; 4]));
                self.typed(d)
            }
            Ev::Key(k) => {
                let (k, ctrl, shift) = (VIRTUAL_KEY(k), win::held(VK_CONTROL), win::held(VK_SHIFT));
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
    /// Logo abaixo do botão que abre a lista.
    fn under(&mut self, d: &Desk<Self>, w: What) -> (f32, f32) {
        let Some((v, _)) = self.body(d.size) else { return (0.0, 0.0) };
        let long = Self::wide(v.w);
        let mut y = 0.0;
        for (i, p) in self.view().iter().enumerate() {
            let h = self.tall(p, i == 0, long);
            if matches!(p, Piece::Line(Line { ctl: Ctl::Pick(_, Act::Drop(x)), .. }) if *x == w) {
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
            What::Idle(s, b) => (IDLES.iter().map(|n| minutes(*n)).collect(), self.idle(s, b).and_then(|n| IDLES.iter().position(|i| *i == n))),
        }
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
                if !sys::set_mode(&dev, to.0, to.1, false) {
                    d.say(tr!("O monitor não aceitou esse tamanho"));
                    return Ok(());
                }
                self.trial = Some((dev, to.0, to.1));
                self.load(d);
                d.timer(BACK, 15_000);
                // Enter volta: com a tela apagada, é a tecla que alguém apertaria.
                return d.ask(tr!("Ficar com a tela assim?"), tr!("Sem resposta, volta como estava em 15 segundos."), vec![Reply { text: tr!("Voltar"), tone: Tone::Accent, act: Some(Act::UndoMode) }, Reply { text: tr!("Manter"), tone: Tone::Plain, act: Some(Act::KeepMode) }]);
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
            Ctl::Pick(s, _) => (p.measure(s, 13.0, 500) + 42.0).min(w * 0.55),
            Ctl::Button(s, _) => p.measure(s, 13.0, 600) + 32.0,
            Ctl::Slide(..) => Self::track(w).1 + 62.0,
            Ctl::Text(s) => (p.measure(s, 13.0, 450) + 4.0).min(w * 0.62),
            Ctl::Go(_) => 16.0,
            Ctl::Meter(_, s) => (if s.is_empty() { 160.0f32 } else { 210.0 }).min(w * 0.4),
        };
        let room = w - x - 16.0 - long - 14.0;
        let c = rect(w - 16.0 - long, r.y, long, r.h);
        // O que se pega no meio da linha fica por cima do que pega a linha toda.
        if let Ctl::Go(a) = &l.ctl {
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
            Ctl::Pick(s, a) => {
                let b = rect(c.x, r.cy() - 17.0, c.w, 34.0);
                p.fill(b, 10.0, pal.track);
                p.text(s, rect(b.x + 13.0, b.y, b.w - 40.0, b.h), style(13.0, 500, pal.text, Align::Left));
                p.icon('\u{E70D}', rect(b.right() - 28.0, b.y, 20.0, b.h), 9.0, pal.dim);
                ui.hit(b, *a);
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
            Ctl::Meter(v, s) => {
                let b = rect(c.x, r.cy() - 4.0, if s.is_empty() { c.w } else { c.w - 50.0 }, 8.0);
                p.fill(b, 4.0, pal.track);
                p.fill(rect(b.x, b.y, (b.w * v.clamp(0.0, 1.0)).max(8.0), b.h), 4.0, if *v > 0.9 { pal.bad } else { pal.accent });
                p.text(s, c, style(13.0, 500, pal.dim, Align::Right));
            }
        }
    }
    /// As telas como estão na mesa, uma em relação à outra.
    fn screens(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect) {
        let pal = ui.pal;
        let a = rect(r.x, r.y + 2.0, r.w, r.h - 14.0);
        ui.card(p, a);
        let m = &self.monitors;
        let min = |f: fn(&Monitor) -> i32| m.iter().map(f).min().unwrap_or(0) as f32;
        let max = |f: fn(&Monitor) -> i32| m.iter().map(f).max().unwrap_or(1) as f32;
        let (x0, y0, x1, y1) = (min(|m| m.r.0), min(|m| m.r.1), max(|m| m.r.0 + m.r.2), max(|m| m.r.1 + m.r.3));
        let k = ((a.w - 60.0) / (x1 - x0)).min((a.h - 36.0) / (y1 - y0));
        let (ox, oy) = (a.cx() - (x1 - x0) * k / 2.0, a.cy() - (y1 - y0) * k / 2.0);
        for (i, m) in m.iter().enumerate() {
            let s = rect(ox + (m.r.0 as f32 - x0) * k, oy + (m.r.1 as f32 - y0) * k, m.r.2 as f32 * k, m.r.3 as f32 * k).inset(2.0, 2.0);
            p.fill(s, 8.0, if m.main { pal.accent.alpha(0.24) } else { pal.track });
            p.stroke(s, 8.0, 1.4, if m.main { pal.accent } else { pal.line });
            p.text(&(i + 1).to_string(), rect(s.x, s.cy() - 24.0, s.w, 28.0), style(22.0, 700, pal.text, Align::Center));
            p.text(&format!("{} × {}", m.r.2, m.r.3), rect(s.x + 4.0, s.cy() + 4.0, s.w - 8.0, 18.0), style(11.5, 450, pal.dim, Align::Center));
        }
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
