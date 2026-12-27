//! O resto dos ajustes: cor de destaque, proxy, endereço e DNS, nome do computador, ponteiro,
//! botões de energia e as ajudas do teclado.
use crate::sys::{announce, num, scheme, string, wallpaper, write, REAL};
use smooth_base::{boss, tr};
use std::os::windows::process::CommandExt;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinInet::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

// A cor de destaque.

/// Como a pessoa escolheria: do vermelho ao cinza.
pub const COLORS: [u32; 24] = [0xffb900, 0xf7630c, 0xda3b01, 0xe74856, 0xe81123, 0xea005e, 0xc30052, 0xe3008c, 0xbf0077, 0xb146c2, 0x881798, 0x744da9, 0x6b69d6, 0x0063b1, 0x0078d4, 0x0099bc, 0x038387, 0x00b294, 0x10893e, 0x107c10, 0x498205, 0x847545, 0x567c73, 0x68768a];
/// O Windows guarda as cores de trás para a frente.
fn flip(c: u32) -> u32 {
    (c & 0xff) << 16 | c & 0xff00 | c >> 16 & 0xff
}
pub fn accent() -> Option<u32> {
    num(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\DWM", "AccentColor").map(|c| flip(c & 0xffffff))
}
pub fn hex(s: &str) -> Option<u32> {
    let s = s.trim().trim_start_matches('#');
    (s.len() == 6 && s.is_ascii()).then(|| u32::from_str_radix(s, 16).ok()).flatten()
}
#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct Colors {
    start: u32,
    accent: u32,
}
/// As duas funções que a própria tela do Windows usa para as cores. Só têm número, não nome.
fn theme(n: usize) -> Option<unsafe extern "system" fn() -> isize> {
    unsafe { GetProcAddress(LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?, PCSTR(n as _)) }
}
#[cfg(test)]
fn colors() -> Option<Colors> {
    let mut c = Colors::default();
    unsafe {
        let f: unsafe extern "system" fn(*mut Colors, BOOL) -> HRESULT = std::mem::transmute(theme(120)?);
        f(&mut c, false.into()).is_ok().then_some(c)
    }
}
pub fn set_accent(c: u32) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    // Escolher uma cor desliga a que vem do papel de parede.
    write(HKEY_CURRENT_USER, r"Control Panel\Desktop", "AutoColorization", REG_DWORD, &0u32.to_le_bytes())?;
    let v = flip(c) | 0xff00_0000;
    let f = theme(122).ok_or_else(|| Error::from(E_NOTIMPL))?;
    unsafe {
        let f: unsafe extern "system" fn(*const Colors, BOOL) -> HRESULT = std::mem::transmute(f);
        f(&Colors { start: v, accent: v }, true.into()).ok()?;
    }
    announce("ImmersiveColorSet");
    Ok(())
}
/// A cor passa a sair do papel de parede. O Windows só a calcula quando ele muda.
pub fn auto_accent(on: bool) -> Result<()> {
    write(HKEY_CURRENT_USER, r"Control Panel\Desktop", "AutoColorization", REG_DWORD, &u32::from(on).to_le_bytes())?;
    if let Some(p) = wallpaper().filter(|_| on) {
        crate::sys::set_wallpaper(&p)?;
    }
    announce("ImmersiveColorSet");
    Ok(())
}

