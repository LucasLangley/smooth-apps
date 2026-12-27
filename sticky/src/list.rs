//! A janela que mostra todas as notas, e as apagadas. Lê a pasta de novo sempre que algo muda nela.
use crate::note::AWAY;
use crate::paper::{self, ink};
use crate::store::{self, Note, COLORS, FOLDER};
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{boot, files, item, lang, ops, style, tr};
use smooth_compose::{Align, Painter, TextStyle};
use smooth_shapes::color::Palette;
use smooth_shapes::{rect, Rect};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use windows::core::Result;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const READ: usize = MINE;
const DAY: usize = MINE + 1;
const CARD: f32 = 118.0;
const GAP: f32 = 10.0;
/// O nome no registro do Windows, para abrir com ele.
const BOOT: &str = "Smooth Sticky";
const MONTHS: [&str; 12] = ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"];

#[derive(Clone, Copy, PartialEq)]
pub enum Act {
    Find,
    Clear,
    New,
    Tab(bool),
    Card(u64),
    More(u64),
    Open(u64),
    Colors(u64),
    Color(u64, u8),
    Trash(u64),
    Back(u64),
    Forget(u64),
    ForgetNow(u64),
    Empty,
    EmptyNow,
    Boot,
}
/// Notas já lidas, com a data e o tamanho do arquivo: só as que mudaram são lidas de novo.
type Read = HashMap<u64, (Option<SystemTime>, u64, Note)>;
pub struct List {
    dir: PathBuf,
    notes: Read,
    gone: Read,
    open: HashSet<u64>,
    /// Mostrando as apagadas.
    bin: bool,
    shown: Vec<u64>,
    find: Field,
    left: f32,
    held: bool,
    /// O cartão escolhido com o teclado.
    at: Option<u64>,
    last: Option<u64>,
    watch: [u32; 2],
    boot: bool,
}
fn refresh(dir: &Path, all: &mut Read) {
    let ids = store::ids(dir);
    all.retain(|i, _| ids.contains(i));
    for i in ids {
        let Ok(m) = std::fs::metadata(store::path(dir, i)) else { continue };
        let key = (m.modified().ok(), m.len());
        if all.get(&i).is_none_or(|n| (n.0, n.1) != key) {
            if let Some(n) = Note::load(dir, i) {
                all.insert(i, (key.0, key.1, n));
            }
        }
    }
}
fn matches(n: &Note, q: &str) -> bool {
    let t = files::plain(&n.text);
    q.split_whitespace().all(|w| t.contains(w))
}
/// Dia, mês e ano de um dia contado desde 1970.
fn civil(z: i64) -> (i64, usize, i64) {
    let z = z + 719468;
    let e = z.div_euclid(146097);
    let o = z - e * 146097;
    let y = (o - o / 1460 + o / 36524 - o / 146096) / 365;
    let n = o - (365 * y + y / 4 - y / 100);
    let m = (5 * n + 2) / 153;
    (n - (153 * m + 2) / 5 + 1, (m + 2) as usize % 12, y + e * 400 + (m >= 10) as i64)
}
/// Hoje, só a hora; antes, o dia. Os dois no relógio daqui, em segundos.
fn when(t: i64, now: i64) -> String {
    let (d, today) = (t.div_euclid(86400), now.div_euclid(86400));
    let ((k, m, y), s) = (civil(d), t.rem_euclid(86400));
    let mon: String = lang::t(MONTHS[m]).chars().take(3).collect();
    match today - d {
        0 => format!("{:02}:{:02}", s / 3600, s / 60 % 60),
        1 => tr!("Ontem").into(),
        _ if y == civil(today).2 => if lang::english() { format!("{mon} {k}") } else { format!("{k} {mon}") },
        _ => if lang::english() { format!("{mon} {k}, {y}") } else { format!("{k} {mon} {y}") },
    }
}
fn color_name(i: usize) -> &'static str {
    [tr!("Amarelo"), tr!("Verde"), tr!("Azul"), tr!("Rosa"), tr!("Roxo"), tr!("Cinza")][i % 6]
}

