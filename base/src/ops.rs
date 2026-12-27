//! O que mexe nos arquivos. Tudo passa pelo mecanismo do próprio Windows (`IFileOperation`):
//! é ele que pergunta quando há conflito, mostra o progresso, pede permissão e manda para a
//! Lixeira. Aqui não existe apagar de vez.
use crate::undo::{Step, Trace};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Copy(Vec<PathBuf>, PathBuf),
    Move(Vec<PathBuf>, PathBuf),
    Rename(PathBuf, String),
    Recycle(Vec<PathBuf>),
}

impl Op {
    /// Os caminhos que devem existir depois, para deixá-los escolhidos.
    pub fn after(&self) -> Vec<PathBuf> {
        match self {
            Op::Copy(v, to) | Op::Move(v, to) => v.iter().filter_map(|p| Some(to.join(p.file_name()?))).collect(),
            Op::Rename(p, n) => vec![p.with_file_name(n)],
            Op::Recycle(_) => vec![],
        }
    }
}

thread_local! {
    /// O que copiamos por último, para reconhecer quando outro programa copia outra coisa.
    static OURS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// Os arquivos no ponteiro saíram desta janela.
    static DRAGGING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn item(p: &Path) -> Result<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(p.as_os_str()), None) }
}

/// Faz e espera acabar. A thread precisa de COM. `quiet` é para os testes: nenhuma janela.
/// Devolve se foi até o fim.
pub fn run(op: &Op, owner: isize, quiet: bool) -> Result<bool> {
    run_noted(op, owner, quiet).map(|r| r.0)
}
/// O mesmo, e conta como desfazer.
pub fn run_noted(op: &Op, owner: isize, quiet: bool) -> Result<(bool, Vec<Step>)> {
    unsafe {
        let f: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        let mut flags = FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | FOFX_ADDUNDORECORD | FOFX_SHOWELEVATIONPROMPT;
        if quiet {
            flags = FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | FOF_SILENT | FOF_NOERRORUI | FOF_NOCONFIRMATION;
        } else {
            f.SetOwnerWindow(HWND(owner as _))?;
        }
        match op {
            Op::Copy(v, to) | Op::Move(v, to) => {
                let copy = matches!(op, Op::Copy(..));
                // Copiar para a mesma pasta faz "nome - Cópia" em vez de perguntar.
                if copy && v.iter().all(|p| p.parent() == Some(to)) {
                    flags |= FOF_RENAMEONCOLLISION;
                }
                let dir = item(to)?;
                for p in v {
                    if copy {
                        f.CopyItem(&item(p)?, &dir, PCWSTR::null(), None)?;
                    } else {
                        f.MoveItem(&item(p)?, &dir, PCWSTR::null(), None)?;
                    }
                }
            }
            Op::Rename(p, n) => f.RenameItem(&item(p)?, &HSTRING::from(n), None)?,
            Op::Recycle(v) => {
                // Sem confirmar, porque dá para voltar atrás; mas se algo não couber na Lixeira
                // o Windows avisa antes de apagar de vez.
                flags |= FOFX_RECYCLEONDELETE | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING;
                for p in v {
                    f.DeleteItem(&item(p)?, None)?;
                }
            }
        }
        f.SetOperationFlags(flags)?;
        let notes = Trace::on(&f)?;
        f.PerformOperations()?;
        let done = !f.GetAnyOperationsAborted()?.as_bool();
        if let (Op::Rename(..), true) = (op, done) {
            // Numa pasta que o Windows traduz, a tradução continuaria aparecendo no lugar do nome novo.
            for p in op.after().iter().filter(|p| crate::files::one(p).is_some_and(|e| e.alias.is_some())) {
                let _ = SHRemoveLocalizedName(&HSTRING::from(p.as_os_str()));
            }
        }
        Ok((done, notes.take()))
    }
}

