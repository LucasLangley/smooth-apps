use crate::deflate::deflate;
use crate::{crc, stopped};
use std::fs::File;
use std::io::{BufWriter, Read, Result, Seek, SeekFrom, Write};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::FILETIME;
use windows::core::HSTRING;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

const PART: usize = 1 << 19;
const BACK: usize = 32768;
const BIG: u64 = u32::MAX as u64;

/// Já compactados: apertar de novo só gasta tempo.
const TIGHT: [&str; 34] = [
    "zip", "7z", "rar", "gz", "xz", "zst", "bz2", "cab", "jpg", "jpeg", "png", "gif", "webp", "heic", "avif", "mp3", "m4a", "aac", "ogg", "opus", "flac", "wma", "mp4", "mkv", "mov", "avi", "webm", "wmv", "m4v", "docx", "xlsx", "pptx", "apk", "jar",
];

struct Done {
    name: String,
    dir: bool,
    size: u64,
    packed: u64,
    crc: u32,
    dos: (u16, u16),
    method: u16,
    at: u64,
}
fn stamp(t: u64) -> (u16, u16) {
    let u = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut g, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let ok = unsafe { FileTimeToSystemTime(&u, &mut g).and_then(|_| SystemTimeToTzSpecificLocalTime(None, &g, &mut l)) }.is_ok();
    // O formato só conta a partir de 1980.
    if !ok || !(1980..2108).contains(&l.wYear) {
        return (0x21, 0);
    }
    ((l.wYear - 1980) << 9 | l.wMonth << 5 | l.wDay, l.wHour << 11 | l.wMinute << 5 | (l.wSecond / 2))
}
fn low(n: u64) -> [u8; 4] {
    (n.min(BIG) as u32).to_le_bytes()
}
fn local(x: &Done, wide: bool) -> Vec<u8> {
    let mut h = b"PK\x03\x04".to_vec();
    h.extend(if wide { 45u16 } else { 20 }.to_le_bytes());
    h.extend(0x800u16.to_le_bytes());
    h.extend(x.method.to_le_bytes());
    h.extend(x.dos.1.to_le_bytes());
    h.extend(x.dos.0.to_le_bytes());
    h.extend(x.crc.to_le_bytes());
    h.extend(if wide { [255; 4] } else { low(x.packed) });
    h.extend(if wide { [255; 4] } else { low(x.size) });
    h.extend((x.name.len() as u16).to_le_bytes());
    h.extend(if wide { 20u16 } else { 0 }.to_le_bytes());
    h.extend(x.name.as_bytes());
    if wide {
        h.extend([1, 0, 16, 0]);
        h.extend(x.size.to_le_bytes());
        h.extend(x.packed.to_le_bytes());
    }
    h
}

/// Tudo o que vai entrar: o caminho e o nome lá dentro. Links ficam de fora.
fn walk(v: &[PathBuf]) -> Result<Vec<(PathBuf, String, std::fs::Metadata)>> {
    let mut out = vec![];
    let mut todo: Vec<(PathBuf, String)> = v.iter().rev().filter_map(|p| Some((p.clone(), p.file_name()?.to_string_lossy().into_owned()))).collect();
    while let Some((p, name)) = todo.pop() {
        let m = std::fs::symlink_metadata(&p)?;
        if m.file_type().is_symlink() {
            continue;
        }
        if m.is_dir() {
            let mut kids: Vec<_> = std::fs::read_dir(&p)?.collect::<Result<Vec<_>>>()?;
            kids.sort_by_key(|k| std::cmp::Reverse(k.file_name()));
            todo.extend(kids.into_iter().map(|k| (k.path(), format!("{name}/{}", k.file_name().to_string_lossy()))));
            out.push((p, format!("{name}/"), m));
        } else {
            out.push((p, name, m));
        }
    }
    Ok(out)
}

