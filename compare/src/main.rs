//! Compara dois arquivos ou duas pastas, e leva de um lado ao outro o que se escolher.
#![windows_subsystem = "windows"]
#[cfg(debug_assertions)]
mod demo;
mod diff;
mod file;
mod text;
mod tree;
mod view;

use file::{Both, Bytes, Side};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, pick, tr};
use smooth_compose::painter::{Para, Type};
use smooth_compose::{Bitmap, Painter};
use smooth_shapes::{rect, Rect};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use text::{Edit, Enc, Match, Rules};
use tree::{How, Meta, Pair, Report};
use windows::core::Result;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const PULSE: usize = shell::MINE;
const GLIDE: usize = shell::MINE + 1;
/// A altura de uma linha de texto e a de um item das pastas.
const LINE: f32 = 21.0;
const ITEM: f32 = 46.0;
/// O meio, entre os dois textos, e a faixa com o mapa.
const MID: f32 = 58.0;
const MAP: f32 = 22.0;
const HEAD: f32 = 50.0;
const FOOT: f32 = 58.0;
/// Até quantas linhas a comparação cabe entre dois desenhos da janela.
const QUICK: usize = 12_000;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Choose(usize, bool),
    Home,
    Back,
    Stop,
    Swap,
    Again,
    More,
    Head(usize),
    Reveal(usize),
    Step(bool),
    Here(usize),
    Pull(usize, bool),
    PullAll(bool),
    CopyText(usize),
    Undo,
    Redo,
    Save,
    /// Por cima do que outro programa gravou, ou em UTF-8.
    Force(usize),
    Utf8(usize),
    Discard,
    Space,
    Case,
    End,
    Map,
    Filter(Filter),
    Pick(usize),
    Open,
    Carry(bool),
    CarryNow(bool),
    Deep,
    Over(bool),
    Split,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Filter {
    All,
    Differ,
    Left,
    Right,
    Same,
}
impl Filter {
    const ALL: [Filter; 5] = [Filter::All, Filter::Differ, Filter::Left, Filter::Right, Filter::Same];
    fn has(self, h: How) -> bool {
        match self {
            Filter::All => true,
            Filter::Differ => matches!(h, How::Differ | How::Date | How::Blind),
            Filter::Left => h == How::Left,
            Filter::Right => h == How::Right,
            Filter::Same => h == How::Same,
        }
    }
}
/// O que fazer depois de guardar, ou de desistir do que mudou.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Then {
    Stay,
    Back,
    Home,
    Again,
    Quit,
}
enum Page {
    /// Escolher os dois lados.
    Home,
    Wait,
    Text,
    Folder,
    Pics,
    Bytes,
}
/// Uma mudança que se desfaz inteira: em que lado, e a versão dele antes e depois.
struct Step {
    side: usize,
    edits: Vec<Edit>,
    ver: (u32, u32),
}
struct Texts {
    side: [Side; 2],
    found: Match,
    /// As palavras que mudam em cada linha da tela, à medida que aparecem.
    marks: HashMap<u32, (Vec<Range<usize>>, Vec<Range<usize>>)>,
    paras: HashMap<(usize, u32), Rc<Para>>,
    now: Option<usize>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    ver: [u32; 2],
    saved: [u32; 2],
    count: u32,
    /// Quanto andou para o lado, e a coluna mais longa.
    x: f32,
    cols: usize,
    force: [bool; 2],
    /// A comparação que se espera de outra thread.
    late: bool,
    /// Os bytes eram os mesmos ao abrir.
    raw: bool,
}
impl Texts {
    fn new(side: [Side; 2], found: Match, raw: bool) -> Texts {
        let cols = side.iter().flat_map(|s| &s.lines).map(|l| l.text.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum()).max().unwrap_or(0);
        Texts { side, found, marks: HashMap::new(), paras: HashMap::new(), now: None, undo: vec![], redo: vec![], ver: [0; 2], saved: [0; 2], count: 0, x: 0.0, cols, force: [false; 2], late: false, raw }
    }
    fn dirty(&self, i: usize) -> bool {
        self.ver[i] != self.saved[i]
    }
    fn apply(&mut self, side: usize, edits: Vec<Edit>) {
        for e in &edits {
            e.go(&mut self.side[side].lines);
        }
        self.count += 1;
        self.undo.push(Step { side, edits, ver: (self.ver[side], self.count) });
        self.redo.clear();
        self.ver[side] = self.count;
    }
    fn undo(&mut self) -> bool {
        let Some(s) = self.undo.pop() else { return false };
        s.edits.iter().rev().for_each(|e| e.back(&mut self.side[s.side].lines));
        self.ver[s.side] = s.ver.0;
        self.redo.push(s);
        true
    }
    fn redo(&mut self) -> bool {
        let Some(s) = self.redo.pop() else { return false };
        s.edits.iter().for_each(|e| e.go(&mut self.side[s.side].lines));
        self.ver[s.side] = s.ver.1;
        self.undo.push(s);
        true
    }
    /// O que levar deste trecho, para a direita ou para a esquerda.
    fn edit(&self, n: usize, right: bool, how: Rules) -> Option<Edit> {
        let h = self.found.hunks.get(n)?;
        let (a, b) = (&self.side[0].lines, &self.side[1].lines);
        Some(if right { text::take(a, h.a.clone(), b, h.b.clone(), how) } else { text::take(b, h.b.clone(), a, h.a.clone(), how) })
    }
    fn swap(&mut self) {
        self.side.swap(0, 1);
        self.ver.swap(0, 1);
        self.saved.swap(0, 1);
        self.force.swap(0, 1);
        self.undo.iter_mut().chain(&mut self.redo).for_each(|s| s.side = 1 - s.side);
    }
}
struct Folder {
    root: [PathBuf; 2],
    report: Report,
    show: Filter,
    /// Os que aparecem, pela posição no relatório.
    list: Vec<usize>,
    picked: HashSet<usize>,
    at: usize,
    from: usize,
    top: f32,
    /// Um par foi guardado: a comparação já não vale.
    stale: bool,
}
impl Folder {
    fn count(&self, f: Filter) -> usize {
        self.report.pairs.iter().filter(|p| f.has(p.how)).count()
    }
    fn sift(&mut self) {
        self.list = (0..self.report.pairs.len()).filter(|i| self.show.has(self.report.pairs[*i].how)).collect();
        self.at = self.at.min(self.list.len().saturating_sub(1));
        self.from = self.at;
        self.picked = self.list.get(self.at).copied().into_iter().collect();
    }
    /// O que se escolheu e pode ir para este lado.
    fn going(&self, right: bool) -> Vec<&Pair> {
        self.list.iter().filter(|i| self.picked.contains(i)).map(|i| &self.report.pairs[*i]).filter(|p| p.goes(right)).collect()
    }
}
struct Look {
    bmp: [Rc<Bitmap>; 2],
    size: [u64; 2],
    apart: Option<u64>,
    same: bool,
}
enum Msg {
    Bad(usize, String),
    Files(Box<Both>, Match),
    Tree([PathBuf; 2], Report),
    Match(Match),
    Carried(usize, Vec<(PathBuf, String)>),
}
/// O trabalho em outra thread: o que ele olha para parar, e o número que diz se ainda interessa.
struct Work {
    id: u32,
    stop: Arc<AtomicBool>,
    seen: Arc<AtomicU64>,
    text: &'static str,
}

