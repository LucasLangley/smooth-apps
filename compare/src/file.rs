//! Ler, comparar e gravar arquivos.
use crate::text::{self, decode, encode, End, Enc, Lines};
use smooth_base::pic::Image;
use smooth_base::tr;
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Acima disto um texto se compara como qualquer outro arquivo.
const TEXT: u64 = 48 << 20;
const PICS: [&str; 13] = ["png", "jpg", "jpeg", "jpe", "bmp", "gif", "webp", "tif", "tiff", "ico", "heic", "heif", "avif"];
/// Quantos bytes se mostram em volta da primeira diferença.
pub const PEEK: u64 = 128;

/// Como o arquivo estava quando se leu, para notar se outro programa mexeu nele.
pub type Stamp = (u64, u64);
pub fn stamp(p: &Path) -> Option<Stamp> {
    std::fs::metadata(p).ok().map(|m| (m.len(), m.last_write_time()))
}
pub struct Side {
    pub path: PathBuf,
    pub lines: Lines,
    pub enc: Enc,
    pub end: (End, bool),
    /// Gravar de volta daria os mesmos bytes.
    pub exact: bool,
    pub stamp: Stamp,
}
pub struct Bytes {
    pub size: [u64; 2],
    pub first: Option<u64>,
    /// De onde se mostra, e o que há ali em cada um.
    pub from: u64,
    pub peek: [Vec<u8>; 2],
}
pub struct Pics {
    pub img: [Image; 2],
    pub size: [u64; 2],
    /// Quantos pontos mudam; `None` se as medidas não são as mesmas.
    pub apart: Option<u64>,
    pub same: bool,
}
pub enum Both {
    Text([Side; 2], bool),
    Pics(Pics),
    Bytes(Bytes),
}

