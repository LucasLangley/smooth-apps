//! A área de trabalho: uma janela transparente presa embaixo de todas as outras, cobrindo todas as
//! telas, sobre o papel de parede de verdade. Os ícones do Windows ficam só escondidos, e voltam quando ela fecha.
#![windows_subsystem = "windows"]
mod grid;
mod land;
mod real;

use smooth_base::tr;
use grid::{Cell, STEP};
use land::{Land, Spot, Told};
use real::{BIN, COMPUTER};
use smooth_base::art::{self, Key, Studio};
use smooth_base::field::{Did, Field};
use smooth_base::files::{self, Entry};
use smooth_base::halo::Halo;
use smooth_base::menu::{Item, Row};
use smooth_base::native::{self, Shell};
use smooth_base::stand;
use smooth_base::ops::{self, Op};
use smooth_base::sheet::{Row as Line, Sheet};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, MINE};
use smooth_base::undo::{self, Step};
use smooth_base::win::{self, Ev};
use smooth_base::{boot, item, style};
use smooth_compose::glass::fade;
use smooth_compose::parts::glide;
use smooth_compose::{Align, Bitmap, Layer, Painter};
use smooth_motion::Spring;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_PublicDesktop, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

/// Junta várias mudanças seguidas na pasta numa leitura só.
const READ: usize = MINE;
/// Confere se os ícones do Windows voltaram (o Explorador reiniciou) e se a tela mudou.
const CHECK: usize = MINE + 1;
const AGAIN: usize = MINE + 2;
const EDGE: f32 = 10.0;
/// Ícone, largura e altura do lugar de cada um.
const SIZES: [(f32, f32, f32); 3] = [(40.0, 86.0, 92.0), (56.0, 102.0, 112.0), (84.0, 128.0, 144.0)];

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Open,
    Where,
    Cut,
    Copy,
    CopyPath,
    Paste,
    Rename,
    Recycle,
    Send,
    Properties,
    More,
    Empty,
    EmptyYes,
    Undo,
    Redo,
    New,
    Folder,
    Text,
    View,
    Size(usize),
    Auto,
    Boot,
    Order,
    Sort(usize),
    Refresh,
    Edit,
    With,
    Terminal,
    Screen,
    Personal,
    Leave,
    Name,
    Back,
}
/// Uma tela, no espaço da janela.
#[derive(Clone, Copy, PartialEq)]
struct Zone {
    r: Rect,
    /// Quanto a escala dela difere da escala da janela.
    f: f32,
}
struct Thing {
    e: Entry,
    /// Lixeira, Este Computador…
    odd: bool,
    cell: Cell,
    /// O tamanho em que foi pintado, pela tela em que está.
    f: f32,
    layer: Layer,
    dirty: bool,
}
enum Press {
    Item { at: (f32, f32), path: PathBuf, alone: bool },
    Carry { from: (f32, f32) },
    Band { from: (f32, f32), kept: HashSet<PathBuf> },
}
struct Picture {
    image: Option<Rc<Bitmap>>,
    thumb: bool,
    tries: u8,
    again: Option<Instant>,
}
enum Msg {
    Art(art::Picture),
    Done { op: Option<Op>, back: Option<bool>, turn: Option<u32>, r: Result<(bool, Vec<Step>)> },
}
type Levels = Vec<(String, Vec<native::Entry>)>;

struct Ground {
    homes: Vec<PathBuf>,
    things: Vec<Thing>,
    saved: HashMap<String, Cell>,
    size: usize,
    auto: bool,
    sel: HashSet<PathBuf>,
    lead: Option<PathBuf>,
    press: Option<Press>,
    edit: Option<(PathBuf, Field, f32)>,
    hover: Halo,
    band: Halo,
    aim: Halo,
    pictures: HashMap<Key, Picture>,
    studio: Studio,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    past: Vec<Vec<Step>>,
    future: Vec<Vec<Step>>,
    cut: HashSet<PathBuf>,
    spot: Rc<Spot>,
    sheet: Option<(Sheet, Rc<Shell>, Levels)>,
    gone: Option<(Sheet, Instant)>,
    selecting: bool,
    /// Onde o menu nasceu, para o segundo nascer no mesmo lugar.
    origin: (f32, f32),
    screens: Vec<(RECT, f32)>,
    zones: Vec<Zone>,
    leave: bool,
    peek: smooth_base::peek::Peek,
    /// Só nos testes: um papel de parede para as fotos.
    paper: Option<Layer>,
}

fn known(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?.to_string().ok() }.map(PathBuf::from)
}
fn homes() -> Vec<PathBuf> {
    if cfg!(debug_assertions) {
        let p = std::env::var_os("SMOOTH_DESK_PASTA").map(PathBuf::from).or_else(|| Some(shell::folder(Ground::ABOUT.folder)?.join("area")));
        return p.into_iter().collect();
    }
    [known(&FOLDERID_Desktop), known(&FOLDERID_PublicDesktop)].into_iter().flatten().collect()
}
fn places() -> Option<PathBuf> {
    Some(shell::folder(Ground::ABOUT.folder)?.join("lugares.txt"))
}
fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}
/// O nome como aparece: atalhos não mostram o fim, como no Windows.
fn title(e: &Entry) -> &str {
    let n = &e.name;
    let cut = n.len().saturating_sub(4);
    if !e.dir && n.is_char_boundary(cut) && [".lnk", ".url"].iter().any(|x| n[cut..].eq_ignore_ascii_case(x)) { &n[..cut] } else { n }
}
fn read(homes: &[PathBuf]) -> Vec<(Entry, bool)> {
    let odd = real::virtuals().into_iter().map(|(id, name)| {
        // Muda quando enche ou esvazia, para o desenho ser pedido de novo.
        let time = if id == BIN { (real::thrown() > 0) as u64 } else { 0 };
        (Entry { name: name.into(), alias: None, path: id.into(), dir: false, size: 0, time, cloud: false, packed: false }, true)
    });
    let mut all: Vec<Entry> = homes.iter().flat_map(|h| files::list(h).unwrap_or_default()).collect();
    files::sort(&mut all, files::Sort::Name, false);
    odd.chain(all.into_iter().map(|e| (e, false))).collect()
}