fn numbered(stem: &str, ext: &str, n: usize) -> String {
    if n == 1 { format!("{stem}{ext}") } else { format!("{stem} ({n}){ext}") }
}
/// Um nome que ainda não existe em `dir`: "nome.ext", "nome (2).ext"…
pub fn free(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    (1..).map(|n| dir.join(numbered(stem, ext, n))).find(|p| !exists(p)).unwrap()
}
/// "Nova pasta", ou "Nova pasta (2)" e assim por diante.
pub fn new_folder(dir: &Path) -> std::io::Result<PathBuf> {
    for n in 1.. {
        let p = dir.join(numbered("Nova pasta", "", n));
        match std::fs::create_dir(&p) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            r => return r.map(|_| p),
        }
    }
    unreachable!()
}

/// O que o Windows não aceita num nome.
pub fn allowed(c: char) -> bool {
    !c.is_control() && !r#"\/:*?"<>|"#.contains(c)
}

/// Soltar `from` em `to`: `Some(true)` move, `Some(false)` copia, `None` não faz sentido.
pub fn verdict(from: &[PathBuf], to: &Path, ctrl: bool, shift: bool, can: DROPEFFECT) -> Option<bool> {
    if from.is_empty() || from.iter().any(|p| to.starts_with(p)) {
        return None;
    }
    let same_disk = from.iter().all(|p| p.components().next() == to.components().next());
    let mut go = if ctrl { false } else { shift || same_disk };
    if go && from.iter().all(|p| p.parent() == Some(to)) {
        return None;
    }
    if go && can & DROPEFFECT_MOVE == DROPEFFECT_NONE {
        go = false;
    }
    (go || can & DROPEFFECT_COPY != DROPEFFECT_NONE).then_some(go)
}

// ---- objetos do Windows ----------------------------------------------------------------------

struct Ids(Vec<*const ITEMIDLIST>);
impl Drop for Ids {
    fn drop(&mut self) {
        self.0.iter().for_each(|p| unsafe { ILFree(Some(*p)) });
    }
}
pub fn id(p: &Path) -> Result<*mut ITEMIDLIST> {
    let mut out = std::ptr::null_mut();
    unsafe { SHParseDisplayName(&HSTRING::from(p.as_os_str()), None, &mut out, 0, None)? };
    Ok(out)
}
pub(crate) fn array(v: &[PathBuf]) -> Result<IShellItemArray> {
    let mut ids = Ids(vec![]);
    for p in v {
        ids.0.push(id(p)?);
    }
    unsafe { SHCreateShellItemArrayFromIDLists(&ids.0) }
}

fn effect_format() -> FORMATETC {
    let cf = unsafe { RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT) };
    FORMATETC { cfFormat: cf as u16, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}
const FILES: FORMATETC = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };

/// Os arquivos num pacote que o Explorador e os outros programas entendem.
pub fn package(v: &[PathBuf], cut: Option<bool>) -> Result<IDataObject> {
    unsafe {
        let d: IDataObject = array(v)?.BindToHandler(None, &BHID_DataObject)?;
        if let Some(cut) = cut {
            let h = GlobalAlloc(GMEM_MOVEABLE, 4)?;
            let p = GlobalLock(h) as *mut u32;
            // Copiar é "copiar ou criar atalho", como o Explorador escreve.
            *p = if cut { DROPEFFECT_MOVE.0 } else { (DROPEFFECT_COPY | DROPEFFECT_LINK).0 };
            let _ = GlobalUnlock(h);
            let m = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: h }, pUnkForRelease: std::mem::ManuallyDrop::new(None) };
            // O pacote passa a ser dono da memória.
            d.SetData(&effect_format(), &m, true)?;
        }
        Ok(d)
    }
}
pub fn unpack(d: &IDataObject) -> Vec<PathBuf> {
    unsafe {
        let Ok(mut m) = d.GetData(&FILES) else { return vec![] };
        let h = HDROP(m.u.hGlobal.0);
        let n = DragQueryFileW(h, u32::MAX, None);
        let v = (0..n)
            .map(|i| {
                let mut b = vec![0u16; DragQueryFileW(h, i, None) as usize + 1];
                let n = DragQueryFileW(h, i, Some(&mut b)) as usize;
                PathBuf::from(HSTRING::from_wide(&b[..n]).to_os_string())
            })
            .collect();
        ReleaseStgMedium(&mut m);
        v
    }
}
fn wants_move(d: &IDataObject) -> bool {
    unsafe {
        let Ok(mut m) = d.GetData(&effect_format()) else { return false };
        let p = GlobalLock(m.u.hGlobal) as *const u32;
        let cut = !p.is_null() && *p & DROPEFFECT_MOVE.0 != 0 && *p & DROPEFFECT_COPY.0 == 0;
        let _ = GlobalUnlock(m.u.hGlobal);
        ReleaseStgMedium(&mut m);
        cut
    }
}

