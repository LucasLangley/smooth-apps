//! Datas como contas: dias e minutos desde 1970, no relógio de parede de algum fuso.
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{ucal_getDefaultTimeZone, ucal_getWindowsTimeZoneID, U_ZERO_ERROR};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::System::Time::*;

pub const DAY: i64 = 1440;

pub fn day(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y as i64 - 1 } else { y as i64 };
    let e = y.div_euclid(400);
    let o = y - e * 400;
    let n = (153 * ((m as i64 + 9) % 12) + 2) / 5 + d as i64 - 1;
    e * 146097 + o * 365 + o / 4 - o / 100 + n - 719468
}
pub fn civil(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let e = z.div_euclid(146097);
    let o = z - e * 146097;
    let y = (o - o / 1460 + o / 36524 - o / 146096) / 365;
    let n = o - (365 * y + y / 4 - y / 100);
    let m = (5 * n + 2) / 153;
    let (d, m) = ((n - (153 * m + 2) / 5 + 1) as u32, if m < 10 { m + 3 } else { m - 9 } as u32);
    ((y + e * 400 + (m <= 2) as i64) as i32, m, d)
}
/// 0 é segunda.
pub fn weekday(d: i64) -> u8 {
    (d + 3).rem_euclid(7) as u8
}
pub fn month_len(y: i32, m: u32) -> u32 {
    let (a, b) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    (day(a, b, 1) - day(y, m, 1)) as u32
}
/// Um dia que exista: 31 de janeiro mais um mês é 28 ou 29 de fevereiro.
pub fn add_months(d: i64, n: i32) -> i64 {
    let (y, m, k) = civil(d);
    let i = y * 12 + m as i32 - 1 + n;
    let (y, m) = (i.div_euclid(12), i.rem_euclid(12) as u32 + 1);
    day(y, m, k.min(month_len(y, m)))
}
fn system(t: i64) -> SYSTEMTIME {
    // O Windows conta de 1601 em diante.
    let t = t.clamp(-190_000_000, 1_000_000_000);
    let (y, m, d) = civil(t.div_euclid(DAY));
    let r = t.rem_euclid(DAY);
    SYSTEMTIME { wYear: y as u16, wMonth: m as u16, wDay: d as u16, wHour: (r / 60) as u16, wMinute: (r % 60) as u16, ..Default::default() }
}
fn minutes(s: &SYSTEMTIME) -> i64 {
    day(s.wYear as i32, s.wMonth as u32, s.wDay as u32) * DAY + s.wHour as i64 * 60 + s.wMinute as i64
}
pub fn now() -> i64 {
    minutes(&unsafe { GetLocalTime() })
}
pub fn utc() -> i64 {
    minutes(&unsafe { GetSystemTime() })
}
/// O fuso deste computador, com o nome que os calendários usam.
pub fn mine() -> String {
    let mut b = [0u16; 128];
    let mut e = U_ZERO_ERROR;
    let n = unsafe { ucal_getDefaultTimeZone(b.as_mut_ptr(), b.len() as i32, &mut e) };
    if e.0 <= 0 { String::from_utf16_lossy(&b[..(n.max(0) as usize).min(b.len())]) } else { String::new() }
}
type Zone = Option<DYNAMIC_TIME_ZONE_INFORMATION>;
fn known(name: &str) -> Zone {
    fn find(name: &str) -> Zone {
        let w: Vec<u16> = name.encode_utf16().collect();
        let mut b = [0u16; 128];
        let mut e = U_ZERO_ERROR;
        let n = unsafe { ucal_getWindowsTimeZoneID(w.as_ptr(), w.len() as i32, b.as_mut_ptr(), b.len() as i32, &mut e) };
        // O Outlook já escreve o nome que o Windows usa.
        let win = if e.0 <= 0 && n > 0 { b[..(n as usize).min(b.len())].to_vec() } else { w };
        (0..1000).map_while(|i| {
            let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
            (unsafe { EnumDynamicTimeZoneInformation(i, &mut z) } == 0).then_some(z)
        })
        .find(|z| z.TimeZoneKeyName.split(|c| *c == 0).next() == Some(&win[..]))
    }
    thread_local!(static ALL: RefCell<HashMap<String, Zone>> = Default::default());
    ALL.with_borrow_mut(|a| *a.entry(name.into()).or_insert_with(|| find(name)))
}
/// Para UTC. Um nome vazio, ou desconhecido, é o fuso deste computador.
pub fn to_utc(t: i64, zone: &str) -> i64 {
    if zone == "UTC" {
        return t;
    }
    let z = known(zone);
    let mut o = SYSTEMTIME::default();
    match unsafe { TzSpecificLocalTimeToSystemTimeEx(z.as_ref().map(|z| z as _), &system(t), &mut o) } {
        Ok(_) => minutes(&o),
        Err(_) => t,
    }
}
pub fn from_utc(t: i64, zone: &str) -> i64 {
    if zone == "UTC" {
        return t;
    }
    let z = known(zone);
    let mut o = SYSTEMTIME::default();
    match unsafe { SystemTimeToTzSpecificLocalTimeEx(z.as_ref().map(|z| z as _), &system(t), &mut o) } {
        Ok(_) => minutes(&o),
        Err(_) => t,
    }
}
pub fn convert(t: i64, from: &str, to: &str) -> i64 {
    if from == to { t } else { from_utc(to_utc(t, from), to) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contas_de_dias() {
        assert_eq!((day(1970, 1, 1), day(2000, 3, 1), weekday(0)), (0, 11017, 3));
        for d in (-200_000..200_000).step_by(37) {
            let (y, m, k) = civil(d);
            assert_eq!(day(y, m, k), d);
        }
        assert_eq!(civil(add_months(day(2027, 1, 31), 1)), (2027, 2, 28));
        assert_eq!(civil(add_months(day(2028, 3, 31), -13)), (2027, 2, 28));
        assert_eq!((month_len(2028, 2), month_len(2100, 2), month_len(2026, 12)), (29, 28, 31));
    }
    #[test]
    fn fusos() {
        let t = |y, m, d, h: i64| day(y, m, d) * DAY + h * 60;
        // Nova York muda com o verão; São Paulo deixou de mudar em 2019.
        assert_eq!(convert(t(2026, 1, 15, 12), "America/New_York", "UTC"), t(2026, 1, 15, 17));
        assert_eq!(convert(t(2026, 7, 15, 12), "America/New_York", "UTC"), t(2026, 7, 15, 16));
        assert_eq!(convert(t(2026, 7, 15, 12), "America/New_York", "America/Sao_Paulo"), t(2026, 7, 15, 13));
        assert_eq!(convert(t(2026, 1, 15, 12), "E. South America Standard Time", "UTC"), t(2026, 1, 15, 15));
        assert_eq!(convert(t(2026, 1, 15, 23), "UTC", "Asia/Tokyo"), t(2026, 1, 16, 8));
        assert!(!mine().is_empty() && convert(now(), "", "") == now() && (to_utc(now(), "") - utc()).abs() <= 1);
    }
}