// O proxy.

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Proxy {
    pub on: bool,
    pub server: String,
    /// Endereços que não passam por ele, separados por ponto e vírgula.
    pub skip: String,
    pub script: String,
    /// O Windows procura um sozinho na rede.
    pub find: bool,
}
pub fn proxy() -> Proxy {
    use INTERNET_PER_CONN_OPTIONW as O;
    let o = |n| O { dwOption: n, ..Default::default() };
    let mut v = [o(INTERNET_PER_CONN_FLAGS), o(INTERNET_PER_CONN_PROXY_SERVER), o(INTERNET_PER_CONN_PROXY_BYPASS), o(INTERNET_PER_CONN_AUTOCONFIG_URL)];
    let mut n = size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32;
    let mut l = INTERNET_PER_CONN_OPTION_LISTW { dwSize: n, dwOptionCount: v.len() as u32, pOptions: v.as_mut_ptr(), ..Default::default() };
    unsafe {
        if InternetQueryOptionW(None, INTERNET_OPTION_PER_CONNECTION_OPTION, Some(&mut l as *mut _ as _), &mut n).is_err() {
            return Proxy::default();
        }
        let take = |o: &O| {
            let p = o.Value.pszValue;
            if p.is_null() {
                return String::new();
            }
            let s = p.to_string().unwrap_or_default();
            let _ = GlobalFree(Some(HGLOBAL(p.0 as _)));
            s
        };
        let f = v[0].Value.dwValue;
        let script = take(&v[3]);
        Proxy { on: f & PROXY_TYPE_PROXY != 0, find: f & PROXY_TYPE_AUTO_DETECT != 0, server: take(&v[1]), skip: take(&v[2]), script: if f & PROXY_TYPE_AUTO_PROXY_URL != 0 { script } else { String::new() } }
    }
}
pub fn set_proxy(p: &Proxy) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    use INTERNET_PER_CONN_OPTIONW as O;
    let mut wide: Vec<Vec<u16>> = [&p.server, &p.skip, &p.script].map(|s| s.encode_utf16().chain([0]).collect()).into();
    let mut f = PROXY_TYPE_DIRECT;
    for (on, n) in [(p.on, PROXY_TYPE_PROXY), (p.find, PROXY_TYPE_AUTO_DETECT), (!p.script.is_empty(), PROXY_TYPE_AUTO_PROXY_URL)] {
        f |= if on { n } else { 0 };
    }
    let mut v = vec![O { dwOption: INTERNET_PER_CONN_FLAGS, ..Default::default() }];
    v[0].Value.dwValue = f;
    for (n, w) in [INTERNET_PER_CONN_PROXY_SERVER, INTERNET_PER_CONN_PROXY_BYPASS, INTERNET_PER_CONN_AUTOCONFIG_URL].into_iter().zip(&mut wide) {
        let mut o = O { dwOption: n, ..Default::default() };
        o.Value.pszValue = PWSTR(w.as_mut_ptr());
        v.push(o);
    }
    let l = INTERNET_PER_CONN_OPTION_LISTW { dwSize: size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32, dwOptionCount: v.len() as u32, pOptions: v.as_mut_ptr(), ..Default::default() };
    unsafe {
        InternetSetOptionW(None, INTERNET_OPTION_PER_CONNECTION_OPTION, Some(&l as *const _ as _), l.dwSize)?;
        // Quem já está aberto lê de novo.
        InternetSetOptionW(None, INTERNET_OPTION_SETTINGS_CHANGED, None, 0)?;
        InternetSetOptionW(None, INTERNET_OPTION_REFRESH, None, 0)
    }
}
/// `servidor:porta`, com ou sem `http://` na frente.
pub fn server(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches('/');
    let s = s.strip_prefix("http://").or_else(|| s.strip_prefix("https://")).unwrap_or(s);
    // Um por tipo de conexão também vale: `http=a:1;https=b:2`.
    let one = |p: &str| {
        let p = p.split_once('=').map_or(p, |x| x.1);
        p.rsplit_once(':').is_some_and(|(h, n)| !h.is_empty() && !h.contains(char::is_whitespace) && n.parse::<u16>().is_ok_and(|n| n > 0))
    };
    (!s.is_empty() && s.split(';').all(one)).then(|| s.to_string())
}

// O que pede administrador: endereço, DNS, nome e hora.