impl Ground {
    fn dims(&self) -> (f32, f32, f32) {
        SIZES[self.size]
    }
    /// Quantas colunas e linhas cabem em cada tela.
    fn rooms(&self) -> Vec<Cell> {
        let (_, w, h) = self.dims();
        self.zones.iter().map(|z| ((((z.r.w - EDGE * 2.0) / (w * z.f)) as i32).clamp(1, STEP - 1), (((z.r.h - EDGE * 2.0) / (h * z.f)) as i32).max(1))).collect()
    }
    fn zone(&self, c: Cell) -> Zone {
        self.zones[(c.0.max(0) / STEP) as usize % self.zones.len()]
    }
    fn spot_of(&self, c: Cell) -> Rect {
        let ((_, w, h), z) = (self.dims(), self.zone(c));
        rect(z.r.x + EDGE + (c.0 % STEP) as f32 * w * z.f, z.r.y + EDGE + c.1 as f32 * h * z.f, w * z.f, h * z.f)
    }
    /// A tela em que um ponto está, ou a mais perto dele.
    fn screen(&self, (x, y): (f32, f32)) -> usize {
        let far = |r: Rect| (r.x - x).max(x - r.right()).max(0.0).hypot((r.y - y).max(y - r.bottom()).max(0.0));
        (0..self.zones.len()).min_by(|a, b| far(self.zones[*a].r).total_cmp(&far(self.zones[*b].r))).unwrap_or(0)
    }
    /// O lugar sob um ponto.
    fn cell_at(&self, at: (f32, f32)) -> Cell {
        let (s, (_, w, h)) = (self.screen(at), self.dims());
        let (z, room) = (self.zones[s], self.rooms()[s]);
        let n = |v: f32, max: i32| (v.floor() as i32).clamp(0, max - 1);
        (s as i32 * STEP + n((at.0 - z.r.x - EDGE) / (w * z.f), room.0), n((at.1 - z.r.y - EDGE) / (h * z.f), room.1))
    }
    /// Onde cada tela fica dentro da janela. Diz se mudou.
    fn map(&mut self, d: &mut Desk<Self>) -> bool {
        let all = bounds(&self.screens);
        let at = |v: i32, from: i32| (v - from) as f32 / d.k;
        let zones = self.screens.iter().map(|(r, k)| Zone { r: rect(at(r.left, all.left), at(r.top, all.top), at(r.right, r.left), at(r.bottom, r.top)), f: k / d.k }).collect();
        let new = zones != self.zones;
        self.zones = zones;
        if new {
            d.place = Some(self.zones[0].r);
        }
        new
    }
    fn at(&self, x: f32, y: f32) -> Option<usize> {
        self.things.iter().rposition(|t| self.spot_of(t.cell).inset(5.0, 3.0).contains(x, y))
    }
    fn find(&self, p: &Path) -> Option<usize> {
        self.things.iter().position(|t| t.e.path == p)
    }
    /// Os escolhidos, o último na frente.
    fn picks(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = self.things.iter().filter(|t| self.sel.contains(&t.e.path)).map(|t| t.e.path.clone()).collect();
        v.sort_by_key(|p| Some(p) != self.lead.as_ref());
        v
    }
    /// Só os que são arquivos ou pastas.
    fn real(&self) -> Vec<PathBuf> {
        self.picks().into_iter().filter(|p| self.find(p).is_some_and(|i| !self.things[i].odd)).collect()
    }
    fn choose(&mut self, v: impl IntoIterator<Item = PathBuf>) {
        let new: HashSet<PathBuf> = v.into_iter().collect();
        for t in &mut self.things {
            t.dirty |= new.contains(&t.e.path) != self.sel.contains(&t.e.path);
        }
        if !self.lead.as_ref().is_some_and(|l| new.contains(l)) {
            self.lead = self.things.iter().map(|t| &t.e.path).find(|p| new.contains(*p)).cloned();
        }
        self.sel = new;
    }
    /// Lê as pastas de novo, guardando o que não mudou.
    fn load(&mut self, d: &mut Desk<Self>, first: bool) -> Result<()> {
        let mut old: HashMap<PathBuf, Thing> = self.things.drain(..).map(|t| (t.e.path.clone(), t)).collect();
        let kids = d.back.Children()?;
        for (e, odd) in read(&self.homes) {
            let t = match old.remove(&e.path) {
                Some(t) => Thing { dirty: t.dirty || t.e != e, e, ..t },
                None => {
                    let layer = d.gfx.layer()?;
                    kids.InsertAtTop(&layer.visual)?;
                    fade(&layer.visual, Some(0.0), 1.0, d.theme.motion.content_in(), Duration::ZERO)?;
                    Thing { e, odd, cell: (-1, -1), f: 0.0, layer, dirty: true }
                }
            };
            self.things.push(t);
        }
        for t in old.values() {
            kids.Remove(&t.layer.visual)?;
        }
        let here: HashSet<PathBuf> = self.things.iter().map(|t| t.e.path.clone()).collect();
        self.sel.retain(|p| here.contains(p));
        if self.edit.as_ref().is_some_and(|e| !here.contains(&e.0)) {
            self.edit = None;
        }
        self.arrange(d, if first { None } else { d.theme.motion.sink() })
    }
    /// Põe cada um no lugar; quem já estava em outro vai até lá.
    fn arrange(&mut self, d: &mut Desk<Self>, on: Option<Spring>) -> Result<()> {
        let names: Vec<String> = self.things.iter().map(|t| key(&t.e.path)).collect();
        let none = HashMap::new();
        let cells = grid::seat(if self.auto { &none } else { &self.saved }, &names, &self.rooms());
        for (i, c) in cells.into_iter().enumerate() {
            let new = self.things[i].cell.0 < 0;
            self.things[i].cell = c;
            self.settle(d, i, on.filter(|_| !new))?;
        }
        self.tell_spots(d);
        d.paint();
        Ok(())
    }
    fn settle(&mut self, d: &Desk<Self>, i: usize, on: Option<Spring>) -> Result<()> {
        let f = self.zone(self.things[i].cell).f;
        if self.things[i].f != f {
            (self.things[i].f, self.things[i].dirty) = (f, true);
        }
        let r = self.spot_of(self.things[i].cell).scale(d.k);
        glide(&self.things[i].layer.visual, r.x.round(), r.y.round(), on)
    }
    /// Quem recebe arquivos precisa saber onde estão as pastas.
    fn tell_spots(&self, d: &Desk<Self>) {
        *self.spot.into.borrow_mut() = self.things.iter().filter(|t| t.e.dir || t.e.path.as_os_str() == BIN).map(|t| (self.spot_of(t.cell).inset(5.0, 3.0).scale(d.k), t.e.path.clone())).collect();
    }
    /// Guarda os lugares. Quem está fora do seu só porque a tela encolheu continua dono dele.
    fn remember(&mut self) {
        for t in &self.things {
            self.saved.entry(key(&t.e.path)).or_insert(t.cell);
        }
        let mut v: Vec<_> = self.saved.iter().collect();
        v.sort();
        let s: String = v.iter().map(|(n, c)| format!("{}\t{}\t{n}\n", c.0, c.1)).collect();
        if let Some(p) = places() {
            let _ = p.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(p, s);
        }
    }
    /// Pinta os que mudaram e pede as imagens que faltam.
    fn show(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let (icon, w, h) = self.dims();
        let pal = d.theme.pal;
        let (pictures, sel, cut, edit) = (&self.pictures, &self.sel, &self.cut, self.edit.as_ref().map(|e| &e.0));
        for t in &mut self.things {
            if !t.dirty && !t.layer.stale() {
                continue;
            }
            t.dirty = false;
            let on = sel.contains(&t.e.path);
            let art = art::job(&t.e, 0).map(|j| j.key);
            let art = if t.odd { Some(Key::Own(t.e.path.clone(), t.e.time)) } else { art };
            let art = art.and_then(|k| pictures.get(&k)).and_then(|a| Some((a.image.as_ref()?, a.thumb)));
            let faint = if cut.contains(&t.e.path) { 0.45 } else { 1.0 };
            t.layer.paint(w, h, d.k * t.f, |p| {
                if on {
                    let r = p.area().inset(3.0, 2.0);
                    p.fill(r, 13.0, pal.accent.alpha(0.26));
                    p.stroke(r, 13.0, 1.0, pal.accent.alpha(0.65));
                }
                let a = rect((w - icon) / 2.0, 8.0, icon, icon);
                match art {
                    _ if t.e.dir => item::folder(p, a.center(icon * 1.02, icon * 0.84), &pal, None, faint < 1.0),
                    Some((i, true)) => {
                        let k = ((w - 18.0) / i.w as f32).min(icon / i.h as f32);
                        let f = a.center(i.w as f32 * k, i.h as f32 * k);
                        p.fill(f.offset(0.0, 1.5), 7.0, Color::BLACK.alpha(0.25));
                        p.image(i, f, 6.0, faint);
                        p.stroke(f, 6.0, 1.0, Color::WHITE.alpha(0.22));
                    }
                    Some((i, false)) => p.image_fit(i, a, faint),
                    None => p.fill(a.center(icon * 0.76, icon * 0.94), 8.0, Color::WHITE.alpha(0.16)),
                }
                if t.e.cloud && !t.e.dir {
                    p.icon('\u{E753}', rect(a.right() - 4.0, a.y - 3.0, 16.0, 16.0), 12.0, Color::WHITE);
                }
                if edit != Some(&t.e.path) {
                    let r = rect(6.0, a.bottom() + 5.0, w - 12.0, 16.0);
                    let (one, two) = item::split(p, title(&t.e), r.w, 12.0, 550);
                    let two = item::middle(p, two, r.w, 12.0, 550);
                    for (i, s) in [one, &two].into_iter().enumerate().filter(|s| !s.1.is_empty()) {
                        name(p, s, r.offset(0.0, i as f32 * 16.0), faint);
                    }
                }
            })?;
        }
        self.want();
        Ok(())
    }
    fn want(&mut self) {
        let now = Instant::now();
        let big = self.screens.iter().map(|s| s.1).fold(1.0, f32::max);
        let px = (self.dims().0 * big * 1.5) as i32;
        let mut v = vec![];
        for t in &self.things {
            let j = if t.odd { Some(art::Job { key: Key::Own(t.e.path.clone(), t.e.time), path: t.e.path.clone(), thumb: false, px }) } else { art::job(&t.e, px) };
            let Some(j) = j else { continue };
            let ask = self.pictures.get(&j.key).is_none_or(|p| p.again.is_some_and(|a| a <= now) && p.tries < 6);
            if ask && !v.iter().any(|x: &art::Job| x.key == j.key) {
                v.push(j);
            }
        }
        if !v.is_empty() {
            self.studio.want(v);
        }
    }
    fn begin(&mut self, d: &mut Desk<Self>, op: Op, turn: Option<u32>) {
        let (tx, bell, h) = (self.tx.clone(), d.bell(), d.hwnd.0 as isize);
        work(move || {
            let r = ops::run_noted(&op, h, false);
            let _ = tx.send(Msg::Done { op: Some(op), back: None, turn, r });
            bell();
        });
    }
    /// Desfaz o último passo, ou refaz.
    fn step_back(&mut self, d: &mut Desk<Self>, undo: bool) {
        let Some(v) = (if undo { self.past.pop() } else { self.future.pop() }) else {
            return d.say(if undo { tr!("Não há o que desfazer") } else { tr!("Não há o que refazer") });
        };
        let (tx, bell, h) = (self.tx.clone(), d.bell(), d.hwnd.0 as isize);
        work(move || {
            let r = undo::back(&v, h, false);
            let _ = tx.send(Msg::Done { op: None, back: Some(undo), turn: None, r });
            bell();
        });
    }
    fn done(&mut self, d: &mut Desk<Self>, op: Option<Op>, back: Option<bool>, turn: Option<u32>, r: Result<(bool, Vec<Step>)>) -> Result<()> {
        if turn.is_some() {
            if matches!(r, Ok((true, _))) && turn == Some(ops::turn()) {
                ops::drop_held();
            }
            self.uncut();
        }
        match r {
            Ok((_, steps)) if !steps.is_empty() => match back {
                Some(true) => self.future.push(steps),
                Some(false) => self.past.push(steps),
                None => {
                    self.past.push(steps);
                    self.future.clear();
                }
            },
            // Cancelar não é erro.
            Err(e) if ![0x800704C7u32, 0x80270000].contains(&(e.code().0 as u32)) => d.say(tr!("O Windows não conseguiu terminar")),
            _ => {}
        }
        if let Some(op) = &op {
            // O nome novo herda o lugar do antigo.
            if let (Op::Rename(old, _), [new]) = (op, &op.after()[..]) {
                if let Some(c) = self.saved.get(&key(old)).copied() {
                    self.saved.insert(key(new), c);
                }
            }
        }
        self.load(d, false)?;
        if let Some(op) = op {
            let after = op.after();
            if after.iter().any(|p| self.find(p).is_some()) {
                self.choose(after);
            }
        }
        self.remember();
        Ok(())
    }
    fn uncut(&mut self) {
        for t in &mut self.things {
            t.dirty |= self.cut.contains(&t.e.path);
        }
        self.cut.clear();
    }
    fn open(&mut self, d: &mut Desk<Self>) {
        let v = self.picks();
        if v.len() > 15 {
            return d.say(tr!("São muitos para abrir de uma vez"));
        }
        for p in v {
            let dir = self.find(&p).is_some_and(|i| self.things[i].e.dir) || files::shortcut(&p).is_some();
            if p.as_os_str() == COMPUTER {
                match ops::sibling("Files") {
                    Some(x) => drop(std::process::Command::new(x).spawn()),
                    None => ops::open_in("", &p),
                }
            } else {
                ops::open_in(if dir { "Files" } else { "" }, &p);
            }
        }
    }
    fn rename(&mut self) {
        let Some(i) = self.lead.as_ref().and_then(|p| self.find(p)).filter(|i| !self.things[*i].odd) else { return };
        let t = &mut self.things[i];
        let s = title(&t.e);
        let mut f = Field::new(s);
        let n = s.chars().count();
        // O fim do nome fica de fora, para não ser trocado sem querer.
        let stem = if t.e.dir { n } else { s.rfind('.').filter(|b| *b > 0).map_or(n, |b| s[..b].chars().count()) };
        f.mark(0, stem);
        t.dirty = true;
        self.edit = Some((t.e.path.clone(), f, 0.0));
    }
    fn named(&mut self, d: &mut Desk<Self>, yes: bool) {
        let Some((p, f, _)) = self.edit.take() else { return };
        d.paint();
        let Some(i) = self.find(&p) else { return };
        let t = &mut self.things[i];
        t.dirty = true;
        let s: String = f.string().trim().trim_end_matches('.').into();
        if !yes || s.is_empty() || s == title(&t.e) {
            return;
        }
        if !s.chars().all(ops::allowed) {
            return d.say("Um nome não pode ter \\ / : * ? \" < > |");
        }
        let new = format!("{s}{}", &t.e.name[title(&t.e).len()..]);
        self.begin(d, Op::Rename(p, new), None);
    }
    /// Cria e já deixa escrever o nome.
    fn born(&mut self, d: &mut Desk<Self>, r: std::io::Result<PathBuf>) -> Result<()> {
        match r {
            Ok(p) => {
                self.past.push(vec![Step::Throw(p.clone())]);
                self.future.clear();
                // Nasce onde o menu foi aberto.
                let taken = self.things.iter().map(|t| t.cell).collect();
                let c = grid::settle(&taken, &[self.cell_at(self.origin)], &self.rooms())[0];
                self.saved.insert(key(&p), c);
                self.load(d, false)?;
                self.choose([p]);
                self.remember();
                self.rename();
            }
            Err(_) => d.say(tr!("Não foi possível criar aqui")),
        }
        Ok(())
    }
    /// Muda os escolhidos de lugar, tanto para o lado e tanto para baixo.
    fn shift(&mut self, d: &mut Desk<Self>, by: (f32, f32)) -> Result<()> {
        if self.auto {
            d.say(tr!("Os ícones estão se organizando sozinhos; desligue em Exibir"));
            return self.arrange(d, d.theme.motion.bounce());
        }
        let moving: Vec<usize> = (0..self.things.len()).filter(|i| self.sel.contains(&self.things[*i].e.path)).collect();
        let taken = self.things.iter().filter(|t| !self.sel.contains(&t.e.path)).map(|t| t.cell).collect();
        let want: Vec<Cell> = moving.iter().map(|i| self.spot_of(self.things[*i].cell)).map(|r| self.cell_at((r.cx() + by.0, r.cy() + by.1))).collect();
        for (i, c) in moving.iter().zip(grid::settle(&taken, &want, &self.rooms())) {
            self.things[*i].cell = c;
            self.saved.insert(key(&self.things[*i].e.path), c);
            self.settle(d, *i, d.theme.motion.bounce())?;
        }
        self.remember();
        self.tell_spots(d);
        Ok(())
    }
    fn sort(&mut self, d: &mut Desk<Self>, by: usize) -> Result<()> {
        let mut v: Vec<Entry> = self.things.iter().filter(|t| !t.odd).map(|t| t.e.clone()).collect();
        files::sort(&mut v, [files::Sort::Name, files::Sort::Name, files::Sort::Size, files::Sort::Time][by], by > 1);
        if by == 1 {
            v.sort_by_key(|e| (!e.dir, e.ext()));
        }
        let order: Vec<PathBuf> = self.things.iter().filter(|t| t.odd).map(|t| t.e.path.clone()).chain(v.into_iter().map(|e| e.path)).collect();
        self.things.sort_by_key(|t| order.iter().position(|p| *p == t.e.path));
        self.saved.clear();
        // Cada tela se organiza com os ícones que já eram dela.
        let rooms = self.rooms();
        let mut n = vec![0; rooms.len()];
        for t in &self.things {
            let s = (t.cell.0 / STEP) as usize % rooms.len();
            self.saved.insert(key(&t.e.path), (s as i32 * STEP + n[s] / rooms[s].1, n[s] % rooms[s].1));
            n[s] += 1;
        }
        self.arrange(d, d.theme.motion.sink())?;
        self.remember();
        Ok(())
    }
    /// Até onde os escolhidos vão com o ponteiro, e a pasta sob ele.
    fn carry(&mut self, d: &mut Desk<Self>, from: (f32, f32), at: (f32, f32)) -> Result<()> {
        let k = d.k;
        for t in self.things.iter().filter(|t| self.sel.contains(&t.e.path)) {
            let r = self.spot_of(t.cell).offset(at.0 - from.0, at.1 - from.1).scale(k);
            glide(&t.layer.visual, r.x.round(), r.y.round(), None)?;
        }
        match self.under(at) {
            Some(i) => self.aim.go(self.spot_of(self.things[i].cell).inset(3.0, 2.0).scale(k), d.theme.motion.follow(), d.theme.motion.content_in()),
            None => self.aim.hide(d.theme.motion.content_in()),
        }
    }
    /// A pasta, ou a Lixeira, em que os escolhidos cairiam.
    fn under(&self, at: (f32, f32)) -> Option<usize> {
        let r = |t: &Thing| self.spot_of(t.cell).inset(16.0, 10.0).contains(at.0, at.1);
        self.things.iter().position(|t| (t.e.dir || t.e.path.as_os_str() == BIN) && !self.sel.contains(&t.e.path) && r(t)).filter(|_| !self.real().is_empty())
    }
    fn drop_at(&mut self, d: &mut Desk<Self>, from: (f32, f32), at: (f32, f32)) -> Result<()> {
        self.aim.hide(d.theme.motion.content_in())?;
        if let Some(i) = self.under(at) {
            let (to, v) = (self.things[i].e.path.clone(), self.real());
            self.arrange(d, d.theme.motion.sink())?;
            self.begin(d, if to.as_os_str() == BIN { Op::Recycle(v) } else { Op::Move(v, to) }, None);
            return Ok(());
        }
        self.shift(d, (at.0 - from.0, at.1 - from.1))
    }
    fn landed(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let told: Vec<Told> = self.spot.told.borrow_mut().drain(..).collect();
        let (x, y) = self.spot.at.get();
        let (x, y) = (x as f32 / d.k, y as f32 / d.k);
        let cell = self.cell_at((x, y));
        for t in told {
            match t {
                Told::Put(v) => {
                    self.choose(v);
                    let lead = self.lead.as_ref().and_then(|p| self.find(p)).map(|i| self.spot_of(self.things[i].cell));
                    if let Some(c) = lead {
                        self.shift(d, (x - c.cx(), y - c.cy()))?;
                    }
                }
                Told::Do(op) => {
                    self.hold(&op, cell);
                    self.begin(d, op, None);
                }
                Told::Did(op, r) => {
                    self.hold(&op, cell);
                    self.done(d, Some(op), None, None, r)?;
                }
            }
        }
        let over = *self.spot.over.borrow();
        match over {
            Some(r) => self.aim.go(r, d.theme.motion.follow(), d.theme.motion.content_in()),
            None => self.aim.hide(d.theme.motion.content_in()),
        }
    }
    /// Guarda para quem vai chegar o lugar onde foi solto.
    fn hold(&mut self, op: &Op, at: Cell) {
        let new: Vec<PathBuf> = op.after().into_iter().filter(|p| p.parent() == self.homes.first().map(|h| h.as_path())).collect();
        let taken = self.things.iter().map(|t| t.cell).collect();
        let want: Vec<Cell> = (0..new.len() as i32).map(|i| (at.0, at.1 + i)).collect();
        for (p, c) in new.iter().zip(grid::settle(&taken, &want, &self.rooms())) {
            self.saved.insert(key(p), c);
        }
    }

