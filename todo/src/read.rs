//! Entende datas, horas e repetições no meio do que se escreve: "pagar luz amanhã", "reunião sexta
//! 14h", "todo dia 5". Só propõe: a janela mostra o que entendeu antes de a pessoa aceitar.
use crate::book::Rule;
use crate::time::{civil, day, month_day, month_len, weekday, DAY};
use smooth_base::files::plain;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// O texto sem o que virou data.
    pub text: String,
    pub day: Option<i64>,
    pub time: Option<i64>,
    pub rule: Option<Rule>,
}
impl Found {
    pub fn any(&self) -> bool {
        self.day.is_some()
    }
}
/// O que um pedaço quer dizer, e quantas palavras ele ocupa.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Is {
    Day(i64),
    /// Um dia da semana solto depende da hora: hoje mesmo, ou daqui a sete dias.
    Week(i64),
    Time(i64),
    /// Daqui a tantos minutos.
    Soon(i64),
    Rule(Rule, Option<i64>),
}

fn num(s: &str) -> Option<i64> {
    (!s.is_empty() && s.len() < 5 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}
/// O próximo dia `k` do mês, contando hoje.
fn next_dom(k: i64, today: i64) -> Option<i64> {
    let k = u32::try_from(k).ok().filter(|k| (1..=31).contains(k))?;
    // Só num mês que o tenha: "dia 31" em fevereiro é março.
    (0..3).map(|n| month_day(today, n, k)).find(|d| *d >= today && civil(*d).2 == k)
}
fn date(k: i64, m: i64, y: Option<i64>, today: i64) -> Option<i64> {
    let ok = |y: i64| ((1970..3000).contains(&y) && (1..=12).contains(&m) && k >= 1 && k <= month_len(y as i32, m as u32) as i64).then(|| day(y as i32, m as u32, k as u32));
    match y {
        Some(y) => ok(if y < 100 { y + 2000 } else { y }),
        None => (0..5).filter_map(|n| ok(civil(today).0 as i64 + n)).find(|d| *d >= today),
    }
}
/// 5/3 e 5/3/2027; em inglês o mês vem antes.
fn slashed(s: &str, english: bool, today: i64) -> Option<i64> {
    let n: Option<Vec<i64>> = s.split('/').map(num).collect();
    let (a, b, y) = match n?[..] {
        [a, b] => (a, b, None),
        [a, b, y] => (a, b, Some(y)),
        _ => return None,
    };
    if english { date(b, a, y, today) } else { date(a, b, y, today) }
}
/// 14h, 14h30, 14:30, 2pm, 2:30pm.
fn hour(s: &str) -> Option<i64> {
    let (s, half) = match (s.strip_suffix("pm"), s.strip_suffix("am")) {
        (Some(s), _) => (s, Some(12)),
        (_, Some(s)) => (s, Some(0)),
        _ => (s, None),
    };
    let s = s.strip_suffix("min").unwrap_or(s);
    let (h, m) = match s.split_once([':', 'h']) {
        Some((h, "")) if s.ends_with('h') => (num(h)?, 0),
        Some((h, m)) if m.len() == 2 => (num(h)?, num(m)?),
        None if half.is_some() => (num(s)?, 0),
        _ => return None,
    };
    let h = match half {
        Some(_) if !(1..=12).contains(&h) => return None,
        Some(p) => h % 12 + p,
        None => h,
    };
    (h < 24 && m < 60).then_some(h * 60 + m)
}
/// "às 3" quase nunca é de madrugada.
fn loose(h: i64) -> Option<i64> {
    (h < 24).then_some(if (1..=6).contains(&h) { h + 12 } else { h } * 60)
}

struct Words<'a> {
    w: Vec<&'a str>,
    today: i64,
}
impl Words<'_> {
    fn at(&self, i: usize) -> &str {
        self.w.get(i).copied().unwrap_or("")
    }
    fn is(&self, i: usize, all: &[&str]) -> bool {
        all.iter().enumerate().all(|(n, s)| self.at(i + n) == *s)
    }
    fn of(&self, i: usize, all: &[(&[&str], Is)]) -> Option<(usize, Is)> {
        all.iter().find(|a| self.is(i, a.0)).map(|a| (a.0.len(), a.1))
    }

    fn week_pt(&self, s: &str) -> Option<i64> {
        let s = s.strip_suffix("-feira").unwrap_or(s);
        let s = if s.len() > 5 { s.strip_suffix('s').unwrap_or(s) } else { s };
        ["segunda", "terca", "quarta", "quinta", "sexta", "sabado", "domingo"].iter().position(|w| *w == s).map(|i| i as i64)
    }
    fn month_pt(&self, s: &str) -> Option<i64> {
        crate::time::MONTHS.iter().position(|m| plain(m) == s || s.len() == 3 && plain(m).starts_with(s)).map(|i| i as i64 + 1)
    }
    /// "5 de março", "5 de março de 2027", "5/3" ou só "5", a partir de `i`.
    fn date_pt(&self, i: usize, bare: bool) -> Option<(usize, i64)> {
        let s = self.at(i);
        if let Some(d) = slashed(s, false, self.today) {
            return Some((1, d));
        }
        let k = num(s.trim_end_matches(['º', '°']))?;
        if let Some(m) = self.month_pt(self.at(i + 2)).filter(|_| self.at(i + 1) == "de") {
            let y = num(self.at(i + 4)).filter(|y| self.at(i + 3) == "de" && *y > 1969);
            return Some((if y.is_some() { 5 } else { 3 }, date(k, m, y, self.today)?));
        }
        (bare && k <= 31 && !["h", "horas", "hora", "min", "minutos", "de", "vezes"].contains(&self.at(i + 1))).then(|| next_dom(k, self.today)).flatten().map(|d| (1, d))
    }
    fn next_week(&self) -> i64 {
        self.today + 7 - weekday(self.today)
    }
    fn next_month(&self) -> i64 {
        month_day(self.today, 1, 1)
    }

    fn pt(&self, i: usize) -> Option<(usize, Is)> {
        use Is::*;
        let t = self.today;
        // O que se repete vem antes: "todo dia 5" não é só o dia 5.
        if ["todo", "toda", "todos", "todas", "cada"].contains(&self.at(i)) {
            let j = i + 1 + ["os", "as"].contains(&self.at(i + 1)) as usize;
            let n = j - i + 1;
            if ["segunda", "segunda-feira"].contains(&self.at(j)) && self.is(j + 1, &["a", "sexta"]) {
                return Some((n + 2, Rule(self::Rule::Work, None)));
            }
            if let Some(w) = self.week_pt(self.at(j)) {
                return Some((n, Rule(self::Rule::Week, Some(w))));
            }
            return match self.at(j) {
                "dia" | "dias" if ["util", "uteis"].contains(&self.at(j + 1)) => Some((n + 1, Rule(self::Rule::Work, None))),
                "dia" => match self.date_pt(j + 1, true) {
                    // Com o mês junto, só pode ser uma vez por ano.
                    Some((m, d)) => Some((n + m, Rule(if m > 1 || self.at(j + 1).contains('/') { self::Rule::Year } else { self::Rule::Month }, Some(d)))),
                    None => Some((n, Rule(self::Rule::Day, None))),
                },
                "dias" => Some((n, Rule(self::Rule::Day, None))),
                "semana" | "semanas" => Some((n, Rule(self::Rule::Week, None))),
                "mes" | "meses" => match self.date_pt(j + 2, true).filter(|_| self.is(j + 1, &["dia"]) || self.is(j + 1, &["no"])) {
                    Some((m, d)) => Some((n + 1 + m, Rule(self::Rule::Month, Some(d)))),
                    None => Some((n, Rule(self::Rule::Month, None))),
                },
                "ano" | "anos" => Some((n, Rule(self::Rule::Year, None))),
                _ => None,
            };
        }
        if let Some(r) = self.of(i, &[
            (&["diariamente"], Rule(self::Rule::Day, None)),
            (&["semanalmente"], Rule(self::Rule::Week, None)),
            (&["mensalmente"], Rule(self::Rule::Month, None)),
            (&["anualmente"], Rule(self::Rule::Year, None)),
            (&["dias", "uteis"], Rule(self::Rule::Work, None)),
            (&["segunda", "a", "sexta"], Rule(self::Rule::Work, None)),
            (&["depois", "de", "amanha"], Day(t + 2)),
            (&["amanha"], Day(t + 1)),
            (&["hoje"], Day(t)),
            (&["proxima", "semana"], Day(self.next_week())),
            (&["semana", "que", "vem"], Day(self.next_week())),
            (&["proximo", "mes"], Day(self.next_month())),
            (&["mes", "que", "vem"], Day(self.next_month())),
            (&["meio-dia"], Time(720)),
        ]) {
            return Some(r);
        }
        let near = ["proximo", "proxima"].contains(&self.at(i)) as usize;
        if let Some(w) = self.week_pt(self.at(i + near)) {
            let after = if self.is(i + near + 1, &["que", "vem"]) { 2 } else { 0 };
            return Some((near + 1 + after, if near + after > 0 { Day(t + 1 + (w - weekday(t + 1)).rem_euclid(7)) } else { Week(w) }));
        }
        let from = if self.is(i, &["daqui", "a"]) { 2 } else if self.at(i) == "em" { 1 } else { 0 };
        if from > 0 {
            let n = match self.at(i + from) {
                "um" | "uma" => Some(1),
                s => num(s),
            };
            if let Some(n) = n {
                let of = |r| Some((from + 2, r));
                match self.at(i + from + 1) {
                    "dia" | "dias" => return of(Day(t + n)),
                    "semana" | "semanas" => return of(Day(t + n * 7)),
                    "mes" | "meses" => return of(Day(month_day(t, n as i32, civil(t).2))),
                    "hora" | "horas" | "h" => return of(Soon(n * 60)),
                    "minuto" | "minutos" | "min" => return of(Soon(n)),
                    _ => {}
                }
            }
        }
        if self.at(i) == "dia" {
            return self.date_pt(i + 1, true).map(|(n, d)| (n + 1, Day(d)));
        }
        if let Some((n, d)) = self.date_pt(i, false) {
            return Some((n, Day(d)));
        }
        // As horas, com "da tarde" ou "da noite" depois.
        let (n, h, plain) = match (hour(self.at(i)), num(self.at(i))) {
            (Some(h), _) => (1, h, false),
            (_, Some(h)) if ["h", "horas"].contains(&self.at(i + 1)) && h < 24 => (2, h * 60, false),
            (_, Some(h)) if i > 0 && ["as", "das"].contains(&self.at(i - 1)) && h < 24 => (1, h * 60, true),
            _ => return None,
        };
        Some(match (self.at(i + n), self.at(i + n + 1)) {
            ("da", "tarde" | "noite") if h < 720 => (n + 2, Time(h + 720)),
            ("da", "tarde" | "noite" | "manha") => (n + 2, Time(h)),
            _ => (n, Time(if plain { loose(h / 60)? } else { h })),
        })
    }

    fn week_en(&self, s: &str) -> Option<i64> {
        let s = if s.len() > 5 { s.strip_suffix('s').unwrap_or(s) } else { s };
        ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"].iter().position(|w| *w == s).map(|i| i as i64)
    }
    fn month_en(&self, s: &str) -> Option<i64> {
        ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"].iter().position(|m| *m == s || s.len() == 3 && m.starts_with(s)).map(|i| i as i64 + 1)
    }
    /// 5th, 1st, 22nd.
    fn nth(&self, s: &str) -> Option<i64> {
        num(["st", "nd", "rd", "th"].iter().find_map(|e| s.strip_suffix(e))?)
    }
    fn date_en(&self, i: usize) -> Option<(usize, i64)> {
        let any = |s: &str| self.nth(s).or(num(s));
        if let Some(d) = slashed(self.at(i), true, self.today) {
            return Some((1, d));
        }
        // "march 5", "5 march", e o ano depois.
        let (k, m) = match (self.month_en(self.at(i)), self.month_en(self.at(i + 1))) {
            (Some(m), _) => (any(self.at(i + 1))?, m),
            (_, Some(m)) => (any(self.at(i))?, m),
            _ => {
                let the = (self.at(i) == "the") as usize;
                return Some((the + 1, next_dom(self.nth(self.at(i + the))?, self.today)?));
            }
        };
        let y = num(self.at(i + 2)).filter(|y| *y > 1969);
        Some((if y.is_some() { 3 } else { 2 }, date(k, m, y, self.today)?))
    }
    fn en(&self, i: usize) -> Option<(usize, Is)> {
        use Is::*;
        let t = self.today;
        if ["every", "each"].contains(&self.at(i)) {
            if let Some(w) = self.week_en(self.at(i + 1)) {
                return Some((2, Rule(self::Rule::Week, Some(w))));
            }
            if let Some(d) = self.nth(self.at(i + 1)).and_then(|k| next_dom(k, t)) {
                return Some((2, Rule(self::Rule::Month, Some(d))));
            }
            if let Some((n, d)) = self.date_en(i + 1).filter(|r| r.0 > 1) {
                return Some((n + 1, Rule(self::Rule::Year, Some(d))));
            }
            let r = match self.at(i + 1) {
                "day" => self::Rule::Day,
                "weekday" => self::Rule::Work,
                "week" => self::Rule::Week,
                "month" => {
                    let on = if self.at(i + 2) == "on" { 1 } else { 0 };
                    return Some(match self.date_en(i + 2 + on).filter(|_| on > 0) {
                        Some((n, d)) => (2 + on + n, Rule(self::Rule::Month, Some(d))),
                        None => (2, Rule(self::Rule::Month, None)),
                    });
                }
                "year" => self::Rule::Year,
                _ => return None,
            };
            return Some((2, Rule(r, None)));
        }
        if let Some(r) = self.of(i, &[
            (&["daily"], Rule(self::Rule::Day, None)),
            (&["weekdays"], Rule(self::Rule::Work, None)),
            (&["weekly"], Rule(self::Rule::Week, None)),
            (&["monthly"], Rule(self::Rule::Month, None)),
            (&["yearly"], Rule(self::Rule::Year, None)),
            (&["annually"], Rule(self::Rule::Year, None)),
            (&["the", "day", "after", "tomorrow"], Day(t + 2)),
            (&["day", "after", "tomorrow"], Day(t + 2)),
            (&["tomorrow"], Day(t + 1)),
            (&["today"], Day(t)),
            (&["tonight"], Day(t)),
            (&["next", "week"], Day(self.next_week())),
            (&["next", "month"], Day(self.next_month())),
            (&["noon"], Time(720)),
        ]) {
            return Some(r);
        }
        let near = (self.at(i) == "next") as usize;
        if let Some(w) = self.week_en(self.at(i + near)) {
            return Some((near + 1, if near > 0 { Day(t + 1 + (w - weekday(t + 1)).rem_euclid(7)) } else { Week(w) }));
        }
        if self.at(i) == "in" {
            let n = if ["a", "an", "one"].contains(&self.at(i + 1)) { Some(1) } else { num(self.at(i + 1)) };
            if let Some(n) = n {
                match self.at(i + 2) {
                    "day" | "days" => return Some((3, Day(t + n))),
                    "week" | "weeks" => return Some((3, Day(t + n * 7))),
                    "month" | "months" => return Some((3, Day(month_day(t, n as i32, civil(t).2)))),
                    "hour" | "hours" => return Some((3, Soon(n * 60))),
                    "minute" | "minutes" | "min" => return Some((3, Soon(n))),
                    _ => {}
                }
            }
        }
        if let Some((n, d)) = self.date_en(i) {
            return Some((n, Day(d)));
        }
        if ["am", "pm"].contains(&self.at(i + 1)) {
            return hour(&format!("{}{}", self.at(i), self.at(i + 1))).map(|h| (2, Time(h)));
        }
        if let Some(h) = hour(self.at(i)) {
            return Some((1, Time(h)));
        }
        let h = num(self.at(i))?;
        (i > 0 && self.at(i - 1) == "at").then(|| loose(h)).flatten().map(|h| (1, Time(h)))
    }
}

