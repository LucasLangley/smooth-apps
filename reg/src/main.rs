//! Editor do Registro do Windows: a árvore de chaves, os valores, a busca e os arquivos `.reg`. Tudo
//! o que ele muda se desfaz.
#![windows_subsystem = "windows"]
mod edit;
mod file;
mod find;
mod form;
mod hex;
mod store;
mod sys;
mod tree;
mod value;

use edit::{Edit, MOST};
use find::{Hit, Quest, Where};
use form::{type_in, Body, Form};
use smooth_base::field::Field;
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, pick, style, tr};
use smooth_compose::{Align, Painter, TextStyle};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use store::{low, Key, Oops, Reg, Res, Val};
use tree::Tree;
use value::*;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// Altura das linhas: a árvore, os valores, os achados.
const LINE: f32 = 28.0;
const ROW: f32 = 30.0;
const FOUND: f32 = 28.0;
const TOP: f32 = BAR + 50.0;
const HEAD: f32 = 34.0;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Nothing,
    Back,
    Next,
    Up,
    Path,
    Star,
    Undo,
    Redo,
    New,
    NewKey,
    NewVal(u32),
    Find,
    More,
    Import,
    Export,
    Refresh,
    Copies,
    /// Perguntar antes, e reabrir já.
    AskAdmin,
    Admin,
    Pick(usize),
    Toggle(usize),
    Favs,
    Fav(usize),
    Unfav(usize),
    Val(usize),
    Edit,
    EditBytes,
    Rename,
    Delete,
    DeleteNow,
    CopyName,
    CopyPath,
    CopyData,
    Split,
    Quest,
    On(usize),
    Here,
    Seek,
    Stop,
    Hit(usize),
    CloseFind,
    /// As barras de rolagem: valores, achados, arquivo.
    Rail(usize),
    FormName,
    FormData,
    FormPush,
    FormSave,
    FormCancel,
    Base(bool),
    /// O botão principal da janela de dentro.
    Enter,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Focus {
    Tree,
    Vals,
    Path,
    Quest,
    Hits,
}
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Do,
    Undo,
    Redo,
}
/// Algo que se pode desfazer ou refazer.
struct Step {
    name: String,
    edits: Vec<Edit>,
}
/// O que volta de outra thread.
enum Done {
    Ran { way: Way, step: Step, back: Vec<Edit>, end: Res<()> },
    /// Quanto há numa chave que se quer apagar.
    Weighed(Key, Res<(usize, usize)>),
    Exported(PathBuf, std::io::Result<(usize, usize)>),
    Planned(PathBuf, Option<file::Plan>),
    /// De que busca, o que achou, e onde ela está.
    Hits(u64, Vec<Hit>, String),
    Sought(u64, bool),
}
/// Uma linha da lista de valores. Sem `val`, é o padrão que ninguém definiu.
struct Line {
    val: Option<Val>,
    kind: String,
    shown: String,
}
impl Line {
    fn name(&self) -> &str {
        self.val.as_ref().map_or("", |v| &v.name)
    }
}
/// Uma lista que rola por conta própria.
#[derive(Default)]
pub struct Roll {
    pub top: f32,
    pub room: Rect,
    tall: f32,
    grip: Option<f32>,
}
impl Roll {
    pub fn place(&mut self, room: Rect, tall: f32) -> f32 {
        (self.room, self.tall) = (room, tall);
        self.top = self.top.clamp(0.0, (tall - room.h).max(0.0)).round();
        self.top
    }
    pub fn wheel(&mut self, n: i32) {
        self.top -= n as f32 / 120.0 * 84.0;
    }
    fn show(&mut self, y: f32, h: f32) {
        self.top = self.top.clamp((y + h - self.room.h).max(0.0), y.max(0.0));
    }
    fn thumb(&self) -> f32 {
        (self.room.h / self.tall.max(1.0) * self.room.h).max(26.0)
    }
    fn rail(&self, p: &Painter, ui: &mut Ui<Act>, a: Act) {
        let r = self.room;
        if self.tall > r.h + 0.5 {
            let h = self.thumb();
            let y = r.y + (r.h - h) * self.top / (self.tall - r.h);
            p.fill(rect(r.right() - 5.0, y, 5.0, h), 2.5, ui.pal.faint.alpha(ui.pal.faint.a * 0.7));
            ui.drag(rect(r.right() - 10.0, r.y, 14.0, r.h), a);
        }
    }
    fn drag(&mut self, y: f32, end: bool) {
        let (h, r) = (self.thumb(), self.room);
        let free = (r.h - h).max(1.0);
        let at = r.y + free * self.top / (self.tall - r.h).max(1.0);
        let g = *self.grip.get_or_insert(if (at..at + h).contains(&y) { y - at } else { h / 2.0 });
        self.top = ((y - g - r.y) / free * (self.tall - r.h)).clamp(0.0, (self.tall - r.h).max(0.0));
        if end {
            self.grip = None;
        }
    }
}

struct App {
    reg: Arc<dyn Reg>,
    tree: Tree,
    at: Key,
    lines: Vec<Line>,
    kids: usize,
    /// Por que a chave aberta não se pode ler.
    shut: Option<Oops>,
    sel: usize,
    focus: Focus,
    vals: Roll,
    path: Field,
    path_x: f32,
    hist: Vec<Key>,
    step: usize,
    favs: Vec<Key>,
    favs_open: bool,
    undo: Vec<Step>,
    redo: Vec<Step>,
    form: Option<Form>,
    /// Onde a árvore estava quando a janela de dentro abriu.
    roll: f32,
    k: f32,
    finding: bool,
    quest: Field,
    quest_x: f32,
    on: [bool; 3],
    here: bool,
    /// O que se procurou por último.
    asked: String,
    hits: Vec<Hit>,
    hit: Option<usize>,
    found: Roll,
    seek: Option<Arc<AtomicBool>>,
    turn: u64,
    spot: String,
    whole: bool,
    busy: Option<&'static str>,
    halt: Arc<AtomicBool>,
    /// A mudança que espera o sim da pessoa.
    wait: Option<Step>,
    split: f32,
    held: bool,
    last: (Instant, Act),
    typed: (Instant, String),
    admin: bool,
    dir: PathBuf,
    tx: Sender<Done>,
    rx: Receiver<Done>,
}

pub fn count(n: usize, one: &str, many: impl Fn(usize) -> String) -> String {
    if n == 1 { one.into() } else { many(n) }
}
fn keys(n: usize) -> String {
    count(n, tr!("1 chave"), |n| tr!("{} chaves", n))
}
fn values(n: usize) -> String {
    count(n, tr!("1 valor"), |n| tr!("{} valores", n))
}
/// Um caminho que não cabe perde o meio: a raiz e o fim é que dizem onde se está.
pub fn tail(p: &Painter, k: &Key, size: f32, w: f32) -> String {
    let mut out = k.full();
    let (root, mut rest) = (store::ROOTS[k.root].1, k.path.as_str());
    while p.measure(&out, size, 450) > w {
        if out.starts_with("HKEY") {
            out = format!("{root}\\{rest}");
            continue;
        }
        let Some((_, r)) = rest.split_once('\\') else { break };
        rest = r;
        out = format!("{root}\\…\\{r}");
    }
    out
}
/// Uma palavra num fundo claro.
pub fn chip(p: &Painter, pal: &Palette, r: Rect, s: &str) {
    p.fill(r, r.h / 2.0, pal.track);
    p.text(s, r, style(11.5, 600, pal.dim, Align::Center));
}
/// O sinal do tipo: letras ou números.
fn badge(p: &Painter, pal: &Palette, r: Rect, kind: u32) {
    let words = matches!(kind, SZ | EXPAND | MULTI | LINK);
    let c = if words { pal.accent } else { pal.good };
    let ink = if pal.dark { c } else { c.mix(Color::BLACK, if words { 0.0 } else { 0.5 }) };
    let r = r.center(24.0, 17.0);
    p.fill(r, 5.0, c.alpha(0.18));
    p.text(if words { "ab" } else { "01" }, r, style(10.5, 700, ink, Align::Center));
}
fn item(icon: char, text: &'static str, keys: &'static str, act: Act) -> Row<Act> {
    Row::Item(Item { icon, text, keys, act, on: true, red: false })
}
fn only(on: bool, r: Row<Act>) -> Row<Act> {
    match r {
        Row::Item(i) => Row::Item(Item { on, ..i }),
        r => r,
    }
}
fn no() -> Reply<Act> {
    Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }
}
/// Uma falha em palavras.
fn why(e: Oops) -> String {
    match e {
        Oops::Denied => tr!("O Windows não deixa mudar esta chave.").into(),
        Oops::Missing => tr!("Ela não existe mais. Alguém a apagou.").into(),
        Oops::Exists => tr!("Já existe uma chave com esse nome").into(),
        Oops::Link => tr!("Há nela um atalho para outra chave, e apagar mexeria na outra.").into(),
        Oops::Big => tr!("Ela é grande demais.").into(),
        Oops::Guard => tr!("O conteúdo voltou, mas a permissão especial de alguma chave não.").into(),
        Oops::Copy => tr!("A cópia de segurança não pôde ser gravada, então nada foi apagado.").into(),
        Oops::Code(n) => windows::core::Error::from_hresult(windows::Win32::Foundation::WIN32_ERROR(n).to_hresult()).message(),
    }
}
/// Guarda o que vai se perder e só então muda.
fn carry_out(reg: &dyn Reg, step: &Step, dir: Option<&Path>) -> (Vec<Edit>, Res<()>) {
    if let Some(dir) = dir {
        let lost = match edit::at_stake(reg, &step.edits, MOST) {
            Ok(v) => v,
            Err(e) => return (vec![], Err(e)),
        };
        if let Some((k, _)) = lost.first() {
            let ok = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(sys::copy_name(dir, k), file::write(&lost)));
            if ok.is_err() {
                return (vec![], Err(Oops::Copy));
            }
        }
    }
    edit::run(reg, &step.edits, MOST)
}

