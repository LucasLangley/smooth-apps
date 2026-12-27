//! Os discos do computador: o que o Windows conta deles, sem ler nem escrever o que guardam.
use smooth_base::tr;
use windows::core::*;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::SystemTimeToFileTime;
use windows::Win32::System::IO::DeviceIoControl;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Volume {
    pub letter: char,
    pub name: String,
    pub system: String,
    pub all: u64,
    pub free: u64,
    /// Dias desde a última otimização; `None` se nunca ou se o Windows não diz.
    pub tuned: Option<u32>,
    /// É onde está o Windows.
    pub home: bool,
}
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Health {
    /// Quanto da vida útil já foi.
    pub worn: u8,
    /// Do que a unidade tem de reserva, quanto sobra.
    pub spare: u8,
    pub hours: u64,
    /// Bytes já gravados.
    pub written: u64,
    pub heat: Option<i16>,
    /// A própria unidade avisa que algo está errado.
    pub alarm: bool,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Disk {
    pub n: u32,
    pub model: String,
    pub bus: &'static str,
    pub all: u64,
    /// Sem partes que giram. `None`: não disse.
    pub flash: Option<bool>,
    /// Dá para tirar com o computador ligado.
    pub loose: bool,
    pub heat: Option<i16>,
    pub health: Option<Health>,
    pub vols: Vec<Volume>,
}

struct File(HANDLE);
impl Drop for File {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
/// Só para perguntar o que é.
fn device(path: &HSTRING) -> Option<File> {
    unsafe { CreateFileW(path, 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok().map(File) }
}
unsafe fn ask(f: &File, code: u32, with: &[u8], room: usize) -> Option<Vec<u64>> {
    let mut b = vec![0u64; room / 8 + 1];
    let mut n = 0;
    DeviceIoControl(f.0, code, (!with.is_empty()).then_some(with.as_ptr() as _), with.len() as u32, Some(b.as_mut_ptr() as _), room as u32, Some(&mut n), None).ok()?;
    (n > 0).then_some(b)
}
unsafe fn prop(f: &File, id: STORAGE_PROPERTY_ID, room: usize) -> Option<Vec<u64>> {
    let q = STORAGE_PROPERTY_QUERY { PropertyId: id, QueryType: PropertyStandardQuery, ..Default::default() };
    ask(f, IOCTL_STORAGE_QUERY_PROPERTY, std::slice::from_raw_parts(&q as *const _ as *const u8, size_of_val(&q)), room)
}
fn cut(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}
unsafe fn number(f: &File) -> Option<u32> {
    ask(f, IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], size_of::<STORAGE_DEVICE_NUMBER>()).map(|b| (*(b.as_ptr() as *const STORAGE_DEVICE_NUMBER)).DeviceNumber)
}
/// O diário de saúde que toda unidade NVMe mantém, no formato do padrão dela.
pub fn health(b: &[u8]) -> Option<Health> {
    if b.len() < 192 {
        return None;
    }
    // Contadores de 16 bytes; a metade de cima só encheria em milênios.
    let long = |at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap_or_default());
    // Cada unidade gravada vale mil blocos de 512 bytes.
    // A temperatura vem contada do zero absoluto.
    let heat = Some(u16::from_le_bytes([b[1], b[2]]) as i16 - 273).filter(|t| (1..=110).contains(t));
    Some(Health { heat, alarm: b[0] != 0, spare: b[3], worn: b[5], written: long(48).saturating_mul(512_000), hours: long(128) })
}
unsafe fn nvme(f: &File) -> Option<Health> {
    // Os 8 bytes da pergunta e, em seguida, o que o protocolo quer saber: NVMe, um diário, o da saúde.
    const HEAD: usize = 8 + 40;
    let mut q = vec![0u8; HEAD + 512];
    let mut put = |at: usize, v: u32| q[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(0, StorageDeviceProtocolSpecificProperty.0 as u32);
    put(8, ProtocolTypeNvme.0 as u32);
    put(12, NVMeDataTypeLogPage.0 as u32);
    put(16, 2);
    put(24, 40);
    put(28, 512);
    let b = ask(f, IOCTL_STORAGE_QUERY_PROPERTY, &q, HEAD + 512)?;
    let b = std::slice::from_raw_parts(b.as_ptr() as *const u8, HEAD + 512);
    health(&b[HEAD..]).filter(|h| h.hours > 0 || h.written > 0)
}
unsafe fn disk(n: u32) -> Option<Disk> {
    let f = device(&HSTRING::from(format!(r"\\.\PhysicalDrive{n}")))?;
    let mut o = Disk { n, ..Default::default() };
    let mut fast = false;
    if let Some(b) = prop(&f, StorageDeviceProperty, 4096) {
        let d = &*(b.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR);
        let s = |at: u32| if at == 0 || at > 4000 { String::new() } else { PCSTR((b.as_ptr() as *const u8).add(at as usize)).to_string().unwrap_or_default().trim().to_string() };
        o.model = format!("{} {}", s(d.VendorIdOffset), s(d.ProductIdOffset)).trim().to_string();
        fast = d.BusType.0 == 17;
        (o.bus, o.loose) = match d.BusType.0 {
            17 => ("NVMe", false),
            11 => ("SATA", d.RemovableMedia),
            7 => ("USB", true),
            8 => ("RAID", false),
            12 | 13 => (tr!("Cartão"), true),
            14 | 15 => (tr!("Virtual"), false),
            _ => ("", d.RemovableMedia),
        };
    }
    o.all = ask(&f, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], 256).map_or(0, |b| (*(b.as_ptr() as *const DISK_GEOMETRY_EX)).DiskSize as u64);
    o.flash = if fast { Some(true) } else { prop(&f, StorageDeviceSeekPenaltyProperty, 16).map(|b| !(*(b.as_ptr() as *const DEVICE_SEEK_PENALTY_DESCRIPTOR)).IncursSeekPenalty) };
    o.heat = prop(&f, StorageDeviceTemperatureProperty, 512).and_then(|b| {
        let t = &*(b.as_ptr() as *const STORAGE_TEMPERATURE_DATA_DESCRIPTOR);
        // Quem não tem termômetro responde zero ou um número impossível.
        (t.InfoCount > 0).then(|| t.TemperatureInfo[0].Temperature).filter(|t| (1..=110).contains(t))
    });
    if fast {
        o.health = nvme(&f);
        o.heat = o.heat.or(o.health.and_then(|h| h.heat));
    }
    Some(o)
}
/// Dias entre a última otimização e agora.
fn tuned(guid: &str) -> Option<u32> {
    let (mut t, mut n) = (SYSTEMTIME::default(), size_of::<SYSTEMTIME>() as u32);
    unsafe {
        let key = HSTRING::from(format!(r"SOFTWARE\Microsoft\Dfrg\Statistics\{guid}"));
        RegGetValueW(HKEY_LOCAL_MACHINE, &key, w!("LastRunTime"), RRF_RT_REG_BINARY, None, Some(&mut t as *mut _ as _), Some(&mut n)).ok().ok()?;
        since(&t, &GetLocalTime())
    }
}
fn since(t: &SYSTEMTIME, now: &SYSTEMTIME) -> Option<u32> {
    let secs = |t: &SYSTEMTIME| {
        let mut f = FILETIME::default();
        (t.wYear > 1700 && unsafe { SystemTimeToFileTime(t, &mut f) }.is_ok()).then(|| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) / 10_000_000)
    };
    Some((secs(now)?.saturating_sub(secs(t)?) / 86_400) as u32)
}
/// Os discos, na ordem do Windows, com o que há em cada um. Pode demorar com um disco dormindo.
pub fn list() -> Vec<Disk> {
    if cfg!(debug_assertions) {
        return fake();
    }
    unsafe { real() }
}
unsafe fn real() -> Vec<Disk> {
    let mut out: Vec<Disk> = (0..32).filter_map(|n| disk(n)).collect();
    let home = std::env::var("SystemDrive").ok().and_then(|s| s.chars().next()).unwrap_or('C').to_ascii_uppercase();
    let bits = GetLogicalDrives();
    for i in (0..26u8).filter(|i| bits & (1 << i) != 0) {
        let letter = (b'A' + i) as char;
        let root = HSTRING::from(format!("{letter}:\\"));
        if !matches!(GetDriveTypeW(&root), 2 | 3) {
            continue;
        }
        let Some(n) = device(&HSTRING::from(format!(r"\\.\{letter}:"))).and_then(|f| number(&f)) else { continue };
        let Some(d) = out.iter_mut().find(|d| d.n == n) else { continue };
        let (mut name, mut sys, mut guid) = ([0u16; 261], [0u16; 64], [0u16; 64]);
        let _ = GetVolumeInformationW(&root, Some(&mut name), None, None, None, Some(&mut sys));
        let (mut all, mut free) = (0, 0);
        let _ = GetDiskFreeSpaceExW(&root, None, Some(&mut all), Some(&mut free));
        let _ = GetVolumeNameForVolumeMountPointW(&root, &mut guid);
        let guid = cut(&guid);
        d.vols.push(Volume { letter, name: cut(&name), system: cut(&sys), all, free, tuned: tuned(guid.trim_start_matches(r"\\?\").trim_end_matches('\\')), home: letter == home });
    }
    // Um leitor de cartão vazio não tem tamanho.
    out.retain(|d| d.all > 0);
    out
}
fn fake() -> Vec<Disk> {
    const G: u64 = 1 << 30;
    let v = |letter, name: &str, system: &str, all: u64, free: u64, tuned, home| Volume { letter, name: name.into(), system: system.into(), all: all * G, free: free * G, tuned, home };
    vec![
        Disk { n: 0, model: "Contoso SSD 980".into(), bus: "NVMe", all: 1000 * G, flash: Some(true), heat: Some(41), health: Some(Health { worn: 6, spare: 100, hours: 5120, written: 38_400 * G, heat: Some(41), alarm: false }), vols: vec![v('C', "Windows", "NTFS", 700, 214, Some(4), true), v('D', "Jogos", "NTFS", 298, 21, Some(33), false)], ..Default::default() },
        Disk { n: 1, model: "Fabrikam HDD 2T".into(), bus: "SATA", all: 2000 * G, flash: Some(false), heat: Some(36), vols: vec![v('E', "Arquivo", "NTFS", 1998, 1240, None, false)], ..Default::default() },
        Disk { n: 2, model: "Pen drive 64".into(), bus: "USB", all: 60 * G, loose: true, vols: vec![v('F', "VIAGEM", "exFAT", 60, 44, None, false)], ..Default::default() },
    ]
}
/// As letras em uso, uma por bit.
pub fn bits() -> u32 {
    if cfg!(debug_assertions) { 0b111100 } else { unsafe { GetLogicalDrives() } }
}
/// Letras que ninguém usa.
pub fn free_letters() -> Vec<char> {
    let bits = bits();
    (3..26u8).filter(|i| bits & (1 << i) == 0).map(|i| (b'A' + i) as char).collect()
}
/// Quantas letras cabem no nome, conforme o formato.
pub fn longest(system: &str) -> usize {
    if system == "NTFS" || system == "ReFS" { 32 } else { 11 }
}
/// O nome sem o que o formato não aceita.
pub fn clean(name: &str, system: &str) -> String {
    let name: String = name.trim().chars().filter(|c| !c.is_control() && !r#"*?/\|,;:+=<>[]""#.contains(*c)).collect();
    let mut o = String::new();
    // O limite conta como o Windows conta, em metades de 16 bits.
    for c in name.chars() {
        if o.encode_utf16().count() + c.len_utf16() > longest(system) {
            break;
        }
        o.push(c);
    }
    o.trim_end().into()
}
pub fn rename(letter: char, name: &str) -> Result<()> {
    if cfg!(debug_assertions) {
        return Ok(());
    }
    unsafe { SetVolumeLabelW(&HSTRING::from(format!("{letter}:\\")), &HSTRING::from(name)) }
}
/// Troca a letra. Se a nova não pegar, a antiga volta.
pub fn letter(from: char, to: char) -> Result<()> {
    if cfg!(debug_assertions) {
        return Ok(());
    }
    let (from, to) = (HSTRING::from(format!("{from}:\\")), HSTRING::from(format!("{to}:\\")));
    let mut v = [0u16; 64];
    unsafe {
        GetVolumeNameForVolumeMountPointW(&from, &mut v)?;
        let v = PCWSTR(v.as_ptr());
        DeleteVolumeMountPointW(&from)?;
        if let Err(e) = SetVolumeMountPointW(&to, v) {
            let _ = SetVolumeMountPointW(&from, v);
            return Err(e);
        }
    }
    Ok(())
}
/// Pede ao Windows para soltar o disco inteiro. `Err` traz quem ainda o usa, se ele disser.
pub fn eject(n: u32) -> std::result::Result<(), String> {
    if cfg!(debug_assertions) {
        return Ok(());
    }
    unsafe {
        let Some(node) = node(n) else { return Err(String::new()) };
        // O que se tira é o aparelho que tem o disco dentro, não o disco.
        let mut up = 0;
        if CM_Get_Parent(&mut up, node, 0) != CR_SUCCESS {
            return Err(String::new());
        }
        let (mut kind, mut who) = (PNP_VetoTypeUnknown, [0u16; 260]);
        for i in 0..3 {
            if CM_Request_Device_EjectW(up, Some(&mut kind), Some(&mut who), 0) == CR_SUCCESS && kind == PNP_VetoTypeUnknown {
                return Ok(());
            }
            if i < 2 {
                std::thread::sleep(std::time::Duration::from_millis(400));
            }
        }
        // Só o nome de um programa ajuda; os outros motivos vêm com o código interno do aparelho.
        Err(if kind == PNP_VetoWindowsApp || kind == PNP_VetoWindowsService { cut(&who) } else { String::new() })
    }
}
unsafe fn node(n: u32) -> Option<u32> {
    let set = SetupDiGetClassDevsW(Some(&GUID_DEVINTERFACE_DISK), None, None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE).ok()?;
    let (mut i, mut found) = (0, None);
    while found.is_none() {
        let mut face = SP_DEVICE_INTERFACE_DATA { cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
        if SetupDiEnumDeviceInterfaces(set, None, &GUID_DEVINTERFACE_DISK, i, &mut face).is_err() {
            break;
        }
        i += 1;
        let mut b = [0u64; 300];
        let more = b.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
        (*more).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        let mut info = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        if SetupDiGetDeviceInterfaceDetailW(set, &face, Some(more), size_of_val(&b) as u32, None, Some(&mut info)).is_ok() {
            let path = PCWSTR(std::ptr::addr_of!((*more).DevicePath) as *const u16).to_hstring();
            if device(&path).and_then(|f| number(&f)) == Some(n) {
                found = Some(info.DevInst);
            }
        }
    }
    let _ = SetupDiDestroyDeviceInfoList(set);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nomes_que_o_formato_aceita() {
        assert_eq!(clean("  Fotos: 2026? ", "NTFS"), "Fotos 2026");
        assert_eq!(clean("Fotografias da família", "exFAT"), "Fotografias");
        assert_eq!(clean("abcdefghi 😀x", "FAT32"), "abcdefghi");
    }
    #[test]
    fn diario_de_saude() {
        let mut b = vec![0u8; 512];
        (b[3], b[5], b[48], b[129]) = (100, 7, 2, 1);
        (b[1], b[2]) = (0x37, 1);
        assert_eq!(health(&b), Some(Health { worn: 7, spare: 100, hours: 256, written: 1_024_000, heat: Some(38), alarm: false }));
        assert_eq!(health(&b[..100]), None);
    }
    #[test]
    fn dias_desde() {
        let t = |y, m, d| SYSTEMTIME { wYear: y, wMonth: m, wDay: d, wHour: 12, ..Default::default() };
        assert_eq!(since(&t(2026, 12, 21), &t(2026, 12, 27)), Some(6));
        assert_eq!(since(&t(2026, 12, 27), &t(2026, 12, 21)), Some(0));
        assert_eq!(since(&SYSTEMTIME::default(), &t(2026, 12, 21)), None);
    }
    /// Só lê, e só conta o que não identifica o computador.
    #[test]
    #[ignore]
    fn este_computador() {
        let v = unsafe { real() };
        assert!(v.iter().any(|d| d.vols.iter().any(|v| v.home && v.all > v.free && v.system == "NTFS")));
        for d in &v {
            println!("{} {:?} {:?} {:?} vols {:?} node {}", d.bus, d.flash, d.heat, d.health.map(|h| (h.worn, h.spare, h.alarm)), d.vols.iter().map(|v| v.tuned).collect::<Vec<_>>(), unsafe { node(d.n) }.is_some());
        }
    }
}