pub fn put(v: &[PathBuf], cut: bool) -> Result<()> {
    unsafe { OleSetClipboard(&package(v, Some(cut))?)? };
    OURS.set(turn());
    Ok(())
}
/// A área de transferência ainda tem o que pusemos nela.
pub fn ours() -> bool {
    OURS.get() != 0 && OURS.get() == turn()
}
/// Esvazia, depois de colar o que foi recortado.
pub fn drop_held() {
    unsafe {
        let _ = OleSetClipboard(None);
    }
}
/// Deixa na área de transferência o que copiamos, mesmo com o programa fechado.
pub fn keep() {
    if ours() {
        unsafe {
            let _ = OleFlushClipboard();
        }
    }
}
/// Os arquivos copiados ou recortados, aqui ou em outro programa, e se são para mover.
pub fn held() -> Option<(Vec<PathBuf>, bool)> {
    let d = unsafe { OleGetClipboard() }.ok()?;
    let v = unpack(&d);
    (!v.is_empty()).then(|| (v, wants_move(&d)))
}
pub fn any_held() -> bool {
    unsafe { IsClipboardFormatAvailable(CF_HDROP.0 as u32) }.is_ok()
}
pub fn turn() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}
thread_local! {
    static HELD_TEXT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    pub(crate) static HELD_IMAGE: std::cell::RefCell<Option<Vec<u8>>> = const { std::cell::RefCell::new(None) };
}
/// As versões de teste copiam e colam só dentro delas, sem tocar no que a pessoa copiou.
pub fn pretend() -> bool {
    cfg!(debug_assertions)
}
pub fn put_text(h: HWND, s: &str) -> Result<()> {
    if pretend() {
        HELD_TEXT.set(Some(s.into()));
        return Ok(());
    }
    let u: Vec<u16> = s.encode_utf16().chain([0]).collect();
    unsafe {
        OpenClipboard(Some(h))?;
        let r = (|| {
            EmptyClipboard()?;
            let g = GlobalAlloc(GMEM_MOVEABLE, u.len() * 2)?;
            std::ptr::copy_nonoverlapping(u.as_ptr(), GlobalLock(g) as *mut u16, u.len());
            let _ = GlobalUnlock(g);
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(g.0))).map(|_| ())
        })();
        let _ = CloseClipboard();
        r
    }
}
pub fn text() -> Option<String> {
    if pretend() {
        return HELD_TEXT.with_borrow(|t| t.clone());
    }
    unsafe {
        OpenClipboard(None).ok()?;
        let read = || {
            let h = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?.0);
            let p = GlobalLock(h) as *const u16;
            if p.is_null() {
                return None;
            }
            let most = GlobalSize(h) / 2;
            let n = (0..most).position(|i| *p.add(i) == 0).unwrap_or(most);
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            let _ = GlobalUnlock(h);
            Some(s)
        };
        let s = read();
        let _ = CloseClipboard();
        s
    }
}

pub fn properties(h: HWND, v: &[PathBuf]) -> Result<()> {
    unsafe {
        match v {
            [one] => {
                let _ = SHObjectProperties(Some(h), SHOP_FILEPATH, &HSTRING::from(one.as_os_str()), PCWSTR::null());
                Ok(())
            }
            _ => SHMultiFileProperties(&package(v, None)?, 0),
        }
    }
}