    // ---- o menu completo do Windows -------------------------------------------------------------

    fn more(&mut self, d: &mut Desk<Self>) {
        let v = self.real();
        d.modal(
            move |h| {
                let s = if v.is_empty() { Shell::desk(h) } else { Shell::open(h, &v, false) };
                s.map(|s| {
                    let all = s.read(None);
                    (Rc::new(s), all)
                })
            },
            |s, d, r| match r {
                Ok((shell, all)) if !all.is_empty() => s.lay(d, shell, vec![(String::new(), all)]),
                _ => {
                    d.say(tr!("O Windows não mostrou o menu"));
                    Ok(())
                }
            },
        );
    }
    fn lay(&mut self, d: &mut Desk<Self>, shell: Rc<Shell>, levels: Levels) -> Result<()> {
        self.unsheet(d)?;
        let Some((name, all)) = levels.last() else { return Ok(()) };
        let mut rows = vec![];
        if levels.len() > 1 {
            rows.push(Line { text: name.clone(), icon: Some('\u{E76B}'), on: true, bold: true, ..Default::default() });
            rows.push(Line { line: true, ..Default::default() });
        }
        rows.extend(all.iter().map(|e| Line { text: e.text.clone(), keys: e.keys.clone(), icon: None, image: e.image.clone(), on: e.on, bold: e.bold, check: e.check, deep: e.deep(), line: e.line }));
        let t = &d.theme;
        let s = Sheet::new(&d.gfx, &t.pal, &t.motion, t.glass, d.k, self.zones[self.screen(self.origin)].r, self.origin, &rows)?;
        d.front.Children()?.InsertAtTop(s.root())?;
        self.sheet = Some((s, shell, levels));
        self.hover.hide(d.theme.motion.content_in())
    }
    fn unsheet(&mut self, d: &Desk<Self>) -> Result<()> {
        if let Some((s, ..)) = self.sheet.take() {
            s.close(&d.theme.motion)?;
            let (kids, root) = (d.front.Children()?, s.root().clone());
            // Só um menu por vez: o que ainda estiver saindo some agora.
            if kids.Count()? > 1 {
                kids.RemoveAll()?;
                kids.InsertAtTop(&root)?;
            }
            // A peça precisa viver até acabar de sair.
            self.gone = Some((s, Instant::now()));
        }
        Ok(())
    }
    fn shallower(&mut self, d: &mut Desk<Self>) -> Result<()> {
        match &mut self.sheet {
            Some((_, shell, levels)) if levels.len() > 1 => {
                let (shell, mut v) = (shell.clone(), std::mem::take(levels));
                v.pop();
                self.lay(d, shell, v)
            }
            _ => Ok(()),
        }
    }
    fn choose_line(&mut self, d: &mut Desk<Self>, i: usize) -> Result<()> {
        let Some((s, shell, levels)) = &self.sheet else { return Ok(()) };
        let mut i = s.row(i);
        if levels.len() > 1 {
            if i == 0 {
                return self.shallower(d);
            }
            i -= 2;
        }
        let Some(e) = levels.last().and_then(|l| l.1.get(i)).cloned() else { return Ok(()) };
        let shell = shell.clone();
        if !e.deep() {
            d.modal(move |_| shell.run(&e), |_, _, _| Ok(()));
            return self.unsheet(d);
        }
        d.modal(move |_| (e.text.clone(), shell.read(Some(&e))), |s, d, (name, v)| {
            let Some((_, shell, levels)) = &mut s.sheet else { return Ok(()) };
            if v.is_empty() {
                return Ok(());
            }
            let (shell, mut all) = (shell.clone(), std::mem::take(levels));
            all.push((name, v));
            s.lay(d, shell, all)
        });
        Ok(())
    }
    fn menu(&mut self, d: &mut Desk<Self>, at: (f32, f32)) -> Result<()> {
        self.origin = at;
        d.place = Some(self.zones[self.screen(at)].r);
        let i = |icon, text, keys, on, act| Row::Item(Item { icon, text, keys, on, red: false, act });
        let (all, real) = (self.picks(), self.real());
        if let ([one], true) = (&all[..], real.is_empty()) {
            let mut v = vec![i('\u{E8E5}', tr!("Abrir"), "Enter", true, Act::Open)];
            if one.as_os_str() == BIN {
                v.push(Row::Item(Item { icon: '\u{E74D}', text: tr!("Esvaziar a Lixeira"), keys: "", on: real::thrown() > 0, red: true, act: Act::Empty }));
            }
            v.extend([Row::Line, i('\u{E946}', tr!("Propriedades"), "Alt+Enter", true, Act::Properties)]);
            return d.menu(at, &v);
        }
        if !all.is_empty() {
            let one = all.len() == 1;
            let mut v = vec![i('\u{E8E5}', tr!("Abrir"), "Enter", all.len() <= 15, Act::Open)];
            if one && real.iter().any(|p| title(&self.things[self.find(p).unwrap_or(0)].e).len() < p.file_name().map_or(0, |n| n.len())) {
                v.push(i('\u{E838}', tr!("Abrir o local do arquivo"), "", true, Act::Where));
            }
            if one && real.first().is_some_and(|p| stand::editor(p).is_some()) {
                v.push(i('\u{E70F}', tr!("Editar"), "", true, Act::Edit));
            }
            if !real.is_empty() && real.iter().all(|p| p.is_file()) {
                v.push(i('\u{E7AC}', tr!("Abrir com…"), "", true, Act::With));
            }
            v.extend([
                Row::Line,
                i('\u{E8C6}', tr!("Recortar"), "Ctrl+X", !real.is_empty(), Act::Cut),
                i('\u{E8C8}', tr!("Copiar"), "Ctrl+C", !real.is_empty(), Act::Copy),
                i('\u{E71B}', if one { tr!("Copiar caminho") } else { tr!("Copiar caminhos") }, "Ctrl+Shift+C", !real.is_empty(), Act::CopyPath),
                Row::Line,
                i('\u{E8AC}', tr!("Renomear"), "F2", one, Act::Rename),
                Row::Item(Item { icon: '\u{E74D}', text: tr!("Mover para a Lixeira"), keys: "Del", on: !real.is_empty(), red: true, act: Act::Recycle }),
                Row::Line,
            ]);
            if ops::sibling("Send").is_some() && real.len() <= 50 && real.iter().all(|p| p.is_file()) {
                v.push(i('\u{E8EA}', tr!("Enviar para o celular"), "", true, Act::Send));
            }
            v.extend([i('\u{E946}', tr!("Propriedades"), "Alt+Enter", true, Act::Properties), i('\u{E712}', tr!("Mais opções do Windows"), "", true, Act::More)]);
            return d.menu(at, &v);
        }
        d.menu(
            at,
            &[
                i('\u{E710}', tr!("Novo"), "", true, Act::New),
                i('\u{E8A9}', tr!("Exibir"), "", true, Act::View),
                i('\u{E8CB}', tr!("Organizar por"), "", true, Act::Order),
                Row::Line,
                i('\u{E77F}', tr!("Colar"), "Ctrl+V", ops::any_held(), Act::Paste),
                i('\u{E7A7}', tr!("Desfazer"), "Ctrl+Z", !self.past.is_empty(), Act::Undo),
                i('\u{E72C}', tr!("Atualizar"), "F5", true, Act::Refresh),
                Row::Line,
                i('\u{E756}', tr!("Abrir o terminal aqui"), "", true, Act::Terminal),
                i('\u{E7F4}', tr!("Configurações de tela"), "", true, Act::Screen),
                i('\u{E771}', tr!("Personalizar"), "", true, Act::Personal),
                i('\u{E712}', tr!("Mais opções do Windows"), "", true, Act::More),
                Row::Line,
                i('\u{E7E8}', tr!("Voltar para a área do Windows"), "", true, Act::Leave),
            ],
        )
    }
    fn settings(&self, name: &str, uri: &str) {
        if !ops::sibling("Settings").is_some_and(|x| std::process::Command::new(x).arg(name).spawn().is_ok()) {
            ops::open_in("", Path::new(uri));
        }
    }
}
/// Um nome legível sobre qualquer papel de parede.
fn name(p: &Painter, s: &str, r: Rect, faint: f32) {
    for (far, a) in [(2.2, 0.07), (1.1, 0.24)] {
        for i in 0..8 {
            let (y, x) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
            p.text(s, r.offset(x * far, y * far + 0.6), style(12.0, 550, Color::BLACK.alpha(a * faint), Align::Center));
        }
    }
    p.text(s, r, style(12.0, 550, Color::WHITE.alpha(faint), Align::Center));
}
fn work(f: impl FnOnce() + Send + 'static) {
    use windows::Win32::System::Com::*;
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        f();
        CoUninitialize();
    });
}
fn halos(d: &Desk<Ground>) -> Result<[Halo; 3]> {
    let a = d.theme.pal.accent;
    let q = 13.0 * d.k;
    let h = [Halo::new(&d.gfx, q, Color::WHITE.alpha(0.13), Color::WHITE.alpha(0.16))?, Halo::new(&d.gfx, 5.0 * d.k, a.alpha(0.20), a.alpha(0.75))?, Halo::new(&d.gfx, q, a.alpha(0.34), a.alpha(0.95))?];
    Ok(h)
}

