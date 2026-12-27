//! O índice: só os nomes, as pastas e as datas, numa memória corrida que se lê inteira a cada
//! letra digitada. Fica neste computador, numa pasta do programa.
use smooth_base::files::plain;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Read, Write};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, RwLock};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Node {
    /// Onde está o nome no texto, e o nome sem maiúsculas nem acentos. São o mesmo lugar quando
    /// dá na mesma.
    name: u32,
    low: u32,
    /// A pasta que o contém. As raízes apontam para si mesmas.
    up: u32,
    /// Minutos desde 1601.
    pub time: u32,
    n: u16,
    m: u16,
}
const MINUTE: u64 = 600_000_000;
/// O que não existe mais fica sem nome.
impl Node {
    fn gone(&self) -> bool {
        self.n == 0
    }
}
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Index {
    pub dirs: Vec<Node>,
    pub files: Vec<Node>,
    text: Vec<u8>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    All,
    Dir,
    Paper,
    Photo,
    Video,
    Music,
    App,
}
impl Kind {
    fn ends(self) -> &'static [&'static str] {
        match self {
            Kind::Paper => &["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "odt", "ods", "odp", "csv", "epub", "md", "rtf"],
            Kind::Photo => &["jpg", "jpeg", "png", "gif", "bmp", "tif", "tiff", "webp", "heic", "heif", "avif", "raw", "cr2", "nef", "arw", "dng", "psd", "svg"],
            Kind::Video => &["mp4", "mkv", "avi", "mov", "wmv", "webm", "m4v", "mpg", "mpeg", "flv", "3gp"],
            Kind::Music => &["mp3", "wav", "flac", "m4a", "aac", "ogg", "opus", "wma"],
            Kind::App => &["exe", "msi", "lnk", "appref-ms", "bat", "ps1"],
            _ => &[],
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    pub name: String,
    /// Como o Windows mostra a pasta, quando não é pelo nome do disco.
    pub alias: Option<String>,
    pub dir: bool,
    pub score: i32,
    pub time: u32,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub all: Vec<Found>,
    pub total: usize,
}
/// Quantos aparecem. Ninguém rola mais do que isso; melhor escrever outra palavra.
pub const MOST: usize = 300;

fn hash(b: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}
fn has(b: &[u8], w: &[u8]) -> Option<usize> {
    let first = w[0];
    let last = b.len().checked_sub(w.len())?;
    let mut i = 0;
    while i <= last {
        i += b[i..=last].iter().position(|c| *c == first)?;
        if &b[i..i + w.len()] == w {
            return Some(i);
        }
        i += 1;
    }
    None
}
/// Pastas do Windows e dos programas: o que há nelas aparece por último.
fn junk(low: &[u8]) -> bool {
    matches!(low, b"windows" | b"windows.old" | b"program files" | b"program files (x86)" | b"programdata" | b"appdata" | b"node_modules" | b"$recycle.bin" | b"system volume information" | b"recovery" | b"target" | b"__pycache__")
        || low.first() == Some(&b'.') && low.len() > 1
}

impl Index {
    pub fn name(&self, n: &Node) -> &str {
        std::str::from_utf8(&self.text[n.name as usize..][..n.n as usize]).unwrap_or("")
    }
    fn low(&self, n: &Node) -> &[u8] {
        &self.text[n.low as usize..][..n.m as usize]
    }
    fn node(&mut self, name: &str, up: u32, time: u32) -> Node {
        let low = plain(name);
        let at = self.text.len() as u32;
        self.text.extend(name.as_bytes());
        let l = if low == name { at } else { self.text.len() as u32 };
        if low != name {
            self.text.extend(low.as_bytes());
        }
        Node { name: at, low: l, up, time, n: name.len() as u16, m: low.len() as u16 }
    }
    pub fn root(&mut self, p: &str) -> u32 {
        let id = self.dirs.len() as u32;
        let n = self.node(p, id, 0);
        self.dirs.push(n);
        id
    }
    pub fn dir(&self, mut d: u32) -> PathBuf {
        let mut v = vec![];
        while self.dirs[d as usize].up != d {
            v.push(self.name(&self.dirs[d as usize]));
            d = self.dirs[d as usize].up;
        }
        let mut p = PathBuf::from(self.name(&self.dirs[d as usize]));
        p.extend(v.iter().rev());
        p
    }
    pub fn len(&self) -> usize {
        self.dirs.len() + self.files.len()
    }
    /// Se o texto ainda cabe nos números de 32 bits.
    fn room(&self) -> bool {
        self.text.len() < u32::MAX as usize - (1 << 20)
    }

    /// As palavras valem em qualquer parte do caminho, mas ao menos uma tem de estar no nome.
    /// `stop` desiste no meio: a pessoa já digitou outra letra.
    pub fn search(&self, query: &str, kind: Kind, stop: &(dyn Fn() -> bool + Sync)) -> Option<Answer> {
        self.search_as(query, kind, smooth_base::files::known(), stop)
    }
    /// `known`: as pastas que também atendem por outro nome.
    fn search_as(&self, query: &str, kind: Kind, known: &[(PathBuf, String)], stop: &(dyn Fn() -> bool + Sync)) -> Option<Answer> {
        let ends: Vec<(String, &(PathBuf, String))> = known.iter().filter_map(|k| Some((plain(&k.0.file_name()?.to_string_lossy()), k))).collect();
        let mut also: HashMap<u32, &str> = HashMap::new();
        for (i, n) in self.dirs.iter().enumerate().filter(|(_, n)| !n.gone()) {
            for (_, k) in ends.iter().filter(|e| e.0.as_bytes() == self.low(n)) {
                if self.dir(i as u32) == k.0 {
                    also.insert(i as u32, &k.1);
                }
            }
        }
        let whole = plain(query.trim());
        let words: Vec<&[u8]> = whole.split_whitespace().take(16).map(str::as_bytes).collect();
        let want = (1u32 << words.len()) - 1;
        let mask = |low: &[u8]| words.iter().enumerate().filter(|(_, w)| has(low, w).is_some()).fold(0, |a, (i, _)| a | 1 << i);
        // Primeiro as pastas: o que cada uma já resolve para o que há dentro dela.
        const JUNK: u32 = 1 << 30;
        const GONE: u32 = 1 << 31;
        let mut own = vec![0u32; self.dirs.len()];
        split(&self.dirs, &mut own, |n| if n.gone() { GONE } else { mask(self.low(n)) | if junk(self.low(n)) { JUNK } else { 0 } });
        for (i, a) in &also {
            own[*i as usize] |= mask(plain(a).as_bytes());
        }
        let mut all = own.clone();
        for (i, d) in self.dirs.iter().enumerate() {
            if d.up as usize != i {
                all[i] |= all[d.up as usize];
            }
        }
        if stop() {
            return None;
        }
        let newest = self.files.iter().map(|f| f.time).filter(|t| (*t as u64) < now() + 1440).max().unwrap_or(0);
        let judge = |n: &Node, me: u32, up: u32, dir: bool| -> Option<i32> {
            if n.gone() || up & GONE != 0 {
                return None;
            }
            let low = self.low(n);
            if words.is_empty() {
                // Sem nada escrito: o que mudou há pouco, longe das pastas do sistema.
                return (!dir && (me | up) & JUNK == 0 && !low.starts_with(b"~$") && low != b"desktop.ini").then(|| n.time as i32);
            }
            if me & want == 0 || (me | up) & want != want {
                return None;
            }
            Some(points(low, &whole, &words, me) + if (me | up) & JUNK != 0 { -120 } else { 0 } + if dir { 6 } else { 0 } + (10 - (newest.saturating_sub(n.time) / 1440).min(100) as i32 / 10))
        };
        let ends = kind.ends();
        let fits = |n: &Node| ends.is_empty() || { let l = self.low(n); l.iter().rposition(|c| *c == b'.').is_some_and(|i| std::str::from_utf8(&l[i + 1..]).is_ok_and(|e| ends.contains(&e))) };
        let mut best: Vec<(i32, bool, u32)> = vec![];
        let mut total = 0;
        if matches!(kind, Kind::All | Kind::Dir) {
            for (i, n) in self.dirs.iter().enumerate().filter(|(i, n)| n.up as usize != *i) {
                let mut s = judge(n, own[i], all[n.up as usize], true);
                if let (Some(s), Some(a), false) = (&mut s, also.get(&(i as u32)), words.is_empty()) {
                    // Vale o nome que combinar melhor.
                    let low = plain(a);
                    *s += (points(low.as_bytes(), &whole, &words, mask(low.as_bytes())) - points(self.low(n), &whole, &words, own[i])).max(0);
                }
                if let Some(s) = s {
                    total += 1;
                    best.push((s, true, i as u32));
                }
            }
        }
        if kind != Kind::Dir {
            let parts = cut(self.files.len());
            let got: Vec<(usize, Vec<(i32, bool, u32)>)> = std::thread::scope(|s| {
                let hands: Vec<_> = parts
                    .into_iter()
                    .map(|(a, b)| {
                        let (judge, fits, mask, all) = (&judge, &fits, &mask, &all);
                        s.spawn(move || {
                            let (mut total, mut v) = (0, vec![]);
                            for i in a..b {
                                if i & 0xffff == 0 && stop() {
                                    return (0, vec![]);
                                }
                                let n = &self.files[i];
                                let up = all[n.up as usize];
                                let me = if want == 0 { 0 } else { mask(self.low(n)) };
                                if let Some(p) = judge(n, me, up, false).filter(|_| fits(n)) {
                                    total += 1;
                                    v.push((p, false, i as u32));
                                    if v.len() > MOST * 40 {
                                        top(&mut v, &self.files, &self.dirs);
                                    }
                                }
                            }
                            top(&mut v, &self.files, &self.dirs);
                            (total, v)
                        })
                    })
                    .collect();
                hands.into_iter().filter_map(|h| h.join().ok()).collect()
            });
            for (n, v) in got {
                total += n;
                best.extend(v);
            }
        }
        if stop() {
            return None;
        }
        top(&mut best, &self.files, &self.dirs);
        let all = best
            .into_iter()
            .map(|(score, dir, i)| {
                let n = if dir { &self.dirs[i as usize] } else { &self.files[i as usize] };
                let name = self.name(n).to_string();
                Found { path: self.dir(n.up).join(&name), alias: also.get(&i).filter(|_| dir).map(|a| a.to_string()), name, dir, score, time: n.time }
            })
            .collect();
        Some(Answer { all, total })
    }

    pub fn save(&self, to: &Path) -> std::io::Result<()> {
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d)?;
        }
        let new = to.with_extension("novo");
        let mut f = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(&new)?);
        f.write_all(MAGIC)?;
        for n in [self.dirs.len(), self.files.len(), self.text.len()] {
            f.write_all(&(n as u64).to_le_bytes())?;
        }
        f.write_all(raw(&self.dirs))?;
        f.write_all(raw(&self.files))?;
        f.write_all(&self.text)?;
        f.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        std::fs::rename(new, to)
    }
    /// Um arquivo estragado vale o mesmo que nenhum.
    pub fn load(from: &Path) -> Option<Index> {
        let mut f = std::fs::File::open(from).ok()?;
        let size = f.metadata().ok()?.len();
        let mut head = [0u8; 32];
        f.read_exact(&mut head).ok()?;
        let n = |i: usize| u64::from_le_bytes(head[i..i + 8].try_into().unwrap());
        let (d, l, t) = (n(8), n(16), n(24));
        let one = size_of::<Node>() as u64;
        let sum = d.checked_mul(one)?.checked_add(l.checked_mul(one)?)?.checked_add(t)?.checked_add(32)?;
        if &head[..8] != MAGIC || sum != size {
            return None;
        }
        let mut x = Index { dirs: vec![Node::default(); d as usize], files: vec![Node::default(); l as usize], text: vec![0; t as usize] };
        f.read_exact(raw_mut(&mut x.dirs)).ok()?;
        f.read_exact(raw_mut(&mut x.files)).ok()?;
        f.read_exact(&mut x.text).ok()?;
        let inside = |n: &Node| n.name as u64 + n.n as u64 <= t && n.low as u64 + n.m as u64 <= t;
        let ok = x.dirs.iter().enumerate().all(|(i, n)| n.up as usize <= i && inside(n)) && x.files.iter().all(|n| (n.up as u64) < d && inside(n));
        (ok && d > 0).then_some(x)
    }
}
const MAGIC: &[u8; 8] = b"SMFIND01";
fn raw(v: &[Node]) -> &[u8] {
    // Só números, sem espaços vazios entre eles.
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, size_of_val(v)) }
}
fn raw_mut(v: &mut [Node]) -> &mut [u8] {
    unsafe { std::slice::from_raw_parts_mut(v.as_mut_ptr() as *mut u8, size_of_val(v)) }
}
fn cut(n: usize) -> Vec<(usize, usize)> {
    let k = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8).min(n / 20_000 + 1);
    (0..k).map(|i| (n * i / k, n * (i + 1) / k)).collect()
}
fn split(v: &[Node], out: &mut [u32], f: impl Fn(&Node) -> u32 + Sync) {
    let each = v.len().div_ceil(8).max(4096);
    std::thread::scope(|s| {
        for (a, b) in v.chunks(each).zip(out.chunks_mut(each)) {
            let f = &f;
            s.spawn(move || a.iter().zip(b).for_each(|(n, o)| *o = f(n)));
        }
    });
}
fn top(v: &mut Vec<(i32, bool, u32)>, files: &[Node], dirs: &[Node]) {
    let time = |x: &(i32, bool, u32)| if x.1 { dirs[x.2 as usize].time } else { files[x.2 as usize].time };
    v.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| time(b).cmp(&time(a))).then_with(|| (b.1, a.2).cmp(&(a.1, b.2))));
    v.truncate(MOST);
}
/// Quanto o nome combina com o que foi escrito.
fn points(low: &[u8], whole: &str, words: &[&[u8]], me: u32) -> i32 {
    let stem = low.iter().rposition(|c| *c == b'.').filter(|i| *i > 0).map_or(low, |i| &low[..i]);
    let mut s = 0;
    for (_, w) in words.iter().enumerate().filter(|(i, _)| me >> i & 1 == 1) {
        let mut at = has(low, w);
        let mut b = 20;
        while let Some(p) = at {
            // O começo de uma palavra vale mais do que o meio.
            if p == 0 || !low[p - 1].is_ascii_alphanumeric() && low[p - 1] < 128 {
                b = if p == 0 { 60 } else { 44 };
                break;
            }
            at = has(&low[p + 1..], w).map(|q| p + 1 + q);
        }
        s += b;
    }
    s /= words.len() as i32;
    if stem == whole.as_bytes() || low == whole.as_bytes() {
        s += 50;
    } else if words.len() > 1 && has(low, whole.as_bytes()).is_some() {
        s += 15;
    }
    s - (low.len() / 12).min(10) as i32
}
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 60) + 194_074_560
}

