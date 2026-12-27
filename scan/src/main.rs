#![windows_subsystem = "windows"]
//! Smooth Scan: digitaliza papéis e fotos, arruma as páginas e salva em PDF ou em imagens.
mod bed;
mod deck;
mod frame;
mod out;
mod paper;
mod page;
mod raw;
mod read;
mod real;
mod work;

use bed::{Fault, Ink, Paper, Slot, Tray, Wish, PRETEND};
use deck::{Deck, Leaf};
use frame::Frame;
use page::{Edit, Src, LEAN, WHOLE};
use smooth_base::menu::{Item, Row};
use smooth_base::ops;
use smooth_base::pic::{Format, Image};
use smooth_base::pick;
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{lang, style, tr};
use smooth_compose::{Align, Bitmap, Painter, TextStyle};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows_numerics::Matrix3x2;
use work::{Ask, Job, Kind, Stop, Tell};

const TICK: usize = MINE;
/// Um aparelho entrou ou saiu; o Windows avisa várias vezes seguidas.
const AGAIN: usize = MINE + 1;
/// A coluna das escolhas do scanner.
const SIDE: f32 = 248.0;
const TOOLS: f32 = 44.0;
const STRIP: f32 = 112.0;
/// De uma miniatura à próxima.
const STEP: f32 = 80.0;
const PHOTOS: [(&str, &str); 1] = [("Imagens", "*.jpg;*.jpeg;*.png;*.bmp;*.tif;*.tiff;*.heic;*.heif;*.webp;*.avif")];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Beds,
    Bed(usize),
    Slots,
    Slot(Slot),
    Both,
    Ink(Ink),
    Dpis,
    Dpi(u32),
    Papers,
    Paper(Paper),
    Peek,
    Scan,
    Photos,
    Retry,
    Stop,
    SaveMenu,
    Save(Kind),
    SaveQuit,
    Quit,
    Undo,
    Redo,
    Turn(bool),
    Crop,
    Done,
    Cancel,
    Tune,
    Knob(usize),
    White,
    Plain,
    /// Um painel que segura o clique.
    Panel,
    Text,
    Copy,
    Drop,
    Page(usize),
    PageMenu,
    Shift(bool),
    Frame,
    Open,
    Reveal,
    Hide,
}
enum News {
    List(Vec<(String, String)>),
    Reader(bool),
    /// Um scanner entrou ou saiu.
    Moved,
    Set(u32, Tell),
    View(u64, Edit, Image),
    Photo(std::result::Result<Arc<Src>, String>),
    PhotosDone,
    Step(usize),
    Saved { how: std::result::Result<Option<Vec<PathBuf>>, String>, mark: u64, quit: bool },
    Text(std::result::Result<String, String>),
    Copied(std::result::Result<Image, String>),
}
#[derive(Clone, Copy, PartialEq)]
enum What {
    Peek,
    Scan,
    Photos,
    Save,
    Text,
    Copy,
}
struct Busy {
    what: What,
    done: usize,
    total: usize,
    stop: Stop,
    since: Instant,
}
enum Gear {
    /// Ainda procurando ou ligando.
    Waking,
    Ready(Vec<Tray>),
    Bad(Fault),
    None,
}
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Look,
    Crop(Frame),
    /// Qual ajuste o teclado muda.
    Tune(usize),
}
struct Peek {
    pic: Rc<Bitmap>,
    from: Slot,
    mark: Option<Frame>,
}
/// O que está sendo arrastado.
enum Grab {
    Page { i: usize, from: (f32, f32), moved: bool },
    Frame { was: Option<Frame>, grip: u8, from: (f32, f32) },
}
struct Scan {
    beds: Vec<(String, String)>,
    bed: String,
    gear: Gear,
    ask: Option<Sender<Ask>>,
    /// Qual abertura do scanner vale; os avisos das outras são velhos.
    turn: u32,
    wish: Wish,
    deck: Deck,
    peek: Option<Peek>,
    mode: Mode,
    grab: Option<Grab>,
    roll: f32,
    /// Onde está o que se arrasta; o desenho não vê o ponteiro.
    mouse: Option<(f32, f32)>,
    thumbs: HashMap<u64, (Edit, Rc<Bitmap>)>,
    view: Option<(u64, Edit, Rc<Bitmap>)>,
    lab: Sender<Job>,
    asked: Option<(u64, Edit)>,
    busy: Option<Busy>,
    reader: bool,
    saved: Vec<PathBuf>,
    stem: String,
    bad: Vec<String>,
    leaving: bool,
    jobs: Vec<JoinHandle<()>>,
    _watch: Option<real::Watch>,
    tx: Sender<News>,
    rx: Receiver<News>,
}

/// Um texto que o menu guarda até o programa fechar; são poucos.
fn forever(s: String) -> &'static str {
    s.leak()
}
fn item(icon: char, text: &'static str, keys: &'static str, act: Act) -> Row<Act> {
    Row::Item(Item { icon, text, keys, on: true, red: false, act })
}
fn tick(on: bool) -> char {
    if on { '\u{E73E}' } else { ' ' }
}
fn dots(n: u32) -> String {
    tr!("{} ppp", n)
}
fn cm(v: f32) -> String {
    format!("{v:.1}").replace('.', lang::comma())
}
fn plural(n: usize) -> String {
    if n == 1 { tr!("1 página").into() } else { tr!("{} páginas", n) }
}
fn wrap(size: f32, c: Color, a: Align) -> TextStyle {
    TextStyle { wrap: true, ..style(size, 400, c, a) }
}

// ---- lugares -------------------------------------------------------------------------------

struct Place {
    side: Option<Rect>,
    tools: Rect,
    view: Rect,
    strip: Option<Rect>,
}
fn place((w, h): (f32, f32), side: bool, tools: bool, strip: bool) -> Place {
    let mut a = rect(PAD, BAR, w - PAD * 2.0, h - BAR - PAD);
    let side = side.then(|| a.cut_left(SIDE));
    if side.is_some() {
        a.cut_left(PAD);
    }
    let strip = strip.then(|| a.cut_bottom(STRIP));
    if strip.is_some() {
        a.cut_bottom(PAD);
    }
    let tools = a.cut_top(if tools { TOOLS } else { 0.0 });
    Place { side, tools, view: a, strip }
}
/// A imagem inteira no meio do espaço.
fn fit(a: Rect, (w, h): (u32, u32)) -> Rect {
    let a = a.inset(10.0, 10.0);
    let z = (a.w / w.max(1) as f32).min(a.h / h.max(1) as f32);
    let r = a.center((w as f32 * z).round(), (h as f32 * z).round());
    rect(r.x.round(), r.y.round(), r.w, r.h)
}
/// Os ajustes ficam na coluna do scanner, para não tapar a página.
fn knob(side: Rect, i: usize) -> Rect {
    rect(side.x + 22.0, side.y + 68.0 + i as f32 * 52.0, side.w - 44.0, 24.0)
}
/// Em que lugar da fileira cai um ponto.
fn spot(strip: Rect, roll: f32, x: f32, n: usize) -> usize {
    (((x - strip.x - 8.0 + roll) / STEP).max(0.0) as usize).min(n.saturating_sub(1))
}
fn most_roll(strip: Rect, n: usize) -> f32 {
    (n as f32 * STEP + 16.0 - strip.w).max(0.0)
}

impl Scan {
    fn trays(&self) -> &[Tray] {
        match &self.gear {
            Gear::Ready(t) => t,
            _ => &[],
        }
    }
    fn tray(&self) -> Option<&Tray> {
        self.trays().iter().find(|t| t.from == self.wish.from)
    }
    fn place(&self, size: (f32, f32)) -> Place {
        let some = !self.deck.all().is_empty();
        // Sem scanner e sem páginas, o convite ocupa a janela toda.
        place(size, some || !matches!(self.gear, Gear::None), some || self.peek.is_some(), some)
    }
    /// A imagem à vista e onde ela está: a prévia ou a página.
    fn stage(&self, size: (f32, f32)) -> Option<Rect> {
        let v = self.place(size).view;
        if let Some(p) = &self.peek {
            return Some(fit(v, (p.pic.w, p.pic.h)));
        }
        let l = self.deck.here()?;
        Some(fit(v, self.shown(l).size((l.src.w, l.src.h))))
    }
    /// Como a página aparece: no corte, inteira.
    fn shown(&self, l: &Leaf) -> Edit {
        if matches!(self.mode, Mode::Crop(_)) { Edit { crop: WHOLE, ..l.edit } } else { l.edit }
    }

    // ---- o scanner -------------------------------------------------------------------------

