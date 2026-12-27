//! O que se sabe de um arquivo, de uma pasta ou de um disco sem abri-lo.
use smooth_base::files;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

/// A soma de uma pasta, contada por outra thread enquanto a janela mostra.
#[derive(Default)]
pub struct Sum {
    pub bytes: AtomicU64,
    pub files: AtomicU64,
    pub dirs: AtomicU64,
    /// Pastas que não deixaram olhar.
    pub shut: AtomicU64,
    pub done: AtomicBool,
    /// A janela fechou ou não precisa mais.
    pub stop: AtomicBool,
}
pub fn sum(v: &[PathBuf], s: &Sum) {
    let mut left: Vec<PathBuf> = vec![];
    for p in v {
        match std::fs::symlink_metadata(p) {
            Ok(m) if m.is_dir() => left.push(p.clone()),
            Ok(m) => {
                s.bytes.fetch_add(m.len(), Relaxed);
                s.files.fetch_add(1, Relaxed);
            }
            Err(_) => {}
        }
    }
    while let Some(p) = left.pop() {
        if s.stop.load(Relaxed) {
            return;
        }
        let Ok(all) = std::fs::read_dir(&p) else {
            s.shut.fetch_add(1, Relaxed);
            continue;
        };
        for e in all.flatten() {
            let Ok(m) = e.metadata() else { continue };
            // Um atalho de pasta aponta para o que já se conta em outro lugar, ou para ela mesma.
            let link = m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && std::fs::read_link(e.path()).is_ok();
            if m.is_dir() && !link {
                s.dirs.fetch_add(1, Relaxed);
                left.push(e.path());
            } else {
                s.bytes.fetch_add(m.len(), Relaxed);
                s.files.fetch_add(1, Relaxed);
            }
        }
    }
    s.done.store(true, Relaxed);
}
/// Quanto ele ocupa de verdade no disco.
pub fn taken(p: &Path) -> Option<u64> {
    unsafe {
        let h = CreateFileW(&HSTRING::from(p.as_os_str()), FILE_READ_ATTRIBUTES.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?;
        let mut i = FILE_STANDARD_INFO::default();
        let r = GetFileInformationByHandleEx(h, FileStandardInfo, &mut i as *mut _ as _, size_of_val(&i) as u32);
        let _ = CloseHandle(h);
        r.ok().map(|_| i.AllocationSize as u64)
    }
}
#[derive(Clone, Default)]
pub struct Times {
    pub made: u64,
    pub changed: u64,
    pub used: u64,
}
pub fn times(p: &Path) -> Times {
    std::fs::metadata(p).map(|m| Times { made: m.creation_time(), changed: m.last_write_time(), used: m.last_access_time() }).unwrap_or_default()
}
/// (só leitura, escondido) de todos; `None` quando uns são e outros não.
pub fn marks(v: &[PathBuf]) -> [Option<bool>; 2] {
    [FILE_ATTRIBUTE_READONLY.0, FILE_ATTRIBUTE_HIDDEN.0].map(|bit| {
        let mut all = v.iter().filter_map(|p| std::fs::symlink_metadata(p).ok()).map(|m| m.file_attributes() & bit != 0);
        let first = all.next()?;
        all.all(|x| x == first).then_some(first)
    })
}
pub fn mark(p: &Path, hidden: bool, on: bool) -> std::io::Result<()> {
    let bit = if hidden { FILE_ATTRIBUTE_HIDDEN.0 } else { FILE_ATTRIBUTE_READONLY.0 };
    let now = std::fs::symlink_metadata(p)?.file_attributes();
    // Só estes o Windows deixa pôr assim; os outros ele mesmo cuida.
    let can = FILE_ATTRIBUTE_READONLY.0 | FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0 | FILE_ATTRIBUTE_ARCHIVE.0 | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED.0 | FILE_ATTRIBUTE_TEMPORARY.0 | FILE_ATTRIBUTE_OFFLINE.0;
    let mut to = now & can;
    to = if on { to | bit } else { to & !bit };
    let to = if to == 0 { FILE_ATTRIBUTE_NORMAL } else { FILE_FLAGS_AND_ATTRIBUTES(to) };
    unsafe { SetFileAttributesW(&HSTRING::from(p.as_os_str()), to).map_err(|_| std::io::Error::last_os_error()) }
}
fn zone(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(":Zone.Identifier");
    s.into()
}
/// O Windows anota nos arquivos que vieram da internet, e pergunta antes de abrir os perigosos.
pub fn foreign(p: &Path) -> bool {
    std::fs::read(zone(p)).is_ok_and(|b| {
        let s = String::from_utf8_lossy(&b);
        s.lines().any(|l| matches!(l.trim(), "ZoneId=3" | "ZoneId=4"))
    })
}
pub fn trust(p: &Path) -> std::io::Result<()> {
    std::fs::remove_file(zone(p))
}
#[derive(Clone, Default, Debug)]
pub struct Link {
    pub to: String,
    pub with: String,
    pub dir: String,
    pub note: String,
}
pub fn link(p: &Path) -> Option<Link> {
    if !p.extension()?.eq_ignore_ascii_case("lnk") {
        return None;
    }
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(p.as_os_str()), STGM_READ).ok()?;
        let cut = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]);
        let (mut a, mut b, mut c, mut d) = ([0u16; 1024], [0u16; 2048], [0u16; 1024], [0u16; 1024]);
        let _ = l.GetPath(&mut a, std::ptr::null_mut(), 0);
        let _ = l.GetArguments(&mut b);
        let _ = l.GetWorkingDirectory(&mut c);
        let _ = l.GetDescription(&mut d);
        Some(Link { to: cut(&a), with: cut(&b), dir: cut(&c), note: cut(&d) })
    }
}
/// O disco inteiro: total e livre.
pub fn drive(p: &Path) -> Option<(u64, u64)> {
    if p.parent().is_some() {
        return None;
    }
    let (mut all, mut free) = (0, 0);
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(p.as_os_str()), None, Some(&mut all), Some(&mut free)).ok()? };
    (all > 0).then_some((all, free))
}
/// "Documento de Texto", como o Windows chama o tipo.
pub fn kind(p: &Path) -> String {
    unsafe {
        let mut i = SHFILEINFOW::default();
        SHGetFileInfoW(&HSTRING::from(p.as_os_str()), FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut i), size_of_val(&i) as u32, SHGFI_TYPENAME);
        let n = i.szTypeName.iter().position(|c| *c == 0).unwrap_or(0);
        String::from_utf16_lossy(&i.szTypeName[..n])
    }
}
/// O programa que abre este tipo.
pub fn opener(p: &Path) -> Option<String> {
    let e = format!(".{}", p.extension()?.to_string_lossy());
    let mut b = [0u16; 512];
    let mut n = b.len() as u32;
    unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_FRIENDLYAPPNAME, &HSTRING::from(e), None, Some(PWSTR(b.as_mut_ptr())), &mut n).ok().ok()? };
    Some(String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)])).filter(|s| !s.is_empty())
}
pub fn size(n: u64) -> String {
    // Com os pontos de milhar, como nas propriedades do Windows.
    let s = n.to_string();
    let dot = if smooth_base::lang::english() { ',' } else { '.' };
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push(dot);
        }
        o.push(c);
    }
    if n < 1024 { smooth_base::tr!("{} bytes", o) } else { format!("{} ({})", files::size(n), smooth_base::tr!("{} bytes", o)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn place(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-info-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("dentro/mais")).unwrap();
        d
    }
    #[test]
    fn soma_uma_pasta() {
        let d = place("soma");
        std::fs::write(d.join("a.txt"), [0; 100]).unwrap();
        std::fs::write(d.join("dentro/mais/b.bin"), [0; 23]).unwrap();
        let s = Sum::default();
        sum(&[d.clone()], &s);
        assert_eq!((s.bytes.load(Relaxed), s.files.load(Relaxed), s.dirs.load(Relaxed), s.done.load(Relaxed)), (123, 2, 2, true));
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn marca_e_desmarca() {
        let d = place("marca");
        let (a, b) = (d.join("a.txt"), d.join("b.txt"));
        std::fs::write(&a, "1").unwrap();
        std::fs::write(&b, "2").unwrap();
        mark(&a, true, true).unwrap();
        assert_eq!((marks(&[a.clone()]), marks(&[a.clone(), b.clone()])), ([Some(false), Some(true)], [Some(false), None]));
        mark(&a, false, true).unwrap();
        assert_eq!(marks(&[a.clone()]), [Some(true), Some(true)]);
        mark(&a, false, false).unwrap();
        mark(&a, true, false).unwrap();
        assert_eq!(marks(&[a.clone(), b]), [Some(false), Some(false)]);
        assert!(!foreign(&a));
        std::fs::write(zone(&a), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        assert!(foreign(&a));
        trust(&a).unwrap();
        assert!(!foreign(&a) && a.exists());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn tamanhos() {
        let (s, dot) = (size(1_234_567), if smooth_base::lang::english() { "1,234,567" } else { "1.234.567" });
        assert!(s.contains(dot), "{s}");
        assert_eq!(size(999), smooth_base::tr!("{} bytes", 999));
    }
}