struct Seen {
    dirs: Vec<(String, u32)>,
    files: Vec<(String, u32)>,
}
fn read(p: &Path) -> Seen {
    let mut s = Seen { dirs: vec![], files: vec![] };
    let Ok(all) = std::fs::read_dir(p) else { return s };
    for e in all.flatten() {
        let Ok(m) = e.metadata() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        let time = (m.last_write_time() / MINUTE) as u32;
        // Um link leva para outro lugar: aparece, mas não se entra nele.
        if m.is_dir() && !m.file_type().is_symlink() { s.dirs.push((name, time)) } else { s.files.push((name, time)) }
    }
    s
}
/// Lê os discos para dentro de `into`, com várias threads. Devolve se foi até o fim.
pub fn walk(into: &RwLock<Index>, first: Vec<(u32, PathBuf)>, stop: &AtomicBool) -> bool {
    let todo = Mutex::new((first, 0usize));
    let more = Condvar::new();
    let hands = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8);
    std::thread::scope(|s| {
        for _ in 0..hands {
            s.spawn(|| loop {
                let (id, p) = {
                    let mut g = todo.lock().unwrap();
                    loop {
                        if stop.load(Ordering::Relaxed) {
                            more.notify_all();
                            return;
                        }
                        if let Some(x) = g.0.pop() {
                            g.1 += 1;
                            break x;
                        }
                        if g.1 == 0 {
                            more.notify_all();
                            return;
                        }
                        g = more.wait(g).unwrap();
                    }
                };
                let seen = read(&p);
                let mut next = vec![];
                {
                    let mut x = into.write().unwrap();
                    if x.room() {
                        for (n, t) in seen.files {
                            let f = x.node(&n, id, t);
                            x.files.push(f);
                        }
                        for (n, t) in seen.dirs {
                            let f = x.node(&n, id, t);
                            next.push((x.dirs.len() as u32, p.join(&n)));
                            x.dirs.push(f);
                        }
                    }
                }
                let mut g = todo.lock().unwrap();
                g.0.extend(next);
                g.1 -= 1;
                more.notify_all();
            });
        }
    });
    !stop.load(Ordering::Relaxed)
}