    fn look(&mut self, d: &Desk<Self>) {
        let (tx, bell) = (self.tx.clone(), d.bell());
        work::run(move || {
            let _ = tx.send(News::List(bed::list()));
            bell();
        });
    }
    fn listed(&mut self, d: &mut Desk<Self>, v: Vec<(String, String)>) {
        self.beds = v;
        let on = self.busy.as_ref().is_some_and(|b| matches!(b.what, What::Scan | What::Peek));
        if self.beds.is_empty() {
            if !on {
                (self.ask, self.gear, self.peek) = (None, Gear::None, None);
                self.turn += 1;
            }
        } else if !self.beds.iter().any(|b| b.0 == self.bed) {
            if !on {
                self.bed = self.beds[0].0.clone();
                self.open(d);
            }
        } else if self.ask.is_none() || matches!(self.gear, Gear::Bad(_)) {
            self.open(d);
        }
    }
    fn open(&mut self, d: &Desk<Self>) {
        self.turn += 1;
        (self.gear, self.peek) = (Gear::Waking, None);
        let (turn, tx, bell) = (self.turn, self.tx.clone(), d.bell());
        let (ask, h) = work::scanner(self.bed.clone(), move |t| {
            let _ = tx.send(News::Set(turn, t));
            bell();
        });
        self.ask = Some(ask);
        self.jobs.push(h);
    }
    fn begin(&mut self, d: &Desk<Self>, what: What, total: usize) -> Stop {
        let stop = Stop::default();
        self.busy = Some(Busy { what, done: 0, total, stop: stop.clone(), since: Instant::now() });
        self.saved.clear();
        d.timer(TICK, 40);
        stop
    }
    fn rest(&mut self, d: &mut Desk<Self>) {
        self.busy = None;
        d.stop(TICK);
        d.paint();
    }
    fn idle(&self, d: &mut Desk<Self>) -> bool {
        if self.busy.is_some() {
            d.say(tr!("Espere terminar, ou cancele"));
        }
        self.busy.is_none()
    }
    fn told(&mut self, d: &mut Desk<Self>, t: Tell) -> Result<()> {
        match t {
            Tell::Ready(v) => {
                if let Some(t) = v.iter().find(|t| t.from == self.wish.from).or(v.first()) {
                    self.wish = self.wish.suit(t);
                }
                self.gear = Gear::Ready(v);
            }
            Tell::Shut(f) => (self.gear, self.ask) = (Gear::Bad(f), None),
            Tell::Peeked(i) => {
                self.mode = Mode::Look;
                self.peek = Some(Peek { pic: i.bitmap(), from: self.wish.from, mark: None });
            }
            Tell::Page(s) => self.arrive(d, s),
            Tell::Done(r) => {
                let n = self.busy.as_ref().map_or(0, |b| b.done);
                self.rest(d);
                match r {
                    Ok(()) if n > 1 => d.say(tr!("{} páginas digitalizadas", n)),
                    Ok(()) => {}
                    Err(Fault::Stopped) => d.say(Fault::Stopped.words().0),
                    Err(f) => {
                        if f == Fault::Off {
                            self.look(d);
                        }
                        let (a, mut b) = f.words();
                        if n > 0 {
                            b += "\n\n";
                            b += &if n == 1 { tr!("A página que já passou está guardada aqui.").to_string() } else { tr!("As {} páginas que já passaram estão guardadas aqui.", n) };
                        }
                        d.ask(a, b, vec![Reply { text: tr!("Tentar de novo"), tone: Tone::Accent, act: Some(Act::Scan) }, Reply { text: tr!("Fechar"), tone: Tone::Plain, act: None }])?;
                    }
                }
            }
        }
        Ok(())
    }

    // ---- as páginas ------------------------------------------------------------------------

    /// Chegou uma página. Ela aparece, a não ser que a pessoa já esteja mexendo em outra.
    fn arrive(&mut self, d: &Desk<Self>, s: Arc<Src>) {
        let first = self.busy.as_mut().is_none_or(|b| { b.done += 1; b.done == 1 });
        let follow = self.mode == Mode::Look && (first || self.deck.at() + 1 >= self.deck.all().len());
        self.deck.add(s, follow);
        self.peek = None;
        self.saved.clear();
        if follow {
            self.reach(d);
        }
    }

    /// Pede o desenho da página à vista, se mudou.
    fn refresh(&mut self) {
        let Some(l) = self.deck.here() else {
            (self.view, self.asked) = (None, None);
            return;
        };
        let want = (l.id, self.shown(l));
        if self.asked != Some(want) {
            self.asked = Some(want);
            let _ = self.lab.send(Job { id: l.id, src: l.src.clone(), edit: want.1 });
        }
    }
    /// Rola a fileira até a página à vista.
    fn reach(&mut self, d: &Desk<Self>) {
        if let Some(s) = self.place(d.size).strip {
            let x = self.deck.at() as f32 * STEP;
            self.roll = self.roll.clamp((x + STEP + 16.0 - s.w).max(0.0), x.max(0.0)).min(most_roll(s, self.deck.all().len()));
        }
    }
    fn thumb(&mut self, l: &Leaf) -> Rc<Bitmap> {
        if let Some((_, b)) = self.thumbs.get(&l.id).filter(|t| t.0 == l.edit) {
            return b.clone();
        }
        let b = page::develop(l.src.small.clone(), &l.edit).bitmap();
        self.thumbs.insert(l.id, (l.edit, b.clone()));
        b
    }
    fn go(&mut self, d: &Desk<Self>, i: usize) {
        self.deck.go(i);
        self.peek = None;
        if matches!(self.mode, Mode::Crop(_)) {
            self.mode = Mode::Look;
        }
        self.reach(d);
    }
    fn change(&mut self, hold: bool, f: impl FnOnce(&mut Edit)) {
        self.deck.edit(hold, f);
        self.saved.clear();
    }
    fn knob(&mut self, i: usize, v: f32, hold: bool) {
        let v = v.clamp(0.0, 1.0) * 2.0 - 1.0;
        // Perto do meio, volta ao meio.
        let v = if v.abs() < 0.03 && hold { 0.0 } else { v };
        self.change(hold, |e| match i {
            0 => e.light = v,
            1 => e.hard = v,
            _ => e.tilt = (v * LEAN * 10.0).round() / 10.0,
        });
    }
    fn import(&mut self, d: &mut Desk<Self>, v: Vec<PathBuf>) {
        if v.is_empty() || !self.idle(d) {
            return;
        }
        let stop = self.begin(d, What::Photos, v.len());
        let (tx, bell) = (self.tx.clone(), d.bell());
        self.jobs.push(work::run(move || {
            for p in v {
                if stop.load(Relaxed) {
                    break;
                }
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let _ = tx.send(News::Photo(work::photo(&p).map_err(|_| name)));
                bell();
            }
            let _ = tx.send(News::PhotosDone);
            bell();
        }));
    }

    // ---- salvar ----------------------------------------------------------------------------

