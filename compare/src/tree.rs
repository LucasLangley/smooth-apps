//! Duas pastas, lado a lado. Atalhos de pasta nunca são seguidos, nem para ler nem para gravar, e o
//! que não se conseguiu olhar aparece como tal: não passa por igual nem por ausente.
use crate::file;
use smooth_base::tr;
use std::collections::{BTreeMap, HashSet};
use std::io::ErrorKind;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Só existe na nuvem: abrir o arquivo o baixaria. OFFLINE, RECALL_ON_OPEN e RECALL_ON_DATA_ACCESS.
const AWAY: u32 = 0x1000 | 0x40000 | 0x400000;
/// Datas a menos de dois segundos são a mesma: um pendrive não guarda melhor que isso.
const NEAR: u64 = 20_000_000;
const NEVER: [&str; 2] = ["$recycle.bin", "system volume information"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meta {
    pub dir: bool,
    pub size: u64,
    pub time: u64,
    /// Numa pasta, quantos arquivos há dentro.
    pub files: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum How {
    Same,
    /// O mesmo tamanho com outra data: só o conteúdo diz.
    Date,
    Differ,
    Left,
    Right,
    Blind,
}
#[derive(Clone, Debug)]
pub struct Pair {
    pub rel: PathBuf,
    pub at: [Option<Meta>; 2],
    pub how: How,
}
impl Pair {
    /// Dois arquivos, que se podem abrir lado a lado.
    pub fn files(&self) -> bool {
        self.at.iter().all(|m| m.is_some_and(|m| !m.dir))
    }
    /// Se há o que levar deste lado para o outro.
    pub fn goes(&self, right: bool) -> bool {
        let (from, to) = if right { (self.at[0], self.at[1]) } else { (self.at[1], self.at[0]) };
        !matches!(self.how, How::Same | How::Blind) && from.is_some_and(|f| to.is_none_or(|t| !t.dir && !f.dir))
    }
}
#[derive(Default, Debug)]
pub struct Report {
    pub pairs: Vec<Pair>,
    pub links: u32,
    pub cloud: u32,
    pub denied: u32,
}
struct Item {
    rel: PathBuf,
    meta: Meta,
    away: bool,
}
#[derive(Default)]
struct Tree {
    all: BTreeMap<String, Item>,
    blind: HashSet<String>,
}
impl Tree {
    fn hides(&self, k: &str) -> bool {
        !self.blind.is_empty() && (self.blind.contains(k) || k.match_indices(SEP).any(|(i, _)| self.blind.contains(&k[..i])))
    }
}
/// No lugar da barra, para o que está numa pasta vir logo depois dela.
const SEP: char = '\u{1}';
fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase().replace('\\', "\u{1}")
}
fn walk(root: &Path, stop: &AtomicBool, seen: &AtomicU64, r: &mut Report) -> Result<Tree, String> {
    let mut t = Tree::default();
    let mut todo = vec![PathBuf::new()];
    while let Some(up) = todo.pop() {
        let mut read = || -> std::io::Result<()> {
            for e in std::fs::read_dir(if up.as_os_str().is_empty() { root.to_path_buf() } else { root.join(&up) })? {
                if stop.load(Ordering::Relaxed) {
                    return Err(ErrorKind::Interrupted.into());
                }
                let e = e?;
                let rel = up.join(e.file_name());
                let mut k = key(&rel);
                if NEVER.iter().any(|n| e.file_name().eq_ignore_ascii_case(n)) {
                    continue;
                }
                let m = e.metadata()?;
                if m.file_type().is_symlink() {
                    r.links += 1;
                    t.blind.insert(k);
                    continue;
                }
                // Numa pasta que distingue maiúsculas, os dois nomes ficam.
                if t.all.contains_key(&k) {
                    k = format!("{k}\0{}", rel.display());
                }
                let away = m.file_attributes() & if m.is_dir() { 0x40000 } else { AWAY } != 0;
                if away {
                    r.cloud += 1;
                }
                if m.is_dir() {
                    if away { t.blind.insert(k.clone()); } else { todo.push(rel.clone()) }
                } else {
                    seen.fetch_add(1, Ordering::Relaxed);
                }
                t.all.insert(k, Item { rel, meta: Meta { dir: m.is_dir(), size: if m.is_dir() { 0 } else { m.file_size() }, time: m.last_write_time(), files: 0 }, away });
            }
            Ok(())
        };
        if let Err(e) = read() {
            if e.kind() == ErrorKind::Interrupted {
                return Err(String::new());
            }
            if up.as_os_str().is_empty() {
                return Err(if e.kind() == ErrorKind::NotFound { tr!("Esta pasta não está mais lá").into() } else { tr!("Não foi possível ler esta pasta").into() });
            }
            r.denied += 1;
            t.blind.insert(key(&up));
        }
    }
    Ok(t)
}
/// O erro diz de qual lado é. Com `deep`, os de mesmo tamanho são lidos inteiros.
pub fn compare(a: &Path, b: &Path, deep: bool, stop: &AtomicBool, seen: &AtomicU64) -> Result<Report, (usize, String)> {
    let mut r = Report::default();
    let mut l = walk(a, stop, seen, &mut r).map_err(|e| (0, e))?;
    let mut o = walk(b, stop, seen, &mut r).map_err(|e| (1, e))?;
    let keys: std::collections::BTreeSet<String> = l.all.keys().chain(o.all.keys()).cloned().collect();
    // Uma pasta que só existe de um lado, ou que não se olhou, aparece uma vez, com o total do que tem dentro.
    let mut inside: Option<(String, usize)> = None;
    for k in keys {
        if stop.load(Ordering::Relaxed) {
            return Err((0, String::new()));
        }
        let (x, y) = (l.all.remove(&k), o.all.remove(&k));
        if let Some((up, i)) = &inside {
            if k.starts_with(up) && k[up.len()..].starts_with(SEP) {
                let p = &mut r.pairs[*i];
                if let (Some(m), Some(t)) = (x.or(y).map(|x| x.meta).filter(|m| !m.dir), p.at.iter_mut().flatten().next()) {
                    t.size += m.size;
                    t.files += 1;
                }
                continue;
            }
            inside = None;
        }
        let blind = l.hides(&k) || o.hides(&k);
        let (rel, at) = match (&x, &y) {
            (Some(x), Some(y)) if x.meta.dir && y.meta.dir => {
                if blind {
                    inside = Some((k, r.pairs.len()));
                    r.pairs.push(Pair { rel: x.rel.clone(), at: [Some(x.meta), Some(y.meta)], how: How::Blind });
                }
                continue;
            }
            (Some(x), y) => (x.rel.clone(), [Some(x.meta), y.as_ref().map(|y| y.meta)]),
            (None, Some(y)) => (y.rel.clone(), [None, Some(y.meta)]),
            _ => continue,
        };
        let away = x.as_ref().is_some_and(|x| x.away) || y.as_ref().is_some_and(|y| y.away);
        let how = match at {
            _ if blind => How::Blind,
            [Some(m), Some(n)] if m.dir != n.dir || m.size != n.size => How::Differ,
            [Some(m), Some(n)] => {
                if deep && !away {
                    match file::first(&a.join(&rel), &b.join(&y.as_ref().map_or(&rel, |y| &y.rel)), stop, &AtomicU64::new(0)) {
                        Ok(None) => How::Same,
                        Ok(Some(_)) => How::Differ,
                        Err(_) if stop.load(Ordering::Relaxed) => return Err((0, String::new())),
                        Err(_) => How::Blind,
                    }
                } else if m.time.abs_diff(n.time) <= NEAR {
                    How::Same
                } else {
                    How::Date
                }
            }
            _ if away => How::Blind,
            [Some(_), None] => How::Left,
            _ => How::Right,
        };
        if matches!(how, How::Left | How::Right | How::Blind) && at.iter().flatten().any(|m| m.dir) {
            inside = Some((k, r.pairs.len()));
        }
        r.pairs.push(Pair { rel, at, how });
    }
    Ok(r)
}

/// O que é preciso para tirar um arquivo do caminho: manda para a Lixeira e diz se foi.
pub type Bin<'a> = &'a dyn Fn(&Path) -> bool;
/// O caminho dentro de `root`, sem passar por nenhum atalho: o que está atrás dele é de outro lugar.
fn guard(root: &Path, rel: &Path, make: bool) -> Result<PathBuf, String> {
    let mut p = root.to_path_buf();
    let parts: Vec<Component> = rel.components().collect();
    for (i, c) in parts.iter().enumerate() {
        let Component::Normal(n) = c else { return Err(tr!("O caminho não é válido").into()) };
        p.push(n);
        match std::fs::symlink_metadata(&p) {
            Ok(m) if m.file_type().is_symlink() => return Err(tr!("Há um atalho de pasta no caminho").into()),
            Ok(m) if i + 1 < parts.len() && !m.is_dir() => return Err(tr!("Há um arquivo com o nome da pasta").into()),
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if make && i + 1 < parts.len() {
                    std::fs::create_dir(&p).map_err(|e| e.to_string())?;
                }
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(p)
}
/// Leva um arquivo ou uma pasta de `from` para `to`. `was` é o que havia no destino quando se
/// comparou: se mudou desde então, nada é substituído.
pub fn carry(from: &Path, to: &Path, rel: &Path, was: Option<Meta>, bin: Bin, stop: &AtomicBool) -> Result<u32, String> {
    if stop.load(Ordering::Relaxed) {
        return Err(tr!("Parou antes deste").into());
    }
    let src = guard(from, rel, false)?;
    let m = std::fs::symlink_metadata(&src).map_err(|_| tr!("Não está mais lá").to_string())?;
    let dst = guard(to, rel, true)?;
    let now = std::fs::symlink_metadata(&dst).ok();
    if m.is_dir() {
        // Comparando uma pasta com outra de dentro dela, a cópia nunca acabaria.
        if let (Ok(s), Ok(t)) = (std::fs::canonicalize(&src), std::fs::canonicalize(to)) {
            if t.starts_with(&s) {
                return Err(tr!("Uma pasta não cabe dentro dela mesma").into());
            }
        }
        if now.as_ref().is_some_and(|n| !n.is_dir()) {
            return Err(tr!("Há um arquivo com o nome da pasta").into());
        }
        if now.is_none() {
            std::fs::create_dir(&dst).map_err(|e| e.to_string())?;
        }
        let (mut n, mut bad) = (0, None);
        for e in std::fs::read_dir(&src).map_err(|e| e.to_string())? {
            let e = e.map_err(|e| e.to_string())?;
            if e.file_type().is_ok_and(|t| t.is_symlink()) {
                continue;
            }
            // O que apareceu no destino depois de comparar não é tocado.
            match carry(from, to, &rel.join(e.file_name()), None, bin, stop) {
                Ok(k) => n += k,
                Err(e) => bad = bad.or(Some(e)),
            }
        }
        return bad.map_or(Ok(n), Err);
    }
    let same = match (&now, was) {
        (None, None) => true,
        (Some(n), Some(w)) => !n.is_dir() && !w.dir && (n.file_size(), n.last_write_time()) == (w.size, w.time),
        _ => false,
    };
    if !same {
        return Err(tr!("O destino mudou desde a comparação").into());
    }
    // Primeiro a cópia inteira ao lado; só então o antigo sai.
    let (new, f) = file::beside(&dst).map_err(|e| e.to_string())?;
    drop(f);
    let undo = |e: String| {
        let _ = std::fs::remove_file(&new);
        e
    };
    let n = std::fs::copy(&src, &new).map_err(|e| undo(e.to_string()))?;
    if n != m.file_size() {
        return Err(undo(tr!("O arquivo mudou durante a cópia").into()));
    }
    if now.is_some() && (!bin(&dst) || dst.exists()) {
        return Err(undo(tr!("O antigo não foi para a Lixeira, então nada mudou").into()));
    }
    // Daqui em diante o que há no destino é só a cópia: se ela não trocar de nome, fica onde está.
    std::fs::rename(&new, &dst).map_err(|e| tr!("A cópia ficou com o nome {}: {}", new.file_name().unwrap_or_default().to_string_lossy(), e))?;
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::tests::Temp;
    use std::time::{Duration, SystemTime};
    fn when(p: &Path, back: u64) {
        let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
        f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 - back)).unwrap();
    }
    fn go(t: &Temp, deep: bool) -> Report {
        compare(&t.0.join("a"), &t.0.join("b"), deep, &AtomicBool::new(false), &AtomicU64::new(0)).unwrap()
    }
    fn how(r: &Report) -> Vec<(String, How)> {
        r.pairs.iter().map(|p| (p.rel.display().to_string(), p.how)).collect()
    }
    fn sample(name: &str) -> Temp {
        let t = Temp::new(name);
        for (n, a, b) in [("igual.txt", "x", "x"), ("sub/Data.txt", "abc", "abc"), ("sub/muda.txt", "abc", "abd"), ("sub/maior.txt", "abc", "abcd")] {
            for (d, s) in [("a", a), ("b", b)] {
                let p = t.put(&format!("{d}/{n}"), s);
                when(&p, if d == "b" && n != "igual.txt" { 900 } else { 0 });
            }
        }
        t.put("a/so/aqui/1.txt", "1234");
        t.put("a/so/2.txt", "12");
        t.put("b/zz.txt", "z");
        t
    }
    #[test]
    fn duas_pastas() {
        let t = sample("pastas");
        let r = go(&t, false);
        let s = |v: &[(&str, How)]| v.iter().map(|(a, b)| (a.to_string(), *b)).collect::<Vec<_>>();
        assert_eq!(how(&r), s(&[("igual.txt", How::Same), ("so", How::Left), ("sub\\Data.txt", How::Date), ("sub\\maior.txt", How::Differ), ("sub\\muda.txt", How::Date), ("zz.txt", How::Right)]));
        assert_eq!(r.pairs[1].at[0].map(|m| (m.dir, m.files, m.size)), Some((true, 2, 6)));
        let r = go(&t, true);
        assert_eq!((r.pairs[2].how, r.pairs[4].how), (How::Same, How::Differ));
        let bad = compare(&t.0.join("a"), &t.0.join("nada"), false, &AtomicBool::new(false), &AtomicU64::new(0));
        assert_eq!(bad.err().unwrap().0, 1);
        assert!(compare(&t.0, &t.0, false, &AtomicBool::new(true), &AtomicU64::new(0)).is_err());
    }
    #[test]
    fn levar() {
        let t = sample("levar");
        let (a, b, bin) = (t.0.join("a"), t.0.join("b"), t.0.join("lixo"));
        std::fs::create_dir(&bin).unwrap();
        let throw = |p: &Path| std::fs::rename(p, bin.join(p.file_name().unwrap())).is_ok();
        let r = go(&t, false);
        let run = AtomicBool::new(false);
        let was = |n: usize, i: usize| r.pairs[n].at[i];
        // O substituído vai para a lixeira, e o novo leva a data junto.
        assert_eq!(carry(&a, &b, &r.pairs[3].rel, was(3, 1), &throw, &run), Ok(1));
        assert_eq!(std::fs::read(b.join("sub/maior.txt")).unwrap(), b"abc");
        assert_eq!(std::fs::read(bin.join("maior.txt")).unwrap(), b"abcd");
        // Uma pasta inteira.
        assert_eq!(carry(&a, &b, Path::new("so"), None, &throw, &run), Ok(2));
        assert_eq!(std::fs::read(b.join("so/aqui/1.txt")).unwrap(), b"1234");
        // Mudou no destino, ou a lixeira falhou: nada se perde e nada sobra.
        std::fs::write(b.join("sub/muda.txt"), "outro tamanho").unwrap();
        assert!(carry(&a, &b, &r.pairs[4].rel, was(4, 1), &throw, &run).is_err());
        assert!(carry(&a, &b, &r.pairs[2].rel, was(2, 1), &|_| false, &run).is_err());
        assert_eq!(std::fs::read(b.join("sub/muda.txt")).unwrap(), b"outro tamanho");
        assert_eq!(std::fs::read(b.join("sub/Data.txt")).unwrap(), b"abc");
        assert!(std::fs::read_dir(b.join("sub")).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().contains("parcial")));
        assert!(carry(&a, &b, Path::new("..\\fora.txt"), None, &throw, &run).is_err());
        run.store(true, Ordering::Relaxed);
        assert!(carry(&a, &b, Path::new("igual.txt"), was(0, 1), &throw, &run).is_err());
        let r = go(&t, true);
        assert_eq!(how(&r).iter().filter(|p| p.1 != How::Same).count(), 2);
    }
    #[test]
    fn uma_pasta_dentro_da_outra() {
        let t = Temp::new("dentro");
        t.put("a/b/x.txt", "x");
        t.put("a/c/y.txt", "y");
        let (a, b, run) = (t.0.join("a"), t.0.join("a/b"), AtomicBool::new(false));
        assert!(carry(&a, &b, Path::new("b"), None, &|_| false, &run).is_err());
        assert!(!b.join("b").exists());
        assert_eq!(carry(&a, &b, Path::new("c"), None, &|_| false, &run), Ok(1));
    }
    #[test]
    fn atalhos_de_pasta_nao_sao_seguidos() {
        let t = Temp::new("atalhos");
        t.put("fora/segredo.txt", "s");
        t.put("a/x.txt", "x");
        t.put("a/elo/segredo.txt", "outro");
        std::fs::create_dir_all(t.0.join("b")).unwrap();
        // Uma junção não pede administrador, como um atalho pediria.
        let ok = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(t.0.join("b").join("elo")).arg(t.0.join("fora")).output().is_ok_and(|o| o.status.success());
        assert!(ok);
        let r = go(&t, false);
        assert_eq!(r.links, 1);
        assert_eq!(how(&r), [("elo".to_string(), How::Blind), ("x.txt".to_string(), How::Left)]);
        assert!(r.pairs.iter().filter(|p| p.how == How::Blind).all(|p| !p.goes(true) && !p.goes(false)));
        let run = AtomicBool::new(false);
        assert!(carry(&t.0.join("a"), &t.0.join("b"), Path::new("elo\\segredo.txt"), None, &|_| true, &run).is_err());
        assert_eq!(std::fs::read(t.0.join("fora/segredo.txt")).unwrap(), b"s");
        std::fs::remove_dir(t.0.join("b").join("elo")).unwrap();
    }
}