/// Quantos bits são da rede, escrito como máscara.
pub fn mask(bits: u8) -> String {
    let m = if bits == 0 { 0 } else { u32::MAX << (32 - bits.min(32) as u32) };
    let b = m.to_be_bytes();
    format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3])
}
pub fn four(s: &str) -> Option<[u8; 4]> {
    s.trim().parse::<std::net::Ipv4Addr>().ok().map(|a| a.octets())
}
/// O que está errado num endereço fixo, antes de tentar gravar.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Wrong {
    Ip,
    Mask,
    Gate,
    /// O roteador ficou fora da rede do computador.
    Far,
}
pub fn check(ip: &str, m: &str, gate: &str) -> std::result::Result<(), Wrong> {
    let n = |s: &str| four(s).map(u32::from_be_bytes);
    let ip = n(ip).filter(|v| *v >> 24 != 0 && *v >> 24 != 127 && *v >> 28 < 14).ok_or(Wrong::Ip)?;
    let m = n(m).filter(|v| *v != 0 && v.leading_ones() + v.trailing_zeros() == 32 && v.leading_ones() < 31).ok_or(Wrong::Mask)?;
    // O primeiro é o nome da rede, e o último fala com todos.
    if ip & !m == 0 || ip & !m == !m {
        return Err(Wrong::Ip);
    }
    let g = n(gate).filter(|g| *g != ip).ok_or(Wrong::Gate)?;
    if g & m == ip & m { Ok(()) } else { Err(Wrong::Far) }
}
/// Os DNS mais usados: IPv4 e IPv6.
pub const DNS: [(&str, &str, &str); 4] = [
    ("Cloudflare", "1.1.1.1,1.0.0.1", "2606:4700:4700::1111,2606:4700:4700::1001"),
    ("Google", "8.8.8.8,8.8.4.4", "2001:4860:4860::8888,2001:4860:4860::8844"),
    ("Quad9", "9.9.9.9,149.112.112.112", "2620:fe::fe,2620:fe::9"),
    ("AdGuard", "94.140.14.14,94.140.15.15", "2a10:50c0::ad1:ff,2a10:50c0::ad2:ff"),
];
/// Um ou mais endereços escritos à mão, do jeito que o Windows guarda.
pub fn servers(s: &str) -> Option<String> {
    let v: Vec<&str> = s.split([',', ';', ' ']).filter(|p| !p.is_empty()).collect();
    (!v.is_empty() && v.len() <= 4 && v.iter().all(|p| four(p).is_some())).then(|| v.join(","))
}
/// Se o texto guardado é o mesmo conjunto de endereços, qualquer que seja o separador.
pub fn dns_at(own: &str) -> usize {
    match servers(own) {
        None if own.trim().is_empty() => 0,
        s => DNS.iter().position(|d| Some(d.1) == s.as_deref()).map_or(DNS.len() + 1, |i| i + 1),
    }
}
fn set_dns(id: &str, list: &str, six: bool) -> Result<()> {
    let ok = if six { list.is_empty() || list.split(',').all(|p| p.parse::<std::net::Ipv6Addr>().is_ok()) } else { list.is_empty() || servers(list).is_some() };
    let id = GUID::try_from(id.trim_matches(['{', '}'])).ok().filter(|_| ok).ok_or_else(|| Error::from(E_INVALIDARG))?;
    let mut w: Vec<u16> = list.encode_utf16().chain([0]).collect();
    let s = DNS_INTERFACE_SETTINGS { Version: DNS_SETTINGS_VERSION1, Flags: (DNS_SETTING_NAMESERVER | if six { DNS_SETTING_IPV6 } else { 0 }) as u64, NameServer: PWSTR(w.as_mut_ptr()), ..Default::default() };
    unsafe { SetInterfaceDnsSettings(id, &s) }.ok()
}
/// Um programa do Windows, pelo caminho inteiro e sem janela.
fn tool(name: &str, args: &[&str]) -> Result<()> {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let s = std::process::Command::new(format!(r"{root}\System32\{name}")).args(args).creation_flags(0x0800_0000).output().map_err(|e| Error::from(HRESULT::from_win32(e.raw_os_error().unwrap_or(1) as u32)))?;
    if s.status.success() { Ok(()) } else { Err(E_FAIL.into()) }
}
/// Letras, números e hífen, até 15, e não só números: é o que a rede do Windows aceita.
pub fn good_name(s: &str) -> bool {
    (1..=15).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !s.starts_with('-') && !s.ends_with('-') && !s.chars().all(|c| c.is_ascii_digit())
}
const TIME: &str = r"SYSTEM\CurrentControlSet\Services\W32Time\Parameters";
fn set_type(s: &str) -> Result<()> {
    let b: Vec<u8> = s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    write(HKEY_LOCAL_MACHINE, TIME, "Type", REG_SZ, &b)
}
/// O serviço da hora costuma estar parado; já estar rodando não é erro.
fn sync() -> Result<()> {
    let _ = tool("net.exe", &["start", "w32time"]);
    tool("w32tm.exe", &["/config", "/update"])?;
    tool("w32tm.exe", &["/resync", "/force"])
}
/// Só na cópia aberta como administrador. Tudo é conferido de novo aqui.
fn apply(op: &[String]) -> Result<()> {
    let a: Vec<&str> = op.iter().map(String::as_str).collect();
    match a[..] {
        ["dns", id, four, six] => {
            set_dns(id, four, false)?;
            // Um computador sem IPv6 recusa a segunda parte, e tudo bem.
            let _ = set_dns(id, six, true);
            Ok(())
        }
        // Só o IPv4: o IPv6 continua como está.
        ["dns", id, four] => set_dns(id, four, false),
        ["ip", n, "auto"] => tool("netsh.exe", &["interface", "ipv4", "set", "address", &format!("name={}", index(n)?), "source=dhcp"]),
        ["ip", n, ip, m, gate] => {
            check(ip, m, gate).map_err(|_| Error::from(E_INVALIDARG))?;
            tool("netsh.exe", &["interface", "ipv4", "set", "address", &format!("name={}", index(n)?), "source=static", &format!("address={}", ip.trim()), &format!("mask={}", m.trim()), &format!("gateway={}", gate.trim())])
        }
        ["nome", s] if good_name(s) => unsafe { SetComputerNameExW(ComputerNamePhysicalDnsHostname, &HSTRING::from(s)) },
        ["hora", "ligar"] => set_type("NTP").and_then(|_| sync()),
        ["hora", "desligar"] => set_type("NoSync").and_then(|_| tool("w32tm.exe", &["/config", "/update"]).or(Ok(()))),
        ["hora", "acertar"] => sync(),
        ["hora", "por", t] => crate::time::set_clock(t),
        ["horario", from, to] => set_hours(index(from)?, index(to)?),
        ["pausa", weeks] => pause(index(weeks)?),
        ["memoria", gb] => set_swap(index(gb)?),
        ["ponto", "criar"] => point(),
        // O que abre com o Windows para todo mundo: só um que já está na lista.
        ["inicio", how @ ("ligar" | "desligar"), key, value] => {
            let s = crate::sys::startups().into_iter().find(|s| s.admin && s.key == key && s.value == value).ok_or_else(|| Error::from(E_INVALIDARG))?;
            crate::sys::set_startup(&s, how == "ligar")
        }
        _ => Err(E_INVALIDARG.into()),
    }
}
fn index(s: &str) -> Result<u32> {
    s.parse().map_err(|_| E_INVALIDARG.into())
}
/// Demora, e o Windows pede a permissão: chamar de outra thread.
pub fn ask_boss(op: &[String]) -> Result<()> {
    if !REAL {
        std::thread::sleep(std::time::Duration::from_millis(300));
        return Ok(());
    }
    boss::raise(op)
}
pub fn serve(op: &[String]) -> i32 {
    if op.is_empty() || !REAL {
        return E_INVALIDARG.0;
    }
    boss::code(apply(op))
}