struct Compare {
    /// O que se compara, como a pessoa escolheu.
    at: [Option<PathBuf>; 2],
    page: Page,
    wrong: String,
    rules: Rules,
    texts: Option<Texts>,
    folder: Option<Folder>,
    look: Option<Look>,
    bytes: Option<([PathBuf; 2], Bytes)>,
    /// Os arquivos abertos são um par da pasta.
    inner: Option<[PathBuf; 2]>,
    then: Then,
    deep: bool,
    over: bool,
    split: f32,
    /// Onde se segurou a faixa ou o divisor, e onde eles estão.
    map: Rect,
    canvas: Rect,
    /// Quanto a parte que rola andou, para o mapa.
    top: f32,
    glide: u32,
    kind: Type,
    cell: f32,
    work: Option<Work>,
    turn: u32,
    tx: Sender<(u32, Msg)>,
    rx: Receiver<(u32, Msg)>,
}

fn item(icon: char, text: &'static str, keys: &'static str, act: Act, on: bool) -> Row<Act> {
    Row::Item(Item { icon, text, keys, act, on, red: false })
}
/// Na versão de teste só se grava em pasta temporária.
fn may(p: &Path) -> bool {
    let full = |p: &Path| std::fs::canonicalize(p).ok();
    !ops::pretend() || matches!((full(p), full(&std::env::temp_dir())), (Some(p), Some(t)) if p.starts_with(&t))
}
/// Tira do caminho o que vai ser substituído.
#[cfg(debug_assertions)]
fn recycle(p: &Path, _: isize) -> bool {
    let bin = std::env::temp_dir().join("smooth-compare-lixeira");
    let _ = std::fs::create_dir_all(&bin);
    let part = |s: Option<&std::ffi::OsStr>| s.unwrap_or_default().to_string_lossy().into_owned();
    may(p) && std::fs::rename(p, ops::free(&bin, &part(p.file_stem()), &part(p.extension()))).is_ok()
}
#[cfg(not(debug_assertions))]
fn recycle(p: &Path, hwnd: isize) -> bool {
    ops::run(&ops::Op::Recycle(vec![p.into()]), hwnd, false).unwrap_or(false)
}

