//! Lê, procura e marca PDF, com o vidro e as molas do Smooth.
#![windows_subsystem = "windows"]
mod doc;
mod mark;
mod print;
mod sheet;
mod text;
mod work;

use smooth_base::tr;
use mark::How;
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{files, ops, pick, style};
use smooth_compose::{Align, Bitmap, Painter};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use text::Text;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use work::{Ask, Geo, Hit, Marks, Tell, Want, Work};

/// Espera a pessoa parar de escrever, ou de mudar o zoom.
const TYPED: usize = MINE;
const SETTLE: usize = MINE + 1;
/// Rola sozinho quando se marca texto para fora do que se vê.
const AUTO: usize = MINE + 2;
const SIDE: f32 = 172.0;
const FOOT: f32 = 50.0;
const GAP: f32 = 14.0;
const EDGE: f32 = 14.0;
const THUMB: f32 = 116.0;
const TYPES: [(&str, &str); 1] = [("PDF", "*.pdf")];
const INKS: [(u32, &str); 4] = [(0xffd84d, "Marcar de amarelo"), (0x8fe38b, "Marcar de verde"), (0x86c9ff, "Marcar de azul"), (0xffa3cf, "Marcar de rosa")];
/// As páginas desenhadas que ficam na memória, para cada lado da que se vê.
const KEEP: usize = 5;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Open,
    Recent(usize),
    Forget(usize),
    Side,
    Find,
    Clear,
    Next,
    Before,
    Page(usize),
    Thumb(usize),
    Step(bool),
    Number,
    Zoom(bool),
    Real,
    Fit,
    Spin,
    Night,
    Print,
    More,
    Save,
    SaveAs,
    Undo,
    Redo,
    Ink(usize),
    Line(bool),
    Copy,
    All,
    Unmark(usize, u32),
    Key,
    Unlock,
    Reveal,
    Properties,
    Leave,
    Drop,
    Quiet,
}
#[derive(Clone, Copy, PartialEq)]
enum Fit {
    Width,
    Page,
    Free,
}
#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Page,
    Find,
    Number,
    Key,
}
enum State {
    Empty,
    Loading,
    /// `true`: a senha que veio não serviu.
    Locked(bool),
    Ready,
    Failed(String),
}
/// O que fazer depois de salvar ou de desistir.
#[derive(Clone, PartialEq)]
enum Then {
    Stay,
    Leave,
    Open(PathBuf),
}
/// Uma letra de uma página.
type Spot = (usize, usize);
#[derive(Clone)]
struct Recent {
    path: PathBuf,
    page: usize,
    of: usize,
}
struct Reader {
    work: Work,
    state: State,
    path: PathBuf,
    /// Tamanho de cada página a 100%, já com as voltas.
    sizes: Vec<(f32, f32)>,
    geo: Vec<Geo>,
    tops: Vec<f32>,
    open: bool,
    bytes: usize,
    texts: HashMap<usize, Arc<Text>>,
    asked: HashSet<usize>,
    marks: HashMap<usize, Marks>,
    turns: HashMap<usize, u32>,
    big: HashMap<usize, (Want, Rc<Bitmap>)>,
    small: HashMap<usize, (Want, Rc<Bitmap>)>,
    fit: Fit,
    zoom: f32,
    pan: f32,
    spin: u8,
    night: bool,
    side: bool,
    side_at: f32,
    at: usize,
    focus: Focus,
    query: Field,
    number: Field,
    key: Field,
    find: bool,
    turn: u32,
    hits: Vec<Hit>,
    hit: Option<usize>,
    read: usize,
    sel: Option<(Spot, Spot)>,
    holding: bool,
    /// Onde apertou, para saber se foi só um clique.
    from: (f32, f32),
    dirty: bool,
    undo: bool,
    redo: bool,
    then: Then,
    recents: Vec<Recent>,
    /// Em que página abrir.
    goal: usize,
}

fn color(c: u32) -> [f32; 3] {
    [16, 8, 0].map(|s| (c >> s & 255) as f32 / 255.0)
}
fn name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