    fn save(&mut self, d: &mut Desk<Self>, kind: Kind, quit: bool) {
        if self.deck.all().is_empty() || !self.idle(d) {
            return;
        }
        let (stem, ext) = (self.stem.clone(), kind.ext());
        if PRETEND {
            let dir = shell::folder(Self::ABOUT.folder).unwrap_or_default().join("salvos");
            let _ = std::fs::create_dir_all(&dir);
            let to = ops::free(&dir, &stem, &format!(".{ext}"));
            return self.write(d, kind, to, false, quit);
        }
        let types = match kind {
            Kind::Pdf | Kind::Text => ("PDF", "*.pdf"),
            Kind::Jpg => ("JPG", "*.jpg"),
            Kind::Png => ("PNG", "*.png"),
        };
        d.modal(move |h| pick::save(h, &[types], ext, &format!("{stem}.{ext}")), move |app, d, p| {
            let Some(mut p) = p else { return Ok(()) };
            // Trocar um que existe só se a janela perguntou por esse nome.
            let mut over = ops::exists(&p);
            if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
                p.as_mut_os_string().push(format!(".{ext}"));
                over = false;
            }
            app.write(d, kind, p, over, quit);
            Ok(())
        });
    }
    fn write(&mut self, d: &mut Desk<Self>, kind: Kind, to: PathBuf, over: bool, quit: bool) {
        if !self.idle(d) {
            return;
        }
        let all: Vec<work::Sheet> = self.deck.all().iter().map(|l| (l.src.clone(), l.edit)).collect();
        let (mark, stop) = (self.deck.mark(), self.begin(d, What::Save, all.len()));
        let (tx, bell) = (self.tx.clone(), d.bell());
        self.jobs.push(work::run(move || {
            let how = work::save(&all, kind, &to, over, &stop, |n| {
                let _ = tx.send(News::Step(n));
                bell();
            });
            let _ = tx.send(News::Saved { how, mark, quit });
            bell();
        }));
    }
    /// Um trabalho com a página à vista.
    fn with_page<T: Send + 'static>(&mut self, d: &mut Desk<Self>, what: What, f: fn(&work::Sheet) -> T, news: fn(T) -> News) {
        let Some(s) = self.deck.here().map(|l| (l.src.clone(), l.edit)) else { return };
        if !self.idle(d) {
            return;
        }
        self.begin(d, what, 0);
        let (tx, bell) = (self.tx.clone(), d.bell());
        self.jobs.push(work::run(move || {
            let _ = tx.send(news(f(&s)));
            bell();
        }));
    }
    fn pull(&mut self, d: &mut Desk<Self>) -> Result<()> {
        while let Ok(n) = self.rx.try_recv() {
            match n {
                News::List(v) => self.listed(d, v),
                News::Reader(on) => self.reader = on,
                News::Moved => d.timer(AGAIN, 700),
                News::Set(turn, t) if turn == self.turn => self.told(d, t)?,
                News::Set(_, Tell::Page(s)) => self.arrive(d, s),
                News::Set(_, Tell::Done(_)) => self.rest(d),
                News::Set(..) => {}
                News::View(id, e, i) => {
                    if self.deck.here().is_some_and(|l| l.id == id) {
                        self.view = Some((id, e, i.bitmap()));
                    }
                }
                News::Photo(r) => {
                    match r {
                        Ok(s) => self.arrive(d, s),
                        Err(name) => {
                            self.bad.push(name);
                            if let Some(b) = &mut self.busy {
                                b.done += 1;
                            }
                        }
                    }
                }
                News::PhotosDone => {
                    self.rest(d);
                    match &std::mem::take(&mut self.bad)[..] {
                        [] => {}
                        [one] => d.say(tr!("Não consegui abrir \"{}\"", one)),
                        v => d.say(tr!("Não consegui abrir {} arquivos", v.len())),
                    }
                }
                News::Step(n) => {
                    if let Some(b) = &mut self.busy {
                        b.done = n;
                    }
                }
                News::Saved { how, mark, quit } => {
                    self.rest(d);
                    match how {
                        Ok(Some(v)) => {
                            self.deck.keep(mark);
                            self.saved = v;
                            if quit && !self.deck.dirty() {
                                d.quit();
                            }
                        }
                        Ok(None) => d.say(tr!("Nada foi salvo")),
                        Err(e) => d.ask(tr!("Não deu para salvar"), e, vec![Reply { text: tr!("Entendi"), tone: Tone::Accent, act: None }])?,
                    }
                }
                News::Text(r) => {
                    self.rest(d);
                    match r {
                        Ok(s) if s.is_empty() => d.say(tr!("Não achei texto nesta página")),
                        Ok(s) => d.say(if ops::put_text(d.hwnd, &s).is_ok() { tr!("Texto copiado") } else { tr!("Outro programa está usando a área de transferência") }),
                        Err(e) => d.say(e),
                    }
                }
                News::Copied(r) => {
                    self.rest(d);
                    match r {
                        Ok(i) => d.say(if i.copy(d.hwnd).is_ok() { tr!("Página copiada") } else { tr!("Outro programa está usando a área de transferência") }),
                        Err(e) => d.say(e),
                    }
                }
            }
            d.paint();
        }
        self.jobs.retain(|j| !j.is_finished());
        Ok(())
    }
    /// Para tudo e espera um pouco, para o scanner soltar o papel e nenhum arquivo ficar pela metade.
    fn halt(&mut self) {
        if let Some(b) = &self.busy {
            b.stop.store(true, Relaxed);
        }
        self.ask = None;
        let end = Instant::now() + Duration::from_secs(if self.busy.as_ref().is_some_and(|b| matches!(b.what, What::Scan | What::Peek | What::Save)) { 8 } else { 1 });
        while self.jobs.iter().any(|j| !j.is_finished()) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn title(&self, d: &mut Desk<Self>) {
        let name = self.beds.iter().find(|b| b.0 == self.bed).map(|b| b.1.as_str());
        let n = self.deck.all().len();
        d.sub = match (&self.gear, name) {
            _ if n > 0 => if self.deck.dirty() { format!("{}  ·  {}", plural(n), tr!("sem salvar")) } else { plural(n) },
            (Gear::Waking, None) => tr!("Procurando scanners…").into(),
            (Gear::None, _) | (_, None) => String::new(),
            (_, Some(s)) => s.into(),
        };
        d.free = if n > 0 { 196.0 } else { 20.0 };
    }
}

// ---- desenhar ------------------------------------------------------------------------------

