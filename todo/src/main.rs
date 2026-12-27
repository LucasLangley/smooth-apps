//! Listas de tarefas com lembretes, num arquivo só que qualquer programa lê.
#![windows_subsystem = "windows"]
mod book;
mod draw;
mod read;
mod time;

use book::{Book, How, Rule, Step, Task};
use read::Found;
use smooth_base::area::Area;
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{boot, files, lang, ops, tr};
use smooth_compose::Painter;
use smooth_shapes::{rect, Rect};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use time::DAY;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::PostQuitMessage;

const TICK: usize = MINE;
const SAVE: usize = MINE + 1;
const ANIM: usize = MINE + 2;
/// O nome no registro do Windows, para abrir com ele.
const BOOT: &str = "Smooth Todo";
const SIDE: f32 = 214.0;
const PANEL: f32 = 318.0;
/// Quanto dura o risco de uma tarefa feita.
const DONE: Duration = Duration::from_millis(300);

const ADD: usize = 0;
const FIND: usize = 1;
const TITLE: usize = 2;
/// Um passo novo, e um que se muda.
const STEP: usize = 3;
const LINE: usize = 4;
const TIME: usize = 5;
const NAME: usize = 6;
const NOTE: usize = 7;
const FIELDS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Day,
    Star,
    Dates,
    All,
    List(u64),
}
#[derive(Clone, Copy, PartialEq)]
pub enum Act {
    Nothing,
    Field(usize),
    ClearFind,
    View(View),
    /// Uma lista da pessoa, que também se arrasta.
    List(u64),
    ListMenu(u64),
    NewList,
    Rename(u64),
    DropList(u64),
    DropListNow(u64),
    Add,
    Literal,
    Task(u64),
    Done(u64),
    Star(u64),
    Mine(u64),
    Drop(u64),
    Folded,
    Close,
    Dates(u64),
    SetDay(u64, Option<i64>),
    Calendar(u64),
    Pick(i64),
    Turn(i32),
    NoTime(u64),
    Rules(u64),
    SetRule(u64, Option<Rule>),
    Lists(u64),
    SetList(u64, u64),
    Step(usize),
    EditStep(usize),
    DropStep(usize),
    More,
    Boot,
    Undo,
    Redo,
}
pub enum Line {
    Head(String, bool),
    Task(u64),
    /// Quantas feitas.
    Done(usize),
}
struct Pull {
    act: Act,
    from: (f32, f32),
    at: (f32, f32),
    /// A altura na lista das tarefas, que pode estar rolada.
    y: f32,
    moved: bool,
}
pub struct Todo {
    dir: PathBuf,
    book: Book,
    view: View,
    /// A tarefa escolhida, e se os detalhes dela estão à vista.
    at: Option<u64>,
    panel: bool,
    fields: [Field; FIELDS],
    left: [f32; FIELDS],
    focus: usize,
    /// O passo que se muda, e a lista que muda de nome.
    line: usize,
    naming: u64,
    held: bool,
    note: Area,
    found: Found,
    /// A pessoa recusou a data que foi entendida.
    literal: bool,
    folded: bool,
    lines: Vec<(Line, f32, f32)>,
    pull: Option<Pull>,
    /// O tamanho da janela enquanto se arrasta.
    whole: (f32, f32),
    hover: Option<Act>,
    /// Acabou de ser marcada, e ainda está sendo riscada.
    doing: Option<(u64, Instant)>,
    /// O mês à vista para escolher um dia, e o dia escolhido com as setas.
    month: Option<i64>,
    /// Quanto rolou a lista da esquerda e o painel, e quanto dá para rolar.
    slide: [f32; 2],
    slack: [f32; 2],
    /// Rolar o painel até o campo em que se escreve.
    bring: bool,
    back: Vec<Book>,
    ahead: Vec<Book>,
    last: Option<(usize, u64, Instant)>,
    stale: bool,
    /// Até que aviso já se avisou.
    told: (i64, u64),
    called: Option<u64>,
    tray: bool,
    first: i64,
}

fn text_of(f: &Field) -> String {
    f.string().trim().to_string()
}
/// Textos de menu duram para sempre: são poucos, e cada um se guarda uma vez.
fn forever(s: String) -> &'static str {
    thread_local!(static ALL: std::cell::RefCell<std::collections::HashSet<&'static str>> = Default::default());
    ALL.with_borrow_mut(|a| match a.get(s.as_str()) {
        Some(s) => s,
        None => {
            let s: &'static str = Box::leak(s.into_boxed_str());
            a.insert(s);
            s
        }
    })
}
/// O dia em que a semana começa, como está no Windows. 0 é segunda.
fn first_day() -> i64 {
    use windows::Win32::Globalization::*;
    let mut b = [0u16; 4];
    let n = unsafe { GetLocaleInfoEx(windows::core::PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut b)) };
    if n > 0 { (b[0].saturating_sub(48) as i64).min(6) } else { 6 }
}
pub fn rule_name(r: Option<Rule>) -> &'static str {
    match r {
        None => tr!("Não se repete"),
        Some(Rule::Day) => tr!("Todo dia"),
        Some(Rule::Work) => tr!("De segunda a sexta"),
        Some(Rule::Week) => tr!("Toda semana"),
        Some(Rule::Month) => tr!("Todo mês"),
        Some(Rule::Year) => tr!("Todo ano"),
    }
}
/// "Amanhã, 14:00 · Todo mês".
pub fn say(day: i64, time: Option<i64>, rule: Option<Rule>, today: i64) -> String {
    let mut s = time::short(day, today);
    if let Some(t) = time {
        s += &format!(", {}", time::clock(t));
    }
    if rule.is_some() {
        s += &format!(" · {}", rule_name(rule));
    }
    s
}
fn inside(t: &Task, v: View, today: i64) -> bool {
    match v {
        View::Day => t.today(today),
        View::Star => t.star,
        View::Dates => t.day.is_some(),
        View::All => true,
        View::List(l) => t.list == l,
    }
}