/// Avisa a janela quando algo muda numa pasta. Guarda o número para desligar depois.
pub fn watch(h: HWND, p: &Path) -> u32 {
    unsafe {
        let Ok(i) = id(p) else { return 0 };
        let e = SHChangeNotifyEntry { pidl: i, fRecursive: false.into() };
        let n = SHChangeNotifyRegister(h, SHCNRF_InterruptLevel | SHCNRF_ShellLevel, (SHCNE_DISKEVENTS).0 as i32, crate::win::CHANGED, 1, &e);
        ILFree(Some(i));
        n
    }
}
pub fn unwatch(n: u32) {
    if n != 0 {
        unsafe {
            let _ = SHChangeNotifyDeregister(n);
        }
    }
}

// ---- arrastar --------------------------------------------------------------------------------

/// Leva os arquivos com o ponteiro. Só volta quando forem soltos.
pub fn drag(h: HWND, v: &[PathBuf]) -> Result<()> {
    unsafe {
        let d = package(v, None)?;
        // Quem recebe é que move; por isso nada é apagado aqui, seja qual for a resposta.
        DRAGGING.set(true);
        let r = SHDoDragDrop(Some(h), &d, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK);
        DRAGGING.set(false);
        r.map(|_| ())
    }
}

/// Os arquivos no ponteiro saíram desta janela.
pub fn dragging() -> bool {
    DRAGGING.get()
}