// A limpeza que o Windows faz sozinho.

const POLICY: &str = r"Software\Microsoft\Windows\CurrentVersion\StorageSense\Parameters\StoragePolicy";
/// De quantos em quantos dias; 0 é só quando falta espaço.
pub const SWEEPS: [u32; 4] = [0, 1, 7, 30];
/// Há quantos dias parado na Lixeira, ou em Downloads, para sair; 0 é nunca.
pub const AGES: [u32; 5] = [0, 1, 14, 30, 60];
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Sweep {
    pub every: u32,
    pub bin: u32,
    pub down: u32,
}
pub fn sweep() -> Sweep {
    let n = |name, usual| num(HKEY_CURRENT_USER, POLICY, name).unwrap_or(usual);
    let age = |on, days, usual| if n(on, usual) == 0 { 0 } else { n(days, 30) };
    Sweep { every: n("2048", 0), bin: age("08", "256", 1), down: age("32", "512", 0) }
}
pub fn set_sweep(s: Sweep) -> Result<()> {
    let set = |name, v: u32| write(HKEY_CURRENT_USER, POLICY, name, REG_DWORD, &v.to_le_bytes());
    set("2048", s.every)?;
    for (on, days, n) in [("08", "256", s.bin), ("32", "512", s.down)] {
        set(on, u32::from(n > 0))?;
        set(days, n)?;
    }
    Ok(())
}

// O horário em que o Windows não reinicia sozinho.

const UPDATE: &str = r"SOFTWARE\Microsoft\WindowsUpdate\UX\Settings";
/// Mais que isso o Windows não aceita.
pub const SPAN: u32 = 18;
/// De que hora a que hora.
pub fn hours() -> (u32, u32) {
    let n = |name, usual| num(HKEY_LOCAL_MACHINE, UPDATE, name).filter(|h| *h < 24).unwrap_or(usual);
    (n("ActiveHoursStart", 8), n("ActiveHoursEnd", 17))
}
/// Quantas horas vão de uma à outra, passando pela meia-noite se for o caso.
pub fn span((from, to): (u32, u32)) -> u32 {
    (to + 24 - from) % 24
}
fn set_hours(from: u32, to: u32) -> Result<()> {
    if from > 23 || to > 23 || !(1..=SPAN).contains(&span((from, to))) {
        return Err(E_INVALIDARG.into());
    }
    // Senão o Windows volta a escolher sozinho, pelo uso.
    for (name, v) in [("SmartActiveHoursState", 0), ("ActiveHoursStart", from), ("ActiveHoursEnd", to)] {
        write(HKEY_LOCAL_MACHINE, UPDATE, name, REG_DWORD, &v.to_le_bytes())?;
    }
    Ok(())
}

/// Quantas semanas dá para pausar as atualizações: o mesmo limite da tela do Windows.
pub const WEEKS: u32 = 5;
const DAY: u64 = 864_000_000_000;
fn iso(t: u64) -> Option<String> {
    let mut s = SYSTEMTIME::default();
    unsafe { windows::Win32::System::Time::FileTimeToSystemTime(&FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, &mut s) }.ok()?;
    Some(format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", s.wYear, s.wMonth, s.wDay, s.wHour, s.wMinute, s.wSecond))
}
fn ticks(s: &str) -> Option<u64> {
    let v: Vec<u16> = s.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse().ok()).collect::<Option<_>>()?;
    let &[y, m, d, h, n, s, ..] = &v[..] else { return None };
    let mut f = FILETIME::default();
    unsafe { windows::Win32::System::Time::SystemTimeToFileTime(&SYSTEMTIME { wYear: y, wMonth: m, wDay: d, wHour: h, wMinute: n, wSecond: s, ..Default::default() }, &mut f) }.ok()?;
    Some((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64)
}
/// Até quando as atualizações estão pausadas.
pub fn paused() -> Option<u64> {
    string(HKEY_LOCAL_MACHINE, UPDATE, "PauseUpdatesExpiryTime").and_then(|s| ticks(&s)).filter(|t| *t > crate::who::now())
}
/// Zero volta a receber.
fn pause(weeks: u32) -> Result<()> {
    if weeks > WEEKS {
        return Err(E_INVALIDARG.into());
    }
    let now = crate::who::now();
    let (from, to) = iso(now).zip(iso(now + u64::from(weeks) * 7 * DAY)).ok_or_else(|| Error::from(E_FAIL))?;
    for (name, v) in [("PauseFeatureUpdatesStartTime", &from), ("PauseFeatureUpdatesEndTime", &to), ("PauseQualityUpdatesStartTime", &from), ("PauseQualityUpdatesEndTime", &to), ("PauseUpdatesStartTime", &from), ("PauseUpdatesExpiryTime", &to)] {
        if weeks > 0 {
            write(HKEY_LOCAL_MACHINE, UPDATE, name, REG_SZ, &v.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>())?;
        } else {
            let r = unsafe { RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(UPDATE), &HSTRING::from(name)) };
            if r != ERROR_FILE_NOT_FOUND {
                r.ok()?;
            }
        }
    }
    Ok(())
}