impl Todo {
    fn today(&self) -> i64 {
        time::now().div_euclid(DAY)
    }
    fn name(&self, l: u64) -> Option<&str> {
        self.book.lists.iter().find(|x| x.0 == l).map(|x| x.1.as_str())
    }
    fn title(&self) -> String {
        if self.finding() {
            return tr!("Procura").into();
        }
        match self.view {
            View::Day => tr!("Meu dia").into(),
            View::Star => tr!("Importantes").into(),
            View::Dates => tr!("Com data").into(),
            View::All => tr!("Todas").into(),
            View::List(l) => self.name(l).unwrap_or_default().into(),
        }
    }
    fn finding(&self) -> bool {
        !self.fields[FIND].string().trim().is_empty()
    }
    fn open(&self, v: View) -> usize {
        let t = self.today();
        self.book.tasks.iter().filter(|x| x.done.is_none() && inside(x, v, t)).count()
    }
    /// As tarefas à vista: por fazer, e as feitas da mais nova à mais antiga.
    fn seen(&self) -> (Vec<&Task>, Vec<&Task>) {
        let (today, q) = (self.today(), files::plain(self.fields[FIND].string().trim()));
        let all = self.book.tasks.iter().filter(|t| if q.is_empty() { inside(t, self.view, today) } else { t.has(&q) });
        let (mut done, mut open): (Vec<_>, Vec<_>) = all.partition(|t| t.done.is_some());
        done.sort_by_key(|t| std::cmp::Reverse(t.done));
        if self.view == View::Dates && q.is_empty() {
            open.sort_by_key(|t| (t.day, t.time.unwrap_or(-1)));
        }
        (open, done)
    }
    fn build(&mut self) {
        let today = self.today();
        let (open, done) = self.seen();
        let mut v: Vec<(Line, f32, f32)> = vec![];
        let mut y = 0.0;
        let mut put = |l: Line, h: f32| {
            v.push((l, y, h));
            y += h;
        };
        let tall = |t: &Task| if self.meta(t, today).is_empty() { 50.0 } else { 62.0 };
        let mut last = None;
        for t in open {
            if self.view == View::Dates && !self.finding() {
                let d = t.day.unwrap_or(today);
                let part = match d - today {
                    ..=-1 => (0, tr!("Atrasadas")),
                    0 => (1, tr!("Hoje")),
                    1 => (2, tr!("Amanhã")),
                    2..=7 => (3, tr!("Próximos 7 dias")),
                    _ => (4, tr!("Depois")),
                };
                if last.replace(part.0) != Some(part.0) {
                    put(Line::Head(part.1.into(), part.0 == 0), 32.0);
                }
            }
            put(Line::Task(t.id), tall(t));
        }
        if !done.is_empty() {
            put(Line::Done(done.len()), 40.0);
            if !self.folded || self.finding() {
                done.iter().for_each(|t| put(Line::Task(t.id), tall(t)));
            }
        }
        self.lines = v;
    }
    /// As tarefas por fazer, na ordem da tela.
    fn order(&self) -> Vec<u64> {
        self.lines.iter().take_while(|l| !matches!(l.0, Line::Done(_))).filter_map(|l| if let Line::Task(t) = l.0 { Some(t) } else { None }).collect()
    }
    fn stir(&mut self, d: &mut Desk<Self>) {
        if self.at.is_some_and(|a| self.book.at(a).is_none()) {
            (self.at, self.panel) = (None, false);
        }
        if matches!(self.view, View::List(l) if self.name(l).is_none()) {
            self.view = View::All;
        }
        self.build();
        let n = self.open(View::Day);
        d.sub = match n {
            0 => tr!("Nada para hoje").into(),
            1 => tr!("1 para hoje").into(),
            _ => tr!("{} para hoje", n),
        };
        d.paint();
    }
    fn save(&mut self, d: &mut Desk<Self>) -> bool {
        d.stop(SAVE);
        if self.stale {
            self.stale = !book::save(&self.dir, &self.book, time::now());
            if self.stale {
                d.say(tr!("Não foi possível gravar as tarefas"));
                d.timer(SAVE, 5000);
            }
        }
        !self.stale
    }
    /// Guarda como estava, muda, e marca para gravar. Quem escreve no mesmo campo sem parar desfaz de uma vez.
    fn change(&mut self, d: &mut Desk<Self>, field: Option<(usize, u64)>, go: impl FnOnce(&mut Book)) {
        let was = self.book.clone();
        go(&mut self.book);
        if self.book == was {
            return;
        }
        let now = Instant::now();
        let same = field.is_some_and(|f| self.last.is_some_and(|l| (l.0, l.1) == f && now.duration_since(l.2) < Duration::from_secs(2)));
        self.last = field.map(|f| (f.0, f.1, now));
        self.ahead.clear();
        if !same {
            self.back.push(was);
            if self.back.len() > 100 {
                self.back.remove(0);
            }
        }
        self.touch(d);
    }
    fn touch(&mut self, d: &mut Desk<Self>) {
        self.stale = true;
        d.timer(SAVE, 300);
        self.stir(d);
    }
    fn undo(&mut self, d: &mut Desk<Self>, redo: bool) {
        let (from, to) = if redo { (&mut self.ahead, &mut self.back) } else { (&mut self.back, &mut self.ahead) };
        let Some(b) = from.pop() else { return };
        to.push(std::mem::replace(&mut self.book, b));
        self.last = None;
        if [LINE, NAME].contains(&self.focus) {
            self.focus = ADD;
        }
        self.fill();
        d.say(if redo { tr!("Refeito") } else { tr!("Desfeito") });
        self.touch(d);
    }
    /// Os campos do painel passam a mostrar a tarefa escolhida.
    fn fill(&mut self) {
        let Some(t) = self.at.and_then(|a| self.book.at(a)) else { return };
        let (text, note, time) = (t.text.clone(), t.note.clone(), t.time.map(time::clock).unwrap_or_default());
        for (i, s) in [(TITLE, text), (NOTE, note), (TIME, time)] {
            if self.fields[i].string() != s {
                self.fields[i] = Field::new(&s);
            }
        }
        // Parado, um nome comprido mostra o começo.
        if self.focus != TITLE {
            self.fields[TITLE].mark(0, 0);
        }
    }
    fn select(&mut self, d: &mut Desk<Self>, id: Option<u64>, panel: bool) {
        self.leave(d);
        if self.at != id {
            self.fields[STEP] = Field::default();
            (self.month, self.slide[1], self.note) = (None, 0.0, Area::default());
        }
        (self.at, self.panel) = (id, panel && id.is_some());
        if !matches!(self.focus, FIND) {
            self.focus = ADD;
        }
        self.fill();
        d.paint();
    }
    /// Sai do campo em que se escreve: o que faltava valer passa a valer.
    fn leave(&mut self, d: &mut Desk<Self>) {
        match self.focus {
            TIME => {
                let s = text_of(&self.fields[TIME]);
                if let (Some(id), Some(was)) = (self.at, self.at.and_then(|a| self.book.at(a)).map(|t| t.time)) {
                    let new = time::read_time(&s);
                    if s.is_empty() || new.is_some() {
                        if new != was {
                            self.change(d, None, |b| b.edit(id, |t| t.set_time(new, time::now())));
                        }
                    } else {
                        d.say(tr!("Escreva a hora assim: 14:30"));
                    }
                }
                self.fields[TIME] = Field::default();
                self.fill();
            }
            TITLE => {
                self.fields[TITLE] = Field::default();
                self.fill();
            }
            LINE => {
                let (i, empty) = (self.line, text_of(&self.fields[LINE]).is_empty());
                if let Some(id) = self.at.filter(|_| empty) {
                    self.change(d, None, |b| b.edit(id, |t| if i < t.steps.len() { t.steps.remove(i); }));
                }
            }
            NAME => {
                let (id, s) = (self.naming, text_of(&self.fields[NAME]));
                if !s.is_empty() {
                    self.change(d, None, |b| b.lists.iter_mut().filter(|l| l.0 == id).for_each(|l| l.1 = s.clone()));
                }
                self.naming = 0;
            }
            _ => return,
        }
        self.focus = ADD;
    }
    fn focus(&mut self, d: &mut Desk<Self>, i: usize) {
        if self.focus != i {
            self.leave(d);
            self.focus = i;
            if i != NOTE {
                self.fields[i].mark_all();
            }
        }
    }
    /// O texto de um campo mudou.
    fn typed(&mut self, d: &mut Desk<Self>) {
        let (i, at) = (self.focus, self.at.unwrap_or(0));
        let s = self.fields[i].string();
        match i {
            ADD => {
                self.literal &= !s.trim().is_empty();
                self.found = read::read(&s, time::now(), lang::english());
            }
            FIND => {
                self.build();
                d.jump(0.0);
            }
            TITLE if !s.trim().is_empty() => self.change(d, Some((TITLE, at)), |b| b.edit(at, |t| t.text = s.trim().into())),
            NOTE => self.change(d, Some((NOTE, at)), |b| b.edit(at, |t| t.note = s)),
            LINE if !s.trim().is_empty() => {
                let n = self.line;
                self.change(d, Some((LINE + n * FIELDS, at)), |b| b.edit(at, |t| if let Some(x) = t.steps.get_mut(n) { x.text = s.trim().into() }));
            }
            _ => {}
        }
        d.paint();
    }
    fn add(&mut self, d: &mut Desk<Self>) {
        let s = text_of(&self.fields[ADD]);
        if s.is_empty() {
            return;
        }
        let today = self.today();
        let f = if self.literal { Found { text: s, ..Found::default() } } else { read::read(&s, time::now(), lang::english()) };
        let mut t = Task { id: self.book.id(), text: f.text, ..Task::default() };
        t.set_day(f.day);
        (t.time, t.rule) = (f.time, f.rule);
        match self.view {
            View::Star => t.star = true,
            View::Day if t.day.is_none() => t.mine = Some(today),
            View::Dates if t.day.is_none() => t.set_day(Some(today)),
            View::List(l) => t.list = l,
            _ => {}
        }
        let id = t.id;
        // Longe da vista, diz para onde foi.
        if let Some(day) = t.day.filter(|_| !inside(&t, self.view, today)) {
            d.say(tr!("Guardada em Com data: {}", say(day, t.time, None, today)));
        }
        (self.fields[ADD], self.found, self.literal) = (Field::default(), Found::default(), false);
        self.fields[FIND] = Field::default();
        self.change(d, None, |b| b.tasks.insert(0, t));
        if self.panel {
            self.select(d, Some(id), true);
        }
        d.jump(0.0);
    }
    /// Marca como feita, com o risco correndo antes; ou desmarca.
    fn toggle(&mut self, d: &mut Desk<Self>, id: u64) {
        let Some(t) = self.book.at(id) else { return };
        if t.done.is_some() {
            self.change(d, None, |b| b.edit(id, |t| t.done = None));
        } else if d.theme.motion.reduced {
            self.change(d, None, |b| b.finish(id, time::now()));
        } else {
            self.doing = Some((id, Instant::now()));
            d.timer(ANIM, 15);
        }
        d.paint();
    }
    fn settle(&mut self, d: &mut Desk<Self>) {
        d.stop(ANIM);
        if let Some((id, _)) = self.doing.take() {
            self.change(d, None, |b| b.finish(id, time::now()));
            self.fill();
        }
    }
    fn remind(&mut self, d: &mut Desk<Self>) {
        let now = time::now();
        // O relógio pode voltar; depois de dormir, o que venceu há pouco ainda avisa.
        self.told = self.told.min((now, u64::MAX)).max((now - 12 * 60, 0));
        while let Some(n) = book::next(&self.book.tasks, self.told).filter(|n| n.0 <= now) {
            self.told = n;
            let Some(t) = self.book.at(n.1) else { continue };
            let when = format!("{}, {}", time::short(n.0.div_euclid(DAY), now.div_euclid(DAY)), time::clock(n.0));
            let text = self.name(t.list).map_or(when.clone(), |l| format!("{when}\n{l}"));
            win::tray(d.hwnd, Some(tr!("Lista de tarefas")));
            self.tray = true;
            win::note(d.hwnd, &t.text, &text);
            d.say(format!("{} · {when}", t.text));
            self.called = Some(t.id);
        }
        // À meia-noite, "hoje" é outro dia.
        self.stir(d);
    }
    fn show(&mut self, d: &mut Desk<Self>) {
        win::show(d.hwnd);
        if std::mem::take(&mut self.tray) {
            win::tray(d.hwnd, None);
        }
        d.paint();
    }
    fn go(&mut self, d: &mut Desk<Self>, v: View) {
        self.select(d, None, false);
        (self.view, self.focus) = (v, ADD);
        self.fields[FIND] = Field::default();
        self.build();
        d.store();
        d.jump(0.0);
    }

