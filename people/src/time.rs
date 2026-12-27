//! Datas como contas: dias desde 1970, e a conta dos aniversários.
use windows::Win32::System::SystemInformation::GetLocalTime;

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
pub fn weekday(d: i64) -> usize {
    (d + 3).rem_euclid(7) as usize
}
pub fn month_len(y: i32, m: u32) -> u32 {
    let (a, b) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    (day(a, b, 1) - day(y, m, 1)) as u32
}
pub fn today() -> i64 {
    let s = unsafe { GetLocalTime() };
    day(s.wYear as i32, s.wMonth as u32, s.wDay as u32)
}

/// Um aniversário; muita gente não conta o ano.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Born {
    pub year: Option<i32>,
    pub month: u32,
    pub day: u32,
}
impl Born {
    pub fn new(year: Option<i32>, month: u32, day: u32) -> Option<Born> {
        // Sem o ano, 29 de fevereiro vale.
        let fits = (1..=12).contains(&month) && day >= 1 && day <= month_len(year.unwrap_or(2000), month) && year.is_none_or(|y| (1..=9999).contains(&y));
        fits.then_some(Born { year, month, day })
    }
    /// O próximo, de hoje em diante. Quem nasceu em 29 de fevereiro comemora no 28 quando não há 29.
    pub fn next(&self, today: i64) -> i64 {
        let y = civil(today).0;
        let at = |y: i32| day(y, self.month, self.day.min(month_len(y, self.month)));
        if at(y) >= today { at(y) } else { at(y + 1) }
    }
    /// Quantos anos faz no próximo.
    pub fn turns(&self, today: i64) -> Option<i32> {
        self.year.map(|y| civil(self.next(today)).0 - y).filter(|n| (1..150).contains(n))
    }
    /// O que se digita: 12/04/1985, 12/4, 1985-04-12. `flip`: o mês vem primeiro.
    pub fn typed(s: &str, flip: bool) -> Option<Born> {
        let v: Vec<&str> = s.trim().split(['/', '-', '.', ' ']).filter(|p| !p.is_empty()).collect();
        if v.iter().any(|p| p.len() > 4 || !p.bytes().all(|b| b.is_ascii_digit())) {
            return None;
        }
        let n = |i: usize| v.get(i).and_then(|p| p.parse::<u32>().ok());
        let (y, m, d) = match v.len() {
            2 => (None, n(1)?, n(0)?),
            3 if v[0].len() == 4 => return Born::new(n(0).map(|y| y as i32), n(1)?, n(2)?),
            3 => {
                let y = n(2)? as i32;
                // Com dois algarismos, é o ano mais recente que já passou.
                let now = civil(today()).0;
                (Some(if v[2].len() > 2 { y } else if y + now / 100 * 100 <= now { y + now / 100 * 100 } else { y + now / 100 * 100 - 100 }), n(1)?, n(0)?)
            }
            _ => return None,
        };
        if flip { Born::new(y, d, m) } else { Born::new(y, m, d) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aniversarios() {
        let b = |y, m, d| Born::new(y, m, d).unwrap();
        let t = day(2026, 12, 27);
        assert_eq!(civil(b(Some(1985), 12, 27).next(t)), (2026, 12, 27));
        assert_eq!(b(Some(1985), 12, 27).turns(t), Some(41));
        assert_eq!(civil(b(None, 12, 26).next(t)), (2027, 12, 26));
        assert_eq!(b(None, 12, 26).turns(t), None);
        assert_eq!(b(Some(1990), 1, 3).turns(t), Some(37));
        // 29 de fevereiro num ano comum, e num bissexto.
        assert_eq!(civil(b(Some(2000), 2, 29).next(t)), (2027, 2, 28));
        assert_eq!(civil(b(Some(2000), 2, 29).next(day(2028, 1, 1))), (2028, 2, 29));
        assert_eq!(civil(b(Some(2000), 2, 29).next(day(2027, 3, 1))), (2028, 2, 29));
        assert!(Born::new(Some(2001), 2, 29).is_none() && Born::new(None, 13, 1).is_none() && Born::new(None, 1, 0).is_none());
    }
    #[test]
    fn digitados() {
        let b = |y, m, d| Born::new(y, m, d);
        for s in ["12/04/1985", "12-4-1985", "1985-04-12", " 12 4 1985 "] {
            assert_eq!(Born::typed(s, false), b(Some(1985), 4, 12), "{s}");
        }
        assert_eq!(Born::typed("4/12/1985", true), b(Some(1985), 4, 12));
        assert_eq!(Born::typed("12/4/85", false), b(Some(1985), 4, 12));
        assert_eq!(Born::typed("29/2", false), b(None, 2, 29));
        for s in ["", "12", "31/02/1990", "a/b", "1/13/1990", "1/1/1/1", "0/0/00", "12345/1/1"] {
            assert_eq!(Born::typed(s, false), None, "{s}");
        }
    }
}
