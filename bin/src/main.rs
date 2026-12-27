//! Lixeira: vê, procura, devolve ao lugar e apaga de vez o que foi jogado fora.
#![windows_subsystem = "windows"]
mod fake;
mod list;
mod trash;

use list::{By, List};
use smooth_base::art::{self, Key, Studio};
use smooth_base::field::{Did, Field};
use smooth_base::files::{self, Entry};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{item, ops, style, tr};
use smooth_compose::{Align, Bitmap, Painter};
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;
use trash::{Id, Thing};
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Search,
    Clear,
    Order(By),
    Row(usize),
    Restore,
    Erase,
    Empty,
    /// Já respondeu que sim.
    Sure,
    Folder,
}
enum Got {
    All(Result<Vec<Thing>>),
    Back(Vec<(Id, PathBuf)>),
    Gone(Vec<Id>),
    Art(art::Picture),
    Spots(Vec<Id>),
}
#[derive(Clone, Copy, PartialEq)]
enum Job {
    Restoring,
    Erasing,
}
struct App {
    list: List,
    field: Field,
    /// Já leu uma vez; antes disso, vazia quer dizer "ainda não sei".
    known: bool,
    failed: bool,
    reading: bool,
    /// Mudou alguma coisa enquanto lia ou trabalhava.
    stale: bool,
    job: Option<Job>,
    /// Quantos o trabalho de agora leva.
    asked: usize,
    /// O que a pergunta aberta apaga: exatamente o que ela contou.
    doom: Vec<Thing>,
    last: Option<(Id, Instant)>,
    art: HashMap<Key, std::result::Result<Rc<Bitmap>, u8>>,
    studio: Studio,
    tx: Sender<Got>,
    rx: Receiver<Got>,
    k: f32,
    leave: bool,
}
/// Muitas mudanças seguidas valem por uma leitura.
const READ: usize = MINE;
/// Pede de novo os desenhos que o Windows ainda não tinha.
const AGAIN: usize = MINE + 1;
const TOP: f32 = BAR + 50.0;
const FOOT: f32 = 58.0;
const ROW: f32 = 52.0;
const SORT: f32 = 288.0;

fn count(n: usize) -> String {
    if n == 1 { tr!("1 item").into() } else { tr!("{} itens", n) }
}
/// O bastante para o Windows dizer o desenho do tipo, sem abrir o que está na Lixeira.
fn entry(t: &Thing) -> Entry {
    Entry { name: t.name.clone(), alias: None, path: Path::new("::").join(&t.name), dir: t.dir, size: t.size, time: t.time, cloud: false, packed: true }
}
fn flag(s: &str) -> bool {
    cfg!(debug_assertions) && std::env::args().any(|a| a == s)
}