impl Reader {
    fn ready(&self) -> bool {
        matches!(self.state, State::Ready)
    }
    fn view(&self, size: (f32, f32)) -> Rect {
        let x = if self.side { SIDE } else { PAD };
        rect(x, BAR, size.0 - x - PAD, size.1 - BAR - FOOT)
    }
    /// A largura do conteúdo, que pode passar do que se vê.
    fn wide(&self, v: Rect) -> f32 {
        let w = self.sizes.iter().map(|s| s.0).fold(0.0, f32::max) * self.zoom;
        v.w.max(w + EDGE * 2.0)
    }
    fn page(&self, i: usize, v: Rect) -> Rect {
        let s = self.sizes[i];
        let (w, h) = (s.0 * self.zoom, s.1 * self.zoom);
        rect(((self.wide(v) - w) / 2.0 - self.pan).round(), self.tops[i], w, h)
    }
    fn tall(&self) -> f32 {
        self.tops.last().zip(self.sizes.last()).map_or(0.0, |(t, s)| t + s.1 * self.zoom + EDGE)
    }
    fn lay(&mut self, v: Rect) {
        let most = self.sizes.iter().map(|s| s.0).fold(1.0, f32::max);
        match self.fit {
            Fit::Width => self.zoom = ((v.w - EDGE * 2.0) / most).clamp(0.1, 1.6),
            Fit::Page => {
                let s = self.sizes.get(self.at).copied().unwrap_or((816.0, 1056.0));
                self.zoom = ((v.w - EDGE * 2.0) / s.0).min((v.h - GAP * 2.0) / s.1).clamp(0.1, 4.0);
            }
            Fit::Free => {}
        }
        let mut y = EDGE;
        self.tops = self.sizes.iter().map(|s| (y, y += s.1 * self.zoom + GAP).0).collect();
        self.pan = self.pan.clamp(0.0, self.wide(v) - v.w);
    }
    /// A página que está nesta altura.
    fn under(&self, y: f32) -> usize {
        self.tops.partition_point(|t| *t <= y).saturating_sub(1)
    }
    /// Muda o tamanho sem perder o lugar: o ponto `at` da janela continua sobre a mesma letra.
    fn relay(&mut self, d: &mut Desk<Self>, at: Option<(f32, f32)>, change: impl FnOnce(&mut Self)) {
        if self.sizes.is_empty() {
            return change(self);
        }
        // Antes da mudança: se ainda não arrumou nada, arruma.
        if self.tops.len() != self.sizes.len() {
            let v = self.view(d.size);
            self.lay(v);
        }
        let v = self.view(d.size);
        let (px, py) = at.map_or((v.w / 2.0, 0.0), |a| (a.0 - v.x, a.1 - v.y));
        let y = d.unrolled() + py;
        let i = self.under(y);
        let r = self.page(i, v);
        let (fx, fy) = ((px - r.x) / r.w, (y - r.y) / r.h);
        change(self);
        let v = self.view(d.size);
        self.lay(v);
        let r = self.page(i, v);
        self.pan = (self.pan + r.x + r.w * fx - px).clamp(0.0, self.wide(v) - v.w);
        d.jump(self.tops[i] + r.h * fy - py);
        // O que está na tela estica já; o desenho nítido vem quando parar.
        d.timer(SETTLE, 110);
    }
    fn zoom_to(&mut self, d: &mut Desk<Self>, z: f32, at: Option<(f32, f32)>) {
        let v = self.view(d.size);
        self.relay(d, at.or(Some((v.cx(), v.cy()))), |r| (r.fit, r.zoom) = (Fit::Free, z.clamp(0.25, 4.0)));
    }
    /// Pede os desenhos que faltam, começando pelo que está na frente dos olhos.
    fn need(&mut self, d: &Desk<Self>) {
        if !self.ready() || self.tops.len() != self.sizes.len() {
            return;
        }
        let v = self.view(d.size);
        let y = d.unrolled();
        let (a, b) = (self.under(y), self.under(y + v.h));
        let mut near: Vec<usize> = (a..=b).collect();
        near.push(b + 1);
        near.extend(a.checked_sub(1));
        let mut want = vec![];
        for i in near.into_iter().filter(|i| *i < self.sizes.len()) {
            let w = Want { page: i, wide: (self.sizes[i].0 * self.zoom * d.k).round() as u32, night: self.night, spin: self.spin, turn: self.turns.get(&i).copied().unwrap_or(0), small: false };
            if self.big.get(&i).is_none_or(|x| x.0 != w) {
                want.push(w);
            }
            if self.asked.insert(i) {
                self.work.ask(Ask::Text(i));
            }
        }
        self.big.retain(|i, _| *i + KEEP >= a && *i <= b + KEEP);
        if self.side {
            let (a, b) = self.thumbs(d.size);
            for i in a..b {
                let w = Want { page: i, wide: (THUMB * d.k).round() as u32, night: self.night, spin: self.spin, turn: self.turns.get(&i).copied().unwrap_or(0), small: true };
                if self.small.get(&i).is_none_or(|x| x.0 != w) {
                    want.push(w);
                }
            }
            if self.small.len() > 200 {
                self.small.retain(|i, _| *i + 60 >= a && *i <= b + 60);
            }
        }
        self.work.want(want);
    }
    fn thumb_tall(&self, i: usize) -> f32 {
        let s = self.sizes[i];
        (THUMB * s.1 / s.0).min(220.0) + 30.0
    }
    /// Onde cada miniatura começa, até a última.
    fn thumb_top(&self, to: usize) -> f32 {
        (0..to).map(|i| self.thumb_tall(i)).sum()
    }
    fn thumbs(&self, size: (f32, f32)) -> (usize, usize) {
        let h = size.1 - BAR - PAD;
        let (mut y, mut a, mut b) = (-self.side_at, None, 0);
        for i in 0..self.sizes.len() {
            let t = self.thumb_tall(i);
            if y + t > 0.0 && y < h {
                a.get_or_insert(i);
                b = i + 1;
            }
            y += t;
        }
        (a.unwrap_or(0), b)
    }
    fn slide(&mut self, size: (f32, f32), to: f32) {
        self.side_at = to.clamp(0.0, (self.thumb_top(self.sizes.len()) - (size.1 - BAR - PAD)).max(0.0));
    }
    /// Anda até uma página.
    fn go(&mut self, d: &mut Desk<Self>, i: usize) -> Result<()> {
        let i = i.min(self.sizes.len().saturating_sub(1));
        if let Some(t) = self.tops.get(i) {
            let far = (t - d.unrolled()).abs() > d.size.1 * 4.0;
            let on = d.theme.motion.sink();
            d.scroll_to(t - GAP / 2.0, if far { None } else { on })?;
        }
        self.arrived(d);
        Ok(())
    }
    /// A página atual mudou com a rolagem.
    fn arrived(&mut self, d: &mut Desk<Self>) {
        if !self.ready() {
            return;
        }
        let v = self.view(d.size);
        let i = self.under(d.unrolled() + v.h * 0.4);
        if i != self.at {
            self.at = i;
            if self.focus != Focus::Number {
                self.number = Field::new(&(i + 1).to_string());
            }
            let (t, h) = (self.thumb_top(i), d.size.1 - BAR - PAD);
            if t < self.side_at || t + self.thumb_tall(i) > self.side_at + h {
                self.slide(d.size, t - h * 0.3);
            }
            self.remember();
            d.paint();
        }
        self.need(d);
    }
    fn remember(&mut self) {
        if !self.ready() {
            return;
        }
        let r = Recent { path: self.path.clone(), page: self.at, of: self.sizes.len() };
        self.recents.retain(|x| x.path != r.path);
        self.recents.insert(0, r);
        self.recents.truncate(8);
    }
    fn load(&mut self, d: &mut Desk<Self>, p: PathBuf, key: String) {
        self.goal = self.recents.iter().find(|r| r.path == p).map_or(0, |r| r.page);
        self.work.ask(Ask::Open(p.clone(), key));
        (d.title, d.sub) = (name(&p), String::new());
        self.path = p;
        self.state = State::Loading;
        (self.sizes, self.geo, self.tops, self.hits) = Default::default();
        self.texts.clear();
        self.asked.clear();
        self.marks.clear();
        self.turns.clear();
        self.big.clear();
        self.small.clear();
        (self.sel, self.hit, self.spin, self.pan, self.side_at, self.at) = (None, None, 0, 0.0, 0.0, 0);
        (self.dirty, self.undo, self.redo, self.find) = (false, false, false, false);
        self.turn += 1;
        self.query = Field::new("");
        self.number = Field::new("1");
        self.focus = Focus::Page;
        d.jump(0.0);
    }
    /// Abre outro, perguntando antes pelo que não foi salvo.
    fn turn_to(&mut self, d: &mut Desk<Self>, p: PathBuf) -> Result<()> {
        if self.dirty {
            return self.unsaved(d, Then::Open(p));
        }
        self.load(d, p, String::new());
        Ok(())
    }
    fn unsaved(&mut self, d: &mut Desk<Self>, then: Then) -> Result<()> {
        self.then = then;
        d.ask(tr!("Salvar as marcas em {}?", name(&self.path)), tr!("O que você marcou ainda não está no arquivo."), vec![
            Reply { text: tr!("Salvar"), tone: Tone::Accent, act: Some(Act::Leave) },
            Reply { text: tr!("Não salvar"), tone: Tone::Plain, act: Some(Act::Drop) },
            Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None },
        ])
    }
    fn after(&mut self, d: &mut Desk<Self>) {
        match std::mem::replace(&mut self.then, Then::Stay) {
            Then::Stay => {}
            Then::Leave => {
                self.dirty = false;
                d.quit();
            }
            Then::Open(p) => self.load(d, p, String::new()),
        }
    }
    fn label(&self, d: &mut Desk<Self>) {
        let n = self.sizes.len();
        d.sub = format!("{} · {}{}", if n == 1 { tr!("1 página").into() } else { tr!("{} páginas", n) }, files::size(self.bytes as u64), if self.dirty { tr!(" · falta salvar") } else { "" });
        d.paint();
    }
    fn hunt(&mut self, d: &mut Desk<Self>) {
        self.turn += 1;
        (self.hits, self.hit, self.read) = (vec![], None, 0);
        self.work.ask(Ask::Find(self.turn, self.query.string()));
        d.paint();
    }
    fn show_hit(&mut self, d: &mut Desk<Self>, i: usize) -> Result<()> {
        let Some(h) = self.hits.get(i) else { return Ok(()) };
        self.hit = Some(i);
        let v = self.view(d.size);
        let (r, b) = (self.page(h.page, v), self.geo[h.page].band(h.bands[0]));
        let (x, y, h) = (r.x + b[0] * r.w, r.y + b[1] * r.h, (b[3] - b[1]) * r.h);
        if x < 20.0 || x > v.w - 60.0 {
            self.pan = (self.pan + x - v.w / 2.0).clamp(0.0, self.wide(v) - v.w);
        }
        let now = d.unrolled();
        if y < now + 40.0 || y + h > now + v.h - 40.0 {
            let on = if (y - now).abs() > v.h * 4.0 { None } else { d.theme.motion.sink() };
            d.scroll_to(y - v.h * 0.35, on)?;
        }
        d.paint();
        self.arrived(d);
        Ok(())
    }
    fn next(&mut self, d: &mut Desk<Self>, on: bool) -> Result<()> {
        let n = self.hits.len();
        if n == 0 {
            return Ok(());
        }
        let i = match self.hit {
            Some(i) if on => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None => self.hits.iter().position(|h| h.page >= self.at).unwrap_or(0),
        };
        self.show_hit(d, i)
    }
    /// A letra mais perto de um ponto da janela.
    fn spot(&self, d: &Desk<Self>, at: (f32, f32)) -> Option<Spot> {
        let v = self.view(d.size);
        let (x, y) = (at.0 - v.x, at.1 - v.y + d.unrolled());
        let i = self.under(y);
        let r = self.page(i, v);
        let (x, y) = self.geo[i].back((x - r.x) / r.w, (y - r.y) / r.h);
        Some((i, self.texts.get(&i)?.near(x, y)?))
    }
    fn span(&self) -> Option<(Spot, Spot)> {
        self.sel.map(|(a, b)| (a.min(b), a.max(b))).filter(|(a, b)| a != b)
    }
    /// O trecho marcado em uma página.
    fn part(&self, i: usize) -> Option<(usize, usize)> {
        let (a, b) = self.span()?;
        if i < a.0 || i > b.0 {
            return None;
        }
        Some((if i == a.0 { a.1 } else { 0 }, if i == b.0 { b.1 } else { usize::MAX }))
    }
    fn chosen(&self) -> String {
        let Some((a, b)) = self.span() else { return String::new() };
        (a.0..=b.0).filter_map(|i| Some(self.texts.get(&i)?.string(self.part(i)?.0, self.part(i)?.1))).collect::<Vec<_>>().join("\n")
    }
    /// A marca sob um ponto da janela.
    fn marked(&self, d: &Desk<Self>, at: (f32, f32)) -> Option<(usize, u32)> {
        let v = self.view(d.size);
        let (x, y) = (at.0 - v.x, at.1 - v.y + d.unrolled());
        let i = self.under(y);
        let r = self.page(i, v);
        let (u, w) = ((x - r.x) / r.w, (y - r.y) / r.h);
        let on = |b: &text::Area| {
            let b = self.geo[i].band(*b);
            u >= b[0] && u <= b[2] && w >= b[1] && w <= b[3]
        };
        self.marks.get(&i)?.iter().rev().find(|m| m.1.iter().any(on)).map(|m| (i, m.0))
    }
    fn ink(&mut self, d: &mut Desk<Self>, how: How, color: [f32; 3]) {
        let Some((a, b)) = self.span() else { return };
        if !self.open {
            return d.say(tr!("Este arquivo não aceita marcas"));
        }
        for i in a.0..=b.0 {
            if let (Some(t), Some((x, y))) = (self.texts.get(&i), self.part(i)) {
                let bands = t.bands(x, y);
                if !bands.is_empty() {
                    self.work.ask(Ask::Mark { page: i, how, color, bands, text: t.string(x, y) });
                }
            }
        }
        self.sel = None;
        d.paint();
    }
    fn heard(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let mut moved = false;
        while let Ok(t) = self.work.tell.try_recv() {
            match t {
                Tell::Opened(o) => {
                    (self.sizes, self.geo, self.open, self.bytes) = (o.sizes, o.geo, o.open, o.bytes);
                    self.state = State::Ready;
                    let v = self.view(d.size);
                    self.at = self.goal.min(self.sizes.len().saturating_sub(1));
                    self.lay(v);
                    self.number = Field::new(&(self.at + 1).to_string());
                    let y = if self.at == 0 { 0.0 } else { self.tops[self.at] - GAP / 2.0 };
                    d.jump(y);
                    let t = self.thumb_top(self.at);
                    self.slide(d.size, t - 120.0);
                    self.remember();
                    self.label(d);
                    d.timer(SETTLE, 1);
                }
                Tell::Locked(wrong) => {
                    self.state = State::Locked(wrong);
                    self.key = Field::new("");
                    self.focus = Focus::Key;
                }
                Tell::Failed(s) => self.state = State::Failed(s),
                Tell::Text(i, t, m) => {
                    self.texts.insert(i, t);
                    self.marks.insert(i, m);
                    continue;
                }
                Tell::Hits(turn, v, read) if turn == self.turn => {
                    self.read = read;
                    self.hits.extend(v);
                    // A primeira a partir de onde se está; se não houver, a primeira de todas.
                    if self.hit.is_none() && (self.hits.last().is_some_and(|h| h.page >= self.at) || (read == self.sizes.len() && !self.hits.is_empty())) {
                        self.next(d, true)?;
                    }
                }
                Tell::Hits(..) => continue,
                Tell::Changed(v, dirty, undo, redo) => {
                    for (i, m) in v {
                        *self.turns.entry(i).or_default() += 1;
                        self.marks.insert(i, m);
                    }
                    (self.dirty, self.undo, self.redo) = (dirty, undo, redo);
                    self.label(d);
                    moved = true;
                }
                Tell::Saved(r) => match r {
                    Ok(p) => {
                        d.title = name(&p);
                        self.path = p;
                        self.dirty = false;
                        self.remember();
                        d.say(tr!("Salvo"));
                        self.after(d);
                    }
                    Err(e) => {
                        self.then = Then::Stay;
                        d.say(e);
                    }
                },
                Tell::Image(w, img) => {
                    if self.ready() && w.page < self.sizes.len() && w.night == self.night && w.spin == self.spin {
                        if w.small { &mut self.small } else { &mut self.big }.insert(w.page, (w, img.bitmap()));
                    }
                }
                Tell::Printed(r) => d.say(match r {
                    Ok(()) => tr!("Foi para a impressora").to_string(),
                    Err(e) => e,
                }),
            }
            d.paint();
        }
        if moved {
            self.need(d);
        }
        Ok(())
    }
    fn focus(&mut self, d: &mut Desk<Self>, f: Focus) {
        if self.focus == Focus::Number && f != Focus::Number {
            self.number = Field::new(&(self.at + 1).to_string());
        }
        self.focus = f;
        d.paint();
    }
    fn field(&mut self) -> Option<&mut Field> {
        match self.focus {
            Focus::Page => None,
            Focus::Find => Some(&mut self.query),
            Focus::Number => Some(&mut self.number),
            Focus::Key => Some(&mut self.key),
        }
    }
    fn start(&self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, (w, h)) = (ui.pal, ui.size);
        let n = self.recents.len() as f32;
        let tall = 150.0 + if n > 0.0 { 40.0 + n * 58.0 } else { 0.0 };
        let y = (BAR + (h - BAR - tall) / 2.0).max(BAR + 6.0);
        p.icon('\u{EA90}', rect(0.0, y, w, 46.0), 38.0, pal.accent);
        p.text(tr!("Solte um PDF aqui"), rect(0.0, y + 54.0, w, 26.0), style(17.0, 650, pal.text, Align::Center));
        ui.button(p, rect(w / 2.0 - 75.0, y + 92.0, 150.0, 36.0), tr!("Escolher arquivo"), Tone::Accent, Act::Open);
        if self.recents.is_empty() {
            return;
        }
        let wide = (w - 60.0).min(560.0);
        let x = (w - wide) / 2.0;
        p.text(tr!("Continuar lendo"), rect(x + 4.0, y + 150.0, wide, 22.0), style(13.0, 600, pal.dim, Align::Left));
        for (i, r) in self.recents.iter().enumerate() {
            let c = rect(x, y + 180.0 + i as f32 * 58.0, wide, 52.0);
            if c.bottom() > h - 8.0 {
                break;
            }
            ui.card(p, c);
            p.icon('\u{EA90}', rect(c.x + 12.0, c.y, 26.0, c.h), 18.0, pal.accent);
            p.text(&name(&r.path), rect(c.x + 50.0, c.y + 7.0, c.w - 180.0, 20.0), style(13.5, 600, pal.text, Align::Left));
            p.text(&r.path.parent().map(name).unwrap_or_default(), rect(c.x + 50.0, c.y + 27.0, c.w - 180.0, 17.0), style(11.5, 400, pal.dim, Align::Left));
            p.text(&tr!("{} de {}", r.page + 1, r.of), rect(c.right() - 126.0, c.y, 78.0, c.h), style(12.0, 500, pal.dim, Align::Right));
            ui.round(c, 14.0, Act::Recent(i));
            ui.icon(p, rect(c.right() - 42.0, c.y + 10.0, 32.0, 32.0), '\u{E711}', false, tr!("Tirar da lista"), Act::Forget(i));
        }
    }
    fn draw_side(&self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let area = rect(PAD, BAR, SIDE - PAD - 6.0, ui.size.1 - BAR - PAD);
        p.clip(area);
        let (a, b) = self.thumbs(ui.size);
        let mut y = area.y - self.side_at + self.thumb_top(a);
        for i in a..b {
            let t = self.thumb_tall(i);
            let c = rect(area.x + (area.w - THUMB) / 2.0, y + 5.0, THUMB, t - 30.0);
            let on = i == self.at;
            if on {
                p.fill(c.inset(-5.0, -5.0), 9.0, pal.accent.alpha(0.3));
            }
            p.fill(c, 4.0, if self.night { rgb(0x1a1a1a) } else { Color::WHITE });
            if let Some((_, b)) = self.small.get(&i) {
                p.image(b, c, 4.0, 1.0);
            }
            p.stroke(c, 4.0, if on { 1.6 } else { 1.0 }, if on { pal.accent } else { pal.line });
            p.text(&(i + 1).to_string(), rect(c.x, c.bottom() + 5.0, c.w, 16.0), style(11.0, if on { 650 } else { 450 }, if on { pal.accent } else { pal.dim }, Align::Center));
            // O que passa da borda não pode ser clicado por cima da barra.
            let (top, low) = (c.y.max(area.y), c.bottom().min(area.bottom()));
            if low > top {
                ui.still(rect(c.x, top, c.w, low - top), Act::Thumb(i));
            }
            y += t;
        }
        p.unclip();
    }
    fn draw_foot(&self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, (w, h)) = (ui.pal, ui.size);
        let y = h - FOOT + 8.0;
        let x = if self.side { SIDE } else { PAD };
        ui.icon(p, rect(x, y, 32.0, 32.0), '\u{E70E}', false, tr!("Página anterior"), Act::Step(false));
        ui.icon(p, rect(x + 34.0, y, 32.0, 32.0), '\u{E70D}', false, tr!("Próxima página"), Act::Step(true));
        ui.field(p, rect(x + 72.0, y, 52.0, 32.0), '\0', "", &self.number, self.focus == Focus::Number, Act::Number);
        p.text(&tr!("de {}", self.sizes.len()), rect(x + 132.0, y, 70.0, 32.0), style(12.5, 500, pal.dim, Align::Left));
        let mut x = w - PAD;
        let mut put = |ui: &mut Ui<Act>, glyph, on, tip, a| {
            x -= 34.0;
            ui.icon(p, rect(x, y, 32.0, 32.0), glyph, on, tip, a);
        };
        put(ui, '\u{E749}', false, tr!("Imprimir"), Act::Print);
        put(ui, '\u{E708}', self.night, tr!("Papel escuro"), Act::Night);
        put(ui, '\u{E7AD}', false, tr!("Virar as páginas"), Act::Spin);
        put(ui, if self.fit == Fit::Width { '\u{E9A6}' } else { '\u{E740}' }, false, if self.fit == Fit::Width { tr!("Ver a página inteira") } else { tr!("Ajustar à largura") }, Act::Fit);
        x -= 10.0;
        let mut put = |ui: &mut Ui<Act>, glyph, tip, a| {
            x -= 34.0;
            ui.icon(p, rect(x, y, 32.0, 32.0), glyph, false, tip, a);
            x
        };
        let r = put(ui, '\u{E710}', tr!("Aumentar"), Act::Zoom(true));
        x -= 52.0;
        let mid = rect(r - 52.0, y, 50.0, 32.0);
        p.text(&format!("{:.0}%", self.zoom * 100.0), mid, style(12.5, 550, pal.text, Align::Center));
        ui.push_tip(mid, Act::Real, tr!("Tamanho real"));
        x -= 34.0;
        ui.icon(p, rect(x, y, 32.0, 32.0), '\u{E738}', false, tr!("Diminuir"), Act::Zoom(false));
    }
    fn draw_bar(&self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let b = ui.bar;
        let mut x = b.right() - 6.0;
        x -= 34.0;
        ui.icon(p, rect(x, b.y + 1.0, 32.0, 32.0), '\u{E712}', false, tr!("Mais opções"), Act::More);
        if self.dirty {
            x -= 78.0;
            ui.button(p, rect(x, b.y + 1.0, 72.0, 32.0), tr!("Salvar"), Tone::Accent, Act::Save);
        }
        x -= 36.0;
        ui.icon(p, rect(x, b.y + 1.0, 32.0, 32.0), '\u{E8A9}', self.side, tr!("Páginas"), Act::Side);
        if !self.find {
            x -= 34.0;
            return ui.icon(p, rect(x, b.y + 1.0, 32.0, 32.0), '\u{E721}', false, tr!("Procurar"), Act::Find);
        }
        // À direita do campo ficam a conta e as setas.
        let end = rect(x - 170.0, b.y + 2.0, 164.0, 30.0);
        let wide = (end.x - b.x - 4.0).min(260.0);
        let r = rect(end.x - wide, b.y, wide, 34.0);
        ui.field(p, r, '\u{E721}', tr!("Procurar"), &self.query, self.focus == Focus::Find, Act::Find);
        let (n, all) = (self.hits.len(), self.read >= self.sizes.len());
        let s = match self.hit {
            _ if self.query.is_empty() => String::new(),
            Some(i) => tr!("{} de {}{}", i + 1, n, if all { "" } else { "…" }),
            None if all => tr!("Nada").into(),
            None => format!("{}%", self.read * 100 / self.sizes.len().max(1)),
        };
        p.text(&s, rect(end.x, end.y, 78.0, end.h), style(12.0, 500, pal.dim, Align::Right));
        for (i, (g, t, a)) in [('\u{E70E}', tr!("Anterior"), Act::Before), ('\u{E70D}', tr!("Próxima"), Act::Next), ('\u{E711}', tr!("Fechar"), Act::Clear)].into_iter().enumerate() {
            if a == Act::Clear || n > 0 {
                ui.icon(p, rect(end.right() - 84.0 + i as f32 * 28.0, end.y + 1.0, 28.0, 28.0), g, false, t, a);
            }
        }
    }
    /// Os botões que aparecem junto do trecho marcado.
    fn draw_tools(&self, p: &mut Painter, ui: &mut Ui<Act>, v: Rect) {
        let Some((a, b)) = self.span().filter(|_| !self.holding) else { return };
        let Some(first) = self.texts.get(&a.0).and_then(|t| t.bands(a.1, if a.0 == b.0 { b.1 } else { usize::MAX }).first().copied()) else { return };
        let (r, pal) = (self.page(a.0, v), ui.pal);
        let g = self.geo[a.0].band(first);
        let wide = if self.open { 4.0 * 34.0 + 3.0 * 36.0 + 20.0 } else { 46.0 };
        let (x, top) = (r.x + (g[0] + g[2]) / 2.0 * r.w - wide / 2.0, r.y + g[1] * r.h);
        let y = if top > 58.0 { top - 54.0 } else { r.y + g[3] * r.h + 10.0 };
        let c = rect(x.clamp(6.0, (v.w - wide - 14.0).max(6.0)), y, wide, 44.0);
        p.fill(c.offset(0.0, 3.0).inset(-2.0, -2.0), 16.0, rgb(0).alpha(0.22));
        p.fill(c, 14.0, if pal.dark { rgb(0x26272b) } else { rgb(0xfbfbfd) });
        p.stroke(c, 14.0, 1.0, pal.line);
        // Uma área muda por baixo: clicar entre os botões não desfaz a escolha.
        ui.still(c, Act::Quiet);
        let mut x = c.x + 6.0;
        if self.open {
            for (i, (col, tip)) in INKS.iter().enumerate() {
                let r = rect(x, c.y + 6.0, 32.0, 32.0);
                p.circle(r.cx(), r.cy(), 9.5, rgb(*col));
                ui.push_tip(r, Act::Ink(i), smooth_base::lang::t(tip));
                x += 34.0;
            }
            x += 2.0;
            for (g, tip, a) in [('\u{E8DC}', tr!("Sublinhar"), Act::Line(false)), ('\u{EDE0}', tr!("Riscar"), Act::Line(true))] {
                ui.icon(p, rect(x, c.y + 6.0, 34.0, 32.0), g, false, tip, a);
                x += 36.0;
            }
        }
        ui.icon(p, rect(x, c.y + 6.0, 34.0, 32.0), '\u{E8C8}', false, tr!("Copiar"), Act::Copy);
    }
}