/// Uma escolha que abre um menu, com o nome dela em cima.
fn select(p: &Painter, ui: &mut Ui<Act>, r: Rect, label: &str, value: &str, a: Act) {
    let pal = ui.pal;
    p.text(label, rect(r.x + 2.0, r.y, r.w - 4.0, 16.0), style(11.5, 500, pal.dim, Align::Left));
    let b = rect(r.x, r.y + 18.0, r.w, 34.0);
    p.fill(b, 11.0, pal.well);
    p.stroke(b, 11.0, 1.0, pal.line);
    p.text(value, rect(b.x + 12.0, b.y, b.w - 38.0, b.h), style(13.0, 500, pal.text, Align::Left));
    p.icon('\u{E70D}', rect(b.right() - 30.0, b.y, 24.0, b.h), 10.0, pal.dim);
    ui.hit(b, a);
}
/// O mesmo sinal visto no espelho.
fn mirrored(p: &Painter, r: Rect, draw: impl FnOnce(&Painter)) {
    unsafe {
        let mut m = Matrix3x2::default();
        p.dc().GetTransform(&mut m);
        p.dc().SetTransform(&Matrix3x2 { M11: -m.M11, M31: m.M31 + 2.0 * r.cx() * m.M11, ..m });
        draw(p);
        p.dc().SetTransform(&m);
    }
}
/// Escurece em volta da moldura e desenha os lados e os cantos dela.
fn draw_frame(p: &Painter, ui: &Ui<Act>, img: Rect, f: Frame) {
    let (r, dark) = (frame::over(f, img), Color::BLACK.alpha(0.5));
    p.fill(rect(img.x, img.y, img.w, r.y - img.y), 0.0, dark);
    p.fill(rect(img.x, r.bottom(), img.w, img.bottom() - r.bottom()), 0.0, dark);
    p.fill(rect(img.x, r.y, r.x - img.x, r.h), 0.0, dark);
    p.fill(rect(r.right(), r.y, img.right() - r.right(), r.h), 0.0, dark);
    p.stroke(r.inset(-1.0, -1.0), 0.0, 2.0, ui.pal.accent);
    for (x, y) in [(r.x, r.y), (r.cx(), r.y), (r.right(), r.y), (r.right(), r.cy()), (r.right(), r.bottom()), (r.cx(), r.bottom()), (r.x, r.bottom()), (r.x, r.cy())] {
        p.circle(x, y, 6.5, Color::WHITE);
        p.circle(x, y, 4.5, ui.pal.accent);
    }
}
impl Scan {
    fn draw_side(&self, p: &Painter, ui: &mut Ui<Act>, r: Rect) {
        let pal = ui.pal;
        ui.card(p, r);
        let c = r.inset(14.0, 14.0);
        let foot = rect(c.x, c.bottom() - 34.0, c.w, 34.0);
        let photo = |p: &Painter, ui: &mut Ui<Act>, tone| ui.button(p, foot, tr!("Usar uma foto"), tone, Act::Photos);
        let trays = match &self.gear {
            Gear::Ready(t) => t,
            other => {
                let (a, b) = match other {
                    Gear::Bad(f) => f.words(),
                    Gear::None => (tr!("Nenhum scanner encontrado"), tr!("Ligue o scanner e ele aparece aqui sozinho.").into()),
                    _ => (tr!("Ligando o scanner…"), String::new()),
                };
                let mut y = c.y + 4.0;
                if self.beds.len() > 1 {
                    let name = self.beds.iter().find(|b| b.0 == self.bed).map_or("", |b| &b.1);
                    select(p, ui, rect(c.x, c.y, c.w, 52.0), tr!("Scanner"), name, Act::Beds);
                    y += 66.0;
                }
                p.text(a, rect(c.x, y, c.w, 22.0), style(13.5, 600, pal.text, Align::Left));
                p.text(&b, rect(c.x, y + 26.0, c.w, 110.0), wrap(12.5, pal.dim, Align::Left));
                if matches!(other, Gear::Bad(_)) {
                    ui.button(p, foot.offset(0.0, -42.0), tr!("Tentar de novo"), Tone::Accent, Act::Retry);
                }
                photo(p, ui, Tone::Plain);
                return;
            }
        };
        let mut y = c.y;
        let name = self.beds.iter().find(|b| b.0 == self.bed).map_or("", |b| &b.1);
        if self.beds.len() > 1 {
            select(p, ui, rect(c.x, y, c.w, 52.0), tr!("Scanner"), name, Act::Beds);
            y += 60.0;
        }
        let Some(t) = trays.iter().find(|t| t.from == self.wish.from) else { return };
        // Na janela mais baixa os espaços encolhem para tudo caber.
        let two = t.both;
        if trays.len() > 1 {
            let w = if two { c.w - 84.0 } else { c.w };
            select(p, ui, rect(c.x, y, w, 52.0), tr!("Origem"), t.from.short(), Act::Slots);
            if two {
                let b = rect(c.right() - 76.0, y + 18.0, 76.0, 34.0);
                p.text(tr!("Dois lados"), rect(b.x, y, b.w, 16.0), style(11.5, 500, pal.dim, Align::Left));
                ui.switch(p, b.x + 2.0, b.y + 5.0, self.wish.both, Act::Both);
            }
            y += 60.0;
        }
        if t.inks.len() > 1 {
            let all: Vec<(&str, Act)> = t.inks.iter().map(|i| (match i { Ink::Color => tr!("Cor"), Ink::Gray => tr!("Cinza"), Ink::Mono => tr!("P&B") }, Act::Ink(*i))).collect();
            ui.choice(p, rect(c.x, y, c.w, 36.0), &all, t.inks.iter().position(|i| *i == self.wish.ink).unwrap_or(0));
            y += 44.0;
        }
        if !t.dpis.is_empty() {
            let w = (c.w - 8.0) / 2.0;
            select(p, ui, rect(c.x, y, w, 52.0), tr!("Resolução"), &dots(self.wish.dpi), Act::Dpis);
            select(p, ui, rect(c.x + w + 8.0, y, w, 52.0), tr!("Tamanho"), self.paper(t, self.wish.paper), Act::Papers);
        } else {
            p.text(tr!("Cor, resolução e tamanho ficam por conta do aparelho."), rect(c.x, y, c.w, 54.0), wrap(12.5, pal.dim, Align::Left));
        }
        let go = foot.offset(0.0, -84.0);
        if t.peek {
            let h = (c.w - 8.0) / 2.0;
            ui.button(p, rect(c.x, foot.y - 42.0, h, 34.0), tr!("Prévia"), Tone::Plain, Act::Peek);
            ui.button(p, rect(c.x + h + 8.0, foot.y - 42.0, h, 34.0), tr!("Uma foto"), Tone::Plain, Act::Photos);
            ui.button(p, rect(foot.x, foot.y - 2.0, foot.w, 36.0), if self.peek.as_ref().is_some_and(|p| p.mark.is_some()) { tr!("Digitalizar a parte marcada") } else { tr!("Digitalizar") }, Tone::Accent, Act::Scan);
        } else {
            ui.button(p, rect(foot.x, go.y + 40.0, foot.w, 36.0), tr!("Usar uma foto"), Tone::Plain, Act::Photos);
            ui.button(p, rect(foot.x, foot.y - 2.0, foot.w, 36.0), tr!("Digitalizar"), Tone::Accent, Act::Scan);
        }
    }
    fn paper(&self, t: &Tray, p: Paper) -> &'static str {
        if p == Paper::Auto && !t.auto { tr!("Área toda") } else { p.name() }
    }
    /// Quando não há o que mostrar no meio.
    fn draw_empty(&self, p: &Painter, ui: &mut Ui<Act>, v: Rect) {
        let pal = ui.pal;
        let (icon, a, b, act) = match &self.gear {
            Gear::None => ('\u{E8FE}', tr!("Nenhum scanner encontrado"), tr!("Ligue o scanner ou a multifuncional e confira o cabo ou o Wi-Fi. O aparelho aparece aqui sozinho.\n\nEnquanto isso, dá para usar uma foto do papel: ela passa pelos mesmos ajustes e vira PDF do mesmo jeito."), true),
            Gear::Waking => ('\u{E8FE}', if self.beds.is_empty() { tr!("Procurando scanners…") } else { tr!("Ligando o scanner…") }, "", false),
            Gear::Bad(_) => ('\u{E8FE}', tr!("Nada digitalizado ainda"), tr!("Você também pode usar uma foto do papel."), false),
            Gear::Ready(_) if self.wish.from == Slot::Glass => ('\u{E8FE}', tr!("Coloque o papel no vidro"), tr!("Com o lado escrito para baixo. Depois clique em Digitalizar. Cada página entra na fila, e no fim todas viram um PDF só."), false),
            Gear::Ready(_) => ('\u{E8FE}', tr!("Coloque as folhas no alimentador"), tr!("Depois clique em Digitalizar. As folhas passam uma atrás da outra, e no fim todas viram um PDF só."), false),
        };
        let w = (v.w - 40.0).min(430.0);
        let tall = if b.is_empty() { 0.0 } else { p.height(b, 13.5, 400, w) };
        let r = v.center(w, 108.0 + tall + if act { 60.0 } else { 0.0 });
        p.circle(r.cx(), r.y + 30.0, 30.0, pal.accent.alpha(0.16));
        p.icon(icon, rect(r.x, r.y, r.w, 60.0), 24.0, pal.accent);
        p.text(a, rect(r.x, r.y + 72.0, r.w, 28.0), style(18.0, 650, pal.text, Align::Center));
        p.text(b, rect(r.x, r.y + 106.0, r.w, tall + 2.0), wrap(13.5, pal.dim, Align::Center));
        if act {
            ui.button(p, rect(r.cx() - 80.0, r.y + 124.0 + tall, 160.0, 40.0), tr!("Usar uma foto"), Tone::Accent, Act::Photos);
        }
    }
    fn draw_tools(&self, p: &Painter, ui: &mut Ui<Act>, r: Rect) {
        let pal = ui.pal;
        let small = |p: &Painter, s: &str, w: f32| p.text(s, rect(r.x + 6.0, r.y + 4.0, w - 6.0, 34.0), style(12.5, 500, pal.dim, Align::Left));
        if let Some(k) = &self.peek {
            let most = self.trays().iter().find(|t| t.from == k.from).map_or((0.0, 0.0), |t| t.most);
            let s = match k.mark {
                Some(f) => tr!("{} × {} cm", cm((f[2] - f[0]) * most.0 * 2.54), cm((f[3] - f[1]) * most.1 * 2.54)),
                None => tr!("Marque a parte que quer, ou digitalize tudo").into(),
            };
            let w = p.measure(tr!("Fechar a prévia"), 13.0, 600) + 28.0;
            small(p, &s, r.w - w - 8.0);
            return ui.button(p, rect(r.right() - w, r.y + 4.0, w, 34.0), tr!("Fechar a prévia"), Tone::Plain, Act::Cancel);
        }
        let Some(l) = self.deck.here() else { return };
        if matches!(self.mode, Mode::Crop(_)) {
            let mut x = r.right();
            for (s, tone, a) in [(tr!("Cortar"), Tone::Accent, Act::Done), (tr!("Cancelar"), Tone::Plain, Act::Cancel)] {
                let w = p.measure(s, 13.0, 600) + 28.0;
                x -= w;
                ui.button(p, rect(x, r.y + 4.0, w, 34.0), s, tone, a);
                x -= 8.0;
            }
            return small(p, tr!("Arraste os cantos"), x - r.x);
        }
        let mut x = r.right() - 34.0;
        let tuned = matches!(self.mode, Mode::Tune(_));
        let red = '\u{E74D}';
        for (g, on, tip, a) in [
            (red, false, tr!("Apagar a página (Del)"), Act::Drop),
            ('\u{E8C8}', false, tr!("Copiar a página como imagem (Ctrl+C)"), Act::Copy),
            ('\u{E8D2}', false, tr!("Copiar o texto da página (Ctrl+T)"), Act::Text),
            ('\u{E9E9}', tuned, tr!("Brilho, contraste e endireitar (A)"), Act::Tune),
            ('\u{E706}', l.edit.white, tr!("Papel branco (B)"), Act::White),
            ('\u{E7A8}', l.edit.crop != WHOLE, tr!("Cortar (C)"), Act::Crop),
            ('\u{E7AD}', false, tr!("Girar para a direita (R)"), Act::Turn(true)),
        ] {
            ui.icon(p, rect(x, r.y + 4.0, 34.0, 34.0), g, on, tip, a);
            x -= 36.0;
        }
        let b = rect(x, r.y + 4.0, 34.0, 34.0);
        mirrored(p, b, |p| p.icon('\u{E7AD}', b, 14.0, pal.text));
        ui.push_tip(b, Act::Turn(false), tr!("Girar para a esquerda (E)"));
        let (w, h) = page::points(l.edit.size((l.src.w, l.src.h)), l.src.dpi);
        let k = 2.54 / 72.0;
        let s = tr!("{} de {}", self.deck.at() + 1, self.deck.all().len());
        let all = format!("{s}  ·  {}", tr!("{} × {} cm", cm(w * k), cm(h * k)));
        let room = x - r.x - 4.0;
        small(p, if p.measure(&all, 12.5, 500) < room - 8.0 { &all } else { &s }, room);
    }
    fn draw_stage(&mut self, p: &mut Painter, ui: &mut Ui<Act>, v: Rect) {
        let pal = ui.pal;
        let Some(img) = self.stage(ui.size) else { return self.draw_empty(p, ui, v) };
        p.fill(img.inset(-1.0, -1.0), 3.0, Color::BLACK.alpha(if pal.dark { 0.5 } else { 0.18 }));
        if let Some(k) = &self.peek {
            p.image(&k.pic, img, 2.0, 1.0);
            if let Some(f) = k.mark {
                draw_frame(p, ui, img, f);
            }
            return ui.drag(img.inset(-12.0, -12.0), Act::Frame);
        }
        let Some(l) = self.deck.here().cloned() else { return };
        let ready = self.view.as_ref().filter(|s| s.0 == l.id && (s.1.crop, s.1.turn) == { let e = self.shown(&l); (e.crop, e.turn) }).map(|s| s.2.clone());
        let whole = ready.is_some() || l.edit.crop == WHOLE;
        let b = ready.unwrap_or_else(|| self.thumb(&l));
        // Enquanto a página inteira não chega, o corte ainda não tem onde se apoiar.
        p.image(&b, img, 2.0, 1.0);
        match self.mode {
            Mode::Crop(f) if whole => {
                draw_frame(p, ui, img, f);
                ui.drag(img.inset(-12.0, -12.0), Act::Frame);
            }
            Mode::Tune(n) => {
                // Linhas retas para comparar com a folha.
                if l.edit.tilt != 0.0 || n == 2 {
                    for i in 1..8 {
                        p.fill(rect(img.x, img.y + img.h * i as f32 / 8.0, img.w, 1.0), 0.0, pal.accent.alpha(0.55));
                    }
                }
            }
            _ => {}
        }
    }
    fn draw_tune(&self, p: &Painter, ui: &mut Ui<Act>, r: Rect, e: &Edit, n: usize) {
        let pal = ui.pal;
        ui.card(p, r);
        let c = r.inset(14.0, 14.0);
        p.text(tr!("Ajustar a página"), rect(c.x, c.y, c.w, 22.0), style(14.0, 650, pal.text, Align::Left));
        let pc = |v: f32| match (v * 100.0).round() as i32 { 0 => "0".into(), v => format!("{v:+}") };
        for (i, (s, v, t)) in [(tr!("Brilho"), e.light, pc(e.light)), (tr!("Contraste"), e.hard, pc(e.hard)), (tr!("Endireitar"), e.tilt / LEAN, format!("{}°", cm(e.tilt)))].into_iter().enumerate() {
            let k = knob(r, i);
            let l = rect(c.x, k.y - 20.0, c.w, 20.0);
            p.text(s, rect(l.x, l.y, l.w - 60.0, l.h), style(13.0, if i == n { 650 } else { 500 }, pal.text, Align::Left));
            p.text(&t, rect(l.right() - 56.0, l.y, 56.0, l.h), style(12.5, 500, pal.dim, Align::Right));
            ui.slider(p, k, v / 2.0 + 0.5, Act::Knob(i));
        }
        let y = knob(r, 3).y - 14.0;
        p.text(tr!("Papel branco"), rect(c.x, y, c.w - 60.0, 24.0), style(13.0, 500, pal.text, Align::Left));
        ui.switch(p, c.right() - 44.0, y, e.white, Act::White);
        ui.button(p, rect(c.x, c.bottom() - 78.0, c.w, 34.0), tr!("Voltar ao normal"), Tone::Plain, Act::Plain);
        ui.button(p, rect(c.x, c.bottom() - 36.0, c.w, 36.0), tr!("Pronto"), Tone::Accent, Act::Cancel);
    }
    fn draw_strip(&mut self, p: &mut Painter, ui: &mut Ui<Act>, s: Rect) {
        let pal = ui.pal;
        ui.card(p, s);
        let all = self.deck.all().to_vec();
        self.roll = self.roll.clamp(0.0, most_roll(s, all.len()));
        let held = match self.grab {
            Some(Grab::Page { i, from, moved: true }) => self.mouse.map(|m| (i, spot(s, self.roll, m.0, all.len()), m.0 - from.0)),
            _ => None,
        };
        p.clip(s.inset(1.0, 1.0));
        let mut order: Vec<usize> = (0..all.len()).collect();
        if let Some((from, to, _)) = held {
            let i = order.remove(from);
            order.insert(to, i);
        }
        let roll = self.roll;
        let cell = |n: usize| rect(s.x + 8.0 + n as f32 * STEP - roll, s.y + 6.0, STEP, s.h - 12.0);
        let shown: Vec<(usize, Rect)> = order.iter().enumerate().filter(|(_, i)| held.is_none_or(|h| h.0 != **i)).map(|(n, i)| (*i, cell(n))).filter(|c| p.sees(c.1)).collect();
        let last = held.map(|(i, _, dx)| (i, cell(i).offset(dx, 0.0)));
        for (i, c) in shown.into_iter().chain(last) {
            let on = i == self.deck.at();
            let b = self.thumb(&all[i]);
            let r = c.inset(4.0, 0.0);
            if on {
                p.fill(r, 10.0, pal.accent.alpha(0.24));
            }
            let a = rect(r.x + 4.0, r.y + 5.0, r.w - 8.0, r.h - 27.0);
            let k = (a.w / b.w as f32).min(a.h / b.h as f32);
            let t = a.center(b.w as f32 * k, b.h as f32 * k);
            p.image(&b, t, 2.0, 1.0);
            p.stroke(t.inset(-0.5, -0.5), 2.0, 1.0, if on { pal.accent } else { pal.line });
            p.text(&(i + 1).to_string(), rect(r.x, r.bottom() - 21.0, r.w, 18.0), style(12.0, if on { 650 } else { 500 }, if on { pal.text } else { pal.dim }, Align::Center));
        }
        p.unclip();
        for n in 0..all.len() {
            let c = cell(n);
            let (x, right) = (c.x.max(s.x), c.right().min(s.right()));
            if right > x {
                ui.drag(rect(x, c.y, right - x, c.h), Act::Page(n));
            }
        }
    }
    /// O que está sendo feito, ou o que acabou de ser salvo, por cima da parte de baixo.
    fn draw_word(&self, p: &Painter, ui: &mut Ui<Act>, v: Rect) {
        let pal = ui.pal;
        let card = |p: &Painter, w: f32| {
            let r = rect(v.cx() - w / 2.0, v.bottom() - 60.0, w, 52.0);
            p.fill(r, 16.0, pal.solid.alpha(0.96));
            p.stroke(r, 16.0, 1.0, pal.line);
            r
        };
        if let Some(b) = &self.busy {
            let can = !matches!(b.what, What::Text | What::Copy);
            let off = b.stop.load(Relaxed);
            let s = match b.what {
                _ if off => tr!("Cancelando…").into(),
                What::Peek => tr!("Fazendo a prévia…").into(),
                What::Scan if b.done == 0 => tr!("Digitalizando…").into(),
                What::Scan if b.done == 1 => tr!("Digitalizando… 1 página pronta").into(),
                What::Scan => tr!("Digitalizando… {} páginas prontas", b.done),
                What::Photos => tr!("Abrindo {} de {}", (b.done + 1).min(b.total), b.total),
                What::Save => tr!("Salvando a página {} de {}", (b.done + 1).min(b.total), b.total),
                What::Text => tr!("Lendo o texto…").into(),
                What::Copy => tr!("Copiando a página…").into(),
            };
            let (bw, tw) = (p.measure(tr!("Cancelar"), 13.0, 600) + 28.0, p.measure(&s, 13.5, 550) + 4.0);
            let r = card(p, (54.0 + tw + if can { bw + 18.0 } else { 12.0 }).min(v.w - 16.0));
            ui.still(r, Act::Panel);
            let t = b.since.elapsed().as_secs_f32();
            let known = b.what == What::Save || b.what == What::Photos;
            let (from, to) = if known { (0.0, (b.done as f32 + 0.15) / b.total.max(1) as f32) } else { (t * 0.9, t * 0.9 + 0.3) };
            p.arc(r.x + 28.0, r.cy(), 9.0, 2.6, 0.0, 1.0, pal.track);
            p.arc(r.x + 28.0, r.cy(), 9.0, 2.6, from, to, pal.accent);
            p.text(&s, rect(r.x + 48.0, r.y, r.w - 48.0 - if can { bw + 16.0 } else { 8.0 }, r.h), style(13.5, 550, pal.text, Align::Left));
            if can && !off {
                ui.button(p, rect(r.right() - bw - 9.0, r.y + 9.0, bw, 34.0), tr!("Cancelar"), Tone::Plain, Act::Stop);
            }
        } else if let Some(f) = self.saved.first() {
            let s = if self.saved.len() > 1 { tr!("{} imagens salvas", self.saved.len()) } else { tr!("Salvo: {}", f.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()) };
            // Sem lugar para tudo, o botão da pasta fica só com o desenho.
            let tight = v.w < 460.0;
            let (a, b) = (p.measure(tr!("Abrir"), 13.0, 600) + 28.0, if tight { 34.0 } else { p.measure(tr!("Mostrar na pasta"), 13.0, 600) + 28.0 });
            let r = card(p, (p.measure(&s, 13.5, 550) + a + b + 84.0).min(v.w - 16.0));
            ui.still(r, Act::Panel);
            let mut x = r.right() - 41.0;
            ui.icon(p, rect(x, r.y + 9.0, 34.0, 34.0), '\u{E711}', false, tr!("Fechar"), Act::Hide);
            x -= b + 4.0;
            let f = rect(x, r.y + 9.0, b, 34.0);
            if tight {
                ui.icon(p, f, '\u{E838}', false, tr!("Mostrar na pasta"), Act::Reveal);
            } else {
                ui.button(p, f, tr!("Mostrar na pasta"), Tone::Plain, Act::Reveal);
            }
            x -= a + 6.0;
            ui.button(p, rect(x, r.y + 9.0, a, 34.0), tr!("Abrir"), Tone::Accent, Act::Open);
            p.text(&s, rect(r.x + 16.0, r.y, x - r.x - 24.0, r.h), style(13.5, 550, pal.text, Align::Left));
        }
    }
}

