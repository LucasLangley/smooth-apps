//! O trabalho pesado, longe da janela: uma thread desenha páginas; outra lê, procura, marca e salva.
use smooth_base::tr;
use crate::doc::{File, Page};
use crate::mark::{self, How};
use crate::sheet::{Bad, Sheets};
use crate::text::{Area, Text};
use smooth_base::pic::Image;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::SystemTime;
use windows::core::{HSTRING, PCWSTR};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Storage::FileSystem::{ReplaceFileW, REPLACEFILE_IGNORE_ACL_ERRORS, REPLACEFILE_IGNORE_MERGE_ERRORS};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::SystemInformation::GetLocalTime;

/// Como as medidas do PDF viram lugares na página que se vê.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geo {
    pub crop: [f64; 4],
    pub turn: u8,
}
impl Geo {
    /// De 0 a 1, da esquerda para a direita e de cima para baixo.
    pub fn show(&self, x: f32, y: f32) -> (f32, f32) {
        let [l, b, r, t] = self.crop;
        let (u, v) = ((x as f64 - l) / (r - l), (t - y as f64) / (t - b));
        let (u, v) = match self.turn % 4 {
            0 => (u, v),
            1 => (1.0 - v, u),
            2 => (1.0 - u, 1.0 - v),
            _ => (v, 1.0 - u),
        };
        (u as f32, v as f32)
    }
    pub fn back(&self, u: f32, v: f32) -> (f32, f32) {
        let (u, v) = (u as f64, v as f64);
        let (u, v) = match self.turn % 4 {
            0 => (u, v),
            1 => (v, 1.0 - u),
            2 => (1.0 - u, 1.0 - v),
            _ => (1.0 - v, u),
        };
        let [l, b, r, t] = self.crop;
        ((l + u * (r - l)) as f32, (t - v * (t - b)) as f32)
    }
    /// Uma faixa do PDF, em esquerda, cima, direita e baixo de 0 a 1.
    pub fn band(&self, a: Area) -> Area {
        let (p, q) = (self.show(a[0], a[1]), self.show(a[2], a[3]));
        [p.0.min(q.0), p.1.min(q.1), p.0.max(q.0), p.1.max(q.1)]
    }
    fn unband(&self, a: Area) -> Area {
        let (p, q) = (self.back(a[0], a[1]), self.back(a[2], a[3]));
        [p.0.min(q.0), p.1.min(q.1), p.0.max(q.0), p.1.max(q.1)]
    }
}
#[derive(Clone, Debug)]
pub struct Hit {
    pub page: usize,
    pub bands: Vec<Area>,
}
pub type Marks = Vec<(u32, Vec<Area>)>;
pub enum Ask {
    Open(PathBuf, String),
    Text(usize),
    Find(u32, String),
    Mark { page: usize, how: How, color: [f32; 3], bands: Vec<Area>, text: String },
    Unmark(usize, u32),
    Undo(bool),
    /// `None`: no mesmo lugar.
    Save(Option<PathBuf>),
}
pub struct Opened {
    pub sizes: Vec<(f32, f32)>,
    pub geo: Vec<Geo>,
    /// Se dá para guardar marcas neste arquivo.
    pub open: bool,
    pub bytes: usize,
}
pub enum Tell {
    Opened(Opened),
    /// Pede senha; `true` se a que veio não serviu.
    Locked(bool),
    Failed(String),
    Text(usize, Arc<Text>, Marks),
    /// De qual busca, o que achou, quantas páginas já leu.
    Hits(u32, Vec<Hit>, usize),
    /// As páginas que mudaram, se falta salvar, se dá para desfazer e refazer.
    Changed(Vec<(usize, Marks)>, bool, bool, bool),
    Saved(Result<PathBuf, String>),
    Image(Want, Image),
    Printed(Result<(), String>),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Want {
    pub page: usize,
    pub wide: u32,
    pub night: bool,
    /// Quartos de volta a mais, pedidos pela pessoa.
    pub spin: u8,
    /// Conta as mudanças do arquivo nesta página.
    pub turn: u32,
    pub small: bool,
}
#[derive(Default)]
struct Easel {
    data: Option<(Arc<Vec<u8>>, String)>,
    fresh: bool,
    want: Vec<Want>,
    doing: Option<Want>,
    quit: bool,
}
type Shared = Arc<(Mutex<Easel>, Condvar)>;
pub struct Work {
    ask: Sender<Ask>,
    easel: Shared,
    pub tell: Receiver<Tell>,
    /// Para a impressão, que tem a sua própria thread.
    pub back: Sender<Tell>,
}
impl Drop for Work {
    fn drop(&mut self) {
        self.easel.0.lock().unwrap().quit = true;
        self.easel.1.notify_all();
    }
}
impl Work {
    pub fn new(bell: impl Fn() + Send + Sync + Clone + 'static) -> Work {
        let (ask, asks) = channel();
        let (back, tell) = channel();
        let easel = Shared::default();
        let (e, t, b) = (easel.clone(), back.clone(), bell.clone());
        std::thread::spawn(move || draw(e, t, b));
        let (e, t) = (easel.clone(), back.clone());
        std::thread::spawn(move || Desk::new(e, t, bell).run(asks));
        Work { ask, easel, tell, back }
    }
    pub fn ask(&self, a: Ask) {
        let _ = self.ask.send(a);
    }
    /// O que falta desenhar, do mais urgente para o menos.
    pub fn want(&self, v: Vec<Want>) {
        let mut e = self.easel.0.lock().unwrap();
        let doing = e.doing;
        e.want = v.into_iter().filter(|w| Some(*w) != doing).collect();
        self.easel.1.notify_one();
    }
    pub fn data(&self) -> Option<(Arc<Vec<u8>>, String)> {
        self.easel.0.lock().unwrap().data.clone()
    }
}
fn com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}
fn draw(e: Shared, tell: Sender<Tell>, bell: impl Fn()) {
    com();
    let mut sheets: Option<Sheets> = None;
    loop {
        let (data, w) = {
            let mut g = e.0.lock().unwrap();
            g.doing = None;
            while !g.quit && !g.fresh && g.want.is_empty() {
                g = e.1.wait(g).unwrap();
            }
            if g.quit {
                return;
            }
            let data = if std::mem::take(&mut g.fresh) { g.data.clone() } else { None };
            let w = if g.want.is_empty() { None } else { Some(g.want.remove(0)) };
            g.doing = w;
            (data, w)
        };
        if let Some((b, key)) = data {
            sheets = Sheets::open(&b, &key).ok();
        }
        if let (Some(w), Some(s)) = (w, &sheets) {
            // De lado, o que se pede é a largura já virada.
            let mut wide = w.wide;
            if w.spin % 2 == 1 {
                if let Some(z) = s.size(w.page) {
                    wide = (w.wide as f32 * z.0 / z.1) as u32;
                }
            }
            if let Ok(mut img) = s.draw(w.page, wide.max(1), w.night) {
                for _ in 0..w.spin % 4 {
                    img = img.turn(true);
                }
                let _ = tell.send(Tell::Image(w, img));
                bell();
            }
        }
    }
}