impl Program for Reader {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothPDF", name: "PDF", folder: "Smooth PDF", icon: '\u{EA90}', size: (1080.0, 820.0), min: (620.0, 420.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        d.wide = true;
        win::accept(d.hwnd);
        let recents = d.saved("recentes").unwrap_or("").split('\t').filter_map(|s| {
            let mut v = s.splitn(3, '|');
            let (page, of) = (v.next()?.parse().ok()?, v.next()?.parse().ok()?);
            Some(Recent { path: PathBuf::from(v.next()?), page, of })
        });
        let mut r = Reader {
            work: Work::new(d.bell()),
            state: State::Empty,
            path: PathBuf::new(),
            sizes: vec![],
            geo: vec![],
            tops: vec![],
            open: false,
            bytes: 0,
            texts: HashMap::new(),
            asked: HashSet::new(),
            marks: HashMap::new(),
            turns: HashMap::new(),
            big: HashMap::new(),
            small: HashMap::new(),
            fit: Fit::Width,
            zoom: 1.0,
            pan: 0.0,
            spin: 0,
            night: d.saved("noite") == Some("1"),
            side: d.saved("paginas") != Some("0"),
            side_at: 0.0,
            at: 0,
            focus: Focus::Page,
            query: Field::new(""),
            number: Field::new("1"),
            key: Field::new(""),
            find: false,
            turn: 0,
            hits: vec![],
            hit: None,
            read: 0,
            sel: None,
            holding: false,
            from: (0.0, 0.0),
            dirty: false,
            undo: false,
            redo: false,
            then: Then::Stay,
            recents: recents.collect(),
            goal: 0,
        };
        if let Some(p) = std::env::args_os().nth(1).map(PathBuf::from) {
            r.load(d, std::path::absolute(&p).unwrap_or(p), String::new());
        }
        Ok(r)
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        if self.dirty {
            let _ = self.unsaved(d, Then::Leave);
            return false;
        }
        self.remember();
        true
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let on = |b: bool| (b as u8).to_string();
        vec![("recentes", self.recents.iter().map(|r| format!("{}|{}|{}", r.page, r.of, r.path.display())).collect::<Vec<_>>().join("\t")), ("noite", on(self.night)), ("paginas", on(self.side))]
    }
    fn placed(&mut self, d: &mut Desk<Self>, _fresh: bool) -> Result<()> {
        self.relay(d, Some((0.0, BAR + 1.0)), |_| {});
        Ok(())
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, (w, h)) = (ui.pal, ui.size);
        let mid = BAR + (h - BAR) * 0.4;
        match &self.state {
            State::Empty => self.start(p, ui),
            State::Loading => p.text(tr!("Abrindo…"), rect(0.0, mid, w, 24.0), style(14.0, 500, pal.dim, Align::Center)),
            State::Failed(s) => {
                p.icon('\u{E783}', rect(0.0, mid - 60.0, w, 40.0), 30.0, pal.warn);
                p.text(s, rect(20.0, mid - 10.0, w - 40.0, 24.0), style(14.5, 600, pal.text, Align::Center));
                ui.button(p, rect(w / 2.0 - 75.0, mid + 30.0, 150.0, 36.0), tr!("Escolher outro"), Tone::Plain, Act::Open);
            }
            State::Locked(wrong) => {
                p.icon('\u{E72E}', rect(0.0, mid - 90.0, w, 40.0), 30.0, pal.accent);
                p.text(if *wrong { tr!("Não é esta a senha") } else { tr!("Este PDF pede senha") }, rect(20.0, mid - 42.0, w - 40.0, 24.0), style(15.0, 650, pal.text, Align::Center));
                let dots = Field::new(&"•".repeat(self.key.string().chars().count()));
                ui.field(p, rect(w / 2.0 - 150.0, mid, 210.0, 36.0), '\0', tr!("Senha"), &dots, self.focus == Focus::Key, Act::Key);
                ui.button(p, rect(w / 2.0 + 68.0, mid, 82.0, 36.0), tr!("Abrir"), Tone::Accent, Act::Unlock);
            }
            State::Ready => {
                if self.side {
                    self.draw_side(p, ui);
                }
                self.draw_foot(p, ui);
                self.draw_bar(p, ui);
            }
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        let v = self.view(size);
        (self.ready() && !self.tops.is_empty()).then(|| (v, self.tall().max(v.h)))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let v = rect(0.0, 0.0, ui.size.0, ui.size.1);
        for i in 0..self.sizes.len() {
            let r = self.page(i, v);
            if !p.sees(r) {
                continue;
            }
            p.fill(r, 3.0, if self.night { rgb(0x1a1a1a) } else { Color::WHITE });
            match self.big.get(&i).or(self.small.get(&i)) {
                Some((_, b)) => p.image(b, r, 3.0, 1.0),
                None => p.text(&(i + 1).to_string(), r, style(40.0, 600, rgb(0x808080).alpha(0.35), Align::Center)),
            }
            p.stroke(r, 3.0, 1.0, ui.pal.line);
            let g = self.geo[i];
            let put = |b: &text::Area| {
                let b = g.band(*b);
                rect(r.x + b[0] * r.w, r.y + b[1] * r.h, (b[2] - b[0]) * r.w, (b[3] - b[1]) * r.h)
            };
            let from = self.hits.partition_point(|h| h.page < i);
            for (j, h) in self.hits[from..].iter().enumerate().take_while(|h| h.1.page == i) {
                let on = self.hit == Some(from + j);
                for b in &h.bands {
                    p.fill(put(b).inset(-1.0, 0.0), 2.0, rgb(if on { 0xff7a1a } else { 0xffc933 }).alpha(if on { 0.5 } else { 0.38 }));
                }
            }
            if let (Some((a, b)), Some(t)) = (self.part(i), self.texts.get(&i)) {
                for b in t.bands(a, b) {
                    p.fill(put(&b), 0.0, rgb(0x3b82f6).alpha(0.32));
                }
            }
            ui.text(r, Act::Page(i));
        }
        self.draw_tools(p, ui, v);
    }

    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        match a {
            Act::Find => self.focus(d, Focus::Find),
            Act::Key => self.focus(d, Focus::Key),
            Act::Number => {
                if self.focus != Focus::Number {
                    self.number.mark_all();
                }
                self.focus(d, Focus::Number);
            }
            Act::Page(_) if end => {
                d.stop(AUTO);
                self.holding = false;
                if (at.0 - self.from.0).hypot(at.1 - self.from.1) < 4.0 && self.span().is_none() {
                    self.sel = None;
                    if let Some((i, id)) = self.marked(d, at).filter(|_| self.open) {
                        d.menu(at, &[Row::Item(Item { icon: '\u{E75C}', text: tr!("Tirar a marca"), keys: "", on: false, red: false, act: Act::Unmark(i, id) })])?;
                    }
                }
            }
            Act::Page(_) => {
                self.focus(d, Focus::Page);
                let s = self.spot(d, at);
                if !self.holding {
                    (self.holding, self.from) = (true, at);
                    self.sel = match (self.sel, s) {
                        (Some((a, _)), Some(s)) if win::held(VK_SHIFT) => Some((a, s)),
                        (_, s) => s.map(|s| (s, s)),
                    };
                    return Ok(());
                }
                if let (Some((a, _)), Some(s)) = (self.sel, s) {
                    self.sel = Some((a, s));
                }
                let v = self.view(d.size);
                if at.1 < v.y || at.1 > v.bottom() { d.timer(AUTO, 30) } else { d.stop(AUTO) }
            }
            _ => {}
        }
        Ok(())
    }

    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        d.paint();
        match a {
            Act::Open => d.modal(|h| pick::open(h, &TYPES), |r, d, v| match v.into_iter().next() {
                Some(p) => r.turn_to(d, p),
                None => Ok(()),
            }),
            Act::Recent(i) => {
                if let Some(r) = self.recents.get(i).cloned() {
                    self.load(d, r.path, String::new());
                }
            }
            Act::Forget(i) => {
                self.recents.remove(i);
                d.store();
            }
            Act::Side => self.relay(d, Some((SIDE + 200.0, BAR + 1.0)), |r| r.side ^= true),
            Act::Find => {
                self.find = true;
                self.query.mark_all();
                self.focus(d, Focus::Find);
            }
            Act::Clear => {
                self.find = false;
                self.query = Field::new("");
                self.focus(d, Focus::Page);
                self.hunt(d);
            }
            Act::Next => self.next(d, true)?,
            Act::Before => self.next(d, false)?,
            Act::Thumb(i) => self.go(d, i)?,
            Act::Step(on) => self.go(d, if on { self.at + 1 } else { self.at.saturating_sub(1) })?,
            Act::Zoom(on) => {
                let all = [0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0];
                let z = if on { all.iter().copied().find(|z| *z > self.zoom + 0.01) } else { all.iter().rev().copied().find(|z| *z < self.zoom - 0.01) };
                self.zoom_to(d, z.unwrap_or(self.zoom), None);
            }
            Act::Real => self.zoom_to(d, 1.0, None),
            Act::Fit => {
                let i = self.at;
                self.relay(d, None, |r| r.fit = if r.fit == Fit::Width { Fit::Page } else { Fit::Width });
                if self.fit == Fit::Page {
                    d.jump(self.tops[i] - GAP);
                }
            }
            Act::Spin => {
                self.sel = None;
                self.relay(d, None, |r| {
                    r.spin = (r.spin + 1) % 4;
                    r.sizes.iter_mut().for_each(|s| *s = (s.1, s.0));
                    r.geo.iter_mut().for_each(|g| g.turn = (g.turn + 1) % 4);
                    // Os desenhos antigos estão no sentido errado.
                    r.big.clear();
                    r.small.clear();
                });
                self.slide(d.size, self.side_at);
            }
            Act::Night => {
                self.night ^= true;
                self.need(d);
            }
            Act::Print => {
                let n = self.sizes.len();
                d.modal(move |h| print::ask(h, n), |r, d, j| {
                    if let (Some(j), Some((data, key))) = (j, r.work.data()) {
                        let (back, bell, spin, name) = (r.work.back.clone(), d.bell(), r.spin, name(&r.path));
                        d.say(tr!("Imprimindo…"));
                        std::thread::spawn(move || {
                            let _ = back.send(Tell::Printed(print::run(j, data, &key, spin, &name)));
                            bell();
                        });
                    }
                    Ok(())
                });
            }
            Act::More => {
                let i = |icon, text, keys, act| Row::Item(Item { icon, text, keys, on: false, red: false, act });
                let mut v = vec![i('\u{E8E5}', tr!("Abrir"), "Ctrl+O", Act::Open), i('\u{E74E}', tr!("Salvar"), "Ctrl+S", Act::Save), i('\u{E792}', tr!("Salvar como"), "Ctrl+Shift+S", Act::SaveAs), Row::Line];
                if self.undo {
                    v.push(i('\u{E7A7}', tr!("Desfazer"), "Ctrl+Z", Act::Undo));
                }
                if self.redo {
                    v.push(i('\u{E7A6}', tr!("Refazer"), "Ctrl+Y", Act::Redo));
                }
                if self.undo || self.redo {
                    v.push(Row::Line);
                }
                v.extend([i('\u{E749}', tr!("Imprimir"), "Ctrl+P", Act::Print), i('\u{E838}', tr!("Mostrar na pasta"), "", Act::Reveal), i('\u{E946}', tr!("Propriedades"), "", Act::Properties)]);
                d.menu((d.size.0 - 160.0, BAR), &v)?;
            }
            Act::Save if !self.dirty => d.say(tr!("Nada mudou para salvar")),
            Act::Save => self.work.ask(Ask::Save(None)),
            Act::SaveAs => {
                let name = name(&self.path);
                d.modal(move |h| pick::save(h, &TYPES, "pdf", &name), |r, _, p| {
                    if let Some(p) = p {
                        r.work.ask(Ask::Save(Some(p)));
                    }
                    Ok(())
                });
            }
            Act::Undo => self.work.ask(Ask::Undo(true)),
            Act::Redo => self.work.ask(Ask::Undo(false)),
            Act::Ink(i) => self.ink(d, How::Highlight, color(INKS[i].0)),
            Act::Line(strike) => {
                if strike { self.ink(d, How::Strike, color(0xd93d42)) } else { self.ink(d, How::Underline, color(0x2670d9)) }
            }
            Act::Copy => {
                let s = self.chosen();
                if !s.is_empty() {
                    d.say(if ops::put_text(d.hwnd, &s).is_ok() { tr!("Copiado") } else { tr!("Não foi possível copiar") });
                }
            }
            Act::All => {
                // Só a página: num livro inteiro isto não serviria para nada.
                let n = self.texts.get(&self.at).map_or(0, |t| t.chars.len());
                self.sel = Some(((self.at, 0), (self.at, n)));
            }
            Act::Unmark(i, id) => self.work.ask(Ask::Unmark(i, id)),
            Act::Unlock => {
                let (p, k) = (self.path.clone(), self.key.string());
                self.load(d, p, k);
            }
            Act::Reveal => ops::reveal(&self.path),
            Act::Properties => {
                let _ = ops::properties(d.hwnd, std::slice::from_ref(&self.path));
            }
            Act::Leave => self.work.ask(Ask::Save(None)),
            Act::Drop => {
                self.dirty = false;
                self.after(d);
            }
            Act::Page(_) | Act::Number | Act::Key | Act::Quiet => {}
        }
        Ok(())
    }

    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => self.heard(d)?,
            Ev::Scrolled => self.arrived(d),
            Ev::Timer(TYPED) => {
                d.stop(TYPED);
                self.hunt(d);
            }
            Ev::Timer(SETTLE) => {
                d.stop(SETTLE);
                self.arrived(d);
                self.need(d);
            }
            Ev::Timer(AUTO) => {
                let v = self.view(d.size);
                if let Some(at) = d.mouse.filter(|_| self.holding) {
                    let off = if at.1 < v.y { at.1 - v.y } else { (at.1 - v.bottom()).max(0.0) };
                    d.scroll_to(d.unrolled() + (off * 0.5).clamp(-60.0, 60.0), None)?;
                    if let (Some((a, _)), Some(s)) = (self.sel, self.spot(d, at)) {
                        self.sel = Some((a, s));
                    }
                    d.paint();
                }
            }
            Ev::Double(x, y) if self.ready() => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                if let Some((i, c)) = self.spot(d, at) {
                    let (a, b) = self.texts[&i].word(c);
                    self.sel = Some(((i, a), (i, b)));
                    (self.holding, self.from) = (true, (-99.0, -99.0));
                    d.paint();
                }
            }
            Ev::Down(..) => {
                self.sel = None;
                self.focus(d, Focus::Page);
            }
            Ev::Menu(x, y) if self.ready() => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                if !self.view(d.size).contains(at.0, at.1) {
                    return Ok(());
                }
                let i = |icon, text, keys, act| Row::Item(Item { icon, text, keys, on: false, red: false, act });
                let mut v = vec![];
                if self.span().is_some() {
                    v.push(i('\u{E8C8}', tr!("Copiar"), "Ctrl+C", Act::Copy));
                    if self.open {
                        v.push(i('\u{E7E6}', tr!("Marcar"), "H", Act::Ink(0)));
                    }
                }
                if let Some((p, id)) = self.marked(d, at).filter(|_| self.open) {
                    v.push(i('\u{E75C}', tr!("Tirar a marca"), "", Act::Unmark(p, id)));
                }
                v.extend([i('\u{E8B3}', tr!("Selecionar a página"), "Ctrl+A", Act::All), i('\u{E721}', tr!("Procurar"), "Ctrl+F", Act::Find)]);
                d.menu(at, &v)?;
            }
            Ev::Wheel(n, x, y) if self.ready() => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                let v = self.view(d.size);
                if win::held(VK_CONTROL) {
                    self.zoom_to(d, self.zoom * 1.12f32.powf(n as f32 / 120.0), Some(at).filter(|a| v.contains(a.0, a.1)));
                } else if self.side && at.0 < SIDE {
                    self.slide(d.size, self.side_at - n as f32 / 120.0 * 110.0);
                    self.need(d);
                } else if win::held(VK_SHIFT) {
                    self.pan = (self.pan - n as f32 / 120.0 * 80.0).clamp(0.0, self.wide(v) - v.w);
                }
                d.paint();
            }
            Ev::Drop => {
                if let Some(p) = win::dropped().into_iter().find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))) {
                    self.turn_to(d, p)?;
                } else {
                    d.say(tr!("Só abro arquivos PDF"));
                }
            }
            Ev::Char(c) => {
                if let Some(f) = self.field().filter(|_| !c.is_control()) {
                    f.insert(&c.to_string());
                    if self.focus == Focus::Find {
                        d.timer(TYPED, 220);
                    }
                    d.paint();
                } else if self.ready() && c.eq_ignore_ascii_case(&'h') {
                    self.act(d, Act::Ink(0))?;
                }
            }
            Ev::Key(k) => self.press(d, VIRTUAL_KEY(k))?,
            _ => {}
        }
        Ok(())
    }
}
impl Reader {
    fn press(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        if ctrl && k == VK_O {
            return self.act(d, Act::Open);
        }
        if !self.ready() {
            match k {
                VK_RETURN if self.focus == Focus::Key => self.act(d, Act::Unlock)?,
                VK_ESCAPE => d.quit(),
                _ => {
                    if let Some(f) = self.field() {
                        f.key(k, ctrl, shift);
                    }
                    d.paint();
                }
            }
            return Ok(());
        }
        let v = self.view(d.size);
        let now = d.unrolled();
        let on = d.theme.motion.sink();
        let a = match k {
            VK_F if ctrl => Act::Find,
            VK_F3 => if shift { Act::Before } else { Act::Next },
            VK_S if ctrl => if shift { Act::SaveAs } else { Act::Save },
            VK_P if ctrl => Act::Print,
            VK_ADD | VK_OEM_PLUS if ctrl => Act::Zoom(true),
            VK_SUBTRACT | VK_OEM_MINUS if ctrl => Act::Zoom(false),
            VK_0 | VK_NUMPAD0 if ctrl => Act::Fit,
            VK_1 | VK_NUMPAD1 if ctrl => Act::Real,
            VK_G if ctrl => {
                self.number.mark_all();
                self.focus(d, Focus::Number);
                return Ok(());
            }
            VK_RETURN if self.focus == Focus::Find => if shift { Act::Before } else { Act::Next },
            VK_RETURN if self.focus == Focus::Number => {
                let n = self.number.string().trim().parse::<usize>().unwrap_or(self.at + 1);
                self.focus(d, Focus::Page);
                return self.go(d, n.saturating_sub(1));
            }
            VK_ESCAPE if self.focus == Focus::Number => {
                self.focus(d, Focus::Page);
                return Ok(());
            }
            VK_ESCAPE if self.sel.is_some() => {
                self.sel = None;
                d.paint();
                return Ok(());
            }
            VK_ESCAPE if self.find => Act::Clear,
            _ => {
                let finding = self.focus == Focus::Find;
                if let Some(f) = self.field() {
                    if f.key(k, ctrl, shift) == Did::Changed && finding {
                        d.timer(TYPED, 220);
                    }
                    d.paint();
                    return Ok(());
                }
                match k {
                    VK_C if ctrl => Act::Copy,
                    VK_A if ctrl => Act::All,
                    VK_Z if ctrl => Act::Undo,
                    VK_Y if ctrl => Act::Redo,
                    VK_HOME => return d.scroll_to(0.0, None),
                    VK_END => return d.scroll_to(f32::MAX, None),
                    VK_NEXT => return d.scroll_to(now + v.h * 0.9, on),
                    VK_PRIOR => return d.scroll_to(now - v.h * 0.9, on),
                    VK_SPACE => return d.scroll_to(now + if shift { -0.9 } else { 0.9 } * v.h, on),
                    VK_DOWN => return d.scroll_to(now + 80.0, on),
                    VK_UP => return d.scroll_to(now - 80.0, on),
                    VK_RIGHT | VK_LEFT => {
                        let more = self.wide(v) - v.w;
                        if more < 1.0 {
                            return self.act(d, Act::Step(k == VK_RIGHT));
                        }
                        self.pan = (self.pan + if k == VK_RIGHT { 80.0 } else { -80.0 }).clamp(0.0, more);
                        d.paint();
                        return Ok(());
                    }
                    _ => return Ok(()),
                }
            }
        };
        self.act(d, a)
    }
}

