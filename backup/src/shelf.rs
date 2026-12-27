//! O que há guardado, em qualquer data, e a volta dos arquivos para a pessoa.
use crate::names::{key, long};
use crate::round::{self, Block, Round, LOG, NOW, OLD};
use crate::walk;
use smooth_base::{files, ops, tr};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meta {
    pub size: u64,
    pub time: u64,
}
/// Um caminho guardado, com tudo o que já esteve nele.
pub struct Entry {
    /// Com o nome da pasta na frente.
    pub rel: PathBuf,
    /// Sem maiúsculas nem acentos, para a busca.
    plain: Box<str>,
    now: Option<Meta>,
    /// Em que rodada saiu, da mais velha para a mais nova.
    old: Vec<(usize, Meta)>,
    /// Em que rodadas passou a existir.
    born: Vec<usize>,
}
/// Uma versão: a de agora, ou a que saiu numa rodada.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Copy {
    pub from: Option<usize>,
    pub meta: Meta,
}
#[derive(Default)]
pub struct Shelf {
    pub root: PathBuf,
    pub rounds: Vec<Round>,
    /// A rodada mais velha que ainda se pode ver inteira.
    pub first: usize,
    pub files: BTreeMap<String, Entry>,
    /// De onde veio cada pasta.
    pub homes: Vec<(String, PathBuf)>,
}
/// Uma linha ao navegar.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Dir { rel: PathBuf, count: u64, bytes: u64 },
    File { key: String, copy: Copy },
}

