//! Acha qualquer arquivo do computador enquanto se digita, com o vidro e as molas do Smooth.
#![windows_subsystem = "windows"]
mod index;
mod live;

use smooth_base::tr;
use index::{Answer, Found, Kind, MOST};
use live::Live;
use smooth_base::art::{self, Key, Studio};
use smooth_base::field::{Did, Field};
use smooth_base::files::{self, plain, Entry};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, style};
use smooth_compose::{Align, Bitmap, Painter};
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Instant;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const ROW: f32 = 54.0;
const TOP: f32 = 158.0;
const FOOT: f32 = 34.0;
/// Conta o progresso da primeira leitura.
const COUNT: usize = MINE;
/// Pede de novo os desenhos que o Windows ainda estava fazendo.
const AGAIN: usize = MINE + 1;
const KINDS: [(&str, Kind); 7] = [("Tudo", Kind::All), ("Pastas", Kind::Dir), ("Documentos", Kind::Paper), ("Fotos", Kind::Photo), ("Vídeos", Kind::Video), ("Músicas", Kind::Music), ("Programas", Kind::App)];

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Search,
    Clear,
    Kind(Kind),
    One(usize),
    Open,
    Reveal,
    Copy,
    CopyPath,
    Properties,
}
/// Um achado, com o que só se lê do disco quando aparece na tela.
struct Line {
    f: Found,
    e: Option<Entry>,
}
struct Finder {
    peek: smooth_base::peek::Peek,
    live: Arc<Live>,
    query: Field,
    kind: Kind,
    /// O que está na tela, e a que pergunta responde.
    all: Vec<Line>,
    total: usize,
    words: Vec<String>,
    answered: bool,
    at: usize,
    /// O desenho, ou quantas vezes o Windows ainda não o tinha.
    art: HashMap<Key, std::result::Result<Rc<Bitmap>, u8>>,
    came: Receiver<art::Picture>,
    studio: Studio,
    /// Onde apertou, em que linha e quando.
    press: Option<((f32, f32), usize, Instant)>,
    k: f32,
    home: PathBuf,
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    s.bytes().enumerate().fold(String::new(), |mut o, (i, c)| {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push('.');
        }
        o.push(c as char);
        o
    })
}
/// A pasta em que está, sem repetir o caminho até a pasta da pessoa.
fn whereabouts(p: &Path, home: &Path) -> String {
    let d = p.parent().unwrap_or(p);
    let one = |d: &Path| {
        let n = d.file_name().unwrap_or_default().to_string_lossy();
        files::known_as(&n, || d.into()).map_or_else(|| n.to_string(), str::to_string)
    };
    // Do fim para o começo: cada pedaço precisa do caminho até ele para saber como o Windows o chama.
    let v = |skip: usize| {
        let n = d.components().filter(|c| !matches!(c, Component::RootDir)).count();
        let mut v: Vec<String> = d.ancestors().take(n - skip).map(|a| if a.file_name().is_some() { one(a) } else { a.to_string_lossy().trim_end_matches('\\').to_string() }).collect();
        v.reverse();
        v.join(" › ")
    };
    match d.strip_prefix(home) {
        Ok(r) if !home.as_os_str().is_empty() => if r.as_os_str().is_empty() { tr!("Pasta do usuário").into() } else { v(home.components().filter(|c| !matches!(c, Component::RootDir)).count()) },
        _ => v(0),
    }
}
/// Os trechos do nome que combinam com as palavras, contados em letras.
fn marks(name: &str, words: &[String]) -> Vec<bool> {
    let c: Vec<char> = name.chars().collect();
    let low: Vec<String> = c.iter().map(|c| plain(&c.to_string())).collect();
    let mut out = vec![false; c.len()];
    for w in words {
        for i in 0..c.len() {
            let (mut got, mut j) = (String::new(), i);
            while j < c.len() && got.len() < w.len() {
                got.push_str(&low[j]);
                j += 1;
            }
            if got == *w {
                out[i..j].fill(true);
            }
        }
    }
    out
}

