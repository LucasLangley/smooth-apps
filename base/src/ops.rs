//! O que mexe nos arquivos. Tudo passa pelo mecanismo do próprio Windows (`IFileOperation`):
//! é ele que pergunta quando há conflito, mostra o progresso, pede permissão e manda para a
//! Lixeira. Aqui não existe apagar de vez.
use crate::tr;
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
    /// Vários de uma vez: ou todos trocam, ou nenhum.
    Names(Vec<(PathBuf, String)>),
    Recycle(Vec<PathBuf>),
}

impl Op {
    /// Os caminhos que devem existir depois, para deixá-los escolhidos.
    pub fn after(&self) -> Vec<PathBuf> {
        match self {
            Op::Copy(v, to) | Op::Move(v, to) => v.iter().filter_map(|p| Some(to.join(p.file_name()?))).collect(),
            Op::Rename(p, n) => vec![p.with_file_name(n)],
            Op::Names(v) => v.iter().map(|(p, n)| p.with_file_name(n)).collect(),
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
    if let Op::Names(v) = op {
        return Ok((true, vec![Step::Names(names(v)?)]));
    }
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
            Op::Names(_) => {}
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

/// Muda o lugar sem nunca passar por cima de nada.
fn shift(a: &Path, b: &Path) -> Result<()> {
    unsafe { windows::Win32::Storage::FileSystem::MoveFileExW(&HSTRING::from(a), &HSTRING::from(b), windows::Win32::Storage::FileSystem::MOVE_FILE_FLAGS(0)) }
}
/// Troca vários nomes. Um pode ficar com o nome que era de outro: nesse caso todos passam antes
/// por um nome provisório. Se um falhar, os que já mudaram voltam. Devolve o contrário.
pub fn names(v: &[(PathBuf, String)]) -> Result<Vec<(PathBuf, String)>> {
    let low = |p: &Path| p.to_string_lossy().to_lowercase();
    let v: Vec<(&Path, PathBuf)> = v.iter().map(|(p, n)| (p.as_path(), p.with_file_name(n))).filter(|(a, b)| a != b).collect();
    let from: std::collections::HashSet<String> = v.iter().map(|x| low(x.0)).collect();
    let mut to = std::collections::HashSet::new();
    let taken = |b: &Path| !from.contains(&low(b)) && exists(b);
    if from.len() < v.len() || v.iter().any(|(_, b)| !to.insert(low(b)) || taken(b)) {
        return Err(ERROR_ALREADY_EXISTS.to_hresult().into());
    }
    let crossed = v.iter().any(|(a, b)| low(a) != low(b) && from.contains(&low(b)));
    let mut plan: Vec<(PathBuf, PathBuf)> = vec![];
    if crossed {
        let id = std::process::id();
        let mid: Vec<PathBuf> = v.iter().enumerate().map(|(i, (a, _))| free(a.parent().unwrap_or(a), &format!("~trocando-{id}-{i}"), "")).collect();
        plan.extend(v.iter().zip(&mid).map(|((a, _), m)| (a.to_path_buf(), m.clone())));
        plan.extend(v.iter().zip(mid).map(|((_, b), m)| (m, b.clone())));
    } else {
        plan.extend(v.iter().map(|(a, b)| (a.to_path_buf(), b.clone())));
    }
    for (i, (a, b)) in plan.iter().enumerate() {
        if let Err(e) = shift(a, b) {
            for (a, b) in plan[..i].iter().rev() {
                let _ = shift(b, a);
            }
            return Err(e);
        }
    }
    Ok(v.into_iter().map(|(a, b)| (b, a.file_name().unwrap_or_default().to_string_lossy().into_owned())).collect())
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
        let p = dir.join(numbered(tr!("Nova pasta"), "", n));
        match std::fs::create_dir(&p) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            r => return r.map(|_| p),
        }
    }
    unreachable!()
}

/// Um arquivo de texto vazio, com um nome que ninguém tem.
pub fn new_text(dir: &Path) -> std::io::Result<PathBuf> {
    for n in 1.. {
        let p = dir.join(numbered(tr!("Novo texto"), ".txt", n));
        match std::fs::File::options().write(true).create_new(true).open(&p) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            r => return r.map(|_| p),
        }
    }
    unreachable!()
}
/// Um atalho para `p`, ao lado dele.
pub fn new_link(p: &Path) -> Result<PathBuf> {
    let dir = p.parent().ok_or(E_INVALIDARG)?;
    let name = if p.is_dir() { p.file_name() } else { p.file_stem() }.unwrap_or_default().to_string_lossy();
    let to = free(dir, &tr!("{} - Atalho", name), ".lnk");
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(p.as_os_str()))?;
        // Um programa espera começar na pasta dele.
        if !p.is_dir() {
            l.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(to.as_os_str()), true)?;
    }
    Ok(to)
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
/// Copia um segredo: o histórico do Windows, o do Smooth e a nuvem são avisados para não guardar.
/// Devolve o número desta cópia, para `forget_text` saber se ainda é ela que está lá.
pub fn put_secret(h: HWND, s: &str) -> Result<u32> {
    if pretend() {
        put_text(h, s)?;
        return Ok(1);
    }
    give_secret(h, s)
}
fn give_secret(h: HWND, s: &str) -> Result<u32> {
    let mut u: Vec<u16> = s.encode_utf16().chain([0]).collect();
    let b = unsafe { std::slice::from_raw_parts(u.as_ptr() as *const u8, u.len() * 2) }.to_vec();
    let give = |f: u32, b: &[u8]| unsafe {
        let g = GlobalAlloc(GMEM_MOVEABLE, b.len())?;
        std::ptr::copy_nonoverlapping(b.as_ptr(), GlobalLock(g) as *mut u8, b.len());
        let _ = GlobalUnlock(g);
        SetClipboardData(f, Some(HANDLE(g.0))).map(|_| ())
    };
    let r = unsafe {
        OpenClipboard(Some(h))?;
        let r = (|| {
            EmptyClipboard()?;
            // Os avisos vão antes do texto: se um deles falhar, o segredo nem chega a ser copiado.
            for f in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("CanIncludeInClipboardHistory"), w!("CanUploadToCloudClipboard")] {
                give(RegisterClipboardFormatW(f), &0u32.to_le_bytes())?;
            }
            give(CF_UNICODETEXT.0 as u32, &b)
        })();
        let _ = CloseClipboard();
        r
    };
    u.fill(0);
    let mut b = b;
    b.fill(0);
    std::hint::black_box((&u, &b));
    r.map(|_| unsafe { GetClipboardSequenceNumber() })
}
/// Esvazia a área de transferência, se ninguém copiou outra coisa depois.
pub fn forget_text(h: HWND, turn: u32) {
    if pretend() {
        HELD_TEXT.set(None);
        return;
    }
    drop_text(h, turn)
}
fn drop_text(h: HWND, turn: u32) {
    unsafe {
        if GetClipboardSequenceNumber() == turn && OpenClipboard(Some(h)).is_ok() {
            let _ = EmptyClipboard();
            let _ = CloseClipboard();
        }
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

/// Abre a nossa janela de propriedades ou de escolher o programa. Muitos arquivos vão numa lista.
fn info(how: &[&str], v: &[PathBuf]) -> bool {
    let Some(x) = sibling("Info") else { return false };
    let mut c = std::process::Command::new(x);
    c.args(how);
    if v.iter().map(|p| p.as_os_str().len() + 3).sum::<usize>() > 20_000 {
        static TURN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = TURN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("smooth-info-{}-{n}.txt", std::process::id()));
        let s: Vec<_> = v.iter().map(|p| p.to_string_lossy()).collect();
        if std::fs::write(&p, s.join("\n")).is_err() {
            return false;
        }
        c.arg("--lista").arg(p);
    } else {
        c.args(v);
    }
    c.spawn().is_ok()
}
/// Escolher o programa que abre estes arquivos.
pub fn open_with(h: HWND, v: &[PathBuf]) {
    let Some(p) = v.first() else { return };
    if !info(&["--abrir"], v) {
        let f = HSTRING::from(p.as_os_str());
        let i = OPENASINFO { pcszFile: PCWSTR(f.as_ptr()), pcszClass: PCWSTR::null(), oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC };
        unsafe {
            let _ = SHOpenWithDialog(Some(h), &i);
        }
    }
}
pub fn properties(h: HWND, v: &[PathBuf]) -> Result<()> {
    // Lixeira, Rede e afins não são arquivos: só o Windows sabe falar deles.
    if v.iter().all(|p| p.is_absolute() && std::fs::symlink_metadata(p).is_ok()) && info(&[], v) {
        return Ok(());
    }
    properties_of_windows(h, v)
}
pub fn properties_of_windows(h: HWND, v: &[PathBuf]) -> Result<()> {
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
    // Nas versões de teste, o arquivo tem o nome curto.
    let short = match name {
        "Terminal" => "term".into(),
        "Settings" => "sets".into(),
        "Calendar" => "cal".into(), "Registry" => "reg".into(),
        n => n.to_lowercase(),
    };
    [format!("Smooth {name}.exe"), format!("smooth-{short}.exe")].iter().map(|n| me.with_file_name(n)).find(|p| p.is_file())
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
/// Abre uma página do nosso Settings ou, sem ele, a do Windows.
pub fn settings(page: &str, uri: &str) {
    if !sibling("Settings").is_some_and(|x| std::process::Command::new(x).arg(page).spawn().is_ok()) {
        open_in("", Path::new(uri));
    }
}
/// Mostra o arquivo escolhido na pasta dele.
pub fn reveal(p: &Path) {
    use std::os::windows::process::CommandExt;
    if sibling("Files").is_some_and(|x| std::process::Command::new(x).arg(p).spawn().is_ok()) {
        return;
    }
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
}
/// Abre um endereço no navegador. Só da internet: um endereço também pode ser um programa.
pub fn browse(url: &str) {
    if pretend() || !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL) };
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
    fn texto_e_atalho_novos() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let d = std::env::temp_dir().join(format!("smooth-novos-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Fotos")).unwrap();
        let (a, b) = (new_text(&d).unwrap(), new_text(&d).unwrap());
        assert!(a != b && a.is_file() && b.is_file());
        for p in [&a, &d.join("Fotos")] {
            let (l, m) = (new_link(p).unwrap(), new_link(p).unwrap());
            assert!(l != m && l.parent() == Some(&d));
            assert_eq!(crate::files::target(&l).unwrap().canonicalize().unwrap(), p.canonicalize().unwrap());
        }
        std::fs::remove_dir_all(d).unwrap();
    }
    /// Numa estação de janelas só deste teste, que tem a sua própria área de transferência: a da
    /// pessoa não é lida nem mudada. Troca a estação do processo inteiro, então roda sozinho.
    #[test]
    #[ignore = "troca a estação de janelas do processo"]
    fn segredo_copiado_some() {
        use windows::core::PCWSTR;
        use windows::Win32::UI::WindowsAndMessaging::*;
        #[link(name = "user32")]
        extern "system" {
            fn CreateWindowStationW(name: PCWSTR, flags: u32, access: u32, sa: *const u8) -> isize;
            fn SetProcessWindowStation(h: isize) -> i32;
            fn GetProcessWindowStation() -> isize;
            fn CreateDesktopW(name: PCWSTR, a: *const u8, b: *const u8, flags: u32, access: u32, sa: *const u8) -> isize;
            fn SetThreadDesktop(h: isize) -> i32;
        }
        unsafe {
            let was = GetProcessWindowStation();
            let own = CreateWindowStationW(PCWSTR::null(), 0, 0x37f, std::ptr::null());
            assert!(own != 0 && own != was && SetProcessWindowStation(own) != 0 && GetProcessWindowStation() == own);
            let desk = CreateDesktopW(w!("teste"), std::ptr::null(), std::ptr::null(), 0, 0x1ff, std::ptr::null());
            assert!(desk != 0 && SetThreadDesktop(desk) != 0);
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WS_OVERLAPPED, 0, 0, 1, 1, None, None, None, None).unwrap();
            let has = |f: u32| IsClipboardFormatAvailable(f).is_ok();
            let text = CF_UNICODETEXT.0 as u32;
            assert!(!has(text));
            let turn = give_secret(h, "não conta 🔑").unwrap();
            for f in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("CanIncludeInClipboardHistory"), w!("CanUploadToCloudClipboard")] {
                assert!(has(RegisterClipboardFormatW(f)));
            }
            OpenClipboard(Some(h)).unwrap();
            let p = GlobalLock(HGLOBAL(GetClipboardData(text).unwrap().0)) as *const u16;
            let got = PCWSTR(p).to_string().unwrap();
            CloseClipboard().unwrap();
            assert_eq!(got, "não conta 🔑");
            drop_text(h, turn);
            assert!(!has(text));
            // Se a pessoa copiou outra coisa depois, ela fica.
            let turn = give_secret(h, "um").unwrap();
            give_secret(h, "dois").unwrap();
            drop_text(h, turn);
            assert!(has(text));
        }
    }
    #[test]
    fn varios_nomes_ou_nenhum() {
        let d = std::env::temp_dir().join(format!("smooth-nomes-{}", std::process::id()));
        std::fs::create_dir_all(d.join("pasta")).unwrap();
        for n in ["1", "2", "3", "fica"] {
            std::fs::write(d.join(n), n).unwrap();
        }
        let read = || ["1", "2", "3", "4", "fica", "FICA"].map(|n| std::fs::read_to_string(d.join(n)).unwrap_or_default()).concat();
        let v = |a: &[(&str, &str)]| a.iter().map(|(a, b)| (d.join(a), b.to_string())).collect::<Vec<_>>();
        // Em cadeia e em círculo: cada um pega o nome que era do outro.
        let back = names(&v(&[("1", "2"), ("2", "3"), ("3", "1")])).unwrap();
        assert_eq!(read(), "312ficafica");
        names(&back).unwrap();
        assert_eq!(read(), "123ficafica");
        // Só a caixa das letras, e uma pasta junto.
        names(&v(&[("fica", "FICA"), ("pasta", "Outra")])).unwrap();
        let mut all: Vec<_> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        assert_eq!(all, ["1", "2", "3", "FICA", "Outra"]);
        // Nada é apagado: ocupado, repetido ou preso, tudo continua como estava.
        assert!(names(&v(&[("1", "fica")])).is_err());
        assert!(names(&v(&[("1", "x"), ("2", "X")])).is_err());
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::File::options().read(true).share_mode(1).open(d.join("3")).unwrap();
        assert!(names(&v(&[("1", "2"), ("2", "4"), ("3", "1")])).is_err());
        assert!(names(&v(&[("1", "a"), ("2", "b"), ("3", "c")])).is_err());
        drop(held);
        assert_eq!(read(), "123ficafica");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 5);
        std::fs::remove_dir_all(&d).unwrap();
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