impl Compare {
    fn spawn(&mut self, d: &mut Desk<Self>, text: &'static str, f: impl FnOnce(&AtomicBool, &AtomicU64) -> Msg + Send + 'static) {
        self.halt();
        self.turn += 1;
        let w = Work { id: self.turn, stop: Default::default(), seen: Default::default(), text };
        let (id, stop, seen, tx, bell) = (w.id, w.stop.clone(), w.seen.clone(), self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            // A Lixeira e as imagens do Windows só funcionam numa thread com COM.
            let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
            let _ = tx.send((id, f(&stop, &seen)));
            if com {
                unsafe { CoUninitialize() };
            }
            bell();
        });
        self.work = Some(w);
        d.timer(PULSE, 200);
        d.paint();
    }
    fn halt(&mut self) {
        if let Some(w) = self.work.take() {
            w.stop.store(true, Ordering::Relaxed);
        }
    }
    /// Os dois lados que estão na tela.
    fn pair(&self) -> [Option<PathBuf>; 2] {
        self.inner.clone().map_or(self.at.clone(), |p| p.map(Some))
    }
    fn start(&mut self, d: &mut Desk<Self>) {
        let [Some(a), Some(b)] = self.pair() else {
            self.page = Page::Home;
            return self.tell(d);
        };
        let (how, deep) = (self.rules, self.deep);
        self.page = Page::Wait;
        self.wrong.clear();
        self.spawn(d, tr!("Comparando…"), move |stop, seen| {
            let kind = |p: &Path| std::fs::metadata(p).map(|m| m.is_dir());
            match (kind(&a), kind(&b)) {
                (Err(_), _) => Msg::Bad(0, tr!("Não foi possível abrir").into()),
                (_, Err(_)) => Msg::Bad(1, tr!("Não foi possível abrir").into()),
                (Ok(true), Ok(true)) => match tree::compare(&a, &b, deep, stop, seen) {
                    Ok(r) => Msg::Tree([a, b], r),
                    Err((i, e)) => Msg::Bad(i, e),
                },
                (Ok(false), Ok(false)) => match file::open(&a, &b, stop) {
                    Ok(v) => {
                        let m = if let Both::Text(s, _) = &v { text::compare(&s[0].lines, &s[1].lines, how) } else { Match::default() };
                        Msg::Files(Box::new(v), m)
                    }
                    Err((i, e)) => Msg::Bad(i, e),
                },
                _ => Msg::Bad(2, tr!("Escolha dois arquivos ou duas pastas").into()),
            }
        });
        self.tell(d);
    }
    fn receive(&mut self, d: &mut Desk<Self>, m: Msg) -> Result<()> {
        match m {
            Msg::Bad(i, e) => {
                let name = self.pair().get(i).cloned().flatten().map(|p| name(&p));
                let e = name.map_or(e.clone(), |n| format!("{n}: {e}"));
                if self.inner.take().is_some() {
                    self.page = Page::Folder;
                    d.say(e);
                } else {
                    (self.wrong, self.page) = (e, Page::Home);
                }
            }
            Msg::Files(b, m) => {
                let paths = self.pair().map(Option::unwrap_or_default);
                (self.texts, self.look, self.bytes) = (None, None, None);
                match *b {
                    Both::Text(s, raw) => {
                        self.texts = Some(Texts::new(s, m, raw));
                        self.page = Page::Text;
                    }
                    Both::Pics(p) => {
                        let bmp = [p.img[0].bitmap(), p.img[1].bitmap()];
                        self.look = Some(Look { bmp, size: p.size, apart: p.apart, same: p.same });
                        self.page = Page::Pics;
                    }
                    Both::Bytes(b) => (self.bytes, self.page) = (Some((paths, b)), Page::Bytes),
                }
                self.top = 0.0;
                d.jump(0.0);
                if matches!(self.page, Page::Text) {
                    self.go(d, 0, false)?;
                }
            }
            Msg::Tree(root, report) => {
                let old = self.folder.take().filter(|f| f.root == root);
                let keep = old.as_ref().and_then(|f| f.list.get(f.at)).map(|i| old.as_ref().unwrap().report.pairs[*i].rel.clone());
                let fresh = report.pairs.iter().any(|p| p.how != How::Same);
                let show = old.as_ref().map_or(if fresh { Filter::Differ } else { Filter::All }, |f| f.show);
                let mut f = Folder { root, report, show, list: vec![], picked: HashSet::new(), at: 0, from: 0, top: old.map_or(0.0, |f| f.top), stale: false };
                // Sem diferentes, mas com algo só de um lado: mostra tudo.
                if show == Filter::Differ && f.count(Filter::Differ) == 0 {
                    f.show = Filter::All;
                }
                f.sift();
                if let Some(n) = f.list.iter().position(|i| Some(&f.report.pairs[*i].rel) == keep.as_ref()) {
                    (f.at, f.from, f.picked) = (n, n, HashSet::from([f.list[n]]));
                }
                d.jump(f.top);
                (self.folder, self.page) = (Some(f), Page::Folder);
            }
            Msg::Match(m) => self.matched(d, m),
            Msg::Carried(n, bad) => {
                let said = if n == 1 { tr!("1 arquivo copiado").to_string() } else { tr!("{} arquivos copiados", n) };
                let root = self.folder.as_ref().map(|f| f.top);
                self.start(d);
                if let (Some(f), Some(t)) = (&mut self.folder, root) {
                    f.top = t;
                }
                if bad.is_empty() {
                    d.say(said);
                } else {
                    let t = if bad.len() == 1 { tr!("1 item não foi copiado").to_string() } else { tr!("{} itens não foram copiados", bad.len()) };
                    let mut body = bad.iter().take(5).map(|(p, e)| format!("{}: {e}", p.display())).collect::<Vec<_>>().join("\n");
                    if bad.len() > 5 {
                        body += &format!("\n{}", tr!("E mais {}", bad.len() - 5));
                    }
                    d.ask(t, body, vec![Reply { text: tr!("Entendi"), tone: Tone::Accent, act: None }])?;
                }
            }
        }
        self.tell(d);
        Ok(())
    }
    /// O resumo embaixo do nome do programa.
    fn tell(&mut self, d: &mut Desk<Self>) {
        d.sub = match (&self.page, &self.texts, &self.folder) {
            (Page::Text, Some(t), _) => match (t.found.hunks.len(), t.now) {
                _ if t.late => tr!("Comparando…").into(),
                (0, _) if t.side[0].lines == t.side[1].lines && t.side[0].enc == t.side[1].enc && (t.raw || t.side.iter().all(|s| s.exact)) => tr!("Os arquivos são iguais").into(),
                (0, _) if t.side[0].lines == t.side[1].lines => tr!("O texto é igual, a codificação muda").into(),
                (0, _) => tr!("Nada muda além do que se ignora").into(),
                (1, _) => tr!("1 diferença").into(),
                (n, Some(i)) => tr!("{} de {} diferenças", i + 1, n),
                (n, _) => tr!("{} diferenças", n),
            },
            (Page::Folder, _, Some(f)) => {
                let n = f.report.pairs.len() - f.count(Filter::Same);
                let mut s = match n {
                    0 => tr!("As pastas são iguais").to_string(),
                    1 => tr!("1 diferença").into(),
                    n => tr!("{} diferenças", n),
                };
                if f.report.links > 0 {
                    s += &format!("  ·  {}", if f.report.links == 1 { tr!("1 atalho não seguido").to_string() } else { tr!("{} atalhos não seguidos", f.report.links) });
                }
                s
            }
            _ => String::new(),
        };
        d.paint();
    }

    // ---- texto -------------------------------------------------------------------------------

    /// Compara de novo depois de mudar algo: na hora se é pequeno, em outra thread se não é.
    fn rematch(&mut self, d: &mut Desk<Self>) {
        let how = self.rules;
        let Some(t) = &mut self.texts else { return };
        let (a, b) = (&t.side[0].lines, &t.side[1].lines);
        if a.len() + b.len() <= QUICK {
            let m = text::compare(a, b, how);
            return self.matched(d, m);
        }
        t.late = true;
        let (a, b) = (a.clone(), b.clone());
        self.spawn(d, "", move |_, _| Msg::Match(text::compare(&a, &b, how)));
        self.tell(d);
    }
    fn matched(&mut self, d: &mut Desk<Self>, m: Match) {
        let Some(t) = &mut self.texts else { return };
        (t.found, t.late) = (m, false);
        t.marks.clear();
        t.paras.clear();
        for s in &mut t.side {
            s.end = text::main_end(&s.lines);
        }
        // Depois de levar um trecho, o seguinte toma o lugar dele.
        let n = t.found.hunks.len();
        t.now = t.now.filter(|_| n > 0).map(|i| i.min(n - 1));
        self.tell(d);
    }
    /// Vai a um trecho, com um pouco do que vem antes dele à vista.
    fn go(&mut self, d: &mut Desk<Self>, n: usize, soft: bool) -> Result<()> {
        let Some(s) = self.texts.as_ref().and_then(|t| t.found.spots.get(n)).cloned() else { return Ok(()) };
        let h = self.pane(d.size).h;
        let y = s.start as f32 * LINE;
        let now = d.unrolled();
        if y < now + LINE || (s.end as f32 * LINE).min(y + h * 0.6) > now + h - LINE {
            let to = (y - h * 0.3).max(0.0);
            if soft {
                let on = d.theme.motion.sink();
                d.scroll_to(to, on)?;
            } else {
                d.jump(to);
            }
        }
        // Numa linha comprida, anda também para o lado até o que muda.
        let (a, b) = self.marks(s.start);
        let (cell, wide) = (self.cell, self.texts.as_ref().map_or(0.0, |t| view::room(self.pane(d.size).w, t, self.cell)));
        if let Some(t) = &mut self.texts {
            let r = t.found.rows[s.start];
            let col = |i: usize, id: u32, m: &[Range<usize>]| m.first().map(|m| t.side[i].lines[id as usize].text[..m.start].chars().count() as f32 * cell);
            if let Some(x) = [col(0, r.a, &a), col(1, r.b, &b)].into_iter().flatten().reduce(f32::min) {
                if x < t.x || x > t.x + wide - 24.0 {
                    t.x = if x < wide - 24.0 { 0.0 } else { x - wide * 0.3 };
                }
            }
            t.now = Some(n);
        }
        self.tell(d);
        Ok(())
    }
    fn step(&mut self, d: &mut Desk<Self>, on: bool) -> Result<()> {
        let Some(t) = &self.texts else { return Ok(()) };
        let n = t.found.hunks.len();
        if n == 0 {
            return Ok(());
        }
        let top = (d.unrolled() / LINE) as usize;
        let to = match (t.now, on) {
            (Some(i), true) if i + 1 < n => i + 1,
            (Some(i), false) if i > 0 => i - 1,
            (Some(i), _) => {
                d.say(if on { tr!("Esta é a última diferença") } else { tr!("Esta é a primeira diferença") });
                i
            }
            (None, true) => t.found.spots.iter().position(|s| s.start >= top).unwrap_or(n - 1),
            (None, false) => t.found.spots.iter().rposition(|s| s.start < top).unwrap_or(0),
        };
        self.go(d, to, true)
    }
    fn pull(&mut self, d: &mut Desk<Self>, which: Range<usize>, right: bool) {
        let how = self.rules;
        let Some(t) = self.texts.as_mut().filter(|t| !t.late) else { return };
        let to = right as usize;
        if !t.side[to].exact {
            return d.say(tr!("Este arquivo tem partes que não daria para gravar de volta"));
        }
        // Do fim para o começo: assim o lugar dos outros não muda.
        let edits: Vec<Edit> = which.clone().rev().filter_map(|n| t.edit(n, right, how)).collect();
        if edits.is_empty() {
            return;
        }
        t.apply(to, edits);
        t.now = Some(which.start);
        self.rematch(d);
    }
    fn dirty(&self) -> bool {
        self.texts.as_ref().is_some_and(|t| t.dirty(0) || t.dirty(1))
    }
    /// Grava os lados que mudaram. `false` se parou para perguntar ou não conseguiu.
    fn save(&mut self, d: &mut Desk<Self>) -> Result<bool> {
        let Some(t) = &mut self.texts else { return Ok(true) };
        let mut n = 0;
        for i in 0..2 {
            if t.ver[i] == t.saved[i] {
                continue;
            }
            let s = &mut t.side[i];
            let who = name(&s.path);
            let plain = || Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None };
            if !t.force[i] && file::stamp(&s.path) != Some(s.stamp) {
                d.ask(tr!("{} mudou fora daqui", who), tr!("Outro programa gravou ou apagou este arquivo depois que ele foi aberto. Guardar agora passa por cima."), vec![Reply { text: tr!("Guardar por cima"), tone: Tone::Red, act: Some(Act::Force(i)) }, plain()])?;
                return Ok(false);
            }
            let Some(b) = text::encode(&text::join(&s.lines), s.enc) else {
                d.ask(tr!("Guardar {} em UTF-8?", who), tr!("Ele está em {}, que não tem todos os sinais do que você trouxe.", s.enc.name()), vec![Reply { text: tr!("Guardar em UTF-8"), tone: Tone::Accent, act: Some(Act::Utf8(i)) }, plain()])?;
                return Ok(false);
            };
            if !s.path.parent().is_some_and(may) {
                d.say(tr!("Na versão de teste só se grava em pasta temporária"));
                return Ok(false);
            }
            match file::write(&s.path, &b) {
                Ok(at) => (s.stamp, t.saved[i], t.force[i], n) = (at, t.ver[i], false, n + 1),
                Err(e) => {
                    d.ask(tr!("Não foi possível guardar {}", who), e, vec![Reply { text: tr!("Entendi"), tone: Tone::Accent, act: None }])?;
                    return Ok(false);
                }
            }
        }
        if n > 0 {
            d.say(tr!("Guardado"));
            if let Some(f) = self.folder.as_mut().filter(|_| self.inner.is_some()) {
                f.stale = true;
            }
        }
        d.paint();
        Ok(true)
    }
    /// Faz o que se pediu, ou pergunta antes o que fazer com o que mudou.
    fn leave(&mut self, d: &mut Desk<Self>, then: Then) -> Result<()> {
        self.then = then;
        if !matches!(self.page, Page::Text) || !self.dirty() {
            return self.after(d);
        }
        let t = self.texts.as_ref().unwrap();
        let who = (0..2).filter(|i| t.dirty(*i)).map(|i| name(&t.side[i].path)).collect::<Vec<_>>();
        let body = if who.len() == 2 { tr!("Os dois lados mudaram: {} e {}.", who[0], who[1]) } else { tr!("O que você trouxe para {} ainda não foi gravado.", who[0]) };
        d.ask(tr!("Guardar o que mudou?"), body, vec![Reply { text: tr!("Guardar"), tone: Tone::Accent, act: Some(Act::Save) }, Reply { text: tr!("Não guardar"), tone: Tone::Plain, act: Some(Act::Discard) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }])
    }
    fn after(&mut self, d: &mut Desk<Self>) -> Result<()> {
        match std::mem::replace(&mut self.then, Then::Stay) {
            Then::Stay => {}
            Then::Quit => {
                self.texts = None;
                d.quit();
            }
            Then::Again => self.start(d),
            Then::Back => {
                self.halt();
                self.inner = None;
                (self.texts, self.look, self.bytes) = (None, None, None);
                match &mut self.folder {
                    Some(f) => {
                        self.page = Page::Folder;
                        d.jump(f.top);
                        if f.stale {
                            self.start(d);
                        }
                    }
                    None => self.page = Page::Home,
                }
            }
            Then::Home => {
                self.halt();
                (self.inner, self.folder, self.texts, self.look, self.bytes) = (None, None, None, None, None);
                self.at = [None, None];
                self.wrong.clear();
                self.page = Page::Home;
            }
        }
        self.tell(d);
        Ok(())
    }

    // ---- pastas ------------------------------------------------------------------------------

    fn hop(&mut self, d: &mut Desk<Self>, to: usize, shift: bool, ctrl: bool) {
        let Some(f) = &mut self.folder else { return };
        if f.list.is_empty() {
            return;
        }
        let to = to.min(f.list.len() - 1);
        f.at = to;
        if shift {
            f.picked = f.list[f.from.min(to)..=f.from.max(to)].iter().copied().collect();
        } else {
            f.from = to;
            let i = f.list[to];
            if !ctrl {
                f.picked = HashSet::from([i]);
            } else if !f.picked.remove(&i) {
                f.picked.insert(i);
            }
        }
        let (y, h, now) = (to as f32 * ITEM, self.pane(d.size).h, d.unrolled());
        if y < now {
            d.jump(y);
        } else if y + ITEM > now + h {
            d.jump(y + ITEM - h);
        }
        d.paint();
    }
    fn open(&mut self, d: &mut Desk<Self>) {
        let Some(f) = &mut self.folder else { return };
        let Some(p) = f.list.get(f.at).map(|i| &f.report.pairs[*i]) else { return };
        if !p.files() {
            return d.say(match p.how {
                How::Left => tr!("Só existe na esquerda: não há com o que comparar"),
                How::Right => tr!("Só existe na direita: não há com o que comparar"),
                _ => tr!("Só dois arquivos se abrem lado a lado"),
            });
        }
        f.top = d.unrolled();
        self.inner = Some([f.root[0].join(&p.rel), f.root[1].join(&p.rel)]);
        self.start(d);
    }
    fn carry(&mut self, d: &mut Desk<Self>, right: bool) -> Result<()> {
        let Some(f) = &self.folder else { return Ok(()) };
        let v = f.going(right);
        let (n, over) = (v.len(), v.iter().filter(|p| p.at[right as usize].is_some()).count());
        if n == 0 {
            d.say(if right { tr!("Nada do que se escolheu vai para a direita") } else { tr!("Nada do que se escolheu vai para a esquerda") });
            return Ok(());
        }
        let to = self.path_of(&f.root[right as usize]);
        let t = match (n, v[0].rel.file_name()) {
            (1, Some(name)) => tr!("Copiar {}?", name.to_string_lossy()),
            _ => tr!("Copiar {} itens?", n),
        };
        let mut body = tr!("Vai para {}.", to);
        body += &match over {
            0 => tr!(" Nada é substituído.").to_string(),
            1 => tr!(" O arquivo que está lá vai para a Lixeira.").into(),
            k => tr!(" {} arquivos que estão lá vão para a Lixeira.", k),
        };
        d.ask(t, body, vec![Reply { text: tr!("Copiar"), tone: Tone::Accent, act: Some(Act::CarryNow(right)) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }])
    }
    fn carry_now(&mut self, d: &mut Desk<Self>, right: bool) {
        let Some(f) = &mut self.folder else { return };
        f.top = d.unrolled();
        let v: Vec<(PathBuf, Option<Meta>)> = f.going(right).into_iter().map(|p| (p.rel.clone(), p.at[right as usize])).collect();
        let (from, to) = (f.root[!right as usize].clone(), f.root[right as usize].clone());
        if !may(&to) {
            return d.say(tr!("Na versão de teste só se grava em pasta temporária"));
        }
        let hwnd = d.hwnd.0 as isize;
        self.page = Page::Wait;
        self.spawn(d, tr!("Copiando…"), move |stop, seen| {
            let (mut n, mut bad) = (0, vec![]);
            for (rel, was) in v {
                match tree::carry(&from, &to, &rel, was, &|p| recycle(p, hwnd), stop) {
                    Ok(k) => n += k as usize,
                    Err(e) => bad.push((rel, e)),
                }
                seen.fetch_add(1, Ordering::Relaxed);
            }
            Msg::Carried(n, bad)
        });
        self.tell(d);
    }

    // ---- onde fica cada coisa ----------------------------------------------------------------

    /// O caminho para mostrar; o do exemplo não mostra onde fica a pasta temporária.
    fn path_of(&self, p: &Path) -> String {
        #[cfg(debug_assertions)]
        if let Ok(r) = p.strip_prefix(demo::base()) {
            return format!("C:\\Exemplo\\{}", r.display()).trim_end_matches('\\').into();
        }
        p.display().to_string()
    }
    fn card(&self, (w, h): (f32, f32)) -> Rect {
        let y = BAR + HEAD + 10.0 + if matches!(self.page, Page::Folder) { 40.0 } else { 0.0 };
        rect(PAD, y, w - 2.0 * PAD, h - y - PAD)
    }
    /// A parte que rola.
    fn pane(&self, size: (f32, f32)) -> Rect {
        let c = self.card(size);
        match self.page {
            Page::Text => rect(c.x + 1.0, c.y + 1.0, c.w - 2.0 - MAP, c.h - 2.0),
            _ => rect(c.x + 1.0, c.y + 1.0, c.w - 2.0, c.h - 2.0 - FOOT),
        }
    }
    fn tall(&self) -> f32 {
        match (&self.page, &self.texts, &self.folder) {
            (Page::Text, Some(t), _) => t.found.rows.len() as f32 * LINE + 8.0,
            (Page::Folder, _, Some(f)) => f.list.len() as f32 * ITEM,
            _ => 0.0,
        }
    }
    /// Quanto dá para andar para o lado.
    fn far(&self, size: (f32, f32)) -> f32 {
        let Some(t) = &self.texts else { return 0.0 };
        (t.cols as f32 * self.cell + 30.0 - view::room(self.pane(size).w, t, self.cell)).max(0.0)
    }
    fn sideways(&mut self, d: &mut Desk<Self>, by: f32) {
        let far = self.far(d.size);
        if let Some(t) = &mut self.texts {
            t.x = (t.x + by).clamp(0.0, far);
        }
        d.paint();
    }
    fn set(&mut self, d: &mut Desk<Self>, i: usize, p: PathBuf) {
        self.at[i] = Some(p);
        self.wrong.clear();
        (self.inner, self.folder) = (None, None);
        self.page = Page::Home;
        if self.at.iter().all(Option::is_some) {
            self.start(d);
        }
        self.tell(d);
    }
}
fn name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}
fn given() -> Vec<PathBuf> {
    std::env::args_os().skip(1).filter(|a| !a.to_string_lossy().starts_with("--")).map(PathBuf::from).filter(|p| p.exists()).take(2).map(|p| std::path::absolute(&p).unwrap_or(p)).collect()
}