    fn side(&self, (_, h): (f32, f32)) -> Rect {
        rect(PAD, BAR + 4.0, SIDE, h - BAR - 4.0 - PAD)
    }
    /// Janela estreita: os detalhes tomam o lugar da lista.
    fn tight(&self, w: f32) -> bool {
        w < PAD + SIDE + 14.0 + 320.0 + 14.0 + PANEL + PAD
    }
    fn main(&self, (w, h): (f32, f32)) -> Rect {
        let x = PAD + SIDE + 14.0;
        let right = if self.panel && !self.tight(w) { PANEL + 14.0 } else { 0.0 };
        rect(x, BAR + 4.0, w - x - PAD - right, h - BAR - 4.0 - PAD)
    }
    fn details(&self, (w, h): (f32, f32)) -> Rect {
        let m = self.main((w, h));
        if self.tight(w) { m } else { rect(w - PAD - PANEL, m.y, PANEL, m.h) }
    }
    fn asking(&self) -> bool {
        self.found.any() && !self.literal && !self.fields[ADD].string().trim().is_empty()
    }
    /// Onde rolam as tarefas.
    fn list(&self, size: (f32, f32)) -> Rect {
        let m = self.main(size);
        let y = m.y + 104.0 + if self.asking() { 38.0 } else { 0.0 };
        rect(m.x, y, m.w, m.bottom() - y)
    }
    fn shut(&self, w: f32) -> bool {
        self.panel && self.tight(w)
    }
    /// Onde começa cada lista da pessoa na barra da esquerda.
    fn shelf(&self, size: (f32, f32)) -> Rect {
        let s = self.side(size);
        rect(s.x, s.y + 46.0 + 4.0 * 38.0 + 13.0, s.w, s.h - 46.0 - 4.0 * 38.0 - 13.0 - 46.0)
    }
    fn under(&self, d: &Desk<Self>, (x, y): (f32, f32)) -> Option<Act> {
        let v = self.list(d.size);
        if !self.shut(d.size.0) && v.contains(x, y) {
            let y = y - v.y + d.unrolled();
            return self.lines.iter().find(|l| y >= l.1 && y < l.1 + l.2).and_then(|l| if let Line::Task(t) = l.0 { Some(Act::Task(t)) } else { None });
        }
        let s = self.shelf(d.size);
        let i = ((y - s.y + self.slide[0]) / 38.0).floor();
        if s.contains(x, y) && i >= 0.0 { self.book.lists.get(i as usize).map(|l| Act::List(l.0)) } else { None }
    }
    /// Sobre que lista da esquerda está o ponteiro que leva uma tarefa.
    fn aim(&self, size: (f32, f32), (x, y): (f32, f32)) -> Option<Act> {
        let s = self.side(size);
        let i = ((y - s.y - 46.0) / 38.0).floor();
        if x >= s.x && x < s.right() && (0.0..4.0).contains(&i) {
            return [Some(Act::View(View::Day)), Some(Act::View(View::Star)), None, None][i as usize];
        }
        let s = self.shelf(size);
        let i = ((y - s.y + self.slide[0]) / 38.0).floor();
        if s.contains(x, y) && i >= 0.0 { self.book.lists.get(i as usize).map(|l| Act::List(l.0)) } else { None }
    }
    /// Entre que tarefas ela cairia: antes de qual das que estão por fazer, e em que altura.
    fn gap(&self, y: f32) -> (usize, f32) {
        let v: Vec<(f32, f32)> = self.lines.iter().take_while(|l| !matches!(l.0, Line::Done(_))).filter(|l| matches!(l.0, Line::Task(_))).map(|l| (l.1, l.2)).collect();
        let i = v.iter().position(|l| y < l.0 + l.1 / 2.0).unwrap_or(v.len());
        (i, v.get(i).map_or(v.last().map_or(0.0, |l| l.0 + l.1), |l| l.0))
    }
    /// Só na ordem que a pessoa fez faz sentido mudar de lugar.
    fn sortable(&self) -> bool {
        self.view != View::Dates && !self.finding()
    }
    fn dropped(&mut self, d: &mut Desk<Self>, p: Pull) -> Result<()> {
        match p.act {
            Act::Task(id) => {
                if let Some(a) = self.aim(d.size, p.at) {
                    let today = self.today();
                    match a {
                        Act::View(View::Day) => self.change(d, None, |b| b.edit(id, |t| t.mine = Some(today))),
                        Act::View(View::Star) => self.change(d, None, |b| b.edit(id, |t| t.star = true)),
                        Act::List(l) => return self.act(d, Act::SetList(id, l)),
                        _ => {}
                    }
                } else if self.sortable() && self.book.at(id).is_some_and(|t| t.done.is_none()) && self.list(d.size).contains(p.at.0.max(self.list(d.size).x), p.at.1) {
                    let v = self.order();
                    let (i, _) = self.gap(p.y);
                    self.change(d, None, |b| b.shift(id, v.get(i).copied(), v.last().copied()));
                }
            }
            Act::List(id) => {
                let s = self.shelf(d.size);
                let to = ((p.at.1 - s.y + self.slide[0]) / 38.0).round().clamp(0.0, self.book.lists.len() as f32) as usize;
                self.change(d, None, |b| {
                    if let Some(i) = b.lists.iter().position(|l| l.0 == id) {
                        let l = b.lists.remove(i);
                        b.lists.insert(if to > i { to - 1 } else { to }, l);
                    }
                });
            }
            _ => {}
        }
        d.paint();
        Ok(())
    }
    /// Escolhe a de cima ou a de baixo, contando as feitas à vista.
    fn step(&mut self, d: &mut Desk<Self>, down: bool) -> Result<()> {
        let v: Vec<(u64, f32, f32)> = self.lines.iter().filter_map(|l| if let Line::Task(t) = l.0 { Some((t, l.1, l.2)) } else { None }).collect();
        if v.is_empty() {
            return Ok(());
        }
        let i = match self.at.and_then(|a| v.iter().position(|x| x.0 == a)) {
            Some(i) => if down { (i + 1).min(v.len() - 1) } else { i.saturating_sub(1) },
            None => if down { 0 } else { v.len() - 1 },
        };
        let (id, y, h) = v[i];
        self.select(d, Some(id), self.panel);
        let low = (y + h - self.list(d.size).h + 8.0).max(0.0);
        d.scroll_to(d.unrolled().clamp(low, (y - 34.0).max(low)), d.theme.motion.sink())
    }
    fn menu(&mut self, d: &mut Desk<Self>, id: u64, at: (f32, f32)) -> Result<()> {
        self.select(d, Some(id), self.panel);
        let today = self.today();
        let Some(t) = self.book.at(id) else { return Ok(()) };
        let i = |icon, text, keys, act| Row::Item(Item { icon, text, keys, on: true, red: false, act });
        let mut v = vec![
            i('\u{E73E}', if t.done.is_some() { tr!("Marcar como por fazer") } else { tr!("Marcar como feita") }, tr!("Espaço"), Act::Done(id)),
            i(if t.star { '\u{E735}' } else { '\u{E734}' }, if t.star { tr!("Tirar a estrela") } else { tr!("Pôr estrela") }, "Ctrl+I", Act::Star(id)),
        ];
        if t.day.is_none_or(|d| d > today) {
            v.push(i('\u{E706}', if t.mine == Some(today) { tr!("Tirar de Meu dia") } else { tr!("Pôr em Meu dia") }, "Ctrl+T", Act::Mine(id)));
        }
        v.extend([
            i('\u{E787}', tr!("Data…"), "Ctrl+D", Act::Dates(id)),
            i('\u{E8F4}', tr!("Mudar de lista…"), "", Act::Lists(id)),
            Row::Line,
            Row::Item(Item { icon: '\u{E74D}', text: tr!("Apagar"), keys: "Del", on: true, red: true, act: Act::Drop(id) }),
        ]);
        d.menu(at, &v)
    }
    /// Onde nasce um menu: no ponteiro, ou na tarefa quando foi o teclado.
    fn spot(&self, d: &Desk<Self>, key: bool) -> (f32, f32) {
        let l = self.list(d.size);
        let y = self.lines.iter().find(|l| matches!(l.0, Line::Task(t) if Some(t) == self.at)).map_or(l.y, |x| l.y + x.1 - d.unrolled() + 36.0);
        if key || d.mouse.is_none() { (l.x + 40.0, y.clamp(l.y, l.bottom() - 20.0)) } else { d.mouse.unwrap_or_default() }
    }
}

