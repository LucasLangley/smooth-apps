//! Guarda cópias das pastas da pessoa em outro disco, com as versões de antes.
#![windows_subsystem = "windows"]
#[cfg(debug_assertions)]
mod demo;
mod names;
mod place;
mod round;
mod set;
mod shelf;
#[cfg(test)]
mod tests;
mod view;
mod walk;

use names::{ago, key, now, when, DAY};
use round::{Ask, Ctl, End, Found, Held, Mark, Outcome, Room, Round, World};
use set::{Auto, Folder, Set, KEEP, SKIP};
use shelf::{Clash, Report, Row, Shelf, Take};
use smooth_base::field::{Did, Field};
use smooth_base::files::{self, Drive, Place};
use smooth_base::menu::{Item, Row as Line};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{boot, lang, ops, pick, tr};
use smooth_compose::Painter;
use smooth_shapes::{rect, Rect};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::PostQuitMessage;

const TICK: usize = MINE;
const PULSE: usize = MINE + 1;
const FIND: usize = 0;
const SKIPS: usize = 1;
/// Quantas linhas de uma cópia se mostram; o texto em `Rodadas` tem todas.
const LINES: usize = 5000;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Tab(View),
    Go,
    Halt,
    Add,
    Suggest(usize),
    Other,
    Folder(usize),
    Open(usize),
    Leave(usize),
    LeaveNow(usize),
    Dest,
    Disk(usize),
    Elsewhere,
    ShowDest,
    Use,
    Adopt,
    Round(usize),
    Missed,
    Back,
    Held,
    Allow,
    // Restaurar
    Older,
    Newer,
    Dates,
    Date(usize),
    Crumb(usize),
    Line(usize),
    Version(usize),
    Peek,
    Put,
    PutIn,
    PutNow(Clash),
    // Ajustes
    Auto(Auto),
    Keep(usize),
    Check,
    Boot,
    BootOn,
    SkipAdd,
    SkipOut(usize),
    SkipReset,
    Field(usize),
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum View {
    Home,
    /// O que uma rodada fez.
    Round,
    Restore,
    Set,
}
/// O que a lista de Restaurar mostra.
#[derive(Clone, Copy, PartialEq)]
enum List {
    Folder,
    Dates,
    Found,
}
enum Verdict {
    Bad(String),
    /// Pode usar; `true`: é o mesmo disco das pastas.
    Good(bool),
    /// Já há ali uma cópia deste programa, com o nome desta pasta.
    Adopt(Mark, String),
}
enum Msg {
    Ended(Box<Outcome>),
    Seen { dest: Option<PathBuf>, room: Option<Room>, rounds: Vec<Round>, titles: HashMap<PathBuf, String> },
    Lists(Vec<Drive>, Vec<Place>),
    Sized(PathBuf, u64, u64),
    Dest(PathBuf, Verdict),
    Shelf(std::result::Result<Shelf, String>),
    Lines(String, Vec<round::Line>),
    Clash(Vec<Take>, usize),
    Restored(Report),
    Peek(Option<PathBuf>),
}
/// Um trabalho em outra thread que dá para parar.
struct Work<T> {
    ctl: Arc<T>,
    hand: JoinHandle<()>,
}
#[derive(Default)]
struct Back {
    stop: AtomicBool,
    at: AtomicUsize,
    all: AtomicUsize,
}
/// Por onde o Tab passa: na ordem em que se desenha, e se está na parte que rola.
#[derive(Default)]
struct Stops {
    at: Option<Act>,
    all: Vec<(Act, Rect, bool)>,
}
struct App {
    dir: PathBuf,
    set: Set,
    world: Arc<dyn World>,
    view: View,
    /// Está à vista, ou ligado; `None` antes da primeira olhada.
    here: Option<bool>,
    room: Option<Room>,
    rounds: Vec<Round>,
    titles: HashMap<PathBuf, String>,
    looking: bool,
    drives: Vec<Drive>,
    places: Vec<Place>,
    run: Option<Work<Ctl>>,
    began: Instant,
    /// A rodada em curso não foi pedida: seus problemas não abrem perguntas.
    alone: bool,
    /// Por que a última tentativa nem começou.
    trouble: Option<End>,
    held: Vec<Held>,
    shut: Vec<(PathBuf, String)>,
    allow: Vec<PathBuf>,
    pend: Option<(PathBuf, Verdict)>,
    // Uma rodada aberta
    log: Option<(String, Option<Vec<round::Line>>)>,
    // Restaurar
    shelf: Option<Shelf>,
    wrong: Option<String>,
    reading: bool,
    list: List,
    at: usize,
    dir_at: PathBuf,
    rows: Vec<Row>,
    sel: Option<usize>,
    ver: usize,
    takes: Vec<Take>,
    back: Option<Work<Back>>,
    // Campos
    fields: [Field; 2],
    left: [f32; 2],
    focus: usize,
    held_down: bool,
    stops: Stops,
    room_of: Option<Rect>,
    tray: bool,
    /// Fecharam a janela no meio de uma cópia pedida à mão: ao terminar, sai.
    leave: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    #[cfg(debug_assertions)]
    demo: demo::Demo,
}
#[cfg(not(debug_assertions))]
struct Real;
#[cfg(not(debug_assertions))]
impl World for Real {}

