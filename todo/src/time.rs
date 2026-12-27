//! Datas como contas: dias e minutos desde 1970, no relógio de parede daqui.
use smooth_base::{lang, tr};
use windows::Win32::System::SystemInformation::GetLocalTime;

pub const DAY: i64 = 1440;
pub const MONTHS: [&str; 12] = ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"];
pub const DAYS: [&str; 7] = ["segunda-feira", "terça-feira", "quarta-feira", "quinta-feira", "sexta-feira", "sábado", "domingo"];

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
pub fn weekday(d: i64) -> i64 {
    (d + 3).rem_euclid(7)
}
pub fn month_len(y: i32, m: u32) -> u32 {
    let (a, b) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    (day(a, b, 1) - day(y, m, 1)) as u32
}
/// O dia `k` de `n` meses depois do mês de `d`, ou o último que existir.
pub fn month_day(d: i64, n: i32, k: u32) -> i64 {
    let (y, m, _) = civil(d);
    let i = y * 12 + m as i32 - 1 + n;
    let (y, m) = (i.div_euclid(12), i.rem_euclid(12) as u32 + 1);
    day(y, m, k.min(month_len(y, m)))
}
pub fn now() -> i64 {
    let s = unsafe { GetLocalTime() };
    day(s.wYear as i32, s.wMonth as u32, s.wDay as u32) * DAY + s.wHour as i64 * 60 + s.wMinute as i64
}
pub fn clock(t: i64) -> String {
    let r = t.rem_euclid(DAY);
    format!("{:02}:{:02}", r / 60, r % 60)
}
pub fn month(m: u32) -> &'static str {
    lang::t(MONTHS[(m.clamp(1, 12) - 1) as usize])
}
/// "domingo, 27 de dezembro", e o ano se não for o de hoje.
pub fn long(d: i64, today: i64) -> String {
    let (y, m, k) = civil(d);
    let w = lang::t(DAYS[weekday(d) as usize]);
    match (lang::english(), y == civil(today).0) {
        (true, true) => format!("{w}, {} {k}", month(m)),
        (true, false) => format!("{w}, {} {k}, {y}", month(m)),
        (_, true) => format!("{w}, {k} de {}", month(m)),
        _ => format!("{w}, {k} de {} de {y}", month(m)),
    }
}
/// O jeito curto: hoje, amanhã, sexta-feira, 5 de março.
pub fn short(d: i64, today: i64) -> String {
    let (y, m, k) = civil(d);
    match d - today {
        0 => tr!("Hoje").into(),
        1 => tr!("Amanhã").into(),
        -1 => tr!("Ontem").into(),
        2..=6 => {
            let s = lang::t(DAYS[weekday(d) as usize]);
            s.chars().take(1).flat_map(char::to_uppercase).chain(s.chars().skip(1)).collect()
        }
        _ => {
            let mon: String = month(m).chars().take(3).collect();
            match (lang::english(), y == civil(today).0) {
                (true, true) => format!("{mon} {k}"),
                (true, false) => format!("{mon} {k}, {y}"),
                (_, true) => format!("{k} {mon}"),
                _ => format!("{k} {mon} {y}"),
            }
        }
    }
}
/// 14:30, 14h30, 1430, 14, 2pm.
pub fn read_time(s: &str) -> Option<i64> {
    let l = s.trim().to_lowercase();
    let n: Vec<&str> = l.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).collect();
    let (h, m): (i64, i64) = match n[..] {
        [a] if a.len() > 4 => return None,
        [a] if a.len() > 2 => (a[..a.len() - 2].parse().ok()?, a[a.len() - 2..].parse().ok()?),
        [a] => (a.parse().ok()?, 0),
        [a, b] if a.len() < 3 && b.len() < 3 => (a.parse().ok()?, b.parse().ok()?),
        _ => return None,
    };
    let h = if l.ends_with("pm") && h < 12 { h + 12 } else if l.ends_with("am") && h == 12 { 0 } else { h };
    (h < 24 && m < 60).then_some(h * 60 + m)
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
        assert_eq!(civil(month_day(day(2027, 1, 31), 1, 31)), (2027, 2, 28));
        assert_eq!(civil(month_day(day(2027, 2, 28), 1, 31)), (2027, 3, 31));
    }
    #[test]
    fn datas_escritas() {
        let t = day(2026, 12, 27);
        assert_eq!([0, 1, -1, 2, 7, -40, 100].map(|n| short(t + n, t)), ["Hoje", "Amanhã", "Ontem", "Terça-feira", "3 jan 2027", "17 nov", "6 abr 2027"]);
        assert_eq!(long(t, t), "domingo, 27 de dezembro");
        for (s, h) in [("14:30", Some(870)), ("14h30", Some(870)), ("930", Some(570)), ("9", Some(540)), ("2pm", Some(840)), ("12am", Some(0)), ("25", None), ("", None), ("12:60", None), ("ab", None)] {
            assert_eq!(read_time(s), h, "{s}");
        }
    }
}
