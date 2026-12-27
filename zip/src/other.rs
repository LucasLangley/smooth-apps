//! 7z, rar, tar e parentes, só para ler. Quem sabe abrir é a `archiveint.dll`, que vem com o
//! Windows 11 (é a libarchive, a mesma que o Explorador usa).
use crate::rar::View;
use crate::read::{bad, safe, Item, Why};
use std::ffi::{c_char, c_int, c_void};
use std::io::{Error, ErrorKind, Result};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;
use windows::core::{s, w, PCSTR};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

type P = *mut c_void;
struct Lib {
    new: unsafe extern "C" fn() -> P,
    formats: unsafe extern "C" fn(P) -> c_int,
    filters: unsafe extern "C" fn(P) -> c_int,
    options: unsafe extern "C" fn(P, *const c_char) -> c_int,
    open: unsafe extern "C" fn(P, *const u16, usize) -> c_int,
    /// Vários lidos como um só. Os primeiros Windows 11 podem não ter.
    open_all: Option<unsafe extern "C" fn(P, *const *const u16, usize) -> c_int>,
    open_own: unsafe extern "C" fn(P, P, *const c_void, unsafe extern "C" fn(P, P, *mut *const c_void) -> isize, unsafe extern "C" fn(P, P, i64) -> i64, *const c_void) -> c_int,
    next: unsafe extern "C" fn(P, *mut P) -> c_int,
    data: unsafe extern "C" fn(P, *mut c_void, usize) -> isize,
    free: unsafe extern "C" fn(P) -> c_int,
    error: unsafe extern "C" fn(P) -> *const c_char,
    name: unsafe extern "C" fn(P) -> *const u16,
    size: unsafe extern "C" fn(P) -> i64,
    kind: unsafe extern "C" fn(P) -> u16,
    time: unsafe extern "C" fn(P) -> i64,
    locked: unsafe extern "C" fn(P) -> c_int,
}
fn lib() -> Option<&'static Lib> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    LIB.get_or_init(|| unsafe {
        // Só a do Windows, nunca uma que esteja ao lado do programa.
        let m = LoadLibraryExW(w!("archiveint.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let f = |n: PCSTR| GetProcAddress(m, n);
        macro_rules! get {
            ($n:literal) => {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(f(s!($n))?)
            };
        }
        Some(Lib {
            new: get!("archive_read_new"),
            formats: get!("archive_read_support_format_all"),
            filters: get!("archive_read_support_filter_all"),
            options: get!("archive_read_set_options"),
            open: get!("archive_read_open_filename_w"),
            open_all: f(s!("archive_read_open_filenames_w")).map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(f)),
            open_own: get!("archive_read_open2"),
            next: get!("archive_read_next_header"),
            data: get!("archive_read_data"),
            free: get!("archive_read_free"),
            error: get!("archive_error_string"),
            name: get!("archive_entry_pathname_w"),
            size: get!("archive_entry_size"),
            kind: get!("archive_entry_filetype"),
            time: get!("archive_entry_mtime"),
            locked: get!("archive_entry_is_encrypted"),
        })
    })
    .as_ref()
}

const DIR: u16 = 0o040000;
const FILE: u16 = 0o100000;