impl List {
    fn all(&self) -> &Read {
        if self.bin { &self.gone } else { &self.notes }
    }
    fn get(&self, id: u64) -> Option<&Note> {
        self.all().get(&id).map(|n| &n.2)
    }
    fn reload(&mut self, d: &mut Desk<Self>) {
        refresh(&self.dir, &mut self.notes);
        refresh(&store::trash(&self.dir), &mut self.gone);
        self.open = store::windows().into_iter().map(|w| w.0).collect();
        self.sort(d);
    }
    fn sort(&mut self, d: &mut Desk<Self>) {
        let q = files::plain(self.find.string().trim());
        let mut v: Vec<&Note> = self.all().values().map(|n| &n.2).filter(|n| matches(n, &q)).collect();
        v.sort_by_key(|n| std::cmp::Reverse((n.when, n.id)));
        self.shown = v.into_iter().map(|n| n.id).collect();
        if self.at.is_some_and(|a| !self.shown.contains(&a)) {
            self.at = None;
        }
        let n = self.notes.len();
        d.sub = match n {
            0 => String::new(),
            1 => tr!("1 nota").into(),
            _ => tr!("{} notas", n),
        };
        d.paint();
    }
    fn open(&self, id: u64) {
        match store::window(id) {
            Some(h) => win::show(h),
            None => store::spawn(&["--nota", &id.to_string()]),
        }
    }
    /// Pede à janela da nota, se está aberta; senão muda aqui, com a nota só para nós.
    fn change(&mut self, d: &mut Desk<Self>, id: u64, ask: &str, go: impl FnOnce(&Path, Note) -> bool) {
        let ok = match store::window(id) {
            Some(h) => win::tell(h, ask.as_ref()),
            None => match (store::lock(id), Note::load(&self.dir, id)) {
                (Some(_own), Some(n)) => go(&self.dir, n),
                _ => false,
            },
        };
        if !ok {
            d.say(tr!("Não foi possível mudar esta nota"));
        }
        self.reload(d);
    }
    fn trash(&mut self, d: &mut Desk<Self>, id: u64) {
        let i = self.shown.iter().position(|x| *x == id).unwrap_or(0);
        self.change(d, id, "apagar", |dir, n| Note { open: false, ..n }.save(dir) && store::carry(id, dir, &store::trash(dir)));
        if !self.notes.contains_key(&id) {
            self.last = Some(id);
            self.at = self.at.and(self.shown.get(i.min(self.shown.len().saturating_sub(1))).copied());
            d.say(tr!("Foi para Apagadas. Ctrl+Z traz de volta"));
        }
    }
    fn back(&mut self, d: &mut Desk<Self>, id: u64) {
        let ok = store::carry(id, &store::trash(&self.dir), &self.dir);
        d.say(if ok { tr!("A nota voltou") } else { tr!("Não foi possível trazer de volta") });
        self.last = self.last.filter(|l| *l != id);
        self.reload(d);
    }

