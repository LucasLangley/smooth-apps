//! Arquivos divididos em pedaços: `x.7z.001` e `x.part1.rar`. Lidos um depois do outro, são um
//! arquivo só; por qualquer um deles se chega ao primeiro.
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// O recado de quando não estão todos na mesma pasta.
pub const MISSING: &str = "falta um pedaço";
pub(crate) fn missing() -> Error {
    Error::other(MISSING)
}
pub(crate) fn lacks(e: &Error) -> bool {
    e.kind() == ErrorKind::Other && e.to_string() == MISSING
}

fn name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}
/// `x.7z.001` é um pedaço de `x.7z`, cortado sem olhar o que há dentro.
pub(crate) fn sliced(p: &Path) -> Option<PathBuf> {
    let e = p.extension()?.to_str()?;
    (e.len() == 3 && e.bytes().all(|b| b.is_ascii_digit())).then(|| p.with_extension(""))
}
/// `x.part2.rar`: o que vem antes do número, e com quantas casas ele foi escrito.
fn part(n: &str) -> Option<(&str, usize)> {
    let cut = n.len().checked_sub(4).filter(|i| n.is_char_boundary(*i) && n[*i..].eq_ignore_ascii_case(".rar"))?;
    let stem = &n[..cut];
    let head = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    let wide = stem.len() - head.len();
    let dot = head.len().checked_sub(5).filter(|i| head.is_char_boundary(*i))?;
    (wide > 0 && wide < 6 && head[dot..].eq_ignore_ascii_case(".part")).then_some((head, wide))
}
/// O nome sem o que é só de pedaço, para a pasta onde o conteúdo vai sair.
pub fn stem(p: &Path) -> String {
    let p = sliced(p).unwrap_or(p.into());
    let n = name(&p);
    match part(&n) {
        Some((head, _)) if head.len() > 5 => head[..head.len() - 5].into(),
        _ => p.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
    }
}
/// Todos os pedaços, em ordem. Vazio se o primeiro não está ali.
pub(crate) fn pieces(p: &Path) -> Vec<PathBuf> {
    let run = |f: &dyn Fn(usize) -> String| -> Vec<PathBuf> { (1..100_000).map(|i| p.with_file_name(f(i))).take_while(|p| p.is_file()).collect() };
    let n = name(p);
    if sliced(p).is_some() {
        return run(&|i| format!("{}{i:03}", &n[..n.len() - 3]));
    }
    if let Some((head, wide)) = part(&n) {
        let tail = &n[n.len() - 4..];
        return (1..=wide).rev().map(|w| run(&|i| format!("{head}{i:0w$}{tail}"))).find(|v| !v.is_empty()).unwrap_or_default();
    }
    vec![p.to_path_buf()]
}

pub(crate) struct Chain {
    /// Onde cada um começa.
    files: Vec<(File, u64)>,
    len: u64,
    at: u64,
}
impl Chain {
    pub fn open(p: &Path) -> Result<Chain> {
        let v = pieces(p);
        if v.is_empty() { Err(missing()) } else { Chain::of(&v) }
    }
    /// Só este, mesmo que o nome pareça de pedaço.
    pub fn one(p: &Path) -> Result<Chain> {
        Chain::of(&[p.to_path_buf()])
    }
    fn of(v: &[PathBuf]) -> Result<Chain> {
        let (mut files, mut len) = (vec![], 0);
        for p in v {
            let f = File::open(p)?;
            let n = f.metadata()?.len();
            files.push((f, len));
            len += n;
        }
        Ok(Chain { files, len, at: 0 })
    }
    pub fn len(&self) -> u64 {
        self.len
    }
    /// Onde cada pedaço começa e acaba.
    pub fn spans(&self) -> Vec<(u64, u64)> {
        self.files.iter().enumerate().map(|(i, f)| (f.1, self.files.get(i + 1).map_or(self.len, |f| f.1))).collect()
    }
}
impl Seek for Chain {
    fn seek(&mut self, to: SeekFrom) -> Result<u64> {
        self.at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
            SeekFrom::End(n) => self.len.checked_add_signed(n),
        }
        .ok_or(ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}
impl Read for Chain {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        if self.at >= self.len || b.is_empty() {
            return Ok(0);
        }
        // O último que começa até aqui: um pedaço vazio não atrapalha.
        let i = self.files.partition_point(|f| f.1 <= self.at) - 1;
        let end = self.files.get(i + 1).map_or(self.len, |f| f.1);
        let (f, start) = &mut self.files[i];
        f.seek(SeekFrom::Start(self.at - *start))?;
        let n = b.len().min((end - self.at).min(1 << 30) as usize);
        let n = f.read(&mut b[..n])?;
        self.at += n as u64;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nomes_dos_pedacos() {
        for (a, b) in [("Fotos.part1.rar", "Fotos"), ("Fotos.PART07.RAR", "Fotos"), ("Fotos.7z.001", "Fotos"), ("a.b.zip.012", "a.b"), ("Fotos.rar", "Fotos"), (".part1.rar", ".part1"), ("é.part1.rar", "é"), ("parte1.rar", "parte1"), ("x.zip", "x")] {
            assert_eq!(stem(Path::new(a)), b, "{a}");
        }
    }
    #[test]
    fn le_de_ponta_a_ponta() {
        let d = std::env::temp_dir().join(format!("smooth-chain-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for (i, s) in ["abc", "", "defgh", "i"].iter().enumerate() {
            std::fs::write(d.join(format!("x.zip.{:03}", i + 1)), s).unwrap();
        }
        // A partir do terceiro, chega-se a todos.
        let mut c = Chain::open(&d.join("x.zip.003")).unwrap();
        let mut s = String::new();
        c.read_to_string(&mut s).unwrap();
        assert_eq!((s.as_str(), c.spans()), ("abcdefghi", vec![(0, 3), (3, 3), (3, 8), (8, 9)]));
        c.seek(SeekFrom::End(-2)).unwrap();
        s.clear();
        c.read_to_string(&mut s).unwrap();
        assert_eq!(s, "hi");
        std::fs::remove_file(d.join("x.zip.001")).unwrap();
        assert!(lacks(&Chain::open(&d.join("x.zip.003")).err().unwrap()));
        std::fs::remove_dir_all(d).unwrap();
    }
}
