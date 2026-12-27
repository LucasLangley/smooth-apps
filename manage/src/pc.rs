//! O computador: do que é feito, os discos e o que o Windows já instalou nele.
use crate::table::{Dot, Line};
use crate::util::{cut, from_days, reg, reg_num, text};
use smooth_base::files::{size, when};
use smooth_base::tr;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::UpdateAgent::*;
use windows::Win32::System::IO::DeviceIoControl;

fn yes(b: bool) -> String {
    if b { tr!("Ligado") } else { tr!("Desligado") }.into()
}
/// "3 dias e 4 horas"
fn span(s: u64) -> String {
    let (d, h, m) = (s / 86400, s / 3600 % 24, s / 60 % 60);
    if d > 0 { tr!("{} d {} h", d, h) } else if h > 0 { tr!("{} h {} min", h, m) } else { tr!("{} min", m) }
}
/// Quantos núcleos de verdade há, sem contar os que o processador finge ter.
unsafe fn cores() -> usize {
    let mut n = 0;
    let _ = GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut n);
    let mut b = vec![0u64; n as usize / 8 + 1];
    if GetLogicalProcessorInformationEx(RelationProcessorCore, Some(b.as_mut_ptr() as _), &mut n).is_err() {
        return 0;
    }
    let (mut at, mut c) = (0usize, 0);
    while at + 8 <= n as usize {
        let step = (*((b.as_ptr() as *const u8).add(at) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX)).Size as usize;
        if step == 0 {
            break;
        }
        at += step;
        c += 1;
    }
    c
}
pub fn about() -> Result<Vec<Line>> {
    const NT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    const BIOS: &str = r"HARDWARE\DESCRIPTION\System\BIOS";
    let lm = HKEY_LOCAL_MACHINE;
    let mut out: Vec<Line> = vec![];
    let mut group = "";
    let mut add = |g: &'static str, what: &str, v: String| {
        if !g.is_empty() {
            group = g;
        }
        let v = v.split_whitespace().collect::<Vec<_>>().join(" ");
        // O fabricante que não preencheu deixa isto no lugar.
        if !v.is_empty() && !["To Be Filled By O.E.M.", "Default string", "System Product Name", "System manufacturer"].iter().any(|s| s.eq_ignore_ascii_case(&v)) {
            out.push(Line::new(format!("{group}/{what}"), vec![what.into(), v]).group(group));
        }
    };
    unsafe {
        let build = reg(lm, NT, "CurrentBuildNumber").unwrap_or_default();
        // O Registro ainda chama o 11 de 10.
        let mut name = reg(lm, NT, "ProductName").unwrap_or_default();
        if build.parse::<u32>().is_ok_and(|b| b >= 22000) {
            name = name.replace("Windows 10", "Windows 11");
        }
        add("Windows", tr!("Edição"), name);
        add("", tr!("Versão"), format!("{} ({}.{})", reg(lm, NT, "DisplayVersion").unwrap_or_default(), build, reg_num(lm, NT, "UBR").unwrap_or(0)));
        let installed = reg_num(lm, NT, "InstallDate").map_or(0, |s| (s as u64 + 11_644_473_600) * 10_000_000);
        add("", tr!("Instalado em"), when(installed));
        add("", tr!("Ligado há"), span(GetTickCount64() / 1000));
        add("", tr!("Nome do computador"), std::env::var("COMPUTERNAME").unwrap_or_default());
        add("", tr!("Inicialização segura"), reg_num(lm, r"SYSTEM\CurrentControlSet\Control\SecureBoot\State", "UEFISecureBootEnabled").map(|n| yes(n == 1)).unwrap_or_default());
        add(tr!("Computador"), tr!("Fabricante"), reg(lm, BIOS, "SystemManufacturer").unwrap_or_default());
        add("", tr!("Modelo"), reg(lm, BIOS, "SystemProductName").unwrap_or_default());
        add("", tr!("Placa-mãe"), format!("{} {}", reg(lm, BIOS, "BaseBoardManufacturer").unwrap_or_default(), reg(lm, BIOS, "BaseBoardProduct").unwrap_or_default()));
        add("", "BIOS", format!("{} {}, {}", reg(lm, BIOS, "BIOSVendor").unwrap_or_default(), reg(lm, BIOS, "BIOSVersion").unwrap_or_default(), reg(lm, BIOS, "BIOSReleaseDate").unwrap_or_default()));
        const CPU: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
        add(tr!("Processador e memória"), tr!("Processador"), reg(lm, CPU, "ProcessorNameString").unwrap_or_default());
        add("", tr!("Núcleos"), tr!("{} de verdade, {} para o Windows", cores(), GetActiveProcessorCount(ALL_PROCESSOR_GROUPS)));
        add("", tr!("Velocidade de base"), reg_num(lm, CPU, "~MHz").map(|m| format!("{:.2} GHz", m as f32 / 1000.0).replace('.', smooth_base::lang::comma())).unwrap_or_default());
        add("", tr!("Virtualização"), yes(IsProcessorFeaturePresent(PF_VIRT_FIRMWARE_ENABLED).as_bool() || reg_num(lm, r"SYSTEM\CurrentControlSet\Control\DeviceGuard", "EnableVirtualizationBasedSecurity") == Some(1)));
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if GlobalMemoryStatusEx(&mut m).is_ok() {
            let mut kb = 0;
            let _ = GetPhysicallyInstalledSystemMemory(&mut kb);
            add("", tr!("Memória"), tr!("{}, {} livres", size(if kb > 0 { kb * 1024 } else { m.ullTotalPhys }), size(m.ullAvailPhys)));
        }
        if let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() {
            let mut i = 0;
            while let Ok(a) = f.EnumAdapters1(i) {
                i += 1;
                let Ok(d) = a.GetDesc1() else { continue };
                // O desenhista de reserva do Windows não é uma placa.
                if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                    continue;
                }
                let v = a.CheckInterfaceSupport(&IDXGIDevice::IID).unwrap_or(0) as u64;
                add(tr!("Vídeo"), &cut(&d.Description), tr!("{} de memória, driver {}", size(d.DedicatedVideoMemory as u64), format_args!("{}.{}.{}.{}", v >> 48, v >> 32 & 0xffff, v >> 16 & 0xffff, v & 0xffff)));
            }
        }
        let mut i = 0;
        let mut n = 0;
        let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        while EnumDisplayDevicesW(None, i, &mut d, 0).as_bool() {
            i += 1;
            let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            if d.StateFlags.contains(DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) && EnumDisplaySettingsW(PCWSTR(d.DeviceName.as_ptr()), ENUM_CURRENT_SETTINGS, &mut m).as_bool() {
                n += 1;
                add(tr!("Vídeo"), &tr!("Tela {}", n), tr!("{} × {}, {} Hz", m.dmPelsWidth, m.dmPelsHeight, m.dmDisplayFrequency));
            }
        }
        for (name, kind, ip) in cards() {
            add(tr!("Rede"), &name, format!("{kind} {ip}"));
        }
        let mut p = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut p).is_ok() && p.BatteryFlag & 128 == 0 && p.BatteryLifePercent <= 100 {
            add(tr!("Energia"), tr!("Bateria"), if p.ACLineStatus == 1 { tr!("{}%, na tomada", p.BatteryLifePercent) } else { format!("{}%", p.BatteryLifePercent) });
        }
    }
    Ok(out)
}
/// Placas de rede ligadas: nome, tipo e endereço.
unsafe fn cards() -> Vec<(String, String, String)> {
    use windows::Win32::NetworkManagement::IpHelper::*;
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::*;
    let mut n = 32_768;
    let mut b = vec![0u64; n as usize / 8];
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut r = GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(b.as_mut_ptr() as _), &mut n);
    if r == ERROR_BUFFER_OVERFLOW.0 {
        b = vec![0u64; n as usize / 8 + 1];
        r = GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(b.as_mut_ptr() as _), &mut n);
    }
    let mut out = vec![];
    let mut p = if r == 0 { b.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH } else { std::ptr::null() };
    while !p.is_null() {
        let a = &*p;
        p = a.Next;
        if a.OperStatus != IfOperStatusUp || a.IfType == IF_TYPE_SOFTWARE_LOOPBACK {
            continue;
        }
        let mut ip = String::new();
        let mut u = a.FirstUnicastAddress;
        while !u.is_null() {
            let s = (*u).Address.lpSockaddr;
            if (*s).sa_family == AF_INET {
                ip = std::net::Ipv4Addr::from((*(s as *const SOCKADDR_IN)).sin_addr.S_un.S_addr.to_ne_bytes()).to_string();
                break;
            }
            u = (*u).Next;
        }
        out.push((text(a.FriendlyName.0), text(a.Description.0), ip));
    }
    out
}

