//! O formato que todos os calendários trocam (iCalendar, RFC 5545): ler, escrever e repetir.
use crate::time::{self, civil, convert, day, month_len, weekday, DAY};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub uid: String,
    pub title: String,
    pub place: String,
    pub note: String,
    /// Minutos no relógio de parede de `zone`.
    pub start: i64,
    pub len: i64,
    /// O dia inteiro: não muda com o fuso.
    pub all: bool,
    pub zone: String,
    /// A repetição como veio escrita; vazia se acontece uma vez.
    pub rule: String,
    /// Vezes que não acontecem, ou que têm um evento próprio.
    pub except: Vec<i64>,
    /// Substitui a vez que começaria aqui.
    pub over: Option<i64>,
    /// Quantos minutos antes avisar; negativo é depois do começo (às 9h de um dia inteiro).
    pub alert: Option<i64>,
    pub color: Option<u8>,
}

fn unescape(s: &str) -> String {
    let (mut o, mut c) = (String::with_capacity(s.len()), s.chars());
    while let Some(x) = c.next() {
        match x {
            '\\' => match c.next() {
                Some('n' | 'N') => o.push('\n'),
                Some(y) => o.push(y),
                None => {}
            },
            x => o.push(x),
        }
    }
    o
}
fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' | ';' | ',' => o.extend(['\\', c]),
            '\n' => o.push_str("\\n"),
            c if c.is_control() && c != '\t' => {}
            c => o.push(c),
        }
    }
    o
}
struct Line<'a> {
    name: String,
    params: Vec<(String, &'a str)>,
    value: &'a str,
}
impl Line<'_> {
    fn param(&self, n: &str) -> &str {
        self.params.iter().find(|p| p.0 == n).map_or("", |p| p.1)
    }
}
fn line(s: &str) -> Option<Line<'_>> {
    // Dois-pontos e ponto e vírgula dentro de aspas não separam.
    let (mut quoted, mut cuts, mut end) = (false, vec![], None);
    for (i, c) in s.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => cuts.push(i),
            ':' if !quoted => {
                end = Some(i);
                break;
            }
            _ => {}
        }
    }
    let end = end?;
    cuts.push(end);
    let params = cuts.windows(2).filter_map(|w| s[w[0] + 1..w[1]].split_once('=')).map(|(n, v)| (n.to_ascii_uppercase(), v.trim_matches('"'))).collect();
    Some(Line { name: s[..cuts[0]].to_ascii_uppercase(), params, value: &s[end + 1..] })
}
/// Uma data escrita: os minutos, se é só o dia, e o fuso.
fn stamp(v: &str, tz: &str) -> Option<(i64, bool, String)> {
    let v = v.trim();
    let n = |a: usize, b: usize| v.get(a..b).filter(|s| s.bytes().all(|c| c.is_ascii_digit())).and_then(|s| s.parse::<i64>().ok());
    let (y, m, d) = (n(0, 4)?, n(4, 6)?, n(6, 8)?);
    if !(1601..=9000).contains(&y) || !(1..=12).contains(&m) || d < 1 || d > month_len(y as i32, m as u32) as i64 {
        return None;
    }
    let t = day(y as i32, m as u32, d as u32) * DAY;
    if v.len() == 8 {
        return Some((t, true, String::new()));
    }
    let (h, i) = (n(9, 11)?, n(11, 13)?);
    (h < 24 && i < 60 && v.as_bytes()[8] == b'T').then(|| (t + h * 60 + i, false, if v.ends_with('Z') { "UTC".into() } else { tz.trim_start_matches('/').into() }))
}
/// P1W, P2D, PT1H30M, -PT15M.
fn span(v: &str) -> Option<i64> {
    let v = v.trim();
    let (sign, v) = v.strip_prefix('-').map_or((1, v.trim_start_matches('+')), |v| (-1, v));
    let (mut t, mut n, mut any) = (0i64, 0i64, false);
    for c in v.strip_prefix('P')?.chars() {
        match c {
            '0'..='9' => n = (n * 10 + c as i64 - 48).min(100_000_000),
            'T' => {}
            c => {
                t += n * match c {
                    'W' => 7 * DAY,
                    'D' => DAY,
                    'H' => 60,
                    'M' => 1,
                    'S' => 0,
                    _ => return None,
                };
                (n, any) = (0, true);
            }
        }
    }
    any.then_some(sign * t)
}
/// O nome do calendário, se diz, e o que há nele.
pub fn read(text: &str) -> (String, Vec<Event>) {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    let (mut name, mut all, mut now) = (String::new(), vec![], None::<(Event, Option<i64>, bool)>);
    let (mut inside, mut end) = (vec![], None::<(i64, bool, String)>);
    for l in text.split('\n').filter_map(line) {
        let v = l.value;
        match l.name.as_str() {
            "BEGIN" => {
                inside.push(v.trim().to_ascii_uppercase());
                if inside.last().is_some_and(|s| s == "VEVENT") {
                    (now, end) = (Some(Default::default()), None);
                }
                continue;
            }
            "END" => {
                if inside.pop().as_deref() == Some("VEVENT") {
                    if let Some((mut e, len, true)) = now.take() {
                        e.len = match (end.take(), len) {
                            (Some(x), _) if e.all => (x.0.div_euclid(DAY) - e.start.div_euclid(DAY)).max(1) * DAY,
                            (Some(x), _) if x.2 == e.zone => x.0 - e.start,
                            (Some(x), _) => time::to_utc(x.0, &x.2) - time::to_utc(e.start, &e.zone),
                            (None, Some(n)) => n,
                            (None, None) if e.all => DAY,
                            _ => 0,
                        }
                        .clamp(0, 4000 * DAY);
                        all.push(e);
                    }
                }
                continue;
            }
            _ => {}
        }
        match inside.last().map(|s| s.as_str()) {
            Some("VCALENDAR") if l.name == "X-WR-CALNAME" => name = unescape(v).trim().into(),
            Some("VALARM") if l.name == "TRIGGER" => {
                if let (Some((e, ..)), Some(t)) = (&mut now, span(v).filter(|_| l.param("RELATED") != "END")) {
                    e.alert = Some(e.alert.map_or(-t, |a| a.min(-t)));
                }
            }
            Some("VEVENT") => {
                let Some((e, len, ok)) = &mut now else { continue };
                match l.name.as_str() {
                    "UID" => e.uid = v.trim().into(),
                    "SUMMARY" => e.title = unescape(v).trim().into(),
                    "LOCATION" => e.place = unescape(v).trim().into(),
                    "DESCRIPTION" => e.note = unescape(v).trim().into(),
                    "DTSTART" => {
                        if let Some((t, all, zone)) = stamp(v, l.param("TZID")) {
                            (e.start, e.all, e.zone, *ok) = (t, all, zone, true);
                        }
                    }
                    "DTEND" => end = stamp(v, l.param("TZID")),
                    "DURATION" => *len = span(v),
                    "RRULE" => e.rule = v.trim().to_ascii_uppercase(),
                    // Guardadas no fuso em que vieram; acertadas depois que se sabe o do evento.
                    "EXDATE" => e.except.extend(v.split(',').filter_map(|v| stamp(v, l.param("TZID"))).map(|(t, day, z)| if day || z.is_empty() { t } else { time::to_utc(t, &z) | 1 << 40 })),
                    "RECURRENCE-ID" => e.over = stamp(v, l.param("TZID")).map(|(t, day, z)| if day || z.is_empty() { t } else { time::to_utc(t, &z) | 1 << 40 }),
                    "STATUS" if v.trim().eq_ignore_ascii_case("CANCELLED") => e.color = Some(255),
                    "X-SMOOTH-COLOR" => e.color = v.trim().parse().ok().filter(|c| *c < 16),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    let fix = |t: i64, zone: &str| if t & 1 << 40 != 0 && t > 0 { time::from_utc(t & !(1 << 40), zone) } else { t };
    for e in &mut all {
        let z = e.zone.clone();
        e.except.iter_mut().for_each(|t| *t = fix(*t, &z));
        e.over = e.over.map(|t| fix(t, &z));
    }
    settle(&mut all);
    all.retain(|e| e.color != Some(255));
    (name, all)
}
/// A vez que tem um evento próprio, ou foi cancelada, sai da repetição de que ela faz parte.
pub fn settle(all: &mut [Event]) {
    let own: Vec<(String, i64, String)> = all.iter().filter_map(|e| Some((e.uid.clone(), e.over?, e.zone.clone()))).collect();
    for (uid, t, zone) in own {
        for e in all.iter_mut().filter(|e| e.over.is_none() && e.uid == uid) {
            let t = if e.all { t.div_euclid(DAY) * DAY } else { convert(t, &zone, &e.zone) };
            if !e.except.contains(&t) {
                e.except.push(t);
            }
        }
    }
}
fn put_stamp(t: i64, all: bool, zone: &str) -> String {
    let (y, m, d) = civil(t.div_euclid(DAY));
    let r = t.rem_euclid(DAY);
    if all {
        return format!(";VALUE=DATE:{y:04}{m:02}{d:02}");
    }
    let s = format!("{y:04}{m:02}{d:02}T{:02}{:02}00", r / 60, r % 60);
    match zone {
        "" => format!(":{s}"),
        "UTC" => format!(":{s}Z"),
        z => format!(";TZID={z}:{s}"),
    }
}
pub fn write(all: &[Event]) -> String {
    let mut o = String::new();
    let mut put = |s: &str| {
        // Linhas de até 75 bytes, sem partir uma letra ao meio.
        let mut n = 0;
        for c in s.chars() {
            if n + c.len_utf8() > 74 {
                o.push_str("\r\n ");
                n = 1;
            }
            o.push(c);
            n += c.len_utf8();
        }
        o.push_str("\r\n");
    };
    for s in ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Smooth//Smooth Calendar//PT", "CALSCALE:GREGORIAN"] {
        put(s);
    }
    let now = put_stamp(time::utc(), false, "UTC");
    for e in all {
        put("BEGIN:VEVENT");
        put(&format!("UID:{}", e.uid));
        put(&format!("DTSTAMP{now}"));
        put(&format!("DTSTART{}", put_stamp(e.start, e.all, &e.zone)));
        put(&format!("DTEND{}", put_stamp(e.start + e.len, e.all, &e.zone)));
        put(&format!("SUMMARY:{}", escape(&e.title)));
        for (n, v) in [("LOCATION", &e.place), ("DESCRIPTION", &e.note)] {
            if !v.is_empty() {
                put(&format!("{n}:{}", escape(v)));
            }
        }
        if !e.rule.is_empty() {
            put(&format!("RRULE:{}", e.rule));
        }
        for t in &e.except {
            put(&format!("EXDATE{}", put_stamp(*t, e.all, &e.zone)));
        }
        if let Some(t) = e.over {
            put(&format!("RECURRENCE-ID{}", put_stamp(t, e.all, &e.zone)));
        }
        if let Some(c) = e.color {
            put(&format!("X-SMOOTH-COLOR:{c}"));
        }
        if let Some(a) = &e.alert {
            for s in ["BEGIN:VALARM", "ACTION:DISPLAY", &format!("DESCRIPTION:{}", escape(&e.title)), &if *a < 0 { format!("TRIGGER:PT{}M", -a) } else { format!("TRIGGER:-PT{a}M") }, "END:VALARM"] {
                put(s);
            }
        }
        put("END:VEVENT");
    }
    put("END:VCALENDAR");
    o
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Freq {
    Day,
    Week,
    Month,
    Year,
}
pub struct Rule {
    pub freq: Freq,
    pub every: i64,
    pub count: Option<u32>,
    /// Até quando, no relógio do evento.
    pub until: Option<i64>,
    /// Qual da semana dentro do período (0 é todas; -1, a última) e que dia dela.
    pub days: Vec<(i32, u8)>,
    pub mdays: Vec<i32>,
    pub months: Vec<u32>,
    pub pos: Vec<i32>,
    pub first: u8,
}
pub const WD: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
pub fn rule(s: &str, zone: &str) -> Option<Rule> {
    let mut r = Rule { freq: Freq::Day, every: 1, count: None, until: None, days: vec![], mdays: vec![], months: vec![], pos: vec![], first: 0 };
    let mut any = false;
    let wd = |s: &str| WD.iter().position(|w| *w == s).map(|i| i as u8);
    fn nums<T: std::str::FromStr>(v: &str) -> Vec<T> {
        v.split(',').filter_map(|n| n.trim().parse().ok()).collect()
    }
    for (k, v) in s.split(';').filter_map(|p| p.split_once('=')) {
        match k {
            "FREQ" => {
                (r.freq, any) = (
                    match v {
                        "DAILY" => Freq::Day,
                        "WEEKLY" => Freq::Week,
                        "MONTHLY" => Freq::Month,
                        "YEARLY" => Freq::Year,
                        _ => return None,
                    },
                    true,
                )
            }
            "INTERVAL" => r.every = v.parse().ok().filter(|n| (1..10_000).contains(n))?,
            "COUNT" => r.count = v.parse().ok(),
            "UNTIL" => r.until = stamp(v, "").map(|(t, all, z)| if all { t + DAY - 1 } else if z.is_empty() { t } else { convert(t, "UTC", zone) }),
            "BYDAY" => r.days = v.split(',').filter_map(|d| {
                let i = d.len().checked_sub(2)?;
                Some((d.get(..i).filter(|s| !s.is_empty()).map_or(Some(0), |s| s.parse().ok())?, wd(d.get(i..)?)?))
            }).collect(),
            "BYMONTHDAY" => r.mdays = nums(v),
            "BYMONTH" => r.months = nums(v),
            "BYSETPOS" => r.pos = nums(v),
            "WKST" => r.first = wd(v).unwrap_or(0),
            _ => {}
        }
    }
    any.then_some(r)
}
impl Rule {
    fn weekdays(&self, from: i64, to: i64, out: &mut Vec<i64>) {
        for (n, w) in &self.days {
            let first = from + (*w as i64 - weekday(from) as i64).rem_euclid(7);
            let all: Vec<i64> = (first..to).step_by(7).collect();
            match *n {
                0 => out.extend(all),
                n if n > 0 => out.extend(all.get(n as usize - 1)),
                n => out.extend(all.len().checked_sub(n.unsigned_abs() as usize).map(|i| all[i])),
            }
        }
    }
    fn month(&self, y: i32, m: u32, start: i64, out: &mut Vec<i64>) {
        let (a, n) = (day(y, m, 1), month_len(y, m) as i32);
        if self.mdays.is_empty() && !self.days.is_empty() {
            return self.weekdays(a, a + n as i64, out);
        }
        let own = [civil(start).2 as i32];
        for d in if self.mdays.is_empty() { &own[..] } else { &self.mdays } {
            let d = if *d < 0 { n + 1 + d } else { *d };
            let at = a + d as i64 - 1;
            if (1..=n).contains(&d) && (self.days.is_empty() || self.days.iter().any(|w| w.1 == weekday(at))) {
                out.push(at);
            }
        }
    }
    /// Os dias do período de número `k`, contado a partir de `start`.
    fn period(&self, start: i64, k: i64) -> Vec<i64> {
        let mut v = vec![];
        let (y, m, _) = civil(start);
        match self.freq {
            Freq::Day => v.push(start + k * self.every),
            Freq::Week => {
                let a = start - (weekday(start) as i64 - self.first as i64).rem_euclid(7) + k * self.every * 7;
                if self.days.is_empty() {
                    v.push(start + k * self.every * 7);
                } else {
                    v.extend(self.days.iter().map(|d| a + (d.1 as i64 - self.first as i64).rem_euclid(7)));
                }
            }
            Freq::Month => {
                let i = y as i64 * 12 + m as i64 - 1 + k * self.every;
                self.month(i.div_euclid(12) as i32, i.rem_euclid(12) as u32 + 1, start, &mut v);
            }
            Freq::Year => {
                let y = y + (k * self.every) as i32;
                if self.months.is_empty() && self.mdays.is_empty() && !self.days.is_empty() {
                    self.weekdays(day(y, 1, 1), day(y + 1, 1, 1), &mut v);
                } else {
                    let own = [m];
                    let all: Vec<u32> = (1..=12).collect();
                    for m in if !self.months.is_empty() { &self.months } else if self.mdays.is_empty() { &own[..] } else { &all } {
                        if (1..=12).contains(m) {
                            self.month(y, *m, start, &mut v);
                        }
                    }
                }
            }
        }
        v.retain(|d| {
            let (_, m, k) = civil(*d);
            let n = month_len(civil(*d).0, m) as i32;
            (self.months.is_empty() || self.months.contains(&m)) && (self.freq != Freq::Day || (self.days.is_empty() || self.days.iter().any(|w| w.1 == weekday(*d))) && (self.mdays.is_empty() || self.mdays.iter().any(|x| *x == k as i32 || n + 1 + x == k as i32)))
        });
        v.sort();
        v.dedup();
        if !self.pos.is_empty() {
            let n = v.len() as i32;
            v = (0..n).filter(|i| self.pos.iter().any(|p| *p == i + 1 || n + p == *i)).map(|i| v[i as usize]).collect();
        }
        v
    }
}
impl Event {
    /// As vezes em que ele toca neste intervalo do relógio daqui: começo, fim, e o começo no relógio dele.
    pub fn times(&self, from: i64, to: i64) -> Vec<(i64, i64, i64)> {
        let here = |t: i64| if self.all { t } else { convert(t, &self.zone, "") };
        let mut out = vec![];
        let mut add = |t: i64| {
            if self.except.contains(&t) {
                return;
            }
            let a = here(t);
            // Um evento sem duração também ocupa o seu minuto.
            if a < to && a + self.len.max(1) > from {
                out.push((a, a + self.len, t));
            }
        };
        let Some(r) = (!self.rule.is_empty()).then(|| rule(&self.rule, &self.zone)).flatten() else {
            add(self.start);
            return out;
        };
        let (d0, hour) = (self.start.div_euclid(DAY), self.start.rem_euclid(DAY));
        // Um dia de folga de cada lado, pela diferença de fuso.
        let (lo, hi) = (from - self.len - DAY, to + DAY);
        // Sem uma conta de vezes, dá para pular direto para perto do intervalo.
        let size = r.every * [1, 7, 31, 366][r.freq as usize];
        let mut k = if r.count.is_none() { ((lo.div_euclid(DAY) - d0) / size - 1).max(0) } else { 0 };
        let mut n = 0;
        let mut dry = 0;
        while k < 200_000 && dry < 2000 {
            let v = r.period(d0, k);
            dry = if v.is_empty() { dry + 1 } else { 0 };
            for d in v {
                let t = d * DAY + hour;
                if t < self.start {
                    continue;
                }
                n += 1;
                if t > hi || r.until.is_some_and(|u| t > u) || r.count.is_some_and(|c| n > c) {
                    return out;
                }
                if t >= lo {
                    add(t);
                }
            }
            k += 1;
            if civil(d0 + k * size.min(366 * 50)).0 > 8000 {
                break;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(y: i32, m: u32, d: u32, h: i64) -> i64 {
        day(y, m, d) * DAY + h * 60
    }
    fn days(start: i64, rule: &str, n: usize) -> Vec<(i32, u32, u32)> {
        let e = Event { start, len: 60, rule: rule.into(), ..Default::default() };
        e.times(start - DAY, start + 366 * 40 * DAY).iter().take(n).map(|t| civil(t.0.div_euclid(DAY))).collect()
    }
    // Os exemplos são os da própria norma (RFC 5545, 3.8.5.3).
    #[test]
    fn repeticoes_da_norma() {
        let s = at(1997, 9, 2, 9);
        assert_eq!(days(s, "FREQ=DAILY;COUNT=10", 99).last(), Some(&(1997, 9, 11)));
        assert_eq!(days(s, "FREQ=DAILY;INTERVAL=10;COUNT=5", 99), [(1997, 9, 2), (1997, 9, 12), (1997, 9, 22), (1997, 10, 2), (1997, 10, 12)]);
        assert_eq!(days(s, "FREQ=WEEKLY;UNTIL=19971224T000000Z", 99).len(), 17);
        assert_eq!(days(s, "FREQ=WEEKLY;INTERVAL=2;WKST=SU;BYDAY=TU,TH;COUNT=8", 99), [(1997, 9, 2), (1997, 9, 4), (1997, 9, 16), (1997, 9, 18), (1997, 9, 30), (1997, 10, 2), (1997, 10, 14), (1997, 10, 16)]);
        let m = at(1997, 9, 5, 9);
        assert_eq!(days(m, "FREQ=MONTHLY;COUNT=10;BYDAY=1FR", 99)[..4], [(1997, 9, 5), (1997, 10, 3), (1997, 11, 7), (1997, 12, 5)]);
        assert_eq!(days(at(1997, 9, 7, 9), "FREQ=MONTHLY;INTERVAL=2;COUNT=10;BYDAY=1SU,-1SU", 4), [(1997, 9, 7), (1997, 9, 28), (1997, 11, 2), (1997, 11, 30)]);
        assert_eq!(days(at(1997, 9, 28, 9), "FREQ=MONTHLY;BYMONTHDAY=-3", 3), [(1997, 9, 28), (1997, 10, 29), (1997, 11, 28)]);
        assert_eq!(days(at(1997, 9, 13, 9), "FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=13", 3), [(1998, 2, 13), (1998, 3, 13), (1998, 11, 13)]);
        assert_eq!(days(at(1997, 6, 10, 9), "FREQ=YEARLY;COUNT=10;BYMONTH=6,7", 4), [(1997, 6, 10), (1997, 7, 10), (1998, 6, 10), (1998, 7, 10)]);
        assert_eq!(days(at(1997, 5, 19, 9), "FREQ=YEARLY;BYDAY=20MO", 3), [(1997, 5, 19), (1998, 5, 18), (1999, 5, 17)]);
        assert_eq!(days(at(1996, 11, 5, 9), "FREQ=YEARLY;INTERVAL=4;BYMONTH=11;BYDAY=TU;BYMONTHDAY=2,3,4,5,6,7,8", 3), [(1996, 11, 5), (2000, 11, 7), (2004, 11, 2)]);
        assert_eq!(days(at(1997, 9, 4, 9), "FREQ=MONTHLY;COUNT=3;BYDAY=TU,WE,TH;BYSETPOS=3", 9), [(1997, 9, 4), (1997, 10, 7), (1997, 11, 6)]);
        assert_eq!(days(at(1997, 9, 29, 9), "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-2", 3), [(1997, 9, 29), (1997, 10, 30), (1997, 11, 27)]);
        // O dia que não existe se pula: 31 e 29 de fevereiro.
        assert_eq!(days(at(2026, 1, 31, 9), "FREQ=MONTHLY", 3), [(2026, 1, 31), (2026, 3, 31), (2026, 5, 31)]);
        assert_eq!(days(at(2024, 2, 29, 9), "FREQ=YEARLY", 3), [(2024, 2, 29), (2028, 2, 29), (2032, 2, 29)]);
        assert_eq!(days(s, "FREQ=SECONDLY", 9), [(1997, 9, 2)]);
        assert_eq!(days(s, "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30", 9), []);
    }
    #[test]
    fn pular_da_no_mesmo() {
        for (s, r) in [(at(2001, 1, 31, 9), "FREQ=MONTHLY"), (at(1999, 12, 30, 22), "FREQ=WEEKLY;INTERVAL=3;BYDAY=MO,TH,SU"), (at(1996, 2, 29, 0), "FREQ=YEARLY"), (at(2010, 3, 3, 23), "FREQ=DAILY;INTERVAL=7"), (at(2011, 1, 1, 1), "FREQ=MONTHLY;INTERVAL=5;BYDAY=-1FR")] {
            let e = Event { start: s, len: 3 * DAY, rule: r.into(), ..Default::default() };
            let all = e.times(s, at(2032, 1, 1, 0));
            for m in 0..60 {
                let a = time::add_months(day(2026, 1, 1), m) * DAY;
                let b = a + 35 * DAY;
                let want: Vec<_> = all.iter().filter(|t| t.0 < b && t.1 > a).copied().collect();
                assert_eq!(e.times(a, b), want, "{r}");
            }
        }
    }
    const TEXT: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Trabalho\\, geral\r\nBEGIN:VTIMEZONE\r\nTZID:America/New_York\r\nBEGIN:STANDARD\r\nDTSTART:19701101T020000\r\nRRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=1SU\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID:a@x\r\nDTSTART;TZID=America/New_York:20260302T090000\r\nDTEND;TZID=America/New_York:20260302T093000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO;UNTIL=20260331T035959Z\r\nEXDATE;TZID=America/New_York:20260316T090000\r\nSUMMARY:Reuni\r\n ão\\; sala 2\r\nDESCRIPTION:Linha 1\\nLinha 2 \\\\ fim\r\nLOCATION;ALTREP=\"http://x:y;z\":Sala\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER;RELATED=START:-PT1H15M\r\nDESCRIPTION:não é a do evento\r\nEND:VALARM\r\nBEGIN:VALARM\r\nTRIGGER:-P1D\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:a@x\r\nRECURRENCE-ID:20260323T130000Z\r\nDTSTART;TZID=America/New_York:20260324T150000\r\nDURATION:PT45M\r\nSUMMARY:Mudou\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:b@x\r\nDTSTART;VALUE=DATE:20260310\r\nDTEND;VALUE=DATE:20260313\r\nSUMMARY:Viagem\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:c@x\r\nDTSTART:20260310T100000Z\r\nSTATUS:CANCELLED\r\nSUMMARY:Não vale\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:d@x\r\nDTSTART:sem sentido\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    #[test]
    fn le_e_escreve() {
        let (name, all) = read(TEXT);
        assert_eq!((name.as_str(), all.len()), ("Trabalho, geral", 3));
        let a = &all[0];
        assert_eq!((a.title.as_str(), a.place.as_str(), a.note.as_str(), a.len, a.alert), ("Reunião; sala 2", "Sala", "Linha 1\nLinha 2 \\ fim", 30, Some(75)));
        // 2, 9 e 30 de março: o 16 foi tirado e o 23 mudou de dia. O verão começa no dia 8.
        let v: Vec<i64> = a.times(at(2026, 1, 1, 0), at(2027, 1, 1, 0)).iter().map(|t| time::to_utc(t.0, "")).collect();
        assert_eq!(v, [at(2026, 3, 2, 14), at(2026, 3, 9, 13), at(2026, 3, 30, 13)]);
        assert_eq!((all[1].len, all[1].title.as_str(), all[2].len, all[2].all), (45, "Mudou", 3 * DAY, true));
        let again = write(&all);
        let long = Event { uid: "l".into(), title: "Reunião de ação ".repeat(20).trim().into(), start: 600, len: 5, ..Default::default() };
        let text = write(&[long.clone()]);
        assert!(text.split("\r\n").all(|l| l.len() <= 75) && text.contains("\r\n ") && read(&text).1 == [long]);
        assert_eq!(read(&again).1, all);
        // Um arquivo cortado em qualquer lugar não derruba nada.
        for i in (0..TEXT.len()).filter(|i| TEXT.is_char_boundary(*i)) {
            read(&TEXT[..i]);
        }
        let odd = Event { uid: "z".into(), title: "a\r\nEND:VEVENT\nBEGIN:VEVENT".into(), start: 600, len: 5, ..Default::default() };
        assert_eq!(read(&write(&[odd])).1.len(), 1);
    }
}