// A memória em disco, para quando a de verdade acaba.

const MEMORY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
/// Até quantos GB; zero deixa o Windows escolher.
pub const PAGES: [u32; 5] = [0, 4, 8, 16, 32];
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Swap {
    /// `None`: alguém escolheu outra coisa.
    pub most: Option<u32>,
    /// Quanto do disco está reservado agora, e quanto disso está em uso.
    pub size: u64,
    pub used: u64,
}
/// Cada linha diz um arquivo, o tamanho em que começa e o maior, em MB.
fn limit(v: &[String]) -> Option<u32> {
    let [one] = v else { return None };
    if one.starts_with('?') {
        return Some(0);
    }
    let mb: u32 = one.rsplit(' ').next()?.parse().ok()?;
    PAGES[1..].iter().copied().find(|g| g * 1024 == mb)
}
pub fn swap() -> Swap {
    use windows::Win32::System::ProcessStatus::*;
    unsafe extern "system" fn each(to: *mut core::ffi::c_void, i: *mut ENUM_PAGE_FILE_INFORMATION, _: PCWSTR) -> BOOL {
        let (to, i) = unsafe { (&mut *(to as *mut (u64, u64)), &*i) };
        to.0 += i.TotalSize as u64;
        to.1 += i.TotalInUse as u64;
        true.into()
    }
    let v: Vec<String> = crate::sys::values(HKEY_LOCAL_MACHINE, MEMORY).into_iter().find(|v| v.0 == "PagingFiles").map(|v| v.1.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>()).map(|w| String::from_utf16_lossy(&w).split('\0').filter(|s| !s.is_empty()).map(str::to_string).collect()).unwrap_or_default();
    let (mut n, mut s) = ((0u64, 0u64), SYSTEM_INFO::default());
    unsafe {
        let _ = K32EnumPageFilesW(Some(each), &mut n as *mut _ as _);
        GetSystemInfo(&mut s);
    }
    let page = s.dwPageSize as u64;
    Swap { most: limit(&v), size: n.0 * page, used: n.1 * page }
}
/// Vale depois de reiniciar, como na tela do Windows.
fn set_swap(gb: u32) -> Result<()> {
    if !PAGES.contains(&gb) {
        return Err(E_INVALIDARG.into());
    }
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let line = if gb == 0 { r"?:\pagefile.sys".to_string() } else { format!(r"{drive}\pagefile.sys 1024 {}", gb * 1024) };
    write(HKEY_LOCAL_MACHINE, MEMORY, "PagingFiles", REG_MULTI_SZ, &line.encode_utf16().chain([0, 0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>())
}

/// Reinicia na tela azul das opções avançadas. Os programas abertos ainda podem pedir para salvar.
pub fn rescue() -> Result<()> {
    use std::os::windows::process::CommandExt;
    if !REAL {
        return Ok(());
    }
    let exe = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32").join("shutdown.exe");
    let r = std::process::Command::new(exe).args(["/r", "/o", "/t", "0"]).creation_flags(0x0800_0000).status();
    if r.is_ok_and(|s| s.success()) { Ok(()) } else { Err(E_FAIL.into()) }
}

// A tela de bloqueio.

/// Muda só a imagem; a tela continua sendo a do Windows.
pub fn set_lock(p: &std::path::Path) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    let f = windows::Storage::StorageFile::GetFileFromPathAsync(&HSTRING::from(p))?.join()?;
    windows::System::UserProfile::LockScreen::SetImageFileAsync(&f)?.join()
}

// Os pontos de restauração.

const POINTS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore";
/// Guarda como o Windows está agora. Leva até uns minutos.
fn point() -> Result<()> {
    use windows::Win32::System::Com::*;
    use windows::Win32::System::Restore::*;
    type Set = unsafe extern "system" fn(*const RESTOREPOINTINFOW, *mut STATEMGRSTATUS) -> BOOL;
    const RARELY: &str = "SystemRestorePointCreationFrequency";
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        // Os serviços do Windows respondem chamando este programa de volta, e precisam poder.
        CoInitializeSecurity(None, -1, None, None, RPC_C_AUTHN_LEVEL_PKT_PRIVACY, RPC_C_IMP_LEVEL_IDENTIFY, None, EOAC_NONE, None)?;
        let dll = LoadLibraryExW(w!("srclient.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let set: Set = std::mem::transmute(GetProcAddress(dll, s!("SRSetRestorePointW")).ok_or_else(Error::from_thread)?);
        let mut i = RESTOREPOINTINFOW { dwEventType: BEGIN_SYSTEM_CHANGE, dwRestorePtType: MODIFY_SETTINGS, ..Default::default() };
        let mut name = [0u16; 256];
        for (a, b) in name.iter_mut().zip(tr!("Criado no Smooth Settings").encode_utf16().take(255)) {
            *a = b;
        }
        i.szDescription = name;
        // Se já houve um nas últimas 24 horas, o Windows diz que criou e não cria. Zero desliga isso.
        let was = num(HKEY_LOCAL_MACHINE, POINTS, RARELY);
        write(HKEY_LOCAL_MACHINE, POINTS, RARELY, REG_DWORD, &0u32.to_le_bytes())?;
        let mut s = STATEMGRSTATUS::default();
        let ok = set(&i, &mut s).as_bool();
        match was {
            Some(n) => write(HKEY_LOCAL_MACHINE, POINTS, RARELY, REG_DWORD, &n.to_le_bytes())?,
            None => RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(POINTS), &HSTRING::from(RARELY)).ok()?,
        }
        if !ok {
            return Err(HRESULT::from_win32({ s.nStatus }.0).into());
        }
        i.dwEventType = END_SYSTEM_CHANGE;
        i.llSequenceNumber = s.llSequenceNumber;
        let _ = set(&i, &mut s);
        Ok(())
    }
}
/// A proteção do sistema está desligada: não há onde guardar.
pub fn unguarded(e: &Error) -> bool {
    e.code() == ERROR_SERVICE_DISABLED.to_hresult()
}

// O ponteiro.

const CURSORS: &str = r"Control Panel\Cursors";
/// Do menor, 1, ao maior, 15: é a régua que a tela do Windows mostra.
pub fn pointer() -> f32 {
    let n = num(HKEY_CURRENT_USER, CURSORS, "CursorBaseSize").unwrap_or(32).clamp(32, 256);
    ((n - 32) as f32 / 16.0).round() + 1.0
}
pub fn set_pointer(n: u32) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    let px = 32 + 16 * (n.clamp(1, 15) - 1);
    write(HKEY_CURRENT_USER, r"Software\Microsoft\Accessibility", "CursorSize", REG_DWORD, &n.to_le_bytes())?;
    write(HKEY_CURRENT_USER, CURSORS, "CursorBaseSize", REG_DWORD, &px.to_le_bytes())?;
    // Este pedido não tem nome nos manuais; é o que faz o tamanho valer na hora.
    unsafe { SystemParametersInfoW(SYSTEM_PARAMETERS_INFO_ACTION(0x2029), 0, Some(px as usize as _), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) }
}
/// O desenho do Windows em cada cor: o conjunto, e o começo do nome dos arquivos dele.
const LOOKS: [(&str, &str); 3] = [("Windows Aero", "aero_arrow"), ("Windows Black", "arrow_r"), ("Windows Inverted", "arrow_i")];
/// 0 branco, 1 preto, 2 o que inverte o que está embaixo; nada se for outro.
pub fn look() -> Option<usize> {
    let a = string(HKEY_CURRENT_USER, CURSORS, "Arrow").unwrap_or_default().to_lowercase();
    let f = a.rsplit('\\').next().unwrap_or("").trim_end_matches(".cur").to_string();
    if f.is_empty() {
        return Some(0);
    }
    LOOKS.iter().position(|l| f == l.1 || f.strip_prefix(l.1).is_some_and(|r| matches!(r, "l" | "m" | "_l" | "_xl")))
}
pub fn set_look(i: usize) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    let set = crate::hands::sets().into_iter().find(|s| s.id == LOOKS[i].0).ok_or_else(|| Error::from(E_FAIL))?;
    crate::hands::wear(&set)
}