/// Textos de menu duram para sempre: são poucos, e cada um se guarda uma vez.
fn forever(s: String) -> &'static str {
    thread_local!(static ALL: std::cell::RefCell<HashSet<&'static str>> = Default::default());
    ALL.with_borrow_mut(|a| match a.get(s.as_str()) {
        Some(s) => s,
        None => {
            let s: &'static str = Box::leak(s.into_boxed_str());
            a.insert(s);
            s
        }
    })
}
fn item(icon: char, text: &'static str, red: bool, act: Act) -> Line<Act> {
    Line::Item(Item { icon, text, keys: "", on: true, red, act })
}
fn reply(text: &'static str, tone: Tone, act: Option<Act>) -> Reply<Act> {
    Reply { text, tone, act }
}
/// "1 arquivo", "1.240 arquivos".
fn many(n: u64) -> String {
    if n == 1 { tr!("1 arquivo").into() } else { tr!("{} arquivos", count(n)) }
}
fn count(n: u64) -> String {
    let s = n.to_string();
    let dot = if lang::english() { "," } else { "." };
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o += dot;
        }
        o.push(c);
    }
    o
}
/// O que falta, dito sem falsa precisão.
fn left(secs: f64) -> String {
    match secs {
        s if s < 60.0 => tr!("falta menos de 1 min").into(),
        s if s < 90.0 => tr!("falta 1 min").into(),
        s if s < 5400.0 => tr!("faltam {} min", (s / 60.0).round()),
        s => tr!("faltam {} h", format!("{:.1}", s / 3600.0).trim_end_matches(".0").replace('.', lang::comma())),
    }
}
/// Quanto já foi, de 0 a 1. Cada arquivo pesa um pouco além do tamanho: mil pequenos demoram mais que um grande.
fn done(p: &round::Prog) -> f64 {
    const EACH: f64 = 200_000.0;
    let of = |f: u64, b: u64| f as f64 * EACH + b as f64;
    of(p.files.0, p.bytes.0) / of(p.files.1, p.bytes.1).max(1.0)
}
/// Tipos que fariam algo em vez de só mostrar.
fn runs(p: &Path) -> bool {
    let e = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    ["exe", "com", "bat", "cmd", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "msi", "msp", "msix", "appx", "lnk", "url", "scr", "pif", "reg", "cpl", "jar", "py", "pyw", "sh", "inf", "msc", "scf", "application", "appref-ms", "library-ms", "settingcontent-ms", "iso", "img", "vhd", "vhdx"].contains(&&*e)
}
fn spare() -> PathBuf {
    std::env::temp_dir().join(if cfg!(debug_assertions) { "Smooth Backup Teste" } else { "Smooth Backup" })
}
/// Uma cópia para olhar: a que está guardada nunca é aberta por outro programa, que poderia mudá-la.
fn peek(from: &Path, stamp: &str) -> Option<PathBuf> {
    let d = spare().join(stamp);
    std::fs::create_dir_all(&d).ok()?;
    let to = d.join(from.file_name()?);
    let _ = round::unmake(&to);
    round::copy(&names::long(from), &names::long(&to), false, &mut round::Block::new(), &|| Ok(()), &mut |_| {}).ok()??;
    let mut a = std::fs::metadata(&to).ok()?.permissions();
    a.set_readonly(true);
    let _ = std::fs::set_permissions(&to, a);
    Some(to)
}
/// As prévias de antes, só as que têm o formato das nossas.
fn sweep() {
    for d in std::fs::read_dir(spare()).into_iter().flatten().flatten() {
        if names::read_stamp(&d.file_name().to_string_lossy()).is_some() && d.file_type().is_ok_and(|t| t.is_dir()) {
            for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten().filter(|f| f.file_type().is_ok_and(|t| t.is_file())) {
                let _ = round::unmake(&f.path());
            }
            let _ = std::fs::remove_dir(d.path());
        }
    }
}
/// O que dizer de um destino antes de aceitá-lo. Pode demorar: roda fora da janela.
fn judge(dest: &Path, set: &Set, begun: bool) -> Verdict {
    if !dest.is_dir() {
        return Verdict::Bad(tr!("Não deu para abrir este lugar").into());
    }
    for f in &set.folders {
        if names::inside(dest, &f.path) {
            return Verdict::Bad(tr!("Este lugar fica dentro de uma das pastas guardadas. A cópia copiaria a si mesma.").into());
        }
        if names::inside(&f.path, dest) {
            return Verdict::Bad(tr!("Uma das pastas guardadas fica dentro deste lugar. Escolha outro disco ou outra pasta.").into());
        }
    }
    let same = set.folders.iter().any(|f| place::together(&f.path, dest));
    match round::look(&place::root(dest, &set.house)) {
        Err(e) => Verdict::Bad(round::reason(&e)),
        Ok(Found::Alien) => Verdict::Bad(tr!("Já existe ali uma pasta Smooth Backup que não foi feita por este programa.").into()),
        Ok(Found::Ours(m)) if m.id == set.id => Verdict::Good(same),
        Ok(Found::Ours(m)) => Verdict::Adopt(m, set.house.clone()),
        Ok(Found::Nothing) => {
            // De outro computador, ou deste antes de trocar de nome: serve para trazer tudo de volta.
            let other = std::fs::read_dir(dest.join(place::HOUSE)).into_iter().flatten().flatten().filter_map(|e| Some((Mark::read(&names::long(&e.path()))?, e.file_name().to_string_lossy().into_owned()))).next();
            match other {
                Some((m, n)) if !begun => Verdict::Adopt(m, n),
                _ => Verdict::Good(same),
            }
        }
    }
}