impl Program for Ground {
    type Act = Act;
    const BARE: bool = true;
    const ABOUT: About = About { class: "SmoothDesk", name: "Área de trabalho", folder: "Smooth Desk", icon: '\u{E7F4}', size: (1100.0, 700.0), min: (200.0, 200.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let homes = homes();
        for h in &homes {
            ops::watch(d.hwnd, h);
        }
        ops::watch(d.hwnd, Path::new(BIN));
        let (tx, rx) = channel();
        let (t, bell) = (tx.clone(), d.bell());
        let studio = Studio::new(move |p| {
            let _ = t.send(Msg::Art(p));
            bell();
        });
        let mut saved: HashMap<String, Cell> = places()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let mut f = l.splitn(3, '\t');
                let c = (f.next()?.parse().ok()?, f.next()?.parse().ok()?);
                Some((f.next()?.to_string(), c))
            })
            .collect();
        let new = saved.is_empty();
        if new && !cfg!(debug_assertions) {
            // Na primeira vez, cada ícone fica onde a pessoa já tinha posto.
            saved = real::spots(&win::screens()).unwrap_or_default().into_iter().map(|(p, c)| (key(&p), c)).collect();
        }
        let spot = Rc::new(Spot { homes: homes.clone(), ..Default::default() });
        let _ = Land::open(d.hwnd, spot.clone(), d.bell());
        let screens = screens(d);
        win::floor(d.hwnd, bounds(&screens));
        let [hover, band, aim] = halos(d)?;
        let size = d.saved("tamanho").and_then(|s| s.parse().ok()).filter(|s| *s < 3).unwrap_or(1);
        let mut g = Ground { homes, things: vec![], saved, size, auto: d.saved("sozinho") == Some("1"), sel: HashSet::new(), lead: None, press: None, edit: None, hover, band, aim, pictures: HashMap::new(), studio, tx, rx, past: vec![], future: vec![], cut: HashSet::new(), spot, sheet: None, gone: None, selecting: false, origin: (0.0, 0.0), screens, zones: vec![], leave: false, peek: Default::default(), paper: None };
        let mut c = RECT::default();
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(d.hwnd, &mut c)? };
        (d.k, d.size) = (win::scale(d.hwnd), (c.right as f32 / win::scale(d.hwnd), c.bottom as f32 / win::scale(d.hwnd)));
        g.map(d);
        g.stage(d)?;
        g.load(d, true)?;
        g.show(d)?;
        g.remember();
        real::guard();
        real::icons(false);
        real::watch(d.hwnd);
        d.timer(CHECK, 3000);
        if new {
            d.say(tr!("Clique com o botão direito num espaço vazio para ver as opções"));
        }
        Ok(g)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("tamanho", self.size.to_string()), ("sozinho", (self.auto as u8).to_string())]
    }
    fn closing(&mut self, _d: &mut Desk<Self>) -> bool {
        if !self.leave && !win::leaving() && win::held(VK_MENU) {
            real::shut();
            return false;
        }
        self.remember();
        real::give_back();
        true
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            self.sheet = None;
            [self.hover, self.band, self.aim] = halos(d)?;
            self.stage(d)?;
            // O que está à vista foi refeito: as camadas também.
            for t in &mut self.things {
                t.layer = d.gfx.layer()?;
                d.back.Children()?.InsertAtTop(&t.layer.visual)?;
                t.dirty = true;
            }
        }
        self.screens = screens(d);
        self.map(d);
        self.arrange(d, None)?;
        self.show(d)
    }
    fn blank(&self) -> bool {
        self.edit.is_none()
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let Some((path, ..)) = &self.edit else { return };
        let Some(i) = self.find(path) else { return };
        let (icon, w, _) = self.dims();
        let (c, z) = (self.spot_of(self.things[i].cell), self.zone(self.things[i].cell));
        let wide = (w * z.f + 56.0).max(150.0);
        let x = (c.cx() - wide / 2.0).min(z.r.right() - wide - 4.0).max(z.r.x + 4.0);
        let r = rect(x, c.y + icon * z.f + 11.0, wide, 30.0);
        p.fill(r, 11.0, ui.pal.solid.alpha(0.94));
        if let Some((_, f, from)) = &mut self.edit {
            *from = ui.field(p, r, '\0', "", f, true, Act::Name);
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, _a: Act, (x, _): (f32, f32), end: bool) -> Result<()> {
        if let (Some((_, f, from)), false) = (&mut self.edit, end) {
            let n = d.gfx.shared.char_at(&f.string(), 13.0, 400, x - *from);
            match self.selecting {
                true => f.caret = n,
                false => f.mark(n, n),
            }
        }
        self.selecting = !end;
        d.paint();
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        let i = |icon, text, on, act| Row::Item(Item { icon, text, keys: "", on, red: false, act });
        let tick = |on: bool| if on { '\u{E73E}' } else { ' ' };
        let home = self.homes.first().cloned().unwrap_or_default();
        match a {
            Act::Open => self.open(d),
            Act::Where => {
                if let Some(t) = self.real().first().and_then(|p| files::target(p)) {
                    ops::reveal(&t);
                }
            }
            Act::Cut | Act::Copy => {
                let v = self.real();
                self.uncut();
                if !v.is_empty() && !ops::pretend() && ops::put(&v, a == Act::Cut).is_err() {
                    d.say(tr!("Não foi possível copiar"));
                } else if a == Act::Cut {
                    self.cut = v.into_iter().collect();
                    self.things.iter_mut().for_each(|t| t.dirty |= self.cut.contains(&t.e.path));
                }
            }
            Act::CopyPath => {
                let s: Vec<String> = self.real().iter().map(|p| p.display().to_string()).collect();
                d.say(if ops::put_text(d.hwnd, &s.join("\r\n")).is_ok() { tr!("Caminho copiado") } else { tr!("Não foi possível copiar") });
            }
            Act::Paste => {
                if let Some((v, cut)) = ops::held().filter(|_| !ops::pretend()) {
                    let turn = cut.then(ops::turn);
                    self.begin(d, if cut { Op::Move(v, home) } else { Op::Copy(v, home) }, turn);
                }
            }
            Act::Rename => self.rename(),
            Act::Recycle => {
                let v = self.real();
                if !v.is_empty() {
                    self.begin(d, Op::Recycle(v), None);
                }
            }
            Act::Send => {
                if let Some(x) = ops::sibling("Send") {
                    let _ = std::process::Command::new(x).args(self.real()).spawn();
                }
            }
            Act::Properties => {
                let v = self.picks();
                let v = if v.is_empty() { vec![home] } else { v };
                d.modal(move |h| ops::properties(h, &v), |_, _, _| Ok(()));
            }
            Act::More => self.more(d),
            Act::Empty => d.ask(tr!("Esvaziar a Lixeira?"), tr!("O que está nela é apagado de vez e não tem como voltar."), vec![Reply { text: tr!("Esvaziar"), tone: Tone::Red, act: Some(Act::EmptyYes) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }])?,
            Act::EmptyYes => {
                d.modal(real::empty_bin, |s, d, ok| {
                    if !ok {
                        d.say(tr!("O Windows não conseguiu esvaziar"));
                    }
                    s.load(d, false)
                });
            }
            Act::Undo => self.step_back(d, true),
            Act::Redo => self.step_back(d, false),
            Act::New => {
                let v = [i('\u{E76B}', tr!("Novo"), true, Act::Back), Row::Line, i('\u{E8F4}', tr!("Pasta"), true, Act::Folder), i('\u{E8A5}', tr!("Documento de texto"), true, Act::Text)];
                d.menu(self.origin, &v)?;
            }
            Act::View => {
                let v = [
                    i('\u{E76B}', tr!("Exibir"), true, Act::Back),
                    Row::Line,
                    i(tick(self.size == 2), tr!("Ícones grandes"), true, Act::Size(2)),
                    i(tick(self.size == 1), tr!("Ícones médios"), true, Act::Size(1)),
                    i(tick(self.size == 0), tr!("Ícones pequenos"), true, Act::Size(0)),
                    Row::Line,
                    i(tick(self.auto), tr!("Organizar sozinho"), true, Act::Auto),
                    i(tick(boot::on(Self::ABOUT.folder)), tr!("Abrir junto com o Windows"), true, Act::Boot),
                ];
                d.menu(self.origin, &v)?;
            }
            Act::Order => {
                let v = [i('\u{E76B}', tr!("Organizar por"), true, Act::Back), Row::Line, i(' ', tr!("Nome"), true, Act::Sort(0)), i(' ', tr!("Tipo"), true, Act::Sort(1)), i(' ', tr!("Tamanho"), true, Act::Sort(2)), i(' ', tr!("Data"), true, Act::Sort(3))];
                d.menu(self.origin, &v)?;
            }
            Act::Back => self.menu(d, self.origin)?,
            Act::Folder => {
                let r = ops::new_folder(&home);
                self.born(d, r)?;
            }
            Act::Text => {
                let p = ops::free(&home, tr!("Novo documento de texto"), ".txt");
                let r = std::fs::File::create_new(&p).map(|_| p);
                self.born(d, r)?;
            }
            Act::Size(n) => {
                self.size = n;
                self.things.iter_mut().for_each(|t| t.dirty = true);
                self.arrange(d, d.theme.motion.sink())?;
                d.store();
            }
            Act::Auto => {
                self.auto = !self.auto;
                self.arrange(d, d.theme.motion.sink())?;
                d.store();
            }
            Act::Boot => {
                let on = !boot::on(Self::ABOUT.folder);
                d.say(if !boot::set(Self::ABOUT.folder, on) {
                    tr!("O Windows não deixou mudar")
                } else if on {
                    tr!("Vai abrir junto com o Windows")
                } else {
                    tr!("Não abre mais junto com o Windows")
                });
            }
            Act::Sort(n) => self.sort(d, n)?,
            Act::Refresh => {
                self.pictures.clear();
                self.things.iter_mut().for_each(|t| t.dirty = true);
                self.load(d, false)?;
            }
            Act::With => ops::open_with(d.hwnd, &self.real()),
            Act::Edit => {
                let v = self.real();
                if let Some(n) = v.first().and_then(|p| stand::editor(p)) {
                    stand::run(n, &v);
                }
            }
            Act::Terminal => match ops::sibling("Terminal") {
                Some(x) => drop(std::process::Command::new(x).arg(home).spawn()),
                None => drop(std::process::Command::new("wt.exe").arg("-d").arg(home).spawn()),
            },
            Act::Screen => self.settings(tr!("Tela"), "ms-settings:display"),
            Act::Personal => self.settings(tr!("Aparência"), "ms-settings:personalization"),
            Act::Leave => {
                self.leave = true;
                d.quit();
            }
            Act::Name => {}
        }
        self.show(d)
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        // O espaço mostra o que está escolhido, e as setas passam de um para outro.
        let still = self.edit.is_none() && self.sheet.is_none();
        let seen = |s: &Self| s.lead.clone().filter(|p| still && s.sel.contains(p) && !p.to_string_lossy().starts_with("::"));
        if e == Ev::Char(' ') && still {
            let p = seen(self);
            self.peek.toggle(d.hwnd, p.as_deref());
            return Ok(());
        }
        if e == Ev::Key(VK_ESCAPE.0) && self.peek.on() {
            self.peek.hide(d.hwnd);
            return Ok(());
        }
        self.happen(d, e)?;
        let p = seen(self);
        self.peek.follow(d.hwnd, p.as_deref());
        self.show(d)
    }
}
/// A área livre de cada tela. Nos testes a janela faz de conta que é uma, ou as que pedirem, em
/// pixels dela: "0,0,900,700,1;900,100,500,600,1.25".
fn screens(d: &Desk<Ground>) -> Vec<(RECT, f32)> {
    if !cfg!(debug_assertions) {
        return win::screens();
    }
    let list = std::env::var("SMOOTH_DESK_TELAS").unwrap_or_default();
    let v: Vec<_> = list
        .split(';')
        .filter_map(|s| {
            let n: Vec<f32> = s.split(',').filter_map(|n| n.trim().parse().ok()).collect();
            let [x, y, w, h, k] = n[..] else { return None };
            Some((RECT { left: x as i32, top: y as i32, right: (x + w) as i32, bottom: (y + h) as i32 }, k))
        })
        .collect();
    if !v.is_empty() {
        return v;
    }
    let mut c = RECT::default();
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(d.hwnd, &mut c) };
    vec![(c, win::scale(d.hwnd))]
}
/// O retângulo que cobre todas.
fn bounds(v: &[(RECT, f32)]) -> RECT {
    let first = v.first().map_or(RECT::default(), |s| s.0);
    v.iter().fold(first, |a, (r, _)| RECT { left: a.left.min(r.left), top: a.top.min(r.top), right: a.right.max(r.right), bottom: a.bottom.max(r.bottom) })
}