impl Entry {
    fn new(rel: PathBuf) -> Entry {
        let plain = rel.file_name().map(|n| files::plain(&n.to_string_lossy())).unwrap_or_default().into();
        Entry { rel, plain, now: None, old: vec![], born: vec![] }
    }
    pub fn name(&self) -> String {
        self.rel.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
    /// Como estava depois da rodada `r`. O que aconteceu primeiro depois dela diz tudo: se saiu uma
    /// versão, era ela que estava lá; se nasceu, ainda não existia; se nada, é o que está lá hoje.
    pub fn at(&self, r: usize) -> Option<Copy> {
        let old = self.old.iter().find(|o| o.0 > r);
        let born = self.born.iter().find(|b| **b > r);
        match (old, born) {
            (Some(o), b) if b.is_none_or(|b| *b >= o.0) => Some(Copy { from: Some(o.0), meta: o.1 }),
            (_, Some(_)) => None,
            _ => self.now.map(|meta| Copy { from: None, meta }),
        }
    }
    /// Todas, da mais nova para a mais velha.
    pub fn all(&self) -> Vec<Copy> {
        let now = self.now.map(|meta| Copy { from: None, meta });
        now.into_iter().chain(self.old.iter().rev().map(|o| Copy { from: Some(o.0), meta: o.1 })).collect()
    }
}
impl Shelf {
    pub fn read(root: &Path, stop: &AtomicBool) -> io::Result<Shelf> {
        let root = long(root);
        let mut s = Shelf { rounds: round::rounds(&root), homes: round::Mark::read(&root).map(|m| m.folders).unwrap_or_default(), root, ..Default::default() };
        s.first = round::whole_from(&s.root, &s.rounds);
        for (k, f) in walk::walk(&s.root.join(NOW), &[], stop)?.files {
            s.files.entry(k).or_insert_with(|| Entry::new(f.rel)).now = Some(Meta { size: f.size, time: f.time });
        }
        for i in 0..s.rounds.len() {
            let d = s.root.join(OLD).join(&s.rounds[i].stamp);
            if d.is_dir() {
                for (k, f) in walk::walk(&d, &[], stop)?.files {
                    s.files.entry(k).or_insert_with(|| Entry::new(f.rel)).old.push((i, Meta { size: f.size, time: f.time }));
                }
            }
            // O que nasceu até a primeira data à vista não muda nada do que se vê.
            if i > s.first {
                for (_, rel, _) in round::lines(&s.root.join(LOG).join(format!("{}.txt", s.rounds[i].stamp)))?.into_iter().filter(|l| l.0 == "novo") {
                    if let Some(e) = s.files.get_mut(&key(Path::new(&rel))) {
                        e.born.push(i);
                    }
                }
            }
        }
        Ok(s)
    }
    /// O que havia dentro de `dir` depois da rodada `r`; vazio é a raiz, com as pastas escolhidas.
    fn under<'a>(&'a self, dir: &Path) -> impl Iterator<Item = (&'a String, &'a Entry)> {
        let pre = if dir.as_os_str().is_empty() { String::new() } else { key(dir) + "\\" };
        self.files.range(pre.clone()..).take_while(move |(k, _)| k.starts_with(&pre))
    }
    pub fn list(&self, dir: &Path, r: usize) -> Vec<Row> {
        let deep = dir.components().count();
        let (mut dirs, mut out): (BTreeMap<String, (PathBuf, u64, u64)>, Vec<Row>) = Default::default();
        for (k, e) in self.under(dir) {
            let Some(copy) = e.at(r) else { continue };
            let n = e.rel.components().count();
            if n == deep + 1 {
                out.push(Row::File { key: k.clone(), copy });
                continue;
            }
            let rel: PathBuf = e.rel.components().take(deep + 1).collect();
            let d = dirs.entry(key(&rel)).or_insert((rel, 0, 0));
            d.1 += 1;
            d.2 += copy.meta.size;
        }
        dirs.into_values().map(|(rel, count, bytes)| Row::Dir { rel, count, bytes }).chain(out).collect()
    }
    /// Pelo nome, em qualquer data: também acha o que já foi apagado.
    pub fn find(&self, q: &str, most: usize) -> Vec<Row> {
        let q = files::plain(q.trim());
        let hit = |e: &&Entry| q.split_whitespace().all(|w| e.plain.contains(w));
        self.files.iter().filter(|(_, e)| hit(e)).filter_map(|(k, e)| Some(Row::File { key: k.clone(), copy: *e.all().first()? })).take(most).collect()
    }
    pub fn path(&self, e: &Entry, c: &Copy) -> PathBuf {
        match c.from {
            None => self.root.join(NOW).join(&e.rel),
            Some(r) => self.root.join(OLD).join(&self.rounds[r].stamp).join(&e.rel),
        }
    }
    /// De onde um caminho guardado veio.
    pub fn home(&self, rel: &Path) -> Option<PathBuf> {
        let mut c = rel.components();
        let first = c.next()?.as_os_str().to_string_lossy().to_lowercase();
        let h = self.homes.iter().find(|h| h.0.to_lowercase() == first)?;
        let rest = c.as_path();
        Some(if rest.as_os_str().is_empty() { h.1.clone() } else { h.1.join(rest) })
    }
    /// Tudo o que trazer de volta de `rel`, arquivo ou pasta. `into`: outra pasta; senão, o lugar de onde veio.
    pub fn takes(&self, rel: &Path, r: usize, into: Option<&Path>) -> Vec<Take> {
        let up = rel.parent().unwrap_or(Path::new(""));
        let to = |e: &Entry| match into {
            Some(d) => Some(d.join(e.rel.strip_prefix(up).ok()?)),
            None => self.home(&e.rel),
        };
        let one = self.files.get(&key(rel)).into_iter();
        one.chain(self.under(rel).map(|x| x.1))
            .filter_map(|e| {
                let c = e.at(r)?;
                Some(Take { from: self.path(e, &c), to: to(e)? })
            })
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct Take {
    pub from: PathBuf,
    pub to: PathBuf,
}
/// O que fazer com o arquivo que já está no lugar.
#[derive(Clone, core::marker::Copy, Debug, PartialEq)]
pub enum Clash {
    Bin,
    Rename,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub done: u64,
    /// Já estavam iguais.
    pub same: u64,
    pub failed: Vec<(PathBuf, String)>,
    pub stopped: bool,
}
/// Compara o conteúdo: a mesma data não prova nada num arquivo que se quer consertar.
fn equal(a: &Path, b: &Path) -> io::Result<bool> {
    if fs::metadata(a)?.len() != fs::metadata(b)?.len() {
        return Ok(false);
    }
    let (mut a, mut b) = (fs::File::open(a)?, fs::File::open(b)?);
    let (mut x, mut y) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(true);
        }
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}
/// Quantos já têm outro arquivo no lugar, diferente do guardado.
pub fn clashes(v: &[Take]) -> usize {
    v.iter().filter(|t| ops::exists(&long(&t.to)) && !equal(&long(&t.from), &long(&t.to)).unwrap_or(false)).count()
}
/// Traz de volta. O arquivo novo é copiado inteiro ao lado antes de se tocar no que está lá, e `bin`
/// manda um arquivo para a Lixeira; se ela falhar, ele fica com outro nome.
pub fn restore(v: &[Take], how: Clash, bin: &dyn Fn(&Path) -> bool, stop: &AtomicBool, step: &dyn Fn(usize)) -> Report {
    let mut r = Report::default();
    let mut buf = Block::new();
    for (i, t) in v.iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            r.stopped = true;
            break;
        }
        step(i);
        match one(t, how, bin, &mut buf, stop, i) {
            Ok(true) => r.done += 1,
            Ok(false) => r.same += 1,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => r.stopped = true,
            Err(e) => r.failed.push((t.to.clone(), round::reason(&e))),
        }
    }
    r
}
fn one(t: &Take, how: Clash, bin: &dyn Fn(&Path) -> bool, buf: &mut Block, stop: &AtomicBool, i: usize) -> io::Result<bool> {
    let (from, to) = (long(&t.from), long(&t.to));
    let there = fs::symlink_metadata(&to).ok();
    if there.as_ref().is_some_and(|m| m.is_dir()) {
        return Err(io::Error::other(tr!("há uma pasta com o mesmo nome")));
    }
    if there.is_some() && equal(&from, &to)? {
        return Ok(false);
    }
    let up = to.parent().ok_or(io::ErrorKind::NotFound)?;
    fs::create_dir_all(up)?;
    let tmp = up.join(format!("~smooth-{}-{i}.parcial", std::process::id()));
    let go = || if stop.load(Ordering::Relaxed) { Err(walk::halted()) } else { Ok(()) };
    let put = || -> io::Result<()> {
        if ops::exists(&to) {
            let mut aside = None;
            if how == Clash::Bin {
                bin(&to);
            }
            if ops::exists(&to) {
                let ext = to.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
                let p = ops::free(up, &format!("{} ({})", to.file_stem().unwrap_or_default().to_string_lossy(), tr!("antes de restaurar")), &ext);
                round::shift(&to, &p)?;
                aside = Some(p);
            }
            return round::shift(&tmp, &to).inspect_err(|_| {
                if let Some(p) = &aside {
                    let _ = round::shift(p, &to);
                }
            });
        }
        round::shift(&tmp, &to)
    };
    let r = match round::copy(&from, &tmp, true, buf, &go, &mut |_| {}) {
        Ok(Some(_)) => put(),
        Ok(None) => Err(io::Error::other(tr!("mudou durante a cópia"))),
        Err((_, e)) => Err(e),
    };
    if r.is_err() && fs::symlink_metadata(&tmp).is_ok_and(|m| m.file_attributes() & 0x410 == 0) {
        let _ = round::unmake(&tmp);
    }
    r.map(|_| true)
}