    fn top(&self) -> f32 {
        BAR + 4.0 + 38.0 + 8.0 + 36.0 + 10.0
    }
    fn foot(&self) -> f32 {
        if self.bin && self.gone.is_empty() { 0.0 } else { 50.0 }
    }
    fn view(&self, (w, h): (f32, f32)) -> Rect {
        rect(0.0, self.top(), w, h - self.top() - self.foot())
    }
    fn grid(w: f32) -> (usize, f32) {
        let w = w - PAD * 2.0;
        let n = ((w + GAP) / (230.0 + GAP)).floor().max(1.0);
        (n as usize, (w - GAP * (n - 1.0)) / n)
    }
    fn cell(&self, i: usize, w: f32) -> Rect {
        let (n, cw) = Self::grid(w);
        rect(PAD + (i % n) as f32 * (cw + GAP), (i / n) as f32 * (CARD + GAP), cw, CARD)
    }
    fn step(&mut self, d: &mut Desk<Self>, by: isize) -> Result<()> {
        if self.shown.is_empty() {
            return Ok(());
        }
        let now = self.at.and_then(|a| self.shown.iter().position(|x| *x == a));
        let to = now.map_or(if by < 0 { self.shown.len() - 1 } else { 0 }, |i| (i as isize + by).clamp(0, self.shown.len() as isize - 1) as usize);
        self.at = Some(self.shown[to]);
        let (r, v) = (self.cell(to, d.size.0), self.view(d.size));
        let y = d.unrolled();
        d.scroll_to(y.clamp((r.bottom() - v.h + 6.0).max(0.0), r.y.max((r.bottom() - v.h + 6.0).max(0.0))), d.theme.motion.sink())
    }
    fn menu(&mut self, d: &mut Desk<Self>, id: u64, at: (f32, f32)) -> Result<()> {
        self.at = Some(id);
        let i = |icon, text, keys, act, red| Row::Item(Item { icon, text, keys, on: true, red, act });
        let v = if self.bin {
            vec![i('\u{E7A7}', tr!("Trazer de volta"), "Enter", Act::Back(id), false), Row::Line, i('\u{E74D}', tr!("Apagar de vez…"), "Del", Act::Forget(id), true)]
        } else {
            vec![i('\u{E8A7}', if self.open.contains(&id) { tr!("Mostrar") } else { tr!("Abrir") }, "Enter", Act::Open(id), false), i('\u{E790}', tr!("Mudar a cor"), "Ctrl+K", Act::Colors(id), false), Row::Line, i('\u{E74D}', tr!("Apagar"), "Del", Act::Trash(id), true)]
        };
        d.menu(at, &v)
    }
    /// Onde nasce um menu pedido pelo teclado.
    fn spot(&self, d: &Desk<Self>, id: u64) -> (f32, f32) {
        let i = self.shown.iter().position(|x| *x == id).unwrap_or(0);
        let r = self.cell(i, d.size.0);
        (r.x + 24.0, (self.top() + r.y - d.unrolled() + 40.0).clamp(self.top(), d.size.1 - 40.0))
    }
    /// A caixa ou o ponto no começo de uma linha; devolve onde o texto começa.
    fn mark(&self, p: &Painter, pal: &Palette, c: Option<char>, x: f32, y: f32, size: f32) -> f32 {
        match c {
            None => x,
            Some(paper::DOT) => {
                p.circle(x + 3.0, y + 0.5, 2.0, pal.text.alpha(0.7));
                x + 11.0
            }
            Some(c) => {
                p.icon(if c == paper::DONE { '\u{E73A}' } else { '\u{E739}' }, rect(x, y - 7.0, 13.0, 14.0), size, pal.text.alpha(0.78));
                x + 19.0
            }
        }
    }
    fn card(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect, n: &Note) {
        let i = ink(n.color, ui.pal.dark);
        let on = self.at == Some(n.id);
        p.fill(r, 14.0, i.back);
        p.stroke(r, 14.0, if on { 2.0 } else { 1.0 }, if on { ui.pal.accent } else { i.pal.text.alpha(0.1) });
        let t: String = paper::show(&n.text).chars().take(500).collect();
        let mut l = t.lines().filter(|l| !l.trim_matches(|c: char| c.is_whitespace() || paper::is_mark(c)).is_empty());
        let q = rect(r.x + 14.0, r.y + 33.0, r.w - 28.0, 52.0);
        // Uma primeira linha comprida continua embaixo.
        let first = l.next().map(|s| (paper::cut(s), s));
        let ((mark, title), all) = first.unwrap_or(((None, tr!("Nota vazia")), ""));
        let x = self.mark(p, &i.pal, mark, q.x, r.y + 20.0, 13.5);
        let room = r.right() - 40.0 - x;
        let (a, more) = if p.measure(title, 13.5, 600) > room { item::split(p, title, room, 13.5, 600) } else { (title, "") };
        p.text(a, rect(x, r.y + 9.0, room, 22.0), style(13.5, 600, if all.is_empty() { i.pal.dim } else { i.pal.text }, Align::Left));
        let line = p.height("x", 12.5, 400, 100.0).max(1.0);
        let mut y = q.y;
        for s in std::iter::once(more).filter(|s| !s.is_empty()).chain(l).take(3) {
            // Quebra a linha comprida enquanto há lugar; a última acaba em reticências.
            let fit = ((q.bottom() - y + 1.0) / line).floor();
            if fit < 1.0 {
                break;
            }
            let (mark, s) = paper::cut(s);
            let x = self.mark(p, &i.pal, mark, q.x, y + line / 2.0, 12.5);
            let w = q.right() - x;
            let h = p.height(s, 12.5, 400, w).min(fit * line);
            let st = style(12.5, 400, i.pal.text.alpha(0.78), Align::Left);
            p.text(s, rect(x, y, w, h + 1.0), if h > line * 1.5 { TextStyle { wrap: true, ..st } } else { st });
            y += h;
        }
        let foot = rect(r.x + 14.0, r.bottom() - 27.0, r.w - 28.0, 18.0);
        p.text(&when(n.when + store::ahead(), store::now() + store::ahead()), foot, style(11.5, 450, i.pal.dim, Align::Left));
        if !self.bin && self.open.contains(&n.id) {
            p.text(tr!("Aberta"), foot, style(11.5, 550, i.pal.accent, Align::Right));
        }
        ui.round(r, 14.0, Act::Card(n.id));
        let m = rect(r.right() - 38.0, r.y + 6.0, 30.0, 28.0);
        p.icon('\u{E712}', m, 13.0, i.pal.dim);
        ui.push_tip(m, Act::More(n.id), tr!("Mais"));
    }
}