impl App {
    fn load(&mut self) {
        let r = self.reg.read(&self.at, true);
        self.shut = r.as_ref().err().copied();
        let mut f = r.unwrap_or_default();
        self.kids = f.kids.len();
        f.vals.sort_by_cached_key(|v| low(&v.name));
        let line = |v: Val| Line { kind: kind_name(v.kind), shown: show(v.kind, &v.data), val: Some(v) };
        self.lines.clear();
        if self.shut.is_none() {
            if f.vals.first().is_none_or(|v| !v.name.is_empty()) {
                self.lines.push(Line { val: None, kind: kind_name(SZ), shown: tr!("(não definido)").into() });
            }
            self.lines.extend(f.vals.into_iter().map(line));
        }
        self.sel = self.sel.min(self.lines.len().saturating_sub(1));
    }
    /// Vai para uma chave, ou para a mais próxima que existe.
    fn go(&mut self, d: &mut Desk<Self>, k: &Key, note: bool) {
        let mut to = self.tree.reveal(k, &*self.reg);
        // Criada por outro programa depois que a árvore foi lida.
        if to != *k && self.reg.exists(k) {
            self.tree.refresh(&*self.reg);
            to = self.tree.reveal(k, &*self.reg);
        }
        let moved = to != self.at;
        if to != *k {
            d.say(tr!("Essa chave não existe. Esta é a mais próxima."));
        }
        self.at = to;
        if moved {
            (self.sel, self.vals.top) = (0, 0.0);
        }
        self.load();
        self.tell();
        if note && self.hist.get(self.step) != Some(&self.at) {
            self.hist.truncate(self.step + 1);
            self.hist.push(self.at.clone());
            self.step = self.hist.len() - 1;
        }
        self.keep_in_view(d);
        self.status(d);
        d.paint();
    }
    fn go_val(&mut self, d: &mut Desk<Self>, k: &Key, v: Option<&str>) {
        self.go(d, k, true);
        if let Some(i) = v.and_then(|v| self.lines.iter().position(|l| low(l.name()) == low(v))) {
            self.sel = i;
            self.vals.show(i as f32 * ROW, ROW);
        }
    }
    fn tell(&mut self) {
        self.path = Field::new(&self.at.full());
    }
    fn status(&self, d: &mut Desk<Self>) {
        d.sub = match (self.busy, &self.seek) {
            (Some(s), _) => s.into(),
            (_, Some(_)) => tr!("Procurando… {} achados", self.hits.len()),
            _ if self.shut.is_some() => tr!("Sem permissão para ler").into(),
            _ => {
                let set = self.lines.iter().filter(|l| l.val.is_some()).count();
                let s = format!("{}, {}", keys(self.kids), values(set));
                if self.admin { tr!("{} · administrador", s) } else { s }
            }
        };
        d.paint();
    }
    /// Quantas linhas os favoritos ocupam antes da árvore, e o espaço depois deles.
    fn before(&self) -> f32 {
        if self.favs.is_empty() { 0.0 } else { LINE * (1 + if self.favs_open { self.favs.len() } else { 0 }) as f32 + 10.0 }
    }
    fn keep_in_view(&self, d: &mut Desk<Self>) {
        let Some(i) = self.tree.row(&self.at) else { return };
        let (y, h) = (self.before() + i as f32 * LINE, self.tree_room(d.size).h);
        let now = if self.form.is_some() { self.roll } else { d.unrolled() };
        if y < now || y + LINE > now + h {
            // Perto, anda só o que falta; longe, mostra no meio.
            let near = y > now - h * 0.5 && y < now + h * 1.5;
            d.jump(if !near { y - h / 2.0 } else if y < now { y } else { y + LINE - h });
        }
    }

    fn side(&self, (w, _): (f32, f32)) -> f32 {
        self.split.clamp(200.0, (w - 380.0).max(200.0))
    }
    fn tree_card(&self, size: (f32, f32)) -> Rect {
        rect(PAD, TOP, self.side(size), size.1 - TOP - PAD)
    }
    fn tree_room(&self, size: (f32, f32)) -> Rect {
        self.tree_card(size).inset(6.0, 6.0)
    }
    fn right(&self, size: (f32, f32)) -> (Rect, Option<Rect>) {
        let x = PAD + self.side(size) + 8.0;
        let r = rect(x, TOP, size.0 - x - PAD, size.1 - TOP - PAD);
        if !self.finding {
            return (r, None);
        }
        let h = (r.h * 0.48).clamp(176.0, 360.0).round();
        (rect(r.x, r.y, r.w, r.h - h - 8.0), Some(rect(r.x, r.bottom() - h, r.w, h)))
    }