struct File(HANDLE);
impl Drop for File {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
/// Só para perguntar o que é: não lê nem escreve o que está no disco.
fn device(path: &str) -> Option<File> {
    unsafe { CreateFileW(&HSTRING::from(path), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok().map(File) }
}
unsafe fn ask(f: &File, code: u32, with: &[u8], room: usize) -> Option<Vec<u64>> {
    let mut b = vec![0u64; room / 8 + 1];
    let mut n = 0;
    DeviceIoControl(f.0, code, (!with.is_empty()).then_some(with.as_ptr() as _), with.len() as u32, Some(b.as_mut_ptr() as _), room as u32, Some(&mut n), None).ok()?;
    Some(b)
}
struct Volume {
    root: String,
    name: String,
    system: String,
    all: u64,
    free: u64,
    /// Em que disco e em que pedaço dele.
    at: Option<(u32, u32)>,
}
unsafe fn volumes() -> Vec<Volume> {
    let bits = GetLogicalDrives();
    let mut out = vec![];
    for i in (0..26u8).filter(|i| bits & (1 << i) != 0) {
        let root = format!("{}:\\", (b'A' + i) as char);
        let h = HSTRING::from(&root);
        // Pasta da rede ou CD: não é pedaço de um disco daqui.
        if !matches!(GetDriveTypeW(&h), 2 | 3) {
            continue;
        }
        let (mut name, mut sys) = ([0u16; 261], [0u16; 64]);
        let _ = GetVolumeInformationW(&h, Some(&mut name), None, None, None, Some(&mut sys));
        let (mut all, mut free) = (0, 0);
        let _ = GetDiskFreeSpaceExW(&h, None, Some(&mut all), Some(&mut free));
        let at = device(&format!(r"\\.\{}", &root[..2])).and_then(|f| ask(&f, IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], 12)).map(|b| {
            let d = &*(b.as_ptr() as *const STORAGE_DEVICE_NUMBER);
            (d.DeviceNumber, d.PartitionNumber)
        });
        out.push(Volume { root, name: cut(&name), system: cut(&sys), all, free, at });
    }
    out
}
fn part_name(guid: GUID) -> &'static str {
    match guid.to_u128() {
        0xc12a7328_f81f_11d2_ba4b_00a0c93ec93b => tr!("Inicialização (EFI)"),
        0xe3c9e316_0b5c_4db8_817d_f92df00215ae => tr!("Reservada pelo Windows"),
        0xde94bba4_06d1_4d40_a16a_bfd50179d6ac => tr!("Recuperação"),
        0x0fc63daf_8483_4772_8e79_3d69d8477de4 => "Linux",
        _ => tr!("Sem letra"),
    }
}
pub fn disks() -> Result<Vec<Line>> {
    let mut out = vec![];
    unsafe {
        let vols = volumes();
        let mut used = vec![];
        for n in 0..32u32 {
            let Some(f) = device(&format!(r"\\.\PhysicalDrive{n}")) else { continue };
            let q = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceProperty, QueryType: PropertyStandardQuery, ..Default::default() };
            let q = std::slice::from_raw_parts(&q as *const _ as *const u8, size_of_val(&q));
            let (mut model, mut bus) = (String::new(), "");
            if let Some(b) = ask(&f, IOCTL_STORAGE_QUERY_PROPERTY, q, 4096) {
                let d = &*(b.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR);
                let s = |at: u32| if at == 0 || at > 4000 { String::new() } else { PCSTR((b.as_ptr() as *const u8).add(at as usize)).to_string().unwrap_or_default().trim().to_string() };
                model = format!("{} {}", s(d.VendorIdOffset), s(d.ProductIdOffset)).trim().to_string();
                bus = match d.BusType.0 {
                    17 => "NVMe",
                    11 => "SATA",
                    7 => "USB",
                    8 => "RAID",
                    12 | 13 => tr!("Cartão"),
                    14 | 15 => tr!("Virtual"),
                    _ => "",
                };
            }
            let all = ask(&f, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], 256).map_or(0, |b| (*(b.as_ptr() as *const DISK_GEOMETRY_EX)).DiskSize as u64);
            let group = [tr!("Disco {}", n), model, bus.to_string(), if all > 0 { size(all) } else { String::new() }].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
            let Some(b) = ask(&f, IOCTL_DISK_GET_DRIVE_LAYOUT_EX, &[], 48 + 144 * 128) else { continue };
            let lay = &*(b.as_ptr() as *const DRIVE_LAYOUT_INFORMATION_EX);
            let parts = std::slice::from_raw_parts(lay.PartitionEntry.as_ptr(), lay.PartitionCount as usize);
            // Uma partição estendida só guarda outras: quem conta são as de dentro.
            let real = |p: &&PARTITION_INFORMATION_EX| p.PartitionLength > 0 && (p.PartitionStyle == PARTITION_STYLE_GPT || !matches!(p.Anonymous.Mbr.PartitionType, 0 | 5 | 15));
            let mut parts: Vec<_> = parts.iter().filter(real).collect();
            parts.sort_by_key(|p| p.StartingOffset);
            let taken: Vec<(u64, u64)> = parts.iter().map(|p| (p.StartingOffset as u64, p.PartitionLength as u64)).collect();
            let mut holes = holes(&taken, all).into_iter().peekable();
            let empty = |(at, len): (u64, u64)| Line { nums: vec![0, 0, len, 0], ..Line::new(format!("livre:{n}:{at}"), vec![tr!("Sem uso").into(), String::new(), size(len), String::new()]).group(&group).with(tr!("O que é"), tr!("Espaço que não está em nenhuma partição.")) };
            for p in parts {
                while let Some(h) = holes.next_if(|h| h.0 < p.StartingOffset as u64) {
                    out.push(empty(h));
                }
                let v = vols.iter().position(|v| v.at == Some((n, p.PartitionNumber)));
                let what = if p.PartitionStyle == PARTITION_STYLE_GPT { part_name(p.Anonymous.Gpt.PartitionType) } else { tr!("Sem letra") };
                out.push(match v {
                    Some(i) => {
                        used.push(i);
                        volume(&vols[i], &group)
                    }
                    None => Line { nums: vec![0, 0, p.PartitionLength as u64, 0], ..Line::new(format!("{n}/{}", p.PartitionNumber), vec![what.into(), String::new(), size(p.PartitionLength as u64), String::new()]).group(&group).dot(Dot::Off) },
                });
            }
            out.extend(holes.map(empty));
        }
        for (_, v) in vols.iter().enumerate().filter(|(i, _)| !used.contains(i)) {
            out.push(volume(v, tr!("Outros")));
        }
    }
    Ok(out)
}
/// Os pedaços do disco que nenhuma partição usa. Os menores que 8 MB são só alinhamento.
fn holes(parts: &[(u64, u64)], all: u64) -> Vec<(u64, u64)> {
    let mut at = 0;
    let mut v = vec![];
    for (from, len) in parts.iter().copied().chain([(all, 0)]) {
        if from >= at + (8 << 20) {
            v.push((at, from - at));
        }
        at = at.max(from + len);
    }
    v
}
fn volume(v: &Volume, group: &str) -> Line {
    let low = v.all > 0 && v.free < v.all / 10;
    let name = if v.name.is_empty() { tr!("Disco local").to_string() } else { v.name.clone() };
    let mut l = Line::new(v.root.clone(), vec![format!("{name} ({})", &v.root[..2]), v.system.clone(), size(v.all), size(v.free)]).group(group).dot(if low { Dot::Warn } else { Dot::Good });
    l.nums = vec![0, 0, v.all, v.free];
    l.on = true;
    l.with(tr!("Usado"), format!("{}%", (v.all - v.free.min(v.all)) * 100 / v.all.max(1)))
}