impl Finder {
    fn view(&self, size: (f32, f32)) -> Rect {
        rect(PAD, TOP, size.0 - PAD * 2.0, (size.1 - TOP - FOOT).max(0.0))
    }
    fn ask(&mut self, d: &mut Desk<Self>) {
        self.live.ask(self.query.string(), self.kind);
        d.paint();
    }
    fn take(&mut self, d: &mut Desk<Self>, q: String, kind: Kind, a: Answer) -> Result<()> {
        // Resposta velha, de antes da última letra.
        if q != self.query.string() || kind != self.kind {
            return Ok(());
        }
        let words: Vec<String> = plain(q.trim()).split_whitespace().map(str::to_string).collect();
        let same = self.answered && words == self.words;
        let was = self.all.get(self.at).map(|l| l.f.path.clone());
        self.all = a.all.into_iter().map(|f| Line { f, e: None }).collect();
        (self.total, self.words, self.answered) = (a.total, words, true);
        // O índice mudou por baixo: a escolha e o lugar ficam.
        self.at = was.filter(|_| same).and_then(|p| self.all.iter().position(|l| l.f.path == p)).unwrap_or(0);
        if !same {
            d.scroll_to(0.0, None)?;
        }
        d.paint();
        Ok(())
    }
    /// Lê do disco o que vai ser pintado e pede os desenhos que faltam.
    fn fetch(&mut self, sees: impl Fn(Rect) -> bool, k: f32) {
        let mut jobs = vec![];
        for (_, l) in self.all.iter_mut().enumerate().filter(|(i, _)| sees(rect(0.0, *i as f32 * ROW, 100.0, ROW))) {
            if l.e.is_none() {
                use std::os::windows::fs::MetadataExt;
                let m = std::fs::symlink_metadata(&l.f.path).ok();
                l.e = Some(Entry {
                    name: l.f.name.clone(),
                    alias: l.f.alias.clone(),
                    path: l.f.path.clone(),
                    dir: l.f.dir,
                    size: m.as_ref().map_or(0, |m| m.file_size()),
                    time: m.as_ref().map_or(0, |m| m.last_write_time()),
                    cloud: false,
                    packed: false,
                });
            }
            if let Some(j) = l.e.as_ref().and_then(|e| art::job(e, (64.0 * k) as i32)) {
                if self.art.get(&j.key).is_none_or(|a| matches!(a, Err(1..=4))) && !jobs.iter().any(|o: &art::Job| o.key == j.key) {
                    jobs.push(j);
                }
            }
        }
        self.studio.want(jobs);
    }
    fn go(&mut self, d: &mut Desk<Self>, to: usize) -> Result<()> {
        if self.all.is_empty() {
            return Ok(());
        }
        self.at = to.min(self.all.len() - 1);
        let (v, y) = (self.view(d.size), d.unrolled());
        let t = self.at as f32 * ROW;
        if t < y {
            d.scroll_to(t, d.theme.motion.sink())?;
        } else if t + ROW > y + v.h {
            d.scroll_to(t + ROW - v.h, d.theme.motion.sink())?;
        }
        d.paint();
        Ok(())
    }
    fn chosen(&self) -> Option<&Found> {
        self.all.get(self.at).map(|l| &l.f)
    }
    fn status(&self, d: &mut Desk<Self>) {
        let n = thousands(self.live.len());
        d.sub = if !self.live.ready.load(Ordering::Relaxed) {
            tr!("Lendo os discos pela primeira vez: {} itens", n)
        } else if self.live.reading.load(Ordering::Relaxed) {
            tr!("{} itens   ·   conferindo o que mudou", n)
        } else {
            tr!("{} itens", n)
        };
    }
}

