//! Os discos: onde está o destino, quanto cabe nele e se é o mesmo da origem.
use crate::names::{key, long, short};
use crate::round::{Mark, Room};
use smooth_base::files::Drive;
use std::path::{Path, PathBuf};
use windows::core::HSTRING;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Ioctl::{IOCTL_STORAGE_GET_DEVICE_NUMBER, STORAGE_DEVICE_NUMBER};
use windows::Win32::System::IO::DeviceIoControl;

pub const HOUSE: &str = "Smooth Backup";

fn cut(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}
/// Onde este disco, ou esta pasta da rede, começa.
fn top(p: &Path) -> Option<String> {
    let mut b = [0u16; 1024];
    unsafe { GetVolumePathNameW(&HSTRING::from(short(p).as_os_str()), &mut b) }.ok()?;
    Some(cut(&b))
}
pub fn room(p: &Path) -> Option<Room> {
    let top = HSTRING::from(top(p)?);
    let (mut free, mut total, mut per, mut sector, mut fs) = (0, 0, 0, 0, [0u16; 64]);
    unsafe {
        GetDiskFreeSpaceExW(&top, Some(&mut free), Some(&mut total), None).ok()?;
        let _ = GetDiskFreeSpaceW(&top, Some(&mut per), Some(&mut sector), None, None);
        let _ = GetVolumeInformationW(&top, None, None, None, None, Some(&mut fs));
    }
    let unit = (per as u64 * sector as u64).max(4096);
    Some(Room { free, total, unit, most: if cut(&fs).eq_ignore_ascii_case("FAT32") { u32::MAX as u64 } else { u64::MAX } })
}
/// O número do disco de verdade: duas letras podem ser pedaços do mesmo.
fn disk(top: &str) -> Option<(u32, u32)> {
    let mut b = [0u16; 128];
    unsafe {
        GetVolumeNameForVolumeMountPointW(&HSTRING::from(top), &mut b).ok()?;
        let h = CreateFileW(&HSTRING::from(cut(&b).trim_end_matches('\\')), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?;
        let mut n = STORAGE_DEVICE_NUMBER::default();
        let mut got = 0;
        let r = DeviceIoControl(h, IOCTL_STORAGE_GET_DEVICE_NUMBER, None, 0, Some(&mut n as *mut _ as _), size_of_val(&n) as u32, Some(&mut got), None);
        let _ = CloseHandle(h);
        r.ok().map(|_| (n.DeviceType, n.DeviceNumber))
    }
}
/// Se este disco falhar, os dois se perdem juntos.
pub fn together(a: &Path, b: &Path) -> bool {
    if cfg!(debug_assertions) && !cfg!(test) {
        return false;
    }
    let (Some(a), Some(b)) = (top(a), top(b)) else { return false };
    key(Path::new(&a)) == key(Path::new(&b)) || disk(&a).is_some_and(|x| Some(x) == disk(&b))
}
pub fn drives() -> Vec<Drive> {
    if cfg!(debug_assertions) {
        return vec![];
    }
    // O disco do Windows e os de CD não servem; os da rede entram.
    let own = std::env::var("SystemDrive").unwrap_or_default().to_lowercase();
    smooth_base::files::drives().into_iter().filter(|d| d.icon != '\u{E958}' && !key(&d.path).starts_with(&own)).collect()
}
pub fn computer() -> String {
    let s = if cfg!(debug_assertions) { "Computador".into() } else { std::env::var("COMPUTERNAME").unwrap_or_default() };
    let s: String = s.chars().filter(|c| smooth_base::ops::allowed(*c)).collect();
    if s.trim().is_empty() { "Computador".into() } else { s }
}
/// A pasta escolhida, sem a parte que nós mesmos criamos, se a pessoa apontou para dentro dela.
pub fn base(p: &Path) -> PathBuf {
    let ours = |p: &Path| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(HOUSE));
    match p.parent() {
        Some(up) if ours(p) => up.into(),
        Some(up) if ours(up) && Mark::read(&long(p)).is_some() => up.parent().unwrap_or(up).into(),
        _ => p.into(),
    }
}
pub fn root(dest: &Path, house: &str) -> PathBuf {
    dest.join(HOUSE).join(house)
}
/// Onde está o destino agora. Um disco externo pode voltar com outra letra: quem diz que é ele é o
/// código gravado na pasta, e não a letra.
pub fn locate(dest: &Path, house: &str, id: &str) -> Option<PathBuf> {
    let is = |d: &Path| Mark::read(&long(&root(d, house))).is_some_and(|m| m.id == id);
    if is(dest) {
        return Some(dest.into());
    }
    if cfg!(debug_assertions) {
        return None;
    }
    let s = dest.to_string_lossy();
    let rest = s.get(1..).filter(|r| r.starts_with(":\\"))?;
    let all = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| all >> i & 1 == 1)
        .map(|i| format!("{}{rest}", (b'A' + i) as char))
        .filter(|d| matches!(unsafe { GetDriveTypeW(&HSTRING::from(&d[..3])) }, 2 | 3))
        .map(PathBuf::from)
        .find(|d| is(d))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mesmo_disco_e_espaco() {
        let d = std::env::temp_dir();
        assert!(together(&d, &d.join("nao existe")));
        let r = room(&d).unwrap();
        assert!(r.total > r.free && r.unit >= 4096);
        assert_eq!(base(Path::new(r"Q:\Copias\Smooth Backup")), Path::new(r"Q:\Copias"));
        assert_eq!(base(Path::new(r"Q:\Copias")), Path::new(r"Q:\Copias"));
    }
}