fn stamp(p: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}
fn now() -> String {
    let t = unsafe { GetLocalTime() };
    format!("D:{:04}{:02}{:02}{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}
struct Desk<B: Fn()> {
    easel: Shared,
    tell: Sender<Tell>,
    bell: B,
    path: PathBuf,
    stamp: Option<(SystemTime, u64)>,
    key: String,
    file: Option<File>,
    /// Vazio quando o arquivo não se deixa ler por nós: trancado ou estragado.
    pages: Vec<Page>,
    geo: Vec<Geo>,
    sheets: Option<Sheets>,
    texts: HashMap<usize, Arc<Text>>,
    /// Cada mudança: o que se juntou ao fim e em que página.
    done: Vec<(Vec<u8>, usize)>,
    undone: Vec<(Vec<u8>, usize)>,
    /// Quantas mudanças havia ao salvar; `None` se aquela versão já não existe.
    saved: Option<usize>,
    hunt: Option<(u32, String, usize)>,
}
impl<B: Fn()> Desk<B> {
    fn new(easel: Shared, tell: Sender<Tell>, bell: B) -> Self {
        Desk {
            easel,
            tell,
            bell,
            path: PathBuf::new(),
            stamp: None,
            key: String::new(),
            file: None,
            pages: vec![],
            geo: vec![],
            sheets: None,
            texts: HashMap::new(),
            done: vec![],
            undone: vec![],
            saved: Some(0),
            hunt: None,
        }
    }
    fn say(&self, t: Tell) {
        let _ = self.tell.send(t);
        (self.bell)();
    }
    fn run(mut self, asks: Receiver<Ask>) {
        com();
        loop {
            // Enquanto procura, atende o que chegar entre uma página e outra.
            let a = if self.hunt.is_some() {
                match asks.try_recv() {
                    Ok(a) => Some(a),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => return,
                }
            } else {
                match asks.recv() {
                    Ok(a) => Some(a),
                    Err(_) => return,
                }
            };
            match a {
                Some(Ask::Open(p, key)) => self.open(p, key),
                Some(Ask::Text(i)) => {
                    let t = self.text(i);
                    self.say(Tell::Text(i, t, self.marks(i)));
                }
                Some(Ask::Find(turn, q)) => self.hunt = (!q.trim().is_empty()).then_some((turn, q, 0)),
                Some(Ask::Mark { page, how, color, bands, text }) => {
                    let tail = self.file.as_ref().zip(self.pages.get(page)).and_then(|(f, p)| mark::add(f, p, how, color, &bands, &text, &now()));
                    self.change(tail, page);
                }
                Some(Ask::Unmark(page, id)) => {
                    let tail = self.file.as_ref().zip(self.pages.get(page)).and_then(|(f, p)| mark::remove(f, p, id));
                    self.change(tail, page);
                }
                Some(Ask::Undo(back)) => self.undo(back),
                Some(Ask::Save(to)) => {
                    let r = self.save(to);
                    self.say(Tell::Saved(r));
                    self.changed(vec![]);
                }
                None => self.step(),
            }
        }
    }
    fn open(&mut self, p: PathBuf, key: String) {
        self.hunt = None;
        let b = match std::fs::read(&p) {
            Ok(b) => Arc::new(b),
            Err(e) => {
                return self.say(Tell::Failed(match e.kind() {
                    std::io::ErrorKind::NotFound => tr!("Este arquivo não está mais aqui.").into(),
                    std::io::ErrorKind::PermissionDenied => tr!("O Windows não deixou ler este arquivo.").into(),
                    _ => tr!("Não foi possível ler o arquivo: {}", e),
                }))
            }
        };
        let s = match Sheets::open(&b, &key) {
            Ok(s) => s,
            Err(Bad::Locked) => return self.say(Tell::Locked(!key.is_empty())),
            Err(Bad::Broken) => return self.say(Tell::Failed(tr!("Este arquivo não é um PDF, ou está estragado.").into())),
        };
        let sizes = s.sizes();
        let f = File::open(b.clone());
        self.pages = if f.locked() { vec![] } else { f.pages() };
        if self.pages.len() != sizes.len() {
            self.pages.clear();
        }
        self.geo = if self.pages.is_empty() { sizes.iter().map(|s| Geo { crop: [0.0, 0.0, s.0 as f64, s.1 as f64], turn: 0 }).collect() } else { self.pages.iter().map(|p| Geo { crop: p.crop, turn: p.turn }).collect() };
        (self.stamp, self.path, self.key) = (stamp(&p), p, key);
        self.sheets = Some(s);
        self.texts.clear();
        self.done.clear();
        self.undone.clear();
        self.saved = Some(0);
        let open = !self.pages.is_empty() && f.last.is_some();
        self.file = Some(f);
        self.hand(b.clone());
        self.say(Tell::Opened(Opened { sizes, geo: self.geo.clone(), open, bytes: b.len() }));
    }
    fn hand(&self, b: Arc<Vec<u8>>) {
        let mut e = self.easel.0.lock().unwrap();
        (e.data, e.fresh) = (Some((b, self.key.clone())), true);
        self.easel.1.notify_one();
    }
    fn marks(&self, i: usize) -> Marks {
        self.file.as_ref().zip(self.pages.get(i)).map(|(f, p)| mark::all(f, p)).unwrap_or_default()
    }
    fn text(&mut self, i: usize) -> Arc<Text> {
        if let Some(t) = self.texts.get(&i) {
            return t.clone();
        }
        let mut t = self.file.as_ref().zip(self.pages.get(i)).map(|(f, p)| Text::of(f, p)).unwrap_or_default();
        if !t.good() {
            // Uma foto de papel: lê com o leitor de imagens do Windows.
            t = self.sheets.as_ref().zip(self.geo.get(i)).and_then(|(s, g)| read(s, i, g)).unwrap_or(t);
        }
        let t = Arc::new(t);
        self.texts.insert(i, t.clone());
        t
    }
    fn step(&mut self) {
        let Some((turn, q, i)) = self.hunt.take() else { return };
        if i >= self.geo.len() {
            return;
        }
        let t = self.text(i);
        let v = t.find(&q).into_iter().map(|(a, b)| Hit { page: i, bands: t.bands(a, b) }).filter(|h| !h.bands.is_empty()).collect();
        self.say(Tell::Hits(turn, v, i + 1));
        self.hunt = Some((turn, q, i + 1));
    }
    /// Lê de novo o arquivo que mudou. O texto não muda, só as marcas.
    fn reload(&mut self, b: Vec<u8>, pages: Vec<usize>) {
        let b = Arc::new(b);
        let f = File::open(b.clone());
        self.pages = f.pages();
        self.file = Some(f);
        self.hand(b);
        self.changed(pages);
    }
    fn changed(&self, pages: Vec<usize>) {
        let v = pages.into_iter().map(|i| (i, self.marks(i))).collect();
        self.say(Tell::Changed(v, self.saved != Some(self.done.len()), !self.done.is_empty(), !self.undone.is_empty()));
    }
    fn change(&mut self, tail: Option<Vec<u8>>, page: usize) {
        let (Some(tail), Some(f)) = (tail, &self.file) else { return self.changed(vec![]) };
        let mut b = f.data.to_vec();
        b.extend(&tail);
        if self.saved.is_some_and(|n| n > self.done.len()) {
            self.saved = None;
        }
        self.done.push((tail, page));
        self.undone.clear();
        self.reload(b, vec![page]);
    }
    fn undo(&mut self, back: bool) {
        let Some(x) = (if back { self.done.pop() } else { self.undone.pop() }) else { return };
        let mut b = self.file.as_ref().map(|f| f.data.to_vec()).unwrap_or_default();
        if back {
            b.truncate(b.len() - x.0.len());
        } else {
            b.extend(&x.0);
        }
        let page = x.1;
        if back { &mut self.undone } else { &mut self.done }.push(x);
        self.reload(b, vec![page]);
    }
    fn save(&mut self, to: Option<PathBuf>) -> Result<PathBuf, String> {
        let b = self.file.as_ref().map(|f| f.data.clone()).ok_or(tr!("Não há nada aberto"))?;
        let p = to.unwrap_or_else(|| self.path.clone());
        if p == self.path && stamp(&p).is_some_and(|s| Some(s) != self.stamp) {
            return Err(tr!("O arquivo mudou fora daqui; use Salvar como para não perder nada").into());
        }
        let why = |e: std::io::Error| if e.kind() == std::io::ErrorKind::PermissionDenied { tr!("Não dá para escrever aqui; use Salvar como").to_string() } else { tr!("Não foi possível salvar: {}", e) };
        put(&p, &b).map_err(why)?;
        (self.stamp, self.path) = (stamp(&p), p.clone());
        self.saved = Some(self.done.len());
        Ok(p)
    }
}
/// Escreve ao lado e só então troca: se faltar luz ou espaço no meio, o antigo continua inteiro.
fn put(p: &Path, b: &[u8]) -> std::io::Result<()> {
    if !p.exists() {
        return std::fs::write(p, b);
    }
    let t = p.with_extension(format!("smooth-{}.tmp", std::process::id()));
    let r = std::fs::write(&t, b).and_then(|_| unsafe { ReplaceFileW(&HSTRING::from(p), &HSTRING::from(&*t), PCWSTR::null(), REPLACEFILE_IGNORE_MERGE_ERRORS | REPLACEFILE_IGNORE_ACL_ERRORS, None, None) }.map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xffff)));
    if r.is_err() {
        let _ = std::fs::remove_file(&t);
    }
    r
}
/// O texto de uma página que é só imagem.
fn read(s: &Sheets, i: usize, g: &Geo) -> Option<Text> {
    let e = OcrEngine::TryCreateFromUserProfileLanguages().ok()?;
    let most = OcrEngine::MaxImageDimension().ok()? as f32;
    let z = s.size(i)?;
    let k = (2200.0 / z.0.max(z.1)).min(most / z.0.max(z.1));
    let img = s.draw(i, (z.0 * k) as u32, false).ok()?;
    let go = || -> windows::core::Result<Text> {
        let w = DataWriter::new()?;
        w.WriteBytes(&img.px)?;
        let b = SoftwareBitmap::CreateCopyFromBuffer(&w.DetachBuffer()?, BitmapPixelFormat::Bgra8, img.w as i32, img.h as i32)?;
        let mut t = Text::default();
        for l in e.RecognizeAsync(&b)?.join()?.Lines()? {
            if !t.chars.is_empty() {
                t.gap('\n');
            }
            for (n, w) in l.Words()?.into_iter().enumerate() {
                if n > 0 {
                    t.gap(' ');
                }
                let r = w.BoundingRect()?;
                let (w0, h0) = (img.w as f32, img.h as f32);
                t.push(&w.Text()?.to_string_lossy(), g.unband([r.X / w0, r.Y / h0, (r.X + r.Width) / w0, (r.Y + r.Height) / h0]));
            }
        }
        Ok(t)
    };
    go().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vira_e_desvira() {
        for turn in 0..4 {
            let g = Geo { crop: [10.0, 20.0, 110.0, 220.0], turn };
            let (u, v) = g.show(30.0, 200.0);
            let (x, y) = g.back(u, v);
            assert!((x - 30.0).abs() < 0.01 && (y - 200.0).abs() < 0.01);
        }
        // O canto de cima à esquerda vai para cima à direita com um quarto de volta.
        let (u, v) = Geo { crop: [0.0, 0.0, 100.0, 200.0], turn: 1 }.show(0.0, 200.0);
        assert_eq!((u, v), (1.0, 0.0));
    }
    /// Abre, marca, desfaz, refaz e salva pela mesma porta que a janela usa.
    #[test]
    fn trabalha_e_salva() {
        let dir = std::env::temp_dir().join(format!("smooth-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("Relatório.pdf");
        std::fs::write(&p, crate::mark::tests::sample()).unwrap();
        let w = Work::new(|| {});
        let next = || w.tell.recv_timeout(std::time::Duration::from_secs(20)).unwrap();
        w.ask(Ask::Open(p.clone(), String::new()));
        let Tell::Opened(o) = next() else { panic!() };
        assert!(o.open && o.sizes.len() == 1);
        w.ask(Ask::Text(0));
        let Tell::Text(0, t, m) = next() else { panic!() };
        assert!(m.is_empty());
        w.ask(Ask::Find(7, "linha".into()));
        let Tell::Hits(7, h, 1) = next() else { panic!() };
        assert_eq!(h.len(), 1);
        w.ask(Ask::Mark { page: 0, how: How::Highlight, color: [1.0, 0.9, 0.3], bands: h[0].bands.clone(), text: "linha".into() });
        let Tell::Changed(v, true, true, false) = next() else { panic!() };
        assert_eq!(v[0].1.len(), 1);
        w.ask(Ask::Undo(true));
        let Tell::Changed(v, false, false, true) = next() else { panic!() };
        assert!(v[0].1.is_empty());
        w.ask(Ask::Undo(false));
        assert!(matches!(next(), Tell::Changed(_, true, true, false)));
        w.ask(Ask::Save(None));
        assert!(matches!(next(), Tell::Saved(Ok(_))));
        assert!(matches!(next(), Tell::Changed(_, false, true, false)));
        let f = File::open(std::fs::read(&p).unwrap());
        assert_eq!(mark::all(&f, &f.pages()[0]).len(), 1);
        assert_eq!(Text::of(&f, &f.pages()[0]).string(0, 999), t.string(0, 999));
        // Outro programa mexeu: não passa por cima.
        std::fs::write(&p, b"outra coisa").unwrap();
        w.ask(Ask::Undo(true));
        next();
        w.ask(Ask::Save(None));
        assert!(matches!(next(), Tell::Saved(Err(_))));
        assert_eq!(std::fs::read(&p).unwrap(), b"outra coisa");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
