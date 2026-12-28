//! Horas e datas daqui, e quando cada rotina roda de novo.
use crate::store::Routine;
use smooth_base::tr;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::*;

const UNIX: i64 = 11_644_473_600;
pub const DAY: i64 = 86_400;

/// A hora daqui de um instante em segundos desde 1970.
pub fn local(at: i64) -> SYSTEMTIME {
    let t = (at.max(0) + UNIX) as u64 * 10_000_000;
    let f = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&f, &mut u);
        let _ = SystemTimeToTzSpecificLocalTime(None, &u, &mut l);
    }
    l
}
/// Segundos desde 1970 de uma hora de Londres.
pub fn unix(u: &SYSTEMTIME) -> i64 {
    let mut f = FILETIME::default();
    let _ = unsafe { SystemTimeToFileTime(u, &mut f) };
    ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as i64 / 10_000_000 - UNIX
}
fn from_local(l: &SYSTEMTIME) -> i64 {
    let mut u = SYSTEMTIME::default();
    let _ = unsafe { TzSpecificLocalTimeToSystemTime(None, l, &mut u) };
    unix(&u)
}
/// "2026-12-19T12:05:01.123Z"
pub fn iso(s: &str) -> i64 {
    let n = |a: usize, b: usize| s.get(a..b).and_then(|x| x.parse::<u16>().ok()).unwrap_or(0);
    unix(&SYSTEMTIME { wYear: n(0, 4), wMonth: n(5, 7), wDay: n(8, 10), wHour: n(11, 13), wMinute: n(14, 16), wSecond: n(17, 19), ..Default::default() }).max(0)
}
/// A próxima vez depois da última; `None` quando não há dia nenhum marcado.
pub fn next(r: &Routine) -> Option<i64> {
    let day = |at: i64| r.days >> local(at).wDayOfWeek & 1 == 1;
    if r.every > 0 {
        let step = r.every as i64 * 60;
        return (1..=8 * DAY / step + 1).map(|n| r.last + n * step).find(|t| day(*t));
    }
    // Ao meio-dia, para a mudança de horário não trocar o dia.
    let noon = from_local(&SYSTEMTIME { wHour: 12, wMinute: 0, wSecond: 0, ..local(r.last) });
    (0..=7).flat_map(|d| r.at.iter().map(move |at| from_local(&SYSTEMTIME { wHour: at / 60, wMinute: at % 60, wSecond: 0, ..local(noon + d * DAY) }))).find(|t| *t > r.last && day(*t))
}
/// "9:00, 18:30" em minutos, na ordem; `None` se alguma não é uma hora.
pub fn hours(s: &str) -> Option<Vec<u16>> {
    let mut v = s.split([',', ';', ' ']).filter(|x| !x.is_empty()).map(|x| smooth_base::moment::clock(x).map(|t| t.wHour * 60 + t.wMinute)).collect::<Option<Vec<u16>>>()?;
    v.sort();
    v.dedup();
    (!v.is_empty()).then_some(v)
}
pub fn listed(v: &[u16]) -> String {
    v.iter().map(|t| format!("{:02}:{:02}", t / 60, t % 60)).collect::<Vec<_>>().join(", ")
}
pub fn clock(at: i64) -> String {
    let t = local(at);
    format!("{:02}:{:02}", t.wHour, t.wMinute)
}
pub fn day(at: i64) -> i64 {
    let t = local(at);
    t.wYear as i64 * 400 + t.wMonth as i64 * 32 + t.wDay as i64
}
pub fn date(at: i64, now: i64) -> String {
    for (s, d) in [(tr!("Hoje"), 0), (tr!("Ontem"), -DAY), (tr!("Amanhã"), DAY)] {
        if day(at) == day(now + d) {
            return s.into();
        }
    }
    let t = local(at);
    if smooth_base::lang::english() { format!("{}/{}/{}", t.wMonth, t.wDay, t.wYear) } else { format!("{:02}/{:02}/{}", t.wDay, t.wMonth, t.wYear) }
}
pub fn time(secs: u32) -> String {
    if secs < 60 { format!("{secs} s") } else { format!("{} min {:02} s", secs / 60, secs % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_proxima_vez() {
        // Uma quarta-feira, às 10h daqui.
        let wed = from_local(&SYSTEMTIME { wYear: 2026, wMonth: 12, wDay: 16, wHour: 10, ..Default::default() });
        assert_eq!((local(wed).wDayOfWeek, local(wed).wHour), (3, 10));
        let r = |days, at, every| Routine { days, at: vec![at], every, last: wed, ..Routine::default() };
        let go = |x: Routine| next(&x).map(|t| (local(t).wDay, local(t).wHour, local(t).wMinute));
        assert_eq!(go(r(127, 11 * 60 + 5, 0)), Some((16, 11, 5)), "ainda hoje");
        assert_eq!(go(r(127, 9 * 60, 0)), Some((17, 9, 0)), "já passou: amanhã");
        assert_eq!(go(r(0b10, 9 * 60, 0)), Some((21, 9, 0)), "só às segundas");
        assert_eq!(go(r(0b1000, 9 * 60, 0)), Some((23, 9, 0)), "só às quartas, e a de hoje já foi");
        assert_eq!(go(r(127, 0, 90)), Some((16, 11, 30)));
        assert_eq!(go(r(0b1, 0, 60)), Some((20, 0, 0)), "de hora em hora, só no domingo");
        assert_eq!(go(r(0, 9 * 60, 0)), None);
        assert_eq!(go(Routine { days: 127, at: vec![540, 780, 1260], last: wed, ..Routine::default() }), Some((16, 13, 0)), "a segunda hora do dia");
        assert_eq!(hours("21:00; 9:00,13:00 9:00").map(|v| listed(&v)).as_deref(), Some("09:00, 13:00, 21:00"));
        assert!(hours("9:00, meio-dia").is_none() && hours(" ").is_none());
        assert_eq!(iso("1970-01-02T00:00:05.250Z"), DAY + 5);
        assert_eq!(iso("nada"), 0);
    }
}