// Os botões do computador.

const BUTTONS: GUID = GUID::from_u128(0x4f971e89_eebd_4455_a8de_9e59040e7347);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Button {
    Power,
    Sleep,
    Lid,
}
fn button(b: Button) -> GUID {
    GUID::from_u128(match b {
        Button::Power => 0x7648efa3_dd9c_4e3e_b566_50f929386280,
        Button::Sleep => 0x96996bc0_ad50_47ec_923b_6f41874dd9eb,
        Button::Lid => 0x5ca83367_6e45_459f_a27b_476b1d01c936,
    })
}
/// Os que este computador tem, e o que eles podem fazer: 0 nada, 1 dormir, 2 hibernar, 3 desligar.
pub fn buttons() -> (Vec<Button>, Vec<u32>) {
    let mut c = SYSTEM_POWER_CAPABILITIES::default();
    if !unsafe { GetPwrCapabilities(&mut c) } {
        return (vec![], vec![]);
    }
    let mut v = vec![Button::Power];
    if c.SleepButtonPresent {
        v.push(Button::Sleep);
    }
    if c.LidPresent {
        v.push(Button::Lid);
    }
    let mut does = vec![0];
    if c.SystemS3 || c.AoAc {
        does.push(1);
    }
    if c.SystemS4 && c.HiberFilePresent {
        does.push(2);
    }
    does.push(3);
    (v, does)
}
pub fn press(b: Button, battery: bool) -> Option<u32> {
    let (g, s, mut v) = (scheme()?, button(b), 0);
    let ok = unsafe {
        if battery { PowerReadDCValueIndex(None, Some(&g), Some(&BUTTONS), Some(&s), &mut v) == 0 } else { PowerReadACValueIndex(None, Some(&g), Some(&BUTTONS), Some(&s), &mut v).is_ok() }
    };
    ok.then_some(v)
}
pub fn set_press(b: Button, battery: bool, n: u32) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    let (g, s) = (scheme().ok_or_else(|| Error::from(E_FAIL))?, button(b));
    unsafe {
        if battery {
            WIN32_ERROR(PowerWriteDCValueIndex(None, &g, Some(&BUTTONS), Some(&s), n)).ok()?;
        } else {
            PowerWriteACValueIndex(None, &g, Some(&BUTTONS), Some(&s), n).ok()?;
        }
        PowerSetActiveScheme(None, Some(&g)).ok()
    }
}