impl Program for List {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothSticky", name: "Notas adesivas", folder: FOLDER, icon: '\u{E70B}', size: (420.0, 600.0), min: (320.0, 380.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let dir = store::dir();
        let _ = std::fs::create_dir_all(store::trash(&dir));
        let watch = [ops::watch(d.hwnd, &dir), ops::watch(d.hwnd, &store::trash(&dir))];
        let mut s = List { dir, notes: Read::new(), gone: Read::new(), open: HashSet::new(), bin: false, shown: vec![], find: Field::default(), left: 0.0, held: false, at: None, last: None, watch, boot: boot::on(BOOT) };
        if AWAY != 0 {
            let mut r = RECT::default();
            unsafe {
                GetWindowRect(d.hwnd, &mut r)?;
                SetWindowPos(d.hwnd, None, AWAY, r.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE)?;
            }
        }
        s.reload(d);
        d.free = 44.0;
        // "Hoje" muda à meia-noite.
        d.timer(DAY, 60_000);
        Ok(s)
    }
    fn closing(&mut self, _: &mut Desk<Self>) -> bool {
        self.watch.iter().for_each(|w| ops::unwatch(*w));
        true
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, (w, h)) = (ui.pal, ui.size);
        let b = ui.bar;
        ui.icon(p, rect(b.right() - 36.0, b.y, 34.0, 34.0), '\u{E710}', false, tr!("Nova nota (Ctrl+N)"), Act::New);
        let f = rect(PAD, BAR + 4.0, w - PAD * 2.0, 38.0);
        self.left = ui.field(p, f, '\u{E721}', if self.bin { tr!("Procurar nas apagadas") } else { tr!("Procurar nas notas") }, &self.find, true, Act::Find);
        if !self.find.is_empty() {
            ui.icon(p, rect(f.right() - 34.0, f.y + 4.0, 30.0, 30.0), '\u{E894}', false, tr!("Limpar"), Act::Clear);
        }
        let gone = if self.gone.is_empty() { tr!("Apagadas").into() } else { tr!("Apagadas ({})", self.gone.len()) };
        ui.choice(p, rect(PAD, f.bottom() + 8.0, w - PAD * 2.0, 36.0), &[(tr!("Notas"), Act::Tab(false)), (&gone, Act::Tab(true))], self.bin as usize);
        let v = self.view(ui.size);
        if self.shown.is_empty() {
            let c = v.center(v.w - 40.0, 130.0);
            let (icon, s) = match (self.find.is_empty(), self.bin) {
                (false, _) => ('\u{E721}', tr!("Nada encontrado")),
                (_, true) => ('\u{E74D}', tr!("Nenhuma nota apagada")),
                _ => ('\u{E70B}', tr!("Nenhuma nota ainda")),
            };
            p.icon(icon, rect(c.x, c.y, c.w, 40.0), 28.0, pal.faint);
            p.text(s, rect(c.x, c.y + 46.0, c.w, 24.0), style(14.0, 500, pal.dim, Align::Center));
            if self.find.is_empty() && !self.bin {
                ui.button(p, rect(c.cx() - 64.0, c.y + 84.0, 128.0, 36.0), tr!("Nova nota"), Tone::Accent, Act::New);
            }
        }
        if self.foot() > 0.0 {
            let y = h - self.foot();
            p.fill(rect(0.0, y, w, 1.0), 0.0, pal.line);
            if self.bin {
                ui.button(p, rect(w - PAD - 130.0, y + 8.0, 130.0, 34.0), tr!("Esvaziar"), Tone::Plain, Act::Empty);
            } else {
                p.text(tr!("Abrir com o Windows"), rect(PAD + 6.0, y + 6.0, w - 90.0, 20.0), style(13.0, 500, pal.text, Align::Left));
                p.text(tr!("As notas abertas voltam sozinhas"), rect(PAD + 6.0, y + 25.0, w - 90.0, 17.0), style(11.5, 400, pal.dim, Align::Left));
                ui.switch(p, w - PAD - 48.0, y + 13.0, self.boot, Act::Boot);
            }
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        let rows = self.shown.len().div_ceil(Self::grid(size.0).0);
        (rows > 0).then(|| (self.view(size), rows as f32 * (CARD + GAP)))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        for (i, id) in self.shown.iter().enumerate() {
            let r = self.cell(i, ui.size.0);
            if let Some(n) = self.get(*id).filter(|_| p.sees(r)) {
                self.card(p, ui, r, n);
            }
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        if a == Act::Find {
            let i = d.gfx.shared.char_at(&self.find.string(), 13.0, 400, at.0 - self.left);
            if self.held { self.find.caret = i } else { self.find.mark(i, i) }
            self.held = !end;
        }
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        let no = || Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None };
        match a {
            Act::Find => {}
            Act::Clear => {
                self.find = Field::default();
                self.sort(d);
            }
            Act::New => store::spawn(&["--nova"]),
            Act::Tab(b) => {
                (self.bin, self.at) = (b, None);
                self.sort(d);
                d.jump(0.0);
            }
            Act::Card(id) | Act::Open(id) if !self.bin => {
                self.at = Some(id);
                self.open(id);
            }
            Act::Card(id) | Act::More(id) => {
                let at = d.mouse.unwrap_or_default();
                return self.menu(d, id, at);
            }
            Act::Open(_) => {}
            Act::Colors(id) => {
                let now = self.get(id).map_or(0, |n| n.color as usize);
                let v: Vec<Row<Act>> = (0..COLORS.len()).map(|c| Row::Item(Item { icon: if c == now { '\u{E73E}' } else { ' ' }, text: color_name(c), keys: "", on: true, red: false, act: Act::Color(id, c as u8) })).collect();
                let at = self.spot(d, id);
                return d.menu(at, &v);
            }
            Act::Color(id, c) => self.change(d, id, &format!("cor {c}"), |dir, n| Note { color: c, ..n }.save(dir)),
            Act::Trash(id) => self.trash(d, id),
            Act::Back(id) => self.back(d, id),
            Act::Forget(id) => {
                let t = self.get(id).map(|n| paper::bare(&n.text)).unwrap_or_default();
                let mut s: String = t.lines().find(|l| !l.trim().is_empty()).unwrap_or(tr!("Nota vazia")).trim().chars().take(61).collect();
                if s.chars().count() > 60 {
                    s = format!("{}…", s.chars().take(60).collect::<String>().trim_end());
                }
                return d.ask(tr!("Apagar de vez?"), tr!("“{}” some para sempre. Não há como trazer de volta.", s), vec![Reply { text: tr!("Apagar de vez"), tone: Tone::Red, act: Some(Act::ForgetNow(id)) }, no()]);
            }
            Act::Empty => {
                let n = self.gone.len();
                let s = if n == 1 { tr!("1 nota some para sempre. Não há como trazer de volta.").into() } else { tr!("{} notas somem para sempre. Não há como trazer de volta.", n) };
                return d.ask(tr!("Esvaziar as apagadas?"), s, vec![Reply { text: tr!("Apagar de vez"), tone: Tone::Red, act: Some(Act::EmptyNow) }, no()]);
            }
            Act::ForgetNow(_) | Act::EmptyNow => {
                let v: Vec<u64> = if let Act::ForgetNow(id) = a { vec![id] } else { self.gone.keys().copied().collect() };
                let bin = store::trash(&self.dir);
                let bad = v.iter().filter(|i| std::fs::remove_file(store::path(&bin, **i)).is_err()).count();
                if bad > 0 {
                    d.say(tr!("Não foi possível apagar"));
                }
                self.reload(d);
            }
            Act::Boot => {
                if boot::set(BOOT, !self.boot) {
                    self.boot = !self.boot;
                } else {
                    d.say(tr!("O Windows não deixou mudar"));
                }
            }
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            // Uma gravação são vários avisos seguidos.
            Ev::Changed => d.timer(READ, 120),
            Ev::Timer(READ) => {
                d.stop(READ);
                self.reload(d);
            }
            Ev::Timer(DAY) => d.paint(),
            Ev::Active(true) => self.reload(d),
            Ev::Right(..) => {
                let (x, y) = d.mouse.unwrap_or_default();
                let (v, w) = (self.view(d.size), d.size.0);
                if v.contains(x, y) {
                    let y2 = y - v.y + d.unrolled();
                    if let Some(id) = (0..self.shown.len()).find(|i| self.cell(*i, w).contains(x, y2)).map(|i| self.shown[i]) {
                        d.paint();
                        return self.menu(d, id, (x, y));
                    }
                }
            }
            Ev::Double(..) => self.find.mark_all(),
            Ev::Char(c) if !c.is_control() && !(win::held(VK_CONTROL) && !win::held(VK_MENU)) => {
                self.find.insert(&c.to_string());
                self.sort(d);
                d.jump(0.0);
            }
            Ev::Key(k) => return self.key(d, VIRTUAL_KEY(k)),
            _ => return Ok(()),
        }
        d.paint();
        Ok(())
    }
}
impl List {
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        let n = Self::grid(d.size.0).0 as isize;
        d.paint();
        match (k, self.at) {
            (VK_N, _) if ctrl => return self.act(d, Act::New),
            (VK_F, _) if ctrl => self.find.mark_all(),
            (VK_W, _) if ctrl => d.quit(),
            (VK_F5, _) => self.reload(d),
            (VK_TAB, _) if ctrl => return self.act(d, Act::Tab(!self.bin)),
            (VK_Z, _) if ctrl => {
                if let Some(id) = self.last {
                    self.back(d, id);
                }
            }
            (VK_ESCAPE, _) => {
                if self.find.is_empty() { self.at = None } else { return self.act(d, Act::Clear) }
            }
            (VK_UP, _) => return self.step(d, -n),
            (VK_DOWN, _) => return self.step(d, if self.at.is_none() { 1 } else { n }),
            (VK_LEFT, Some(_)) if n > 1 => return self.step(d, -1),
            (VK_RIGHT, Some(_)) if n > 1 => return self.step(d, 1),
            (VK_RETURN, Some(id)) => return self.act(d, if self.bin { Act::Back(id) } else { Act::Open(id) }),
            (VK_RETURN, None) if !self.shown.is_empty() && !self.bin => return self.act(d, Act::Open(self.shown[0])),
            (VK_DELETE, Some(id)) => return self.act(d, if self.bin { Act::Forget(id) } else { Act::Trash(id) }),
            (VK_K, Some(id)) if ctrl && !self.bin => return self.act(d, Act::Colors(id)),
            (VK_APPS | VK_F10, Some(id)) => {
                let at = self.spot(d, id);
                return self.menu(d, id, at);
            }
            (VK_V, _) if ctrl => {
                let t: String = ops::text().unwrap_or_default().chars().map(|c| if c.is_control() { ' ' } else { c }).take(200).collect();
                self.find.insert(t.trim());
                self.sort(d);
            }
            (VK_C | VK_X, _) if ctrl => {
                let t = self.find.marked();
                if !t.is_empty() && ops::put_text(d.hwnd, &t).is_ok() && k == VK_X {
                    self.find.insert("");
                    self.sort(d);
                }
            }
            _ => {
                if self.find.key(k, ctrl, shift) == Did::Changed {
                    self.sort(d);
                    d.jump(0.0);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn datas_curtas() {
        let day = 86400;
        // 27/12/2026 às 14:05.
        let now = 20814 * day + 14 * 3600 + 5 * 60;
        assert_eq!(civil(20814), (27, 11, 2026));
        assert_eq!((civil(0), civil(11016), civil(11017)), ((1, 0, 1970), (29, 1, 2000), (1, 2, 2000)));
        assert_eq!(when(now, now), "14:05");
        assert_eq!(when(now - 15 * 3600, now), "Ontem");
        assert_eq!(when(now - 30 * day, now), "27 nov");
        assert_eq!(when(now - 400 * day, now), "22 nov 2025");
    }
    #[test]
    fn procura_sem_acento() {
        let n = Note { text: "Comprar pão e café".into(), ..Note::new(1) };
        assert!(matches(&n, "") && matches(&n, "cafe pao") && !matches(&n, "cafe leite"));
    }
    #[test]
    fn so_le_o_que_mudou() {
        let d = std::env::temp_dir().join(format!("smooth-sticky-lista-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let mut all = Read::new();
        refresh(&d, &mut all);
        assert!(all.is_empty());
        assert!(Note { text: "a".into(), ..Note::new(1) }.save(&d) && Note::new(2).save(&d));
        refresh(&d, &mut all);
        assert_eq!((all.len(), all[&1].2.text.as_str()), (2, "a"));
        assert!(Note { text: "abc".into(), ..Note::new(1) }.save(&d));
        std::fs::remove_file(store::path(&d, 2)).unwrap();
        refresh(&d, &mut all);
        assert_eq!((all.len(), all[&1].2.text.as_str()), (1, "abc"));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