/// O que o Windows avisou que mudou.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Came(PathBuf),
    Went(PathBuf),
}
/// Acha as pastas pelo caminho, para pôr as mudanças no lugar.
#[derive(Default)]
pub struct Roads(HashMap<(u32, u64), u32>);
impl Roads {
    pub fn of(x: &Index) -> Roads {
        Roads(x.dirs.iter().enumerate().filter(|(i, n)| n.up as usize != *i && !n.gone()).map(|(i, n)| ((n.up, hash(x.low(n))), i as u32)).collect())
    }
    fn find(&self, x: &Index, p: &Path) -> Option<u32> {
        // As raízes são as que apontam para si mesmas; nos testes, uma pasta qualquer.
        let (mut at, rest) = x.dirs.iter().enumerate().filter(|(i, n)| n.up as usize == *i).find_map(|(i, n)| {
            let r = Path::new(x.name(n));
            p.strip_prefix(r).ok().map(|rest| (i as u32, rest))
        })?;
        for c in rest.components() {
            at = *self.0.get(&(at, hash(plain(&c.as_os_str().to_string_lossy()).as_bytes())))?;
        }
        Some(at)
    }
    /// Devolve as pastas que chegaram com coisas dentro e ainda precisam ser lidas.
    pub fn apply(&mut self, x: &mut Index, all: &[Change]) -> Vec<(u32, PathBuf)> {
        let mut fresh = vec![];
        // Dos arquivos só importa como ficaram: muitos somem e voltam a cada gravação.
        let mut files: HashMap<(u32, Vec<u8>), PathBuf> = HashMap::new();
        for c in all {
            let (Change::Came(p) | Change::Went(p)) = c;
            let (Some(up), Some(name)) = (p.parent().and_then(|d| self.find(x, d)), p.file_name().map(|n| n.to_string_lossy())) else { continue };
            // A pasta chegou agora: quem a ler já encontra isto.
            if fresh.iter().any(|f: &(u32, PathBuf)| f.0 == up) {
                continue;
            }
            let low = plain(&name).into_bytes();
            let key = (up, hash(&low));
            if matches!(c, Change::Went(_)) {
                if let Some(d) = self.0.remove(&key) {
                    x.dirs[d as usize].n = 0;
                    continue;
                }
            } else if let Ok(m) = std::fs::symlink_metadata(p) {
                if m.is_dir() && !m.file_type().is_symlink() {
                    if !self.0.contains_key(&key) && x.room() {
                        let n = x.node(&name, up, (m.last_write_time() / MINUTE) as u32);
                        let id = x.dirs.len() as u32;
                        x.dirs.push(n);
                        self.0.insert(key, id);
                        fresh.push((id, p.clone()));
                    }
                    continue;
                }
            }
            files.insert((up, low), p.clone());
        }
        if files.is_empty() {
            return fresh;
        }
        let ups: HashSet<u32> = files.keys().map(|k| k.0).collect();
        for i in 0..x.files.len() {
            let n = x.files[i];
            if ups.contains(&n.up) && !n.gone() && files.contains_key(&(n.up, x.low(&n).to_vec())) {
                x.files[i].n = 0;
            }
        }
        for ((up, _), p) in files {
            let (Ok(m), Some(name)) = (std::fs::symlink_metadata(&p), p.file_name()) else { continue };
            if x.room() && (!m.is_dir() || m.file_type().is_symlink()) {
                let n = x.node(&name.to_string_lossy(), up, (m.last_write_time() / MINUTE) as u32);
                x.files.push(n);
            }
        }
        fresh
    }
    /// As pastas que acabaram de ser lidas também entram no mapa.
    pub fn learn(&mut self, x: &Index, from: usize) {
        for (i, n) in x.dirs.iter().enumerate().skip(from).filter(|(_, n)| !n.gone()) {
            self.0.insert((n.up, hash(x.low(n))), i as u32);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const NO: &(dyn Fn() -> bool + Sync) = &|| false;
    fn place(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-find-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for p in ["Projetos/Casa/Orçamento da reforma.xlsx", "Projetos/Casa/planta.pdf", "Fotos/Praia/reforma-antes.jpg", "node_modules/reforma.js", "Reforma.txt", "Músicas/canção.mp3"] {
            let p = d.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        d
    }
    fn index(d: &Path) -> Index {
        let x = RwLock::new(Index::default());
        let id = x.write().unwrap().root(&d.to_string_lossy());
        assert!(walk(&x, vec![(id, d.into())], &AtomicBool::new(false)));
        x.into_inner().unwrap()
    }
    fn names(x: &Index, q: &str, k: Kind) -> Vec<String> {
        x.search(q, k, NO).unwrap().all.into_iter().map(|f| f.name).collect()
    }
    #[test]
    fn acha_e_ordena() {
        let d = place("a");
        let x = index(&d);
        assert_eq!((x.dirs.len(), x.files.len()), (7, 6));
        let v = names(&x, "reforma", Kind::All);
        assert_eq!(v[0], "Reforma.txt");
        assert_eq!(v[3], "reforma.js", "{v:?}");
        assert_eq!(names(&x, "ORCAMENTO reforma", Kind::All), ["Orçamento da reforma.xlsx"]);
        // Uma palavra no nome, outra na pasta.
        assert_eq!(names(&x, "casa planta", Kind::All), ["planta.pdf"]);
        assert_eq!(names(&x, "cancao", Kind::Music), ["canção.mp3"]);
        assert_eq!(names(&x, "reforma", Kind::Photo), ["reforma-antes.jpg"]);
        assert_eq!(names(&x, "casa", Kind::Dir), ["Casa"]);
        assert!(names(&x, "inexistente", Kind::All).is_empty());
        assert_eq!(x.search("", Kind::All, NO).unwrap().total, 5);
        let f = &x.search("planta", Kind::All, NO).unwrap().all[0];
        assert_eq!(f.path, d.join("Projetos/Casa/planta.pdf"));
        assert!(x.search("a", Kind::All, &|| true).is_none());
        // A pasta que o Windows traduz vale pelos dois nomes, e o que há nela também.
        let known = [(d.join("Projetos"), "Meus Planos".to_string())];
        let v = |q: &str| x.search_as(q, Kind::All, &known, NO).unwrap().all;
        assert_eq!((v("planos")[0].name.as_str(), v("planos")[0].alias.as_deref()), ("Projetos", Some("Meus Planos")));
        assert_eq!(v("projetos")[0].alias.as_deref(), Some("Meus Planos"));
        assert_eq!(v("planos planta")[0].name, "planta.pdf");
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn guarda_e_recusa_estragado() {
        let d = place("b");
        let x = index(&d);
        let f = d.join("indice.bin");
        x.save(&f).unwrap();
        assert_eq!(Index::load(&f), Some(x));
        let mut b = std::fs::read(&f).unwrap();
        b[32 + 8] = 0xff; // a raiz aponta para uma pasta que não existe
        std::fs::write(&f, &b).unwrap();
        assert_eq!(Index::load(&f), None);
        std::fs::write(&f, &b[..b.len() / 2]).unwrap();
        assert_eq!(Index::load(&f), None);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn acompanha_mudancas() {
        let d = place("c");
        let x = RwLock::new(index(&d));
        let mut r = Roads::of(&x.read().unwrap());
        std::fs::rename(d.join("Reforma.txt"), d.join("Obra.txt")).unwrap();
        std::fs::rename(d.join("Projetos/Casa"), d.join("Sítio")).unwrap();
        let v = [Change::Went(d.join("Reforma.txt")), Change::Came(d.join("Obra.txt")), Change::Went(d.join("Projetos/Casa")), Change::Came(d.join("Sítio"))];
        let fresh = r.apply(&mut x.write().unwrap(), &v);
        assert_eq!(fresh.len(), 1);
        walk(&x, fresh, &AtomicBool::new(false));
        let x = x.into_inner().unwrap();
        assert_eq!(names(&x, "obra", Kind::All), ["Obra.txt"]);
        assert!(!names(&x, "reforma", Kind::All).contains(&"Reforma.txt".into()));
        assert_eq!(x.search("planta", Kind::All, NO).unwrap().all.iter().map(|f| f.path.clone()).collect::<Vec<_>>(), [d.join("Sítio").join("planta.pdf")]);
        std::fs::remove_dir_all(d).unwrap();
    }
    /// O disco de verdade, sem mostrar nenhum nome: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn disco_inteiro() {
        let x = RwLock::new(Index::default());
        let id = x.write().unwrap().root("C:\\");
        let t = std::time::Instant::now();
        walk(&x, vec![(id, "C:\\".into())], &AtomicBool::new(false));
        let x = x.into_inner().unwrap();
        println!("{} pastas, {} arquivos, {} MB, lidos em {:?}", x.dirs.len(), x.files.len(), (x.text.len() + x.len() * 20) >> 20, t.elapsed());
        for q in ["", "a", "relatorio", "windows system", "zzzqqq"] {
            let t = std::time::Instant::now();
            let n = x.search(q, Kind::All, NO).unwrap().total;
            println!("busca de {} letras: {n} em {:?}", q.len(), t.elapsed());
        }
    }
}
