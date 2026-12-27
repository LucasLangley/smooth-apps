use crate::chain::{lacks, missing, sliced, Chain};
use crate::bzip::Bzip;
use crate::inflate::undo;
use crate::lzma::{Lzma, Src};
use crate::ppmd8::Ppmd8;
use crate::xz::Xz;
use crate::zstd::Zstd;
use crate::lock::{Clear, Seal};
use crate::{rar, seven};
use crate::{crc, stopped};
use std::fs::File;
use std::io::{BufWriter, Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::FILETIME;
use windows::core::w;
use windows::Win32::Globalization::{GetLocaleInfoEx, MultiByteToWideChar, LOCALE_IDEFAULTCODEPAGE, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};

/// Por que um item não pode sair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Locked,
    Method,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Com "/" entre as pastas, sem barra no fim.
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub packed: u64,
    /// FILETIME.
    pub time: u64,
    pub crc: u32,
    /// `Locked` num zip abre com a senha certa em `Archive::key`.
    pub shut: Option<Why>,
    pub(crate) seal: Option<Seal>,
    pub(crate) method: u16,
    /// Onde começa, num zip; que número é, nos outros.
    pub(crate) at: u64,
}
pub struct Archive {
    pub path: PathBuf,
    pub items: Vec<Item>,
    /// A senha, para os itens que têm uma.
    pub key: Option<String>,
    delta: i64,
    /// Não é zip: quem lê é o Windows.
    other: bool,
    /// Um 7z ou rar com senha: quem lê somos nós.
    own: Option<Arc<Own>>,
    /// De onde o zip veio, quando veio da internet. O que sai dele leva a mesma marca.
    mark: Option<Vec<u8>>,
}

pub(crate) fn bad(s: &str) -> Error {
    Error::new(ErrorKind::InvalidData, s.to_string())
}
fn u16at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn u64at(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}

/// Pelo nome, um arquivo com outros dentro que sabemos abrir.
pub fn known(p: &Path) -> bool {
    let n = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    // O pedaço do meio só vale se o primeiro está ao lado.
    if let Some(whole) = sliced(p) {
        return sliced(&whole).is_none() && known(&whole) && (n.ends_with(".001") || p.with_extension("001").is_file());
    }
    let Some((stem, ext)) = n.rsplit_once('.') else { return false };
    ["zip", "7z", "rar", "tar", "tgz", "tbz2", "txz", "tzst", "cab"].contains(&ext) || ["gz", "bz2", "xz", "zst"].contains(&ext) && stem.ends_with(".tar")
}
/// Ler o índice de um tar.gz é ler o arquivo inteiro: o último visto fica guardado.
type Seen = (PathBuf, u64, Option<std::time::SystemTime>, Vec<Item>, Option<Arc<Own>>);
enum Own {
    Seven(seven::Book),
    Rar(rar::Book),
}
impl Own {
    fn open(p: &Path, key: Option<&str>) -> Result<Option<(Own, Vec<Item>)>> {
        let whole = sliced(p);
        Ok(match whole.as_deref().unwrap_or(p).extension() {
            Some(e) if e.eq_ignore_ascii_case("7z") => seven::Book::open(p, key)?.map(|(b, v)| (Own::Seven(b), v)),
            Some(e) if e.eq_ignore_ascii_case("rar") => rar::Book::open(p, key)?.map(|(b, v)| (Own::Rar(b), v)),
            _ => None,
        })
    }
}
struct Lent(Arc<Mutex<Clear>>);
impl Read for Lent {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        self.0.lock().map_err(|_| bad("os dados estão estragados"))?.read(b)
    }
}
static SEEN: std::sync::Mutex<Vec<Seen>> = std::sync::Mutex::new(vec![]);

