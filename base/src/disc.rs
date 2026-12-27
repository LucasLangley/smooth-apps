//! Imagens de disco: põe um `.iso` numa letra, sem administrador, e tira; e diz quem está usando um
//! arquivo. Nada aqui muda o que está guardado.
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::core::{Error, Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::Storage::Vhd::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::RestartManager::*;
use windows::Win32::System::IO::DeviceIoControl;

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
pub fn image(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("iso"))
}
fn device(name: &str, how: u32) -> Option<Handle> {
    unsafe { CreateFileW(&HSTRING::from(name), how, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) }.ok().map(Handle)
}
/// Que aparelho é este para o Windows: o tipo e o número.
fn number(h: &Handle) -> Option<(u32, u32)> {
    let (mut n, mut got) = (STORAGE_DEVICE_NUMBER::default(), 0);
    unsafe { DeviceIoControl(h.0, IOCTL_STORAGE_GET_DEVICE_NUMBER, None, 0, Some(&mut n as *mut _ as _), size_of_val(&n) as u32, Some(&mut got), None) }.ok()?;
    Some((n.DeviceType, n.DeviceNumber))
}
fn discs() -> Vec<char> {
    let all = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|i| all >> i & 1 == 1).map(|i| (b'A' + i) as char).filter(|c| unsafe { GetDriveTypeW(&HSTRING::from(format!("{c}:\\"))) } == 5).collect()
}
fn whole(e: WIN32_ERROR) -> Result<()> {
    if e == ERROR_SUCCESS { Ok(()) } else { Err(Error::from_hresult(e.to_hresult())) }
}
/// Põe a imagem numa letra e devolve a raiz dela. Continua lá até ejetar ou reiniciar. Pode demorar:
/// fora da thread da janela.
pub fn mount(p: &Path) -> Result<PathBuf> {
    if cfg!(debug_assertions) && !cfg!(test) {
        return Err(E_NOTIMPL.into());
    }
    unsafe {
        let kind = VIRTUAL_STORAGE_TYPE { DeviceId: VIRTUAL_STORAGE_TYPE_DEVICE_ISO, VendorId: VIRTUAL_STORAGE_TYPE_VENDOR_MICROSOFT };
        let mut h = HANDLE::default();
        whole(OpenVirtualDisk(&kind, &HSTRING::from(p.as_os_str()), VIRTUAL_DISK_ACCESS_ATTACH_RO | VIRTUAL_DISK_ACCESS_GET_INFO, OPEN_VIRTUAL_DISK_FLAG_NONE, None, &mut h))?;
        let h = Handle(h);
        let (mut b, mut n) = ([0u16; 260], 520u32);
        // Já montada, o Windows diz onde; montar de novo daria outra letra para a mesma imagem.
        if GetVirtualDiskPhysicalPath(h.0, &mut n, PWSTR(b.as_mut_ptr())) != ERROR_SUCCESS {
            whole(AttachVirtualDisk(h.0, None, ATTACH_VIRTUAL_DISK_FLAG_READ_ONLY | ATTACH_VIRTUAL_DISK_FLAG_PERMANENT_LIFETIME, 0, None, None))?;
            n = 520;
            whole(GetVirtualDiskPhysicalPath(h.0, &mut n, PWSTR(b.as_mut_ptr())))?;
        }
        let name = PCWSTR(b.as_ptr()).to_string().unwrap_or_default();
        // A letra aparece um pouco depois do aparelho.
        for _ in 0..50 {
            if let Some(n) = device(&name, 0).and_then(|d| number(&d)) {
                if let Some(c) = discs().into_iter().find(|c| device(&format!("\\\\.\\{c}:"), 0).and_then(|d| number(&d)) == Some(n)) {
                    let root = PathBuf::from(format!("{c}:\\"));
                    if std::fs::read_dir(&root).is_ok() {
                        return Ok(root);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(ERROR_NOT_READY.to_hresult().into())
    }
}
/// Se é um disco que se tira por aqui: de imagem, ou um CD ou DVD de verdade.
pub fn loose(root: &Path) -> bool {
    let s = root.to_string_lossy();
    s.len() == 3 && s.ends_with(":\\") && unsafe { GetDriveTypeW(&HSTRING::from(&*s)) } == 5
}
pub fn eject(root: &Path) -> Result<()> {
    if cfg!(debug_assertions) && !cfg!(test) {
        return Err(E_NOTIMPL.into());
    }
    let s = root.to_string_lossy();
    let name = format!("\\\\.\\{}", s.trim_end_matches('\\'));
    if let Some(p) = behind(&name) {
        let kind = VIRTUAL_STORAGE_TYPE { DeviceId: VIRTUAL_STORAGE_TYPE_DEVICE_ISO, VendorId: VIRTUAL_STORAGE_TYPE_VENDOR_MICROSOFT };
        unsafe {
            let mut h = HANDLE::default();
            whole(OpenVirtualDisk(&kind, &HSTRING::from(p), VIRTUAL_DISK_ACCESS_READ, OPEN_VIRTUAL_DISK_FLAG_NONE, None, &mut h))?;
            let h = Handle(h);
            return whole(DetachVirtualDisk(h.0, DETACH_VIRTUAL_DISK_FLAG_NONE, 0));
        }
    }
    // Um disco de verdade: abre a gaveta.
    let Some(d) = device(&name, GENERIC_READ.0) else { return Err(Error::from_thread()) };
    unsafe { DeviceIoControl(d.0, IOCTL_STORAGE_EJECT_MEDIA, None, 0, None, 0, None, None) }
}
/// O arquivo de imagem que está por trás de uma letra.
fn behind(name: &str) -> Option<String> {
    let d = device(name, 0)?;
    // Alinhado para a estrutura do Windows, com lugar para os textos que vêm depois dela.
    let mut b = [0u64; 1024];
    let info = b.as_mut_ptr() as *mut STORAGE_DEPENDENCY_INFO;
    unsafe {
        (*info).Version = STORAGE_DEPENDENCY_INFO_VERSION_2;
        if GetStorageDependencyInformation(d.0, GET_STORAGE_DEPENDENCY_FLAG_HOST_VOLUMES, size_of_val(&b) as u32, info, None) != ERROR_SUCCESS || (*info).NumberEntries == 0 {
            return None;
        }
        let e = std::ptr::addr_of!((*info).Anonymous.Version2Entries) as *const STORAGE_DEPENDENCY_INFO_TYPE_2;
        let text = |p: PWSTR| if p.is_null() { String::new() } else { p.to_string().unwrap_or_default() };
        let (host, path) = (text((*e).HostVolumeName), text((*e).DependentVolumeRelativePath));
        (!host.is_empty() && !path.is_empty()).then(|| format!("{}\\{}", host.trim_end_matches('\\'), path.trim_start_matches('\\')))
    }
}
/// Os programas que estão com o arquivo aberto agora, sem repetir. Vazio se ninguém, ou se o Windows
/// não quis dizer.
pub fn users(p: &Path) -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = vec![];
    if p.is_dir() {
        return out;
    }
    unsafe {
        let (mut s, mut key) = (0, [0u16; 33]);
        if RmStartSession(&mut s, None, PWSTR(key.as_mut_ptr())) != ERROR_SUCCESS {
            return out;
        }
        let f = HSTRING::from(p.as_os_str());
        if RmRegisterResources(s, Some(&[PCWSTR(f.as_ptr())]), None, None) == ERROR_SUCCESS {
            let mut v = vec![RM_PROCESS_INFO::default(); 16];
            for _ in 0..3 {
                let (mut need, mut n, mut why) = (0, v.len() as u32, 0);
                match RmGetList(s, &mut need, &mut n, Some(v.as_mut_ptr()), &mut why) {
                    ERROR_SUCCESS => {
                        for i in &v[..n as usize] {
                            let end = i.strAppName.iter().position(|c| *c == 0).unwrap_or(0);
                            let name = String::from_utf16_lossy(&i.strAppName[..end]);
                            if !name.is_empty() && !out.iter().any(|o| o.1 == name) {
                                out.push((i.Process.dwProcessId, name));
                            }
                        }
                        break;
                    }
                    ERROR_MORE_DATA => v.resize(need as usize + 4, Default::default()),
                    _ => break,
                }
            }
        }
        let _ = RmEndSession(s);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quem_esta_usando() {
        let p = std::env::temp_dir().join(format!("smooth-uso-{}.txt", std::process::id()));
        let f = std::fs::File::create(&p).unwrap();
        assert!(matches!(&users(&p)[..], [(n, _)] if *n == std::process::id()));
        drop(f);
        assert!(users(&p).is_empty());
        std::fs::remove_file(&p).unwrap();
        assert!(users(&std::env::temp_dir()).is_empty());
    }
    #[test]
    fn so_imagens_e_discos_que_saem() {
        assert!(image(Path::new("a.ISO")) && !image(Path::new("iso")) && !image(Path::new("a.img")));
        assert!(!loose(Path::new("C:\\")) && !loose(Path::new("C:\\Windows")) && !loose(Path::new("")));
    }
    /// Monta de verdade a imagem de `SMOOTH_ISO`, lê e tira.
    #[test]
    #[ignore]
    fn monta_e_tira() {
        let p = PathBuf::from(std::env::var("SMOOTH_ISO").unwrap());
        let root = mount(&p).unwrap();
        assert!(loose(&root));
        assert_eq!(mount(&p).unwrap(), root);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        eject(&root).unwrap();
        std::thread::sleep(Duration::from_millis(800));
        assert!(std::fs::read_dir(&root).is_err() && !loose(&root));
    }
}