impl Program for Scan {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothScan", name: "Digitalizar", folder: if cfg!(debug_assertions) { "Smooth Scan Teste" } else { "Smooth Scan" }, icon: '\u{E8FE}', size: (980.0, 700.0), min: (620.0, 460.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, rx) = channel();
        let (t, bell) = (tx.clone(), d.bell());
        let lab = work::lab(move |id, e, i| {
            let _ = t.send(News::View(id, e, i));
            bell();
        });
        let (t, bell) = (tx.clone(), d.bell());
        work::run(move || {
            let _ = t.send(News::Reader(read::able()));
            bell();
        });
        let (t, bell) = (tx.clone(), d.bell());
        // O canal só tem um dono por vez; o Windows avisa de várias threads.
        let t = std::sync::Mutex::new(t);
        let t = Arc::new(t);
        let watch = if PRETEND { None } else {
            real::Watch::new(move || {
                if let Ok(t) = t.lock() {
                    let _ = t.send(News::Moved);
                }
                bell();
            })
        };
        let is = |k: &str, v: &str| d.saved(k) == Some(v);
        let n = |k: &str| d.saved(k).and_then(|v| v.parse::<usize>().ok());
        let wish = Wish {
            from: n("origem").and_then(|i| Slot::ALL.get(i).copied()).unwrap_or(Slot::Glass),
            both: is("verso", "1"),
            ink: n("cor").and_then(|i| Ink::ALL.get(i).copied()).unwrap_or(Ink::Color),
            dpi: n("pontos").unwrap_or(300) as u32,
            paper: n("papel").and_then(|i| Paper::ALL.get(i).copied()).unwrap_or(Paper::A4),
            area: None,
        };
        let t = unsafe { GetLocalTime() };
        let mut s = Scan {
            beds: vec![],
            bed: d.saved("scanner").unwrap_or_default().into(),
            gear: Gear::Waking,
            ask: None,
            turn: 0,
            wish,
            deck: Deck::new(),
            peek: None,
            mode: Mode::Look,
            grab: None,
            roll: 0.0,
            mouse: None,
            thumbs: HashMap::new(),
            view: None,
            lab,
            asked: None,
            busy: None,
            reader: false,
            saved: vec![],
            stem: tr!("Digitalização {}", format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)),
            bad: vec![],
            leaving: false,
            jobs: vec![],
            _watch: watch,
            tx,
            rx,
        };
        win::accept(d.hwnd);
        s.look(d);
        s.import(d, std::env::args_os().skip(1).map(PathBuf::from).filter(|p| p.is_file()).collect());
        s.title(d);
        Ok(s)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let at = |i: Option<usize>| i.unwrap_or(0).to_string();
        let w = &self.wish;
        vec![
            ("scanner", self.bed.clone()),
            ("origem", at(Slot::ALL.iter().position(|x| *x == w.from))),
            ("verso", (w.both as u8).to_string()),
            ("cor", at(Ink::ALL.iter().position(|x| *x == w.ink))),
            ("pontos", w.dpi.to_string()),
            ("papel", at(Paper::ALL.iter().position(|x| *x == w.paper))),
        ]
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        if !self.leaving && self.deck.dirty() {
            let n = self.deck.all().len();
            let body = if n == 1 { tr!("A página digitalizada ainda não foi salva e se perde ao fechar.").to_string() } else { tr!("As {} páginas têm mudanças que não foram salvas e se perdem ao fechar.", n) };
            let _ = d.ask(tr!("Salvar antes de fechar?"), body, vec![Reply { text: tr!("Salvar PDF"), tone: Tone::Accent, act: Some(Act::SaveQuit) }, Reply { text: tr!("Não salvar"), tone: Tone::Plain, act: Some(Act::Quit) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]);
            return false;
        }
        self.halt();
        true
    }
    fn placed(&mut self, d: &mut Desk<Self>, _: bool) -> Result<()> {
        self.reach(d);
        Ok(())
    }

    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let at = self.place(ui.size);
        if !self.deck.all().is_empty() {
            let mut x = ui.bar.right();
            let w = p.measure(tr!("Salvar"), 13.0, 600) + 48.0;
            x -= w;
            let b = rect(x, ui.bar.y, w, 34.0);
            ui.button(p, b, "", Tone::Accent, Act::SaveMenu);
            p.text(tr!("Salvar"), rect(b.x + 16.0, b.y, b.w - 44.0, b.h), style(13.0, 600, ui.pal.on_accent, Align::Left));
            p.icon('\u{E70D}', rect(b.right() - 30.0, b.y, 22.0, b.h), 10.0, ui.pal.on_accent);
            x -= 6.0;
            let can = self.deck.can();
            for (g, on, tip, a) in [('\u{E7A6}', can.1, tr!("Refazer (Ctrl+Y)"), Act::Redo), ('\u{E7A7}', can.0, tr!("Desfazer (Ctrl+Z)"), Act::Undo)] {
                x -= 36.0;
                let r = rect(x, ui.bar.y, 34.0, 34.0);
                p.icon(g, r, 14.0, if on { ui.pal.text } else { ui.pal.faint.alpha(ui.pal.faint.a * 0.6) });
                if on {
                    ui.push_tip(r, a, tip);
                }
            }
        }
        if let Some(r) = at.side {
            match (self.mode, self.deck.here()) {
                (Mode::Tune(n), Some(l)) if self.peek.is_none() => self.draw_tune(p, ui, r, &l.edit, n),
                _ => self.draw_side(p, ui, r),
            }
        }
        self.draw_stage(p, ui, at.view);
        if at.tools.h > 0.0 {
            self.draw_tools(p, ui, at.tools);
        }
        if let Some(s) = at.strip {
            self.draw_strip(p, ui, s);
        }
        self.draw_word(p, ui, at.view);
    }

    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        let r = self.carry_out(d, a);
        self.settle(d);
        r
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        self.mouse = Some(at);
        match a {
            Act::Knob(i) => {
                let r = knob(self.place(d.size).side.unwrap_or_default(), i);
                self.mode = Mode::Tune(i);
                self.knob(i, (at.0 - r.x) / r.w, true);
                if end {
                    self.deck.release();
                }
            }
            Act::Page(i) => self.drag_page(d, i, at, end),
            Act::Frame => self.drag_frame(d, at, end),
            _ => {}
        }
        self.settle(d);
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => self.pull(d)?,
            Ev::Timer(TICK) => d.paint(),
            Ev::Timer(AGAIN) => {
                d.stop(AGAIN);
                self.look(d);
            }
            Ev::Devices => d.timer(AGAIN, 900),
            Ev::Drop => self.import(d, win::dropped().into_iter().filter(|p| p.is_file()).collect()),
            Ev::Wheel(n, _, y) => {
                if let Some(s) = self.place(d.size).strip.filter(|s| y as f32 / d.k >= s.y) {
                    self.roll = (self.roll - n as f32 / 120.0 * STEP).clamp(0.0, most_roll(s, self.deck.all().len()));
                } else if self.mode == Mode::Look && self.peek.is_none() && !self.deck.all().is_empty() {
                    let i = self.deck.at();
                    self.go(d, if n > 0 { i.saturating_sub(1) } else { i + 1 });
                }
                d.paint();
            }
            Ev::Menu(x, y) => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                let q = self.place(d.size);
                if let Some(s) = q.strip.filter(|s| s.contains(at.0, at.1)) {
                    if at.0 - s.x - 8.0 + self.roll >= self.deck.all().len() as f32 * STEP {
                        return Ok(());
                    }
                    self.go(d, spot(s, self.roll, at.0, self.deck.all().len()));
                } else if !q.view.contains(at.0, at.1) {
                    return Ok(());
                }
                return self.act(d, Act::PageMenu);
            }
            Ev::Key(c) => return self.key(d, VIRTUAL_KEY(c)),
            _ => return Ok(()),
        }
        self.settle(d);
        Ok(())
    }
}