impl Program for Todo {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothTodo", name: "Lista de tarefas", folder: if cfg!(debug_assertions) { "Smooth Todo Teste" } else { "Smooth Todo" }, icon: '\u{E73A}', size: (980.0, 680.0), min: (600.0, 460.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let dir = shell::folder(Self::ABOUT.folder).unwrap_or_default();
        let quiet = std::env::args().any(|a| a == boot::QUIET);
        let (book, how) = book::load(&dir);
        let view = match d.saved("vista") {
            Some("importantes") => View::Star,
            Some("datas") => View::Dates,
            Some("todas") => View::All,
            Some(l) => l.parse().ok().filter(|l| book.lists.iter().any(|x| x.0 == *l)).map_or(View::Day, View::List),
            None => View::Day,
        };
        // Se não deu para ler, a pessoa precisa saber.
        d.late = quiet && how != How::Shut;
        let folded = d.saved("feitas") == Some("0");
        let mut s = Todo {
            dir,
            book,
            view,
            at: None,
            panel: false,
            fields: Default::default(),
            left: [0.0; FIELDS],
            focus: ADD,
            line: 0,
            naming: 0,
            held: false,
            note: Area::default(),
            found: Found::default(),
            literal: false,
            folded,
            lines: vec![],
            pull: None,
            whole: (0.0, 0.0),
            hover: None,
            doing: None,
            month: None,
            slide: [0.0; 2],
            slack: [0.0; 2],
            bring: false,
            back: vec![],
            ahead: vec![],
            last: None,
            stale: false,
            told: (time::now(), u64::MAX),
            called: None,
            tray: d.late,
            first: first_day(),
        };
        d.timer(TICK, 10_000);
        if s.tray {
            win::tray(d.hwnd, Some(tr!("Lista de tarefas")));
        }
        s.stir(d);
        // O que veio da cópia precisa virar o arquivo, mesmo que ninguém mexa em nada.
        if how == How::Broken(true) {
            s.touch(d);
        }
        match how {
            How::Good => {}
            How::Broken(true) => d.ask(tr!("O arquivo das tarefas estava estragado"), tr!("Ele foi guardado à parte, e a lista voltou a ser a do dia anterior."), vec![Reply { text: tr!("Entendi"), tone: Tone::Accent, act: None }])?,
            How::Broken(false) => d.ask(tr!("O arquivo das tarefas estava estragado"), tr!("Ele foi guardado à parte, na pasta do programa, e a lista começa vazia."), vec![Reply { text: tr!("Entendi"), tone: Tone::Accent, act: None }])?,
            How::Shut => {
                win::text_cursor(false);
                d.modal(|h| unsafe {
                    use windows::core::HSTRING;
                    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING};
                    if !cfg!(debug_assertions) {
                        MessageBoxW(Some(h), &HSTRING::from(tr!("Outro programa está usando o arquivo das tarefas. Feche-o e abra de novo.")), &HSTRING::from(tr!("Lista de tarefas")), MB_ICONWARNING);
                    }
                }, |_, d, _| {
                    d.quit();
                    Ok(())
                });
            }
        }
        Ok(s)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let v = match self.view {
            View::Day => "dia".into(),
            View::Star => "importantes".into(),
            View::Dates => "datas".into(),
            View::All => "todas".into(),
            View::List(l) => l.to_string(),
        };
        vec![("vista", v), ("feitas", if self.folded { "0" } else { "1" }.into())]
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        self.settle(d);
        self.leave(d);
        if !self.save(d) && !win::leaving() {
            return false;
        }
        if cfg!(debug_assertions) || win::leaving() || book::next(&self.book.tasks, (time::now(), u64::MAX)).is_none() {
            win::tray(d.hwnd, None);
            return true;
        }
        // Fechar não pode calar um aviso: fica quieto na bandeja.
        self.tray = true;
        win::hide(d.hwnd);
        win::tray(d.hwnd, Some(tr!("Lista de tarefas")));
        d.store();
        false
    }
    fn placed(&mut self, d: &mut Desk<Self>, _: bool) -> Result<()> {
        d.free = 120.0;
        d.paint();
        Ok(())
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        self.build();
        self.draw_bar(p, ui);
        self.draw_side(p, ui);
        if !self.shut(ui.size.0) {
            self.draw_main(p, ui);
        }
        if self.panel {
            self.draw_panel(p, ui);
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        (!self.shut(size.0)).then(|| (self.list(size), self.lines.last().map_or(1.0, |l| l.1 + l.2 + 6.0)))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        self.draw_lines(p, ui);
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        if let Act::Field(n) = a {
            if !self.held {
                self.focus(d, n);
            }
            // Uma hora se troca inteira.
            if n == TIME {
                self.fields[TIME].mark_all();
                return Ok(());
            }
            let i = if n == NOTE { self.note.at(at, &self.fields[n]) } else { d.gfx.shared.char_at(&self.fields[n].string(), 13.0, 400, at.0 - self.left[n]) };
            if self.held { self.fields[n].caret = i } else { self.fields[n].mark(i, i) }
            self.held = !end;
            self.note.follow = n == NOTE;
            return Ok(());
        }
        let y = at.1 - self.list(d.size).y + d.unrolled();
        self.whole = d.size;
        let p = self.pull.get_or_insert(Pull { act: a, from: at, at, y: 0.0, moved: false });
        p.at = at;
        p.y = y;
        p.moved |= (at.0 - p.from.0).abs() + (at.1 - p.from.1).abs() > 6.0;
        if !end {
            // Perto das pontas, a lista anda.
            let v = self.list(d.size);
            if matches!(a, Act::Task(_)) && at.0 > v.x && self.pull.as_ref().is_some_and(|p| p.moved) {
                let by = if at.1 < v.y + 24.0 { -14.0 } else if at.1 > v.bottom() - 24.0 { 14.0 } else { 0.0 };
                if by != 0.0 {
                    d.scroll_to(d.unrolled() + by, None)?;
                }
            }
            return Ok(());
        }
        let Some(p) = self.pull.take() else { return Ok(()) };
        self.settle(d);
        if p.moved {
            return self.dropped(d, p);
        }
        match a {
            Act::Task(id) => self.select(d, Some(id), true),
            Act::List(l) => self.go(d, View::List(l)),
            _ => {}
        }
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        self.settle(d);
        d.paint();
        let (today, no) = (self.today(), || Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None });
        let item = |on: bool, text: &'static str, act: Act| Row::Item(Item { icon: if on { '\u{E73E}' } else { ' ' }, text, keys: "", on: true, red: false, act });
        match a {
            Act::Nothing | Act::Task(_) => {}
            Act::Field(i) => self.focus(d, i),
            Act::ClearFind => {
                self.fields[FIND] = Field::default();
                self.focus(d, ADD);
                self.build();
            }
            Act::View(v) => self.go(d, v),
            Act::List(l) => self.go(d, View::List(l)),
            Act::ListMenu(l) => {
                let at = d.mouse.unwrap_or((SIDE, BAR + 60.0));
                return d.menu(at, &[
                    Row::Item(Item { icon: '\u{E8AC}', text: tr!("Renomear"), keys: "F2", on: true, red: false, act: Act::Rename(l) }),
                    Row::Line,
                    Row::Item(Item { icon: '\u{E74D}', text: tr!("Apagar a lista…"), keys: "", on: true, red: true, act: Act::DropList(l) }),
                ]);
            }
            Act::NewList => {
                self.leave(d);
                let id = self.book.id();
                self.change(d, None, |b| b.lists.push((id, tr!("Lista nova").into())));
                self.go(d, View::List(id));
                self.slide[0] = f32::MAX;
                return self.act(d, Act::Rename(id));
            }
            Act::Rename(l) => {
                self.leave(d);
                self.fields[NAME] = Field::new(self.name(l).unwrap_or_default());
                self.naming = l;
                self.focus(d, NAME);
            }
            Act::DropList(l) => {
                let n = self.book.tasks.iter().filter(|t| t.list == l).count();
                let name = self.name(l).unwrap_or_default().to_string();
                let s = match n {
                    0 => tr!("“{}” está vazia.", name),
                    1 => tr!("“{}” sai, com a tarefa que está nela. Ctrl+Z traz de volta enquanto o programa estiver aberto.", name),
                    _ => tr!("“{}” sai, com as {} tarefas que estão nela, contando as feitas. Ctrl+Z traz de volta enquanto o programa estiver aberto.", name, n),
                };
                return d.ask(tr!("Apagar a lista?"), s, vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::DropListNow(l)) }, no()]);
            }
            Act::DropListNow(l) => {
                self.select(d, None, false);
                self.change(d, None, |b| {
                    b.lists.retain(|x| x.0 != l);
                    b.tasks.retain(|t| t.list != l);
                });
                d.say(tr!("Lista apagada. Ctrl+Z traz de volta"));
            }
            Act::Add => self.add(d),
            Act::Literal => self.literal = true,
            Act::Done(id) => self.toggle(d, id),
            Act::Star(id) => self.change(d, None, |b| b.edit(id, |t| t.star = !t.star)),
            Act::Mine(id) => self.change(d, None, |b| b.edit(id, |t| t.mine = if t.mine == Some(today) { None } else { Some(today) })),
            Act::Drop(id) => {
                let v = self.order();
                let i = v.iter().position(|x| *x == id);
                let next = i.and_then(|i| v.get(i + 1).or(i.checked_sub(1).and_then(|i| v.get(i)))).copied();
                self.select(d, next, false);
                self.change(d, None, |b| b.tasks.retain(|t| t.id != id));
                d.say(tr!("Apagada. Ctrl+Z traz de volta"));
            }
            Act::Folded => {
                self.folded = !self.folded;
                self.build();
                d.store();
            }
            Act::Close => {
                let at = self.at;
                self.select(d, at, false);
            }
            Act::Dates(id) => {
                let now = self.book.at(id).and_then(|t| t.day);
                let week = today + 7 - time::weekday(today);
                let of = |d: i64| forever(lang::t(time::DAYS[time::weekday(d) as usize]).chars().take(3).collect());
                let row = |icon, text, keys, act| Row::Item(Item { icon, text, keys, on: true, red: false, act });
                let mut v = vec![
                    row('\u{E8D1}', tr!("Hoje"), of(today), Act::SetDay(id, Some(today))),
                    row('\u{E72A}', tr!("Amanhã"), of(today + 1), Act::SetDay(id, Some(today + 1))),
                    row('\u{E8C0}', tr!("Próxima semana"), of(week), Act::SetDay(id, Some(week))),
                    row('\u{E787}', tr!("Escolher uma data…"), "", Act::Calendar(id)),
                ];
                if now.is_some() {
                    v.extend([Row::Line, row('\u{E894}', tr!("Tirar a data"), "", Act::SetDay(id, None))]);
                }
                let at = self.spot(d, false);
                return d.menu(at, &v);
            }
            Act::SetDay(id, day) => {
                self.month = None;
                self.change(d, None, |b| b.edit(id, |t| t.set_day(day)));
                self.fill();
            }
            Act::Calendar(id) => {
                let day = self.book.at(id).and_then(|t| t.day).unwrap_or(today);
                self.select(d, Some(id), true);
                self.month = if self.month.is_some() { None } else { Some(day) };
                self.focus = FIELDS;
            }
            Act::Turn(n) => self.month = self.month.map(|m| time::month_day(m, n, time::civil(m).2)),
            Act::Pick(day) => {
                self.focus = ADD;
                if let Some(id) = self.at {
                    return self.act(d, Act::SetDay(id, Some(day)));
                }
            }
            Act::NoTime(id) => {
                self.fields[TIME] = Field::default();
                self.change(d, None, |b| b.edit(id, |t| t.time = None));
            }
            Act::Rules(id) => {
                let now = self.book.at(id).and_then(|t| t.rule);
                let v: Vec<Row<Act>> = std::iter::once(None).chain(book::RULES.iter().map(|r| Some(r.0))).map(|r| item(r == now, rule_name(r), Act::SetRule(id, r))).collect();
                let at = self.spot(d, false);
                return d.menu(at, &v);
            }
            Act::SetRule(id, r) => self.change(d, None, |b| b.edit(id, |t| t.set_rule(r, today))),
            Act::Lists(id) => {
                let now = self.book.at(id).map_or(0, |t| t.list);
                let mut v = vec![item(now == 0, tr!("Nenhuma lista"), Act::SetList(id, 0))];
                // Um menu maior que a janela não ajuda: o resto se faz arrastando.
                v.extend(self.book.lists.iter().take(((d.size.1 - 80.0) / 34.0) as usize).map(|l| item(now == l.0, forever(l.1.clone()), Act::SetList(id, l.0))));
                let at = self.spot(d, false);
                return d.menu(at, &v);
            }
            Act::SetList(id, l) => {
                self.change(d, None, |b| b.edit(id, |t| t.list = l));
                if let (Some(n), View::List(v)) = (self.name(l).map(String::from), self.view) {
                    if v != l {
                        d.say(tr!("Foi para {}", n));
                    }
                }
            }
            Act::Step(i) => {
                if let Some(id) = self.at {
                    self.change(d, None, |b| b.edit(id, |t| if let Some(s) = t.steps.get_mut(i) { s.done = !s.done }));
                }
            }
            Act::EditStep(i) => {
                self.leave(d);
                if let Some(s) = self.at.and_then(|a| self.book.at(a)).and_then(|t| t.steps.get(i)) {
                    self.fields[LINE] = Field::new(&s.text);
                    (self.line, self.focus) = (i, LINE);
                }
            }
            Act::DropStep(i) => {
                if self.focus == LINE {
                    self.focus = STEP;
                }
                if let Some(id) = self.at {
                    self.change(d, None, |b| b.edit(id, |t| if i < t.steps.len() { t.steps.remove(i); }));
                }
            }
            Act::More => {
                let row = |icon, text, keys, on, act| Row::Item(Item { icon, text, keys, on, red: false, act });
                let v = [
                    row('\u{E7A7}', tr!("Desfazer"), "Ctrl+Z", !self.back.is_empty(), Act::Undo),
                    row('\u{E7A6}', tr!("Refazer"), "Ctrl+Y", !self.ahead.is_empty(), Act::Redo),
                    Row::Line,
                    row(if boot::on(BOOT) { '\u{E73E}' } else { ' ' }, tr!("Abrir junto com o Windows"), "", true, Act::Boot),
                ];
                return d.menu((d.size.0 - 290.0, BAR + 2.0), &v);
            }
            Act::Boot => {
                let on = !boot::on(BOOT);
                d.say(if !boot::set(BOOT, on) { tr!("O Windows não deixou mudar") } else if on { tr!("Os lembretes chegam mesmo sem abrir a lista") } else { tr!("Não abre mais com o Windows") });
            }
            Act::Undo | Act::Redo => self.undo(d, a == Act::Redo),
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Timer(TICK) => self.remind(d),
            Ev::Timer(SAVE) => {
                self.save(d);
            }
            Ev::Timer(ANIM) => {
                if self.doing.is_some_and(|x| x.1.elapsed() < DONE + Duration::from_millis(120)) {
                    d.paint();
                } else {
                    self.settle(d);
                }
            }
            Ev::Settings => {
                self.first = first_day();
                d.paint();
            }
            Ev::Lost => self.pull = None,
            Ev::Leave | Ev::Move(..) => {
                let new = d.mouse.and_then(|m| self.under(d, m));
                if std::mem::replace(&mut self.hover, new) != new {
                    d.paint();
                }
            }
            Ev::Tray(false) => {
                self.show(d);
                if let Some(id) = self.called.take().filter(|i| self.book.at(*i).is_some()) {
                    self.go(d, View::Day);
                    self.select(d, Some(id), true);
                }
            }
            Ev::Tray(true) => d.modal(|h| win::tray_menu(h, &[tr!("Abrir a lista de tarefas"), tr!("Sair e não avisar mais nada")]), |app, d, i| {
                match i {
                    Some(0) => app.show(d),
                    Some(_) => {
                        app.save(d);
                        win::tray(d.hwnd, None);
                        unsafe { PostQuitMessage(0) };
                    }
                    None => {}
                }
                Ok(())
            }),
            Ev::Drop => {
                win::dropped();
                self.show(d);
            }
            Ev::Wheel(n, x, y) => {
                let (x, y) = (x as f32 / d.k, y as f32 / d.k);
                let by = n as f32 / 120.0 * 66.0;
                let i = if self.side(d.size).contains(x, y) { 0 } else { 1 };
                if i == 1 && (!self.panel || !self.details(d.size).contains(x, y)) {
                    return Ok(());
                }
                if i == 0 || !self.note.room().contains(x, y) || !self.note.wheel(n) {
                    self.slide[i] = (self.slide[i] - by).clamp(0.0, self.slack[i]);
                }
                d.paint();
            }
            Ev::Right(..) => {
                let at = d.mouse.unwrap_or_default();
                match self.under(d, at) {
                    Some(Act::Task(id)) => return self.menu(d, id, at),
                    Some(Act::List(l)) => return self.act(d, Act::ListMenu(l)),
                    _ => {}
                }
            }
            Ev::Double(..) if self.focus < FIELDS => {
                self.fields[self.focus].mark_all();
                d.paint();
            }
            Ev::Char(c) if self.focus < FIELDS && !(win::held(VK_CONTROL) && !win::held(VK_MENU)) && (!c.is_control() || c == '\r' && self.focus == NOTE) => {
                // Com o campo vazio, o espaço marca a tarefa escolhida.
                if c == ' ' && self.focus == ADD && self.fields[ADD].is_empty() {
                    if let Some(id) = self.at {
                        return self.act(d, Act::Done(id));
                    }
                }
                self.fields[self.focus].insert(&if c == '\r' { '\n' } else { c }.to_string());
                self.note.follow = self.focus == NOTE;
                self.typed(d);
            }
            Ev::Key(k) => return self.key(d, VIRTUAL_KEY(k)),
            _ => {}
        }
        Ok(())
    }
}
impl Todo {
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL) && !win::held(VK_MENU), win::held(VK_SHIFT));
        let f = self.focus;
        d.paint();
        // Escolhendo um dia com as setas.
        if let Some(m) = self.month.filter(|_| f == FIELDS) {
            let to = match k {
                VK_LEFT => m - 1,
                VK_RIGHT => m + 1,
                VK_UP => m - 7,
                VK_DOWN => m + 7,
                VK_PRIOR => return self.act(d, Act::Turn(-1)),
                VK_NEXT => return self.act(d, Act::Turn(1)),
                VK_RETURN => return self.act(d, Act::Pick(m)),
                _ => {
                    (self.month, self.focus) = (None, ADD);
                    if k == VK_ESCAPE {
                        return Ok(());
                    }
                    return self.key(d, k);
                }
            };
            self.month = Some(to);
            return Ok(());
        }
        let bare = f == ADD && self.fields[ADD].is_empty();
        match (k, self.at) {
            (VK_ESCAPE, _) => match f {
                ADD if !bare => {
                    self.fields[ADD] = Field::default();
                    self.typed(d);
                }
                FIND if !self.fields[FIND].is_empty() => return self.act(d, Act::ClearFind),
                NAME => {
                    self.fields[NAME] = Field::default();
                    self.leave(d);
                }
                TITLE | STEP | LINE | TIME | NOTE | FIND => {
                    self.leave(d);
                    self.focus = ADD;
                }
                _ if self.panel => return self.act(d, Act::Close),
                _ => self.select(d, None, false),
            },
            (VK_Z | VK_Y, _) if ctrl => return self.act(d, if k == VK_Y || shift { Act::Redo } else { Act::Undo }),
            (VK_N, _) if ctrl && shift => return self.act(d, Act::NewList),
            (VK_N, _) if ctrl => {
                if self.shut(d.size.0) {
                    let at = self.at;
                    self.select(d, at, false);
                }
                self.focus(d, ADD);
            }
            (VK_F, _) if ctrl => self.focus(d, FIND),
            (VK_S, _) if ctrl => {
                self.leave(d);
                self.save(d);
            }
            (VK_W, _) if ctrl => d.quit(),
            (VK_1, _) if ctrl => return self.act(d, Act::View(View::Day)),
            (VK_2, _) if ctrl => return self.act(d, Act::View(View::Star)),
            (VK_3, _) if ctrl => return self.act(d, Act::View(View::Dates)),
            (VK_4, _) if ctrl => return self.act(d, Act::View(View::All)),
            (VK_TAB, _) if ctrl => {
                let mut v = vec![View::Day, View::Star, View::Dates, View::All];
                v.extend(self.book.lists.iter().map(|l| View::List(l.0)));
                let i = v.iter().position(|x| *x == self.view).unwrap_or(0);
                return self.act(d, Act::View(v[(i + if shift { v.len() - 1 } else { 1 }) % v.len()]));
            }
            (VK_TAB, _) => {
                let v: &[usize] = if self.panel { &[ADD, TITLE, STEP, TIME, NOTE] } else { &[ADD, FIND] };
                let v = if self.shut(d.size.0) { &v[1..] } else { v };
                let i = v.iter().position(|x| *x == f);
                self.focus(d, v[i.map_or(0, |i| (i + if shift { v.len() - 1 } else { 1 }) % v.len())]);
                self.reveal();
            }
            (VK_F2, _) => {
                if let (View::List(l), None) = (self.view, self.at) {
                    return self.act(d, Act::Rename(l));
                }
                if let Some(id) = self.at {
                    self.select(d, Some(id), true);
                    self.focus(d, TITLE);
                }
            }
            (VK_I, Some(id)) if ctrl => return self.act(d, Act::Star(id)),
            (VK_T, Some(id)) if ctrl => return self.act(d, Act::Mine(id)),
            (VK_D, Some(id)) if ctrl => {
                // Pelo teclado o menu nasce na tarefa, e não onde o ponteiro ficou.
                let was = d.mouse.take();
                let r = self.act(d, Act::Dates(id));
                d.mouse = was;
                return r;
            }
            (VK_UP | VK_DOWN, Some(id)) if ctrl && self.sortable() && f != NOTE => {
                let v = self.order();
                if let Some(i) = v.iter().position(|x| *x == id) {
                    let before = if k == VK_UP { i.checked_sub(1).map(|i| v[i]) } else { v.get(i + 2).copied() };
                    if k == VK_DOWN && i + 1 < v.len() || before.is_some() {
                        self.change(d, None, |b| b.shift(id, before, v.last().copied()));
                    }
                }
            }
            (VK_UP | VK_DOWN, _) if [ADD, FIND].contains(&f) => return self.step(d, k == VK_DOWN),
            (VK_RETURN, at) => match f {
                ADD if !bare => return self.act(d, Act::Add),
                ADD => {
                    if let Some(id) = at {
                        self.select(d, Some(id), !self.panel);
                    }
                }
                FIND => {
                    if let Some(id) = at.or(self.order().first().copied()) {
                        self.select(d, Some(id), true);
                    }
                }
                STEP => {
                    let s = text_of(&self.fields[STEP]);
                    if let Some(id) = at.filter(|_| !s.is_empty()) {
                        self.fields[STEP] = Field::default();
                        self.change(d, None, |b| b.edit(id, |t| t.steps.push(Step { text: s, done: false })));
                        self.reveal();
                    }
                }
                NOTE => {}
                _ => self.leave(d),
            },
            (VK_DELETE, Some(id)) if bare => return self.act(d, Act::Drop(id)),
            (VK_APPS | VK_F10, Some(id)) => {
                let at = self.spot(d, true);
                return self.menu(d, id, at);
            }
            _ if f >= FIELDS => {}
            (VK_V, _) if ctrl => {
                let t = ops::text().unwrap_or_default();
                let t: String = if f == NOTE { t.replace("\r\n", "\n").chars().filter(|c| matches!(c, '\n' | '\t') || !c.is_control()).take(50_000).collect() } else { t.chars().map(|c| if c.is_control() { ' ' } else { c }).take(1000).collect::<String>().trim().into() };
                self.fields[f].insert(&t);
                self.note.follow = f == NOTE;
                self.typed(d);
            }
            (VK_C | VK_X, _) if ctrl => {
                let t = self.fields[f].marked();
                if !t.is_empty() && ops::put_text(d.hwnd, &t.replace('\n', "\r\n")).is_ok() && k == VK_X {
                    self.fields[f].insert("");
                    self.typed(d);
                }
            }
            (VK_UP | VK_DOWN | VK_HOME | VK_END, _) if f == NOTE && !ctrl => self.note.step(&mut self.fields[NOTE], k, shift),
            _ => {
                let did = self.fields[f].key(k, ctrl, shift);
                self.note.follow = f == NOTE && did != Did::Nothing;
                if did == Did::Changed {
                    self.typed(d);
                }
            }
        }
        Ok(())
    }
}