impl Program for Finder {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothFind", name: "Busca", folder: "Smooth Find", icon: '\u{E721}', size: (860.0, 660.0), min: (560.0, 420.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, came) = channel();
        let tx = std::sync::Mutex::new(tx);
        let bell = d.bell();
        let ring = bell.clone();
        let studio = Studio::new(move |p| {
            let _ = tx.lock().unwrap().send(p);
            ring();
        });
        let file = shell::folder(Self::ABOUT.folder).map(|f| f.join("indice.bin"));
        // Nos testes, só a pasta pedida, e nada guardado.
        #[cfg(debug_assertions)]
        let (roots, file) = (std::env::var_os("SMOOTH_FIND_ROOT").map(PathBuf::from).into_iter().collect(), file.filter(|_| false));
        #[cfg(not(debug_assertions))]
        let roots = live::roots();
        let live = Live::start(roots, file, bell);
        let words = asked();
        let kind = Kind::All;
        let home = if cfg!(debug_assertions) { "SMOOTH_FIND_ROOT" } else { "USERPROFILE" };
        let home = std::env::var_os(home).map(PathBuf::from).unwrap_or_default();
        d.timer(COUNT, 250);
        let mut f = Finder { live, query: Field::new(&words), kind, all: vec![], total: 0, words: vec![], answered: false, at: 0, art: HashMap::new(), came, studio, press: None, k: 1.0, home, peek: Default::default() };
        f.ask(d);
        f.status(d);
        Ok(f)
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            self.art.clear();
        }
        self.k = d.k;
        Ok(())
    }
    fn closing(&mut self, _: &mut Desk<Self>) -> bool {
        self.live.stop();
        true
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, (w, h)) = (ui.pal, ui.size);
        let f = rect(PAD, BAR + 4.0, w - PAD * 2.0, 44.0);
        ui.field(p, f, '\u{E721}', tr!("Escreva parte do nome, em qualquer ordem"), &self.query, true, Act::Search);
        if !self.query.is_empty() {
            ui.icon(p, rect(f.right() - 38.0, f.y + 7.0, 30.0, 30.0), '\u{E711}', false, tr!("Limpar (Esc)"), Act::Clear);
        }
        let mut x = PAD;
        for (t, k) in KINDS.map(|x| (smooth_base::lang::t(x.0), x.1)) {
            let tw = p.measure(t, 12.5, 550) + 26.0;
            let r = rect(x, f.bottom() + 12.0, tw, 30.0);
            let on = k == self.kind;
            p.fill(r, 15.0, if on { pal.accent } else { pal.track });
            p.text(t, r, style(12.5, 550, if on { pal.on_accent } else { pal.dim }, Align::Center));
            ui.round(r, 15.0, Act::Kind(k));
            x += tw + 6.0;
            if x > w - PAD - 60.0 {
                break;
            }
        }
        let v = self.view(ui.size);
        if self.all.is_empty() {
            let t = if !self.answered || !self.live.ready.load(Ordering::Relaxed) && self.query.is_empty() {
                tr!("Lendo os nomes dos arquivos deste computador…").to_string()
            } else if self.query.is_empty() {
                tr!("Nada mudou por aqui há pouco").into()
            } else {
                tr!("Nada com “{}”", self.query.string())
            };
            p.text(&t, rect(v.x, v.y, v.w, v.h * 0.8), style(14.0, 450, pal.dim, Align::Center));
        }
        let t = if self.all.is_empty() {
            String::new()
        } else if self.query.is_empty() {
            tr!("Mexidos há pouco").into()
        } else if self.total > MOST {
            tr!("Os {} que mais combinam, de {}", MOST, thousands(self.total))
        } else if self.total == 1 {
            tr!("1 resultado").into()
        } else {
            tr!("{} resultados", self.total)
        };
        let r = rect(PAD + 4.0, h - FOOT, w - PAD * 2.0 - 8.0, FOOT);
        p.text(&t, r, style(12.0, 500, pal.dim, Align::Left));
        if w > 640.0 && !self.all.is_empty() {
            p.text(tr!("Enter abre   ·   Ctrl+Enter mostra na pasta   ·   arraste para levar"), r, style(12.0, 400, pal.faint, Align::Right));
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        Some((self.view(size), self.all.len() as f32 * ROW))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w) = (ui.pal, ui.size.0);
        self.fetch(|r| p.sees(r), self.k);
        for (i, l) in self.all.iter().enumerate() {
            let r = rect(0.0, i as f32 * ROW, w - 10.0, ROW).inset(0.0, 2.0);
            ui.drag(r, Act::One(i));
            let Some(e) = &l.e else { continue };
            if i == self.at {
                p.fill(r, 12.0, pal.raised);
                p.stroke(r, 12.0, 1.0, pal.accent.alpha(0.55));
            }
            let b = rect(12.0, r.cy() - 16.0, 32.0, 32.0);
            match art::job(e, 0).and_then(|j| self.art.get(&j.key)).and_then(|a| a.as_ref().ok()) {
                Some(m) => p.image_fit(m, b, 1.0),
                None if e.dir => p.icon('\u{E8B7}', b, 24.0, pal.warn),
                None => p.icon('\u{E7C3}', b, 22.0, pal.faint),
            }
            let right = rect(w - 152.0, r.y, 130.0, r.h);
            let room = right.x - 58.0 - 12.0;
            // O pedaço que combina fica mais forte.
            let shown = l.f.alias.as_ref().unwrap_or(&l.f.name);
            let on = marks(shown, &self.words);
            let (mut x, mut from) = (58.0, 0);
            let c: Vec<char> = shown.chars().collect();
            while from < c.len() && x < 58.0 + room {
                let to = (from..c.len()).find(|j| on[*j] != on[from]).unwrap_or(c.len());
                let s: String = c[from..to].iter().collect();
                let (weight, col) = if on[from] { (700, pal.accent) } else { (550, pal.text) };
                // Espaços no fim não contam na medida do texto.
                let long = p.measure(&format!("{s}|"), 13.5, weight) - p.measure("|", 13.5, weight);
                p.text(&s, rect(x, r.y + 6.0, (58.0 + room - x).min(long + 2.0), 20.0), style(13.5, weight, col, Align::Left));
                x += long;
                from = to;
            }
            let mut dir = whereabouts(&l.f.path, &self.home);
            // Não coube: o fim do caminho diz mais do que o começo.
            while p.measure(&dir, 11.5, 400) > room {
                let Some(i) = dir[1..].find(" › ") else { break };
                dir = format!("…{}", &dir[1 + i..]);
            }
            p.text(&dir, rect(58.0, r.y + 26.0, room, 18.0), style(11.5, 400, pal.dim, Align::Left));
            if e.time > 0 {
                p.text(&files::when(e.time), rect(right.x, r.y + 6.0, right.w, 20.0), style(12.0, 400, pal.dim, Align::Right));
                if !e.dir {
                    p.text(&files::size(e.size), rect(right.x, r.y + 26.0, right.w, 18.0), style(11.5, 400, pal.faint, Align::Right));
                }
            } else {
                p.text(tr!("Não está mais aqui"), rect(right.x, r.y, right.w, r.h), style(11.5, 400, pal.faint, Align::Right));
            }
        }
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Search => {}
            Act::Clear => {
                self.query = Field::default();
                self.ask(d);
            }
            Act::Kind(k) => {
                self.kind = k;
                self.answered = false;
                self.ask(d);
            }
            Act::One(_) => {}
            _ => {
                let Some(p) = self.chosen().map(|f| f.path.clone()) else { return Ok(()) };
                if !ops::exists(&p) {
                    d.say(tr!("Este item não está mais aqui"));
                    return Ok(());
                }
                match a {
                    Act::Open if cfg!(debug_assertions) => {}
                    Act::Open if p.is_dir() => ops::open_in("Files", &p),
                    Act::Open => ops::open_in("", &p),
                    Act::Reveal if !cfg!(debug_assertions) => ops::reveal(&p),
                    Act::Copy => d.say(if ops::put(&[p], false).is_ok() { tr!("Copiado") } else { tr!("Outro programa está usando a área de transferência") }),
                    Act::CopyPath => {
                        let _ = ops::put_text(d.hwnd, &p.to_string_lossy());
                        d.say(tr!("Caminho copiado"));
                    }
                    Act::Properties => ops::properties(d.hwnd, &[p])?,
                    _ => {}
                }
            }
        }
        Ok(())
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        let Act::One(i) = a else { return Ok(()) };
        if end {
            if let Some(p) = &mut self.press {
                p.0 .0 = f32::NAN;
            }
            return Ok(());
        }
        match self.press.filter(|p| !p.0 .0.is_nan()) {
            None => {
                let twice = self.press.is_some_and(|p| p.1 == i && p.2.elapsed().as_millis() < 500);
                self.press = (!twice).then(|| (at, i, Instant::now()));
                self.go(d, i)?;
                if twice {
                    self.act(d, Act::Open)?;
                }
            }
            Some((from, i, _)) if (from.0 - at.0).hypot(from.1 - at.1) > 6.0 => {
                self.press = None;
                if let Some(p) = self.all.get(i).map(|l| l.f.path.clone()).filter(|p| ops::exists(p)) {
                    d.modal(move |h| ops::drag(h, &[p]), |_, _, _| Ok(()));
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        // O espaço sozinho é da busca; com Ctrl, mostra o escolhido.
        let ctrl = win::held(VK_CONTROL);
        if e == Ev::Key(VK_SPACE.0) && ctrl {
            let p = self.all.get(self.at).map(|l| l.f.path.clone());
            self.peek.toggle(d.hwnd, p.as_deref());
            return Ok(());
        }
        if e == Ev::Key(VK_ESCAPE.0) && self.peek.on() {
            self.peek.hide(d.hwnd);
            return Ok(());
        }
        let quiet = ctrl && matches!(e, Ev::Char(' '));
        let r = if quiet { Ok(()) } else { self.happen(d, e) };
        self.peek.follow(d.hwnd, self.all.get(self.at).map(|l| l.f.path.as_path()));
        r
    }
}
impl Finder {
    fn happen(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let spot = |d: &Desk<Self>, s: &Self, x: i32, y: i32| {
            let (x, y, v) = (x as f32 / d.k, y as f32 / d.k, s.view(d.size));
            v.contains(x, y).then(|| ((y - v.y + d.unrolled()) / ROW) as usize).filter(|i| *i < s.all.len())
        };
        match e {
            Ev::Wake => {
                let mut drew = false;
                while let Ok(p) = self.came.try_recv() {
                    let tries = self.art.get(&p.key).and_then(|a| a.as_ref().err().copied()).unwrap_or(0) + 1;
                    drew |= p.image.is_some();
                    if p.image.is_none() && tries <= 4 {
                        d.timer(AGAIN, 500);
                    }
                    self.art.insert(p.key, p.image.map(|(w, h, px)| Bitmap::new(w, h, px)).ok_or(tries));
                }
                if drew {
                    d.paint();
                }
                if let Some((q, k, a)) = self.live.take() {
                    self.take(d, q, k, a)?;
                }
                self.status(d);
            }
            Ev::Timer(AGAIN) => {
                d.stop(AGAIN);
                d.paint();
            }
            Ev::Timer(COUNT) => {
                self.status(d);
                if !self.live.ready.load(Ordering::Relaxed) {
                    // A lista cresce junto com a leitura.
                    self.live.ask(self.query.string(), self.kind);
                } else if !self.live.reading.load(Ordering::Relaxed) {
                    d.stop(COUNT);
                }
                d.paint();
            }
            Ev::Menu(x, y) => {
                if let Some(i) = spot(d, self, x, y) {
                    self.at = i;
                    d.paint();
                    let item = |icon, text, keys, act| Row::Item(Item { icon, text, keys, on: true, red: false, act });
                    let rows = [
                        item('\u{E8E5}', tr!("Abrir"), "Enter", Act::Open),
                        item('\u{E8B7}', tr!("Mostrar na pasta"), "Ctrl+Enter", Act::Reveal),
                        Row::Line,
                        item('\u{E8C8}', tr!("Copiar"), "Ctrl+C", Act::Copy),
                        item('\u{E71B}', tr!("Copiar o caminho"), "Ctrl+Shift+C", Act::CopyPath),
                        Row::Line,
                        item('\u{E946}', tr!("Propriedades"), "Alt+Enter", Act::Properties),
                    ];
                    d.menu((x as f32 / d.k, y as f32 / d.k), &rows)?;
                }
            }
            Ev::Char(c) if !c.is_control() => {
                self.query.insert(&c.to_string());
                self.ask(d);
            }
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
                let page = (self.view(d.size).h / ROW) as usize;
                match k {
                    VK_ESCAPE if !self.query.is_empty() => self.act(d, Act::Clear)?,
                    VK_ESCAPE => d.quit(),
                    VK_RETURN if ctrl => self.act(d, Act::Reveal)?,
                    VK_RETURN if win::held(VK_MENU) => self.act(d, Act::Properties)?,
                    VK_RETURN => self.act(d, Act::Open)?,
                    VK_UP => self.go(d, self.at.saturating_sub(1))?,
                    VK_DOWN => self.go(d, self.at + 1)?,
                    VK_PRIOR => self.go(d, self.at.saturating_sub(page))?,
                    VK_NEXT => self.go(d, self.at + page)?,
                    VK_TAB => {
                        let i = KINDS.iter().position(|x| x.1 == self.kind).unwrap_or(0);
                        self.act(d, Act::Kind(KINDS[(i + if shift { KINDS.len() - 1 } else { 1 }) % KINDS.len()].1))?;
                    }
                    VK_C if ctrl && shift => self.act(d, Act::CopyPath)?,
                    VK_C if ctrl && self.query.marked().is_empty() => self.act(d, Act::Copy)?,
                    _ => {
                        if self.query.key(k, ctrl, shift) == Did::Changed {
                            self.ask(d);
                        } else {
                            d.paint();
                        }
                    }
                }
            }
            Ev::Drop => {
                // Outro programa mandou procurar.
                if let Some(q) = win::dropped().pop() {
                    self.query = Field::new(&q.to_string_lossy());
                    self.ask(d);
                    d.paint();
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// O que já veio para procurar: `Smooth Find.exe conta de luz`.
fn asked() -> String {
    std::env::args().skip(1).filter(|a| !a.starts_with("--")).collect::<Vec<_>>().join(" ")
}
fn main() {
    // Uma busca só: a segunda cópia chama a que já está aberta.
    if win::hand_text(Finder::ABOUT.class, asked().into()) {
        return;
    }
    shell::run::<Finder>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn destaca_o_que_combina() {
        let m = |n: &str, w: &[&str]| marks(n, &w.iter().map(|s| s.to_string()).collect::<Vec<_>>()).iter().map(|b| if *b { 'x' } else { '.' }).collect::<String>();
        assert_eq!(m("Orçamento.pdf", &["orcam", "pdf"]), "xxxxx.....xxx");
        assert_eq!(m("aaa", &["aa"]), "xxx");
        assert_eq!(m("foto", &["foto2"]), "....");
        assert_eq!(thousands(1234567), "1.234.567");
        assert_eq!(thousands(12), "12");
        let w = |p: &str| whereabouts(Path::new(p), Path::new("C:\\Users\\eu"));
        assert_eq!(w("C:\\Users\\eu\\Documentos\\Casa\\a.txt"), "Documentos › Casa");
        assert_eq!(w("C:\\Users\\eu\\a.txt"), "Pasta do usuário");
        assert_eq!(w("D:\\Fotos\\a.jpg"), "D: › Fotos");
    }
}