fn main() {
    shell::run::<Reader>();
}
#[cfg(test)]
mod real {
    /// Confere com arquivos de verdade: `SMOOTH_PDF_PASTA` diz onde estão; as fotos ficam ao lado.
    #[test]
    #[ignore]
    fn compara() {
        let dir = std::path::PathBuf::from(std::env::var("SMOOTH_PDF_PASTA").unwrap());
        unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED).ok().unwrap() };
        for e in std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "pdf")) {
            let b = std::fs::read(e.path()).unwrap();
            let name = e.file_name().to_string_lossy().into_owned();
            let f = crate::doc::File::open(b.clone());
            let v = f.pages();
            let t0 = std::time::Instant::now();
            let texts: Vec<_> = v.iter().map(|p| crate::text::Text::of(&f, p)).collect();
            println!("{name}: {} páginas, texto em {:?}, trancado {}", v.len(), t0.elapsed(), f.locked());
            if !f.locked() {
                std::fs::write(e.path().with_extension("txt"), texts.iter().map(|t| t.string(0, usize::MAX)).collect::<Vec<_>>().join("\u{c}")).unwrap();
            }
            let s = crate::sheet::Sheets::open(&b, "");
            let Ok(s) = s else {
                println!("  sem senha: {:?}; com senha: {}", s.err(), crate::sheet::Sheets::open(&b, "abc").map(|s| s.sizes().len()).unwrap_or(0));
                continue;
            };
            println!("  tamanhos {:?} corte {:?} volta {}", s.sizes()[0], v[0].crop, v[0].turn);
            // Marca "parque" em três jeitos e fotografa.
            let (mut data, hits) = (b.clone(), texts[0].find("parque"));
            for (i, h) in hits.iter().take(3).enumerate() {
                let f = crate::doc::File::open(data.clone());
                let how = [crate::mark::How::Highlight, crate::mark::How::Underline, crate::mark::How::Strike][i];
                data.extend(crate::mark::add(&f, &f.pages()[0], how, [1.0, 0.85, 0.2], &texts[0].bands(h.0, h.1), "parque", "D:20260101120000").unwrap());
            }
            std::fs::write(dir.join("marcado").join(&name), &data).unwrap();
            let s = crate::sheet::Sheets::open(&data, "").unwrap();
            let t0 = std::time::Instant::now();
            let img = s.draw(0, 900, false).unwrap();
            println!("  desenho em {:?}", t0.elapsed());
            img.save(&dir.join("marcado").join(name + ".png")).unwrap();
        }
    }
}