/// Faz um zip com `v`, que são arquivos e pastas. `tick(feito, total)` diz se continua. Se algo
/// der errado, `to` não existe.
pub fn pack(v: &[PathBuf], to: &Path, tick: &mut impl FnMut(u64, u64) -> bool) -> Result<()> {
    let part = to.with_file_name(format!("{}.parte", to.file_name().unwrap_or_default().to_string_lossy()));
    let r = write(v, &part, tick).and_then(|_| {
        if to.exists() {
            return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists));
        }
        hide(&part, false);
        std::fs::rename(&part, to)
    });
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r
}
/// Enquanto não está pronto, não aparece na pasta.
fn hide(p: &Path, on: bool) {
    unsafe {
        let _ = SetFileAttributesW(&HSTRING::from(p), if on { FILE_ATTRIBUTE_HIDDEN } else { FILE_ATTRIBUTE_NORMAL });
    }
}
fn write(v: &[PathBuf], to: &Path, tick: &mut impl FnMut(u64, u64) -> bool) -> Result<()> {
    let all = walk(v)?;
    let total: u64 = all.iter().filter(|x| !x.2.is_dir()).map(|x| x.2.len()).sum();
    let mut w = BufWriter::with_capacity(1 << 18, File::create(to)?);
    hide(to, true);
    let mut done: Vec<Done> = Vec::with_capacity(all.len());
    let (mut at, mut read) = (0u64, 0u64);
    let team = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 8);
    for (p, name, m) in all {
        let dir = m.is_dir();
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let press = !dir && m.len() > 0 && !TIGHT.contains(&&*ext);
        let mut x = Done { name, dir, size: 0, packed: 0, crc: 0, dos: stamp(m.last_write_time()), method: if press { 8 } else { 0 }, at };
        // Perto do limite de 4 GB, o cabeçalho maior já nasce reservado.
        let wide = m.len() >= BIG - (BIG >> 6);
        let head = local(&x, wide).len() as u64;
        w.write_all(&local(&x, wide))?;
        if !dir {
            let mut f = File::open(&p)?;
            // O fim do pedaço anterior fica na frente, para as repetições atravessarem a emenda.
            let mut buf: Vec<u8> = vec![];
            loop {
                let keep = buf.len().min(BACK);
                buf.drain(..buf.len() - keep);
                let n = (&mut f).take((PART * team) as u64).read_to_end(&mut buf)?;
                let last = n < PART * team;
                x.size += n as u64;
                x.crc = crc(x.crc, &buf[keep..]);
                if press {
                    let cuts: Vec<usize> = (keep..buf.len().max(keep + 1)).step_by(PART).collect();
                    let buf = &buf;
                    let out: Vec<Vec<u8>> = std::thread::scope(|s| {
                        let v: Vec<_> = cuts
                            .iter()
                            .enumerate()
                            .map(|(i, c)| {
                                let (from, end) = (c.saturating_sub(BACK), (c + PART).min(buf.len()));
                                let close = last && i + 1 == cuts.len();
                                let job = move || deflate(&buf[from..end], c - from, close);
                                if cuts.len() == 1 { Ok(job()) } else { Err(s.spawn(job)) }
                            })
                            .collect();
                        v.into_iter().map(|j| j.unwrap_or_else(|h| h.join().unwrap())).collect()
                    });
                    for o in out {
                        x.packed += o.len() as u64;
                        w.write_all(&o)?;
                    }
                } else {
                    x.packed += n as u64;
                    w.write_all(&buf[keep..])?;
                }
                read += n as u64;
                if !tick(read, total.max(read)) {
                    return Err(stopped());
                }
                if last {
                    break;
                }
            }
            if !wide && x.size.max(x.packed) >= BIG {
                return Err(std::io::Error::other("o arquivo cresceu enquanto era lido"));
            }
            w.seek(SeekFrom::Start(at))?;
            w.write_all(&local(&x, wide))?;
            w.seek(SeekFrom::Start(at + head + x.packed))?;
        }
        at += head + x.packed;
        done.push(x);
    }
    let start = at;
    for x in &done {
        let mut more = vec![];
        for n in [x.size, x.packed, x.at] {
            if n >= BIG {
                more.extend(n.to_le_bytes());
            }
        }
        let mut h = b"PK\x01\x02".to_vec();
        let need: u16 = if more.is_empty() { 20 } else { 45 };
        h.extend(need.to_le_bytes());
        h.extend(need.to_le_bytes());
        h.extend(0x800u16.to_le_bytes());
        h.extend(x.method.to_le_bytes());
        h.extend(x.dos.1.to_le_bytes());
        h.extend(x.dos.0.to_le_bytes());
        h.extend(x.crc.to_le_bytes());
        h.extend(low(x.packed));
        h.extend(low(x.size));
        h.extend((x.name.len() as u16).to_le_bytes());
        h.extend(if more.is_empty() { 0 } else { more.len() as u16 + 4 }.to_le_bytes());
        h.extend([0; 6]);
        h.extend(if x.dir { 0x10u32 } else { 0x20 }.to_le_bytes());
        h.extend(low(x.at));
        h.extend(x.name.as_bytes());
        if !more.is_empty() {
            h.extend([1, 0]);
            h.extend((more.len() as u16).to_le_bytes());
            h.extend(more);
        }
        w.write_all(&h)?;
        at += h.len() as u64;
    }
    let (n, size) = (done.len() as u64, at - start);
    if n > 65534 || start >= BIG || size >= BIG {
        let mut h = b"PK\x06\x06".to_vec();
        h.extend(44u64.to_le_bytes());
        h.extend([45, 0, 45, 0]);
        h.extend([0; 8]);
        for v in [n, n, size, start] {
            h.extend(v.to_le_bytes());
        }
        h.extend(b"PK\x06\x07");
        h.extend([0; 4]);
        h.extend(at.to_le_bytes());
        h.extend(1u32.to_le_bytes());
        w.write_all(&h)?;
    }
    let mut h = b"PK\x05\x06".to_vec();
    h.extend([0; 4]);
    for _ in 0..2 {
        h.extend((n.min(65535) as u16).to_le_bytes());
    }
    h.extend(low(size));
    h.extend(low(start));
    h.extend([0; 2]);
    w.write_all(&h)?;
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Archive;

    fn place(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-zip-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn same(a: &Path, b: &Path) {
        let (mut x, mut y) = (walk(&[a.into()]).unwrap(), walk(&[b.into()]).unwrap());
        assert_eq!(x.len(), y.len());
        x.sort_by(|a, b| a.1.cmp(&b.1));
        y.sort_by(|a, b| a.1.cmp(&b.1));
        for (p, q) in x.iter().zip(&y) {
            assert_eq!(p.1, q.1);
            if !p.2.is_dir() {
                assert!(std::fs::read(&p.0).unwrap() == std::fs::read(&q.0).unwrap(), "{}", p.1);
                assert!(p.2.last_write_time().abs_diff(q.2.last_write_time()) <= 20_000_000, "{}", p.1);
            }
        }
    }
    fn fill(d: &Path) -> PathBuf {
        let s = d.join("Relatórios");
        std::fs::create_dir_all(s.join("ação/fundo")).unwrap();
        std::fs::create_dir_all(s.join("vazia")).unwrap();
        let long: String = (0..400_000).map(|i| format!("{},{};", i, i * 31 % 977)).collect();
        std::fs::write(s.join("números.csv"), &long).unwrap();
        std::fs::write(s.join("ação/pequeno.txt"), "olá").unwrap();
        std::fs::write(s.join("ação/fundo/nada.txt"), "").unwrap();
        std::fs::write(s.join("foto.jpg"), [7; 5000]).unwrap();
        s
    }
    #[test]
    fn faz_e_abre() {
        let d = place("volta");
        let s = fill(&d);
        let z = d.join("x.zip");
        let mut seen = 0;
        pack(&[s.clone()], &z, &mut |n, t| {
            assert!(n <= t);
            seen = n;
            true
        })
        .unwrap();
        let a = Archive::open(&z).unwrap();
        assert_eq!(a.items.len(), 8);
        assert_eq!(seen, a.items.iter().map(|i| i.size).sum::<u64>());
        assert!(std::fs::metadata(&z).unwrap().len() * 2 < seen);
        a.extract(a.items.iter(), "", &d.join("fora"), &mut |_| true).unwrap();
        same(&s, &d.join("fora/Relatórios"));
        // Só uma pasta, contada a partir da de cima.
        a.extract(a.under("Relatórios/ação"), "Relatórios", &d.join("parte"), &mut |_| true).unwrap();
        same(&s.join("ação"), &d.join("parte/ação"));
        // Nada que já existe é trocado.
        std::fs::write(d.join("parte/ação/pequeno.txt"), "meu").unwrap();
        assert!(a.extract(a.under("Relatórios/ação"), "Relatórios", &d.join("parte"), &mut |_| true).is_err());
        assert_eq!(std::fs::read_to_string(d.join("parte/ação/pequeno.txt")).unwrap(), "meu");
        // Desistir no meio não deixa resto.
        assert_eq!(pack(&[s.clone()], &d.join("y.zip"), &mut |_, _| false).unwrap_err().kind(), std::io::ErrorKind::Interrupted);
        assert!(!d.join("y.zip").exists() && !d.join("y.zip.parte").exists());
        // O que veio da internet continua marcado.
        std::fs::write(d.join("x.zip:Zone.Identifier"), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        let m = Archive::open(&z).unwrap();
        m.extract(m.items.iter(), "", &d.join("marca"), &mut |_| true).unwrap();
        assert!(std::fs::read_to_string(d.join("marca/Relatórios/números.csv:Zone.Identifier")).unwrap().contains("ZoneId=3"));
        // Estragado, percebe.
        let mut b = std::fs::read(&z).unwrap();
        b[3000] ^= 0x55;
        std::fs::write(d.join("ruim.zip"), b).unwrap();
        let r = Archive::open(&d.join("ruim.zip")).unwrap();
        assert!(r.extract(r.items.iter(), "", &d.join("ruim"), &mut |_| true).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }
    /// O `tar` do próprio Windows lê o nosso, e nós lemos o dele.
    #[test]
    fn combina_com_o_windows() {
        let d = place("tar");
        let s = fill(&d);
        let tar = || std::process::Command::new("C:\\Windows\\System32\\tar.exe");
        pack(&[s.clone()], &d.join("nosso.zip"), &mut |_, _| true).unwrap();
        std::fs::create_dir_all(d.join("a")).unwrap();
        assert!(tar().current_dir(d.join("a")).args(["-xf", "../nosso.zip"]).status().unwrap().success());
        same(&s, &d.join("a/Relatórios"));
        assert!(tar().current_dir(&d).args(["-a", "-cf", "dele.zip", "Relatórios"]).status().unwrap().success());
        let a = Archive::open(&d.join("dele.zip")).unwrap();
        a.extract(a.items.iter(), "", &d.join("b"), &mut |_| true).unwrap();
        same(&s, &d.join("b/Relatórios"));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