/// Outro programa nosso, na mesma pasta que este: "Files", "Play"…
pub fn sibling(name: &str) -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    [format!("Smooth {name}.exe"), format!("smooth-{}.exe", name.to_lowercase())].iter().map(|n| me.with_file_name(n)).find(|p| p.is_file())
}
/// Abre no programa nosso, se ele estiver aqui; senão, no do Windows.
pub fn open_in(name: &str, p: &Path) {
    if sibling(name).is_some_and(|x| std::process::Command::new(x).arg(p).spawn().is_ok()) {
        return;
    }
    let p = p.to_path_buf();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        crate::files::open(&p);
        CoUninitialize();
    });
}
/// Mostra o arquivo escolhido na pasta dele.
pub fn reveal(p: &Path) {
    use std::os::windows::process::CommandExt;
    if sibling("Files").is_some_and(|x| std::process::Command::new(x).arg(p).spawn().is_ok()) {
        return;
    }
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
}
pub fn exists(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(s: &str) -> PathBuf {
        s.into()
    }
    #[test]
    fn soltar_faz_o_que_se_espera() {
        let all = DROPEFFECT_COPY | DROPEFFECT_MOVE;
        let v = [p(r"C:\a\x.txt")];
        assert_eq!(verdict(&v, &p(r"C:\b"), false, false, all), Some(true));
        assert_eq!(verdict(&v, &p(r"D:\b"), false, false, all), Some(false));
        assert_eq!(verdict(&v, &p(r"D:\b"), false, true, all), Some(true));
        assert_eq!(verdict(&v, &p(r"C:\b"), true, false, all), Some(false));
        // Na própria pasta não move, mas Ctrl faz uma cópia.
        assert_eq!(verdict(&v, &p(r"C:\a"), false, false, all), None);
        assert_eq!(verdict(&v, &p(r"C:\a"), true, false, all), Some(false));
        // Uma pasta não entra nela mesma.
        assert_eq!(verdict(&[p(r"C:\a")], &p(r"C:\a\b"), true, false, all), None);
        assert_eq!(verdict(&v, &p(r"C:\b"), false, false, DROPEFFECT_COPY), Some(false));
        assert_eq!(verdict(&v, &p(r"C:\b"), true, false, DROPEFFECT_MOVE), None);
    }
    /// Uma área de transferência só do teste: a de quem está usando o computador não é tocada.
    unsafe fn apart() -> windows::Win32::System::StationsAndDesktops::HWINSTA {
        use windows::Win32::System::StationsAndDesktops::*;
        unsafe {
            let old = GetProcessWindowStation().unwrap();
            let st = CreateWindowStationW(PCWSTR::null(), 0, 0x37f, None).unwrap();
            SetProcessWindowStation(st).unwrap();
            let d = CreateDesktopW(w!("teste"), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), 0x1ff, None).unwrap();
            SetThreadDesktop(d).unwrap();
            OleInitialize(None).unwrap();
            old
        }
    }
    #[test]
    fn copia_move_e_renomeia_de_verdade() {
        let old = unsafe { apart() };
        let d = std::env::temp_dir().join(format!("smooth-files-ops-{}", std::process::id()));
        let (a, b) = (d.join("a"), d.join("b"));
        std::fs::create_dir_all(a.join("pasta")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("ação.txt"), "um").unwrap();
        std::fs::write(a.join("pasta/dentro.txt"), "dois").unwrap();
        let both = vec![a.join("ação.txt"), a.join("pasta")];

        // Copiar passa pela área de transferência e deixa o original.
        put(&both, false).unwrap();
        assert!(ours() && any_held());
        assert_eq!(held(), Some((both.clone(), false)));
        assert!(crate::native::Shell::open(HWND::default(), &both, false).unwrap().read(None).len() > 3);
        let op = Op::Copy(both.clone(), b.clone());
        assert!(run(&op, 0, true).unwrap());
        assert!(op.after().iter().all(|p| exists(p)) && both.iter().all(|p| exists(p)));
        assert_eq!(std::fs::read_to_string(b.join("pasta/dentro.txt")).unwrap(), "dois");

        // Na mesma pasta faz outra, sem trocar a primeira.
        assert!(run(&Op::Copy(vec![b.join("ação.txt")], b.clone()), 0, true).unwrap());
        assert_eq!(std::fs::read_dir(&b).unwrap().count(), 3);

        // Recortar tira de um lugar e põe no outro.
        let c = new_folder(&d).unwrap();
        assert_eq!(new_folder(&d).unwrap().file_name().unwrap(), "Nova pasta (2)");
        put(&both, true).unwrap();
        assert_eq!(held(), Some((both.clone(), true)));
        assert!(run(&Op::Move(both.clone(), c.clone()), 0, true).unwrap());
        assert!(both.iter().all(|p| !exists(p)) && exists(&c.join("pasta/dentro.txt")));

        assert!(run(&Op::Rename(c.join("ação.txt"), "outro nome.txt".into()), 0, true).unwrap());
        assert_eq!(std::fs::read_to_string(c.join("outro nome.txt")).unwrap(), "um");
        // Uma pasta que o Windows traduz passa a ter o nome que a pessoa deu, também na tela.
        let t = c.join("Screenshots");
        std::fs::create_dir(&t).unwrap();
        std::fs::write(t.join("desktop.ini"), "[.ShellClassInfo]\r\nLocalizedResourceName=@%SystemRoot%\\system32\\windows.storage.dll,-21823\r\n").unwrap();
        unsafe { windows::Win32::Storage::FileSystem::SetFileAttributesW(&HSTRING::from(t.as_os_str()), windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_READONLY).unwrap() };
        assert!(crate::files::one(&t).unwrap().alias.is_some());
        assert!(run(&Op::Rename(t, "Prints".into()), 0, true).unwrap());
        assert_eq!(crate::files::one(&c.join("Prints")).unwrap().shown(), "Prints");
        // O que não existe dá erro, e não silêncio.
        assert!(run(&Op::Rename(c.join("ação.txt"), "x".into()), 0, true).is_err());

        drop_held();
        assert_eq!(held(), None);
        unsafe { windows::Win32::System::StationsAndDesktops::SetProcessWindowStation(old).unwrap() };
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn nomes() {
        assert!("férias (2) 100%.txt".chars().all(allowed));
        assert!(!allowed('?') && !allowed('\\') && !allowed('\n'));
    }
}