fn why(e: std::io::Error) -> String {
    match e.kind() {
        ErrorKind::NotFound => tr!("Não está mais lá").into(),
        ErrorKind::PermissionDenied => tr!("O Windows não deixa abrir").into(),
        _ => e.to_string(),
    }
}
/// Um texto não tem zeros, a não ser em UTF-16, que diz no começo que é.
fn is_text(b: &[u8]) -> bool {
    matches!(b, [0xFF, 0xFE, ..] | [0xFE, 0xFF, ..]) && b.len() % 2 == 0 || !b.contains(&0)
}
fn side(p: &Path, b: &[u8], stamp: Stamp) -> Side {
    let (s, enc) = decode(b);
    let lines = text::split(&s);
    Side { path: p.into(), end: text::main_end(&lines), exact: encode(&s, enc).as_deref() == Some(b), enc, lines, stamp }
}
/// Abre os dois do jeito que serve para ambos. O erro diz de qual lado é.
pub fn open(a: &Path, b: &Path, stop: &AtomicBool) -> Result<Both, (usize, String)> {
    let pair = [a, b];
    let mut s = [(0, 0); 2];
    for i in 0..2 {
        let m = std::fs::metadata(pair[i]).map_err(|e| (i, why(e)))?;
        s[i] = (m.len(), m.last_write_time());
    }
    let pic = |p: &Path| p.extension().is_some_and(|e| PICS.contains(&&*e.to_string_lossy().to_lowercase()));
    if s.iter().all(|s| s.0 <= 200 << 20) && pic(a) && pic(b) {
        if let (Ok(x), Ok(y)) = (std::fs::read(a), std::fs::read(b)) {
            if let (Ok(i), Ok(j)) = (Image::read(&x), Image::read(&y)) {
                let apart = ((i.w, i.h) == (j.w, j.h)).then(|| i.px.chunks_exact(4).zip(j.px.chunks_exact(4)).filter(|(a, b)| a != b).count() as u64);
                return Ok(Both::Pics(Pics { img: [i, j], size: [s[0].0, s[1].0], apart, same: x == y }));
            }
        }
    }
    if s.iter().all(|s| s.0 <= TEXT) {
        let x = std::fs::read(a).map_err(|e| (0, why(e)))?;
        let y = std::fs::read(b).map_err(|e| (1, why(e)))?;
        if is_text(&x) && is_text(&y) {
            return Ok(Both::Text([side(a, &x, s[0]), side(b, &y, s[1])], x == y));
        }
    }
    bytes(a, b, stop, &AtomicU64::new(0)).map(Both::Bytes)
}
fn fill(f: &mut std::fs::File, b: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < b.len() {
        match f.read(&mut b[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}
/// Onde os dois começam a ser diferentes. `read` diz quanto já se leu.
pub fn first(a: &Path, b: &Path, stop: &AtomicBool, read: &AtomicU64) -> Result<Option<u64>, (usize, String)> {
    let mut f = std::fs::File::open(a).map_err(|e| (0, why(e)))?;
    let mut g = std::fs::File::open(b).map_err(|e| (1, why(e)))?;
    let (mut x, mut y, mut at) = (vec![0; 1 << 18], vec![0; 1 << 18], 0);
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err((0, String::new()));
        }
        let n = fill(&mut f, &mut x).map_err(|e| (0, why(e)))?;
        let m = fill(&mut g, &mut y).map_err(|e| (1, why(e)))?;
        if let Some(i) = (0..n.min(m)).find(|i| x[*i] != y[*i]).or((n != m).then_some(n.min(m))) {
            return Ok(Some(at + i as u64));
        }
        if n == 0 {
            return Ok(None);
        }
        at += n as u64;
        read.fetch_add(n as u64, Ordering::Relaxed);
    }
}
pub fn bytes(a: &Path, b: &Path, stop: &AtomicBool, read: &AtomicU64) -> Result<Bytes, (usize, String)> {
    let first = first(a, b, stop, read)?;
    let mut v = Bytes { size: [0; 2], first, from: 0, peek: [vec![], vec![]] };
    // A diferença aparece na segunda linha, com o que vem antes dela em cima.
    v.from = first.map_or(0, |n| (n / 16).saturating_sub(1) * 16);
    for (i, p) in [a, b].into_iter().enumerate() {
        let mut look = || -> std::io::Result<()> {
            let mut f = std::fs::File::open(p)?;
            v.size[i] = f.metadata()?.len();
            f.seek(SeekFrom::Start(v.from))?;
            let mut b = vec![0; PEEK as usize];
            let n = fill(&mut f, &mut b)?;
            b.truncate(n);
            v.peek[i] = b;
            Ok(())
        };
        look().map_err(|e| (i, why(e)))?;
    }
    Ok(v)
}
/// O arquivo de verdade por trás de um atalho, para a troca não pôr outro no lugar do atalho.
fn real(p: &Path) -> PathBuf {
    if p.is_symlink() { std::fs::canonicalize(p).unwrap_or(p.into()) } else { p.into() }
}
/// Grava ao lado e troca no fim: uma queda no meio não leva o que já havia. O nome do lado é sempre
/// novo, para não passar por cima de outro arquivo da pessoa.
pub fn write(p: &Path, b: &[u8]) -> Result<Stamp, String> {
    let p = real(p);
    if std::fs::metadata(&p).is_ok_and(|m| m.permissions().readonly()) {
        return Err(tr!("O arquivo está marcado como só de leitura").into());
    }
    let (new, mut f) = beside(&p).map_err(why)?;
    let r = f.write_all(b).and_then(|_| f.sync_all());
    drop(f);
    r.and_then(|_| std::fs::rename(&new, &p)).map_err(|e| {
        let _ = std::fs::remove_file(&new);
        why(e)
    })?;
    stamp(&p).ok_or_else(String::new)
}
/// Um arquivo novo, vazio, ao lado de `p`.
pub fn beside(p: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    for n in 0..100 {
        let new = p.with_file_name(format!("~smooth-{name}-{n}.parcial"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&new) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            r => return r.map(|f| (new, f)),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    /// Uma pasta só deste teste, que some no fim.
    pub struct Temp(pub PathBuf);
    impl Temp {
        pub fn new(name: &str) -> Temp {
            let p = std::env::temp_dir().join(format!("smooth-compare-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Temp(p)
        }
        pub fn put(&self, name: &str, b: impl AsRef<[u8]>) -> PathBuf {
            let p = self.0.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b).unwrap();
            p
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn go(a: &Path, b: &Path) -> Both {
        open(a, b, &AtomicBool::new(false)).unwrap_or_else(|e| panic!("{e:?}"))
    }
    #[test]
    fn cada_um_do_seu_jeito() {
        let t = Temp::new("jeitos");
        let (a, b) = (t.put("a.txt", "um\r\ndois"), t.put("b.txt", b"\xff\xfeu\0m\0\n\0"));
        let Both::Text(s, same) = go(&a, &b) else { panic!() };
        assert!(!same && s[0].exact && s[1].exact && s[1].enc == Enc::Utf16Le && s[1].lines[0].text == "um");
        // Um par de UTF-16 quebrado não volta igual: não se grava por cima.
        let c = t.put("c.txt", b"\xff\xfe\x00\xd8a\0");
        let Both::Text(s, _) = go(&a, &c) else { panic!() };
        assert!(!s[1].exact);
        let d = t.put("d.bin", b"um\0");
        assert!(matches!(go(&a, &d), Both::Bytes(_)));
        assert_eq!(open(&a, &t.0.join("nada"), &AtomicBool::new(false)).err().unwrap().0, 1);
        // Uma imagem que não é imagem ainda se compara.
        let (e, f) = (t.put("e.png", b"\0abc"), t.put("f.png", b"\0abd"));
        let Both::Bytes(v) = go(&e, &f) else { panic!() };
        assert_eq!(v.first, Some(3));
    }
    #[test]
    fn primeira_diferenca() {
        let t = Temp::new("bytes");
        let mut x: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
        let a = t.put("a", &x);
        assert_eq!(bytes(&a, &a, &AtomicBool::new(false), &AtomicU64::new(0)).unwrap().first, None);
        x[300_005] = 255;
        let b = t.put("b", &x);
        let v = bytes(&a, &b, &AtomicBool::new(false), &AtomicU64::new(0)).unwrap();
        assert_eq!((v.first, v.from), (Some(300_005), 299_984));
        assert!(v.peek[1][21] == 255 && v.peek[0].len() == PEEK as usize && v.peek[0][21] != 255);
        x[300_005] = v.peek[0][21];
        let c = t.put("c", &x[..600_000]);
        let v = bytes(&a, &c, &AtomicBool::new(false), &AtomicU64::new(0)).unwrap();
        assert_eq!((v.first, v.size), (Some(600_000), [700_000, 600_000]));
        assert!(bytes(&a, &c, &AtomicBool::new(true), &AtomicU64::new(0)).is_err());
    }
    #[test]
    fn gravar_sem_perder_nada() {
        let t = Temp::new("gravar");
        let a = t.put("a.txt", "velho");
        let mine = t.put("a.novo", "é da pessoa");
        let old = t.put("~smooth-a.txt-0.parcial", "também");
        assert_eq!(write(&a, b"novo").unwrap().0, 4);
        assert_eq!(std::fs::read(&a).unwrap(), b"novo");
        assert_eq!(std::fs::read_to_string(&mine).unwrap() + &std::fs::read_to_string(&old).unwrap(), "é da pessoatambém");
        assert_eq!(std::fs::read_dir(&t.0).unwrap().count(), 3);
        let mut p = std::fs::metadata(&a).unwrap().permissions();
        p.set_readonly(true);
        std::fs::set_permissions(&a, p.clone()).unwrap();
        assert!(write(&a, b"x").is_err());
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(false);
        std::fs::set_permissions(&a, p).unwrap();
        assert!(write(&t.0.join("sem").join("pasta.txt"), b"x").is_err());
    }
}