/// Um nome que cai dentro da pasta de destino, e em nenhum outro lugar. `None` não se aproveita.
pub fn safe(name: &str) -> Option<String> {
    let mut out: Vec<String> = vec![];
    for part in name.split(['/', '\\']) {
        let p: String = part.chars().map(|c| if (c as u32) < 32 || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
        // O Windows joga fora pontos e espaços do fim, e "..  " viraria "..".
        let p = p.trim_end_matches(['.', ' ']);
        match part {
            "" | "." => continue,
            ".." => return None,
            _ if p.is_empty() => return None,
            _ => {}
        }
        let stem = p.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
        let dev = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&&*stem) || stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit();
        out.push(if dev { format!("_{p}") } else { p.to_string() });
    }
    (!out.is_empty()).then(|| out.join("/"))
}
/// De onde o arquivo veio, se veio da internet.
fn mark(p: &Path) -> Option<Vec<u8>> {
    std::fs::read(stream(p)).ok().filter(|m| m.len() < 4096)
}
fn stream(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(":Zone.Identifier");
    s.into()
}
fn text(b: &[u8], utf8: bool) -> String {
    if utf8 {
        return String::from_utf8_lossy(b).into_owned();
    }
    // Sem a marca: muitos escrevem UTF-8 assim mesmo; os antigos, a página do DOS.
    if let Ok(s) = std::str::from_utf8(b) {
        return s.into();
    }
    let page = dos_page();
    unsafe {
        let n = MultiByteToWideChar(page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, None);
        let mut w = vec![0u16; n.max(0) as usize];
        MultiByteToWideChar(page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut w));
        String::from_utf16_lossy(&w)
    }
}
/// A página do DOS neste Windows. Não vale perguntar por `CP_OEMCP`: num programa que declara
/// UTF-8 no manifesto, a resposta seria UTF-8.
fn dos_page() -> u32 {
    let mut b = [0u16; 8];
    let n = unsafe { GetLocaleInfoEx(w!("!x-sys-default-locale"), LOCALE_IDEFAULTCODEPAGE, Some(&mut b)) }.max(1) as usize;
    String::from_utf16_lossy(&b[..n - 1]).parse().ok().filter(|p| ![0, 1, 65001].contains(p)).unwrap_or(850)
}
fn dos(date: u16, time: u16) -> u64 {
    let l = SYSTEMTIME { wYear: 1980 + (date >> 9), wMonth: date >> 5 & 15, wDay: date & 31, wHour: time >> 11, wMinute: time >> 5 & 63, wSecond: (time & 31) * 2, ..Default::default() };
    let (mut g, mut u) = (SYSTEMTIME::default(), FILETIME::default());
    unsafe {
        if TzSpecificLocalTimeToSystemTime(None, &l, &mut g).is_err() || SystemTimeToFileTime(&g, &mut u).is_err() {
            return 0;
        }
    }
    (u.dwHighDateTime as u64) << 32 | u.dwLowDateTime as u64
}