/// Um arquivo aberto, lido do começo ao fim.
pub(crate) struct Reel(&'static Lib, P, *mut View);
impl Drop for Reel {
    fn drop(&mut self) {
        unsafe {
            (self.0.free)(self.1);
            // Só depois: até ali o leitor ainda podia chamá-lo.
            if !self.2.is_null() {
                drop(Box::from_raw(self.2));
            }
        }
    }
}
impl Reel {
    fn open(p: &Path) -> Result<Reel> {
        // Assim o erro de quem não pode ler, ou não achou, é o do Windows.
        std::fs::File::open(p)?;
        let r = Reel::new(std::ptr::null_mut())?;
        let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain([0]).collect() };
        let bad = if crate::chain::sliced(p).is_some() {
            let v: Vec<_> = crate::chain::pieces(p).iter().map(|p| wide(p)).collect();
            let list: Vec<_> = v.iter().map(|w| w.as_ptr()).chain([std::ptr::null()]).collect();
            let open = r.0.open_all.ok_or_else(|| Error::new(ErrorKind::Unsupported, "este Windows não junta os pedaços"))?;
            unsafe { open(r.1, list.as_ptr(), 1 << 16) }
        } else {
            unsafe { (r.0.open)(r.1, wide(p).as_ptr(), 1 << 16) }
        };
        if bad != 0 {
            return Err(r.oops());
        }
        Ok(r)
    }
    /// Lê o que `v` for entregando, em vez de um arquivo do disco.
    pub fn over(v: Box<View>) -> Result<Reel> {
        let r = Reel::new(Box::into_raw(v))?;
        if unsafe { (r.0.open_own)(r.1, r.2 as _, std::ptr::null(), View::read, View::skip, std::ptr::null()) } != 0 {
            return Err(r.oops());
        }
        Ok(r)
    }
    fn new(v: *mut View) -> Result<Reel> {
        let l = lib().ok_or_else(|| Error::new(ErrorKind::Unsupported, "este Windows não tem o leitor"))?;
        let r = Reel(l, unsafe { (l.new)() }, v);
        if r.1.is_null() {
            return Err(ErrorKind::OutOfMemory.into());
        }
        unsafe {
            (l.filters)(r.1);
            (l.formats)(r.1);
            // Os nomes não passam pela página de código do Windows.
            (l.options)(r.1, c"hdrcharset=UTF-8".as_ptr());
        }
        Ok(r)
    }
    fn oops(&self) -> Error {
        // O leitor não sabe o que houve do nosso lado.
        if let Some(e) = unsafe { self.2.as_mut() }.and_then(|v| v.oops.take()) {
            return e;
        }
        let s = unsafe { (self.0.error)(self.1) };
        let s = if s.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(s) }.to_string_lossy().to_lowercase() };
        if s.contains("encrypt") || s.contains("passphrase") || s.contains("password") {
            Error::new(ErrorKind::PermissionDenied, "tem senha")
        } else if s.contains("unsupported") || s.contains("not supported") {
            Error::new(ErrorKind::Unsupported, "usa uma compactação que este Windows não conhece")
        } else {
            bad("os dados estão estragados")
        }
    }
    /// O próximo, ou nada no fim.
    fn next(&self) -> Result<Option<P>> {
        let mut e = std::ptr::null_mut();
        match unsafe { (self.0.next)(self.1, &mut e) } {
            1 => Ok(None),
            // Um aviso não impede de seguir.
            0 | -20 => Ok(Some(e)),
            _ => Err(self.oops()),
        }
    }
    fn data(&self, size: u64, out: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
        // Num rar, pedir os dados de um arquivo vazio dá erro.
        if size == 0 {
            return Ok(());
        }
        let (mut b, mut n) = (vec![0u8; 1 << 17], 0u64);
        loop {
            match unsafe { (self.0.data)(self.1, b.as_mut_ptr() as _, b.len()) } {
                0 => break,
                k if k > 0 => {
                    n += k as u64;
                    // Mais do que o prometido é uma bomba, ou um arquivo estragado.
                    if n > size {
                        return Err(bad("os dados estão estragados"));
                    }
                    out(&b[..k as usize])?;
                }
                _ => return Err(self.oops()),
            }
        }
        if n == size { Ok(()) } else { Err(bad("os dados estão estragados")) }
    }
}