impl Program for Compare {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothCompare", name: "Comparar", folder: if cfg!(debug_assertions) { "Smooth Compare Teste" } else { "Smooth Compare" }, icon: '\u{E89A}', size: (1080.0, 700.0), min: (620.0, 460.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let g = d.gfx.shared.clone();
        let kind = g.kind(if g.has_family("Cascadia Mono") { "Cascadia Mono" } else { "Consolas" }, 12.5, 400, false, LINE)?;
        let cell = g.para(&kind, "0000000000", 1e5, 0.0)?.width / 10.0;
        let (tx, rx) = channel();
        let on = |k: &str, or: bool| d.saved(k).map_or(or, |v| v == "1");
        // O fim de linha não se vê: por si só, não conta como diferença até a pessoa pedir.
        let rules = Rules { space: on("espacos", false), case: on("caixa", false), end: on("fim", true) };
        let none = rect(0.0, 0.0, 1.0, 1.0);
        let mut s = Compare {
            at: [None, None],
            page: Page::Home,
            wrong: String::new(),
            rules,
            texts: None,
            folder: None,
            look: None,
            bytes: None,
            inner: None,
            then: Then::Stay,
            deep: on("conteudo", false),
            over: on("sobrepostas", false),
            split: 0.5,
            map: none,
            canvas: none,
            top: 0.0,
            glide: 0,
            kind,
            cell,
            work: None,
            turn: 0,
            tx,
            rx,
        };
        win::accept(d.hwnd);
        d.wide = true;
        for (i, p) in given().into_iter().enumerate() {
            s.at[i] = Some(p);
        }
        #[cfg(debug_assertions)]
        if let Some(a) = std::env::args().find_map(|a| a.strip_prefix("--exemplo").map(|s| s.trim_start_matches('=').to_string())) {
            s.at = demo::make(&a).map(Some);
        }
        s.start(d);
        Ok(s)
    }
    fn placed(&mut self, d: &mut Desk<Self>, _: bool) -> Result<()> {
        d.free = 250.0;
        Ok(())
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        if matches!(self.page, Page::Text) && self.dirty() {
            let _ = self.leave(d, Then::Quit);
            return false;
        }
        self.halt();
        true
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        [("espacos", self.rules.space), ("caixa", self.rules.case), ("fim", self.rules.end), ("conteudo", self.deep), ("sobrepostas", self.over)].map(|(k, v)| (k, (v as u8).to_string())).to_vec()
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        self.paint(p, ui);
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        // Numa janela que cresceu, o que cabe inteiro volta ao começo.
        let far = self.far(size);
        if let Some(t) = &mut self.texts {
            t.x = t.x.min(far);
        }
        matches!(self.page, Page::Text | Page::Folder).then(|| (self.pane(size), self.tall()))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        match self.page {
            Page::Text => self.paint_text(p, ui),
            Page::Folder => self.paint_items(p, ui),
            _ => {}
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), _: bool) -> Result<()> {
        match a {
            Act::Map => {
                let h = self.pane(d.size).h;
                let y = (at.1 - self.map.y) / self.map.h * self.tall() - h / 2.0;
                d.scroll_to(y, None)?;
                self.top = d.unrolled();
            }
            Act::Split => self.split = ((at.0 - self.canvas.x) / self.canvas.w).clamp(0.0, 1.0),
            _ => {}
        }
        d.paint();
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        d.paint();
        match a {
            Act::Choose(i, folder) => d.modal(
                move |h| if folder { pick::dir(h) } else { pick::open(h, &[(tr!("Todos os arquivos"), "*.*")]).into_iter().next() },
                move |s, d, p| {
                    if let Some(p) = p {
                        s.set(d, i, p);
                    }
                    Ok(())
                },
            ),
            Act::Home => return self.leave(d, Then::Home),
            Act::Back => return self.leave(d, Then::Back),
            Act::Stop => {
                let copying = self.folder.is_some() && self.inner.is_none();
                if let Some(w) = self.work.as_ref().filter(|_| copying) {
                    // A cópia para entre um arquivo e outro, e diz o que ficou por copiar.
                    w.stop.store(true, Ordering::Relaxed);
                    if w.text == tr!("Copiando…") {
                        return Ok(());
                    }
                }
                return self.leave(d, if self.folder.is_some() { Then::Back } else { Then::Home });
            }
            Act::Swap => {
                self.at.swap(0, 1);
                if let Some(p) = &mut self.inner {
                    p.swap(0, 1);
                    // A pasta em volta também troca.
                    if let Some(f) = &mut self.folder {
                        f.stale = true;
                    }
                }
                match (&self.page, &mut self.texts, &mut self.look) {
                    (Page::Text, Some(t), _) => {
                        t.swap();
                        self.rematch(d);
                    }
                    (Page::Pics, _, Some(l)) => {
                        l.bmp.swap(0, 1);
                        l.size.swap(0, 1);
                    }
                    (Page::Home, ..) => {}
                    _ => self.start(d),
                }
            }
            Act::Again => return self.leave(d, Then::Again),
            Act::More => {
                let mut v = vec![];
                if let (Page::Text, Some(t)) = (&self.page, &self.texts) {
                    let some = !t.found.hunks.is_empty() && !t.late;
                    let tick = |on: bool| if on { '\u{E73E}' } else { ' ' };
                    v.extend([
                        item(tick(self.rules.space), tr!("Ignorar espaços"), "", Act::Space, true),
                        item(tick(self.rules.case), tr!("Ignorar maiúsculas"), "", Act::Case, true),
                        item(tick(self.rules.end), tr!("Ignorar fim de linha"), "", Act::End, true),
                        Row::Line,
                        item('\u{E72A}', tr!("Levar tudo para a direita"), "", Act::PullAll(true), some),
                        item('\u{E72B}', tr!("Levar tudo para a esquerda"), "", Act::PullAll(false), some),
                        item('\u{E7A6}', tr!("Refazer"), "Ctrl+Y", Act::Redo, !t.redo.is_empty()),
                        Row::Line,
                    ]);
                }
                v.extend([item('\u{E8AB}', tr!("Trocar os lados"), "", Act::Swap, true), item('\u{E72C}', tr!("Comparar de novo"), "F5", Act::Again, !matches!(self.page, Page::Home)), item('\u{E710}', tr!("Comparar outros"), "Ctrl+N", Act::Home, true)]);
                return d.menu((d.size.0 - 120.0, BAR - 6.0), &v);
            }
            Act::Head(i) => {
                let x = if i == 0 { PAD } else { d.size.0 / 2.0 + 20.0 };
                return d.menu((x, BAR + HEAD + 6.0), &[item('\u{E8E5}', tr!("Trocar por outro arquivo"), "", Act::Choose(i, false), true), item('\u{E8B7}', tr!("Trocar por outra pasta"), "", Act::Choose(i, true), true), Row::Line, item('\u{EC50}', tr!("Mostrar na pasta"), "", Act::Reveal(i), self.pair()[i].is_some())]);
            }
            Act::Reveal(i) => {
                if let Some(p) = self.pair()[i].clone() {
                    if ops::pretend() { d.say(tr!("Na versão de teste nada sai daqui: {}", self.path_of(&p))) } else { ops::reveal(&p) }
                }
            }
            Act::Step(on) => return self.step(d, on),
            Act::Here(n) => {
                if let Some(t) = &mut self.texts {
                    t.now = Some(n);
                }
                self.tell(d);
            }
            Act::Pull(n, right) => self.pull(d, n..n + 1, right),
            Act::PullAll(right) => {
                let n = self.texts.as_ref().map_or(0, |t| t.found.hunks.len());
                self.pull(d, 0..n, right);
            }
            Act::CopyText(i) => {
                if let Some((t, h)) = self.texts.as_ref().and_then(|t| Some((t, t.found.hunks.get(t.now?)?))) {
                    let s = text::join(&t.side[i].lines[if i == 0 { h.a.clone() } else { h.b.clone() }]);
                    d.say(if ops::put_text(d.hwnd, &s).is_ok() { tr!("Copiado") } else { tr!("Não foi possível copiar") });
                }
            }
            Act::Undo | Act::Redo => {
                let done = self.texts.as_mut().filter(|t| !t.late).is_some_and(|t| if a == Act::Undo { t.undo() } else { t.redo() });
                if done {
                    self.rematch(d);
                } else if a == Act::Undo {
                    d.say(tr!("Nada para desfazer"));
                }
            }
            Act::Force(i) | Act::Utf8(i) => {
                if let Some(t) = &mut self.texts {
                    if a == Act::Utf8(i) { t.side[i].enc = Enc::Utf8 } else { t.force[i] = true }
                }
                return self.act(d, Act::Save);
            }
            Act::Save => {
                if self.save(d)? {
                    return self.after(d);
                }
            }
            Act::Discard => {
                if let Some(t) = &mut self.texts {
                    t.saved = t.ver;
                }
                return self.after(d);
            }
            Act::Space | Act::Case | Act::End => {
                let r = &mut self.rules;
                let b = match a {
                    Act::Space => &mut r.space,
                    Act::Case => &mut r.case,
                    _ => &mut r.end,
                };
                *b = !*b;
                d.store();
                self.rematch(d);
            }
            Act::Filter(f) => {
                if let Some(o) = &mut self.folder {
                    o.show = f;
                    o.sift();
                }
                d.jump(0.0);
            }
            Act::Pick(n) => self.hop(d, n, win::held(VK_SHIFT), win::held(VK_CONTROL)),
            Act::Open => self.open(d),
            Act::Carry(right) => return self.carry(d, right),
            Act::CarryNow(right) => self.carry_now(d, right),
            Act::Deep => {
                self.deep = !self.deep;
                d.store();
                if let Some(f) = &mut self.folder {
                    f.top = d.unrolled();
                }
                self.start(d);
            }
            Act::Over(on) => {
                self.over = on;
                d.store();
            }
            Act::Map | Act::Split => {}
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => {
                while let Ok((id, m)) = self.rx.try_recv() {
                    if self.work.as_ref().is_some_and(|w| w.id == id) {
                        self.work = None;
                        d.stop(PULSE);
                        self.receive(d, m)?;
                    }
                }
                d.paint();
            }
            Ev::Timer(PULSE) => d.paint(),
            Ev::Scrolled => {
                self.glide = 40;
                d.timer(GLIDE, 16);
            }
            // O mapa acompanha a rolagem até ela parar.
            Ev::Timer(GLIDE) => {
                self.glide = self.glide.saturating_sub(1);
                if self.glide == 0 {
                    d.stop(GLIDE);
                }
                if matches!(self.page, Page::Text) && self.top != d.unrolled() {
                    self.top = d.unrolled();
                    d.paint();
                }
            }
            Ev::Drop => {
                let v: Vec<PathBuf> = win::dropped().into_iter().take(2).collect();
                if self.dirty() {
                    d.say(tr!("Guarde o que mudou antes de comparar outros"));
                } else if let [a, b] = &v[..] {
                    self.at = [Some(a.clone()), None];
                    self.set(d, 1, b.clone());
                } else if let [a] = &v[..] {
                    // Um só completa o que falta; com os dois já escolhidos, começa outra comparação.
                    let i = match &self.at {
                        [None, _] => 0,
                        [_, None] => 1,
                        _ => {
                            self.at = [None, None];
                            0
                        }
                    };
                    self.set(d, i, a.clone());
                }
            }
            Ev::Wheel(n, ..) if matches!(self.page, Page::Text) => self.sideways(d, -n as f32 / 120.0 * 60.0),
            Ev::Double(..) if matches!(self.page, Page::Folder) => {
                let (r, m) = (self.pane(d.size), d.mouse.unwrap_or((-1.0, -1.0)));
                if r.contains(m.0, m.1) {
                    self.open(d);
                }
            }
            Ev::Right(x, y) => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                let r = self.pane(d.size);
                if !r.contains(at.0, at.1) {
                    return Ok(());
                }
                let y = at.1 - r.y + d.unrolled();
                match (&self.page, &mut self.texts, &self.folder) {
                    (Page::Text, Some(t), _) => {
                        let Some(h) = t.found.rows.get((y / LINE) as usize).map(|r| r.hunk).filter(|h| *h != text::NONE) else { return Ok(()) };
                        let (h, on) = (h as usize, !t.late);
                        t.now = Some(h);
                        self.tell(d);
                        return d.menu(
                            at,
                            &[
                                item('\u{E72A}', tr!("Levar para a direita"), "Alt+→", Act::Pull(h, true), on),
                                item('\u{E72B}', tr!("Levar para a esquerda"), "Alt+←", Act::Pull(h, false), on),
                                Row::Line,
                                item('\u{E8C8}', tr!("Copiar o texto da esquerda"), "", Act::CopyText(0), on),
                                item('\u{E8C8}', tr!("Copiar o texto da direita"), "", Act::CopyText(1), on),
                            ],
                        );
                    }
                    (Page::Folder, _, Some(f)) => {
                        let n = (y / ITEM) as usize;
                        let Some(i) = f.list.get(n).copied() else { return Ok(()) };
                        if !f.picked.contains(&i) {
                            self.hop(d, n, false, false);
                        }
                        let Some(f) = &self.folder else { return Ok(()) };
                        let (r, l) = (!f.going(true).is_empty(), !f.going(false).is_empty());
                        return d.menu(at, &[item('\u{E89A}', tr!("Comparar os dois"), "Enter", Act::Open, f.report.pairs[i].files()), Row::Line, item('\u{E72A}', tr!("Copiar para a direita"), "Alt+→", Act::Carry(true), r), item('\u{E72B}', tr!("Copiar para a esquerda"), "Alt+←", Act::Carry(false), l)]);
                    }
                    _ => {}
                }
            }
            Ev::Key(k) => return self.key(d, VIRTUAL_KEY(k)),
            _ => {}
        }
        Ok(())
    }
}
impl Compare {
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        d.paint();
        let (ctrl, shift, alt) = (win::held(VK_CONTROL), win::held(VK_SHIFT), win::held(VK_MENU));
        match k {
            VK_ESCAPE => {
                return match self.page {
                    Page::Home => Ok(()),
                    Page::Wait => self.act(d, Act::Stop),
                    _ => self.act(d, if self.inner.is_some() { Act::Back } else { Act::Home }),
                }
            }
            VK_F5 if !matches!(self.page, Page::Home | Page::Wait) => return self.act(d, Act::Again),
            VK_N | VK_O if ctrl => return self.act(d, Act::Home),
            _ => {}
        }
        match self.page {
            Page::Text => {
                let h = self.pane(d.size).h;
                let on = d.theme.motion.sink();
                let now = self.texts.as_ref().and_then(|t| t.now);
                let y = d.unrolled();
                match k {
                    VK_F8 => return self.step(d, !shift),
                    VK_UP | VK_DOWN if alt => return self.step(d, k == VK_DOWN),
                    VK_LEFT | VK_RIGHT if alt => {
                        if let Some(n) = now {
                            return self.act(d, Act::Pull(n, k == VK_RIGHT));
                        }
                    }
                    VK_S if ctrl => return self.act(d, Act::Save),
                    VK_Z if ctrl => return self.act(d, if shift { Act::Redo } else { Act::Undo }),
                    VK_Y if ctrl => return self.act(d, Act::Redo),
                    VK_UP => return d.scroll_to(y - LINE * 3.0, on),
                    VK_DOWN => return d.scroll_to(y + LINE * 3.0, on),
                    VK_PRIOR => return d.scroll_to(y - h + LINE * 2.0, on),
                    VK_NEXT | VK_SPACE => return d.scroll_to(y + h - LINE * 2.0, on),
                    VK_HOME => return d.scroll_to(0.0, on),
                    VK_END => return d.scroll_to(self.tall(), on),
                    VK_LEFT => self.sideways(d, -60.0),
                    VK_RIGHT => self.sideways(d, 60.0),
                    _ => {}
                }
            }
            Page::Folder => {
                let Some(f) = &mut self.folder else { return Ok(()) };
                let (at, page) = (f.at, 10);
                match k {
                    VK_LEFT | VK_RIGHT if alt => return self.act(d, Act::Carry(k == VK_RIGHT)),
                    VK_A if ctrl => f.picked = f.list.iter().copied().collect(),
                    VK_RETURN => return self.act(d, Act::Open),
                    VK_UP => self.hop(d, at.saturating_sub(1), shift, false),
                    VK_DOWN => self.hop(d, at + 1, shift, false),
                    VK_PRIOR => self.hop(d, at.saturating_sub(page), shift, false),
                    VK_NEXT => self.hop(d, at + page, shift, false),
                    VK_HOME => self.hop(d, 0, shift, false),
                    VK_END => self.hop(d, usize::MAX, shift, false),
                    VK_TAB => {
                        let n = Filter::ALL.iter().position(|x| *x == f.show).unwrap_or(0);
                        return self.act(d, Act::Filter(Filter::ALL[(n + if shift { 4 } else { 1 }) % 5]));
                    }
                    _ => {}
                }
            }
            Page::Pics => match k {
                VK_TAB | VK_SPACE => return self.act(d, Act::Over(!self.over)),
                VK_LEFT => self.split = (self.split - 0.02).max(0.0),
                VK_RIGHT => self.split = (self.split + 0.02).min(1.0),
                _ => {}
            },
            _ => {}
        }
        Ok(())
    }
}
fn main() {
    shell::run::<Compare>();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn side(s: &str) -> Side {
        let lines = text::split(s);
        Side { path: "a.txt".into(), end: text::main_end(&lines), lines, enc: Enc::Utf8, exact: true, stamp: (0, 0) }
    }
    const HOW: Rules = Rules { space: false, case: false, end: true };
    #[test]
    fn levar_desfazer_e_refazer() {
        let (a, b) = ("um\ndois\ntres\nquatro\ncinco\n", "um\n2\ntres\ncinco\nseis\n");
        let mut t = Texts::new([side(a), side(b)], text::compare(&text::split(a), &text::split(b), HOW), false);
        assert_eq!((t.found.hunks.len(), t.cols), (3, 6));
        let one = t.edit(0, true, HOW).unwrap();
        t.apply(1, vec![one]);
        assert_eq!(text::join(&t.side[1].lines), "um\ndois\ntres\ncinco\nseis\n");
        assert!(t.dirty(1) && !t.dirty(0));
        t.found = text::compare(&t.side[0].lines, &t.side[1].lines, HOW);
        let all: Vec<Edit> = (0..t.found.hunks.len()).rev().filter_map(|n| t.edit(n, false, HOW)).collect();
        t.apply(0, all);
        assert_eq!(text::join(&t.side[0].lines), text::join(&t.side[1].lines));
        t.swap();
        assert!(t.undo() && t.undo() && !t.undo() && !t.dirty(0) && !t.dirty(1));
        assert_eq!((text::join(&t.side[1].lines), text::join(&t.side[0].lines)), (a.to_string(), b.to_string()));
        assert!(t.redo() && t.redo() && !t.redo());
        assert_eq!(text::join(&t.side[0].lines), text::join(&t.side[1].lines));
        // Guardado agora, desfazer volta a pedir para guardar.
        t.saved = t.ver;
        assert!(t.undo() && t.dirty(1));
    }
    #[test]
    fn filtros() {
        for h in [How::Same, How::Date, How::Differ, How::Left, How::Right, How::Blind] {
            assert_eq!(Filter::ALL.iter().filter(|f| f.has(h)).count(), 2, "{h:?}");
        }
    }
    #[test]
    fn so_a_pasta_temporaria() {
        assert!(may(&std::env::temp_dir()));
        assert!(!may(Path::new("C:\\")) && !may(Path::new("C:\\nada\\disto")));
    }
}