impl Scan {
    fn settle(&mut self, d: &mut Desk<Self>) {
        self.refresh();
        self.title(d);
        d.paint();
    }
    fn drag_page(&mut self, d: &mut Desk<Self>, i: usize, at: (f32, f32), end: bool) {
        let Some(s) = self.place(d.size).strip else { return };
        let n = self.deck.all().len();
        match &mut self.grab {
            Some(Grab::Page { i, from, moved }) => {
                *moved |= (at.0 - from.0).abs() > 6.0;
                let (i, moved) = (*i, *moved);
                if moved && !end {
                    // Perto da ponta, a fileira anda.
                    let was = self.roll;
                    let by = if at.0 > s.right() - 24.0 { 14.0 } else if at.0 < s.x + 24.0 { -14.0 } else { 0.0 };
                    self.roll = (was + by).clamp(0.0, most_roll(s, n));
                    if let Some(Grab::Page { from, .. }) = &mut self.grab {
                        from.0 -= self.roll - was;
                    }
                }
                if end {
                    self.grab = None;
                    if moved {
                        self.deck.shift(i, spot(s, self.roll, at.0, n));
                        self.saved.clear();
                    }
                }
            }
            _ if !end => {
                self.go(d, i);
                self.grab = Some(Grab::Page { i, from: at, moved: false });
            }
            _ => {}
        }
    }
    fn drag_frame(&mut self, d: &mut Desk<Self>, at: (f32, f32), end: bool) {
        let Some(img) = self.stage(d.size) else { return };
        let now = match (&self.peek, self.mode) {
            (Some(k), _) => k.mark,
            (None, Mode::Crop(f)) => Some(f),
            _ => return,
        };
        let to = |p: (f32, f32)| ((p.0 - img.x) / img.w, (p.1 - img.y) / img.h);
        let (was, grip, from) = match &self.grab {
            Some(Grab::Frame { was, grip, from }) => (*was, *grip, *from),
            _ => {
                let g = frame::grab(now, img, at);
                self.grab = Some(Grab::Frame { was: now, grip: g, from: at });
                (now, g, at)
            }
        };
        let f = frame::pull(was.unwrap_or(WHOLE), grip, to(from), to(at));
        let small = frame::tiny(f);
        if let Some(k) = &mut self.peek {
            // Um clique solto tira a marca.
            k.mark = if !small { Some(f) } else if end { None } else { k.mark };
        } else if !small {
            self.mode = Mode::Crop(f);
        } else if end {
            self.mode = Mode::Crop(was.unwrap_or(WHOLE));
        }
        if end {
            self.grab = None;
        }
    }
    /// Um menu logo abaixo do botão, que fica na coluna da esquerda.
    fn drop_down(&self, d: &mut Desk<Self>, rows: &[Row<Act>]) -> Result<()> {
        let at = d.mouse.unwrap_or((PAD + 20.0, BAR + 60.0));
        d.menu((at.0.min(PAD + SIDE - 60.0), at.1 + 10.0), rows)
    }
    fn carry_out(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Beds if !self.beds.is_empty() => {
                let rows: Vec<_> = self.beds.iter().enumerate().map(|(i, b)| item(tick(b.0 == self.bed), forever(b.1.clone()), "", Act::Bed(i))).collect();
                return self.drop_down(d, &rows);
            }
            Act::Bed(i) => {
                if let Some(b) = self.beds.get(i).filter(|b| b.0 != self.bed).cloned() {
                    if self.idle(d) {
                        self.bed = b.0;
                        self.open(d);
                        d.store();
                    }
                }
            }
            Act::Slots if self.trays().len() > 1 => {
                let rows: Vec<_> = self.trays().iter().map(|t| item(tick(t.from == self.wish.from), t.from.name(), "", Act::Slot(t.from))).collect();
                return self.drop_down(d, &rows);
            }
            Act::Slot(s) => {
                if let Some(t) = self.trays().iter().find(|t| t.from == s) {
                    self.wish = self.wish.suit(t);
                    self.peek = None;
                    d.store();
                }
            }
            Act::Both if self.tray().is_some_and(|t| t.both) => {
                self.wish.both = !self.wish.both;
                d.store();
            }
            Act::Ink(i) => {
                self.wish.ink = i;
                d.store();
            }
            Act::Dpis => {
                let Some(t) = self.tray().filter(|t| !t.dpis.is_empty()) else { return Ok(()) };
                let word = |n: u32| match n { 75 | 100 => tr!("rascunho"), 300 => tr!("bom para documentos"), 600 => tr!("fotos e detalhes"), _ => "" };
                let rows: Vec<_> = t.dpis.iter().map(|n| item(tick(*n == self.wish.dpi), forever(dots(*n)), word(*n), Act::Dpi(*n))).collect();
                return self.drop_down(d, &rows);
            }
            Act::Dpi(n) => {
                self.wish.dpi = n;
                d.store();
            }
            Act::Papers => {
                let Some(t) = self.tray().filter(|t| !t.papers.is_empty()) else { return Ok(()) };
                let word = |p: &Paper| p.size().map_or("", |(w, h)| forever(tr!("{} × {} cm", cm(w * 2.54), cm(h * 2.54))));
                let rows: Vec<_> = t.papers.iter().map(|p| item(tick(*p == self.wish.paper), self.paper(t, *p), word(p), Act::Paper(*p))).collect();
                return self.drop_down(d, &rows);
            }
            Act::Paper(p) => {
                self.wish.paper = p;
                d.store();
            }
            Act::Peek if self.tray().is_some_and(|t| t.peek) => {
                if self.idle(d) {
                    let (stop, from) = (self.begin(d, What::Peek, 0), self.wish.from);
                    self.ask.as_ref().map(|t| t.send(Ask::Peek(from, stop)));
                }
            }
            Act::Scan => {
                let Some(most) = self.tray().map(|t| t.most) else {
                    // O aparelho não abriu: tentar de novo começa por aí.
                    return if self.beds.is_empty() { Ok(()) } else { self.act(d, Act::Retry) };
                };
                if self.idle(d) {
                    let mark = self.peek.as_ref().and_then(|p| p.mark);
                    let area = mark.map(|f| [f[0] * most.0, f[1] * most.1, (f[2] - f[0]) * most.0, (f[3] - f[1]) * most.1]);
                    let stop = self.begin(d, What::Scan, 0);
                    self.ask.as_ref().map(|t| t.send(Ask::Scan(Wish { area, ..self.wish }, stop)));
                }
            }
            Act::Retry => {
                if !matches!(self.gear, Gear::Waking) {
                    self.open(d);
                    self.look(d);
                }
            }
            Act::Photos => {
                if !self.idle(d) {
                    return Ok(());
                }
                if PRETEND {
                    let dir = shell::folder(Self::ABOUT.folder).unwrap_or_default();
                    let to = dir.join("foto.jpg");
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = bed::fake::sheet(self.deck.all().len() as u32 + 1, (8.27, 11.69), 100.0, Ink::Color).encode(Format::Jpeg).map(|b| std::fs::write(&to, b));
                    self.import(d, vec![to]);
                } else {
                    d.modal(|h| pick::open(h, &PHOTOS), |app, d, v| {
                        app.import(d, v);
                        Ok(())
                    });
                }
            }
            Act::Stop => {
                if let Some(b) = &self.busy {
                    b.stop.store(true, Relaxed);
                }
            }
            Act::SaveMenu if !self.deck.all().is_empty() => {
                let read = Row::Item(Item { icon: '\u{E721}', text: tr!("PDF pesquisável"), keys: if self.reader { "Ctrl+Shift+S" } else { "" }, on: self.reader, red: false, act: Act::Save(Kind::Text) });
                let at = (d.size.0 - 300.0, BAR - 6.0);
                return d.menu(at, &[
                    item('\u{EA90}', tr!("PDF"), "Ctrl+S", Act::Save(Kind::Pdf)),
                    read,
                    Row::Line,
                    item('\u{E8B9}', tr!("Imagens JPG"), "", Act::Save(Kind::Jpg)),
                    item('\u{E8B9}', tr!("Imagens PNG"), "", Act::Save(Kind::Png)),
                ]);
            }
            Act::Save(Kind::Text) if !self.reader => d.say(tr!("Falta o leitor de texto do seu idioma no Windows")),
            Act::Save(k) => self.save(d, k, false),
            Act::SaveQuit => self.save(d, Kind::Pdf, true),
            Act::Quit => {
                self.leaving = true;
                d.quit();
            }
            Act::Undo | Act::Redo => {
                if self.deck.back(a == Act::Redo) {
                    self.saved.clear();
                    if matches!(self.mode, Mode::Crop(_)) {
                        self.mode = Mode::Look;
                    }
                    self.reach(d);
                }
            }
            Act::Turn(right) if self.peek.is_none() => {
                // No corte, a moldura gira junto.
                if let Mode::Crop(f) = self.mode {
                    self.mode = Mode::Crop(Edit { crop: f, ..Default::default() }.turned(right).crop);
                }
                self.change(false, |e| *e = e.turned(right));
            }
            Act::Crop if self.peek.is_none() => {
                if let Some(l) = self.deck.here() {
                    self.mode = Mode::Crop(l.edit.crop);
                }
            }
            Act::Done => {
                if let Mode::Crop(f) = self.mode {
                    self.mode = Mode::Look;
                    self.change(false, |e| e.crop = f);
                }
            }
            Act::Cancel => {
                if self.peek.take().is_none() {
                    self.mode = Mode::Look;
                }
            }
            Act::Tune if self.peek.is_none() && self.deck.here().is_some() => self.mode = if matches!(self.mode, Mode::Tune(_)) { Mode::Look } else { Mode::Tune(0) },
            Act::White if self.peek.is_none() => self.change(false, |e| e.white = !e.white),
            Act::Plain => self.change(false, |e| *e = Edit { turn: e.turn, crop: e.crop, ..Default::default() }),
            Act::Text => {
                if self.reader {
                    self.with_page(d, What::Text, work::text, News::Text);
                } else {
                    d.say(tr!("Falta o leitor de texto do seu idioma no Windows"));
                }
            }
            Act::Copy => self.with_page(d, What::Copy, work::picture, News::Copied),
            Act::Drop if self.peek.is_none() && self.deck.here().is_some() => {
                self.deck.drop(self.deck.at());
                (self.mode, self.saved) = (Mode::Look, vec![]);
                self.reach(d);
                d.say(tr!("Página apagada. Ctrl+Z traz de volta."));
            }
            Act::Shift(right) => {
                let i = self.deck.at();
                self.deck.shift(i, if right { i + 1 } else { i.wrapping_sub(1) });
                self.saved.clear();
                self.reach(d);
            }
            Act::PageMenu if self.peek.is_none() && self.mode == Mode::Look && self.deck.here().is_some() => {
                let at = d.mouse.unwrap_or((d.size.0 / 2.0, d.size.1 / 2.0));
                let (i, n) = (self.deck.at(), self.deck.all().len());
                let row = |icon, text, keys, on, act| Row::Item(Item { icon, text, keys, on, red: false, act });
                return d.menu(at, &[
                    item('\u{E7AD}', tr!("Girar para a direita"), "R", Act::Turn(true)),
                    item(' ', tr!("Girar para a esquerda"), "E", Act::Turn(false)),
                    item('\u{E7A8}', tr!("Cortar"), "C", Act::Crop),
                    item('\u{E9E9}', tr!("Ajustar"), "A", Act::Tune),
                    item(tick(self.deck.here().is_some_and(|l| l.edit.white)), tr!("Papel branco"), "B", Act::White),
                    Row::Line,
                    row('\u{E8D2}', tr!("Copiar o texto"), "Ctrl+T", self.reader, Act::Text),
                    item('\u{E8C8}', tr!("Copiar como imagem"), "Ctrl+C", Act::Copy),
                    Row::Line,
                    row('\u{E72B}', tr!("Mover para antes"), "Ctrl+←", i > 0, Act::Shift(false)),
                    row('\u{E72A}', tr!("Mover para depois"), "Ctrl+→", i + 1 < n, Act::Shift(true)),
                    Row::Item(Item { icon: '\u{E74D}', text: tr!("Apagar"), keys: "Del", on: true, red: true, act: Act::Drop }),
                ]);
            }
            Act::Open | Act::Reveal => {
                if let Some(p) = self.saved.first().filter(|_| !PRETEND) {
                    if a == Act::Reveal {
                        ops::reveal(p);
                    } else {
                        ops::open_in(if p.extension().is_some_and(|e| e == "pdf") { "PDF" } else { "Photos" }, p);
                    }
                }
            }
            Act::Hide => self.saved.clear(),
            _ => {}
        }
        Ok(())
    }
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        if ctrl {
            let a = match k {
                VK_S => Act::Save(if shift { Kind::Text } else { Kind::Pdf }),
                VK_O => Act::Photos,
                VK_Z if shift => Act::Redo,
                VK_Z => Act::Undo,
                VK_Y => Act::Redo,
                VK_C => Act::Copy,
                VK_T => Act::Text,
                VK_LEFT | VK_RIGHT if self.peek.is_none() && self.mode == Mode::Look => Act::Shift(k == VK_RIGHT),
                _ => return Ok(()),
            };
            return self.act(d, a);
        }
        let arrow = match k {
            VK_LEFT => Some((-1.0, 0.0)),
            VK_RIGHT => Some((1.0, 0.0)),
            VK_UP => Some((0.0, -1.0)),
            VK_DOWN => Some((0.0, 1.0)),
            _ => None,
        };
        if let Some((x, y)) = arrow {
            // Na moldura, as setas andam com ela, e com Shift mudam o tamanho.
            let nudge = |f: Frame| frame::pull(f, if shift { frame::RIGHT | frame::BASE } else { frame::ALL }, (0.0, 0.0), (x * 0.01, y * 0.01));
            match (&mut self.peek, self.mode) {
                (Some(p), _) => p.mark = Some(nudge(p.mark.unwrap_or([0.0, 0.0, 0.5, 0.5]))),
                (None, Mode::Crop(f)) => self.mode = Mode::Crop(nudge(f)),
                (None, Mode::Tune(i)) if y != 0.0 => self.mode = Mode::Tune((i as f32 + y).clamp(0.0, 2.0) as usize),
                (None, Mode::Tune(i)) => {
                    let e = self.deck.here().map(|l| l.edit).unwrap_or_default();
                    // Meio grau por vez, ou cinco pontos.
                    let v = [e.light, e.hard, e.tilt / LEAN][i] / 2.0 + 0.5;
                    self.knob(i, v + x * 0.025, false);
                }
                (None, Mode::Look) => {
                    let i = self.deck.at();
                    self.go(d, if x + y > 0.0 { i + 1 } else { i.saturating_sub(1) });
                }
            }
            self.settle(d);
            return Ok(());
        }
        let a = match k {
            VK_RETURN if matches!(self.mode, Mode::Crop(_)) => Act::Done,
            VK_RETURN if matches!(self.mode, Mode::Tune(_)) => Act::Cancel,
            VK_RETURN if matches!(self.gear, Gear::None) => Act::Photos,
            VK_RETURN if matches!(self.gear, Gear::Bad(_)) => Act::Retry,
            VK_RETURN => Act::Scan,
            VK_ESCAPE if self.peek.is_none() && self.mode == Mode::Look && self.busy.is_some() => Act::Stop,
            VK_ESCAPE if self.peek.is_none() && self.mode == Mode::Look => Act::Hide,
            VK_ESCAPE => Act::Cancel,
            VK_P => Act::Peek,
            VK_R => Act::Turn(true),
            VK_E => Act::Turn(false),
            VK_C => Act::Crop,
            VK_A => Act::Tune,
            VK_B => Act::White,
            VK_DELETE => Act::Drop,
            VK_HOME | VK_END => {
                self.go(d, if k == VK_HOME { 0 } else { usize::MAX });
                self.settle(d);
                return Ok(());
            }
            VK_O => Act::Slots,
            VK_V => Act::Both,
            VK_D => Act::Dpis,
            VK_T => Act::Papers,
            VK_N => Act::Beds,
            VK_K => {
                let Some(t) = self.tray().filter(|t| !t.inks.is_empty()) else { return Ok(()) };
                let i = t.inks.iter().position(|i| *i == self.wish.ink).unwrap_or(0);
                Act::Ink(t.inks[(i + 1) % t.inks.len()])
            }
            VK_APPS | VK_F10 => Act::PageMenu,
            _ => return Ok(()),
        };
        self.act(d, a)
    }
}