impl Ground {
    /// O que fica atrás e na frente dos ícones.
    fn stage(&mut self, d: &Desk<Self>) -> Result<()> {
        let c = d.back.Children()?;
        if let (true, Some(p)) = (cfg!(debug_assertions), std::env::var_os("SMOOTH_DESK_FUNDO")) {
            if let Ok(i) = smooth_base::pic::Image::load(Path::new(&p)) {
                let (l, b) = (d.gfx.layer()?, i.bitmap());
                l.paint(d.size.0, d.size.1, d.k, |p| {
                    let a = p.area();
                    let k = (a.w / b.w as f32).max(a.h / b.h as f32);
                    p.image(&b, a.center(b.w as f32 * k, b.h as f32 * k), 0.0, 1.0);
                })?;
                c.InsertAtTop(&l.visual)?;
                self.paper = Some(l);
            }
        }
        c.InsertAtTop(&self.hover.visual)?;
        c.InsertAtTop(&self.aim.visual)?;
        d.front.Children()?.InsertAtTop(&self.band.visual)
    }
    fn happen(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let m = d.theme.motion;
        let at = d.mouse.unwrap_or_default();
        if self.sheet.is_some() {
            return self.sheet_event(d, e);
        }
        match e {
            Ev::Move(..) => match self.press.take() {
                Some(Press::Item { at: from, path, alone }) => {
                    if (at.0 - from.0).hypot(at.1 - from.1) < 5.0 {
                        self.press = Some(Press::Item { at: from, path, alone });
                        return Ok(());
                    }
                    self.hover.hide(m.content_in())?;
                    let kids = d.back.Children()?;
                    for t in self.things.iter().filter(|t| self.sel.contains(&t.e.path)) {
                        kids.Remove(&t.layer.visual)?;
                        kids.InsertAtTop(&t.layer.visual)?;
                    }
                    self.press = Some(Press::Carry { from });
                    self.carry(d, from, at)
                }
                Some(Press::Carry { from }) => {
                    let v = self.real();
                    if real::away(d.hwnd) && !v.is_empty() {
                        // Saiu por cima de outra janela: vira um arrastar comum do Windows.
                        self.aim.hide(m.content_in())?;
                        self.arrange(d, m.sink())?;
                        d.modal(move |h| ops::drag(h, &v), |_, _, _| Ok(()));
                        return Ok(());
                    }
                    self.press = Some(Press::Carry { from });
                    self.carry(d, from, at)
                }
                Some(Press::Band { from, kept }) => {
                    let b = rect(from.0.min(at.0), from.1.min(at.1), (at.0 - from.0).abs(), (at.1 - from.1).abs());
                    self.band.go(b.scale(d.k), None, Duration::ZERO)?;
                    let meets = |r: Rect| r.x < b.right() && b.x < r.right() && r.y < b.bottom() && b.y < r.bottom();
                    let v: Vec<PathBuf> = self.things.iter().filter(|t| meets(self.spot_of(t.cell).inset(14.0, 8.0)) != kept.contains(&t.e.path)).map(|t| t.e.path.clone()).collect();
                    self.choose(v);
                    self.press = Some(Press::Band { from, kept });
                    Ok(())
                }
                None => match self.at(at.0, at.1).filter(|_| !d.busy()) {
                    Some(i) => self.hover.go(self.spot_of(self.things[i].cell).inset(3.0, 2.0).scale(d.k), m.follow(), m.content_in()),
                    None => self.hover.hide(m.content_in()),
                },
            },
            Ev::Leave => self.hover.hide(m.content_in()),
            Ev::Down(..) | Ev::Double(..) => {
                self.named(d, true);
                d.place = Some(self.zones[self.screen(at)].r);
                let ctrl = win::held(VK_CONTROL) || win::held(VK_SHIFT);
                let Some(i) = self.at(at.0, at.1) else {
                    let kept = if ctrl { self.sel.clone() } else { HashSet::new() };
                    self.choose(kept.clone());
                    self.press = Some(Press::Band { from: at, kept });
                    return Ok(());
                };
                let path = self.things[i].e.path.clone();
                if matches!(e, Ev::Double(..)) && !ctrl {
                    self.choose([path]);
                    self.open(d);
                    return Ok(());
                }
                let was = self.sel.contains(&path);
                if ctrl {
                    let mut v = self.sel.clone();
                    if !v.remove(&path) {
                        v.insert(path.clone());
                    }
                    self.choose(v);
                } else if !was {
                    self.choose([path.clone()]);
                }
                if self.sel.contains(&path) {
                    self.lead = Some(path.clone());
                    self.press = Some(Press::Item { at, path, alone: was && !ctrl });
                }
                Ok(())
            }
            Ev::Up(..) => match self.press.take() {
                Some(Press::Item { path, alone: true, .. }) => {
                    self.choose([path]);
                    Ok(())
                }
                Some(Press::Carry { from }) => self.drop_at(d, from, at),
                Some(Press::Band { .. }) => self.band.hide(m.content_out()),
                _ => Ok(()),
            },
            Ev::Lost => match self.press.take() {
                Some(Press::Carry { .. }) => {
                    self.aim.hide(m.content_in())?;
                    self.arrange(d, m.sink())
                }
                Some(Press::Band { .. }) => self.band.hide(m.content_out()),
                _ => Ok(()),
            },
            Ev::Right(..) => {
                self.named(d, true);
                match self.at(at.0, at.1).map(|i| self.things[i].e.path.clone()) {
                    Some(p) if self.sel.contains(&p) => self.lead = Some(p),
                    Some(p) => self.choose([p]),
                    None => self.choose([]),
                }
                Ok(())
            }
            Ev::Menu(..) if self.press.is_none() => {
                self.hover.hide(m.content_in())?;
                self.menu(d, at)
            }
            Ev::Changed => {
                d.timer(READ, 140);
                Ok(())
            }
            Ev::Timer(READ) => {
                d.stop(READ);
                // Enquanto se arrasta, a leitura espera: os ícones estão na mão.
                if matches!(self.press, Some(Press::Carry { .. })) {
                    d.timer(READ, 300);
                    return Ok(());
                }
                self.load(d, false)
            }
            Ev::Timer(CHECK) => {
                real::icons(false);
                real::follow();
                self.gone = self.gone.take().filter(|g| g.1.elapsed().as_millis() < 600);
                self.fit(d)
            }
            Ev::Timer(real::LIFT) => {
                d.stop(real::LIFT);
                real::follow();
                Ok(())
            }
            Ev::Timer(AGAIN) => {
                d.stop(AGAIN);
                self.want();
                Ok(())
            }
            Ev::Display => self.fit(d),
            Ev::Active(false) => {
                self.named(d, true);
                d.unmenu()
            }
            Ev::Wake => {
                self.landed(d)?;
                while let Ok(x) = self.rx.try_recv() {
                    match x {
                        Msg::Done { op, back, turn, r } => self.done(d, op, back, turn, r)?,
                        Msg::Art(p) => {
                            let tries = self.pictures.get(&p.key).map_or(0, |a| a.tries) + 1;
                            let again = p.pending.then(|| Instant::now() + Duration::from_millis(400 * tries as u64));
                            if p.pending && tries < 6 {
                                d.timer(AGAIN, 420 * tries as u32);
                            }
                            for t in &mut self.things {
                                t.dirty |= matches!(&p.key, Key::Own(f, _) if *f == t.e.path) || art::job(&t.e, 0).is_some_and(|j| j.key == p.key);
                            }
                            let image = p.image.map(|(w, h, b)| Bitmap::new(w, h, b));
                            self.pictures.insert(p.key, Picture { image, thumb: p.thumb, tries, again });
                        }
                    }
                }
                Ok(())
            }
            Ev::Char(c) if self.edit.is_some() && !c.is_control() => {
                if let Some((_, f, _)) = &mut self.edit {
                    f.insert(&c.to_string());
                }
                d.paint();
                Ok(())
            }
            // Uma letra vai para o próximo que começa com ela.
            Ev::Char(c) if c.is_alphanumeric() && !win::held(VK_CONTROL) => {
                let from = self.lead.as_ref().and_then(|p| self.find(p)).map_or(0, |i| i + 1);
                let n = self.things.len();
                let c = files::plain(&c.to_string());
                if let Some(i) = (0..n).map(|i| (from + i) % n).find(|i| files::plain(title(&self.things[*i].e)).starts_with(&c)) {
                    let p = self.things[i].e.path.clone();
                    self.lead = Some(p.clone());
                    self.choose([p]);
                }
                Ok(())
            }
            Ev::Key(k) => self.key(d, VIRTUAL_KEY(k)),
            _ => Ok(()),
        }
    }
    /// A janela acompanha as telas: ligar, desligar, mudar de lugar, de tamanho ou de escala.
    fn fit(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if cfg!(debug_assertions) {
            return Ok(());
        }
        self.screens = screens(d);
        let (want, mut now) = (bounds(&self.screens), RECT::default());
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(d.hwnd, &mut now);
        }
        if now != want {
            win::floor(d.hwnd, want);
        }
        if self.map(d) {
            self.arrange(d, d.theme.motion.sink())?;
        }
        Ok(())
    }
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        if let Some((_, f, _)) = &mut self.edit {
            d.paint();
            match k {
                VK_RETURN => self.named(d, true),
                VK_ESCAPE => self.named(d, false),
                _ => {
                    let _: Did = f.key(k, ctrl, shift);
                }
            }
            return Ok(());
        }
        let a = match k {
            VK_ESCAPE => {
                if matches!(self.press.take(), Some(Press::Carry { .. })) {
                    self.aim.hide(Duration::ZERO)?;
                    return self.arrange(d, d.theme.motion.sink());
                }
                self.uncut();
                self.choose([]);
                return Ok(());
            }
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => {
                let way = [(VK_LEFT, (-1, 0)), (VK_RIGHT, (1, 0)), (VK_UP, (0, -1)), (VK_DOWN, (0, 1))].iter().find(|w| w.0 == k).map_or((0, 0), |w| w.1);
                // Pelo lugar na vista, para a seta passar de uma tela para a que está daquele lado.
                let (_, w, h) = self.dims();
                let cells: Vec<Cell> = self.things.iter().map(|t| self.spot_of(t.cell)).map(|r| ((r.cx() / w).round() as i32, (r.cy() / h).round() as i32)).collect();
                let now = self.lead.as_ref().filter(|p| self.sel.contains(*p)).and_then(|p| self.find(p));
                let to = match now {
                    Some(i) => grid::next(cells[i], &cells, way),
                    None => (0..cells.len()).min_by_key(|i| cells[*i]),
                };
                if let Some(p) = to.map(|i| self.things[i].e.path.clone()) {
                    let mut v = if shift { self.sel.clone() } else { HashSet::new() };
                    v.insert(p.clone());
                    self.lead = Some(p);
                    self.choose(v);
                }
                return Ok(());
            }
            VK_A if ctrl => {
                let v: Vec<PathBuf> = self.things.iter().map(|t| t.e.path.clone()).collect();
                self.choose(v);
                return Ok(());
            }
            VK_APPS => {
                let c = self.lead.as_ref().filter(|p| self.sel.contains(*p)).and_then(|p| self.find(p)).map_or(rect(60.0, 60.0, 0.0, 0.0), |i| self.spot_of(self.things[i].cell));
                return self.menu(d, (c.cx(), c.cy()));
            }
            VK_RETURN if win::held(VK_MENU) => Act::Properties,
            VK_RETURN if !self.sel.is_empty() => Act::Open,
            VK_F2 => Act::Rename,
            VK_F5 => Act::Refresh,
            VK_DELETE => Act::Recycle,
            VK_C if ctrl && shift => Act::CopyPath,
            VK_C if ctrl => Act::Copy,
            VK_X if ctrl => Act::Cut,
            VK_V if ctrl => Act::Paste,
            VK_Z if ctrl => Act::Undo,
            VK_Y if ctrl => Act::Redo,
            VK_N if ctrl && shift => Act::Folder,
            _ => return Ok(()),
        };
        self.act(d, a)
    }
    fn sheet_event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let m = d.theme.motion;
        let (x, y) = d.mouse.unwrap_or_default();
        let Some((s, ..)) = &mut self.sheet else { return Ok(()) };
        match e {
            Ev::Move(..) => {
                let i = s.find(x, y);
                s.over(i, &m)
            }
            Ev::Wheel(n, ..) => s.roll(-n as f32 / 120.0 * 96.0, m.sink()),
            Ev::Down(..) | Ev::Double(..) => match s.find(x, y) {
                Some(i) => self.choose_line(d, i),
                None if s.r.contains(x, y) => Ok(()),
                None => self.unsheet(d),
            },
            Ev::Right(..) if !s.r.contains(x, y) => {
                self.unsheet(d)?;
                self.happen(d, e)
            }
            Ev::Active(false) => self.unsheet(d),
            Ev::Key(k) => match VIRTUAL_KEY(k) {
                k @ (VK_UP | VK_DOWN) => s.step(k == VK_DOWN, &m),
                VK_RETURN | VK_RIGHT => match s.at {
                    Some(i) => self.choose_line(d, i),
                    None => Ok(()),
                },
                VK_LEFT => self.shallower(d),
                _ => self.unsheet(d),
            },
            Ev::Changed => {
                d.timer(READ, 140);
                Ok(())
            }
            Ev::Timer(READ) => {
                d.stop(READ);
                self.load(d, false)
            }
            _ => Ok(()),
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [a, pid] = &args[..] {
        if a == real::GUARD {
            return real::wait_and_give_back(pid.parse().unwrap_or(0));
        }
    }
    // Uma só; abrir de novo não faz nada.
    if !cfg!(debug_assertions) && unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(&windows::core::HSTRING::from(Ground::ABOUT.class), None) }.is_ok() {
        return;
    }
    shell::run::<Ground>();
}