fn main() {
    // Uma lista só: a segunda cópia chama a que já está aberta, mesmo escondida.
    if win::hand_over(Todo::ABOUT.class, None) {
        return;
    }
    shell::run::<Todo>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cada_tarefa_nas_suas_vistas() {
        let t = |go: fn(&mut Task)| {
            let mut t = Task { id: 1, list: 7, ..Task::default() };
            go(&mut t);
            [View::Day, View::Star, View::Dates, View::All, View::List(7), View::List(8)].map(|v| inside(&t, v, 100) as u8)
        };
        assert_eq!(t(|_| {}), [0, 0, 0, 1, 1, 0]);
        assert_eq!(t(|t| t.star = true), [0, 1, 0, 1, 1, 0]);
        assert_eq!(t(|t| t.day = Some(99)), [1, 0, 1, 1, 1, 0]);
        assert_eq!(t(|t| t.day = Some(101)), [0, 0, 1, 1, 1, 0]);
        assert_eq!(t(|t| t.mine = Some(100)), [1, 0, 0, 1, 1, 0]);
        assert_eq!(t(|t| t.mine = Some(99)), [0, 0, 0, 1, 1, 0]);
        // Feita ontem já não é de hoje.
        assert_eq!(t(|t| (t.day, t.done) = (Some(99), Some(99 * DAY)))[0], 0);
    }
    #[test]
    fn como_se_diz() {
        assert_eq!(say(101, Some(840), Some(Rule::Month), 100), "Amanhã, 14:00 · Todo mês");
        assert_eq!(say(100, None, None, 100), "Hoje");
    }
}