fn main() {
    // Duas cópias disputariam o mesmo scanner.
    if win::hand_over(Scan::ABOUT.class, std::env::args_os().nth(1).as_deref().map(Path::new)) {
        return;
    }
    shell::run::<Scan>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nada_se_sobrepoe() {
        for size in [Scan::ABOUT.min, Scan::ABOUT.size, (1900.0, 1000.0)] {
            let q = place(size, true, true, true);
            let (side, strip) = (q.side.unwrap(), q.strip.unwrap());
            assert!(side.right() < q.view.x && q.tools.bottom() <= q.view.y && q.view.bottom() < strip.y && strip.bottom() <= size.1);
            // Oito botões e a conta das páginas.
            assert!(q.tools.w > 8.0 * 36.0 + 40.0);
            // Os três ajustes, o papel branco e os dois botões.
            assert!(knob(side, 3).bottom() < side.bottom() - 92.0 && knob(side, 0).right() < side.right());
            for shape in [(827, 1169), (1169, 827), (3000, 200)] {
                let f = fit(q.view, shape);
                assert!(f.x >= q.view.x && f.right() <= q.view.right() && f.y >= q.view.y && f.bottom() <= q.view.bottom());
            }
        }
    }
    #[test]
    fn lugar_na_fileira() {
        let s = rect(100.0, 0.0, 300.0, 100.0);
        assert_eq!([spot(s, 0.0, 0.0, 5), spot(s, 0.0, 110.0, 5), spot(s, 0.0, 190.0, 5), spot(s, 160.0, 190.0, 5), spot(s, 0.0, 900.0, 5)], [0, 0, 1, 3, 4]);
        assert_eq!((most_roll(s, 2), most_roll(s, 10)), (0.0, 516.0));
    }
}
