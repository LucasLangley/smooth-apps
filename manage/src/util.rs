//! Miudezas para falar com o Windows.
use windows::core::*;
use windows::Win32::System::Registry::*;

pub fn text(p: *const u16) -> String {
    if p.is_null() { String::new() } else { unsafe { PCWSTR(p).to_string().unwrap_or_default() } }
}
pub fn cut(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}
pub fn reg(root: HKEY, key: &str, name: &str) -> Option<String> {
    let mut n = 0u32;
    unsafe {
        let (k, v) = (HSTRING::from(key), HSTRING::from(name));
        let kind = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
        RegGetValueW(root, &k, &v, kind, None, None, Some(&mut n)).ok().ok()?;
        let mut b = vec![0u16; n as usize / 2 + 1];
        RegGetValueW(root, &k, &v, kind, None, Some(b.as_mut_ptr() as _), Some(&mut n)).ok().ok()?;
        Some(cut(&b)).filter(|s| !s.is_empty())
    }
}
pub fn reg_num(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    unsafe { RegGetValueW(root, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)).is_ok().then_some(v) }
}
/// Do formato das datas do COM, dias desde 30/12/1899, para o dos arquivos: décimos de
/// microssegundo desde 1601. Com `local`, a hora que veio já é a daqui.
pub fn from_days(d: f64, local: bool) -> u64 {
    // Antes disso o Windows quer dizer "nunca".
    if d < 36_600.0 {
        return 0;
    }
    let s = ((d + 109_205.0) * 86_400.0).round() as i64;
    (s - if local { offset() } else { 0 }).max(0) as u64 * 10_000_000
}
/// Quantos segundos a hora daqui está adiante da de Greenwich.
fn offset() -> i64 {
    use windows::Win32::System::Time::*;
    let mut z = TIME_ZONE_INFORMATION::default();
    let more = match unsafe { GetTimeZoneInformation(&mut z) } {
        2 => z.DaylightBias,
        _ => z.StandardBias,
    };
    -(z.Bias + more) as i64 * 60
}
pub fn join(f: windows::Win32::Foundation::FILETIME) -> u64 {
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}
/// O nome do arquivo de um caminho.
pub fn leaf(p: &str) -> &str {
    p.rsplit(['\\', '/']).next().unwrap_or(p)
}
/// O programa de um processo.
pub fn program(pid: u32) -> Option<String> {
    use windows::Win32::System::Threading::*;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = windows::Win32::Foundation::CloseHandle(h);
        r.ok().map(|_| String::from_utf16_lossy(&b[..n as usize]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn datas_do_windows() {
        assert_eq!(from_days(44_197.0, false), 132_539_328_000_000_000);
        assert_eq!(from_days(0.0, true), 0);
        assert_eq!((leaf(r"C:\a\b.exe"), leaf("b.exe")), ("b.exe", "b.exe"));
    }
}