impl App {
    fn view(size: (f32, f32)) -> Rect {
        rect(PAD, TOP, size.0 - PAD * 2.0, (size.1 - TOP - FOOT).max(0.0))
    }
    fn load(&mut self, d: &mut Desk<Self>) {
        if self.reading || self.job.is_some() {
            self.stale = true;
            return;
        }
        (self.reading, self.stale) = (true, false);
        let (tx, bell) = (self.tx.clone(), d.bell());
        let pretend = cfg!(debug_assertions).then(|| if self.known { self.list.all.clone() } else if flag("--vazia") { vec![] } else { fake::things() });
        std::thread::spawn(move || {
            let _ = tx.send(Got::All(pretend.map_or_else(|| trash::apart(trash::list), Ok)));
            bell();
        });
    }
    /// Restaura ou apaga numa thread só disso; a janela continua respondendo.
    fn work(&mut self, d: &mut Desk<Self>, job: Job, v: Vec<Thing>) {
        if self.job.is_some() || v.is_empty() {
            return;
        }
        (self.job, self.asked) = (Some(job), v.len());
        let (tx, bell, h) = (self.tx.clone(), d.bell(), d.hwnd.0 as isize);
        std::thread::spawn(move || {
            let got = if cfg!(debug_assertions) {
                std::thread::sleep(std::time::Duration::from_millis(400));
                match job {
                    Job::Restoring => Got::Back(v.iter().map(|t| (t.id.clone(), t.home())).collect()),
                    Job::Erasing => Got::Gone(v.iter().map(|t| t.id.clone()).collect()),
                }
            } else {
                trash::apart(|| match job {
                    Job::Restoring => Got::Back(trash::restore(&v, h, false)),
                    Job::Erasing => Got::Gone(trash::erase(&v, h, false).unwrap_or_default()),
                })
            };
            let _ = tx.send(got);
            bell();
        });
    }
    /// O trabalho acabou: o que saiu some já da lista, e uma leitura nova confere.
    fn done(&mut self, d: &mut Desk<Self>, gone: &[Id]) {
        self.job = None;
        let gone: std::collections::HashSet<&Id> = gone.iter().collect();
        let v = std::mem::take(&mut self.list.all).into_iter().filter(|t| !gone.contains(&t.id)).collect();
        self.list.fill(v);
        // Uma leitura começada antes traria de volta o que já saiu.
        self.load(d);
        if self.leave {
            d.quit();
        }
    }
    fn typed(&mut self, d: &mut Desk<Self>) {
        self.list.look(&self.field.string());
        d.jump(0.0);
    }
    fn show(&self, d: &mut Desk<Self>, i: Option<usize>) -> Result<()> {
        let Some(i) = i else { return Ok(()) };
        let (y, long, at) = (i as f32 * ROW, self.body_of(d.size).h, d.unrolled());
        if y < at {
            d.scroll_to(y, d.theme.motion.sink())?;
        } else if y + ROW > at + long {
            d.scroll_to(y + ROW - long, d.theme.motion.sink())?;
        }
        Ok(())
    }
    fn body_of(&self, size: (f32, f32)) -> Rect {
        Self::view(size).inset(6.0, 6.0)
    }
    /// Pede os desenhos que faltam para o que está à vista.
    fn fetch(&self, p: &Painter) {
        let mut jobs: Vec<art::Job> = vec![];
        for i in (0..self.list.shown.len()).filter(|i| p.sees(rect(0.0, *i as f32 * ROW, 100.0, ROW))) {
            if let Some(j) = self.list.get(i).and_then(|t| art::job(&entry(t), (64.0 * self.k) as i32)) {
                if self.art.get(&j.key).is_none_or(|a| matches!(a, Err(1..=4))) && !jobs.iter().any(|o| o.key == j.key) {
                    jobs.push(j);
                }
            }
        }
        self.studio.want(jobs);
    }
    fn free(&self) -> bool {
        self.job.is_none()
    }
}

impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothBin", name: "Lixeira", folder: "Smooth Bin", icon: '\u{E74D}', size: (900.0, 640.0), min: (560.0, 420.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, rx) = channel();
        let (out, bell) = (std::sync::Mutex::new(tx.clone()), d.bell());
        let studio = Studio::new(move |p| {
            let _ = out.lock().unwrap().send(Got::Art(p));
            bell();
        });
        let (by, down) = match d.saved("ordem").unwrap_or_default().split_once(' ') {
            Some((by, way)) => (match by { "nome" => By::Name, "tamanho" => By::Size, _ => By::Time }, way == "desce"),
            None => (By::Time, true),
        };
        let mut a = App { list: List::new(by, down), field: Field::new(""), known: false, failed: false, reading: false, stale: false, job: None, asked: 0, doom: vec![], last: None, art: HashMap::new(), studio, tx, rx, k: d.k, leave: false };
        if !cfg!(debug_assertions) {
            let (tx, bell) = (a.tx.clone(), d.bell());
            std::thread::spawn(move || {
                let _ = tx.send(Got::Spots(trash::apart(trash::spots)));
                bell();
            });
        }
        a.load(d);
        Ok(a)
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            self.art.clear();
        }
        self.k = d.k;
        Ok(())
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let ((w, h), pal) = (ui.size, ui.pal);
        let f = rect(PAD, BAR, w - SORT - 3.0 * PAD, 40.0);
        ui.field(p, f, '\u{E721}', tr!("Procurar na Lixeira"), &self.field, true, Act::Search);
        if !self.field.is_empty() {
            ui.icon(p, rect(f.right() - 36.0, f.y + 5.0, 30.0, 30.0), '\u{E711}', false, tr!("Limpar (Esc)"), Act::Clear);
        }
        let all = [(By::Time, tr!("Apagado")), (By::Name, tr!("Nome")), (By::Size, tr!("Tamanho"))].map(|(by, s)| (if by == self.list.by { format!("{s} {}", if self.list.down { '↓' } else { '↑' }) } else { s.to_string() }, Act::Order(by)));
        let all: Vec<(&str, Act)> = all.iter().map(|(s, a)| (s.as_str(), *a)).collect();
        ui.choice(p, rect(w - SORT - PAD, BAR, SORT, 40.0), &all, match self.list.by { By::Time => 0, By::Name => 1, By::Size => 2 });

        let v = Self::view(ui.size);
        ui.card(p, v);
        if self.list.shown.is_empty() {
            let bare = self.known && self.list.all.is_empty() && !self.failed;
            let s = if !self.known {
                tr!("Lendo a Lixeira…").to_string()
            } else if self.failed {
                tr!("O Windows não deixou ler a Lixeira").into()
            } else if bare {
                tr!("A Lixeira está vazia").into()
            } else {
                tr!("Nada com “{}”", item::middle(p, self.field.string().trim(), v.w - 160.0, 14.0, 500))
            };
            if bare {
                p.icon('\u{E74D}', rect(v.x, v.cy() - 62.0, v.w, 60.0), 46.0, pal.faint);
            }
            p.text(&s, rect(v.x + 20.0, v.cy() + if bare { 8.0 } else { -14.0 }, v.w - 40.0, 28.0), style(14.0, 500, pal.dim, Align::Center));
        }

        // O rodapé: quanto há, ou quanto está escolhido, e o que se pode fazer.
        let y = h - FOOT + 11.0;
        let (mut n, mut size) = (0, 0);
        self.list.chosen().for_each(|t| (n, size) = (n + 1, size + t.size));
        let mut x = w - PAD;
        if self.free() {
            let mut put = |on: bool, s: &str, tone, a| {
                if on {
                    let bw = p.measure(s, 13.0, 600) + 32.0;
                    x -= bw;
                    ui.button(p, rect(x, y, bw, 36.0), s, tone, a);
                    x -= 8.0;
                }
            };
            put(!self.list.all.is_empty(), tr!("Esvaziar"), Tone::Plain, Act::Empty);
            put(n > 0, tr!("Apagar de vez"), Tone::Plain, Act::Erase);
            put(n > 0, tr!("Restaurar"), Tone::Accent, Act::Restore);
        }
        let s = match self.job {
            Some(Job::Restoring) => tr!("Restaurando {}…", count(self.asked)),
            Some(Job::Erasing) => tr!("Apagando {}…", count(self.asked)),
            None if n == 1 => tr!("1 escolhido  ·  {}", files::size(size)),
            None if n > 0 => tr!("{} escolhidos  ·  {}", n, files::size(size)),
            None if self.list.shown.is_empty() => String::new(),
            None => format!("{}  ·  {}", count(self.list.shown.len()), files::size(self.list.shown.iter().map(|i| self.list.all[*i].size).sum())),
        };
        p.text(&s, rect(PAD + 8.0, y, x - PAD - 12.0, 36.0), style(12.5, 500, pal.dim, Align::Left));
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        Some((self.body_of(size), self.list.shown.len() as f32 * ROW))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w) = (ui.pal, ui.size.0 - 8.0);
        self.fetch(p);
        let row = self.list.row();
        for i in 0..self.list.shown.len() {
            let r = rect(0.0, i as f32 * ROW, w, ROW).inset(0.0, 1.5);
            if !p.sees(r) {
                continue;
            }
            let Some(t) = self.list.get(i) else { break };
            if self.list.sel.contains(&t.id) {
                p.fill(r, 12.0, pal.accent.alpha(0.18));
            }
            if row == Some(i) {
                p.stroke(r, 12.0, 1.0, pal.accent.alpha(0.55));
            }
            ui.round(r, 12.0, Act::Row(i));
            let b = rect(12.0, r.cy() - 15.0, 30.0, 30.0);
            match art::job(&entry(t), 0).and_then(|j| self.art.get(&j.key)).and_then(|a| a.as_ref().ok()) {
                Some(m) => p.image_fit(m, b, 1.0),
                None if t.dir => item::folder(p, b.inset(0.0, 3.0), &pal, None, false),
                None => p.icon('\u{E7C3}', b, 22.0, pal.faint),
            }
            // Do fim para o começo: tamanho, data e, no que sobra, o nome e a pasta.
            let size = rect(w - 92.0, r.y, 80.0, r.h);
            let when = rect(size.x - 126.0, r.y, 118.0, r.h);
            let room = when.x - 54.0 - 12.0;
            p.text(&item::middle(p, &t.name, room, 13.5, 550), rect(54.0, r.y + 5.0, room + 2.0, 20.0), style(13.5, 550, pal.text, Align::Left));
            p.text(&item::middle(p, &t.from.to_string_lossy(), room, 11.5, 400), rect(54.0, r.y + 25.0, room + 2.0, 18.0), style(11.5, 400, pal.dim, Align::Left));
            p.text(&files::when(t.time), when, style(12.0, 400, pal.dim, Align::Right));
            p.text(&files::size(t.size), size, style(12.0, 500, pal.dim, Align::Right));
        }
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        d.paint();
        let no = Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None };
        match a {
            Act::Search => {}
            Act::Clear => {
                self.field.wipe();
                self.typed(d);
            }
            Act::Order(by) => {
                self.list.order(by);
                d.jump(0.0);
                d.store();
            }
            Act::Row(i) => {
                let Some(id) = self.list.get(i).map(|t| t.id.clone()) else { return Ok(()) };
                let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
                let twice = !ctrl && !shift && self.last.take().is_some_and(|(was, t)| was == id && t.elapsed().as_millis() < 500);
                self.list.pick(i, ctrl, shift);
                if twice {
                    return self.act(d, Act::Restore);
                }
                if !ctrl && !shift {
                    self.last = Some((id, Instant::now()));
                }
            }
            Act::Restore => {
                let v = self.list.chosen().cloned().collect();
                self.work(d, Job::Restoring, v);
            }
            Act::Erase | Act::Empty if self.free() => {
                self.doom = if a == Act::Empty { self.list.all.clone() } else { self.list.chosen().cloned().collect() };
                let size = files::size(self.doom.iter().map(|t| t.size).sum());
                let (title, body) = match &self.doom[..] {
                    [] => return Ok(()),
                    v if a == Act::Empty => (tr!("Esvaziar a Lixeira?").to_string(), tr!("{}, {}, de todos os discos. Tudo é apagado de vez, e não há como voltar atrás.", count(v.len()), size)),
                    [t] => (tr!("Apagar 1 item de vez?").into(), tr!("“{}” ocupa {}. Ele sai do disco agora, e não há como voltar atrás.", t.name, size)),
                    v => (tr!("Apagar {} itens de vez?", v.len()), tr!("Juntos ocupam {}. Eles saem do disco agora, e não há como voltar atrás.", size)),
                };
                d.ask(title, body, vec![Reply { text: if a == Act::Empty { tr!("Esvaziar") } else { tr!("Apagar de vez") }, tone: Tone::Red, act: Some(Act::Sure) }, no])?;
            }
            Act::Sure => {
                let v = std::mem::take(&mut self.doom);
                self.work(d, Job::Erasing, v);
            }
            Act::Folder => {
                let Some(p) = self.list.row().and_then(|i| self.list.get(i)).map(|t| t.from.clone()) else { return Ok(()) };
                if cfg!(debug_assertions) {
                } else if p.is_dir() {
                    ops::open_in("Files", &p);
                } else {
                    d.say(tr!("A pasta de origem não existe mais"));
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        match e {
            // Voltar para a janela e trocar de disco também conferem: nem toda mudança é avisada.
            Ev::Changed | Ev::Active(true) | Ev::Devices if !cfg!(debug_assertions) => d.timer(READ, 200),
            Ev::Timer(READ) => {
                d.stop(READ);
                self.load(d);
            }
            Ev::Timer(AGAIN) => {
                d.stop(AGAIN);
                d.paint();
            }
            Ev::Wake => {
                while let Ok(g) = self.rx.try_recv() {
                    self.take(d, g);
                }
                d.paint();
            }
            Ev::Menu(x, y) => {
                let (x, y, v) = (x as f32 / d.k, y as f32 / d.k, self.body_of(d.size));
                let i = ((y - v.y + d.unrolled()) / ROW).max(0.0) as usize;
                let Some(t) = self.list.get(i).filter(|_| v.contains(x, y)) else { return Ok(()) };
                // Num já escolhido o menu vale para todos; fora deles, só para este.
                if self.list.sel.contains(&t.id) {
                    self.list.lead(i);
                } else {
                    self.list.pick(i, false, false);
                }
                d.paint();
                let item = |icon, text, keys, on, red, act| Row::Item(Item { icon, text, keys, on, red, act });
                let rows = [
                    item('\u{E845}', tr!("Restaurar"), "Enter", self.free(), false, Act::Restore),
                    item('\u{E838}', tr!("Abrir a pasta de origem"), "", true, false, Act::Folder),
                    Row::Line,
                    item('\u{E74D}', tr!("Apagar de vez"), "Del", self.free(), true, Act::Erase),
                ];
                d.menu((x, y), &rows)?;
            }
            Ev::Char(c) if !c.is_control() && !(ctrl && !win::held(VK_MENU)) => {
                self.field.insert(&c.to_string());
                self.typed(d);
            }
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                let page = ((self.body_of(d.size).h / ROW) as isize - 1).max(1);
                let some = !self.list.sel.is_empty();
                d.paint();
                match k {
                    VK_ESCAPE if !self.field.is_empty() => return self.act(d, Act::Clear),
                    VK_ESCAPE if some => self.list.sel.clear(),
                    VK_ESCAPE => d.quit(),
                    VK_RETURN if some => return self.act(d, Act::Restore),
                    VK_DELETE if some => return self.act(d, Act::Erase),
                    VK_F5 => self.load(d),
                    VK_A if ctrl => self.list.pick_all(),
                    VK_DOWN | VK_UP | VK_NEXT | VK_PRIOR => {
                        let n = match k { VK_DOWN => 1, VK_UP => -1, VK_NEXT => page, _ => -page };
                        let i = self.list.step(n, shift);
                        self.show(d, i)?;
                    }
                    VK_V if ctrl => {
                        let t: String = ops::text().unwrap_or_default().chars().filter(|c| !c.is_control()).take(80).collect();
                        self.field.insert(&t);
                        self.typed(d);
                    }
                    VK_C if ctrl => {
                        let t = self.field.marked();
                        if !t.is_empty() {
                            let _ = ops::put_text(d.hwnd, &t);
                        }
                    }
                    _ => if self.field.key(k, ctrl, shift) == Did::Changed { self.typed(d) },
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        // Fechar no meio deixaria o trabalho pela metade: espera, e fecha sozinha no fim.
        self.leave = self.job.is_some();
        if self.leave {
            d.say(tr!("Terminando antes de fechar…"));
        }
        !self.leave
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let by = match self.list.by { By::Time => "apagado", By::Name => "nome", By::Size => "tamanho" };
        vec![("ordem", format!("{by} {}", if self.list.down { "desce" } else { "sobe" }))]
    }
}
impl App {
    fn take(&mut self, d: &mut Desk<Self>, g: Got) {
        match g {
            Got::All(r) => {
                self.reading = false;
                if self.stale {
                    // O que chegou já é velho; só serve se ainda não havia nada.
                    self.load(d);
                    if self.known {
                        return;
                    }
                }
                self.failed = r.is_err();
                self.list.fill(r.unwrap_or_default());
                if !std::mem::replace(&mut self.known, true) && flag("--escolhidos") {
                    self.list.pick(1, false, false);
                    self.list.pick(4, false, true);
                }
            }
            Got::Back(v) => {
                let s = match &v[..] {
                    [] => tr!("O Windows não conseguiu restaurar").to_string(),
                    v if v.len() < self.asked => tr!("{} de {} restaurados", v.len(), self.asked),
                    [(id, to)] => {
                        let name = to.file_name().unwrap_or_default().to_string_lossy();
                        if self.list.all.iter().any(|t| t.id == *id && t.name != name) { tr!("O nome estava ocupado; voltou como {}", name) } else { tr!("{} voltou ao lugar", name) }
                    }
                    v => tr!("{} itens voltaram ao lugar", v.len()),
                };
                d.say(s);
                self.done(d, &v.into_iter().map(|x| x.0).collect::<Vec<_>>());
            }
            Got::Gone(v) => {
                d.say(match v.len() {
                    0 => tr!("O Windows não conseguiu apagar").to_string(),
                    n if n < self.asked => tr!("{} de {} apagados; o resto está em uso", n, self.asked),
                    1 => tr!("1 item apagado de vez").into(),
                    n => tr!("{} itens apagados de vez", n),
                });
                self.done(d, &v);
            }
            Got::Spots(v) => {
                trash::watch(d.hwnd, &v);
            },
            Got::Art(p) => {
                let tries = self.art.get(&p.key).and_then(|a| a.as_ref().err().copied()).unwrap_or(0) + 1;
                if p.image.is_none() && tries <= 4 {
                    d.timer(AGAIN, 500);
                }
                self.art.insert(p.key, p.image.map(|(w, h, px)| Bitmap::new(w, h, px)).ok_or(tries));
            }
        }
    }
}
fn main() {
    shell::run::<App>();
}
