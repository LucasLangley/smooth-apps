//! A Lixeira de verdade: lê o que há nela, devolve ao lugar e apaga de vez. Cada item é achado pelo
//! endereço exato que o Windows deu a ele, nunca pelo nome. Tudo aqui quer uma thread com COM: `apart`.
use smooth_base::undo::{self, At, Step};
use smooth_base::{files, ops};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;

/// A pasta especial, que junta a Lixeira de todos os discos.
const BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";
const RECYCLE: GUID = GUID::from_u128(0x9b174b33_40ff_11d2_a27e_00c04fc30871);
const DELETED_FROM: PROPERTYKEY = PROPERTYKEY { fmtid: RECYCLE, pid: 2 };
const DATE_DELETED: PROPERTYKEY = PROPERTYKEY { fmtid: RECYCLE, pid: 3 };
const SIZE: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac), pid: 12 };

/// O PIDL inteiro, em bytes. É o que diz se dois itens são o mesmo.
pub type Id = Arc<[u8]>;
#[derive(Clone, Debug)]
pub struct Thing {
    pub id: Id,
    pub name: String,
    /// A pasta em que estava.
    pub from: PathBuf,
    /// Quando foi apagado, como FILETIME.
    pub time: u64,
    pub size: u64,
    pub dir: bool,
    /// Onde o conteúdo está guardado agora, com outro nome.
    pub file: PathBuf,
    /// O nome e a pasta já prontos para a busca.
    pub low: String,
}
impl Thing {
    pub fn new(id: &[u8], name: String, from: PathBuf, time: u64, size: u64, dir: bool, file: PathBuf) -> Thing {
        let low = files::plain(&format!("{name}\n{}", from.display()));
        Thing { id: id.into(), name, from, time, size, dir, file, low }
    }
    pub fn home(&self) -> PathBuf {
        self.from.join(&self.name)
    }
}