    /// Um trabalho fora da janela; só um de cada vez muda o Registro.
    fn work(&mut self, d: &mut Desk<Self>, say: &'static str, f: impl FnOnce(&AtomicBool) -> Done + Send + 'static) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(say);
        self.halt = Arc::new(AtomicBool::new(false));
        let (tx, bell, halt) = (self.tx.clone(), d.bell(), self.halt.clone());
        std::thread::spawn(move || {
            let _ = tx.send(f(&halt));
            bell();
        });
        self.status(d);
    }
    /// `copy`: guarda antes, num arquivo, o que vai se perder.
    fn run(&mut self, d: &mut Desk<Self>, way: Way, step: Step, copy: bool) {
        if self.busy.is_some() {
            return;
        }
        let (reg, dir) = (self.reg.clone(), copy.then(|| self.dir.clone()));
        self.work(d, tr!("Gravando…"), move |_| {
            let (back, end) = carry_out(&*reg, &step, dir.as_deref());
            Done::Ran { way, step, back, end }
        });
    }
    fn ran(&mut self, d: &mut Desk<Self>, way: Way, step: Step, back: Vec<Edit>, end: Res<()>) {
        let (name, part) = (step.name.clone(), !back.is_empty());
        if part {
            let place = edit::place(&step.edits);
            let to = if way == Way::Undo { &mut self.redo } else { &mut self.undo };
            to.push(Step { name: step.name, edits: back });
            if way == Way::Do {
                self.redo.clear();
            }
            self.trim();
            self.tree.refresh(&*self.reg);
            if let Some((k, v)) = place {
                self.go_val(d, &k, v.as_deref());
            }
            if way != Way::Do {
                d.hush();
            }
        } else if end.is_ok() {
            // Apagou sem poder guardar, ou não havia o que mudar.
            self.tree.refresh(&*self.reg);
            let k = edit::place(&step.edits).map_or(self.at.clone(), |p| p.0);
            self.go(d, &k, true);
            d.hush();
        } else if way != Way::Do {
            // Nada aconteceu: continua podendo tentar.
            if way == Way::Undo { &mut self.undo } else { &mut self.redo }.push(step);
        }
        match end {
            Ok(()) => match way {
                Way::Do => {}
                Way::Undo => d.say(tr!("Desfeito: {}", name)),
                Way::Redo => d.say(tr!("Refeito: {}", name)),
            },
            Err(Oops::Denied) if !part => self.ask_admin(d, true),
            Err(e) => {
                let s = if part && e != Oops::Guard { format!("{}\n\n{}", why(e), tr!("Uma parte já estava feita. Ctrl+Z desfaz essa parte.")) } else { why(e) };
                let _ = d.ask(tr!("Não deu para {}", name), s, vec![Reply { text: tr!("Fechar"), tone: Tone::Accent, act: None }]);
            }
        }
    }
    /// O desfazer não pode comer a memória toda: some o mais antigo.
    fn trim(&mut self) {
        let size = |s: &Step| s.edits.iter().map(Edit::bytes).sum::<usize>();
        let mut all: usize = self.undo.iter().map(size).sum();
        while self.undo.len() > 1 && (all > MOST.1 * 4 || self.undo.len() > 500) {
            all -= size(&self.undo.remove(0));
        }
    }
    /// Explica que falta permissão e oferece abrir de novo com ela. `tried`: algo acabou de ser negado.
    fn ask_admin(&mut self, d: &mut Desk<Self>, tried: bool) {
        if self.admin {
            let _ = d.ask(tr!("O Windows não deixa"), tr!("Nem o administrador pode mudar esta chave: ela é do próprio Windows ou de outro programa."), vec![Reply { text: tr!("Fechar"), tone: Tone::Accent, act: None }]);
            return;
        }
        let mut s = if tried { tr!("O Windows só deixa um administrador mudar esta chave. Nada foi mudado.") } else { tr!("Um administrador pode mudar também as chaves que valem para todo o computador.") }.to_string();
        s += "\n\n";
        s += tr!("O programa abre de novo nesta mesma chave, depois que você confirmar para o Windows.");
        if !self.undo.is_empty() {
            s += " ";
            s += tr!("O que foi feito nesta janela não poderá mais ser desfeito com Ctrl+Z.");
        }
        let _ = d.ask(tr!("Precisa de um administrador"), s, vec![Reply { text: tr!("Reabrir como administrador"), tone: Tone::Accent, act: Some(Act::Admin) }, Reply { text: tr!("Agora não"), tone: Tone::Plain, act: None }]);
    }
    fn import(&mut self, d: &mut Desk<Self>, p: PathBuf) {
        let reg = self.reg.clone();
        self.work(d, tr!("Lendo o arquivo…"), move |_| {
            let raw = std::fs::metadata(&p).ok().filter(|m| m.len() < 256 << 20).and_then(|_| std::fs::read(&p).ok());
            let plan = raw.and_then(|b| file::read(&b)).map(|s| file::plan(&*reg, s, MOST));
            Done::Planned(p, plan)
        });
    }
    fn open_form(&mut self, d: &mut Desk<Self>, f: Form) {
        if self.form.is_none() {
            self.roll = d.unrolled();
        }
        self.form = Some(f);
        d.paint();
    }
    fn halt_seek(&mut self) {
        if let Some(s) = self.seek.take() {
            s.store(true, Ordering::Relaxed);
        }
        self.turn += 1;
    }
    fn start_seek(&mut self, d: &mut Desk<Self>) {
        let text = self.quest.string().trim().to_string();
        if text.is_empty() || !self.on.contains(&true) {
            return d.say(if text.is_empty() { tr!("Escreva o que procurar") } else { tr!("Escolha onde procurar: chaves, valores ou dados") });
        }
        self.halt_seek();
        self.asked = text.clone();
        (self.hits, self.hit, self.found.top, self.spot) = (vec![], None, 0.0, String::new());
        let stop = Arc::new(AtomicBool::new(false));
        self.seek = Some(stop.clone());
        let q = Quest { text, on: self.on, from: self.here.then(|| self.at.clone()) };
        let (reg, tx, bell, turn) = (self.reg.clone(), self.tx.clone(), d.bell(), self.turn);
        std::thread::spawn(move || {
            // Aos poucos, mas sem uma mensagem para cada chave.
            let bag = RefCell::new((vec![], Instant::now()));
            let whole = find::go(&*reg, &q, &stop, |h| bag.borrow_mut().0.push(h), |k| {
                let mut b = bag.borrow_mut();
                if b.1.elapsed() > Duration::from_millis(if b.0.is_empty() { 200 } else { 60 }) {
                    let _ = tx.send(Done::Hits(turn, std::mem::take(&mut b.0), k.full()));
                    bell();
                    b.1 = Instant::now();
                }
            });
            let _ = tx.send(Done::Hits(turn, bag.into_inner().0, String::new()));
            let _ = tx.send(Done::Sought(turn, whole));
            bell();
        });
        self.status(d);
    }
    fn go_hit(&mut self, d: &mut Desk<Self>, i: usize) {
        let Some(h) = self.hits.get(i).cloned() else { return };
        self.hit = Some(i);
        self.found.show(i as f32 * FOUND, FOUND);
        self.go_val(d, &h.key, h.val.as_deref());
    }
    /// F3: o próximo achado; sem busca feita, começa uma.
    fn next_hit(&mut self, d: &mut Desk<Self>, back: bool) -> Result<()> {
        if !self.finding || self.asked != self.quest.string().trim() || self.asked.is_empty() {
            if self.quest.is_empty() || !self.finding {
                return if self.finding { Ok(()) } else { self.act(d, Act::Find) };
            }
            self.start_seek(d);
            return Ok(());
        }
        let n = self.hits.len();
        if n == 0 {
            d.say(if self.seek.is_some() { tr!("Ainda procurando") } else { tr!("Nada encontrado") });
            return Ok(());
        }
        let i = match (self.hit, back) {
            (None, _) => 0,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        self.go_hit(d, i);
        Ok(())
    }
    fn line(&self) -> Option<&Line> {
        self.lines.get(self.sel)
    }
    /// Se as ações valem para o valor escolhido, e não para a chave.
    fn on_val(&self) -> bool {
        self.focus == Focus::Vals && self.line().is_some_and(|l| l.val.is_some())
    }
    fn copy(&self, d: &mut Desk<Self>, s: &str, said: &'static str) {
        d.say(if ops::put_text(d.hwnd, s).is_ok() { said } else { tr!("Não foi possível copiar. Tente de novo.") });
    }
    fn new_rows(&self) -> Vec<Row<Act>> {
        let mut v = vec![item('\u{E8F4}', tr!("Chave"), "Ctrl+Shift+N", Act::NewKey), Row::Line];
        let names = [tr!("Texto"), tr!("Texto expansível"), tr!("Várias linhas"), "DWORD (32 bits)", "QWORD (64 bits)", tr!("Binário")];
        v.extend(NEW.iter().zip(names).map(|(k, n)| item(if matches!(*k, SZ | EXPAND | MULTI) { '\u{E8D2}' } else { '\u{E8EF}' }, n, "", Act::NewVal(*k))));
        v
    }
    fn key_menu(&mut self, d: &mut Desk<Self>, at: (f32, f32)) -> Result<()> {
        let inner = !self.at.path.is_empty();
        let star = self.favs.contains(&self.at);
        d.menu(
            at,
            &[
                item('\u{E8F4}', tr!("Nova chave"), "Ctrl+Shift+N", Act::NewKey),
                item('\u{E710}', tr!("Novo valor"), "Ctrl+N", Act::New),
                Row::Line,
                item('\u{E8C8}', tr!("Copiar o nome"), "", Act::CopyName),
                item('\u{E8C8}', tr!("Copiar o caminho"), "Ctrl+C", Act::CopyPath),
                item(if star { '\u{E735}' } else { '\u{E734}' }, if star { tr!("Tirar dos favoritos") } else { tr!("Pôr nos favoritos") }, "Ctrl+D", Act::Star),
                item('\u{E898}', tr!("Exportar"), "Ctrl+E", Act::Export),
                Row::Line,
                only(inner, item('\u{E8AC}', tr!("Mudar o nome"), "F2", Act::Rename)),
                Row::Item(Item { icon: '\u{E74D}', text: tr!("Apagar"), keys: "Del", act: Act::Delete, on: inner, red: true }),
            ],
        )
    }
    fn val_menu(&mut self, d: &mut Desk<Self>, at: (f32, f32)) -> Result<()> {
        let has = self.on_val();
        let named = has && self.line().is_some_and(|l| !l.name().is_empty());
        d.menu(
            at,
            &[
                item('\u{E70F}', tr!("Editar"), "Enter", Act::Edit),
                only(has, item('\u{E8EF}', tr!("Editar em bytes"), "Ctrl+B", Act::EditBytes)),
                Row::Line,
                only(has, item('\u{E8C8}', tr!("Copiar o dado"), "Ctrl+C", Act::CopyData)),
                only(named, item('\u{E8C8}', tr!("Copiar o nome"), "", Act::CopyName)),
                item('\u{E8C8}', tr!("Copiar o caminho"), "Ctrl+Shift+C", Act::CopyPath),
                Row::Line,
                item('\u{E710}', tr!("Novo valor"), "Ctrl+N", Act::New),
                only(named, item('\u{E8AC}', tr!("Mudar o nome"), "F2", Act::Rename)),
                Row::Item(Item { icon: '\u{E74D}', text: tr!("Apagar"), keys: "Del", act: Act::Delete, on: has, red: true }),
            ],
        )
    }

    /// Os favoritos e a árvore. Com a janela de dentro aberta não há onde clicar.
    fn draw_tree(&mut self, p: &Painter, pal: &Palette, w: f32, mut ui: Option<&mut Ui<Act>>) {
        let mut y = 0.0;
        let w = w - 8.0;
        let here = self.focus == Focus::Tree && self.form.is_none();
        let fold = |p: &Painter, r: Rect, open: bool| p.icon(if open { '\u{E70D}' } else { '\u{E76C}' }, r, 9.0, pal.dim);
        if !self.favs.is_empty() {
            let r = rect(0.0, 0.0, w, LINE);
            fold(p, rect(4.0, 0.0, 20.0, LINE), self.favs_open);
            p.text(tr!("Favoritos"), rect(28.0, 0.0, w - 32.0, LINE), style(12.0, 600, pal.dim, Align::Left));
            if let Some(ui) = &mut ui {
                ui.hit(r, Act::Favs);
            }
            y += LINE;
            for (i, k) in self.favs.iter().enumerate().filter(|_| self.favs_open) {
                let r = rect(0.0, y, w, LINE);
                p.icon('\u{E735}', rect(22.0, y, 22.0, LINE), 12.0, pal.accent);
                let long = p.measure(k.name(), 13.0, 450).min(w - 56.0);
                p.text(k.name(), rect(50.0, y, long + 1.0, LINE), style(13.0, 450, pal.text, Align::Left));
                let from = k.parent().map(|k| tail(p, &k, 11.5, w - long - 68.0)).unwrap_or_default();
                p.text(&from, rect(60.0 + long, y, w - long - 66.0, LINE), style(11.5, 400, pal.dim, Align::Left));
                if let Some(ui) = &mut ui {
                    ui.hit(r, Act::Fav(i));
                }
                y += LINE;
            }
            p.fill(rect(6.0, y + 4.5, w - 12.0, 1.0), 0.0, pal.line);
            y += 10.0;
        }
        for i in self.tree.rows.clone() {
            let r = rect(0.0, y, w, LINE);
            y += LINE;
            if !p.sees(r) {
                continue;
            }
            let (deep, shut) = self.tree.look(i, &*self.reg);
            let n = &self.tree.nodes[i];
            let on = n.key == self.at;
            if on {
                p.fill(r.inset(0.0, 1.0), 9.0, if here { pal.accent.alpha(0.22) } else { pal.raised });
            }
            let x = 4.0 + n.depth as f32 * 16.0;
            if deep {
                fold(p, rect(x, r.y, 20.0, LINE), n.open);
            }
            let ink = if shut { pal.faint } else { pal.text };
            p.icon(if shut { '\u{E72E}' } else if n.open { '\u{E838}' } else { '\u{E8B7}' }, rect(x + 20.0, r.y, 22.0, LINE), 13.0, if shut { pal.faint } else if on { pal.accent } else { pal.dim });
            p.text(n.key.name(), rect(x + 47.0, r.y, w - x - 52.0, LINE), style(13.0, if n.depth == 0 { 600 } else { 450 }, ink, Align::Left));
            if let Some(ui) = &mut ui {
                ui.hit(r.inset(0.0, 1.0), Act::Pick(i));
                if deep {
                    ui.still(rect(x - 4.0, r.y, 26.0, LINE), Act::Toggle(i));
                }
            }
        }
    }
    fn draw_vals(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        ui.card(p, c);
        if let Some(e) = self.shut {
            let y = c.cy() - 78.0;
            p.icon('\u{E72E}', rect(c.x, y, c.w, 40.0), 30.0, pal.faint);
            let gone = e == Oops::Missing;
            p.text(if gone { tr!("Esta chave não existe mais") } else { tr!("Sem permissão para ler esta chave") }, rect(c.x + 16.0, y + 48.0, c.w - 32.0, 26.0), style(16.0, 650, pal.text, Align::Center));
            let s = if gone { "" } else if self.admin { tr!("Nem o administrador pode ver o que há aqui.") } else { tr!("Talvez um administrador possa. Algumas chaves o Windows não mostra a ninguém.") };
            p.text(s, rect(c.x + 24.0, y + 76.0, c.w - 48.0, 40.0), TextStyle { wrap: true, ..style(13.0, 450, pal.dim, Align::Center) });
            if !gone && !self.admin {
                let w = p.measure(tr!("Reabrir como administrador"), 13.0, 600) + 36.0;
                ui.button(p, rect(c.cx() - w / 2.0, y + 124.0, w, 36.0), tr!("Reabrir como administrador"), Tone::Plain, Act::AskAdmin);
            }
            return;
        }
        let (x, w) = (c.x + 12.0, c.w - 24.0);
        let kw = 108.0;
        let nw = ((w - kw - 34.0) * 0.4).round();
        let cols = [(x + 34.0, nw - 10.0), (x + 34.0 + nw, kw - 8.0), (x + 34.0 + nw + kw, w - 34.0 - nw - kw - 10.0)];
        for (s, (x, w)) in [tr!("Nome"), tr!("Tipo"), tr!("Dado")].into_iter().zip(cols) {
            p.text(s, rect(x, c.y + 2.0, w, HEAD - 4.0), style(12.0, 600, pal.dim, Align::Left));
        }
        p.fill(rect(c.x + 12.0, c.y + HEAD - 1.0, c.w - 24.0, 1.0), 0.0, pal.line);
        let v = rect(c.x + 6.0, c.y + HEAD + 2.0, c.w - 12.0, c.h - HEAD - 8.0);
        let from = self.vals.place(v, self.lines.len() as f32 * ROW);
        p.clip(v);
        let here = self.focus == Focus::Vals && self.form.is_none();
        for i in (from / ROW) as usize..self.lines.len().min(((from + v.h) / ROW) as usize + 1) {
            let l = &self.lines[i];
            let r = rect(v.x, v.y + i as f32 * ROW - from + 1.0, v.w - 8.0, ROW - 2.0);
            if i == self.sel {
                p.fill(r, 9.0, if here { pal.accent.alpha(0.22) } else { pal.raised });
            }
            let first = l.name().is_empty();
            badge(p, &pal, rect(x, r.y, 28.0, r.h), l.val.as_ref().map_or(SZ, |v| v.kind));
            p.text(if first { tr!("(Padrão)") } else { l.name() }, rect(cols[0].0, r.y, cols[0].1, r.h), style(13.0, 550, if first { pal.dim } else { pal.text }, Align::Left));
            p.text(&l.kind, rect(cols[1].0, r.y, cols[1].1, r.h), style(12.0, 450, pal.dim, Align::Left));
            p.text(&l.shown, rect(cols[2].0, r.y, cols[2].1, r.h), style(13.0, 450, if l.val.is_none() { pal.faint } else { pal.text }, Align::Left));
            // Só a parte à vista se clica.
            let (a, b) = (r.y.max(v.y), r.bottom().min(v.bottom()));
            if self.form.is_none() && b > a {
                ui.hit(rect(r.x, a, r.w, b - a), Act::Val(i));
            }
        }
        p.unclip();
        self.vals.rail(p, ui, Act::Rail(0));
    }
    fn draw_find(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        ui.card(p, c);
        let (x, w) = (c.x + 12.0, c.w - 24.0);
        let on = self.focus == Focus::Quest && self.form.is_none();
        let running = self.seek.is_some();
        self.quest_x = ui.field(p, rect(x, c.y + 10.0, w - 152.0, 36.0), '\u{E721}', tr!("Procurar no Registro"), &self.quest, on, Act::Quest);
        ui.button(p, rect(x + w - 144.0, c.y + 10.0, 104.0, 36.0), if running { tr!("Parar") } else { tr!("Procurar") }, if running { Tone::Plain } else { Tone::Accent }, if running { Act::Stop } else { Act::Seek });
        ui.icon(p, rect(x + w - 34.0, c.y + 11.0, 34.0, 34.0), '\u{E711}', false, tr!("Fechar (Esc)"), Act::CloseFind);
        let mut cx = x;
        for (s, on, a) in [(tr!("Chaves"), self.on[0], Act::On(0)), (tr!("Nomes"), self.on[1], Act::On(1)), (tr!("Dados"), self.on[2], Act::On(2)), (tr!("Só nesta chave"), self.here, Act::Here)] {
            if a == Act::Here {
                p.fill(rect(cx + 3.0, c.y + 58.0, 1.0, 16.0), 0.0, pal.line);
                cx += 10.0;
            }
            let r = rect(cx, c.y + 53.0, p.measure(s, 12.0, 600) + 22.0, 26.0);
            p.fill(r, 13.0, if on { pal.accent.alpha(0.24) } else { pal.well });
            p.stroke(r, 13.0, 1.0, if on { pal.accent.alpha(0.5) } else { pal.line });
            p.text(s, r, style(12.0, 600, if on { pal.text } else { pal.dim }, Align::Center));
            ui.round(r, 14.0, a);
            cx += r.w + 6.0;
        }
        let n = self.hits.len();
        let some = count(n, tr!("1 achado"), |n| tr!("{} achados", n));
        let s = match (running, n) {
            _ if self.asked.is_empty() => String::new(),
            (true, _) => format!("{some} · {}", self.spot),
            (false, n) if n >= find::FULL => tr!("Parou em {} achados", n),
            (false, _) if self.whole => some,
            _ => tr!("{}, busca parada", some),
        };
        if x + w - cx > 70.0 {
            p.text(&s, rect(cx + 6.0, c.y + 53.0, x + w - cx - 6.0, 26.0), style(12.0, 450, pal.dim, Align::Left));
        }
        let v = rect(c.x + 6.0, c.y + 88.0, c.w - 12.0, c.h - 94.0);
        p.fill(rect(c.x + 12.0, c.y + 86.0, c.w - 24.0, 1.0), 0.0, pal.line);
        if n == 0 {
            let s = if self.asked.is_empty() { tr!("Os achados aparecem aqui. F3 vai ao próximo.") } else if running { tr!("Procurando…") } else { tr!("Nada encontrado") };
            p.text(s, v, style(13.0, 450, pal.faint, Align::Center));
            self.found.place(v, 0.0);
            return;
        }
        let from = self.found.place(v, n as f32 * FOUND);
        let here = self.focus == Focus::Hits && self.form.is_none();
        p.clip(v);
        for i in (from / FOUND) as usize..n.min(((from + v.h) / FOUND) as usize + 1) {
            let h = &self.hits[i];
            let r = rect(v.x, v.y + i as f32 * FOUND - from + 1.0, v.w - 8.0, FOUND - 2.0);
            if self.hit == Some(i) {
                p.fill(r, 8.0, if here { pal.accent.alpha(0.22) } else { pal.raised });
            }
            let g = rect(r.x + 6.0, r.y, 28.0, r.h);
            if h.what == Where::Key {
                p.icon('\u{E8B7}', g, 13.0, pal.dim);
            } else {
                badge(p, &pal, g, if h.shown.starts_with("0x") { DWORD } else { SZ });
            }
            let (a, b) = (r.x + 42.0, r.w - 48.0);
            let name = match &h.val {
                Some(v) if v.is_empty() => tr!("(Padrão)"),
                Some(v) => v,
                None => h.key.name(),
            };
            let nw = (b * 0.28).round();
            p.text(name, rect(a, r.y, nw - 10.0, r.h), style(13.0, 550, pal.text, Align::Left));
            let path = if h.what == Where::Key { h.key.parent().unwrap_or(h.key.clone()) } else { h.key.clone() };
            let dw = if h.what == Where::Key { 0.0 } else { (b * 0.3).round() };
            p.text(&h.shown, rect(a + nw, r.y, dw - 10.0, r.h), style(12.5, 450, pal.dim, Align::Left));
            p.text(&tail(p, &path, 12.0, b - nw - dw - 2.0), rect(a + nw + dw, r.y, b - nw - dw, r.h), style(12.0, 450, pal.dim, Align::Left));
            let (t, u) = (r.y.max(v.y), r.bottom().min(v.bottom()));
            if self.form.is_none() && u > t {
                ui.hit(rect(r.x, t, r.w, u - t), Act::Hit(i));
            }
        }
        p.unclip();
        self.found.rail(p, ui, Act::Rail(1));
    }

    fn done(&mut self, d: &mut Desk<Self>, r: Done) {
        match r {
            Done::Hits(t, v, at) if t == self.turn => {
                self.hits.extend(v);
                self.spot = at;
                return self.status(d);
            }
            Done::Sought(t, whole) if t == self.turn => {
                (self.seek, self.whole) = (None, whole);
                return self.status(d);
            }
            Done::Hits(..) | Done::Sought(..) => return,
            _ => self.busy = None,
        }
        self.status(d);
        match r {
            Done::Ran { way, step, back, end } => self.ran(d, way, step, back, end),
            Done::Weighed(k, r) => {
                let step = Step { name: tr!("apagar a chave {}", k.name()), edits: vec![Edit::Drop(k.clone(), r == Err(Oops::Big))] };
                let title = tr!("Apagar a chave {}?", k.name());
                let _ = match r {
                    Ok((ks, vs)) => {
                        let s = if (ks, vs) == (0, 0) { tr!("Ela está vazia.").to_string() } else { tr!("Vão junto {} e {} de dentro dela.", keys(ks), values(vs)) };
                        self.wait = Some(step);
                        d.ask(title, format!("{}\n\n{s} {}", k.full(), tr!("Ctrl+Z traz tudo de volta, e uma cópia fica na pasta de cópias.")), vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::DeleteNow) }, no()])
                    }
                    Err(Oops::Big) => {
                        self.wait = Some(step);
                        // Enter aqui não apaga.
                        d.ask(title, format!("{}\n\n{}", k.full(), tr!("Ela é grande demais para guardar: se apagar, não dá para desfazer e não fica cópia. Se puder precisar dela, exporte antes.")), vec![no(), Reply { text: tr!("Apagar sem volta"), tone: Tone::Red, act: Some(Act::DeleteNow) }])
                    }
                    Err(Oops::Denied) => {
                        self.ask_admin(d, true);
                        Ok(())
                    }
                    Err(e) => d.ask(tr!("Não deu para {}", step.name), why(e), vec![Reply { text: tr!("Fechar"), tone: Tone::Accent, act: None }]),
                };
            }
            Done::Exported(p, r) => match r {
                Ok((n, shut)) => {
                    let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    if shut == 0 {
                        d.say(tr!("{} em {}", keys(n), name));
                    } else {
                        let _ = d.ask(tr!("Exportado, com faltas"), format!("{} {}", tr!("{} em {}.", keys(n), name), tr!("Sem permissão para ler, ficaram de fora: {}.", keys(shut))), vec![Reply { text: tr!("Fechar"), tone: Tone::Accent, act: None }]);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => d.say(tr!("Parado. Nenhum arquivo foi gravado.")),
                Err(_) => d.say(tr!("Não foi possível gravar o arquivo")),
            },
            Done::Planned(p, Some(plan)) => self.open_form(d, Form::import(&p, plan)),
            Done::Planned(p, None) => {
                let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let _ = d.ask(tr!("Não é um arquivo do Registro"), tr!("Não foi possível ler {} como um arquivo .reg. Nada foi mudado.", name), vec![Reply { text: tr!("Fechar"), tone: Tone::Accent, act: None }]);
            }
            _ => {}
        }
    }
    fn export(&mut self, d: &mut Desk<Self>, p: PathBuf, k: Key) {
        let reg = self.reg.clone();
        self.work(d, tr!("Exportando… Esc para"), move |halt| {
            // Só troca o arquivo de antes quando o novo está inteiro.
            let half = p.with_extension("reg.parcial");
            let r = std::fs::File::create(&half).and_then(|f| {
                let mut f = std::io::BufWriter::with_capacity(1 << 18, f);
                let n = file::export(&*reg, &k, &mut f, halt)?;
                f.into_inner().map_err(|e| e.into_error())?.sync_all()?;
                std::fs::rename(&half, &p)?;
                Ok(n)
            });
            if r.is_err() {
                let _ = std::fs::remove_file(&half);
            }
            Done::Exported(p, r)
        });
    }
    /// Começa a escrever o nome do que se procura na lista e vai até ele.
    fn leap(&mut self, d: &mut Desk<Self>, c: char) {
        if self.typed.0.elapsed() > Duration::from_millis(900) {
            self.typed.1.clear();
        }
        self.typed.0 = Instant::now();
        self.typed.1.extend(c.to_lowercase());
        let word = self.typed.1.clone();
        // A primeira letra passa para o seguinte; as outras continuam no mesmo.
        let skip = (word.chars().count() == 1) as usize;
        if self.focus == Focus::Vals {
            let n = self.lines.len();
            if let Some(i) = (0..n).map(|j| (self.sel + skip + j) % n).find(|i| low(self.lines[*i].name()).starts_with(&word)) {
                self.sel = i;
                self.vals.show(i as f32 * ROW, ROW);
            }
        } else if let Some(at) = self.tree.row(&self.at) {
            let n = self.tree.rows.len();
            let key = |i: usize| &self.tree.nodes[self.tree.rows[i]].key;
            if let Some(k) = (0..n).map(|j| (at + skip + j) % n).find(|i| low(key(*i).name()).starts_with(&word)).map(|i| key(i).clone()) {
                self.go(d, &k, true);
            }
        }
    }
    fn tree_key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) {
        let Some(at) = self.tree.row(&self.at) else { return };
        let i = self.tree.rows[at];
        let (deep, _) = self.tree.look(i, &*self.reg);
        let (open, last) = (self.tree.nodes[i].open, self.tree.rows.len() - 1);
        let page = ((self.tree_room(d.size).h / LINE) as usize).max(2) - 1;
        let to = match k {
            VK_UP => at.saturating_sub(1),
            VK_DOWN => (at + 1).min(last),
            VK_PRIOR => at.saturating_sub(page),
            VK_NEXT => (at + page).min(last),
            VK_HOME => 0,
            VK_END => last,
            VK_RIGHT if open => (at + 1).min(last),
            VK_LEFT if !open => {
                if let Some(p) = self.at.parent() {
                    self.go(d, &p, true);
                }
                return;
            }
            VK_RETURN | VK_SPACE | VK_RIGHT | VK_LEFT => {
                if deep {
                    self.tree.set_open(i, !open, &*self.reg);
                }
                return d.paint();
            }
            _ => return,
        };
        let k = self.tree.nodes[self.tree.rows[to]].key.clone();
        self.go(d, &k, true);
    }
    fn list_key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) {
        let hits = self.focus == Focus::Hits;
        let (n, at, r, h) = if hits { (self.hits.len(), self.hit.unwrap_or(0), &self.found, FOUND) } else { (self.lines.len(), self.sel, &self.vals, ROW) };
        if n == 0 {
            return;
        }
        let page = ((r.room.h / h) as usize).max(2) - 1;
        let to = match k {
            VK_UP => at.saturating_sub(1),
            VK_DOWN if hits && self.hit.is_none() => 0,
            VK_DOWN => at + 1,
            VK_PRIOR => at.saturating_sub(page),
            VK_NEXT => at + page,
            VK_HOME => 0,
            VK_END => n - 1,
            _ => return,
        }
        .min(n - 1);
        if hits {
            self.go_hit(d, to);
        } else {
            self.sel = to;
            self.vals.show(to as f32 * ROW, ROW);
        }
        d.paint();
    }
}