/// `now` em minutos desde 1970, no relógio daqui.
pub fn read(s: &str, now: i64, english: bool) -> Found {
    let (today, clock) = (now.div_euclid(DAY), now.rem_euclid(DAY));
    let raw: Vec<&str> = s.split_whitespace().collect();
    let low: Vec<String> = raw.iter().map(|w| plain(w).trim_matches([',', '.', ';', '!', '(', ')']).to_string()).collect();
    let w = Words { w: low.iter().map(String::as_str).collect(), today };
    // As palavrinhas que ligam a data ao resto vão embora com ela.
    let joins: &[&str] = if english { &["on", "at", "by", "for", "from", "the"] } else { &["na", "no", "nas", "nos", "em", "para", "pra", "ate", "as", "a", "das", "de", "do", "da", "dia"] };
    let (mut gone, mut i) = (vec![false; raw.len()], 0);
    let (mut date, mut week, mut time, mut soon, mut rule, mut night) = (None, None, None, None, None, false);
    while i < raw.len() {
        let Some((n, is)) = (if english { w.en(i) } else { w.pt(i) }) else {
            i += 1;
            continue;
        };
        // "Toda semana" ainda aceita a data em que começa; "toda sexta" já a tem.
        let free = date.is_none() && week.is_none() && soon.is_none();
        let open = free && rule.is_none_or(|r: (Rule, Option<i64>)| r.1.is_none());
        let new = match is {
            Is::Day(d) if open => date.replace(d).is_none(),
            Is::Week(d) if open => week.replace(d).is_none(),
            Is::Time(t) if time.is_none() && soon.is_none() => time.replace(t).is_none(),
            Is::Soon(t) if free && time.is_none() && rule.is_none() => soon.replace(t).is_none(),
            Is::Rule(r, d) if rule.is_none() && (free || d.is_none() && soon.is_none()) => rule.replace((r, d)).is_none(),
            _ => false,
        };
        if new {
            night |= low[i] == "tonight";
            gone[i..(i + n).min(raw.len())].fill(true);
            for j in (0..i).rev().take(2).take_while(|j| joins.contains(&low[*j].as_str())) {
                gone[j] = true;
            }
        }
        i += n;
    }
    let left: Vec<&str> = raw.iter().zip(&gone).filter(|g| !g.1).map(|g| *g.0).collect();
    let text = left.join(" ").trim_end_matches([',', ';', ':', '-', ' ']).to_string();
    let none = Found { text: s.trim().into(), ..Found::default() };
    // Só uma data não é uma tarefa.
    if text.is_empty() {
        return none;
    }
    time = time.or(night.then_some(20 * 60));
    let late = time.is_some_and(|t| t <= clock);
    // Hoje, a não ser que a hora já tenha passado.
    let soonest = |w: i64| {
        let n = (w - weekday(today)).rem_euclid(7);
        today + if n == 0 && (late || time.is_none()) { 7 } else { n }
    };
    let start = date.or(week.map(soonest));
    let first = start.unwrap_or(today + late as i64);
    let (day, rule) = match (rule, start, soon) {
        (Some((Rule::Week, w)), ..) => (w.map_or(first, |w| first + (w - weekday(first)).rem_euclid(7)), Some(Rule::Week)),
        (Some((Rule::Work, _)), ..) => (if weekday(first) > 4 { first + 7 - weekday(first) } else { first }, Some(Rule::Work)),
        (Some((r, Some(d))), ..) => (d, Some(r)),
        (Some((r, None)), ..) => (first, Some(r)),
        (_, Some(d), _) => (d, None),
        (_, _, Some(n)) => {
            time = Some((now + n).rem_euclid(DAY));
            ((now + n).div_euclid(DAY), None)
        }
        _ if time.is_some() => (first, None),
        _ => return none,
    };
    Found { text, day: Some(day), time, rule }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Domingo, 27 de dezembro de 2026, 10h.
    fn now() -> i64 {
        day(2026, 12, 27) * DAY + 600
    }
    fn check(english: bool, all: &[(&str, &str, (i32, u32, u32), &str, Option<Rule>)]) {
        for (s, text, (y, m, d), time, rule) in all {
            let f = read(s, now(), english);
            let t = crate::time::read_time(time);
            assert_eq!(f, Found { text: text.to_string(), day: Some(day(*y, *m, *d)), time: t, rule: *rule }, "{s}");
        }
    }
    #[test]
    fn em_portugues() {
        check(false, &[
            ("pagar luz amanhã", "pagar luz", (2026, 12, 28), "", None),
            ("Pagar luz AMANHA", "Pagar luz", (2026, 12, 28), "", None),
            ("reunião sexta 14h", "reunião", (2027, 1, 1), "14:00", None),
            ("reunião na sexta-feira às 14h30 com o Pedro", "reunião com o Pedro", (2027, 1, 1), "14:30", None),
            ("almoço de domingo", "almoço", (2027, 1, 3), "", None),
            ("missa domingo 18h", "missa", (2026, 12, 27), "18:00", None),
            ("missa domingo 8h", "missa", (2027, 1, 3), "8:00", None),
            ("médico terça que vem", "médico", (2026, 12, 29), "", None),
            ("ligar depois de amanhã", "ligar", (2026, 12, 29), "", None),
            ("prova dia 5", "prova", (2027, 1, 5), "", None),
            ("prova dia 27", "prova", (2026, 12, 27), "", None),
            ("prova dia 31", "prova", (2026, 12, 31), "", None),
            ("entregar até 5/3", "entregar", (2027, 3, 5), "", None),
            ("entregar 5/3/27 cedo", "entregar cedo", (2027, 3, 5), "", None),
            ("festa em 5 de março de 2028", "festa", (2028, 3, 5), "", None),
            ("festa dia 1º de maio", "festa", (2027, 5, 1), "", None),
            ("tomar remédio às 8", "tomar remédio", (2026, 12, 28), "8:00", None),
            ("tomar remédio às 3", "tomar remédio", (2026, 12, 27), "15:00", None),
            ("jantar hoje às 8 da noite", "jantar", (2026, 12, 27), "20:00", None),
            ("cinema 21:15", "cinema", (2026, 12, 27), "21:15", None),
            ("ligar daqui a 3 dias", "ligar", (2026, 12, 30), "", None),
            ("tirar o bolo em 40 minutos", "tirar o bolo", (2026, 12, 27), "10:40", None),
            ("avisar daqui a 15 horas", "avisar", (2026, 12, 28), "1:00", None),
            ("planejar próxima semana", "planejar", (2026, 12, 28), "", None),
            ("revisar o carro mês que vem", "revisar o carro", (2027, 1, 1), "", None),
        ]);
    }
    #[test]
    fn repeticoes() {
        check(false, &[
            ("pagar aluguel todo dia 5", "pagar aluguel", (2027, 1, 5), "", Some(Rule::Month)),
            ("regar as plantas todo dia", "regar as plantas", (2026, 12, 27), "", Some(Rule::Day)),
            ("remédio todos os dias às 9h", "remédio", (2026, 12, 28), "9:00", Some(Rule::Day)),
            ("lixo toda segunda", "lixo", (2026, 12, 28), "", Some(Rule::Week)),
            ("feira todo domingo 9h", "feira", (2027, 1, 3), "9:00", Some(Rule::Week)),
            ("feira todos os domingos", "feira", (2026, 12, 27), "", Some(Rule::Week)),
            ("ponto dias úteis 8h", "ponto", (2026, 12, 28), "8:00", Some(Rule::Work)),
            ("ponto de segunda a sexta", "ponto", (2026, 12, 28), "", Some(Rule::Work)),
            ("relatório toda semana", "relatório", (2026, 12, 27), "", Some(Rule::Week)),
            ("fechar as contas todo mês", "fechar as contas", (2026, 12, 27), "", Some(Rule::Month)),
            ("fechar as contas todo mês dia 10", "fechar as contas", (2027, 1, 10), "", Some(Rule::Month)),
            ("aniversário da Bia todo dia 5 de março", "aniversário da Bia", (2027, 3, 5), "", Some(Rule::Year)),
            ("aula na próxima sexta às 14h toda semana", "aula", (2027, 1, 1), "14:00", Some(Rule::Week)),
            ("aula toda semana na sexta", "aula", (2027, 1, 1), "", Some(Rule::Week)),
            ("ponto sábado dias úteis", "ponto", (2027, 1, 4), "", Some(Rule::Work)),
            ("dentista 5/3 todo ano", "dentista", (2027, 3, 5), "", Some(Rule::Year)),
            ("imposto todo ano", "imposto", (2026, 12, 27), "", Some(Rule::Year)),
        ]);
    }
    #[test]
    fn o_que_nao_e_data_fica() {
        for s in ["comprar 2 pães", "ler 20 páginas", "amanhã", "sexta 14h", "1/2 xícara de açúcar para o bolo de 13/13", "", "  ", "dia 40 não existe", "versão 14:75", "todo mundo", "comprar pão para a Ana"] {
            let f = read(s, now(), false);
            // "1/2" pode mesmo ser 1º de fevereiro; quem escreve vê e recusa.
            assert!(f.any() == s.starts_with("1/2") && (f.any() || f.text == s.trim()), "{s} {f:?}");
        }
        // Uma data só: a segunda continua no texto.
        assert_eq!(read("mudar de sexta para sábado", now(), false).text, "mudar para sábado");
    }
    #[test]
    fn em_ingles() {
        check(true, &[
            ("pay rent tomorrow", "pay rent", (2026, 12, 28), "", None),
            ("meeting Friday 2pm", "meeting", (2027, 1, 1), "14:00", None),
            ("meeting on friday at 2:30 pm with Ann", "meeting with Ann", (2027, 1, 1), "14:30", None),
            ("call mom at 5", "call mom", (2026, 12, 27), "17:00", None),
            ("call mom at 9", "call mom", (2026, 12, 28), "9:00", None),
            ("movie tonight", "movie", (2026, 12, 27), "20:00", None),
            ("movie tonight 9pm", "movie", (2026, 12, 27), "21:00", None),
            ("trip on march 5", "trip", (2027, 3, 5), "", None),
            ("trip 5th March 2028", "trip", (2028, 3, 5), "", None),
            ("report by the 5th", "report", (2027, 1, 5), "", None),
            ("report 3/5", "report", (2027, 3, 5), "", None),
            ("check oven in 40 minutes", "check oven", (2026, 12, 27), "10:40", None),
            ("plan next week", "plan", (2026, 12, 28), "", None),
            ("gym every monday 7am", "gym", (2026, 12, 28), "7:00", Some(Rule::Week)),
            ("call Ann next friday at 2:30 pm every week", "call Ann", (2027, 1, 1), "14:30", Some(Rule::Week)),
            ("water plants every day", "water plants", (2026, 12, 27), "", Some(Rule::Day)),
            ("rent every month on the 5th", "rent", (2027, 1, 5), "", Some(Rule::Month)),
            ("standup every weekday at 9:30", "standup", (2026, 12, 28), "9:30", Some(Rule::Work)),
        ]);
        for s in ["buy 2 apples", "may I go", "read chapter 5", "tomorrow", "sat on it"] {
            assert!(!read(s, now(), true).any(), "{s}");
        }
        // Cada língua só entende a sua.
        assert!(!read("pagar luz amanhã", now(), true).any() && !read("pay rent tomorrow", now(), false).any());
    }
}