/// Faz o trabalho com o COM ligado do jeito que a Lixeira pede.
pub fn apart<T>(f: impl FnOnce() -> T) -> T {
    unsafe {
        let on = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let r = f();
        if on {
            CoUninitialize();
        }
        r
    }
}
unsafe fn owned(p: PWSTR) -> String {
    unsafe {
        let s = p.to_hstring().to_string_lossy();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}
/// Copia o PIDL e o solta.
unsafe fn bytes(p: *mut ITEMIDLIST) -> Id {
    unsafe {
        let v = std::slice::from_raw_parts(p as *const u8, ILGetSize(Some(p)) as usize).into();
        ILFree(Some(p));
        v
    }
}
fn in_bin(p: &Path) -> bool {
    p.iter().any(|c| c.eq_ignore_ascii_case("$Recycle.Bin"))
}
fn place(i: &IShellItem) -> Result<PathBuf> {
    Ok(unsafe { owned(i.GetDisplayName(SIGDN_FILESYSPATH)?) }.into())
}
/// O Windows pode esconder o fim do nome; o arquivo guardado continua com ele.
fn whole(shown: String, file: &Path, dir: bool) -> String {
    match file.extension().map(|e| format!(".{}", e.to_string_lossy())) {
        Some(e) if !dir && !shown.to_lowercase().ends_with(&e.to_lowercase()) => shown + &e,
        _ => shown,
    }
}
fn read(i: &IShellItem) -> Result<Thing> {
    unsafe {
        let two: IShellItem2 = i.cast()?;
        let file = place(i)?;
        let dir = std::fs::symlink_metadata(&file)?.is_dir();
        let name = whole(owned(i.GetDisplayName(SIGDN_PARENTRELATIVEEDITING)?), &file, dir);
        let from = PathBuf::from(owned(two.GetString(&DELETED_FROM)?));
        let t = two.GetFileTime(&DATE_DELETED).unwrap_or_default();
        let id = bytes(SHGetIDListFromObject(i)?);
        Ok(Thing::new(&id, name, from, (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64, two.GetUInt64(&SIZE).unwrap_or(0), dir, file))
    }
}
/// O que há na Lixeira, de todos os discos.
pub fn list() -> Result<Vec<Thing>> {
    unsafe {
        let bin: IShellItem = SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
        let all: IEnumShellItems = bin.BindToHandler(None, &BHID_EnumItems)?;
        let mut out = vec![];
        loop {
            let (mut v, mut n) = ([const { None }; 32], 0);
            all.Next(&mut v, Some(&mut n))?;
            if n == 0 {
                return Ok(out);
            }
            // O que some no meio da leitura fica de fora.
            out.extend(v.iter().flatten().filter_map(|i| read(i).ok()));
        }
    }
}

/// O que vigiar para saber que a Lixeira mudou. A pasta especial só conta o que sai; o que entra
/// aparece na pasta de cada disco. Um disco parado demora a responder: chame fora da janela.
pub fn spots() -> Vec<Id> {
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    let on = unsafe { GetLogicalDrives() };
    let disks = (0..26u8).filter(|i| on >> i & 1 == 1).map(|i| format!("{}:\\", (b'A' + i) as char)).filter(|d| matches!(unsafe { GetDriveTypeW(&HSTRING::from(d)) }, REMOVABLE | FIXED));
    std::iter::once(BIN.into()).chain(disks.map(|d| d + "$Recycle.Bin")).filter_map(|p| ops::id(Path::new(&p)).ok()).map(|p| unsafe { bytes(p) }).collect()
}
/// Avisa a janela, na thread dela, quando algo muda num desses lugares.
pub fn watch(h: HWND, v: &[Id]) -> u32 {
    let v: Vec<SHChangeNotifyEntry> = v.iter().map(|b| SHChangeNotifyEntry { pidl: b.as_ptr() as *mut ITEMIDLIST, fRecursive: true.into() }).collect();
    unsafe { SHChangeNotifyRegister(h, SHCNRF_InterruptLevel | SHCNRF_ShellLevel, SHCNE_DISKEVENTS.0 as i32, smooth_base::win::CHANGED, v.len() as i32, v.as_ptr()) }
}

/// Ao lado do conteúdo (`$R…`) mora um registro (`$I…`) com o nome e a pasta de origem.
fn note(t: &Thing) -> Option<PathBuf> {
    let name = t.file.file_name()?.to_string_lossy().strip_prefix("$R").map(|n| format!("$I{n}"))?;
    in_bin(&t.file).then(|| t.file.with_file_name(name))
}
/// O Windows deixa o registro para trás quando o item sai por aqui. Só vai embora o de quem já saiu.
fn forget(t: &Thing) {
    if let Some(n) = note(t).filter(|_| !ops::exists(&t.file)) {
        let _ = std::fs::remove_file(n);
    }
}

/// Um caminho que ninguém ocupa: "nome.ext", "nome (2).ext"…
pub fn vacant(to: &Path, dir: bool, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let (stem, ext) = name.split_at(name.rfind('.').filter(|i| !dir && *i > 0).unwrap_or(name.len()));
    (1..).map(|n| if n == 1 { to.to_path_buf() } else { to.with_file_name(format!("{stem} ({n}){ext}")) }).find(|p| !taken(p)).unwrap()
}
/// Em que ordem voltar: o que estava dentro de uma pasta que também volta espera por ela.
pub fn rounds(v: &[Thing]) -> Vec<Vec<&Thing>> {
    let homes: Vec<PathBuf> = v.iter().filter(|t| t.dir).map(Thing::home).collect();
    let mut out: Vec<Vec<&Thing>> = vec![];
    for t in v {
        let n = homes.iter().filter(|h| t.from.starts_with(h)).count();
        out.resize_with(out.len().max(n + 1), Vec::new);
        out[n].push(t);
    }
    out.retain(|r| !r.is_empty());
    out
}
/// Devolve cada um à pasta de onde saiu, sem passar por cima de nada. Diz onde ficaram.
pub fn restore(v: &[Thing], owner: isize, quiet: bool) -> Vec<(Id, PathBuf)> {
    let mut out = vec![];
    for round in rounds(v) {
        let mut plan: Vec<(&Thing, PathBuf)> = vec![];
        for t in round {
            let to = vacant(&t.home(), t.dir, |p| ops::exists(p) || plan.iter().any(|x| x.1.to_string_lossy().to_lowercase() == p.to_string_lossy().to_lowercase()));
            plan.push((t, to));
        }
        let steps: Vec<Step> = plan.iter().filter(|(t, _)| ops::exists(&t.file)).map(|(t, to)| Step::Place(At::Bin(t.id.to_vec()), to.clone())).collect();
        if !steps.is_empty() {
            let _ = undo::back(&steps, owner, quiet);
        }
        plan.retain(|(t, to)| !ops::exists(&t.file) && ops::exists(to));
        plan.iter().for_each(|x| forget(x.0));
        out.extend(plan.into_iter().map(|(t, to)| (t.id.clone(), to)));
    }
    out
}
/// Apaga de vez estes itens, e só estes. Quem chama já perguntou. Diz quais saíram.
pub fn erase(v: &[Thing], owner: isize, quiet: bool) -> Result<Vec<Id>> {
    unsafe {
        let f: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        let mut flags = FOF_NOCONFIRMATION | FOFX_SHOWELEVATIONPROMPT;
        if quiet {
            flags = FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI;
        } else {
            f.SetOwnerWindow(HWND(owner as _))?;
        }
        f.SetOperationFlags(flags)?;
        let mut any = false;
        for t in v {
            let Ok(i) = SHCreateItemFromIDList::<IShellItem>(t.id.as_ptr() as *const ITEMIDLIST) else { continue };
            // Só o que ainda é o mesmo item, e dentro da Lixeira.
            if in_bin(&t.file) && ops::exists(&t.file) && place(&i).is_ok_and(|p| p == t.file) {
                any |= f.DeleteItem(&i, None).is_ok();
            }
        }
        if any {
            f.PerformOperations()?;
        }
        let gone = v.iter().filter(|t| !ops::exists(&t.file));
        Ok(gone.inspect(|t| forget(t)).map(|t| t.id.clone()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_base::ops::Op;

    fn thing(home: &str, dir: bool) -> Thing {
        let p = Path::new(home);
        Thing::new(home.as_bytes(), p.file_name().unwrap().to_string_lossy().into(), p.parent().unwrap().into(), 0, 0, dir, PathBuf::new())
    }
    #[test]
    fn nome_livre() {
        let has = |v: &'static [&'static str]| move |p: &Path| v.iter().any(|x| Path::new(x) == p);
        let f = |to: &str, dir, v| vacant(Path::new(to), dir, has(v)).to_string_lossy().into_owned();
        assert_eq!(f(r"C:\a\nota.txt", false, &[]), r"C:\a\nota.txt");
        assert_eq!(f(r"C:\a\nota.txt", false, &[r"C:\a\nota.txt"]), r"C:\a\nota (2).txt");
        assert_eq!(f(r"C:\a\nota.txt", false, &[r"C:\a\nota.txt", r"C:\a\nota (2).txt"]), r"C:\a\nota (3).txt");
        // Numa pasta o ponto faz parte do nome, e um arquivo pode começar com ele.
        assert_eq!(f(r"C:\a\v1.2", true, &[r"C:\a\v1.2"]), r"C:\a\v1.2 (2)");
        assert_eq!(f(r"C:\a\.gitignore", false, &[r"C:\a\.gitignore"]), r"C:\a\.gitignore (2)");
    }
    #[test]
    fn a_pasta_volta_antes_do_que_era_dela() {
        let v = [thing(r"C:\x\y\z.txt", false), thing(r"C:\x", true), thing(r"C:\x\y", true), thing(r"C:\xis.txt", false)];
        let r: Vec<Vec<PathBuf>> = rounds(&v).iter().map(|r| r.iter().map(|t| t.home()).collect()).collect();
        assert_eq!(r, [vec![PathBuf::from(r"C:\x"), r"C:\xis.txt".into()], vec![r"C:\x\y".into()], vec![r"C:\x\y\z.txt".into()]]);
    }
    #[test]
    fn registro_do_item() {
        let f = |p: &str| note(&Thing { file: p.into(), ..thing(r"C:\a\b.txt", false) });
        assert_eq!(f(r"C:\$Recycle.Bin\S\$RAB12.txt"), Some(r"C:\$Recycle.Bin\S\$IAB12.txt".into()));
        // Fora da Lixeira, ou com outro nome, não há registro para tirar.
        assert_eq!(f(r"C:\a\$RAB12.txt"), None);
        assert_eq!(f(r"C:\$Recycle.Bin\S\desktop.ini"), None);
    }
    #[test]
    fn fim_do_nome() {
        let f = |s: &str, p: &str, dir| whole(s.into(), Path::new(p), dir);
        assert_eq!(f("nota", r"C:\$Recycle.Bin\S\$R1.txt", false), "nota.txt");
        assert_eq!(f("nota.TXT", r"C:\$Recycle.Bin\S\$R1.txt", false), "nota.TXT");
        assert_eq!(f("v1.2", r"C:\$Recycle.Bin\S\$R1.2", true), "v1.2");
        assert_eq!(f("LEIAME", r"C:\$Recycle.Bin\S\$R1", false), "LEIAME");
    }
    /// Vai e volta com arquivos deste teste, pela Lixeira de verdade. O que já estava nela é
    /// contado antes e depois, e nada do que é da pessoa aparece nas mensagens.
    #[test]
    #[ignore = "passa pela Lixeira de verdade"]
    fn vai_volta_e_sai_de_vez() {
        use std::collections::HashSet;
        use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
        use windows::Win32::UI::WindowsAndMessaging::*;
        // O Windows entrega o aviso direto na janela, sem passar pela fila.
        static TOLD: AtomicU32 = AtomicU32::new(0);
        unsafe extern "system" fn hear(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            TOLD.fetch_add((m == smooth_base::win::CHANGED) as u32, Relaxed);
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        let wait = || {
            let mut m = MSG::default();
            (0..100).any(|_| {
                while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() } {
                    unsafe { DispatchMessageW(&m) };
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
                TOLD.load(Relaxed) > 0
            })
        };
        apart(|| {
            let d = std::env::temp_dir().join(format!("smooth-bin-{}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            // Sem nomes curtos do tipo "LUGAR~1", que a Lixeira não guarda.
            let d = PathBuf::from(d.canonicalize().unwrap().to_string_lossy().trim_start_matches(r"\\?\"));
            let (doc, sub, hid) = (d.join("recibo ação.txt"), d.join("pasta 1.2"), d.join("escondido.ini"));
            std::fs::create_dir_all(&sub).unwrap();
            std::fs::write(&doc, "um").unwrap();
            std::fs::write(sub.join("dentro.txt"), "dois").unwrap();
            std::fs::write(&hid, "três").unwrap();
            unsafe { windows::Win32::Storage::FileSystem::SetFileAttributesW(&HSTRING::from(hid.as_os_str()), windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN).unwrap() };
            let mine = || list().unwrap().into_iter().filter(|t| t.from.starts_with(&d)).collect::<Vec<_>>();
            let others = || list().unwrap().into_iter().filter(|t| !t.from.starts_with(&d)).map(|t| t.id).collect::<HashSet<_>>();
            let was = others();
            assert!(mine().is_empty());

            // Uma janela invisível espera o aviso de que a Lixeira mudou.
            let h = unsafe { CreateWindowExW(Default::default(), w!("STATIC"), None, WS_OVERLAPPED, 0, 0, 1, 1, None, None, None, None).unwrap() };
            unsafe { SetWindowLongPtrW(h, GWLP_WNDPROC, hear as *const () as isize) };
            let n = watch(h, &std::thread::spawn(|| apart(spots)).join().unwrap());
            assert!(n != 0);
            assert!(ops::run(&Op::Recycle(vec![doc.clone(), sub.clone(), hid.clone()]), 0, true).unwrap());
            assert!(!ops::exists(&doc) && !ops::exists(&sub) && !ops::exists(&hid));
            // O aviso pode chegar ainda durante a operação.
            let told = wait();

            // Achados pelo caminho exato, com o que a lista mostra.
            let v = mine();
            let homes: HashSet<PathBuf> = v.iter().map(Thing::home).collect();
            assert_eq!(homes, HashSet::from([doc.clone(), sub.clone(), hid.clone()]));
            let one = |p: &Path| v.iter().find(|t| t.home() == p).unwrap().clone();
            let t = one(&doc);
            assert!(!t.dir && t.size == 2 && files::when(t.time).starts_with("Hoje"), "{t:?}");
            assert!(one(&sub).dir && one(&sub).size == 4);
            // Lida de novo, é o mesmo endereço.
            assert!(v.iter().all(|t| mine().iter().any(|o| o.id == t.id)));

            // O lugar já está ocupado: volta com outro nome, e quem estava lá fica.
            std::fs::write(&doc, "outro").unwrap();
            let back = restore(&v, 0, true);
            assert_eq!(back.len(), 3);
            assert!(v.iter().all(|t| !ops::exists(&note(t).unwrap())));
            assert_eq!(std::fs::read_to_string(&doc).unwrap(), "outro");
            assert_eq!(std::fs::read_to_string(d.join("recibo ação (2).txt")).unwrap(), "um");
            assert_eq!(std::fs::read_to_string(sub.join("dentro.txt")).unwrap(), "dois");
            assert!(mine().is_empty() && others() == was);

            // A pasta de origem sumiu: é feita de novo.
            let deep = sub.join("dentro.txt");
            assert!(ops::run(&Op::Recycle(vec![deep.clone()]), 0, true).unwrap());
            std::fs::remove_dir(&sub).unwrap();
            assert_eq!(restore(&mine(), 0, true).len(), 1);
            assert_eq!(std::fs::read_to_string(&deep).unwrap(), "dois");

            // Apagar de vez leva só o pedido, com o registro dele.
            assert!(ops::run(&Op::Recycle(vec![doc.clone(), sub.clone()]), 0, true).unwrap());
            let v = mine();
            assert_eq!(v.len(), 2);
            let t = v.iter().find(|t| t.home() == doc).unwrap().clone();
            assert!(ops::exists(&note(&t).unwrap()));
            assert_eq!(erase(std::slice::from_ref(&t), 0, true).unwrap(), [t.id.clone()]);
            assert!(!ops::exists(&t.file) && !ops::exists(&note(&t).unwrap()) && !ops::exists(&doc));
            let v = mine();
            assert!(v.len() == 1 && v[0].home() == sub);
            assert_eq!(erase(&v, 0, true).unwrap().len(), 1);
            assert!(!ops::exists(&v[0].file) && !ops::exists(&note(&v[0]).unwrap()));
            assert!(mine().is_empty() && others() == was);
            ops::unwatch(n);
            unsafe { DestroyWindow(h).unwrap() };
            std::fs::remove_dir_all(&d).unwrap();
            assert!(told, "o Windows não avisou que a Lixeira mudou");
        });
    }
}