/// Na versão de teste, tudo fica em outra pasta.
const FOLDER: &str = if cfg!(debug_assertions) { "Smooth Registry Teste" } else { "Smooth Registry" };

impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothRegistry", name: "Registro", folder: FOLDER, icon: '\u{E8F1}', size: (1080.0, 700.0), min: (720.0, 440.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, rx) = channel();
        let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
        let start = sys::start(&args);
        let saved = d.saved("chave").and_then(Key::parse).unwrap_or(Key::root(0));
        // Dentro de um caminho nunca há duas barras seguidas.
        let favs = d.saved("favoritos").unwrap_or("").split("\\\\").filter_map(Key::parse).collect();
        let mut s = App {
            reg: store::open(),
            tree: Tree::new(),
            at: Key::root(0),
            lines: vec![],
            kids: 0,
            shut: None,
            sel: 0,
            focus: Focus::Tree,
            vals: Roll::default(),
            path: Field::default(),
            path_x: 0.0,
            hist: vec![],
            step: 0,
            favs,
            favs_open: d.saved("fechados") != Some("1"),
            undo: vec![],
            redo: vec![],
            form: None,
            roll: 0.0,
            k: d.k,
            finding: false,
            quest: Field::default(),
            quest_x: 0.0,
            on: [true; 3],
            here: false,
            asked: String::new(),
            hits: vec![],
            hit: None,
            found: Roll::default(),
            seek: None,
            turn: 0,
            spot: String::new(),
            whole: true,
            busy: None,
            halt: Arc::default(),
            wait: None,
            split: d.saved("divisa").and_then(|s| s.parse().ok()).unwrap_or(330.0),
            held: false,
            last: (Instant::now(), Act::Nothing),
            typed: (Instant::now(), String::new()),
            admin: sys::elevated(),
            dir: shell::folder(FOLDER).unwrap_or_default().join(tr!("Cópias")),
            tx,
            rx,
        };
        let key = if let sys::Start::Key(k) = &start { k.clone() } else { saved };
        s.go(d, &key, true);
        // A raiz aberta mostra por onde começar.
        if s.at.path.is_empty() {
            s.tree.set_open(s.at.root, true, &*s.reg);
        }
        if let sys::Start::File(p) = start {
            s.import(d, p);
        } else if matches!(start, sys::Start::Nothing) {
            d.hush();
        }
        win::accept(d.hwnd);
        Ok(s)
    }
    fn placed(&mut self, d: &mut Desk<Self>, _: bool) -> Result<()> {
        d.free = 200.0;
        self.k = d.k;
        Ok(())
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, b, size) = (ui.pal, ui.bar, ui.size);
        let y = b.cy() - 17.0;
        let free = self.form.is_none();
        let mut x = b.right();
        for (g, on, tip, a) in [
            ('\u{E712}', true, tr!("Mais"), Act::More),
            ('\u{E721}', true, tr!("Procurar (Ctrl+F)"), Act::Find),
            ('\u{E710}', true, tr!("Novo (Ctrl+N)"), Act::New),
            ('\u{E7A6}', !self.redo.is_empty(), tr!("Refazer (Ctrl+Y)"), Act::Redo),
            ('\u{E7A7}', !self.undo.is_empty(), tr!("Desfazer (Ctrl+Z)"), Act::Undo),
        ] {
            x -= 37.0;
            let r = rect(x, y, 34.0, 34.0);
            if on && free {
                ui.icon(p, r, g, a == Act::Find && self.finding, tip, a);
            } else {
                p.icon(g, r, 14.0, if on { pal.text } else { pal.faint });
            }
        }
        let y = BAR + 4.0;
        let more = self.step + 1 < self.hist.len();
        for (i, (g, on, tip, a)) in [('\u{E72B}', self.step > 0, tr!("Voltar"), Act::Back), ('\u{E72A}', more, tr!("Avançar"), Act::Next), ('\u{E74A}', !self.at.path.is_empty(), tr!("Subir uma chave"), Act::Up)].into_iter().enumerate() {
            let r = rect(PAD + i as f32 * 37.0, y + 2.0, 34.0, 34.0);
            if on && free {
                ui.icon(p, r, g, false, tip, a);
            } else {
                p.icon(g, r, 14.0, if on { pal.text } else { pal.faint });
            }
        }
        let r = rect(PAD + 114.0, y, size.0 - PAD * 2.0 - 114.0 - 40.0, 38.0);
        self.path_x = ui.field(p, r, '\u{E8F1}', tr!("Cole aqui o caminho de uma chave"), &self.path, self.focus == Focus::Path && free, Act::Path);
        let star = self.favs.contains(&self.at);
        ui.icon(p, rect(size.0 - PAD - 34.0, y + 2.0, 34.0, 34.0), if star { '\u{E735}' } else { '\u{E734}' }, star, if star { tr!("Tirar dos favoritos (Ctrl+D)") } else { tr!("Pôr nos favoritos (Ctrl+D)") }, Act::Star);

        let c = self.tree_card(size);
        ui.card(p, c);
        let (v, f) = self.right(size);
        self.draw_vals(p, ui, v);
        if let Some(f) = f {
            self.draw_find(p, ui, f);
        }
        p.fill(rect(c.right() + 3.0, c.cy() - 14.0, 2.0, 28.0), 1.0, pal.faint.alpha(pal.faint.a * 0.6));
        ui.drag(rect(c.right() + 0.5, c.y, 7.0, c.h), Act::Split);
        if let Some(mut f) = self.form.take() {
            // A parte que rola fica por cima do desenho: com a janela de dentro aberta, a árvore é pintada aqui.
            let r = self.tree_room(size);
            let top = (self.roll * self.k).round() / self.k;
            p.clip(r);
            let tall = self.before() + self.tree.rows.len() as f32 * LINE;
            self.form = Some(f);
            p.inner(rect(r.x, r.y - top, r.w, tall), |p| self.draw_tree(p, &pal, r.w, None));
            p.unclip();
            f = self.form.take().expect("posta logo acima");
            ui.caret = None;
            f.draw(p, ui, self.admin);
            self.form = Some(f);
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        self.form.is_none().then(|| (self.tree_room(size), self.before() + self.tree.rows.len() as f32 * LINE))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w) = (ui.pal, ui.size.0);
        self.draw_tree(p, &pal, w, Some(ui));
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        let s = &d.gfx.shared;
        match a {
            Act::Split => self.split = (at.0 - PAD - 4.0).clamp(200.0, (d.size.0 - 380.0).max(200.0)),
            Act::Rail(0) => self.vals.drag(at.1, end),
            Act::Rail(1) => self.found.drag(at.1, end),
            Act::Rail(_) => {
                if let Some(Form { body: Body::Plan { roll, .. }, .. }) = &mut self.form {
                    roll.drag(at.1, end);
                }
            }
            Act::Path | Act::Quest => {
                let first = self.focus != if a == Act::Path { Focus::Path } else { Focus::Quest };
                let (f, x) = if a == Act::Path { (&mut self.path, self.path_x) } else { (&mut self.quest, self.quest_x) };
                let n = s.char_at(&f.string(), 13.0, 400, at.0 - x);
                if self.held && f.caret != n {
                    f.caret = n;
                } else if !self.held {
                    f.mark(n, n);
                    // O primeiro clique no caminho marca tudo, pronto para colar outro.
                    if first && a == Act::Path {
                        f.mark_all();
                    }
                }
                self.focus = if a == Act::Path { Focus::Path } else { Focus::Quest };
                self.held = !end;
            }
            Act::FormName | Act::FormData => {
                if let Some(f) = &mut self.form {
                    f.drag(d, a == Act::FormName, at, end);
                }
            }
            _ => {}
        }
        if self.focus != Focus::Path {
            self.tell();
        }
        d.paint();
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        d.paint();
        let twice = self.last.1 == a && self.last.0.elapsed() < Duration::from_millis(500);
        self.last = (Instant::now(), if twice { Act::Nothing } else { a });
        if self.focus == Focus::Path && a != Act::Path {
            self.focus = Focus::Tree;
            self.tell();
        }
        let busy = self.busy.is_some();
        match a {
            Act::Back | Act::Next => {
                let i = if a == Act::Back { self.step.checked_sub(1) } else { Some(self.step + 1) };
                if let Some((i, k)) = i.and_then(|i| Some((i, self.hist.get(i)?.clone()))) {
                    self.step = i;
                    self.go(d, &k, false);
                }
            }
            Act::Up => {
                if let Some(k) = self.at.parent() {
                    self.go(d, &k, true);
                }
            }
            Act::Path => {
                self.focus = Focus::Path;
                self.path.mark_all();
            }
            Act::Star => {
                let had = self.favs.len();
                self.favs.retain(|k| *k != self.at);
                if self.favs.len() == had {
                    self.favs.push(self.at.clone());
                    self.favs_open = true;
                }
                d.store();
            }
            Act::Favs => {
                self.favs_open = !self.favs_open;
                d.store();
            }
            Act::Fav(i) => {
                self.focus = Focus::Tree;
                if let Some(k) = self.favs.get(i).cloned() {
                    self.go(d, &k, true);
                }
            }
            Act::Unfav(i) => {
                if i < self.favs.len() {
                    self.favs.remove(i);
                    d.store();
                }
            }
            Act::Undo | Act::Redo if !busy => {
                let (from, way) = if a == Act::Undo { (&mut self.undo, Way::Undo) } else { (&mut self.redo, Way::Redo) };
                if let Some(s) = from.pop() {
                    let copy = s.edits.iter().any(|e| matches!(e, Edit::Drop(..)));
                    self.run(d, way, s, copy);
                }
            }
            Act::New => {
                let rows = self.new_rows();
                return d.menu(d.mouse.filter(|m| m.1 > BAR).unwrap_or((d.size.0 - 400.0, BAR - 6.0)), &rows);
            }
            Act::NewKey if self.shut.is_none() => self.open_form(d, Form::new_key(&*self.reg, self.at.clone())),
            Act::NewVal(k) if self.shut.is_none() => self.open_form(d, Form::new_val(&*self.reg, self.at.clone(), k)),
            Act::NewKey | Act::NewVal(_) => self.ask_admin(d, true),
            Act::Find => {
                if self.finding && self.focus == Focus::Quest {
                    return self.act(d, Act::CloseFind);
                }
                (self.finding, self.focus) = (true, Focus::Quest);
                self.quest.mark_all();
            }
            Act::CloseFind => {
                self.halt_seek();
                (self.finding, self.focus) = (false, Focus::Tree);
                self.status(d);
            }
            Act::Quest => self.focus = Focus::Quest,
            Act::On(i) => self.on[i] = !self.on[i],
            Act::Here => self.here = !self.here,
            Act::Seek => self.start_seek(d),
            Act::Stop => {
                self.halt_seek();
                self.whole = false;
                self.status(d);
            }
            Act::Hit(i) => {
                self.focus = Focus::Hits;
                self.go_hit(d, i);
            }
            Act::More => {
                return d.menu(
                    (d.size.0 - 290.0, BAR - 6.0),
                    &[
                        item('\u{E896}', tr!("Importar um arquivo .reg"), "Ctrl+O", Act::Import),
                        item('\u{E898}', tr!("Exportar esta chave"), "Ctrl+E", Act::Export),
                        item('\u{E8B7}', tr!("Abrir a pasta de cópias"), "", Act::Copies),
                        Row::Line,
                        item('\u{E72C}', tr!("Atualizar"), "F5", Act::Refresh),
                        only(!self.admin, item('\u{E7EF}', tr!("Reabrir como administrador"), "", Act::AskAdmin)),
                    ],
                );
            }
            Act::Import if !busy => d.modal(
                |h| pick::open(h, &[(tr!("Arquivos do Registro"), "*.reg")]),
                |s, d, v| {
                    if let Some(p) = v.into_iter().next() {
                        s.import(d, p);
                    }
                    Ok(())
                },
            ),
            Act::Export if !busy && self.shut.is_none() => {
                let k = self.at.clone();
                let name: String = k.name().chars().filter(|c| ops::allowed(*c)).take(80).collect();
                d.modal(
                    move |h| pick::save(h, &[(tr!("Arquivos do Registro"), "*.reg")], "reg", &format!("{name}.reg")),
                    |s, d, p| {
                        if let Some(p) = p {
                            s.export(d, p, k);
                        }
                        Ok(())
                    },
                );
            }
            Act::Refresh => {
                self.tree.refresh(&*self.reg);
                let k = self.at.clone();
                self.go(d, &k, true);
            }
            Act::Copies => {
                let _ = std::fs::create_dir_all(&self.dir);
                if ops::pretend() {
                    d.say(self.dir.display().to_string());
                } else {
                    ops::open_in("Files", &self.dir);
                }
            }
            Act::AskAdmin => self.ask_admin(d, false),
            Act::Admin => {
                let arg = match &self.form {
                    Some(Form { body: Body::Plan { arg, .. }, .. }) => arg.clone(),
                    _ => self.at.full(),
                };
                d.modal(
                    move |h| sys::elevate(h, &arg),
                    |_, d, ok| {
                        if ok {
                            d.quit();
                        } else {
                            d.say(tr!("Não abriu como administrador"));
                        }
                        Ok(())
                    },
                );
            }
            Act::Pick(i) | Act::Toggle(i) => {
                self.focus = Focus::Tree;
                let Some(n) = self.tree.nodes.get(i) else { return Ok(()) };
                let (k, open) = (n.key.clone(), n.open);
                if twice || matches!(a, Act::Toggle(_)) {
                    self.tree.set_open(i, !open, &*self.reg);
                    // Fechar por cima de onde se está leva para a chave fechada.
                    if open && self.at != k && self.at.within(&k) {
                        self.go(d, &k, true);
                    }
                } else {
                    self.go(d, &k, true);
                }
            }
            Act::Val(i) => {
                (self.focus, self.sel) = (Focus::Vals, i.min(self.lines.len().saturating_sub(1)));
                if twice {
                    return self.act(d, Act::Edit);
                }
            }
            Act::Edit | Act::EditBytes => {
                let Some(l) = self.line() else { return Ok(()) };
                let v = l.val.clone().unwrap_or(Val { name: String::new(), kind: SZ, data: pack("") });
                if v.kind == LINK {
                    d.say(tr!("Um atalho entre chaves não se edita aqui"));
                } else {
                    self.open_form(d, Form::data(self.at.clone(), &v, a == Act::EditBytes));
                }
            }
            Act::Rename => {
                if self.focus == Focus::Vals {
                    if let Some(v) = self.line().and_then(|l| l.val.clone()).filter(|v| !v.name.is_empty()) {
                        self.open_form(d, Form::val_name(self.at.clone(), v));
                    }
                } else if !self.at.path.is_empty() {
                    self.open_form(d, Form::key_name(self.at.clone()));
                }
            }
            Act::Delete if !busy => {
                if self.on_val() {
                    let Some(l) = self.line() else { return Ok(()) };
                    let name = if l.name().is_empty() { tr!("(Padrão)").to_string() } else { l.name().into() };
                    self.wait = Some(Step { name: tr!("apagar o valor {}", name), edits: vec![Edit::Unset(self.at.clone(), l.name().into())] });
                    return d.ask(tr!("Apagar o valor {}?", name), format!("{}\n\n{}", self.at.full(), tr!("Ctrl+Z desfaz, e uma cópia fica na pasta de cópias.")), vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::DeleteNow) }, no()]);
                }
                if self.focus == Focus::Vals || self.at.path.is_empty() {
                    return Ok(());
                }
                let (reg, k) = (self.reg.clone(), self.at.clone());
                self.work(d, tr!("Vendo o que há na chave…"), move |_| {
                    let r = if reg.may(&k, true) { edit::snapshot(&*reg, &k, MOST).map(|t| t.count()) } else { Err(Oops::Denied) };
                    Done::Weighed(k, r)
                });
            }
            Act::DeleteNow => {
                if let Some(s) = self.wait.take() {
                    self.run(d, Way::Do, s, true);
                }
            }
            Act::CopyName => {
                let s = if self.on_val() { self.line().map_or(String::new(), |l| l.name().into()) } else { self.at.name().to_string() };
                self.copy(d, &s, tr!("Nome copiado"));
            }
            Act::CopyPath => self.copy(d, &self.at.full(), tr!("Caminho copiado")),
            Act::CopyData => {
                if let Some(v) = self.line().and_then(|l| l.val.as_ref()) {
                    self.copy(d, &whole(v.kind, &v.data), tr!("Dado copiado"));
                }
            }
            Act::FormPush => {
                if let Some(Form { body: Body::Bytes(h), .. }) = &mut self.form {
                    h.push = !h.push;
                }
            }
            Act::Base(b) => {
                if let Some(f) = &mut self.form {
                    f.base(b);
                }
            }
            Act::FormCancel => self.form = None,
            Act::Enter => {
                if let Some(f) = &self.form {
                    return self.act(d, f.yes(self.admin).1);
                }
            }
            Act::FormSave if !busy => {
                let Some(f) = &mut self.form else { return Ok(()) };
                match f.save(&*self.reg) {
                    Err(e) => f.wrong = e,
                    Ok((name, edits)) => {
                        let file = matches!(f.body, Body::Plan { .. });
                        self.form = None;
                        if !edits.is_empty() {
                            self.run(d, Way::Do, Step { name, edits }, file);
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let at = |x: i32, y: i32| (x as f32 / d.k, y as f32 / d.k);
        let (ctrl, shift, alt) = (win::held(VK_CONTROL), win::held(VK_SHIFT), win::held(VK_MENU));
        match e {
            Ev::Wake => {
                while let Ok(r) = self.rx.try_recv() {
                    self.done(d, r);
                }
            }
            Ev::Drop => {
                let p = win::dropped().into_iter().find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("reg")));
                if let Some(p) = p.filter(|_| self.form.is_none() && !d.busy()) {
                    self.import(d, p);
                }
            }
            // Outro programa pode ter mudado algo enquanto isso.
            Ev::Active(true) if self.form.is_none() && self.busy.is_none() => {
                self.load();
                self.status(d);
            }
            Ev::Side(back) if self.form.is_none() && !d.busy() => return self.act(d, if back { Act::Back } else { Act::Next }),
            Ev::Wheel(n, x, y) => {
                let (x, y) = at(x, y);
                match &mut self.form {
                    Some(f) => f.wheel(n),
                    None if self.finding && self.found.room.contains(x, y) => self.found.wheel(n),
                    None if self.vals.room.contains(x, y) => self.vals.wheel(n),
                    _ => return Ok(()),
                }
            }
            Ev::Right(x, y) if self.form.is_none() => {
                let (x, y) = at(x, y);
                let r = self.tree_room(d.size);
                if r.contains(x, y) {
                    let y0 = y - r.y + d.unrolled();
                    let up = self.before();
                    if y0 < up {
                        let i = (y0 / LINE) as usize;
                        if i > 0 && i <= self.favs.len() && y0 < up - 10.0 {
                            return d.menu((x, y), &[item('\u{E8B7}', tr!("Abrir"), "", Act::Fav(i - 1)), item('\u{E734}', tr!("Tirar dos favoritos"), "", Act::Unfav(i - 1))]);
                        }
                        return Ok(());
                    }
                    let Some(i) = self.tree.rows.get(((y0 - up) / LINE) as usize).copied() else { return Ok(()) };
                    let k = self.tree.nodes[i].key.clone();
                    self.focus = Focus::Tree;
                    self.go(d, &k, true);
                    return self.key_menu(d, (x, y));
                }
                if self.shut.is_none() && self.vals.room.contains(x, y) {
                    self.focus = Focus::Vals;
                    let i = ((y - self.vals.room.y + self.vals.top) / ROW) as usize;
                    if i < self.lines.len() {
                        self.sel = i;
                        d.paint();
                        return self.val_menu(d, (x, y));
                    }
                    let rows = self.new_rows();
                    return d.menu((x, y), &rows);
                }
                return Ok(());
            }
            Ev::Double(..) => match (&mut self.form, self.focus) {
                (Some(f), _) => f.double(),
                (_, Focus::Path) => self.path.mark_all(),
                (_, Focus::Quest) => self.quest.mark_all(),
                _ => return Ok(()),
            },
            Ev::Char(c) if !ctrl || alt => {
                if let Some(f) = &mut self.form {
                    f.typed(c);
                } else if !c.is_control() {
                    match self.focus {
                        Focus::Path => self.path.insert(&c.to_string()),
                        Focus::Quest => self.quest.insert(&c.to_string()),
                        Focus::Tree | Focus::Vals if c != ' ' || self.typed.0.elapsed() < Duration::from_millis(900) => self.leap(d, c),
                        _ => return Ok(()),
                    }
                }
            }
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                if let Some(f) = &mut self.form {
                    let a = f.key(d, k, ctrl, shift);
                    d.paint();
                    return a.map_or(Ok(()), |a| self.act(d, a));
                }
                let writing = matches!(self.focus, Focus::Path | Focus::Quest);
                let val = self.focus == Focus::Vals;
                let a = match k {
                    VK_LEFT if alt => Act::Back,
                    VK_RIGHT if alt => Act::Next,
                    VK_UP if alt => Act::Up,
                    VK_L if ctrl => Act::Path,
                    VK_F4 => Act::Path,
                    VK_F if ctrl => {
                        self.finding = true;
                        self.focus = Focus::Tree;
                        Act::Find
                    }
                    VK_F3 => return self.next_hit(d, shift),
                    VK_F5 => Act::Refresh,
                    VK_E if ctrl => Act::Export,
                    VK_O if ctrl => Act::Import,
                    VK_D if ctrl => Act::Star,
                    VK_N if ctrl && shift => Act::NewKey,
                    VK_N if ctrl => {
                        let rows = self.new_rows();
                        let (v, _) = self.right(d.size);
                        return d.menu((v.x + 40.0, v.y + HEAD), &rows);
                    }
                    _ if ctrl && !alt && (VK_1.0..=VK_9.0).contains(&k.0) => Act::Fav((k.0 - VK_1.0) as usize),
                    VK_ESCAPE => {
                        if writing && self.focus == Focus::Path {
                            self.focus = Focus::Tree;
                            self.tell();
                        } else if self.busy.is_some() {
                            self.halt.store(true, Ordering::Relaxed);
                        } else if self.seek.is_some() {
                            return self.act(d, Act::Stop);
                        } else if self.finding {
                            return self.act(d, Act::CloseFind);
                        }
                        d.paint();
                        return Ok(());
                    }
                    VK_TAB => {
                        let order: &[Focus] = if self.finding { &[Focus::Tree, Focus::Vals, Focus::Quest, Focus::Hits, Focus::Path] } else { &[Focus::Tree, Focus::Vals, Focus::Path] };
                        let i = order.iter().position(|f| *f == self.focus).unwrap_or(0);
                        self.focus = order[(i + if shift { order.len() - 1 } else { 1 }) % order.len()];
                        self.tell();
                        match self.focus {
                            Focus::Path => self.path.mark_all(),
                            Focus::Quest => self.quest.mark_all(),
                            _ => {}
                        }
                        d.paint();
                        return Ok(());
                    }
                    VK_RETURN if self.focus == Focus::Path => {
                        let k = Key::parse(&self.path.string());
                        match k {
                            Some(k) => {
                                self.focus = Focus::Tree;
                                self.go(d, &k, true);
                            }
                            None => d.say(tr!("Isso não é o caminho de uma chave")),
                        }
                        return Ok(());
                    }
                    VK_RETURN if self.focus == Focus::Quest => Act::Seek,
                    VK_DOWN if self.focus == Focus::Quest && !self.hits.is_empty() => {
                        self.focus = Focus::Hits;
                        let i = self.hit.unwrap_or(0);
                        self.go_hit(d, i);
                        return Ok(());
                    }
                    _ if writing => {
                        let f = if self.focus == Focus::Path { &mut self.path } else { &mut self.quest };
                        if type_in(d, f, k, ctrl, shift, false) {
                            d.paint();
                        }
                        return Ok(());
                    }
                    VK_Z if ctrl && shift => Act::Redo,
                    VK_Z if ctrl => Act::Undo,
                    VK_Y if ctrl => Act::Redo,
                    VK_C if ctrl && val && !shift => Act::CopyData,
                    VK_C if ctrl => Act::CopyPath,
                    VK_B if ctrl && self.on_val() => Act::EditBytes,
                    VK_DELETE if self.focus != Focus::Hits => Act::Delete,
                    VK_F2 if self.focus != Focus::Hits => Act::Rename,
                    VK_RETURN if val => Act::Edit,
                    VK_RETURN if self.focus == Focus::Hits => {
                        self.focus = if self.hit.and_then(|i| self.hits.get(i)).is_some_and(|h| h.val.is_some()) { Focus::Vals } else { Focus::Tree };
                        d.paint();
                        return Ok(());
                    }
                    VK_APPS | VK_F10 if k == VK_APPS || shift => {
                        if val {
                            let r = self.vals.room;
                            return self.val_menu(d, (r.x + 60.0, r.y + (self.sel + 1) as f32 * ROW - self.vals.top));
                        }
                        let r = self.tree_room(d.size);
                        let y = self.before() + (self.tree.row(&self.at).unwrap_or(0) + 1) as f32 * LINE - d.unrolled();
                        return self.key_menu(d, (r.x + 60.0, r.y + y));
                    }
                    _ if ctrl => return Ok(()),
                    _ if self.focus == Focus::Tree => {
                        self.tree_key(d, k);
                        return Ok(());
                    }
                    _ => {
                        self.list_key(d, k);
                        return Ok(());
                    }
                };
                return self.act(d, a);
            }
            _ => return Ok(()),
        }
        d.paint();
        Ok(())
    }
    /// Fechar no meio de uma gravação deixaria metade feita.
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        self.halt.store(true, Ordering::Relaxed);
        if self.busy == Some(tr!("Gravando…")) {
            d.say(tr!("Ainda gravando. Feche daqui a pouco."));
            return false;
        }
        self.halt_seek();
        true
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let favs = self.favs.iter().map(Key::full).collect::<Vec<_>>().join("\\\\");
        vec![("chave", self.at.full()), ("favoritos", favs), ("fechados", (!self.favs_open as u8).to_string()), ("divisa", format!("{:.0}", self.split))]
    }
}

