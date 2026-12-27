//! Uma data e uma hora escritas por uma pessoa.
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime};

/// Uma data e uma hora escritas por uma pessoa: "27/12/2026 14:30", com ou sem segundos. `month`
/// diz se o mês vem antes do dia, como nos Estados Unidos.
pub fn parse(s: &str, month: bool) -> Option<SYSTEMTIME> {
    let (date, clock) = s.trim().split_once([' ', 'T'])?;
    let n = |s: &str, at: &[char]| s.split(at).map(|p| p.trim().parse::<u16>().ok()).collect::<Option<Vec<u16>>>();
    let d = n(date, &['/', '-', '.'])?;
    let c = n(clock, &[':'])?;
    let [a, b, z] = d[..] else { return None };
    let (y, m, d) = if a > 31 { (a, b, z) } else if month { (z, a, b) } else { (z, b, a) };
    let y = if y < 100 { 2000 + y } else { y };
    let (h, min, sec) = match c[..] {
        [h, m] => (h, m, 0),
        [h, m, s] => (h, m, s),
        _ => return None,
    };
    let last = match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    // Antes de 2000 quase nada na internet abre: é erro de digitação.
    let ok = (2000..=2099).contains(&y) && (1..=last).contains(&d) && h < 24 && min < 60 && sec < 60;
    ok.then_some(SYSTEMTIME { wYear: y, wMonth: m, wDay: d, wHour: h, wMinute: min, wSecond: sec, ..Default::default() })
}
/// Só a hora: "14:30".
pub fn clock(s: &str) -> Option<SYSTEMTIME> {
    parse(&format!("2026-01-01 {}", s.trim()), false)
}
/// Sem dúvida de dia e mês, para levar à cópia aberta como administrador.
pub fn plain(t: &SYSTEMTIME) -> String {
    format!("{}-{:02}-{:02}T{:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}
pub fn now() -> SYSTEMTIME {
    unsafe { GetLocalTime() }
}
fn ticks(t: &SYSTEMTIME) -> u64 {
    let mut f = FILETIME::default();
    let _ = unsafe { SystemTimeToFileTime(t, &mut f) };
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}
/// Se uma já passou quando a outra chega. As duas no horário daqui.
pub fn before(a: &SYSTEMTIME, b: &SYSTEMTIME) -> bool {
    ticks(a) < ticks(b)
}
/// A mesma hora, no dia seguinte.
pub fn tomorrow(t: &SYSTEMTIME) -> SYSTEMTIME {
    let n = ticks(t) + 864_000_000_000;
    let mut s = SYSTEMTIME::default();
    let _ = unsafe { FileTimeToSystemTime(&FILETIME { dwLowDateTime: n as u32, dwHighDateTime: (n >> 32) as u32 }, &mut s) };
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn le_o_que_a_pessoa_escreve() {
        let p = |s: &str, m| parse(s, m).map(|t| plain(&t));
        assert_eq!(p("27/12/2026 14:30", false).as_deref(), Some("2026-12-27T14:30:00"));
        assert_eq!(p(" 12-27-26 7:05:09 ", true).as_deref(), Some("2026-12-27T07:05:09"));
        assert_eq!(p("2026-12-27T14:30:00", true).as_deref(), Some("2026-12-27T14:30:00"));
        assert!(p("29/02/2028 0:00", false).is_some());
        for s in ["", "27/12/2026", "14:30", "31/04/2026 10:00", "29/02/2026 10:00", "12/27/2026 10:00", "0/1/2026 1:00", "1/1/2026 24:00", "1/1/2026 10:60", "1/1/1999 10:00", "a/b/c 1:00", "1/1/2026 10", "1/1/2026 10:00 x"] {
            assert!(p(s, false).is_none(), "{s}");
        }
        assert!(clock("7:05").is_some_and(|t| (t.wHour, t.wMinute) == (7, 5)) && clock("7h").is_none());
        let t = |s| parse(s, false).unwrap();
        assert_eq!(plain(&tomorrow(&t("31/12/2026 10:01"))), "2027-01-01T10:01:00");
        assert!(before(&t("1/2/2026 10:00"), &t("1/2/2026 10:01")) && !before(&t("1/2/2027 0:00"), &t("31/12/2026 10:01")));
    }
}