pub fn list(p: &Path) -> Result<Vec<Item>> {
    list_of(&Reel::open(p)?)
}
pub(crate) fn list_of(r: &Reel) -> Result<Vec<Item>> {
    let (mut out, mut at) = (vec![], 0u64);
    loop {
        let e = match r.next() {
            Ok(None) => return Ok(out),
            Ok(Some(e)) => e,
            // Cortado no meio: o que veio antes ainda serve.
            Err(_) if !out.is_empty() => return Ok(out),
            Err(e) => return Err(e),
        };
        let (l, id) = (r.0, at);
        at += 1;
        unsafe {
            let (name, kind) = ((l.name)(e), (l.kind)(e));
            // Atalhos e coisas de outros sistemas ficam de fora: um atalho pode apontar para longe.
            if name.is_null() || kind != DIR && kind != FILE {
                continue;
            }
            let name = String::from_utf16_lossy(windows::core::PCWSTR(name).as_wide());
            let Some(name) = safe(&name) else { continue };
            let size = (l.size)(e).max(0) as u64;
            let time = (((l.time)(e) as i128 + 11_644_473_600).clamp(0, 1 << 40) * 10_000_000) as u64;
            let time = if (l.time)(e) == 0 { 0 } else { time };
            let shut = ((l.locked)(e) > 0).then_some(Why::Locked);
            out.push(Item { name, dir: kind == DIR, size: if kind == DIR { 0 } else { size }, packed: 0, time, crc: 0, shut, seal: None, method: 0, at: id });
        }
    }
}
/// Passa uma vez só pelo arquivo e entrega os escolhidos, na ordem em que estão: num 7z, cada um
/// depende dos de antes. `each` recebe o item e de onde tirar os dados.
pub fn walk(p: &Path, items: &[&Item], each: &mut dyn FnMut(&Item, Pour) -> Result<()>) -> Result<()> {
    walk_of(&Reel::open(p)?, items, &mut |i, pour| each(i, &mut |out| if i.shut.is_some() { Err(Error::new(ErrorKind::PermissionDenied, "tem senha")) } else { pour(out) }))
}
pub(crate) fn walk_of(r: &Reel, items: &[&Item], each: &mut dyn FnMut(&Item, Pour) -> Result<()>) -> Result<()> {
    let mut v = items.to_vec();
    v.sort_by_key(|i| i.at);
    let mut at = 0;
    for i in v {
        while at <= i.at {
            if r.next()?.is_none() {
                return Err(bad("os dados estão estragados"));
            }
            at += 1;
        }
        each(i, &mut |out| r.data(i.size, out))?;
    }
    Ok(())
}
/// Despeja os dados de um item, aos pedaços.
pub type Pour<'a> = &'a mut dyn FnMut(&mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()>;

#[cfg(test)]
mod tests {
    use crate::{known, Archive};
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};
    /// O `tar` do Windows também sabe escrever 7z.
    fn make(d: &Path, name: &str, how: &[&str]) -> PathBuf {
        let z = d.join(name);
        let ok = std::process::Command::new("C:\\Windows\\System32\\tar.exe").current_dir(d).args(how).arg(&z).arg("Relatórios").status().unwrap().success();
        assert!(ok, "{name}");
        z
    }
    fn check(z: &Path, d: &Path) {
        let a = Archive::open(z).unwrap();
        let mut v: Vec<_> = a.items.iter().filter(|i| !i.dir).map(|i| (i.name.as_str(), i.size)).collect();
        v.sort();
        assert_eq!(v, [("Relatórios/ano/ação.txt", 7), ("Relatórios/grande.bin", 300_000), ("Relatórios/vazio.txt", 0)], "{z:?}");
        // Um só, do meio.
        let one = a.items.iter().find(|i| i.name.ends_with("ação.txt")).unwrap();
        let mut b = vec![];
        a.read(one, &mut b, &mut |_| true).unwrap();
        assert_eq!(b, "olá é".as_bytes());
        // Tudo, e só uma pasta contada a partir dela.
        let to = d.join(format!("fora-{}", z.extension().unwrap().to_string_lossy()));
        a.extract(a.items.iter(), "", &to, &mut |_| true).unwrap();
        assert_eq!(std::fs::read(to.join("Relatórios/grande.bin")).unwrap(), std::fs::read(d.join("Relatórios/grande.bin")).unwrap());
        assert!(to.join("Relatórios/vazio.txt").is_file());
        a.extract(a.under("Relatórios/ano"), "Relatórios", &to.join("so"), &mut |_| true).unwrap();
        assert!(to.join("so/ano/ação.txt").is_file() && !to.join("so/grande.bin").exists());
        // Nada é trocado, e parar para na hora.
        assert!(a.extract(a.items.iter(), "", &to, &mut |_| true).is_err());
        assert_eq!(a.extract(a.items.iter(), "", &to.join("para"), &mut |_| false).unwrap_err().kind(), ErrorKind::Interrupted);
        let old = std::fs::metadata(to.join("Relatórios/ano/ação.txt")).unwrap().modified().unwrap();
        assert!(old.elapsed().unwrap().as_secs() > 86_000, "a data fica");
    }
    fn place(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-outros-{n}-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Relatórios/ano")).unwrap();
        std::fs::write(d.join("Relatórios/ano/ação.txt"), "olá é").unwrap();
        std::fs::File::options().write(true).open(d.join("Relatórios/ano/ação.txt")).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(86_400)).unwrap();
        std::fs::write(d.join("Relatórios/grande.bin"), (0..300_000u32).map(|i| (i.wrapping_mul(i) >> 7) as u8).collect::<Vec<_>>()).unwrap();
        std::fs::write(d.join("Relatórios/vazio.txt"), "").unwrap();
        d
    }
    #[test]
    fn sete_zip_e_tar() {
        let d = place("a");
        for (n, how) in [("a.7z", &["--format=7zip", "-cf"][..]), ("a.tar", &["-cf"]), ("a.tar.gz", &["-czf"]), ("a.txz", &["-cJf"])] {
            check(&make(&d, n, how), &d);
        }
        // Estragado: avisa, e não deixa metade.
        let z = make(&d, "ruim.7z", &["--format=7zip", "-cf"]);
        let mut b = std::fs::read(&z).unwrap();
        let n = b.len();
        b[n / 3..n / 3 + 40].fill(0xAA);
        // Num arquivo novo: o antivírus ainda pode estar lendo o que o tar acabou de criar.
        let z = d.join("estragado.7z");
        std::fs::write(&z, &b).unwrap();
        let a = Archive::open(&z).unwrap();
        assert!(a.extract(a.items.iter(), "", &d.join("ruim"), &mut |_| true).is_err());
        assert!(!d.join("ruim/Relatórios/grande.bin").exists());
        std::fs::write(d.join("nada.rar"), "não sou um rar").unwrap();
        assert!(Archive::open(&d.join("nada.rar")).is_err());
        assert_eq!(Archive::open(&d.join("sumiu.7z")).err().unwrap().kind(), ErrorKind::NotFound);
        // O antivírus ainda pode estar olhando algum deles.
        let _ = std::fs::remove_dir_all(d);
    }
    /// Precisa do WinRAR instalado: ninguém mais faz .rar.
    #[test]
    #[ignore]
    fn rar() {
        let rar = "C:\\Program Files\\WinRAR\\Rar.exe";
        let d = place("r");
        for (n, how) in [("a.rar", vec!["a", "-r", "-idq"]), ("solido.rar", vec!["a", "-r", "-s", "-idq"])] {
            assert!(std::process::Command::new(rar).current_dir(&d).args(how).args([n, "Relatórios"]).status().unwrap().success());
            check(&d.join(n), &d);
            std::fs::remove_dir_all(d.join("fora-rar")).unwrap();
        }
        for (n, p) in [("dados.rar", "-psegredo"), ("nomes.rar", "-hpsegredo")] {
            assert!(std::process::Command::new(rar).current_dir(&d).args(["a", "-r", "-idq", p, n, "Relatórios"]).status().unwrap().success());
            let e = match Archive::open(&d.join(n)) {
                Err(e) => e,
                Ok(a) => a.extract(a.items.iter(), "", &d.join(format!("x{n}")), &mut |_| true).unwrap_err(),
            };
            assert_eq!(e.kind(), ErrorKind::PermissionDenied, "{n}: {e}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn conhece_pelo_nome() {
        for n in ["a.zip", "A.ZIP", "b.7z", "c.rar", "d.tar", "e.tar.gz", "f.tgz", "g.tar.zst", "h.cab"] {
            assert!(known(Path::new(n)), "{n}");
        }
        for n in ["a.gz", "zip", "b.docx", "c.iso", "d.jar", ""] {
            assert!(!known(Path::new(n)), "{n}");
        }
    }
}