// As ajudas do teclado: aderência, filtragem, alternância e mover o ponteiro com os números.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Aid {
    Sticky,
    Filter,
    Toggle,
    Mouse,
}
/// Os quatro formatos começam igual: o tamanho e as marcas. O resto volta como veio.
fn aid(a: Aid) -> (u32, usize) {
    match a {
        Aid::Sticky => (58, 2),
        Aid::Filter => (50, 6),
        Aid::Toggle => (52, 2),
        Aid::Mouse => (54, 7),
    }
}
fn marks(a: Aid) -> Option<[u32; 7]> {
    let (n, words) = aid(a);
    let mut b = [0u32; 7];
    b[0] = words as u32 * 4;
    unsafe { SystemParametersInfoW(SYSTEM_PARAMETERS_INFO_ACTION(n), b[0], Some(b.as_mut_ptr() as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.is_ok().then_some(b)
}
const ON: u32 = 1;
/// Apertar Shift cinco vezes, ou segurar uma tecla, liga a ajuda.
const HOTKEY: u32 = 4;
/// Ligada, e se o atalho dela funciona.
pub fn helps(a: Aid) -> (bool, bool) {
    marks(a).map_or((false, false), |b| (b[1] & ON != 0, b[1] & HOTKEY != 0))
}
pub fn set_help(a: Aid, hotkey: bool, on: bool) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    let mut b = marks(a).ok_or_else(|| Error::from(E_FAIL))?;
    let bit = if hotkey { HOTKEY } else { ON };
    b[1] = if on { b[1] | bit } else { b[1] & !bit };
    unsafe { SystemParametersInfoW(SYSTEM_PARAMETERS_INFO_ACTION(aid(a).0 + 1), b[0], Some(b.as_mut_ptr() as _), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn memoria_em_disco() {
        let l = |s: &[&str]| limit(&s.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!((l(&[r"?:\pagefile.sys"]), l(&[r"C:\pagefile.sys 1024 8192"]), l(&[r"C:\pagefile.sys 1024 9000"]), l(&[r"C:\pagefile.sys 0 0"]), l(&[]), l(&["a 1 4096", "b 1 4096"])), (Some(0), Some(8), None, None, None, None));
        assert_eq!(set_swap(3).unwrap_err().code(), E_INVALIDARG);
        // Só lê.
        let s = swap();
        assert!(s.used <= s.size);
    }
    #[test]
    fn datas_da_pausa() {
        let t = ticks("2027-01-31T23:30:05Z").unwrap();
        assert_eq!((iso(t).as_deref(), iso(t + 7 * DAY).as_deref()), (Some("2027-01-31T23:30:05Z"), Some("2027-02-07T23:30:05Z")));
        assert!(ticks("").is_none() && ticks("2027-13-01T00:00:00Z").is_none() && ticks("ontem").is_none());
        assert_eq!(pause(WEEKS + 1).unwrap_err().code(), E_INVALIDARG);
    }
    #[test]
    fn cores() {
        assert_eq!((flip(0x112233), flip(flip(0xabcdef))), (0x332211, 0xabcdef));
        assert_eq!((hex("#0078d4"), hex(" FFB900 "), hex("12345"), hex("zzzzzz"), hex("çççç")), (Some(0x0078d4), Some(0xffb900), None, None, None));
    }
    #[test]
    fn enderecos() {
        assert_eq!((mask(24), mask(16), mask(0), mask(32), mask(20)), ("255.255.255.0".into(), "255.255.0.0".into(), "0.0.0.0".into(), "255.255.255.255".into(), "255.255.240.0".into()));
        let c = |a, b, d| check(a, b, d);
        assert_eq!(c("192.0.2.15", "255.255.255.0", "192.0.2.1"), Ok(()));
        assert_eq!(c("192.0.2.300", "255.255.255.0", "192.0.2.1"), Err(Wrong::Ip));
        assert_eq!((c("127.0.0.1", "255.0.0.0", "127.0.0.2"), c("224.0.0.5", "255.255.255.0", "224.0.0.1")), (Err(Wrong::Ip), Err(Wrong::Ip)));
        assert_eq!((c("192.0.2.0", "255.255.255.0", "192.0.2.1"), c("192.0.2.255", "255.255.255.0", "192.0.2.1")), (Err(Wrong::Ip), Err(Wrong::Ip)));
        assert_eq!((c("192.0.2.15", "255.0.255.0", "192.0.2.1"), c("192.0.2.15", "0.0.0.0", "192.0.2.1")), (Err(Wrong::Mask), Err(Wrong::Mask)));
        assert_eq!((c("192.0.2.15", "255.255.255.0", "192.0.2.15"), c("192.0.2.15", "255.255.255.0", "198.51.100.1")), (Err(Wrong::Gate), Err(Wrong::Far)));
    }
    #[test]
    fn dns_escrito_a_mao() {
        assert_eq!((servers("192.0.2.1 198.51.100.7"), servers("192.0.2.1"), servers("a.b"), servers("")), (Some("192.0.2.1,198.51.100.7".into()), Some("192.0.2.1".into()), None, None));
        assert_eq!((dns_at(""), dns_at("1.1.1.1 1.0.0.1"), dns_at("9.9.9.9,149.112.112.112"), dns_at("192.0.2.1")), (0, 1, 3, 5));
        assert!(DNS.iter().all(|d| servers(d.1).as_deref() == Some(d.1) && d.2.split(',').all(|p| p.parse::<std::net::Ipv6Addr>().is_ok())));
    }
    #[test]
    fn proxy_e_nome() {
        assert_eq!((server("http://proxy.exemplo:8080/"), server("10.0.0.1:3128"), server("proxy"), server("a b:80"), server("a:0")), (Some("proxy.exemplo:8080".into()), Some("10.0.0.1:3128".into()), None, None, None));
        assert!(server("http=a:1;https=b:2").is_some());
        assert!(good_name("SALA-2") && !good_name("12345") && !good_name("sala dois") && !good_name("-a") && !good_name("") && !good_name("UM-NOME-COMPRIDO") && !good_name("ção"));
    }
    #[test]
    fn pedidos_estranhos_nao_passam() {
        let f = |v: &[&str]| apply(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap_err().code();
        for v in [&["nada"][..], &["dns", "x", "1.1.1.1"], &["dns", "{4D36E972-E325-11CE-BFC1-08002BE10318}", "1.1.1.1&x"], &["ip", "1;x", "auto"], &["ip", "1", "a", "b", "c"], &["nome", "a b"], &["hora", "x"]] {
            assert_eq!(f(v), E_INVALIDARG, "{v:?}");
        }
        assert_eq!(serve(&["hora".into(), "acertar".into()]), E_INVALIDARG.0);
    }
    /// Só lê.
    #[test]
    fn le_o_que_esta_ajustado() {
        assert!(accent().is_some() && colors().is_some());
        assert!((1.0..=15.0).contains(&pointer()));
        proxy();
        look();
        let (b, does) = buttons();
        assert!(b.contains(&Button::Power) && does.first() == Some(&0) && does.last() == Some(&3));
        assert!(press(Button::Power, false).is_some());
        assert!([Aid::Sticky, Aid::Filter, Aid::Toggle, Aid::Mouse].into_iter().all(|a| marks(a).is_some()));
    }
    /// Grava o mesmo valor que já estava: nada muda. Só faz sentido com `--release`.
    #[test]
    #[ignore]
    fn grava_o_mesmo() {
        assert!(REAL, "use --release");
        for a in [Aid::Sticky, Aid::Filter, Aid::Toggle, Aid::Mouse] {
            let was = marks(a).unwrap();
            set_help(a, false, was[1] & ON != 0).unwrap();
            set_help(a, true, was[1] & HOTKEY != 0).unwrap();
            assert_eq!(marks(a).unwrap(), was, "{a:?}");
        }
        let p = proxy();
        set_proxy(&p).unwrap();
        assert_eq!(proxy(), p);
        let v = press(Button::Power, false).unwrap();
        set_press(Button::Power, false, v).unwrap();
        assert_eq!(press(Button::Power, false), Some(v));
        let n = pointer();
        set_pointer(n as u32).unwrap();
        assert_eq!(pointer(), n);
    }
}