/// O que o Windows Update já instalou ou tentou.
pub fn updates() -> Result<Vec<Line>> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let s: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_ALL)?;
        let q = s.CreateUpdateSearcher()?;
        let n = q.GetTotalHistoryCount()?.min(500);
        if n == 0 {
            return Ok(vec![]);
        }
        let v = q.QueryHistory(0, n)?;
        let mut out = vec![];
        for i in 0..v.Count()? {
            let e = v.get_Item(i)?;
            let title = e.Title()?.to_string();
            if title.is_empty() {
                continue;
            }
            let (res, dot) = match e.ResultCode()?.0 {
                2 | 3 => (tr!("Instalada"), Dot::Good),
                1 => (tr!("Instalando"), Dot::None),
                5 => (tr!("Cancelada"), Dot::Off),
                _ => (tr!("Falhou"), Dot::Bad),
            };
            let t = from_days(e.Date()?, false);
            let mut l = Line::new(format!("{t}/{title}"), vec![title, res.into(), when(t)]).dot(dot).group(tr!("Já passaram"));
            l.nums = vec![0, 0, t];
            l.nums.clear();
            let code = e.HResult().unwrap_or(0);
            l = l.with(tr!("O que é"), e.Description().unwrap_or_default().to_string());
            if code != 0 && dot == Dot::Bad {
                l = l.with(tr!("Por que falhou"), format!("{} (0x{code:08X})", Error::from(HRESULT(code)).message()));
            }
            out.push(l.with(tr!("Mais sobre isto"), e.SupportUrl().unwrap_or_default().to_string()));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn espaco_sem_uso() {
        const M: u64 = 1 << 20;
        assert_eq!(super::holes(&[(M, 100 * M), (101 * M, 50 * M), (200 * M, 100 * M)], 400 * M), [(151 * M, 49 * M), (300 * M, 100 * M)]);
        assert_eq!(super::holes(&[(M, 398 * M)], 400 * M), []);
        assert_eq!(super::holes(&[], 400 * M), [(0, 400 * M)]);
    }
    #[test]
    #[ignore = "lê este computador e só diz quantos itens são"]
    fn le_o_computador() {
        println!("informações {}, partes de disco {}, atualizações {:?}", super::about().unwrap().len(), super::disks().unwrap().len(), super::updates().map(|v| v.len()));
    }
}