impl Archive {
    pub fn open(path: &Path) -> Result<Archive> {
        Archive::open_with(path, None)
    }
    /// Alguns 7z escondem até os nomes, e sem a senha nem a lista sai. Depois da primeira vez, `open` basta.
    pub fn open_with(path: &Path, key: Option<&str>) -> Result<Archive> {
        let whole = sliced(path);
        let r = Archive::load(path, whole.as_deref().unwrap_or(path), key);
        // Sem o fim, um arquivo cortado parece só estragado.
        r.map_err(|e| if whole.is_some() && [ErrorKind::InvalidData, ErrorKind::UnexpectedEof].contains(&e.kind()) { missing() } else { e })
    }
    fn load(path: &Path, whole: &Path, key: Option<&str>) -> Result<Archive> {
        let meta = std::fs::metadata(path)?;
        let mut f = Chain::open(path)?;
        let all = f.len();
        if !whole.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) && known(path) {
            let same = |s: &Seen| s.0 == path && s.1 == all && s.2 == meta.modified().ok();
            let seen = SEEN.lock().unwrap().iter().find(|s| same(s)).map(|s| (s.3.clone(), s.4.clone()));
            let (items, own) = match seen {
                Some(v) => v,
                None => {
                    let (v, b) = match Own::open(path, key) {
                        Ok(Some((b, v))) => (v, Some(Arc::new(b))),
                        Err(e) if e.kind() == ErrorKind::PermissionDenied || lacks(&e) => return Err(e),
                        // Sem senha, ou escrito de um jeito que não conhecemos: o Windows tenta.
                        _ => (crate::other::list(path)?, None),
                    };
                    let mut s = SEEN.lock().unwrap();
                    s.retain(|s| s.0 != path);
                    // Uns poucos: duas pastas lado a lado, abas.
                    s.truncate(3);
                    s.insert(0, (path.into(), all, meta.modified().ok(), v.clone(), b.clone()));
                    (v, b)
                }
            };
            return Ok(Archive { path: path.into(), items, key: key.map(Into::into), delta: 0, other: true, own, mark: mark(path) });
        }
        let tail = all.min(66_000);
        f.seek(SeekFrom::Start(all - tail))?;
        let mut b = vec![0; tail as usize];
        f.read_exact(&mut b)?;
        let i = (0..b.len().saturating_sub(21)).rev().find(|i| b[*i..].starts_with(b"PK\x05\x06") && *i + 22 + u16at(&b, *i + 20) as usize <= b.len()).ok_or_else(|| bad("não é um arquivo zip"))?;
        let end = all - tail + i as u64;
        let (mut count, mut size, mut start) = (u16at(&b, i + 10) as u64, u32at(&b, i + 12) as u64, u32at(&b, i + 16) as u64);
        let mut close = end;
        if i >= 20 && b[i - 20..].starts_with(b"PK\x06\x07") {
            let at = u64at(&b, i - 12);
            let mut z = [0u8; 56];
            f.seek(SeekFrom::Start(at))?;
            if f.read_exact(&mut z).is_ok() && z.starts_with(b"PK\x06\x06") {
                (count, size, start) = (u64at(&z, 32), u64at(&z, 40), u64at(&z, 48));
                close = at;
            }
        }
        // Um programa na frente do zip desloca tudo.
        let delta = close as i64 - size as i64 - start as i64;
        let begin = close.checked_sub(size).ok_or_else(|| bad("o zip está incompleto"))?;
        f.seek(SeekFrom::Start(begin))?;
        let mut d = vec![0; usize::try_from(size).map_err(|_| bad("o zip está estragado"))?];
        f.read_exact(&mut d)?;
        let mut items = Vec::with_capacity(count.min(1 << 20) as usize);
        let mut p = 0;
        while p + 46 <= d.len() && d[p..].starts_with(b"PK\x01\x02") {
            let h = &d[p..];
            let (n, x, c) = (u16at(h, 28) as usize, u16at(h, 30) as usize, u16at(h, 32) as usize);
            if h.len() < 46 + n + x + c {
                return Err(bad("o zip está estragado"));
            }
            let flags = u16at(h, 8);
            let raw = &h[46..46 + n];
            let mut name = text(raw, flags & 0x800 != 0);
            let (mut packed, mut size, mut at) = (u32at(h, 20) as u64, u32at(h, 24) as u64, u32at(h, 42) as u64);
            let mut time = dos(u16at(h, 14), u16at(h, 12));
            let (mut method, mut aes) = (u16at(h, 10), None);
            let mut e = &h[46 + n..46 + n + x];
            while e.len() >= 4 {
                let (id, len) = (u16at(e, 0), u16at(e, 2) as usize);
                if e.len() < 4 + len {
                    break;
                }
                let v = &e[4..4 + len];
                match id {
                    1 => {
                        // Só vêm os que não couberam no lugar deles.
                        let mut q = v.chunks_exact(8).map(|c| u64at(c, 0));
                        for slot in [&mut size, &mut packed, &mut at] {
                            if *slot == u32::MAX as u64 {
                                *slot = q.next().ok_or_else(|| bad("o zip está estragado"))?;
                            }
                        }
                    }
                    0x5455 if len >= 5 && v[0] & 1 == 1 => time = ((u32at(v, 1) as i32 as i64 + 11_644_473_600).max(0) * 10_000_000) as u64,
                    // AES: a força da chave e a compactação de verdade.
                    0x9901 if len >= 7 && method == 99 && (1..=3).contains(&v[4]) => {
                        aes = Some(Seal::Aes(v[4], u16at(v, 0) == 1));
                        method = u16at(v, 5);
                    }
                    0x7075 if len > 5 && u32at(v, 1) == crc(0, raw) => name = String::from_utf8_lossy(&v[5..]).into_owned(),
                    _ => {}
                }
                e = &e[4 + len..];
            }
            let dir = name.ends_with(['/', '\\']) || u32at(h, 38) & 0x10 != 0 && size == 0;
            if let Some(name) = safe(&name) {
                let locked = flags & 1 != 0;
                // O bit 6 é uma cifra que quase ninguém usou.
                let shut = if ![0, 8, 9, 12, 14, 93, 95, 98].contains(&method) || locked && flags & 0x40 != 0 { Some(Why::Method) } else if locked { Some(Why::Locked) } else { None };
                let seal = locked.then(|| aes.unwrap_or(Seal::Old([h[19], h[13]])));
                items.push(Item { name, dir, size, packed, time, crc: u32at(h, 16), shut, seal, method, at });
            }
            p += 46 + n + x + c;
        }
        Ok(Archive { path: path.into(), items, key: key.map(Into::into), delta, other: false, own: None, mark: mark(path) })
    }
    /// Há algo que só sai com a senha, e a senha resolve.
    pub fn asks(&self) -> bool {
        (!self.other || self.own.is_some()) && self.items.iter().any(|i| i.shut == Some(Why::Locked) && !i.dir)
    }
    /// Se a senha em `key` é a certa. Lê o menor dos trancados; num 7z, o primeiro, que não depende de outros.
    pub fn fits(&self) -> bool {
        let one = self.items.iter().filter(|i| i.shut == Some(Why::Locked) && !i.dir).min_by_key(|i| (i.size == 0, if self.other { i.at } else { i.size }));
        // Até uns megas dá para conferir inteiro; de um grande basta o começo.
        one.is_none_or(|i| {
            let mut n = 0;
            match self.read(i, &mut std::io::sink(), &mut |k| {
                n += k;
                n < 8 << 20
            }) {
                Err(e) if e.kind() == ErrorKind::PermissionDenied => false,
                // Na cifra antiga, uma senha errada em 256 passa pela abertura e dá em lixo.
                // Num 7z a senha não tem prova nenhuma, a não ser os dados fazerem sentido; num rar, tem.
                Err(e) if [ErrorKind::InvalidData, ErrorKind::UnexpectedEof].contains(&e.kind()) => match self.own.as_deref() {
                    Some(Own::Rar(b)) => b.proves(),
                    Some(Own::Seven(_)) => false,
                    None => !matches!(i.seal, Some(Seal::Old(_))),
                },
                _ => true,
            }
        })
    }
    /// Escreve um item em `w`. `tick` recebe quantos bytes saíram e diz se continua.
    pub fn read(&self, i: &Item, w: &mut impl Write, tick: &mut impl FnMut(u64) -> bool) -> Result<()> {
        match i.shut {
            Some(Why::Locked) if self.other && self.own.is_none() || self.key.is_none() => return Err(Error::new(ErrorKind::PermissionDenied, "tem senha")),
            Some(Why::Method) => return Err(Error::new(ErrorKind::Unsupported, "usa uma compactação que este programa não conhece")),
            _ => {}
        }
        if self.other {
            return self.walk(&[i], &mut |_, pour| pour(&mut |b| {
                w.write_all(b)?;
                if tick(b.len() as u64) { Ok(()) } else { Err(stopped()) }
            }));
        }
        let mut f = Chain::open(&self.path)?;
        let at = i.at.checked_add_signed(self.delta).ok_or_else(|| bad("o zip está estragado"))?;
        f.seek(SeekFrom::Start(at))?;
        let mut h = [0u8; 30];
        f.read_exact(&mut h)?;
        if !h.starts_with(b"PK\x03\x04") {
            return Err(bad("o zip está estragado"));
        }
        f.seek(SeekFrom::Current(u16at(&h, 26) as i64 + u16at(&h, 28) as i64))?;
        let mut r = Clear::new(f.take(i.packed), i.seal, self.key.as_deref().unwrap_or_default())?;
        let (mut sum, mut n) = (0, 0u64);
        let mut out = |p: &[u8]| {
            n += p.len() as u64;
            // Mais do que o prometido é uma bomba, ou um arquivo estragado.
            if n > i.size {
                return Err(bad("os dados estão estragados"));
            }
            sum = crc(sum, p);
            w.write_all(p)?;
            if tick(p.len() as u64) { Ok(()) } else { Err(stopped()) }
        };
        let mut pour = |r: &mut dyn Read| -> Result<()> {
            let mut b = vec![0; 1 << 16];
            loop {
                let n = r.read(&mut b)?;
                if n == 0 {
                    return Ok(());
                }
                out(&b[..n])?;
            }
        };
        match i.method {
            0 => pour(&mut r)?,
            8 | 9 => undo(&mut r, &mut out, i.method == 9)?,
            m => {
                // Estes querem ser donos de onde leem, e depois ainda falta a conferência da senha.
                let lent = Arc::new(Mutex::new(r));
                let mut src: Src = Box::new(Lent(lent.clone()));
                match m {
                    12 => pour(&mut Bzip::new(src))?,
                    93 => pour(&mut Zstd::new(src))?,
                    95 => pour(&mut Xz::new(src, i.size))?,
                    98 => pour(&mut Ppmd8::new(src, i.size)?)?,
                    _ => {
                        // A versão, o tamanho do que segue, e o que segue.
                        let mut h = [0u8; 9];
                        src.read_exact(&mut h)?;
                        if u16at(&h, 2) != 5 {
                            return Err(bad("os dados estão estragados"));
                        }
                        pour(&mut Lzma::new(src, &h[4..], i.size)?.take(i.size))?;
                    }
                }
                r = Arc::into_inner(lent).and_then(|m| m.into_inner().ok()).ok_or_else(|| bad("os dados estão estragados"))?;
            }
        }
        let summed = !matches!(i.seal, Some(Seal::Aes(_, false)));
        if n != i.size || summed && sum != i.crc {
            return Err(bad("os dados estão estragados"));
        }
        r.close()
    }
    fn walk(&self, v: &[&Item], each: &mut dyn FnMut(&Item, crate::other::Pour) -> Result<()>) -> Result<()> {
        match self.own.as_deref() {
            Some(Own::Rar(b)) => b.walk(&self.path, self.key.as_deref(), v, each),
            Some(Own::Seven(b)) => b.walk(&self.path, self.key.as_deref(), v, each),
            None => crate::other::walk(&self.path, v, each),
        }
    }
    /// Os itens de uma pasta e tudo o que há dentro; vazio é o arquivo inteiro.
    pub fn under<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Item> + 'a {
        self.items.iter().filter(move |i| name.is_empty() || i.name == name || i.name.strip_prefix(name).is_some_and(|r| r.starts_with('/')))
    }
    /// Tira `v` para `to`, com o caminho contado a partir da pasta `from`. Um que falhe não para
    /// os outros; o primeiro erro volta no fim. Nada que já exista é trocado.
    pub fn extract<'a>(&self, v: impl Iterator<Item = &'a Item>, from: &str, to: &Path, tick: &mut impl FnMut(u64) -> bool) -> Result<()> {
        let mut first = None;
        // Um que falhe não para os outros, a não ser que não adiante seguir.
        let mut heard = |i: &Item, r: Result<()>| match r {
            Err(e) if e.kind() == ErrorKind::Interrupted || e.kind() == ErrorKind::StorageFull => Err(e),
            Err(e) => {
                first.get_or_insert(Error::new(e.kind(), format!("{}: {e}", i.name)));
                Ok(())
            }
            Ok(()) => Ok(()),
        };
        if self.other {
            let v: Vec<&Item> = v.collect();
            self.walk(&v, &mut |i, pour| {
                let r = self.one(i, from, to, &mut |w| pour(&mut |b| {
                    w.write_all(b)?;
                    if tick(b.len() as u64) { Ok(()) } else { Err(stopped()) }
                }));
                heard(i, r)
            })?;
            return first.map_or(Ok(()), Err);
        }
        for i in v {
            let r = self.one(i, from, to, &mut |w| self.read(i, w, tick));
            heard(i, r)?;
        }
        first.map_or(Ok(()), Err)
    }
    /// Põe um item no lugar dele, com a data e a marca de quem veio da internet.
    fn one(&self, i: &Item, from: &str, to: &Path, fill: &mut dyn FnMut(&mut BufWriter<File>) -> Result<()>) -> Result<()> {
        let rel = i.name.strip_prefix(from).unwrap_or(&i.name).trim_start_matches('/');
        let p = rel.split('/').fold(to.to_path_buf(), |p, x| p.join(x));
        if i.dir {
            return std::fs::create_dir_all(&p);
        }
        if let Some(up) = p.parent() {
            std::fs::create_dir_all(up)?;
        }
        let f = File::options().write(true).create_new(true).open(&p)?;
        let mut w = BufWriter::with_capacity(1 << 17, f);
        let r = fill(&mut w).and_then(|_| w.flush());
        if let (Ok(()), Some(m)) = (&r, &self.mark) {
            let _ = std::fs::write(stream(&p), m);
        }
        if r.is_ok() && i.time > 0 {
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(i.time.saturating_sub(116_444_736_000_000_000).saturating_mul(100));
            let _ = w.get_ref().set_modified(t);
        }
        drop(w);
        if r.is_err() {
            // Metade de um arquivo engana mais do que ajuda.
            let _ = std::fs::remove_file(&p);
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn acentos_antigos() {
        if dos_page() == 850 {
            assert_eq!(text(b"Apresenta\x87\xc6o", false), "Apresentação");
        }
        assert_eq!(text("ação".as_bytes(), false), "ação");
    }
    #[test]
    fn nomes_ficam_dentro() {
        for (a, b) in [("a/b.txt", Some("a/b.txt")), ("/raiz/x", Some("raiz/x")), ("..\\fora", None), ("a/../../b", None), ("C:\\Windows\\x", Some("C_/Windows/x")), ("a/ .. /b", None), ("a/./b", Some("a/b")), ("nul.txt", Some("_nul.txt")), ("com1", Some("_com1")), ("fim. ", Some("fim")), ("", None), ("a\0b", Some("a_b")), ("x:fluxo", Some("x_fluxo")), ("Relatório/ação.txt", Some("Relatório/ação.txt"))] {
            assert_eq!(safe(a).as_deref(), b, "{a:?}");
        }
    }
}
