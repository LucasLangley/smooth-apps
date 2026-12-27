//! As contas do relógio: quando um alarme toca, quanto falta, e que horas são em cada cidade.
use smooth_base::tr;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::System::Time::*;

pub fn unix() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}
pub fn local() -> SYSTEMTIME {
    unsafe { GetLocalTime() }
}
/// Minutos contados desde 1601 pelo relógio da parede. O dia 0 foi uma segunda-feira.
pub fn minute(t: &SYSTEMTIME) -> u64 {
    let mut f = FILETIME::default();
    let _ = unsafe { SystemTimeToFileTime(t, &mut f) };
    ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) / 600_000_000
}
/// 0 é domingo.
pub fn weekday(minute: u64) -> u32 {
    ((minute / 1440 + 1) % 7) as u32
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alarm {
    pub h: u32,
    pub m: u32,
    /// Um bit por dia, domingo primeiro. Nenhum: toca uma vez só.
    pub days: u8,
    pub on: bool,
    pub name: String,
}
impl Alarm {
    /// O próximo minuto em que toca, a partir de `now` (sem contar o próprio).
    pub fn next(&self, now: u64) -> Option<u64> {
        let day = now / 1440;
        (day..=day + 7).map(|d| d * 1440 + (self.h * 60 + self.m) as u64).find(|t| *t > now && (self.days == 0 || self.days >> weekday(*t) & 1 == 1))
    }
    pub fn when(&self) -> String {
        const D: [&str; 7] = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"];
        match self.days & 127 {
            0 => tr!("Uma vez").into(),
            127 => tr!("Todos os dias").into(),
            0b0111110 => tr!("De segunda a sexta").into(),
            0b1000001 => tr!("Sábado e domingo").into(),
            d => {
                let v: Vec<&str> = (0..7).filter(|i| d >> i & 1 == 1).map(|i| smooth_base::lang::t(D[i])).collect();
                v.join(", ")
            }
        }
    }
}
/// "em 7 h 20 min".
pub fn away(min: u64) -> String {
    let (d, h, m) = (min / 1440, min / 60 % 24, min % 60);
    let mut v = vec![];
    if d > 0 {
        v.push(if d == 1 { tr!("1 dia").to_string() } else { tr!("{} dias", d) });
    }
    if h > 0 {
        v.push(format!("{h} h"));
    }
    if m > 0 && d == 0 {
        v.push(format!("{m} min"));
    }
    if v.is_empty() { tr!("menos de 1 min").into() } else { v.join(" ") }
}
fn clean(s: &str) -> String {
    s.replace(['|', ';', '\n', '\r'], " ")
}
pub fn write_alarms(v: &[Alarm]) -> String {
    v.iter().map(|a| format!("{}|{}|{}|{}|{}", a.h, a.m, a.days, a.on as u8, clean(&a.name))).collect::<Vec<_>>().join(";")
}
pub fn read_alarms(s: &str) -> Vec<Alarm> {
    s.split(';')
        .filter_map(|l| {
            let p: Vec<&str> = l.splitn(5, '|').collect();
            let n = |i: usize| p.get(i)?.parse::<u32>().ok();
            Some(Alarm { h: n(0).filter(|h| *h < 24)?, m: n(1).filter(|m| *m < 60)?, days: n(2)? as u8 & 127, on: n(3)? == 1, name: p.get(4)?.to_string() })
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timer {
    pub total: f64,
    /// Quanto faltava quando parou.
    pub left: f64,
    /// Quando termina, se está correndo. Em segundos do relógio do mundo, para valer depois de reabrir.
    pub end: Option<f64>,
}
impl Timer {
    pub fn left(&self, now: f64) -> f64 {
        self.end.map_or(self.left, |e| (e - now).max(0.0))
    }
}
pub fn write_timers(v: &[Timer]) -> String {
    v.iter().map(|t| format!("{}|{}|{}", t.total, t.left, t.end.unwrap_or(0.0))).collect::<Vec<_>>().join(";")
}
pub fn read_timers(s: &str) -> Vec<Timer> {
    s.split(';')
        .filter_map(|l| {
            let v: Vec<f64> = l.split('|').filter_map(|n| n.parse().ok()).collect();
            let [total, left, end] = v[..] else { return None };
            (total > 0.0 && left.is_finite()).then_some(Timer { total, left: left.clamp(0.0, total.max(left)), end: (end > 0.0).then_some(end) })
        })
        .collect()
}
/// "1:05:09" ou "05:09". Arredonda para cima, para só mostrar zero quando acabou.
pub fn span(s: f64) -> String {
    let s = (s - 0.001).ceil().max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}
/// O cronômetro, com centésimos.
pub fn watch(s: f64) -> (String, String) {
    let c = (s * 100.0) as u64;
    let (h, m, q) = (c / 360_000, c / 6000 % 60, c / 100 % 60);
    (if h > 0 { format!("{h}:{m:02}:{q:02}") } else { format!("{m:02}:{q:02}") }, format!("{:02}", c % 100))
}

/// Nome e o fuso como o Windows o chama.
pub const CITIES: [(&str, &str); 49] = [
    ("Amsterdã", "W. Europe Standard Time"),
    ("Atenas", "GTB Standard Time"),
    ("Auckland", "New Zealand Standard Time"),
    ("Bangkok", "SE Asia Standard Time"),
    ("Berlim", "W. Europe Standard Time"),
    ("Bogotá", "SA Pacific Standard Time"),
    ("Brasília", "E. South America Standard Time"),
    ("Buenos Aires", "Argentina Standard Time"),
    ("Cairo", "Egypt Standard Time"),
    ("Chicago", "Central Standard Time"),
    ("Cidade do México", "Central Standard Time (Mexico)"),
    ("Cuiabá", "Central Brazilian Standard Time"),
    ("Denver", "Mountain Standard Time"),
    ("Dubai", "Arabian Standard Time"),
    ("Fernando de Noronha", "UTC-02"),
    ("Fortaleza", "SA Eastern Standard Time"),
    ("Hong Kong", "China Standard Time"),
    ("Honolulu", "Hawaiian Standard Time"),
    ("Istambul", "Turkey Standard Time"),
    ("Joanesburgo", "South Africa Standard Time"),
    ("Lima", "SA Pacific Standard Time"),
    ("Lisboa", "GMT Standard Time"),
    ("Londres", "GMT Standard Time"),
    ("Los Angeles", "Pacific Standard Time"),
    ("Luanda", "W. Central Africa Standard Time"),
    ("Madri", "Romance Standard Time"),
    ("Manaus", "SA Western Standard Time"),
    ("Maputo", "South Africa Standard Time"),
    ("Miami", "Eastern Standard Time"),
    ("Montevidéu", "Montevideo Standard Time"),
    ("Moscou", "Russian Standard Time"),
    ("Mumbai", "India Standard Time"),
    ("Nova York", "Eastern Standard Time"),
    ("Paris", "Romance Standard Time"),
    ("Pequim", "China Standard Time"),
    ("Rio Branco", "SA Pacific Standard Time"),
    ("Rio de Janeiro", "E. South America Standard Time"),
    ("Roma", "W. Europe Standard Time"),
    ("Salvador", "Bahia Standard Time"),
    ("Santiago", "Pacific SA Standard Time"),
    ("San Francisco", "Pacific Standard Time"),
    ("São Paulo", "E. South America Standard Time"),
    ("Seul", "Korea Standard Time"),
    ("Singapura", "Singapore Standard Time"),
    ("Sydney", "AUS Eastern Standard Time"),
    ("Tel Aviv", "Israel Standard Time"),
    ("Tóquio", "Tokyo Standard Time"),
    ("Toronto", "Eastern Standard Time"),
    ("Zurique", "W. Europe Standard Time"),
];
/// Os fusos que o Windows conhece, na ordem de `CITIES`.
pub struct Zones(Vec<Option<DYNAMIC_TIME_ZONE_INFORMATION>>);
impl Zones {
    pub fn new() -> Zones {
        let mut all = vec![];
        let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
        while unsafe { EnumDynamicTimeZoneInformation(all.len() as u32, &mut z) } == 0 {
            let n = z.TimeZoneKeyName.iter().position(|c| *c == 0).unwrap_or(128);
            all.push((String::from_utf16_lossy(&z.TimeZoneKeyName[..n]), z));
        }
        Zones(CITIES.iter().map(|c| all.iter().find(|a| a.0 == c.1).map(|a| a.1)).collect())
    }
    /// A hora de lá e quantos minutos está à frente daqui.
    pub fn at(&self, city: usize) -> Option<(SYSTEMTIME, i64)> {
        let mut t = SYSTEMTIME::default();
        let utc = unsafe { GetSystemTime() };
        unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(self.0.get(city)?.as_ref()?), &utc, &mut t).ok()? };
        let mut here = SYSTEMTIME::default();
        unsafe { SystemTimeToTzSpecificLocalTimeEx(None, &utc, &mut here).ok()? };
        Some((t, minute(&t) as i64 - minute(&here) as i64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(d: u64, h: u64, m: u64) -> u64 {
        d * 1440 + h * 60 + m
    }
    #[test]
    fn proximo_alarme() {
        // Dia 6 desde 1601 é domingo.
        assert_eq!(weekday(at(6, 0, 0)), 0);
        let mut a = Alarm { h: 7, m: 30, days: 0, on: true, name: String::new() };
        assert_eq!(a.next(at(6, 7, 29)), Some(at(6, 7, 30)));
        assert_eq!(a.next(at(6, 7, 30)), Some(at(7, 7, 30)));
        a.days = 0b0111110;
        assert_eq!(a.next(at(6, 7, 0)), Some(at(7, 7, 30)));
        assert_eq!(a.next(at(11, 8, 0)), Some(at(14, 7, 30)));
        a.days = 1;
        assert_eq!(a.next(at(6, 7, 30)), Some(at(13, 7, 30)));
        assert_eq!(a.when(), "dom");
    }
    #[test]
    fn guarda_e_le() {
        let v = vec![Alarm { h: 7, m: 5, days: 3, on: false, name: "Pão | café; já".into() }, Alarm { h: 23, m: 59, days: 0, on: true, name: String::new() }];
        let r = read_alarms(&write_alarms(&v));
        assert_eq!((r[0].name.as_str(), r.len(), &r[1]), ("Pão   café  já", 2, &v[1]));
        assert!(read_alarms("25|0|0|1|x;lixo").is_empty());
        let t = vec![Timer { total: 60.0, left: 12.5, end: None }, Timer { total: 90.0, left: 90.0, end: Some(1e9) }];
        assert_eq!(read_timers(&write_timers(&t)), t);
    }
    #[test]
    fn textos() {
        assert_eq!((span(0.0), span(0.4), span(59.2), span(3661.0)), ("00:00".into(), "00:01".into(), "01:00".into(), "1:01:01".into()));
        assert_eq!(watch(3725.678), ("1:02:05".into(), "67".into()));
        assert_eq!((away(0), away(61), away(1441 + 60)), ("menos de 1 min".into(), "1 h 1 min".into(), "1 dia 1 h".into()));
    }
    #[test]
    fn todas_as_cidades_existem() {
        let z = Zones::new();
        for (i, c) in CITIES.iter().enumerate() {
            assert!(z.at(i).is_some(), "{c:?}");
        }
        let i = |n: &str| CITIES.iter().position(|c| c.0 == n).unwrap();
        assert_eq!(z.at(i("Tóquio")).unwrap().1 - z.at(i("Mumbai")).unwrap().1, 210);
    }
}