impl App {
    fn file(&self) -> PathBuf {
        self.dir.join("copia.txt")
    }
    fn save(&self, d: &mut Desk<Self>) {
        if !self.set.save(&self.file()) {
            d.say(tr!("Não deu para gravar os ajustes"));
        }
    }
    fn root(&self) -> Option<PathBuf> {
        Some(place::root(self.set.dest.as_ref()?, &self.set.house))
    }
    fn send(&self, d: &Desk<Self>, f: impl FnOnce() -> Msg + Send + 'static) -> JoinHandle<()> {
        let (tx, bell) = (self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            let m = f();
            let _ = tx.send(m);
            bell();
        })
    }
    /// Como se chama uma pasta na tela, e onde fica.
    fn title(&self, p: &Path) -> String {
        self.titles.get(p).cloned().unwrap_or_else(|| p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned()))
    }
    fn shown(&self, p: &Path) -> String {
        #[cfg(debug_assertions)]
        return demo::mask(&self.demo.base, p);
        #[cfg(not(debug_assertions))]
        return p.display().to_string();
    }
    /// Procura o destino e lê o histórico. Uma olhada por vez: uma rede parada não junta threads.
    fn look(&mut self, d: &Desk<Self>) {
        if std::mem::replace(&mut self.looking, true) {
            return;
        }
        let (set, world) = (self.set.clone(), self.world.clone());
        self.send(d, move || {
            let dest = set.dest.as_ref().and_then(|p| if set.begun { place::locate(p, &set.house, &set.id) } else { p.is_dir().then(|| p.clone()) });
            let room = dest.as_ref().and_then(|p| world.room(p));
            let rounds = dest.as_ref().filter(|_| set.begun).map(|p| round::rounds(&place::root(p, &set.house))).unwrap_or_default();
            let titles = set.folders.iter().filter_map(|f| Some((f.path.clone(), files::alias(&f.path)?))).collect();
            Msg::Seen { dest, room, rounds, titles }
        });
    }
    fn lists(&self, d: &Desk<Self>) {
        #[cfg(debug_assertions)]
        {
            let _ = d;
            let home = self.demo.base.join("casa");
            let p = [("Documentos", '\u{E8A5}'), ("Imagens", '\u{E8B9}'), ("Área de trabalho", '\u{E7F4}')].map(|(n, icon)| Place { name: lang::t(n).into(), path: home.join(n), icon });
            let mut disks = place::drives();
            disks.push(Drive { name: format!("{} (E:)", tr!("Disco externo")), path: self.demo.base.join("externo"), icon: '\u{E88E}', room: Some((412 << 30, 931 << 30)) });
            let _ = self.tx.send(Msg::Lists(disks, p.into()));
        }
        #[cfg(not(debug_assertions))]
        self.send(d, || Msg::Lists(place::drives(), files::places().into_iter().filter(|p| ['\u{E8A5}', '\u{E8B9}', '\u{E7F4}'].contains(&p.icon)).collect()));
    }
    fn measure(&self, d: &Desk<Self>, p: PathBuf) {
        let skip = self.set.skip.clone();
        self.send(d, move || {
            let t = walk::walk(&names::long(&p), &skip, &AtomicBool::new(false)).unwrap_or_default();
            Msg::Sized(p, t.files.len() as u64, t.bytes)
        });
    }

    fn start(&mut self, d: &mut Desk<Self>, alone: bool) {
        if self.run.is_some() || self.back.is_some() || !self.set.ready() {
            return;
        }
        let (set, world, allow) = (self.set.clone(), self.world.clone(), std::mem::take(&mut self.allow));
        let ctl = Arc::new(Ctl::default());
        let c = ctl.clone();
        let hand = self.send(d, move || {
            let folders: Vec<PathBuf> = set.folders.iter().map(|f| f.path.clone()).collect();
            // O disco pode ter voltado com outra letra.
            let dest = set.dest.clone().unwrap_or_default();
            let dest = if set.begun { place::locate(&dest, &set.house, &set.id).unwrap_or(dest) } else { dest };
            let root = place::root(&dest, &set.house);
            let a = Ask { root: &root, id: &set.id, fresh: !set.begun && dest.is_dir(), folders: &folders, skip: &set.skip, keep: set.keep, check: set.check, allow: &allow, now: now(), calm: alone };
            Msg::Ended(Box::new(round::run(&*world, &a, &c)))
        });
        self.run = Some(Work { ctl, hand });
        (self.began, self.alone) = (Instant::now(), alone);
        self.set.tried = now();
        self.save(d);
        // O que se estava vendo pode mudar de lugar no meio.
        (self.shelf, self.wrong) = (None, None);
        self.rows.clear();
        d.timer(PULSE, 200);
        d.paint();
    }
    fn ended(&mut self, d: &mut Desk<Self>, o: Outcome) {
        d.stop(PULSE);
        self.run = None;
        if o.stamp.is_some() || o.end == End::Done {
            self.set.begun = true;
        }
        for (p, n, b) in &o.sizes {
            if let Some(f) = self.set.folders.iter_mut().find(|f| f.path == *p) {
                f.size = Some((*n, *b));
                // Uma pasta posta na lista no meio da cópia não está em `sizes`: continua por copiar.
                f.safe |= o.end == End::Done && !o.held.iter().any(|h| h.path == *p) && !o.shut.iter().any(|h| h.0 == *p);
            }
        }
        // Com uma pasta de fora, não está tudo guardado: a data de "tudo" fica a de antes.
        if o.end == End::Done && o.held.is_empty() && o.shut.is_empty() {
            self.set.last = now();
        }
        self.trouble = (!matches!(o.end, End::Done | End::Stopped)).then_some(o.end);
        (self.held, self.shut) = (o.held, o.shut);
        self.save(d);
        self.look(d);
        if self.view == View::Restore {
            self.shelve(d);
        }
        let hidden = !win::seen(d.hwnd);
        if hidden && self.tray && (self.trouble.is_some() || !self.held.is_empty() || !self.shut.is_empty()) {
            let s = self.status(d);
            win::note(d.hwnd, &s.title, &s.sub);
        } else if !self.held.is_empty() && !self.alone {
            self.ask_held(d);
        }
        if self.leave {
            win::tray(d.hwnd, None);
            unsafe { PostQuitMessage(0) };
        }
    }
    fn ask_held(&mut self, d: &mut Desk<Self>) {
        let Some(h) = self.held.first() else { return };
        let body = tr!("Dos {} guardados de {}, {} não estão mais lá.\n\nSe você apagou ou mudou tudo de lugar, pode continuar: eles vão para as versões, e ainda dá para restaurar. Se não foi você, veja antes se a pasta está certa.", many(h.total), self.title(&h.path), count(h.gone));
        let _ = d.ask(tr!("Mais da metade sumiu"), body, vec![reply(tr!("Não mexer"), Tone::Accent, None), reply(tr!("Continuar assim mesmo"), Tone::Plain, Some(Act::Allow))]);
    }

    fn add(&mut self, d: &mut Desk<Self>, p: PathBuf) {
        if !p.is_dir() {
            return d.say(tr!("Escolha uma pasta"));
        }
        if let Some(f) = self.set.folders.iter().find(|f| names::inside(&p, &f.path)) {
            return d.say(if key(&f.path) == key(&p) { tr!("Esta pasta já está na lista").into() } else { tr!("Já é guardada junto com {}", self.title(&f.path)) });
        }
        if let Some(f) = self.set.folders.iter().find(|f| names::inside(&f.path, &p)) {
            return d.say(tr!("Tire {} da lista antes: ela fica dentro desta", self.title(&f.path)));
        }
        if self.set.dest.as_ref().is_some_and(|t| names::inside(&p, t) || names::inside(t, &p)) {
            return d.say(tr!("O destino da cópia fica dentro desta pasta, ou ela dentro dele"));
        }
        let same = self.set.dest.as_ref().is_some_and(|t| place::together(&p, t));
        self.set.folders.push(Folder::new(p.clone()));
        self.save(d);
        self.measure(d, p);
        self.look(d);
        if same {
            d.say(tr!("Atenção: esta pasta está no mesmo disco da cópia"));
        }
    }
    fn aim(&mut self, d: &mut Desk<Self>, p: PathBuf) {
        let (set, p) = (self.set.clone(), place::base(&p));
        d.say(tr!("Olhando o destino…"));
        self.send(d, move || {
            let v = judge(&p, &set, set.begun);
            Msg::Dest(p, v)
        });
    }
    fn judged(&mut self, d: &mut Desk<Self>, p: PathBuf, v: Verdict) -> Result<()> {
        d.hush();
        let ask = match &v {
            Verdict::Bad(s) => return d.ask(tr!("Este destino não serve"), s.clone(), vec![reply(tr!("Escolher outro"), Tone::Accent, Some(Act::Dest)), reply(tr!("Cancelar"), Tone::Plain, None)]),
            Verdict::Good(false) => None,
            Verdict::Good(true) => Some((tr!("É o mesmo disco das suas pastas").to_string(), tr!("Se este disco falhar, a cópia vai junto. Ela só protege contra apagar ou mudar um arquivo sem querer.").to_string(), vec![reply(tr!("Escolher outro"), Tone::Accent, Some(Act::Dest)), reply(tr!("Usar assim mesmo"), Tone::Plain, Some(Act::Use))])),
            Verdict::Adopt(_, name) => Some((tr!("Já há uma cópia neste lugar").into(), tr!("Ela foi feita pelo Smooth Backup, com o nome {}. Dá para continuar nela, com as versões que já tem, e restaurar o que ela guarda.", name), {
                let mut v = vec![reply(tr!("Continuar nela"), Tone::Accent, Some(Act::Adopt))];
                // Com o mesmo nome não cabem duas.
                if *name != self.set.house {
                    v.push(reply(tr!("Começar outra"), Tone::Plain, Some(Act::Use)));
                }
                v.push(reply(tr!("Cancelar"), Tone::Plain, None));
                v
            })),
        };
        self.pend = Some((p, v));
        match ask {
            Some((t, b, r)) => d.ask(t, b, r),
            None => self.act(d, Act::Use),
        }
    }
    fn settle(&mut self, d: &mut Desk<Self>, p: PathBuf) {
        self.set.dest = Some(p);
        (self.here, self.room, self.trouble, self.shelf) = (None, None, None, None);
        self.rounds.clear();
        self.save(d);
        self.look(d);
    }

    /// Lê o que há guardado, para navegar.
    fn shelve(&mut self, d: &mut Desk<Self>) {
        if self.reading || self.run.is_some() || !self.set.begun {
            return;
        }
        let Some(root) = self.root().filter(|_| self.here != Some(false)) else { return };
        (self.reading, self.wrong) = (true, None);
        self.send(d, move || Msg::Shelf(Shelf::read(&root, &AtomicBool::new(false)).map_err(|e| round::reason(&e))));
        d.paint();
    }
    /// Refaz a lista à vista.
    fn fill(&mut self) {
        let Some(s) = &self.shelf else {
            self.rows.clear();
            return;
        };
        self.rows = match self.list {
            List::Folder => s.list(&self.dir_at, self.at),
            List::Found => s.find(&self.fields[FIND].string(), 300),
            List::Dates => vec![],
        };
        self.sel = self.sel.filter(|i| *i < self.rows.len());
    }
    fn enter(&mut self, d: &mut Desk<Self>, p: PathBuf) {
        (self.dir_at, self.list, self.sel) = (p, List::Folder, None);
        self.fields[FIND] = Field::default();
        self.fill();
        d.jump(0.0);
    }
    /// As datas que se pode escolher: as que mudaram algo, e a última. Da mais nova para a mais velha.
    fn dates(&self) -> Vec<usize> {
        let Some(s) = &self.shelf else { return vec![] };
        let n = s.rounds.len();
        (s.first..n).rev().filter(|i| i + 1 == n || s.rounds[*i].sum.as_ref().is_none_or(|x| x.new + x.changed + x.gone > 0)).collect()
    }
    fn pick(&mut self, d: &mut Desk<Self>, i: Option<usize>) {
        self.sel = i;
        self.ver = 0;
        if let (Some(Row::File { key, copy }), Some(s)) = (i.and_then(|i| self.rows.get(i)), &self.shelf) {
            self.ver = s.files[key].all().iter().position(|c| c == copy).unwrap_or(0);
        }
        if let (Some(i), Some(v)) = (i, self.room_of) {
            let (y, now) = (i as f32 * view::ROW, d.unrolled());
            if y < now || y + view::ROW > now + v.h {
                let _ = d.scroll_to(if y < now { y } else { y + view::ROW - v.h }, None);
            }
        }
        d.paint();
    }
    /// O que os botões de restaurar levam: o arquivo escolhido, na versão escolhida, ou a pasta.
    fn chosen(&self, into: Option<&Path>) -> Vec<Take> {
        let Some(s) = &self.shelf else { return vec![] };
        match self.sel.and_then(|i| self.rows.get(i)) {
            Some(Row::File { key, .. }) => {
                let e = &s.files[key];
                let all = e.all();
                let Some(c) = all.get(self.ver) else { return vec![] };
                let to = match into {
                    Some(p) => Some(p.join(e.name())),
                    None => s.home(&e.rel),
                };
                to.map(|to| Take { from: s.path(e, c), to }).into_iter().collect()
            }
            Some(Row::Dir { rel, .. }) => s.takes(rel, self.at, into),
            None if self.list == List::Folder => s.takes(&self.dir_at, self.at, into),
            None => vec![],
        }
    }
    fn weigh(&mut self, d: &mut Desk<Self>, v: Vec<Take>) {
        if v.is_empty() {
            return d.say(tr!("Escolha um arquivo ou uma pasta"));
        }
        if self.run.is_some() || self.back.is_some() {
            return d.say(tr!("Espere terminar o que está em andamento"));
        }
        d.say(tr!("Olhando o que já está lá…"));
        self.send(d, move || {
            let n = shelf::clashes(&v);
            Msg::Clash(v, n)
        });
    }
    fn weighed(&mut self, d: &mut Desk<Self>, v: Vec<Take>, n: usize) -> Result<()> {
        d.hush();
        let where_to = v[0].to.parent().map(|p| self.shown(p)).unwrap_or_default();
        let (one, all) = (v.len() == 1, v.len() as u64);
        let name = v[0].to.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.takes = v;
        if n == 0 && one {
            return self.act(d, Act::PutNow(Clash::Rename));
        }
        if n == 0 {
            return d.ask(tr!("Restaurar {}?", many(all)), tr!("Nenhum arquivo de agora vai ser trocado: os que faltam voltam, e os iguais ficam como estão."), vec![reply(tr!("Restaurar"), Tone::Accent, Some(Act::PutNow(Clash::Rename))), reply(tr!("Cancelar"), Tone::Plain, None)]);
        }
        let (title, body) = if one {
            (tr!("Já há outro {}", name), tr!("O arquivo que está em {} é diferente do guardado. O que fazer com ele?", where_to))
        } else {
            (tr!("Restaurar {}?", many(all)), if n == 1 { tr!("1 deles já existe e está diferente do guardado. O que fazer com o que está lá?").into() } else { tr!("{} deles já existem e estão diferentes dos guardados. O que fazer com os que estão lá?", count(n as u64)) })
        };
        let body = format!("{body}\n\n{}", tr!("Guardar os dois põe “antes de restaurar” no nome do que está lá."));
        d.ask(title, body, vec![reply(tr!("Guardar os dois"), Tone::Accent, Some(Act::PutNow(Clash::Rename))), reply(tr!("Pôr na Lixeira"), Tone::Plain, Some(Act::PutNow(Clash::Bin))), reply(tr!("Cancelar"), Tone::Plain, None)])
    }
    fn restore(&mut self, d: &mut Desk<Self>, how: Clash) {
        // Uma cópia automática pode ter começado com a pergunta aberta.
        if self.run.is_some() {
            return d.say(tr!("Espere terminar o que está em andamento"));
        }
        let v = std::mem::take(&mut self.takes);
        if v.is_empty() || self.back.is_some() {
            return;
        }
        let ctl = Arc::new(Back::default());
        ctl.all.store(v.len(), Ordering::Relaxed);
        let (c, hwnd) = (ctl.clone(), d.hwnd.0 as isize);
        #[cfg(debug_assertions)]
        let bin = {
            let to = self.demo.base.join("lixeira");
            let _ = (std::fs::create_dir_all(&to), hwnd);
            move |p: &Path| std::fs::rename(p, to.join(p.file_name().unwrap_or_default())).is_ok()
        };
        #[cfg(not(debug_assertions))]
        let bin = move |p: &Path| ops::run(&ops::Op::Recycle(vec![names::short(p)]), hwnd, false).unwrap_or(false);
        let hand = self.send(d, move || {
            // A Lixeira do Windows só funciona numa thread com COM.
            let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
            let r = shelf::restore(&v, how, &bin, &c.stop, &|i| c.at.store(i, Ordering::Relaxed));
            if com {
                unsafe { CoUninitialize() };
            }
            Msg::Restored(r)
        });
        self.back = Some(Work { ctl, hand });
        d.timer(PULSE, 200);
    }
    fn restored(&mut self, d: &mut Desk<Self>, r: Report) -> Result<()> {
        d.stop(PULSE);
        self.back = None;
        d.sub.clear();
        if r.failed.is_empty() {
            d.say(match (r.stopped, r.done) {
                (true, n) => tr!("Parado: {} de volta", many(n)),
                (_, 0) => tr!("Já estava tudo igual: nada foi trocado").into(),
                (_, n) => tr!("{} de volta", many(n)),
            });
            return Ok(());
        }
        let v: Vec<String> = r.failed.iter().take(4).map(|(p, s)| format!("{}: {s}", p.file_name().unwrap_or_default().to_string_lossy())).collect();
        let more = if r.failed.len() > 4 { format!("\n{}", tr!("e mais {}", r.failed.len() - 4)) } else { String::new() };
        d.ask(tr!("{} não voltaram", many(r.failed.len() as u64)), format!("{}{more}\n\n{}", v.join("\n"), tr!("De volta: {}. O que já estava no lugar deles não foi mudado.", count(r.done))), vec![reply(tr!("Entendi"), Tone::Accent, None)])
    }

    fn show(&mut self, d: &mut Desk<Self>) {
        win::show(d.hwnd);
        self.leave = false;
        if std::mem::take(&mut self.tray) {
            win::tray(d.hwnd, None);
        }
        self.look(d);
        d.paint();
    }
    fn hear(&mut self, d: &mut Desk<Self>, m: Msg) -> Result<()> {
        match m {
            Msg::Ended(o) => self.ended(d, *o),
            Msg::Seen { dest, room, rounds, titles } => {
                self.looking = false;
                let was = self.here.replace(dest.is_some());
                if let Some(p) = dest.filter(|p| Some(p) != self.set.dest.as_ref()) {
                    self.set.dest = Some(p);
                    self.save(d);
                }
                if self.here == Some(true) {
                    (self.room, self.rounds) = (room, rounds);
                    if self.trouble == Some(End::Away) {
                        self.trouble = None;
                    }
                }
                self.titles.extend(titles);
                if self.view == View::Restore && self.shelf.is_none() {
                    self.shelve(d);
                }
                if self.here == Some(true) && self.set.due(now(), was != Some(true)) {
                    self.start(d, true);
                }
            }
            Msg::Lists(a, b) => (self.drives, self.places) = (a, b),
            Msg::Sized(p, n, b) => {
                if let Some(f) = self.set.folders.iter_mut().find(|f| f.path == p) {
                    f.size = Some((n, b));
                    self.save(d);
                }
            }
            Msg::Dest(p, v) => return self.judged(d, p, v),
            Msg::Shelf(r) => {
                self.reading = false;
                match r {
                    Ok(s) => {
                        // Guarda a data que se via, se ela ainda existir.
                        self.at = s.rounds.len().saturating_sub(1);
                        self.shelf = Some(s);
                    }
                    Err(e) => self.wrong = Some(e),
                }
                self.fill();
            }
            Msg::Lines(s, v) => {
                if let Some(l) = self.log.as_mut().filter(|l| l.0 == s) {
                    l.1 = Some(v);
                }
            }
            Msg::Clash(v, n) => return self.weighed(d, v, n),
            Msg::Restored(r) => return self.restored(d, r),
            Msg::Peek(None) => d.say(tr!("Não deu para abrir a prévia")),
            Msg::Peek(Some(p)) => {
                if cfg!(debug_assertions) {
                    d.say(tr!("Prévia: {}", p.file_name().unwrap_or_default().to_string_lossy()));
                } else {
                    d.hush();
                    std::thread::spawn(move || unsafe {
                        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                        files::open(&p);
                        CoUninitialize();
                    });
                }
            }
        }
        Ok(())
    }
    fn open_round(&mut self, d: &mut Desk<Self>, i: usize) {
        let Some(r) = self.rounds.get(i) else { return };
        let (Some(root), stamp) = (self.root(), r.stamp.clone()) else { return };
        self.log = Some((stamp.clone(), None));
        self.view = View::Round;
        self.send(d, move || {
            let mut v = round::lines(&names::long(&root).join(round::LOG).join(format!("{stamp}.txt"))).unwrap_or_default();
            // O que precisa de atenção vem primeiro.
            v.sort_by_key(|l| (l.0 != "nao copiado", 0));
            v.truncate(LINES);
            Msg::Lines(stamp, v)
        });
        d.jump(0.0);
    }
    fn focus(&mut self, i: usize) {
        self.focus = i;
        self.stops.at = None;
        if let Some(f) = self.fields.get_mut(i) {
            f.mark_all();
        }
    }
    fn skip_add(&mut self, d: &mut Desk<Self>) {
        let s = self.fields[SKIPS].string().trim().to_string();
        if s.is_empty() || self.set.skip.iter().any(|p| p.to_lowercase() == s.to_lowercase()) {
            return;
        }
        // Só com `*`, nada mais seria guardado.
        if s.chars().all(|c| matches!(c, '*' | '?' | '.')) {
            return d.say(tr!("Isto deixaria tudo de fora"));
        }
        self.set.skip.push(s);
        self.fields[SKIPS] = Field::default();
        self.save(d);
    }
    fn typed(&mut self, d: &mut Desk<Self>) {
        if self.focus == FIND {
            self.list = if self.fields[FIND].string().trim().is_empty() { List::Folder } else { List::Found };
            self.sel = None;
            self.fill();
            d.jump(0.0);
        }
        d.paint();
    }
    /// Passa por tudo o que se pode apertar.
    fn tab(&mut self, d: &mut Desk<Self>, back: bool) {
        let n = self.stops.all.len();
        if n == 0 {
            return;
        }
        let now = self.stops.at.or((self.focus < 2).then_some(Act::Field(self.focus))).and_then(|a| self.stops.all.iter().position(|s| s.0 == a));
        let i = match (now, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        let (a, r, inner) = self.stops.all[i];
        self.focus = 2;
        self.stops.at = Some(a);
        if let Act::Field(i) = a {
            self.focus(i);
        }
        if let (true, Some(v)) = (inner, self.room_of) {
            let now = d.unrolled();
            if r.y < now + 6.0 || r.bottom() > now + v.h - 6.0 {
                let _ = d.scroll_to(r.y - (v.h - r.h) / 2.0, None);
            }
        }
        d.paint();
    }
}

impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothBackup", name: "Backup", folder: if cfg!(debug_assertions) { "Smooth Backup Teste" } else { "Smooth Backup" }, icon: '\u{E81C}', size: (940.0, 660.0), min: (700.0, 480.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let quiet = std::env::args().any(|a| a == boot::QUIET);
        d.late = quiet;
        d.free = 330.0;
        let (tx, rx) = channel();
        #[cfg(debug_assertions)]
        let (demo, dir) = {
            let m = demo::make();
            let dir = m.base.join("ajustes");
            m.set.save(&dir.join("copia.txt"));
            (m, dir)
        };
        #[cfg(debug_assertions)]
        let world = Arc::new(demo.world);
        #[cfg(not(debug_assertions))]
        let (dir, world) = (shell::folder(Self::ABOUT.folder).unwrap_or_default(), Arc::new(Real));
        let set = Set::load(&dir.join("copia.txt"), Set::new(round::new_id(), place::computer()));
        let mut s = App {
            dir,
            set,
            world,
            view: View::Home,
            here: None,
            room: None,
            rounds: vec![],
            titles: HashMap::new(),
            looking: false,
            drives: vec![],
            places: vec![],
            run: None,
            began: Instant::now(),
            alone: false,
            trouble: None,
            held: vec![],
            shut: vec![],
            allow: vec![],
            pend: None,
            log: None,
            shelf: None,
            wrong: None,
            reading: false,
            list: List::Folder,
            at: 0,
            dir_at: PathBuf::new(),
            rows: vec![],
            sel: None,
            ver: 0,
            takes: vec![],
            back: None,
            fields: Default::default(),
            left: [0.0; 2],
            focus: 2,
            held_down: false,
            stops: Stops::default(),
            room_of: None,
            tray: quiet,
            leave: false,
            tx,
            rx,
            #[cfg(debug_assertions)]
            demo,
        };
        // O código desta cópia precisa ser o mesmo da próxima vez.
        if !s.file().exists() {
            s.save(d);
        }
        s.look(d);
        s.lists(d);
        d.bell()();
        d.timer(TICK, 60_000);
        win::accept(d.hwnd);
        if quiet {
            win::tray(d.hwnd, Some(tr!("Backup")));
        }
        std::thread::spawn(sweep);
        Ok(s)
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        let stay = self.set.ready() && self.set.auto != Auto::Never || self.run.is_some();
        if stay && !cfg!(debug_assertions) && !win::leaving() {
            (self.tray, self.leave) = (true, self.set.auto == Auto::Never);
            win::hide(d.hwnd);
            win::tray(d.hwnd, Some(tr!("Backup")));
            d.store();
            return false;
        }
        win::tray(d.hwnd, None);
        // Espera um pouco para o que está no meio parar limpo; se não der, a próxima rodada conserta.
        let hands = [self.run.take().map(|w| { w.ctl.stop.store(true, Ordering::Relaxed); w.hand }), self.back.take().map(|w| { w.ctl.stop.store(true, Ordering::Relaxed); w.hand })];
        let t = Instant::now();
        while hands.iter().flatten().any(|h| !h.is_finished()) && t.elapsed() < Duration::from_secs(4) {
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        self.stops.all.clear();
        self.draw_all(p, ui);
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        let b = self.area(size);
        self.room_of = b.map(|b| b.0);
        b
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        self.draw_inner(p, ui);
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        let Act::Field(n) = a else { return Ok(()) };
        let x = at.0 - if n == SKIPS { self.room_of.map_or(0.0, |r| r.x) } else { 0.0 };
        let i = d.gfx.shared.char_at(&self.fields[n].string(), 13.0, 400, x - self.left[n]);
        if self.held_down { self.fields[n].caret = i } else { self.fields[n].mark(i, i) }
        (self.focus, self.held_down, self.stops.at) = (n, !end, None);
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        if !matches!(a, Act::Field(_) | Act::SkipAdd | Act::Version(_)) {
            self.focus = 2;
        }
        // Clicou com o mouse: o contorno do teclado sai.
        if self.stops.at != Some(a) {
            self.stops.at = None;
        }
        d.paint();
        match a {
            Act::Tab(v) => {
                self.view = v;
                d.jump(0.0);
                if v == View::Restore && self.shelf.is_none() {
                    self.shelve(d);
                }
            }
            Act::Go => {
                if self.set.folders.is_empty() {
                    return self.act(d, Act::Add);
                }
                if self.set.dest.is_none() {
                    return self.act(d, Act::Dest);
                }
                self.start(d, false);
            }
            Act::Halt => {
                if let Some(w) = &self.run {
                    w.ctl.stop.store(true, Ordering::Relaxed);
                }
            }
            Act::Add => {
                let mut v: Vec<Line<Act>> = self.places.iter().enumerate().filter(|p| !self.set.has(&p.1.path)).map(|(i, p)| item(p.icon, forever(p.name.clone()), false, Act::Suggest(i))).collect();
                if !v.is_empty() {
                    v.push(Line::Line);
                }
                v.push(item('\u{E8B7}', tr!("Outra pasta…"), false, Act::Other));
                let at = self.spot(d, a);
                return d.menu(at, &v);
            }
            Act::Suggest(i) => {
                if let Some(p) = self.places.get(i).map(|p| p.path.clone()) {
                    self.add(d, p);
                }
            }
            Act::Other => d.modal(pick::dir, |s, d, p| {
                if let Some(p) = p {
                    s.add(d, p);
                }
                Ok(())
            }),
            Act::Folder(i) => {
                let at = self.spot(d, a);
                return d.menu(at, &[item('\u{E8B7}', tr!("Abrir a pasta"), false, Act::Open(i)), Line::Line, item('\u{E711}', tr!("Tirar da lista"), true, Act::Leave(i))]);
            }
            Act::Open(i) => {
                if let Some(f) = self.set.folders.get(i).filter(|_| !ops::pretend()) {
                    ops::open_in("Files", &f.path);
                }
            }
            Act::Leave(i) => {
                let Some(f) = self.set.folders.get(i) else { return Ok(()) };
                return d.ask(tr!("Parar de guardar {}?", self.title(&f.path)), tr!("A pasta continua como está no computador, e a cópia já feita continua no destino. Só não é mais atualizada."), vec![reply(tr!("Parar de guardar"), Tone::Red, Some(Act::LeaveNow(i))), reply(tr!("Cancelar"), Tone::Plain, None)]);
            }
            Act::LeaveNow(i) => {
                if i < self.set.folders.len() {
                    let f = self.set.folders.remove(i);
                    self.held.retain(|h| h.path != f.path);
                    self.shut.retain(|h| h.0 != f.path);
                    self.save(d);
                }
            }
            // O fim da cópia em curso seria anotado no destino novo, que ainda está vazio.
            Act::Use | Act::Adopt | Act::Dest if self.run.is_some() => d.say(tr!("Espere terminar o que está em andamento")),
            Act::Dest => {
                self.lists(d);
                let mut v: Vec<Line<Act>> = self.drives.iter().enumerate().map(|(i, x)| item(x.icon, forever(x.name.clone()), false, Act::Disk(i))).collect();
                if !v.is_empty() {
                    v.push(Line::Line);
                }
                v.push(item('\u{E8B7}', tr!("Outra pasta, ou da rede…"), false, Act::Elsewhere));
                if self.set.dest.is_some() && self.here == Some(true) {
                    v.push(item('\u{E838}', tr!("Abrir a cópia"), false, Act::ShowDest));
                }
                let at = self.spot(d, a);
                return d.menu(at, &v);
            }
            Act::Disk(i) => {
                if let Some(p) = self.drives.get(i).map(|x| x.path.clone()) {
                    self.aim(d, p);
                }
            }
            Act::Elsewhere => d.modal(pick::dir, |s, d, p| {
                if let Some(p) = p {
                    s.aim(d, p);
                }
                Ok(())
            }),
            Act::ShowDest => {
                if let Some(r) = self.root().filter(|r| r.is_dir() && !ops::pretend()) {
                    ops::open_in("Files", &r);
                }
            }
            Act::Use | Act::Adopt => {
                let Some((p, v)) = self.pend.take() else { return Ok(()) };
                let moved = self.set.dest.as_ref().is_none_or(|t| key(t) != key(&p));
                match v {
                    Verdict::Adopt(m, name) if a == Act::Adopt => {
                        (self.set.id, self.set.house, self.set.begun) = (m.id, name, true);
                        if self.set.folders.is_empty() {
                            self.set.folders = m.folders.into_iter().filter(|f| f.1.is_dir()).map(|f| Folder::new(f.1)).collect();
                        }
                    }
                    // Num lugar novo a primeira rodada cria a pasta; no mesmo, continua a que há.
                    Verdict::Good(_) | Verdict::Adopt(..) => self.set.begun = Mark::read(&names::long(&place::root(&p, &self.set.house))).is_some_and(|m| m.id == self.set.id),
                    Verdict::Bad(_) => return Ok(()),
                }
                if moved {
                    self.set.last = 0;
                    self.set.folders.iter_mut().for_each(|f| f.safe = false);
                }
                self.settle(d, p);
            }
            Act::Round(i) => self.open_round(d, i),
            Act::Missed => {
                if let Some(i) = self.rounds.len().checked_sub(1) {
                    self.open_round(d, i);
                }
            }
            Act::Back => {
                self.view = View::Home;
                d.jump(0.0);
            }
            Act::Held => self.ask_held(d),
            Act::Allow => {
                self.allow = self.held.first().map(|h| h.path.clone()).into_iter().collect();
                self.start(d, false);
            }
            Act::Older | Act::Newer => {
                let v = self.dates();
                let i = v.iter().position(|i| *i == self.at).unwrap_or(0);
                let to = if a == Act::Older { i + 1 } else { i.wrapping_sub(1) };
                if let Some(r) = v.get(to) {
                    return self.act(d, Act::Date(*r));
                }
            }
            Act::Dates => {
                self.list = if self.list == List::Dates { List::Folder } else { List::Dates };
                self.sel = None;
                self.fields[FIND] = Field::default();
                self.fill();
                d.jump(0.0);
            }
            Act::Date(i) => {
                (self.at, self.list, self.sel) = (i, List::Folder, None);
                // Uma pasta que ainda não existia nessa data: sobe até uma que exista.
                loop {
                    self.fill();
                    if !self.rows.is_empty() || !self.dir_at.pop() {
                        break;
                    }
                }
                d.jump(0.0);
            }
            Act::Crumb(n) => {
                let p = self.dir_at.components().take(n).collect();
                self.enter(d, p);
            }
            Act::Line(i) => match self.rows.get(i) {
                Some(Row::Dir { rel, .. }) => {
                    let p = rel.clone();
                    self.enter(d, p);
                }
                Some(_) => self.pick(d, Some(i)),
                None => {}
            },
            Act::Version(i) => self.ver = i,
            Act::Peek => {
                let Some(t) = self.chosen(Some(Path::new(""))).into_iter().next().filter(|_| matches!(self.sel.and_then(|i| self.rows.get(i)), Some(Row::File { .. }))) else { return Ok(()) };
                if runs(&t.from) {
                    d.say(tr!("Este tipo de arquivo não tem prévia. Restaure antes de abrir."));
                    return Ok(());
                }
                d.say(tr!("Abrindo uma cópia só para ver…"));
                let s = names::stamp(now());
                self.send(d, move || Msg::Peek(peek(&t.from, &s)));
            }
            Act::Put => {
                let v = self.chosen(None);
                self.weigh(d, v);
            }
            Act::PutIn => d.modal(pick::dir, |s, d, p| {
                if let Some(p) = p {
                    let v = s.chosen(Some(&p));
                    s.weigh(d, v);
                }
                Ok(())
            }),
            Act::PutNow(how) => self.restore(d, how),
            Act::Auto(x) => {
                self.set.auto = x;
                self.save(d);
                if x != Auto::Never && !boot::on(Self::ABOUT.folder) {
                    return d.ask(tr!("Abrir com o Windows?"), tr!("Para copiar sozinho, o programa precisa estar aberto. Ele abre escondido, perto do relógio, e copia sem atrapalhar."), vec![reply(tr!("Abrir com o Windows"), Tone::Accent, Some(Act::BootOn)), reply(tr!("Agora não"), Tone::Plain, None)]);
                }
            }
            Act::Keep(i) => {
                self.set.keep = KEEP[i.min(3)];
                self.save(d);
            }
            Act::Check => {
                self.set.check = !self.set.check;
                self.save(d);
            }
            Act::Boot | Act::BootOn => {
                let on = a == Act::BootOn || !boot::on(Self::ABOUT.folder);
                d.say(if !boot::set(Self::ABOUT.folder, on) { tr!("O Windows não deixou mudar") } else if on { tr!("Abre escondido com o Windows") } else { tr!("Não abre mais com o Windows") });
            }
            Act::SkipAdd => self.skip_add(d),
            Act::SkipOut(i) => {
                if i < self.set.skip.len() {
                    self.set.skip.remove(i);
                    self.save(d);
                }
            }
            Act::SkipReset => {
                self.set.skip = SKIP.map(String::from).to_vec();
                self.save(d);
            }
            Act::Field(i) => self.focus(i),
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => {
                while let Ok(m) = self.rx.try_recv() {
                    self.hear(d, m)?;
                }
                d.paint();
            }
            Ev::Timer(PULSE) => {
                if let Some(b) = &self.back {
                    d.sub = tr!("Restaurando {} de {}", b.ctl.at.load(Ordering::Relaxed) + 1, b.ctl.all.load(Ordering::Relaxed));
                }
                if win::seen(d.hwnd) {
                    d.paint();
                }
            }
            Ev::Timer(TICK) => {
                let t = now();
                if self.tray && self.set.late(t) && self.run.is_none() && self.set.warned.div_euclid(DAY) != t.div_euclid(DAY) {
                    self.set.warned = t;
                    self.save(d);
                    win::note(d.hwnd, tr!("Faz {} dias sem cópia", (t - self.set.last) / DAY).as_str(), if self.here == Some(false) { tr!("Ligue o disco da cópia para guardar o que mudou.") } else { tr!("Abra o Backup para guardar o que mudou.") });
                }
                if self.run.is_none() {
                    self.look(d);
                }
                d.paint();
            }
            Ev::Devices => {
                if self.run.is_none() {
                    self.look(d);
                }
            }
            Ev::Tray(false) => self.show(d),
            Ev::Tray(true) => {
                let go = if self.run.is_some() { tr!("Parar a cópia") } else { tr!("Copiar agora") };
                d.modal(move |h| win::tray_menu(h, &[tr!("Abrir o Backup"), go, tr!("Sair e não copiar mais sozinho")]), |s, d, i| {
                    match i {
                        Some(0) => s.show(d),
                        Some(1) if s.run.is_some() => return s.act(d, Act::Halt),
                        Some(1) => s.start(d, false),
                        Some(_) => {
                            win::tray(d.hwnd, None);
                            unsafe { PostQuitMessage(0) };
                        }
                        None => {}
                    }
                    Ok(())
                });
            }
            Ev::Drop => {
                let v = win::dropped();
                self.show(d);
                for p in v.into_iter().filter(|p| p.is_dir()) {
                    self.add(d, p);
                }
            }
            Ev::Double(..) if self.focus < 2 => {
                self.fields[self.focus].mark_all();
                d.paint();
            }
            Ev::Right(..) => {}
            Ev::Side(true) if self.view == View::Restore => return self.key(d, VK_BACK, false, false),
            Ev::Char(c) if !c.is_control() && !(win::held(VK_CONTROL) && !win::held(VK_MENU)) => {
                // Em Restaurar, escrever já procura.
                if self.focus > 1 && self.view == View::Restore && self.shelf.is_some() && c != ' ' {
                    self.focus(FIND);
                }
                if self.focus < 2 && (self.focus == FIND || ops::allowed(c) || c == '*' || c == '?') {
                    self.fields[self.focus].insert(&c.to_string());
                    self.typed(d);
                }
            }
            Ev::Key(k) => return self.key(d, VIRTUAL_KEY(k), win::held(VK_CONTROL), win::held(VK_SHIFT)),
            _ => {}
        }
        Ok(())
    }
}
impl App {
    /// Onde abrir o menu de um botão: no ponteiro, ou no próprio botão se foi pelo teclado.
    fn spot(&self, d: &Desk<Self>, a: Act) -> (f32, f32) {
        let r = self.stops.all.iter().find(|s| s.0 == a && (self.stops.at == Some(a) || d.mouse.is_none()));
        match (r, self.room_of) {
            (Some((_, r, true)), Some(v)) => (v.x + r.x + 12.0, v.y + r.bottom() - d.unrolled()),
            (Some((_, r, _)), _) => (r.x, r.bottom() + 4.0),
            _ => d.mouse.unwrap_or((d.size.0 / 2.0, d.size.1 / 2.0)),
        }
    }
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Result<()> {
        let field = self.focus < 2;
        match k {
            VK_1 | VK_2 | VK_3 if ctrl => return self.act(d, Act::Tab([View::Home, View::Restore, View::Set][(k.0 - VK_1.0) as usize])),
            VK_TAB if ctrl => {
                let v = [View::Home, View::Restore, View::Set];
                let i = v.iter().position(|v| *v == self.view).unwrap_or(0);
                return self.act(d, Act::Tab(v[(i + if shift { 2 } else { 1 }) % 3]));
            }
            VK_TAB => self.tab(d, shift),
            VK_F5 if self.run.is_none() => return self.act(d, Act::Go),
            VK_F if ctrl => {
                if self.view != View::Restore {
                    self.act(d, Act::Tab(View::Restore))?;
                }
                self.focus(FIND);
                d.paint();
            }
            VK_ESCAPE => {
                if field && !self.fields[self.focus].is_empty() {
                    self.fields[self.focus] = Field::default();
                    self.typed(d);
                } else if field || self.stops.at.is_some() {
                    (self.focus, self.stops.at) = (2, None);
                } else if let Some(b) = &self.back {
                    b.ctl.stop.store(true, Ordering::Relaxed);
                } else if self.view == View::Round {
                    return self.act(d, Act::Back);
                } else if self.list != List::Folder && self.view == View::Restore {
                    let p = self.dir_at.clone();
                    self.enter(d, p);
                } else if self.sel.is_some() {
                    self.sel = None;
                }
                d.paint();
            }
            VK_RETURN if self.focus == SKIPS => return self.act(d, Act::SkipAdd),
            VK_RETURN | VK_SPACE if self.stops.at.is_some() && !field => return self.act(d, self.stops.at.unwrap()),
            VK_LEFT | VK_RIGHT if win::held(VK_MENU) && self.view == View::Restore => return self.act(d, if k == VK_LEFT { Act::Older } else { Act::Newer }),
            VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT if self.view == View::Restore && self.list != List::Dates && !(field && matches!(k, VK_HOME | VK_END)) => {
                let n = self.rows.len();
                if n == 0 {
                    return Ok(());
                }
                let page = self.room_of.map_or(8, |r| (r.h / view::ROW) as usize).max(1);
                let i = match (k, self.sel) {
                    (VK_HOME, _) => 0,
                    (VK_END, _) => n - 1,
                    (VK_UP, Some(i)) => i.saturating_sub(1),
                    (VK_PRIOR, Some(i)) => i.saturating_sub(page),
                    (VK_DOWN, Some(i)) => (i + 1).min(n - 1),
                    (VK_NEXT, Some(i)) => (i + page).min(n - 1),
                    (VK_UP | VK_PRIOR, None) => n - 1,
                    _ => 0,
                };
                (self.focus, self.stops.at) = (2, None);
                self.pick(d, Some(i));
            }
            VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END if !field => {
                let h = self.room_of.map_or(0.0, |r| r.h);
                let y = d.unrolled();
                let to = match k {
                    VK_UP => y - 60.0,
                    VK_DOWN => y + 60.0,
                    VK_PRIOR => y - h * 0.9,
                    VK_NEXT => y + h * 0.9,
                    VK_HOME => 0.0,
                    _ => f32::MAX,
                };
                let how = d.theme.motion.sink();
                return d.scroll_to(to, how);
            }
            VK_RETURN if self.view == View::Restore => {
                if let Some(i) = self.sel {
                    return match self.rows.get(i) {
                        Some(Row::Dir { .. }) => self.act(d, Act::Line(i)),
                        _ => self.act(d, Act::Put),
                    };
                }
            }
            VK_SPACE if !field && self.view == View::Restore => return self.act(d, Act::Peek),
            VK_BACK if !field && self.view == View::Restore => {
                let from = self.dir_at.clone();
                if self.list != List::Folder {
                    self.enter(d, from);
                } else if let Some(up) = from.parent().map(Path::to_path_buf) {
                    self.enter(d, up);
                    // Continua na pasta de onde se saiu.
                    let i = self.rows.iter().position(|r| matches!(r, Row::Dir { rel, .. } if *rel == from));
                    self.pick(d, i);
                }
            }
            VK_BACK if !field && self.view == View::Round => return self.act(d, Act::Back),
            _ if !field => {}
            VK_V if ctrl => {
                let one = self.focus == SKIPS;
                let t: String = ops::text().unwrap_or_default().chars().filter(|c| !c.is_control() && (!one || ops::allowed(*c) || matches!(c, '*' | '?'))).take(200).collect();
                self.fields[self.focus].insert(&t);
                self.typed(d);
            }
            VK_C | VK_X if ctrl => {
                let t = self.fields[self.focus].marked();
                if !t.is_empty() && ops::put_text(d.hwnd, &t).is_ok() && k == VK_X {
                    self.fields[self.focus].insert("");
                    self.typed(d);
                }
            }
            _ => match self.fields[self.focus].key(k, ctrl, shift) {
                Did::Changed => self.typed(d),
                Did::Moved => d.paint(),
                Did::Nothing => {}
            },
        }
        Ok(())
    }
}

fn main() {
    // Um só: a segunda cópia chama a que já está aberta, mesmo escondida.
    if win::hand_over(App::ABOUT.class, None) {
        return;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn SetErrorMode(mode: u32) -> u32;
    }
    // Procurar o destino num leitor de cartão vazio não abre a janela "insira um disco".
    unsafe { SetErrorMode(1) };
    shell::run::<App>();
}