fn main() {
    shell::run::<App>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::tests::{k, val};
    use crate::store::Fake;
    #[test]
    fn guarda_a_copia_antes_de_apagar() {
        let dir = std::env::temp_dir().join(format!("smooth-reg-teste-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = Fake::sample();
        let ed = k("HKCU\\Software\\Exemplo\\Editor");
        let was = edit::snapshot(&f, &ed, MOST).unwrap();
        let step = Step { name: String::new(), edits: vec![Edit::Drop(ed.clone(), false)] };
        let (back, end) = carry_out(&f, &step, Some(&dir));
        assert_eq!((back.len(), end), (1, Ok(())));
        let all: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert!(all.len() == 1 && all[0].file_name().to_string_lossy().ends_with(" Editor.reg"));
        // Só com a cópia já se tem tudo de volta.
        let s = file::read(&std::fs::read(all[0].path()).unwrap()).unwrap();
        edit::run(&f, &s.edits, MOST).1.unwrap();
        assert_eq!(edit::snapshot(&f, &ed, MOST).unwrap(), was);
        // Sem conseguir guardar, nada se apaga.
        let file = all[0].path();
        assert_eq!(carry_out(&f, &step, Some(&file)), (vec![], Err(Oops::Copy)));
        assert!(f.exists(&ed));
        // Criar não apaga nada, e não gera arquivo.
        carry_out(&f, &Step { name: String::new(), edits: vec![Edit::Set(ed, val("novo", SZ, pack("x")))] }, Some(&dir)).1.unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn lista_que_rola() {
        let mut r = Roll::default();
        r.place(rect(0.0, 100.0, 50.0, 100.0), 1000.0);
        r.show(500.0, 30.0);
        assert_eq!(r.top, 430.0);
        r.show(450.0, 30.0);
        assert_eq!(r.top, 430.0);
        r.show(0.0, 30.0);
        assert_eq!(r.top, 0.0);
        r.drag(110.0, false);
        r.drag(500.0, true);
        assert_eq!(r.top, 900.0);
        r.wheel(-120);
        assert_eq!(r.place(rect(0.0, 100.0, 50.0, 100.0), 1000.0), 900.0);
    }
}
