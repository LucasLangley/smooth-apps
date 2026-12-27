//! O calendário: a agenda desta pessoa num arquivo aberto (.ics), e as que ela assina só para ver.
#![windows_subsystem = "windows"]
mod days;
mod ics;
mod time;

use ics::Event;
use smooth_base::area::Area;
use smooth_base::field::{Did, Field};
use smooth_base::lock::{self, Open, Pack};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{boot, files, lang, net, ops, pick, style, tr};
use smooth_compose::{Align, Painter, TextStyle};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use time::{civil, convert, weekday, DAY};
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::PostQuitMessage;

const TICK: usize = MINE;
const FETCH: usize = MINE + 1;
const SALT: &str = "Smooth Calendar";
const SIDE: f32 = 232.0;
const PANEL: f32 = 348.0;
const HOUR: f32 = 54.0;
/// A coluna das horas.
const EDGE: f32 = 50.0;
const BARH: f32 = 22.0;

const TITLE: usize = 0;
const D1: usize = 1;
const T1: usize = 2;
const D2: usize = 3;
const T2: usize = 4;
const UNTIL: usize = 5;
const PLACE: usize = 6;
const NOTE: usize = 7;
const NAME: usize = 8;
const URL: usize = 9;
const FIND: usize = 10;
const FIELDS: usize = 11;

const COLORS: [u32; 8] = [0x5b8def, 0x4aa672, 0xdb7a45, 0xd9608c, 0x9b6cf0, 0x3b9fb8, 0xc29a2b, 0x8a90a0];
const RULES: [&str; 6] = ["", "FREQ=DAILY", "FREQ=WEEKLY", "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR", "FREQ=MONTHLY", "FREQ=YEARLY"];
const ALERTS: [i64; 6] = [0, 5, 10, 30, 60, 1440];
/// Às 9h do dia, e às 9h da véspera.
const ALERTS_DAY: [i64; 2] = [-540, 900];

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Field(usize),
    View(View),
    Step(i32),
    Today,
    /// No mês pequeno, e no grande.
    Mini(i64),
    Cell(i64),
    Day(i64),
    Grid,
    Take(usize),
    Show(usize),
    Found(usize),
    Toggle(usize),
    Leave(usize),
    LeaveNow(usize),
    New,
    Edit,
    EditAll,
    EditOne,
    Drop,
    DropAll,
    DropOne,
    Whole,
    Rule,
    SetRule(usize),
    Week(usize),
    Alert,
    SetAlert(Option<i64>),
    Color(u8),
    Save,
    Close,
    Note,
    Link,
    Subscribe,
    Join,
    More,
    Import,
    Export,
    One,
    Bring,
    Boot,
    Refresh,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum View {
    Day,
    Week,
    Month,
}
#[derive(Clone, PartialEq)]
enum Kind {
    Mine,
    Days,
    Web(String),
}
struct Cal {
    kind: Kind,
    name: String,
    color: u8,
    on: bool,
    events: Vec<Event>,
    /// A última busca não deu certo.
    bad: bool,
}
/// Uma vez de um evento, no relógio daqui.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Shown {
    cal: usize,
    ev: usize,
    a: i64,
    b: i64,
    /// O começo no relógio do evento, que diz qual vez é.
    key: i64,
    all: bool,
}
impl Shown {
    /// Ocupa a faixa de cima: dia inteiro, ou mais de um dia.
    fn wide(&self) -> bool {
        self.all || self.b - self.a >= DAY
    }
    fn days(&self) -> (i64, i64) {
        let a = self.a.div_euclid(DAY);
        (a, if self.wide() { (self.b - 1).div_euclid(DAY).max(a) } else { a })
    }
}
#[derive(PartialEq, Clone, Copy)]
enum Panel {
    None,
    Event,
    Form,
    Web,
    Found,
}
#[derive(Default)]
struct Form {
    /// O evento que se muda; nenhum é um novo.
    ev: Option<usize>,
    /// Só esta vez dele.
    only: Option<i64>,
    /// O começo que a tela mostrava, para mudar todas as vezes pela diferença.
    was: i64,
    /// O começo escrito agora: quando ele muda, o fim anda junto.
    start: i64,
    all: bool,
    rule: usize,
    /// Em que dias da semana; nenhum é só o do começo.
    days: [bool; 7],
    /// Uma repetição que esta tela não sabe montar fica como veio.
    odd: String,
    alert: Option<i64>,
    color: Option<u8>,
}
enum Pull {
    /// Um evento novo, do começo ao fim que se arrasta, e onde o dedo desceu.
    New(i64, i64, i64),
    /// Mudando de lugar: qual, onde pegou, quanto andou, e se é só o fim.
    Move { at: Shown, from: (f32, f32), by: i64, end: bool, moved: bool },
}
struct Agenda {
    dir: PathBuf,
    cals: Vec<Cal>,
    view: View,
    day: i64,
    shown: Vec<Shown>,
    busy: HashSet<i64>,
    made: Option<(View, i64)>,
    panel: Panel,
    one: Option<Shown>,
    form: Form,
    found: Vec<Shown>,
    fields: [Field; FIELDS],
    left: [f32; FIELDS],
    focus: usize,
    held: bool,
    text: Area,
    read: Area,
    links: Vec<(usize, usize, String)>,
    note: Field,
    wrong: String,
    joining: bool,
    pull: Option<Pull>,
    past: Vec<Vec<Event>>,
    bring: Vec<Event>,
    last: i64,
    called: Option<Shown>,
    tray: bool,
    first: u8,
    tx: Sender<(String, Option<String>)>,
    rx: Receiver<(String, Option<String>)>,
}

const MONTHS: [&str; 12] = ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"];
const DAYS: [&str; 7] = ["segunda-feira", "terça-feira", "quarta-feira", "quinta-feira", "sexta-feira", "sábado", "domingo"];
const DAYS3: [&str; 7] = ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"];
fn month(m: u32) -> &'static str {
    lang::t(MONTHS[(m.clamp(1, 12) - 1) as usize])
}
fn mon(m: u32) -> String {
    month(m).chars().take(3).collect()
}
/// "27 de dezembro", e o ano se não for este.
fn long(d: i64) -> String {
    let (y, m, k) = civil(d);
    let same = y == civil(time::now().div_euclid(DAY)).0;
    let s = lang::t(DAYS[weekday(d) as usize]);
    match (lang::english(), same) {
        (true, true) => format!("{s}, {} {k}", month(m)),
        (true, false) => format!("{s}, {} {k}, {y}", month(m)),
        (_, true) => format!("{s}, {k} de {}", month(m)),
        _ => format!("{s}, {k} de {} de {y}", month(m)),
    }
}
fn clock(t: i64) -> String {
    let r = t.rem_euclid(DAY);
    format!("{:02}:{:02}", r / 60, r % 60)
}
fn date(d: i64) -> String {
    let (y, m, k) = civil(d);
    if lang::english() { format!("{y:04}-{m:02}-{k:02}") } else { format!("{k:02}/{m:02}/{y:04}") }
}
/// O que se digita numa data: 27/12/2026, 27/12, 2026-12-27.
fn read_date(s: &str) -> Option<i64> {
    let n: Vec<i64> = s.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).map(|p| p.parse().unwrap_or(0)).collect();
    let (y, m, d) = match n[..] {
        [y, m, d] if y > 999 => (y, m, d),
        [a, b, y] if lang::english() => (y, a, b),
        [d, m, y] => (y, m, d),
        [a, b] if lang::english() => (civil(time::now().div_euclid(DAY)).0 as i64, a, b),
        [d, m] => (civil(time::now().div_euclid(DAY)).0 as i64, m, d),
        _ => return None,
    };
    let y = if y < 100 { y + 2000 } else { y };
    ((1900..=3000).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= time::month_len(y as i32, m as u32) as i64).then(|| time::day(y as i32, m as u32, d as u32))
}
/// 14:30, 14h30, 1430, 14, 2pm.
fn read_time(s: &str) -> Option<i64> {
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
/// A repetição escrita vira o que a tela mostra: qual, em que dias da semana, e até quando.
fn split_rule(r: &str, zone: &str, start: i64) -> (usize, [bool; 7], Option<i64>) {
    let own = start.div_euclid(DAY);
    let mut days = [false; 7];
    days[weekday(own) as usize] = true;
    let Some(x) = ics::rule(r, zone) else { return (if r.is_empty() { 0 } else { RULES.len() }, days, None) };
    let until = x.until.map(|t| t.div_euclid(DAY));
    let (_, m, k) = civil(own);
    let plain = x.every == 1 && x.count.is_none() && x.pos.is_empty();
    // O Google e o Outlook escrevem também o dia que já se sabe pelo começo.
    let same = (x.mdays.is_empty() || x.mdays == [k as i32]) && (x.months.is_empty() || x.freq == ics::Freq::Year && x.months == [m]);
    let i = match x.freq {
        _ if !plain || !same || x.days.iter().any(|d| d.0 != 0) => RULES.len(),
        ics::Freq::Day if x.days.is_empty() && x.mdays.is_empty() => 1,
        ics::Freq::Week if x.mdays.is_empty() => {
            if !x.days.is_empty() {
                days = [false; 7];
                x.days.iter().for_each(|d| days[d.1 as usize % 7] = true);
            }
            if days == [true, true, true, true, true, false, false] { 3 } else { 2 }
        }
        ics::Freq::Month if x.days.is_empty() => 4,
        ics::Freq::Year if x.days.is_empty() => 5,
        _ => RULES.len(),
    };
    (i, days, until)
}
/// O contrário: os dias só se escrevem quando não são só o do começo.
fn base_rule(i: usize, days: &[bool; 7], start: i64) -> String {
    let own = weekday(start.div_euclid(DAY)) as usize;
    if i != 2 || days.iter().enumerate().all(|(k, on)| *on == (k == own)) || !days.contains(&true) {
        return RULES[i].into();
    }
    let v: Vec<&str> = days.iter().zip(ics::WD).filter(|d| *d.0).map(|d| d.1).collect();
    format!("{};BYDAY={}", RULES[2], v.join(","))
}
/// A primeira vez de verdade: há quem grave um começo que a própria regra não inclui.
fn first(e: &Event) -> i64 {
    if e.rule.is_empty() {
        return e.start;
    }
    let bare = Event { except: vec![], ..e.clone() };
    let at = convert(e.start, &e.zone, "");
    bare.times(at, at + 800 * DAY).first().map_or(e.start, |t| t.2)
}
/// A repetição dita por extenso.
fn say_rule(e: &Event) -> String {
    let (i, days, until) = split_rule(&e.rule, &e.zone, e.start);
    let own = weekday(e.start.div_euclid(DAY)) as usize;
    let s = match ics::rule(&e.rule, &e.zone) {
        _ if i == 2 && days.iter().enumerate().any(|(k, on)| *on != (k == own)) => format!("{}: {}", rule_name(2), (0..7).filter(|k| days[*k]).map(|k| lang::t(DAYS3[k])).collect::<Vec<_>>().join(", ")),
        Some(r) if i == RULES.len() && r.every > 1 => match r.freq {
            ics::Freq::Day => tr!("A cada {} dias", r.every),
            ics::Freq::Week => tr!("A cada {} semanas", r.every),
            ics::Freq::Month => tr!("A cada {} meses", r.every),
            ics::Freq::Year => tr!("A cada {} anos", r.every),
        },
        _ => rule_name(i).into(),
    };
    until.map_or(s.clone(), |u| tr!("{}, até {}", s, date(u)))
}
fn join_rule(base: &str, until: Option<i64>, all: bool, zone: &str) -> String {
    let Some(d) = until.filter(|_| !base.is_empty()) else { return base.into() };
    let (y, m, k) = civil(d);
    if all || zone.is_empty() {
        return format!("{base};UNTIL={y:04}{m:02}{k:02}");
    }
    let t = convert(d * DAY + DAY - 1, zone, "UTC");
    let (y, m, k) = civil(t.div_euclid(DAY));
    format!("{base};UNTIL={y:04}{m:02}{k:02}T{}00Z", clock(t).replace(':', ""))
}
fn rule_name(i: usize) -> &'static str {
    [tr!("Não se repete"), tr!("Todo dia"), tr!("Toda semana"), tr!("De segunda a sexta"), tr!("Todo mês"), tr!("Todo ano"), tr!("Repetição própria")][i.min(6)]
}
fn alert_name(a: Option<i64>) -> String {
    match a {
        None => tr!("Sem aviso").into(),
        Some(0) => tr!("Na hora").into(),
        Some(-540) => tr!("No dia, às 9h").into(),
        Some(900) => tr!("Na véspera, às 9h").into(),
        Some(60) => tr!("1 hora antes").into(),
        Some(1440) => tr!("1 dia antes").into(),
        Some(n) if n > 0 && n % 1440 == 0 => tr!("{} dias antes", n / 1440),
        Some(n) if n > 0 && n % 60 == 0 => tr!("{} horas antes", n / 60),
        Some(n) if n > 0 => tr!("{} min antes", n),
        Some(n) => tr!("{} min depois", -n),
    }
}
fn chance() -> String {
    let mut b = [0u8; 12];
    let _ = unsafe { windows::Win32::Security::Cryptography::BCryptGenRandom(None, &mut b, windows::Win32::Security::Cryptography::BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    b.iter().map(|b| format!("{b:02x}")).collect::<String>() + "@smooth"
}
/// O dia em que a semana começa, como está no Windows.
fn first_day() -> u8 {
    use windows::Win32::Globalization::*;
    let mut b = [0u16; 4];
    let n = unsafe { GetLocaleInfoEx(windows::core::PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut b)) };
    if n > 0 { (b[0].saturating_sub(48) as u8).min(6) } else { 6 }
}
/// Endereços no meio de um texto, em unidades de UTF-16.
fn links(s: &str) -> Vec<(usize, usize, String)> {
    let mut v = vec![];
    let mut at = 0;
    while let Some(i) = s[at..].find("https://").map(|i| i + at) {
        let end = s[i..].find(|c: char| c.is_whitespace() || "<>\"“”".contains(c)).map_or(s.len(), |n| i + n);
        let url = s[i..end].trim_end_matches(['.', ',', ';', ')', '!', '?']);
        if url.len() > 9 {
            let a = s[..i].encode_utf16().count();
            v.push((a, a + url.encode_utf16().count(), url.to_string()));
        }
        at = end;
    }
    v
}
/// Reparte os que se cruzam em colunas: para cada um, a sua e quantas há.
fn columns(v: &[(i64, i64)]) -> Vec<(usize, usize)> {
    let mut order: Vec<usize> = (0..v.len()).collect();
    order.sort_by_key(|i| (v[*i].0, -v[*i].1));
    let mut out = vec![(0, 1); v.len()];
    let (mut group, mut ends, mut last): (Vec<usize>, Vec<i64>, i64) = (vec![], vec![], i64::MIN);
    let close = |group: &mut Vec<usize>, ends: &mut Vec<i64>, out: &mut Vec<(usize, usize)>| {
        group.drain(..).for_each(|i| out[i].1 = ends.len().max(1));
        ends.clear();
    };
    for i in order {
        let (a, b) = v[i];
        if a >= last {
            close(&mut group, &mut ends, &mut out);
        }
        let c = ends.iter().position(|e| *e <= a).unwrap_or(ends.len());
        if c == ends.len() { ends.push(b) } else { ends[c] = b }
        out[i].0 = c;
        group.push(i);
        last = last.max(b);
    }
    close(&mut group, &mut ends, &mut out);
    out
}
/// Em que linha fica cada faixa, para que as de vários dias não se partam.
fn lanes(v: &[(i64, i64)]) -> Vec<usize> {
    let mut used: Vec<Vec<(i64, i64)>> = vec![];
    v.iter().map(|(a, b)| {
        let i = used.iter().position(|l| l.iter().all(|(x, y)| y < a || x > b)).unwrap_or(used.len());
        if i == used.len() {
            used.push(vec![]);
        }
        used[i].push((*a, *b));
        i
    })
    .collect()
}

/// A agenda desta pessoa. A de antes de abrir fica ao lado, e uma que não se entende nunca é gravada por cima.
fn load(dir: &Path) -> Vec<Event> {
    let at = dir.join("agenda.ics");
    let Ok(b) = std::fs::read(&at) else { return vec![] };
    let text = String::from_utf8_lossy(&b);
    let v = ics::read(&text).1;
    if !v.is_empty() {
        let _ = std::fs::copy(&at, dir.join("agenda.antes.ics"));
    } else if !b.is_empty() && text.trim() != ics::write(&[]).trim() {
        let _ = std::fs::copy(&at, dir.join(format!("agenda.ilegivel-{}.ics", time::now())));
    }
    v
}
/// Os avisos que vencem depois de `from`, até `now`.
fn due(cals: &[Cal], from: i64, now: i64) -> Vec<Shown> {
    let mut v = vec![];
    for (cal, c) in cals.iter().enumerate().filter(|c| c.1.on) {
        for (ev, e) in c.events.iter().enumerate() {
            let Some(n) = e.alert else { continue };
            v.extend(e.times(from + n, now + n + 1).into_iter().filter(|t| t.0 - n > from && t.0 - n <= now).map(|(a, b, key)| Shown { cal, ev, a, b, key, all: e.all }));
        }
    }
    v
}

impl Agenda {
    fn s(&self, i: usize) -> String {
        self.fields[i].string()
    }
    fn set(&mut self, i: usize, s: &str) {
        self.fields[i] = Field::new(s);
    }
    fn mine(&self) -> &Vec<Event> {
        &self.cals[0].events
    }
    fn of(&self, s: &Shown) -> Option<&Event> {
        self.cals.get(s.cal)?.events.get(s.ev)
    }
    fn color(&self, s: &Shown) -> Color {
        let c = self.of(s).and_then(|e| e.color).unwrap_or(self.cals[s.cal].color);
        rgb(COLORS[c as usize % 8])
    }
    fn week(&self, d: i64) -> i64 {
        d - (weekday(d) as i64 - self.first as i64).rem_euclid(7)
    }
    /// O primeiro dia à vista, e quantos são.
    fn range(&self) -> (i64, i64) {
        match self.view {
            View::Day => (self.day, 1),
            View::Week => (self.week(self.day), 7),
            View::Month => {
                let (y, m, _) = civil(self.day);
                let a = self.week(time::day(y, m, 1));
                (a, (time::day(y, m, 1) + time::month_len(y, m) as i64 - a + 6) / 7 * 7)
            }
        }
    }
    fn times(&self, from: i64, to: i64) -> Vec<Shown> {
        let mut v = vec![];
        for (cal, c) in self.cals.iter().enumerate().filter(|c| c.1.on) {
            for (ev, e) in c.events.iter().enumerate() {
                v.extend(e.times(from, to).into_iter().map(|(a, b, key)| Shown { cal, ev, a, b, key, all: e.all }));
            }
        }
        v.sort_by_key(|s| (!s.wide(), s.days().0, std::cmp::Reverse(s.days().1), s.a, s.cal, s.ev));
        v
    }
    fn fill(&mut self) {
        if self.made == Some((self.view, self.day)) {
            return;
        }
        let (a, n) = self.range();
        self.shown = self.times(a * DAY, (a + n) * DAY);
        let (y, m, _) = civil(self.day);
        let w = self.week(time::day(y, m, 1));
        self.busy = self.times(w * DAY, (w + 42) * DAY).iter().flat_map(|s| (s.days().0.max(w)..=s.days().1.min(w + 41)).collect::<Vec<_>>()).collect();
        self.made = Some((self.view, self.day));
        // Quem estava aberto pode ter mudado de lugar na lista.
        if let Some(o) = self.one {
            if self.of(&o).is_none() {
                self.one = None;
            }
        }
    }
    fn stale(&mut self, d: &mut Desk<Self>) {
        self.made = None;
        d.paint();
    }
    fn go(&mut self, d: &mut Desk<Self>, day: i64) {
        self.day = day;
        self.stale(d);
    }

    fn file(&self) -> PathBuf {
        self.dir.join("agenda.ics")
    }
    /// Guarda como estava, muda, e grava.
    fn change(&mut self, d: &mut Desk<Self>, go: impl FnOnce(&mut Vec<Event>)) {
        let was = self.mine().clone();
        go(&mut self.cals[0].events);
        if lock::swap(&self.file(), ics::write(self.mine()).as_bytes()) {
            self.past.push(was);
            if self.past.len() > 30 {
                self.past.remove(0);
            }
        } else {
            self.cals[0].events = was;
            d.say(tr!("Não foi possível gravar a agenda"));
        }
        (self.one, self.focus, self.panel) = (None, FIELDS, if self.panel == Panel::Found { Panel::Found } else { Panel::None });
        self.look();
        self.stale(d);
    }
    fn undo(&mut self, d: &mut Desk<Self>) {
        let Some(v) = self.past.pop() else { return };
        if lock::swap(&self.file(), ics::write(&v).as_bytes()) {
            self.cals[0].events = v;
            d.say(tr!("Desfeito"));
        }
        (self.one, self.panel) = (None, Panel::None);
        self.stale(d);
    }
    fn save_web(&self) -> bool {
        let mut p = Pack::default();
        for c in &self.cals {
            if let Kind::Web(u) = &c.kind {
                p.put(u).put(&c.name).num(c.color as u32).num(c.on as u32).put(ics::write(&c.events));
            }
        }
        lock::save(&self.dir.join("assinaturas.bin"), SALT, &p.0)
    }
    fn fetch(&self, d: &Desk<Self>, urls: Vec<String>) {
        // Nos testes a internet é um arquivo ao lado.
        let local = cfg!(debug_assertions).then(|| self.dir.join("internet.ics"));
        let (tx, bell) = (self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            for u in urls {
                let b = match &local {
                    Some(p) => std::fs::read(p).ok(),
                    None => net::fetch(&u, 24 << 20, |_| true).ok(),
                };
                let t = b.map(|b| String::from_utf8_lossy(&b).into_owned()).filter(|t| t.trim_start_matches('\u{feff}').trim_start().get(..15).is_some_and(|s| s.eq_ignore_ascii_case("BEGIN:VCALENDAR")));
                let _ = tx.send((u, t));
                bell();
            }
        });
    }
    fn refresh(&self, d: &Desk<Self>) {
        let v: Vec<String> = self.cals.iter().filter_map(|c| if let Kind::Web(u) = &c.kind { Some(u.clone()) } else { None }).collect();
        if !v.is_empty() {
            self.fetch(d, v);
        }
    }
    fn heard(&mut self, d: &mut Desk<Self>, url: String, text: Option<String>) {
        if let Some(i) = self.cals.iter().position(|c| c.kind == Kind::Web(url.clone())) {
            self.cals[i].bad = text.is_none();
            if let Some(t) = text {
                let v = ics::read(&t).1;
                if v != self.cals[i].events {
                    self.cals[i].events = v;
                    self.save_web();
                    // O que se vê desta agenda pode não existir mais.
                    if self.one.is_some_and(|o| o.cal == i) {
                        (self.one, self.panel) = (None, Panel::None);
                    }
                    self.look();
                    self.stale(d);
                }
            }
        } else if std::mem::take(&mut self.joining) {
            match text {
                Some(t) => {
                    let (own, events) = ics::read(&t);
                    let typed = self.s(NAME).trim().to_string();
                    let name = if !typed.is_empty() { typed } else if !own.is_empty() { own } else { tr!("Agenda").into() };
                    let n = self.cals.len();
                    self.cals.push(Cal { kind: Kind::Web(url), name, color: [2, 4, 3, 5, 6][n % 5], on: true, events, bad: false });
                    self.save_web();
                    self.panel = Panel::None;
                    d.say(tr!("Agenda assinada"));
                }
                None => self.wrong = tr!("Este endereço não trouxe um calendário. Confira se ele termina em .ics.").into(),
            }
            self.stale(d);
        }
        d.paint();
    }

    fn open(&mut self, s: Shown) {
        self.one = Some(s);
        self.panel = Panel::Event;
        let note = self.of(&s).map(|e| e.note.clone()).unwrap_or_default();
        // O Google às vezes manda a anotação com marcas de página.
        let note = if note.contains("<br>") || note.contains("</") { strip(&note) } else { note };
        self.links = links(&note);
        self.read = Area::page(vec![], self.links.iter().map(|l| (l.0, l.1)).collect());
        self.note = Field::new(&note);
        self.note.mark(0, 0);
    }
    fn link(&self) -> Option<String> {
        let e = self.of(self.one.as_ref()?)?;
        links(&e.place).into_iter().next().map(|l| l.2).or_else(|| {
            // Numa anotação, só o que tem jeito de reunião merece um botão.
            self.links.iter().map(|l| l.2.clone()).find(|u| ["meet.google.com", "zoom.us", "teams.microsoft.com", "teams.live.com", "whereby.com", "meet.jit.si"].iter().any(|h| host(u).ends_with(h)))
        })
    }
    fn begin(&mut self, a: i64, b: i64, all: bool) {
        for i in TITLE..=NOTE {
            self.set(i, "");
        }
        self.form = Form { all, was: a, alert: if all { None } else { Some(10) }, ..Default::default() };
        self.put_times(a, b);
        (self.panel, self.one, self.focus, self.wrong, self.text) = (Panel::Form, None, TITLE, String::new(), Area::default());
    }
    fn put_times(&mut self, a: i64, b: i64) {
        self.form.start = a;
        let last = if self.form.all { (b - 1).max(a) } else { b };
        self.set(D1, &date(a.div_euclid(DAY)));
        self.set(D2, &date(last.div_euclid(DAY)));
        // Um dia inteiro que vira hora marcada começa às 9.
        let hour = |t: i64| if self.form.all { String::new() } else { clock(t) };
        let (x, y) = (hour(a), hour(b));
        self.set(T1, &x);
        self.set(T2, &y);
    }
    /// O que a tela diz, no relógio daqui; ou qual campo não se entende.
    fn read_times(&self) -> std::result::Result<(i64, i64), usize> {
        let (d1, d2) = (read_date(&self.s(D1)).ok_or(D1)?, read_date(&self.s(D2)).ok_or(D2)?);
        if self.form.all {
            return if d2 < d1 { Err(D2) } else { Ok((d1 * DAY, (d2 + 1) * DAY)) };
        }
        let (a, b) = (d1 * DAY + read_time(&self.s(T1)).ok_or(T1)?, d2 * DAY + read_time(&self.s(T2)).ok_or(T2)?);
        if b < a { Err(if d2 < d1 { D2 } else { T2 }) } else { Ok((a, b)) }
    }
    fn edit(&mut self, only: bool) {
        let Some((s, e)) = self.one.and_then(|s| Some((s, self.of(&s)?.clone()))) else { return };
        let (rule, mut days, until) = split_rule(&e.rule, &e.zone, e.start);
        // Só o dia do próprio evento não se marca: assim, mudar a data muda o dia.
        if rule != 2 || days.iter().enumerate().all(|(k, on)| *on == (k == weekday(s.a.div_euclid(DAY)) as usize)) {
            days = [false; 7];
        }
        for (i, v) in [(TITLE, &e.title), (PLACE, &e.place), (NOTE, &e.note)] {
            self.set(i, v);
        }
        self.set(UNTIL, &until.map(date).unwrap_or_default());
        self.fields[NOTE].mark(0, 0);
        self.form = Form { ev: Some(s.ev), only: only.then_some(s.key), was: s.a, all: e.all, rule: if only { 0 } else { rule }, days, odd: if rule == RULES.len() { e.rule.clone() } else { String::new() }, alert: e.alert, color: e.color, ..Default::default() };
        self.put_times(s.a, s.b);
        (self.panel, self.focus, self.wrong, self.text) = (Panel::Form, TITLE, String::new(), Area::default());
    }
    fn save(&mut self, d: &mut Desk<Self>) {
        let (a, b) = match self.read_times() {
            Ok(t) => t,
            Err(i) => {
                self.focus = i;
                self.fields[i].mark_all();
                self.wrong = match i {
                    D1 | D2 if read_date(&self.s(i)).is_none() => tr!("Esta data não existe"),
                    T1 | T2 if read_time(&self.s(i)).is_none() => tr!("Escreva a hora como 14:30"),
                    _ => tr!("O fim vem antes do começo"),
                }
                .into();
                return;
            }
        };
        let until = self.s(UNTIL);
        let until = if until.trim().is_empty() || self.form.rule == 0 { None } else { Some(read_date(&until)) };
        if until.is_some_and(|u| u.is_none_or(|u| u < a.div_euclid(DAY))) {
            (self.focus, self.wrong) = (UNTIL, tr!("O último dia não vale").into());
            return;
        }
        let old = self.form.ev.and_then(|i| self.mine().get(i)).cloned();
        let all = self.form.all;
        // Um evento de outro fuso continua no dele; os novos levam o daqui, para outros programas entenderem.
        let zone = if all { String::new() } else { old.as_ref().filter(|e| !e.all).map_or_else(time::mine, |e| e.zone.clone()) };
        let here = |t: i64| if all { t } else { convert(t, "", &zone) };
        let title = self.s(TITLE).trim().to_string();
        let mut e = Event {
            uid: old.as_ref().map_or_else(chance, |e| e.uid.clone()),
            title: if title.is_empty() { tr!("Sem título").into() } else { title },
            place: self.s(PLACE).trim().into(),
            note: self.s(NOTE).trim_end().into(),
            start: here(a),
            len: b - a,
            all,
            zone,
            alert: self.form.alert,
            color: self.form.color,
            ..Default::default()
        };
        let (ev, only, was) = (self.form.ev, self.form.only, self.form.was);
        let (which, mut days, odd) = (self.form.rule, self.form.days, self.form.odd.clone());
        if !days.contains(&true) {
            days[weekday(a.div_euclid(DAY)) as usize] = true;
        }
        // A regra se escreve depois que se sabe o primeiro começo.
        let rule = |e: &mut Event| {
            e.rule = if which < RULES.len() { join_rule(&base_rule(which, &days, e.start), until.flatten(), all, &e.zone) } else { odd.clone() };
            e.start = first(e);
        };
        self.change(d, |v| match (ev, old, only) {
            (Some(i), Some(_), Some(key)) => {
                v[i].except.push(key);
                e.over = Some(convert(key, &v[i].zone, &e.zone));
                v.push(e);
            }
            (Some(i), Some(o), None) => {
                e.over = o.over;
                if !o.rule.is_empty() && o.over.is_none() {
                    // Mudar a terceira vez para uma hora depois muda todas para uma hora depois.
                    let by = if o.all == all { a - was } else { a.div_euclid(DAY) * DAY - was.div_euclid(DAY) * DAY };
                    let o = Event { start: first(&o), ..o };
                    let base = if o.all == all { o.start } else if all { o.start.div_euclid(DAY) * DAY } else { o.start + a.rem_euclid(DAY) };
                    e.start = base + by;
                    let shift = e.start - o.start;
                    rule(&mut e);
                    if !e.rule.is_empty() {
                        e.except = o.except.iter().map(|t| t + shift).collect();
                        for x in v.iter_mut().filter(|x| x.uid == o.uid && x.over.is_some()) {
                            x.over = x.over.map(|t| t + shift);
                        }
                    }
                } else if o.over.is_none() {
                    rule(&mut e);
                }
                v[i] = e;
            }
            _ => {
                rule(&mut e);
                v.push(e)
            }
        });
        self.day = a.div_euclid(DAY);
        d.say(tr!("Guardado"));
        self.stale(d);
    }
    fn erase(&mut self, d: &mut Desk<Self>, all: bool) {
        let Some(s) = self.one.filter(|s| s.cal == 0) else { return };
        self.change(d, |v| {
            let uid = v[s.ev].uid.clone();
            if all {
                v.retain(|e| e.uid != uid || uid.is_empty());
            } else if v[s.ev].rule.is_empty() {
                v.remove(s.ev);
            } else {
                v[s.ev].except.push(s.key);
            }
        });
        d.say(tr!("Apagado. Ctrl+Z traz de volta"));
    }
    /// Arrastou para outra hora: se ele se repete, muda só esta vez.
    fn shift(&mut self, d: &mut Desk<Self>, s: Shown, by: i64, end: bool) {
        if by == 0 {
            return;
        }
        if s.cal != 0 {
            d.say(tr!("Esta agenda é só para ver"));
            return;
        }
        self.change(d, |v| {
            let mut e = v[s.ev].clone();
            let again = !e.rule.is_empty();
            if again {
                v[s.ev].except.push(s.key);
                (e.over, e.start) = (Some(s.key), s.key);
                (e.rule, e.except) = (String::new(), vec![]);
            }
            if end { e.len = (e.len + by).max(15) } else { e.start = if e.all { e.start + by } else { convert(s.a + by, "", &e.zone) } }
            if again { v.push(e) } else { v[s.ev] = e }
        });
        if !end {
            let t = s.a + by;
            d.say(if s.all { tr!("Mudou para {}", long(t.div_euclid(DAY))) } else { tr!("Mudou para {}, {}", long(t.div_euclid(DAY)), clock(t)) });
        }
    }
    fn look(&mut self) {
        let q = files::plain(self.s(FIND).trim());
        if q.is_empty() {
            self.found.clear();
            if self.panel == Panel::Found {
                self.panel = Panel::None;
            }
            return;
        }
        let now = time::now();
        let mut v: Vec<Shown> = self.times(now - 400 * DAY, now + 800 * DAY).into_iter().filter(|s| self.of(s).is_some_and(|e| files::plain(&format!("{} {} {}", e.title, e.place, e.note)).contains(&q))).collect();
        // Primeiro o que ainda vem, do mais perto; depois o que passou. De cada repetição, uma vez só.
        v.sort_by_key(|s| if s.b >= now { (0, s.a) } else { (1, -s.a) });
        let mut seen = HashSet::new();
        v.retain(|s| seen.insert((s.cal, s.ev)));
        v.truncate(60);
        self.found = v;
        self.panel = Panel::Found;
    }

    fn remind(&mut self, d: &mut Desk<Self>) {
        let now = time::now();
        // Depois de dormir, o que passou há pouco ainda avisa.
        let from = if now < self.last { now - 1 } else { self.last.max(now - 120) };
        if now == self.last {
            return;
        }
        self.last = now;
        for s in due(&self.cals, from, now) {
            let Some(e) = self.of(&s) else { continue };
            let day = match s.a.div_euclid(DAY) - now.div_euclid(DAY) {
                0 => tr!("Hoje").to_string(),
                1 => tr!("Amanhã").to_string(),
                _ => long(s.a.div_euclid(DAY)),
            };
            let when = if s.all { day } else { format!("{day}, {}", clock(s.a)) };
            let (title, text) = (e.title.clone(), if e.place.is_empty() { when } else { format!("{when}\n{}", e.place) });
            win::tray(d.hwnd, Some(tr!("Calendário")));
            self.tray = true;
            win::note(d.hwnd, &title, &text);
            d.say(format!("{title} · {}", text.replace('\n', " · ")));
            self.called = Some(s);
        }
        // A linha de agora anda, e à meia-noite o dia muda.
        d.paint();
    }
    /// Há algo para avisar, mesmo com a janela fechada.
    fn needed(&self) -> bool {
        let now = time::now();
        self.cals.iter().filter(|c| c.on).any(|c| c.events.iter().any(|e| e.alert.is_some_and(|n| !e.times(now + n, now + n + 370 * DAY).is_empty())))
    }
    fn show(&mut self, d: &mut Desk<Self>) {
        win::show(d.hwnd);
        if std::mem::take(&mut self.tray) {
            win::tray(d.hwnd, None);
        }
        d.paint();
    }
    fn receive(&mut self, d: &mut Desk<Self>, p: &Path) -> Result<()> {
        let v = std::fs::read(p).ok().filter(|b| b.len() < 24 << 20).map(|b| ics::read(&String::from_utf8_lossy(&b)).1).unwrap_or_default();
        let Some(e) = v.first() else {
            d.say(tr!("Não há eventos neste arquivo"));
            return Ok(());
        };
        let when = if e.all { long(e.start.div_euclid(DAY)) } else { let t = convert(e.start, &e.zone, ""); format!("{}, {}", long(t.div_euclid(DAY)), clock(t)) };
        let (t, s) = if v.len() == 1 { (tr!("Pôr na sua agenda?").to_string(), format!("{}\n{when}", e.title)) } else { (tr!("Pôr {} eventos na sua agenda?", v.len()), tr!("Os que já estiverem nela são atualizados.").to_string()) };
        self.bring = v;
        d.ask(t, s, vec![Reply { text: tr!("Pôr na agenda"), tone: Tone::Accent, act: Some(Act::Bring) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }])
    }

    fn side(&self, (_, h): (f32, f32)) -> Rect {
        rect(PAD, BAR + 4.0, SIDE, h - BAR - 4.0 - PAD)
    }
    fn side_panel(&self, (w, h): (f32, f32)) -> Rect {
        rect(w - PAD - PANEL, BAR + 4.0, PANEL, h - BAR - 4.0 - PAD)
    }
    fn main(&self, (w, h): (f32, f32)) -> Rect {
        let x = PAD + SIDE + 14.0;
        rect(x, BAR + 4.0, w - x - PAD - if self.panel == Panel::None { 0.0 } else { PANEL + 12.0 }, h - BAR - 4.0 - PAD)
    }
    /// As faixas de cima do dia e da semana.
    fn strip(&self) -> usize {
        let v: Vec<_> = self.shown.iter().filter(|s| s.wide()).map(|s| s.days()).collect();
        lanes(&v).into_iter().max().map_or(0, |n| n + 1).min(4)
    }
    fn head(&self) -> f32 {
        44.0 + 46.0 + if self.strip() > 0 { self.strip() as f32 * BARH + 6.0 } else { 0.0 }
    }
    fn name(&self) -> String {
        let (y, m, k) = civil(self.day);
        let en = lang::english();
        match self.view {
            View::Day => long(self.day),
            View::Month => if en { format!("{} {y}", month(m)) } else { format!("{} de {y}", month(m)) },
            View::Week => {
                let a = self.range().0;
                let ((y1, m1, d1), (y2, m2, d2)) = (civil(a), civil(a + 6));
                let _ = k;
                match (en, m1 == m2) {
                    (true, true) => format!("{} {d1} – {d2}, {y2}", month(m1)),
                    (true, false) => format!("{} {d1}{} – {} {d2}, {y2}", mon(m1), if y1 == y2 { String::new() } else { format!(", {y1}") }, mon(m2)),
                    (_, true) => format!("{d1} a {d2} de {} de {y2}", month(m1)),
                    _ => format!("{d1} de {}{} a {d2} de {} de {y2}", mon(m1), if y1 == y2 { String::new() } else { format!(" de {y1}") }, mon(m2)),
                }
            }
        }
    }
    fn chip(&self, p: &mut Painter, pal: &smooth_shapes::color::Palette, r: Rect, s: &Shown, first: bool, now: i64) {
        let c = self.color(s);
        let on = self.one == Some(*s);
        let old = s.b <= now;
        p.fill(r, 6.0, c.alpha(if on { 0.55 } else if old { 0.14 } else { 0.28 }));
        if first {
            p.fill(rect(r.x, r.y + 3.0, 3.0, r.h - 6.0), 1.5, c);
        }
        let t = self.of(s).map_or("", |e| &e.title);
        p.text(t, rect(r.x + 9.0, r.y, r.w - 14.0, r.h), style(12.0, 550, if old && !on { pal.dim } else { pal.text }, Align::Left));
    }
    fn draw_month(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let (a, n) = self.range();
        let (now, today) = (time::now(), time::now().div_euclid(DAY));
        let (w, top) = (c.w / 7.0, c.y + 44.0 + 24.0);
        let rows = n / 7;
        let h = (c.bottom() - top) / rows as f32;
        for i in 0..7 {
            p.text(lang::t(DAYS3[weekday(a + i) as usize]), rect(c.x + i as f32 * w + 8.0, c.y + 44.0, w - 10.0, 20.0), style(12.0, 550, pal.dim, Align::Left));
        }
        let (_, m, _) = civil(self.day);
        let room = (((h - 34.0) / BARH).floor() as usize).max(1);
        for k in 0..rows {
            let w0 = a + k * 7;
            let y = top + k as f32 * h;
            for i in 0..7 {
                let d = w0 + i;
                let r = rect(c.x + i as f32 * w + 2.0, y + 2.0, w - 4.0, h - 4.0);
                let (_, dm, dd) = civil(d);
                p.fill(r, 11.0, if d == self.day { pal.raised.alpha(pal.raised.a * 0.7) } else if dm == m { pal.card } else { pal.card.alpha(pal.card.a * 0.35) });
                if d == self.day {
                    p.stroke(r, 11.0, 1.3, pal.accent.alpha(0.7));
                }
                ui.still(r, Act::Cell(d));
                if d == today {
                    p.circle(r.x + 16.0, r.y + 15.0, 11.5, pal.accent);
                }
                p.text(&dd.to_string(), rect(r.x + 4.0, r.y + 4.0, 24.0, 22.0), style(12.5, if d == today { 700 } else { 550 }, if d == today { pal.on_accent } else if dm == m { pal.text } else { pal.faint }, Align::Center));
                ui.round(rect(r.x + 4.0, r.y + 3.0, 24.0, 24.0), 12.0, Act::Day(d));
            }
            let v: Vec<(usize, i64, i64)> = self.shown.iter().enumerate().map(|(i, s)| (i, s.days())).filter(|(_, d)| d.1 >= w0 && d.0 < w0 + 7).map(|(i, d)| (i, d.0.max(w0), d.1.min(w0 + 6))).collect();
            let l = lanes(&v.iter().map(|x| (x.1, x.2)).collect::<Vec<_>>());
            // Onde não cabem todos, a última linha diz quantos faltam.
            let full: Vec<bool> = (0..7).map(|i| v.iter().zip(&l).any(|(x, l)| *l >= room && x.1 <= w0 + i && x.2 >= w0 + i)).collect();
            let mut left = [0; 7];
            for ((i, d1, d2), lane) in v.iter().zip(&l) {
                let span = (*d1 - w0) as usize..=(*d2 - w0) as usize;
                if *lane >= room || *lane + 1 == room && span.clone().any(|i| full[i]) {
                    span.for_each(|i| left[i] += 1);
                    continue;
                }
                let s = self.shown[*i];
                let r = rect(c.x + (*d1 - w0) as f32 * w + 6.0, y + 31.0 + *lane as f32 * BARH, (*d2 - *d1 + 1) as f32 * w - 12.0, BARH - 3.0);
                if s.wide() {
                    self.chip(p, &pal, r, &s, s.days().0 >= w0, now);
                } else {
                    if self.one == Some(s) {
                        p.fill(r, 6.0, self.color(&s).alpha(0.4));
                    }
                    let old = s.b <= now;
                    p.circle(r.x + 7.0, r.cy(), 3.5, self.color(&s).alpha(if old { 0.55 } else { 1.0 }));
                    let wide = w > 118.0;
                    if wide {
                        p.text(&clock(s.a), rect(r.x + 16.0, r.y, 38.0, r.h), style(11.5, 500, pal.dim, Align::Left));
                    }
                    let x = r.x + if wide { 53.0 } else { 16.0 };
                    p.text(self.of(&s).map_or("", |e| &e.title), rect(x, r.y, r.right() - x - 3.0, r.h), style(12.0, 500, if old { pal.dim } else { pal.text }, Align::Left));
                }
                ui.round(r, 6.0, Act::Show(*i));
            }
            for (i, n) in left.iter().enumerate().filter(|x| *x.1 > 0) {
                let r = rect(c.x + i as f32 * w + 6.0, y + 31.0 + (room - 1) as f32 * BARH, w - 12.0, BARH - 3.0);
                p.text(&tr!("e mais {}", n), rect(r.x + 7.0, r.y, r.w - 8.0, r.h), style(11.5, 550, pal.dim, Align::Left));
                ui.round(r, 6.0, Act::Day(w0 + i as i64));
            }
        }
    }
    fn draw_days(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let (a, n) = self.range();
        let (now, today) = (time::now(), time::now().div_euclid(DAY));
        // A barra de rolagem fica à direita da grade.
        let w = (c.w - EDGE - 10.0) / n as f32;
        for i in 0..n {
            let d = a + i;
            let x = c.x + EDGE + i as f32 * w;
            let k = civil(d).2.to_string();
            let name = lang::t(if n == 1 { DAYS } else { DAYS3 }[weekday(d) as usize]);
            p.text(name, rect(x + 6.0, c.y + 44.0, w - 8.0, 16.0), style(11.5, 550, if d == today { pal.accent } else { pal.dim }, Align::Left));
            let r = rect(x + 2.0, c.y + 60.0, 30.0, 26.0);
            if d == today {
                p.fill(r, 13.0, pal.accent);
            }
            p.text(&k, r, style(15.0, 650, if d == today { pal.on_accent } else { pal.text }, Align::Center));
            if n > 1 {
                ui.round(rect(x + 2.0, c.y + 44.0, w - 4.0, 44.0), 10.0, Act::Day(d));
            }
        }
        let v: Vec<(usize, (i64, i64))> = self.shown.iter().enumerate().filter(|s| s.1.wide()).map(|(i, s)| (i, s.days())).collect();
        let l = lanes(&v.iter().map(|x| x.1).collect::<Vec<_>>());
        for ((i, (d1, d2)), lane) in v.iter().zip(&l).filter(|x| *x.1 < 4) {
            let (d1, d2) = ((*d1).max(a), (*d2).min(a + n - 1));
            let r = rect(c.x + EDGE + (d1 - a) as f32 * w + 2.0, c.y + 90.0 + *lane as f32 * BARH, (d2 - d1 + 1) as f32 * w - 4.0, BARH - 3.0);
            let s = self.shown[*i];
            self.chip(p, &pal, r, &s, s.days().0 >= a, now);
            ui.round(r, 6.0, Act::Show(*i));
        }
        p.fill(rect(c.x, c.y + self.head() - 1.0, c.w, 1.0), 0.0, pal.line);
    }
    fn draw_side(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let c = self.side(ui.size);
        ui.button(p, rect(c.x, c.y, c.w, 40.0), tr!("Novo evento"), Tone::Accent, Act::New);
        let f = self.fields[FIND].clone();
        self.left[FIND] = ui.field(p, rect(c.x, c.y + 48.0, c.w, 38.0), '\u{E721}', tr!("Buscar"), &f, self.focus == FIND, Act::Field(FIND));
        let (y, m, _) = civil(self.day);
        let top = c.y + 100.0;
        p.text(&if lang::english() { format!("{} {y}", month(m)) } else { format!("{} de {y}", month(m)) }, rect(c.x + 6.0, top, c.w - 70.0, 24.0), style(13.0, 650, pal.text, Align::Left));
        ui.icon(p, rect(c.right() - 58.0, top - 2.0, 28.0, 28.0), '\u{E76B}', false, tr!("Mês anterior"), Act::Mini(time::add_months(self.day, -1)));
        ui.icon(p, rect(c.right() - 28.0, top - 2.0, 28.0, 28.0), '\u{E76C}', false, tr!("Mês seguinte"), Act::Mini(time::add_months(self.day, 1)));
        let a = self.week(time::day(y, m, 1));
        let (cw, ch) = (c.w / 7.0, 27.0);
        let today = time::now().div_euclid(DAY);
        for i in 0..7 {
            let s: String = lang::t(DAYS3[weekday(a + i) as usize]).chars().take(1).flat_map(|c| c.to_uppercase()).collect();
            p.text(&s, rect(c.x + i as f32 * cw, top + 28.0, cw, 18.0), style(11.0, 550, pal.faint, Align::Center));
        }
        for i in 0..42 {
            let d = a + i;
            let r = rect(c.x + (i % 7) as f32 * cw, top + 48.0 + (i / 7) as f32 * ch, cw, ch);
            let (_, dm, k) = civil(d);
            let q = rect(r.cx() - 12.5, r.cy() - 12.5, 25.0, 25.0);
            if d == today {
                p.circle(q.cx(), q.cy(), 12.0, pal.accent);
            } else if d == self.day {
                p.circle(q.cx(), q.cy(), 12.0, pal.raised);
            }
            p.text(&k.to_string(), q, style(11.5, if d == today { 700 } else { 500 }, if d == today { pal.on_accent } else if dm == m { pal.text } else { pal.faint }, Align::Center));
            if self.busy.contains(&d) && d != today {
                p.circle(q.cx(), q.bottom() - 1.0, 1.5, pal.accent.alpha(if dm == m { 1.0 } else { 0.4 }));
            }
            ui.round(q, 12.5, Act::Mini(d));
        }
        let mut y = top + 48.0 + 6.0 * ch + 14.0;
        p.text(tr!("Agendas"), rect(c.x + 6.0, y, c.w, 20.0), style(12.0, 600, pal.dim, Align::Left));
        y += 24.0;
        for (i, k) in self.cals.iter().enumerate() {
            if y + 30.0 > c.bottom() - 44.0 {
                break;
            }
            let r = rect(c.x, y, c.w, 30.0);
            let col = rgb(COLORS[k.color as usize % 8]);
            let b = rect(r.x + 8.0, r.y + 7.0, 16.0, 16.0);
            if k.on {
                p.fill(b, 5.0, col);
                p.icon('\u{E73E}', b, 10.0, Color::WHITE);
            } else {
                p.stroke(b, 5.0, 1.5, col);
            }
            let web = matches!(k.kind, Kind::Web(_));
            p.text(&k.name, rect(r.x + 34.0, r.y, r.w - 40.0 - if web { 28.0 } else { 0.0 }, r.h), style(13.0, 500, if k.bad { pal.warn } else if k.on { pal.text } else { pal.dim }, Align::Left));
            ui.hit(rect(r.x, r.y, r.w - if web { 32.0 } else { 0.0 }, r.h), Act::Toggle(i));
            if web {
                ui.icon(p, rect(r.right() - 30.0, r.y + 1.0, 28.0, 28.0), '\u{E711}', false, tr!("Deixar de assinar"), Act::Leave(i));
            }
            y += 32.0;
        }
        ui.button(p, rect(c.x, c.bottom() - 36.0, c.w, 36.0), tr!("Assinar uma agenda"), Tone::Plain, Act::Subscribe);
    }
    fn draw_event(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let Some((s, e)) = self.one.and_then(|s| Some((s, self.of(&s)?.clone()))) else { return };
        let x = c.x + 18.0;
        let w = c.w - 36.0;
        p.fill(rect(x, c.y + 20.0, 14.0, 14.0), 5.0, self.color(&s));
        p.text(&self.cals[s.cal].name, rect(x + 22.0, c.y + 17.0, w - 60.0, 20.0), style(12.0, 500, pal.dim, Align::Left));
        ui.icon(p, rect(c.right() - 44.0, c.y + 11.0, 32.0, 32.0), '\u{E711}', false, tr!("Fechar"), Act::Close);
        let mut y = c.y + 48.0;
        let h = p.height(&e.title, 19.0, 700, w).ceil().min(104.0) + 2.0;
        p.text(&e.title, rect(x, y, w, h), TextStyle { wrap: true, ..style(19.0, 700, pal.text, Align::Left) });
        y += h + 10.0;
        let (a, b) = (s.a.div_euclid(DAY), if s.all { (s.b - 1).div_euclid(DAY) } else { s.b.div_euclid(DAY) });
        let when = match (s.all, a == b) {
            (true, true) => long(a),
            (true, false) => tr!("{} até {}", long(a), long(b)),
            (_, true) if s.a == s.b => tr!("{}, às {}", long(a), clock(s.a)),
            (_, true) => tr!("{}, das {} às {}", long(a), clock(s.a), clock(s.b)),
            _ => tr!("{}, {} até {}, {}", long(a), clock(s.a), long(b), clock(s.b)),
        };
        let mut row = |p: &Painter, icon: char, t: &str| {
            let h = p.height(t, 13.0, 450, w - 28.0).ceil().min(76.0) + 2.0;
            p.icon(icon, rect(x - 2.0, y, 20.0, 18.0), 13.5, pal.dim);
            p.text(t, rect(x + 28.0, y, w - 28.0, h), TextStyle { wrap: true, ..style(13.0, 450, pal.text, Align::Left) });
            y += h + 9.0;
        };
        row(p, '\u{E823}', &when);
        if !e.rule.is_empty() || e.over.is_some() {
            let t = if e.rule.is_empty() { tr!("Mudou só esta vez").to_string() } else { say_rule(&e) };
            row(p, '\u{E8EE}', &t);
        }
        if e.alert.is_some() {
            row(p, '\u{EA8F}', &alert_name(e.alert));
        }
        if !e.place.is_empty() {
            row(p, '\u{E81D}', &e.place);
        }
        if self.link().is_some() {
            ui.button(p, rect(x, y + 2.0, w, 36.0), tr!("Abrir o link"), Tone::Accent, Act::Link);
            y += 48.0;
        }
        let foot = c.bottom() - 52.0;
        if !self.note.is_empty() {
            p.fill(rect(x, y + 2.0, w, 1.0), 0.0, pal.line);
            let r = rect(x, y + 14.0, w, foot - y - 24.0);
            let note = self.note.clone();
            self.read.draw(p, &pal, r, &note, false);
            ui.text(r, Act::Note);
        }
        if s.cal == 0 {
            let half = (w - 8.0) / 2.0;
            ui.button(p, rect(x, foot, half, 38.0), tr!("Mudar"), Tone::Accent, Act::Edit);
            ui.button(p, rect(x + half + 8.0, foot, half, 38.0), tr!("Apagar"), Tone::Plain, Act::Drop);
        } else {
            p.text(tr!("Esta agenda é só para ver"), rect(x, foot, w, 38.0), style(12.5, 500, pal.dim, Align::Center));
        }
    }
    fn input(&mut self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect, hint: &str, i: usize) {
        let f = self.fields[i].clone();
        self.left[i] = ui.field(p, r, '\0', hint, &f, self.focus == i && !self.joining, Act::Field(i));
    }
    fn draw_form(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let (x, w) = (c.x + 16.0, c.w - 32.0);
        let label = |p: &Painter, t: &str, x: f32, y: f32| p.text(t, rect(x + 2.0, y, 160.0, 16.0), style(11.5, 550, pal.dim, Align::Left));
        p.text(if self.form.ev.is_none() { tr!("Novo evento") } else if self.form.only.is_some() { tr!("Mudar só esta vez") } else { tr!("Mudar evento") }, rect(x, c.y + 12.0, w - 40.0, 26.0), style(16.0, 700, pal.text, Align::Left));
        ui.icon(p, rect(c.right() - 44.0, c.y + 10.0, 32.0, 32.0), '\u{E711}', false, tr!("Fechar"), Act::Close);
        let mut y = c.y + 48.0;
        self.input(p, ui, rect(x, y, w, 40.0), tr!("Título"), TITLE);
        y += 50.0;
        p.text(tr!("Dia inteiro"), rect(x + 2.0, y, w - 60.0, 24.0), style(13.0, 500, pal.text, Align::Left));
        ui.switch(p, x + w - 44.0, y, self.form.all, Act::Whole);
        y += 32.0;
        let (dw, tw) = if self.form.all { (w - 44.0, 0.0) } else { (w - 44.0 - 90.0, 82.0) };
        for (t, d, h) in [(tr!("De"), D1, T1), (tr!("Até"), D2, T2)] {
            p.text(t, rect(x + 2.0, y, 40.0, 36.0), style(13.0, 500, pal.dim, Align::Left));
            self.input(p, ui, rect(x + 44.0, y, dw, 36.0), "", d);
            if !self.form.all {
                self.input(p, ui, rect(x + 44.0 + dw + 8.0, y, tw, 36.0), "14:30", h);
            }
            y += 42.0;
        }
        y += 4.0;
        let half = (w - 8.0) / 2.0;
        if self.form.only.is_none() {
            label(p, tr!("Repetir"), x, y);
        }
        label(p, tr!("Avisar"), if self.form.only.is_none() { x + half + 8.0 } else { x }, y);
        y += 18.0;
        if self.form.only.is_none() {
            ui.button(p, rect(x, y, half, 36.0), rule_name(self.form.rule), Tone::Plain, Act::Rule);
            ui.button(p, rect(x + half + 8.0, y, half, 36.0), &alert_name(self.form.alert), Tone::Plain, Act::Alert);
        } else {
            ui.button(p, rect(x, y, w, 36.0), &alert_name(self.form.alert), Tone::Plain, Act::Alert);
        }
        y += 44.0;
        if self.form.rule == 2 {
            let own = weekday(self.form.start.div_euclid(DAY)) as usize;
            for n in 0..7 {
                let i = (n + self.first as usize) % 7;
                let q = rect(x + n as f32 * (w - 34.0) / 6.0, y, 34.0, 34.0);
                let on = if self.form.days.contains(&true) { self.form.days[i] } else { i == own };
                p.circle(q.cx(), q.cy(), 17.0, if on { pal.accent } else { pal.track });
                p.text(lang::t(DAYS3[i]), q, style(11.0, 600, if on { pal.on_accent } else { pal.dim }, Align::Center));
                ui.round(q, 17.0, Act::Week(i));
            }
            y += 42.0;
        }
        if (1..RULES.len()).contains(&self.form.rule) {
            p.text(tr!("Último dia"), rect(x + 2.0, y, 90.0, 36.0), style(13.0, 500, pal.dim, Align::Left));
            self.input(p, ui, rect(x + 92.0, y, w - 92.0, 36.0), tr!("Sem fim"), UNTIL);
            y += 44.0;
        }
        for i in 0..8u8 {
            let q = rect(x + 2.0 + i as f32 * (w - 28.0) / 7.0, y + 2.0, 24.0, 24.0);
            p.circle(q.cx(), q.cy(), 8.5, rgb(COLORS[i as usize]));
            if self.form.color.unwrap_or(self.cals[0].color) == i {
                p.ring(q.cx(), q.cy(), 11.5, 1.8, 1.0, pal.text, pal.text);
            }
            ui.round(q, 12.0, Act::Color(i));
        }
        y += 36.0;
        self.input(p, ui, rect(x, y, w, 38.0), tr!("Lugar ou link"), PLACE);
        y += 46.0;
        let foot = c.bottom() - 52.0;
        let low = foot - 10.0 - if self.wrong.is_empty() { 0.0 } else { 22.0 };
        let r = rect(x, y, w, (low - y).max(34.0));
        let on = self.focus == NOTE;
        p.fill(r, 12.0, pal.well);
        p.stroke(r, 12.0, if on { 1.4 } else { 1.0 }, if on { pal.accent.alpha(0.85) } else { pal.line });
        if self.fields[NOTE].is_empty() {
            p.text(tr!("Anotações"), rect(r.x + 13.0, r.y + 7.0, r.w - 20.0, 20.0), style(13.0, 400, pal.faint, Align::Left));
        }
        let f = self.fields[NOTE].clone();
        let caret = self.text.draw(p, &pal, rect(r.x + 13.0, r.y + 7.0, r.w - 24.0, r.h - 12.0), &f, true);
        if on {
            ui.caret = caret;
        }
        ui.text(r, Act::Field(NOTE));
        if !self.wrong.is_empty() {
            p.text(&self.wrong, rect(x + 2.0, foot - 26.0, w, 18.0), style(12.5, 500, pal.warn, Align::Left));
        }
        ui.button(p, rect(x, foot, half, 38.0), tr!("Cancelar"), Tone::Plain, Act::Close);
        ui.button(p, rect(x + half + 8.0, foot, half, 38.0), tr!("Salvar"), Tone::Accent, Act::Save);
    }
    fn draw_web(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let (x, w) = (c.x + 16.0, c.w - 32.0);
        p.text(tr!("Assinar uma agenda"), rect(x, c.y + 12.0, w - 40.0, 26.0), style(16.0, 700, pal.text, Align::Left));
        ui.icon(p, rect(c.right() - 44.0, c.y + 10.0, 32.0, 32.0), '\u{E711}', false, tr!("Fechar"), Act::Close);
        let mut y = c.y + 50.0;
        let say = |p: &Painter, t: &str, y: &mut f32, c: Color| {
            let h = p.height(t, 12.5, 450, w).ceil() + 2.0;
            p.text(t, rect(x, *y, w, h), TextStyle { wrap: true, ..style(12.5, 450, c, Align::Left) });
            *y += h + 12.0;
        };
        say(p, tr!("Mostra aqui, só para ver, uma agenda que está na internet. Ela se atualiza sozinha."), &mut y, pal.dim);
        self.input(p, ui, rect(x, y, w, 40.0), tr!("Endereço que termina em .ics"), URL);
        y += 48.0;
        self.input(p, ui, rect(x, y, w, 40.0), tr!("Nome (opcional)"), NAME);
        y += 52.0;
        if !self.wrong.is_empty() {
            say(p, &self.wrong.clone(), &mut y, pal.warn);
        }
        ui.button(p, rect(x, y, w, 40.0), if self.joining { tr!("Buscando…") } else { tr!("Assinar") }, if self.joining { Tone::Plain } else { Tone::Accent }, Act::Join);
        y += 58.0;
        say(p, tr!("No Google Agenda: Configurações, escolha a agenda, e copie o “Endereço secreto no formato iCal”."), &mut y, pal.dim);
        say(p, tr!("No Outlook: Configurações, Calendário, Calendários compartilhados, Publicar um calendário, e copie o link ICS."), &mut y, pal.dim);
        say(p, tr!("Quem tem esse endereço vê a agenda inteira. Ele fica cifrado neste computador."), &mut y, pal.dim);
    }
    fn draw_found(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        if self.found.is_empty() {
            p.text(tr!("Nada encontrado"), rect(c.x, c.y + 60.0, c.w, 24.0), style(13.5, 500, pal.dim, Align::Center));
            return;
        }
        let now = time::now();
        let mut y = c.y + 10.0;
        for (i, s) in self.found.iter().enumerate() {
            let r = rect(c.x + 8.0, y, c.w - 16.0, 48.0);
            if r.bottom() > c.bottom() - 8.0 {
                break;
            }
            let old = s.b < now;
            p.fill(rect(r.x + 8.0, r.y + 10.0, 4.0, r.h - 20.0), 2.0, self.color(s));
            p.text(self.of(s).map_or("", |e| &e.title), rect(r.x + 22.0, r.y + 6.0, r.w - 30.0, 19.0), style(13.0, 600, if old { pal.dim } else { pal.text }, Align::Left));
            let d = long(s.a.div_euclid(DAY));
            p.text(&if s.all { d } else { format!("{d}, {}", clock(s.a)) }, rect(r.x + 22.0, r.y + 25.0, r.w - 30.0, 17.0), style(12.0, 450, pal.dim, Align::Left));
            ui.hit(r, Act::Found(i));
            y += 50.0;
        }
    }
    /// O instante debaixo de um ponto da grade.
    fn moment(&self, d: &Desk<Self>, (x, y): (f32, f32)) -> i64 {
        let c = self.main(d.size);
        let (a, n) = self.range();
        let w = (c.w - EDGE - 10.0) / n as f32;
        let i = (((x - c.x - EDGE) / w).floor() as i64).clamp(0, n - 1);
        let t = ((y - c.y - self.head() + d.unrolled()) / HOUR * 60.0).round() as i64;
        (a + i) * DAY + t.clamp(0, DAY - 1)
    }
    fn hours(&mut self, d: &mut Desk<Self>) {
        // Abre de manhã, ou um pouco antes de agora.
        let now = time::now();
        let (a, n) = self.range();
        let h = if (a..a + n).contains(&now.div_euclid(DAY)) { (now.rem_euclid(DAY) / 60 - 2).clamp(0, 14) } else { 7 };
        d.jump(h as f32 * HOUR);
    }
}
fn host(url: &str) -> &str {
    url.strip_prefix("https://").unwrap_or("").split(['/', '?', '#', ':']).next().unwrap_or("")
}
/// Tira as marcas de página de uma anotação.
fn strip(s: &str) -> String {
    let s = s.replace("<br>", "\n").replace("<br/>", "\n").replace("</p>", "\n").replace("</li>", "\n");
    let (mut o, mut tag) = (String::new(), false);
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            c if !tag => o.push(c),
            _ => {}
        }
    }
    o.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&").trim().into()
}

impl Program for Agenda {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothCalendar", name: "Calendário", folder: "Smooth Calendar", icon: '\u{E787}', size: (1240.0, 780.0), min: (1060.0, 660.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let dir = shell::folder(Self::ABOUT.folder).unwrap_or_default();
        let (tx, rx) = channel();
        let quiet = std::env::args().any(|a| a == boot::QUIET);
        d.late = quiet;
        let off: Vec<&str> = d.saved("escondidas").unwrap_or("").split(';').collect();
        let mine = load(&dir);
        let today = time::now().div_euclid(DAY);
        let mut cals = vec![Cal { kind: Kind::Mine, name: tr!("Minha agenda").into(), color: 0, on: !off.contains(&"minha"), events: mine, bad: false }];
        if !lang::english() {
            let y = civil(today).0;
            cals.push(Cal { kind: Kind::Days, name: "Feriados nacionais".into(), color: 1, on: !off.contains(&"feriados"), events: days::all(y - 5, y + 10), bad: false });
        }
        if let Some(b) = lock::load(&dir.join("assinaturas.bin"), SALT) {
            let mut o = Open(&b);
            while let (Some(u), Some(name), Some(color), Some(on), Some(t)) = (o.str(), o.str(), o.num(), o.num(), o.str()) {
                cals.push(Cal { kind: Kind::Web(u), name, color: color as u8, on: on > 0, events: ics::read(&t).1, bad: false });
            }
        }
        let view = match d.saved("vista") {
            Some("dia") => View::Day,
            Some("semana") => View::Week,
            _ => View::Month,
        };
        let mut s = Agenda {
            dir,
            cals,
            view,
            day: today,
            shown: vec![],
            busy: HashSet::new(),
            made: None,
            panel: Panel::None,
            one: None,
            form: Form::default(),
            found: vec![],
            fields: Default::default(),
            left: [0.0; FIELDS],
            focus: FIELDS,
            held: false,
            text: Area::default(),
            read: Area::default(),
            links: vec![],
            note: Field::default(),
            wrong: String::new(),
            joining: false,
            pull: None,
            past: vec![],
            bring: vec![],
            last: time::now(),
            called: None,
            tray: quiet,
            first: first_day(),
            tx,
            rx,
        };
        s.refresh(d);
        d.timer(TICK, 10_000);
        d.timer(FETCH, 30 * 60_000);
        if quiet {
            win::tray(d.hwnd, Some(tr!("Calendário")));
        }
        win::accept(d.hwnd);
        if let Some(f) = std::env::args_os().skip(1).map(PathBuf::from).find(|p| p.is_file()) {
            s.receive(d, &f)?;
        }
        s.fill();
        s.hours(d);
        Ok(s)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let off: Vec<&str> = self.cals.iter().filter(|c| !c.on).filter_map(|c| match c.kind {
            Kind::Mine => Some("minha"),
            Kind::Days => Some("feriados"),
            _ => None,
        }).collect();
        vec![("vista", ["dia", "semana", "mes"][self.view as usize].into()), ("escondidas", off.join(";"))]
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        if self.panel == Panel::Form && !self.s(TITLE).trim().is_empty() && self.read_times().is_ok() {
            // O que se escrevia não se perde por fechar a janela.
            self.save(d);
        }
        if cfg!(debug_assertions) || win::leaving() || !self.needed() {
            win::tray(d.hwnd, None);
            return true;
        }
        // Fechar não pode calar um aviso: fica quieto na bandeja.
        self.tray = true;
        win::hide(d.hwnd);
        win::tray(d.hwnd, Some(tr!("Calendário")));
        d.store();
        false
    }
    fn placed(&mut self, d: &mut Desk<Self>, _: bool) -> Result<()> {
        d.free = 430.0;
        Ok(())
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        self.fill();
        let (pal, size) = (ui.pal, ui.size);
        let b = ui.bar;
        let y = b.cy() - 17.0;
        ui.icon(p, rect(b.right() - 36.0, y, 34.0, 34.0), '\u{E712}', false, tr!("Mais"), Act::More);
        ui.choice(p, rect(b.right() - 258.0, y, 214.0, 34.0), &[(tr!("Dia"), Act::View(View::Day)), (tr!("Semana"), Act::View(View::Week)), (tr!("Mês"), Act::View(View::Month))], self.view as usize);
        ui.icon(p, rect(b.right() - 300.0, y, 34.0, 34.0), '\u{E76C}', false, tr!("Seguinte (Page Down)"), Act::Step(1));
        ui.button(p, rect(b.right() - 374.0, y, 70.0, 34.0), tr!("Hoje"), Tone::Plain, Act::Today);
        ui.icon(p, rect(b.right() - 412.0, y, 34.0, 34.0), '\u{E76B}', false, tr!("Anterior (Page Up)"), Act::Step(-1));
        self.draw_side(p, ui);
        let c = self.main(size);
        p.text(&self.name(), rect(c.x + 6.0, c.y, c.w - 10.0, 36.0), style(21.0, 700, pal.text, Align::Left));
        if self.view == View::Month { self.draw_month(p, ui, c) } else { self.draw_days(p, ui, c) }
        if self.panel != Panel::None {
            let r = self.side_panel(size);
            ui.card(p, r);
            match self.panel {
                Panel::Event => self.draw_event(p, ui, r),
                Panel::Form => self.draw_form(p, ui, r),
                Panel::Web => self.draw_web(p, ui, r),
                _ => self.draw_found(p, ui, r),
            }
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        if self.view == View::Month {
            return None;
        }
        self.fill();
        let c = self.main(size);
        let h = self.head();
        Some((rect(c.x, c.y + h, c.w, c.h - h), 24.0 * HOUR + 8.0))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (a, n) = self.range();
        let w = (ui.size.0 - EDGE - 10.0) / n as f32;
        for h in 0..24 {
            let y = h as f32 * HOUR;
            if h > 0 {
                p.fill(rect(EDGE, y, ui.size.0 - EDGE - 10.0, 1.0), 0.0, pal.line);
                p.text(&format!("{h:02}:00"), rect(0.0, y - 9.0, EDGE - 8.0, 18.0), style(11.0, 450, pal.faint, Align::Right));
            }
        }
        for i in 1..n {
            p.fill(rect(EDGE + i as f32 * w, 0.0, 1.0, 24.0 * HOUR), 0.0, pal.line);
        }
        ui.drag(rect(EDGE, 0.0, ui.size.0 - EDGE - 10.0, 24.0 * HOUR), Act::Grid);
        let now = time::now();
        let y = |t: i64| t as f32 / 60.0 * HOUR;
        for i in 0..n {
            let d = a + i;
            // O pedaço que cai neste dia; o que passa da meia-noite continua no seguinte.
            let v: Vec<(usize, i64, i64)> = self.shown.iter().enumerate().filter(|s| !s.1.wide()).map(|(i, s)| (i, (s.a - d * DAY).max(0), (s.b - d * DAY).min(DAY))).filter(|x| x.1 < DAY && x.2 > 0 && (x.2 > x.1 || self.shown[x.0].a == self.shown[x.0].b)).collect();
            // Os curtos se desenham com altura de se ler, e contam com ela.
            let cols = columns(&v.iter().map(|x| (x.1, x.2.max(x.1 + 25))).collect::<Vec<_>>());
            for ((i2, t1, t2), (col, of)) in v.iter().zip(cols) {
                let s = self.shown[*i2];
                let cw = (w - 8.0) / of as f32;
                let r = rect(EDGE + i as f32 * w + 3.0 + col as f32 * cw, y(*t1) + 1.0, cw - 2.0, (y(*t2) - y(*t1)).max(22.0) - 2.0);
                let (c, on, old) = (self.color(&s), self.one == Some(s), s.b <= now);
                let going = matches!(&self.pull, Some(Pull::Move { at, moved: true, .. }) if *at == s);
                p.fill(r, 8.0, pal.solid);
                p.fill(r, 8.0, c.alpha(if going { 0.08 } else if on { 0.55 } else if old { 0.16 } else { 0.32 }));
                p.fill(rect(r.x, r.y + 4.0, 3.0, r.h - 8.0), 1.5, c.alpha(if going { 0.3 } else { 1.0 }));
                let ink = if going { pal.faint } else if old && !on { pal.dim } else { pal.text };
                let t = self.of(&s).map_or("", |e| &e.title);
                if r.h > 36.0 {
                    let th = p.height(t, 12.5, 600, r.w - 14.0).ceil().min(r.h - 22.0) + 1.0;
                    p.text(t, rect(r.x + 9.0, r.y + 3.0, r.w - 13.0, th), TextStyle { wrap: true, ..style(12.5, 600, ink, Align::Left) });
                    let both = format!("{} – {}", clock(s.a), clock(s.b));
                    p.text(&if r.w > 84.0 { both } else { clock(s.a) }, rect(r.x + 9.0, r.y + 3.0 + th, r.w - 13.0, 16.0), style(11.0, 450, if going { pal.faint } else { pal.dim }, Align::Left));
                } else {
                    p.text(&format!("{t}  {}", clock(s.a)), rect(r.x + 9.0, r.y, r.w - 13.0, r.h), style(12.0, 550, ink, Align::Left));
                }
                ui.drag(r, Act::Take(*i2));
            }
            if (d * DAY..(d + 1) * DAY).contains(&now) {
                let t = y(now - d * DAY);
                p.fill(rect(EDGE + i as f32 * w, t - 0.75, w, 1.5), 0.0, pal.bad);
                p.circle(EDGE + i as f32 * w, t, 4.0, pal.bad);
            }
        }
        // O que se arrasta, ou o evento novo que ainda se escreve.
        let ghost = match &self.pull {
            Some(Pull::New(a, b, _)) => Some((*a.min(b), *a.max(b), rgb(COLORS[0]))),
            Some(Pull::Move { at, by, end, moved: true, .. }) => Some((at.a + if *end { 0 } else { *by }, (at.b + by).max(at.a + 15), self.color(at))),
            None if self.panel == Panel::Form && !self.form.all => self.read_times().ok().map(|(a, b)| (a, b, rgb(COLORS[self.form.color.unwrap_or(self.cals[0].color) as usize % 8]))),
            _ => None,
        };
        if let Some((t1, t2, c)) = ghost {
            let i = t1.div_euclid(DAY) - a;
            if (0..n).contains(&i) && t2 - t1 < DAY {
                let t = t1.rem_euclid(DAY);
                let r = rect(EDGE + i as f32 * w + 3.0, y(t) + 1.0, w - 8.0, (y(t2 - t1).min(24.0 * HOUR - y(t))).max(20.0) - 2.0);
                p.fill(r, 8.0, c.alpha(0.4));
                p.stroke(r, 8.0, 1.5, c);
                p.text(&if r.w > 96.0 { format!("{} – {}", clock(t1), clock(t2)) } else { clock(t1) }, rect(r.x + 9.0, r.y, r.w - 12.0, r.h.min(24.0)), style(12.0, 600, pal.text, Align::Left));
            }
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        d.paint();
        match a {
            Act::Grid => {
                let t = self.moment(d, at);
                match &mut self.pull {
                    None if !end => {
                        let a = t.div_euclid(30) * 30;
                        self.pull = Some(Pull::New(a, a, t));
                    }
                    Some(Pull::New(a, b, was)) => {
                        // Só no dia em que começou.
                        let day = a.div_euclid(DAY) * DAY;
                        let t = day + t.rem_euclid(DAY);
                        *b = if (t - *was).abs() < 8 { *a } else if t >= *a { (t + 7).div_euclid(15) * 15 } else { t.div_euclid(15) * 15 };
                    }
                    _ => {}
                }
                if end {
                    if let Some(Pull::New(a, b, _)) = self.pull.take() {
                        let (a, b) = if (a - b).abs() < 15 { (a, a + 60) } else { (a.min(b), a.max(b)) };
                        self.day = a.div_euclid(DAY);
                        self.made = None;
                        self.begin(a, b, false);
                    }
                }
            }
            Act::Take(i) => {
                if self.pull.is_none() && !end {
                    let Some(s) = self.shown.get(i).copied() else { return Ok(()) };
                    // Perto da borda de baixo, muda o fim.
                    let c = self.main(d.size);
                    let y = at.1 - c.y - self.head() + d.unrolled();
                    let low = (s.b - s.a.div_euclid(DAY) * DAY) as f32 / 60.0 * HOUR;
                    self.pull = Some(Pull::Move { at: s, from: at, by: 0, end: s.b - s.a >= 30 && low - y < 7.0, moved: false });
                    return Ok(());
                }
                let Some(Pull::Move { at: s, from, end: tail, .. }) = self.pull else { return Ok(()) };
                let far = (at.0 - from.0).hypot(at.1 - from.1) > 5.0;
                let mut by = ((at.1 - from.1) / HOUR * 4.0).round() as i64 * 15;
                if !tail {
                    by += (self.moment(d, at).div_euclid(DAY) - self.moment(d, from).div_euclid(DAY)) * DAY;
                }
                if let Some(Pull::Move { by: b, moved, .. }) = &mut self.pull {
                    (*b, *moved) = (by, *moved || far);
                }
                if end {
                    let moved = matches!(self.pull.take(), Some(Pull::Move { moved: true, .. }));
                    if moved { self.shift(d, s, by, tail) } else { self.open(s) }
                }
            }
            Act::Note => {
                let n = self.read.at(at, &self.note);
                if self.held { self.note.caret = n } else { self.note.mark(n, n) }
                self.held = !end;
                self.focus = FIELDS;
                if end && self.note.marked().is_empty() {
                    if let Some(l) = self.read.link(at).and_then(|i| self.links.get(i)) {
                        ops::browse(&l.2);
                    }
                }
            }
            Act::Field(i) if !self.joining => {
                let n = if i == NOTE { self.text.at(at, &self.fields[NOTE]) } else { d.gfx.shared.char_at(&self.s(i), 13.0, 400, at.0 - self.left[i]) };
                if self.held { self.fields[i].caret = n } else { self.fields[i].mark(n, n) }
                if !self.held && [D1, D2, T1, T2, UNTIL].contains(&i) && self.focus != i {
                    self.leave();
                }
                (self.focus, self.held) = (i, !end);
            }
            _ => {}
        }
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        d.paint();
        match a {
            Act::Field(i) => self.focus = i,
            Act::View(v) => {
                self.view = v;
                self.stale(d);
                d.store();
                self.fill();
                self.hours(d);
            }
            Act::Step(n) => {
                let to = match self.view {
                    View::Day => self.day + n as i64,
                    View::Week => self.day + 7 * n as i64,
                    View::Month => time::add_months(self.day, n),
                };
                self.go(d, to);
            }
            Act::Today => {
                self.go(d, time::now().div_euclid(DAY));
                self.fill();
                self.hours(d);
            }
            Act::Mini(n) => {
                // Com uma data em edição, o mês pequeno a preenche.
                if self.panel == Panel::Form && [D1, D2, UNTIL].contains(&self.focus) {
                    let i = self.focus;
                    self.set(i, &date(n));
                    self.leave();
                }
                self.go(d, n);
            }
            Act::Cell(n) => {
                if n == self.day && self.panel != Panel::Form {
                    let now = time::now();
                    let h = if n == now.div_euclid(DAY) { (now.rem_euclid(DAY) / 60 + 1).min(23) } else { 9 };
                    self.begin(n * DAY + h * 60, n * DAY + h * 60 + 60, false);
                } else if self.panel == Panel::Form {
                    return self.act(d, Act::Mini(n));
                }
                self.go(d, n);
            }
            Act::Day(n) => {
                self.day = n;
                return self.act(d, Act::View(View::Day));
            }
            Act::New => {
                let now = time::now();
                let h = if self.day == now.div_euclid(DAY) { (now.rem_euclid(DAY) / 60 + 1).min(23) } else { 9 };
                self.begin(self.day * DAY + h * 60, self.day * DAY + h * 60 + 60, false);
            }
            Act::Show(i) => {
                if let Some(s) = self.shown.get(i).copied() {
                    self.open(s);
                }
            }
            Act::Found(i) => {
                if let Some(s) = self.found.get(i).copied() {
                    self.go(d, s.a.div_euclid(DAY));
                    self.open(s);
                    self.fill();
                    if self.view != View::Month && !s.all {
                        d.jump(((s.a.rem_euclid(DAY) / 60 - 2).max(0)) as f32 * HOUR);
                    }
                }
            }
            Act::Toggle(i) => {
                self.cals[i].on = !self.cals[i].on;
                if matches!(self.cals[i].kind, Kind::Web(_)) {
                    self.save_web();
                }
                if self.one.is_some_and(|o| o.cal == i) && self.panel == Panel::Event {
                    self.panel = Panel::None;
                }
                d.store();
                self.stale(d);
            }
            Act::Leave(i) => {
                let n = self.cals[i].name.clone();
                return d.ask(tr!("Deixar de assinar?"), tr!("“{}” sai deste calendário. Na internet, ela continua igual.", n), vec![Reply { text: tr!("Deixar de assinar"), tone: Tone::Red, act: Some(Act::LeaveNow(i)) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]);
            }
            Act::LeaveNow(i) if i < self.cals.len() => {
                self.cals.remove(i);
                self.save_web();
                self.one = None;
                self.found.clear();
                self.panel = Panel::None;
                self.stale(d);
            }
            Act::Edit | Act::Drop => {
                let Some(e) = self.one.filter(|s| s.cal == 0).and_then(|s| self.of(&s)) else { return Ok(()) };
                let edit = a == Act::Edit;
                if !e.rule.is_empty() {
                    let (one, all) = if edit { (Act::EditOne, Act::EditAll) } else { (Act::DropOne, Act::DropAll) };
                    return d.ask(if edit { tr!("Mudar qual?") } else { tr!("Apagar qual?") }, tr!("Este evento se repete."), vec![Reply { text: tr!("Só esta vez"), tone: Tone::Accent, act: Some(one) }, Reply { text: tr!("Todas"), tone: Tone::Plain, act: Some(all) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]);
                }
                if edit { self.edit(false) } else { self.erase(d, false) }
            }
            Act::EditAll => self.edit(false),
            Act::EditOne => self.edit(true),
            Act::DropAll => self.erase(d, true),
            Act::DropOne => self.erase(d, false),
            Act::Whole => {
                let (a, b) = self.read_times().unwrap_or((self.form.was, self.form.was + 60));
                self.form.all = !self.form.all;
                self.form.alert = None;
                if self.form.all { self.put_times(a.div_euclid(DAY) * DAY, (b.max(a + 1) - 1).div_euclid(DAY) * DAY + DAY) } else { self.put_times(a.div_euclid(DAY) * DAY + 540, (b - 1).div_euclid(DAY) * DAY + 600) }
                self.focus = TITLE;
            }
            Act::Rule => {
                let v: Vec<Row<Act>> = (0..if self.form.odd.is_empty() { 6 } else { 7 }).map(|i| Row::Item(Item { icon: if i == self.form.rule { '\u{E73E}' } else { ' ' }, text: rule_name(i), keys: "", act: Act::SetRule(i), on: true, red: false })).collect();
                let c = self.side_panel(d.size);
                return d.menu((c.x + 16.0, BAR + 300.0), &v);
            }
            Act::SetRule(i) => (self.form.rule, self.form.days) = (i, [false; 7]),
            Act::Week(i) => {
                let own = weekday(self.form.start.div_euclid(DAY)) as usize;
                if !self.form.days.contains(&true) {
                    self.form.days[own] = true;
                }
                self.form.days[i] = !self.form.days[i];
            }
            Act::Alert => {
                let all = if self.form.all { &ALERTS_DAY[..] } else { &ALERTS[..] };
                let v: Vec<Row<Act>> = std::iter::once(None).chain(all.iter().map(|a| Some(*a))).map(|a| Row::Item(Item { icon: if a == self.form.alert { '\u{E73E}' } else { ' ' }, text: forever(alert_name(a)), keys: "", act: Act::SetAlert(a), on: true, red: false })).collect();
                let c = self.side_panel(d.size);
                return d.menu((c.x + 100.0, BAR + 300.0), &v);
            }
            Act::SetAlert(a) => self.form.alert = a,
            Act::Color(c) => self.form.color = Some(c),
            Act::Save => self.save(d),
            Act::Close => {
                (self.panel, self.one, self.focus, self.joining) = (if self.found.is_empty() { Panel::None } else { Panel::Found }, None, FIELDS, false);
            }
            Act::Link => {
                if let Some(u) = self.link() {
                    ops::browse(&u);
                }
            }
            Act::Subscribe => {
                self.set(URL, "");
                self.set(NAME, "");
                (self.panel, self.one, self.focus, self.wrong) = (Panel::Web, None, URL, String::new());
            }
            Act::Join => {
                let u = self.s(URL).trim().replacen("webcal://", "https://", 1);
                if self.joining {
                } else if !u.starts_with("https://") || host(&u).is_empty() {
                    (self.wrong, self.focus) = (tr!("O endereço precisa começar com https://").into(), URL);
                } else if self.cals.iter().any(|c| c.kind == Kind::Web(u.clone())) {
                    self.wrong = tr!("Você já assina esta agenda").into();
                } else {
                    (self.joining, self.wrong) = (true, String::new());
                    self.fetch(d, vec![u]);
                }
            }
            Act::More => {
                let on = boot::on(Self::ABOUT.folder);
                let i = |icon, text, act| Row::Item(Item { icon, text, keys: "", act, on: true, red: false });
                let mut v = vec![i('\u{E8B5}', tr!("Trazer de um arquivo…"), Act::Import), i('\u{E74E}', tr!("Salvar uma cópia da agenda…"), Act::Export)];
                if self.one.is_some() {
                    v.push(i('\u{E72D}', tr!("Salvar este evento…"), Act::One));
                }
                v.extend([Row::Line, i('\u{E72C}', tr!("Atualizar as assinadas"), Act::Refresh), i(if on { '\u{E73E}' } else { ' ' }, tr!("Abrir junto com o Windows"), Act::Boot)]);
                return d.menu((d.size.0 - 290.0, BAR + 2.0), &v);
            }
            Act::Refresh => {
                d.say(tr!("Atualizando…"));
                self.refresh(d);
            }
            Act::Boot => {
                let on = !boot::on(Self::ABOUT.folder);
                d.say(if !boot::set(Self::ABOUT.folder, on) { tr!("O Windows não deixou mudar") } else if on { tr!("Os avisos chegam mesmo sem abrir o calendário") } else { tr!("Não abre mais com o Windows") });
            }
            Act::Import => d.modal(
                |h| pick::open(h, &[(tr!("Calendário"), "*.ics")]),
                |s, d, v| match v.first() {
                    Some(p) => s.receive(d, p),
                    None => Ok(()),
                },
            ),
            Act::Bring => {
                let v = std::mem::take(&mut self.bring);
                let day = v.first().map(|e| if e.all { e.start } else { convert(e.start, &e.zone, "") }.div_euclid(DAY));
                self.change(d, |all| {
                    for mut e in v {
                        if e.uid.is_empty() {
                            e.uid = chance();
                        }
                        all.retain(|x| x.uid != e.uid || x.over != e.over);
                        all.push(e);
                    }
                    ics::settle(all);
                });
                d.say(tr!("Está na sua agenda"));
                self.go(d, day.unwrap_or(self.day));
            }
            Act::Export | Act::One => {
                let v = if a == Act::One { self.one.and_then(|s| self.of(&s)).cloned().into_iter().collect() } else { self.mine().clone() };
                let name = if a == Act::One { v.first().map(|e: &Event| e.title.chars().filter(|c| ops::allowed(*c)).take(60).collect()).unwrap_or_default() } else { tr!("Minha agenda").to_string() };
                d.modal(
                    move |h| pick::save(h, &[(tr!("Calendário"), "*.ics")], "ics", &format!("{name}.ics")),
                    move |_, d, p| {
                        if let Some(p) = p {
                            d.say(if std::fs::write(&p, ics::write(&v)).is_ok() { tr!("Cópia salva") } else { tr!("Não foi possível gravar o arquivo") });
                        }
                        Ok(())
                    },
                );
            }
            Act::LeaveNow(_) | Act::Grid | Act::Take(_) | Act::Note => {}
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Timer(TICK) => {
                self.remind(d);
                return Ok(());
            }
            Ev::Timer(FETCH) => {
                self.refresh(d);
                return Ok(());
            }
            Ev::Wake => {
                while let Ok((u, t)) = self.rx.try_recv() {
                    self.heard(d, u, t);
                }
                return Ok(());
            }
            Ev::Settings => {
                self.first = first_day();
                self.stale(d);
                return Ok(());
            }
            Ev::Lost => {
                self.pull = None;
                return Ok(());
            }
            Ev::Tray(false) => {
                self.show(d);
                if let Some(s) = self.called.take().filter(|s| self.of(s).is_some()) {
                    self.go(d, s.a.div_euclid(DAY));
                    self.open(s);
                }
                return Ok(());
            }
            Ev::Tray(true) => {
                d.modal(|h| win::tray_menu(h, &[tr!("Abrir o calendário"), tr!("Sair e não avisar mais nada")]), |app, d, i| {
                    match i {
                        Some(0) => app.show(d),
                        Some(_) => {
                            win::tray(d.hwnd, None);
                            unsafe { PostQuitMessage(0) };
                        }
                        None => {}
                    }
                    Ok(())
                });
                return Ok(());
            }
            Ev::Drop => {
                self.show(d);
                return match win::dropped().into_iter().find(|p| p.is_file()) {
                    Some(p) => self.receive(d, &p),
                    None => Ok(()),
                };
            }
            Ev::Wheel(n, x, y) => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                if self.panel == Panel::Event && self.read.room().contains(at.0, at.1) {
                    self.read.wheel(n);
                    d.paint();
                } else if self.panel == Panel::Form && self.text.room().contains(at.0, at.1) {
                    self.text.wheel(n);
                    d.paint();
                } else if self.view == View::Month && self.main(d.size).contains(at.0, at.1) {
                    return self.act(d, Act::Step(if n > 0 { -1 } else { 1 }));
                }
                return Ok(());
            }
            Ev::Key(_) | Ev::Char(_) | Ev::Double(..) => {}
            _ => return Ok(()),
        }
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        let order: &[usize] = match (self.panel, self.form.all) {
            (Panel::Form, true) => &[TITLE, D1, D2, PLACE, NOTE],
            (Panel::Form, _) => &[TITLE, D1, T1, D2, T2, PLACE, NOTE],
            (Panel::Web, _) => &[URL, NAME],
            _ => &[],
        };
        let at = self.focus;
        let open = !self.joining && (order.contains(&at) || at == FIND || at == UNTIL && self.panel == Panel::Form);
        let multi = at == NOTE;
        match e {
            Ev::Char(c) if open && !(ctrl && !win::held(VK_MENU)) && (!c.is_control() || c == '\r' && multi) => {
                self.fields[at].insert(&if c == '\r' { '\n' } else { c }.to_string());
                self.text.follow = multi;
                self.wrong.clear();
                if at == FIND {
                    self.look();
                }
            }
            Ev::Double(..) if open => self.fields[at].mark_all(),
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                match k {
                    VK_ESCAPE if at == FIND && !self.fields[FIND].is_empty() => {
                        self.set(FIND, "");
                        self.focus = FIELDS;
                        self.look();
                    }
                    VK_ESCAPE if self.panel != Panel::None => return self.act(d, Act::Close),
                    VK_ESCAPE => self.focus = FIELDS,
                    VK_N if ctrl => return self.act(d, Act::New),
                    VK_F if ctrl => {
                        self.focus = FIND;
                        self.fields[FIND].mark_all();
                    }
                    VK_F5 => return self.act(d, Act::Refresh),
                    VK_S if ctrl && self.panel == Panel::Form => self.save(d),
                    VK_PRIOR => return self.act(d, Act::Step(-1)),
                    VK_NEXT => return self.act(d, Act::Step(1)),
                    VK_TAB if order.len() > 1 => {
                        self.leave();
                        let i = order.iter().position(|i| *i == at).unwrap_or(order.len() - 1);
                        self.focus = order[(i + if shift { order.len() - 1 } else { 1 }) % order.len()];
                        if self.focus != NOTE {
                            let f = self.focus;
                            self.fields[f].mark_all();
                        }
                    }
                    VK_RETURN if self.panel == Panel::Form && !multi => {
                        self.leave();
                        self.save(d);
                    }
                    VK_RETURN if self.panel == Panel::Web => return self.act(d, Act::Join),
                    VK_RETURN if at == FIND => return self.act(d, Act::Found(0)),
                    // Nas datas e horas, para cima e para baixo contam.
                    VK_UP | VK_DOWN if open && [D1, D2, UNTIL].contains(&at) => {
                        if let Some(n) = read_date(&self.s(at)) {
                            self.set(at, &date(n + if k == VK_UP { 1 } else { -1 }));
                            self.fields[at].mark_all();
                            self.leave();
                        }
                    }
                    VK_UP | VK_DOWN if open && [T1, T2].contains(&at) => {
                        if let Some(n) = read_time(&self.s(at)) {
                            self.set(at, &clock(n.div_euclid(15) * 15 + if k == VK_UP { 15 } else { -15 }));
                            self.fields[at].mark_all();
                            self.leave();
                        }
                    }
                    _ if !open => match k {
                        VK_Z if ctrl => self.undo(d),
                        VK_DELETE if self.panel == Panel::Event => return self.act(d, Act::Drop),
                        VK_RETURN if self.panel == Panel::Event => return self.act(d, Act::Edit),
                        VK_C if ctrl => {
                            let t = self.note.marked();
                            if !t.is_empty() && ops::put_text(d.hwnd, &t).is_ok() {
                                d.say(tr!("Copiado"));
                            }
                        }
                        VK_HOME => return self.act(d, Act::Today),
                        VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN if self.panel != Panel::Form => {
                            let n = match k {
                                VK_LEFT => -1,
                                VK_RIGHT => 1,
                                VK_UP => -7,
                                _ => 7,
                            };
                            self.go(d, self.day + n);
                        }
                        _ => return Ok(()),
                    },
                    VK_V if ctrl => {
                        let t = ops::text().unwrap_or_default();
                        let t: String = if multi { t.replace("\r\n", "\n").chars().filter(|c| matches!(c, '\n' | '\t') || !c.is_control()).take(50_000).collect() } else { t.chars().map(|c| if c.is_control() { ' ' } else { c }).take(2000).collect::<String>().trim().into() };
                        self.fields[at].insert(&t);
                        self.text.follow = multi;
                        if at == FIND {
                            self.look();
                        }
                    }
                    VK_C | VK_X if ctrl => {
                        let t = self.fields[at].marked();
                        if !t.is_empty() && ops::put_text(d.hwnd, &t).is_ok() && k == VK_X {
                            self.fields[at].insert("");
                        }
                    }
                    VK_UP | VK_DOWN | VK_HOME | VK_END if multi && !ctrl => self.text.step(&mut self.fields[NOTE], k, shift),
                    _ => match self.fields[at].key(k, ctrl, shift) {
                        Did::Nothing => return Ok(()),
                        did => {
                            self.text.follow = multi;
                            if did == Did::Changed && at == FIND {
                                self.look();
                            }
                        }
                    },
                }
            }
            _ => return Ok(()),
        }
        d.paint();
        Ok(())
    }
}
impl Agenda {
    /// Ao sair de uma data ou hora: ela se escreve por inteiro, e o fim acompanha o começo.
    fn leave(&mut self) {
        let i = self.focus;
        match i {
            D1 | D2 | UNTIL => {
                if let Some(d) = read_date(&self.s(i)) {
                    self.set(i, &date(d));
                }
            }
            T1 | T2 => {
                if let Some(t) = read_time(&self.s(i)) {
                    self.set(i, &clock(t));
                }
            }
            _ => return,
        }
        if [D1, T1].contains(&i) && self.panel == Panel::Form {
            let (d1, t1) = (read_date(&self.s(D1)), read_time(&self.s(T1)).or(self.form.all.then_some(0)));
            if let (Some(d), Some(t)) = (d1, t1) {
                let a = d * DAY + t;
                let len = read_date(&self.s(D2)).zip(read_time(&self.s(T2)).or(self.form.all.then_some(DAY))).map_or(60, |(d, t)| d * DAY + t - self.form.start);
                let len = if len <= 0 { if self.form.all { DAY } else { 60 } } else { len };
                if a != self.form.start {
                    self.put_times(a, a + len);
                }
            }
        }
        if self.focus == i {
            self.fields[i].mark_all();
        }
    }
}
/// Textos de menu duram para sempre: são poucos, e cada um se guarda uma vez.
fn forever(s: String) -> &'static str {
    thread_local!(static ALL: std::cell::RefCell<HashSet<&'static str>> = Default::default());
    ALL.with_borrow_mut(|a| match a.get(s.as_str()) {
        Some(s) => s,
        None => {
            let s: &'static str = Box::leak(s.into_boxed_str());
            a.insert(s);
            s
        }
    })
}

fn main() {
    // Um calendário só: a segunda cópia chama o que já está aberto, mesmo escondido.
    let file = std::env::args_os().skip(1).map(PathBuf::from).find(|p| p.is_file());
    if win::hand_over(Agenda::ABOUT.class, file.as_deref()) {
        return;
    }
    shell::run::<Agenda>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn datas_e_horas_digitadas() {
        let d = time::day(2026, 12, 27);
        for s in ["27/12/2026", "27-12-26", "2026-12-27", "27 12 2026"] {
            assert_eq!(read_date(s), Some(d), "{s}");
        }
        assert!(["", "31/02/2026", "27", "1/13/2026", "0/1/2026", "a/b/c"].iter().all(|s| read_date(s).is_none()));
        for (s, t) in [("14:30", 870), ("14h30", 870), ("1430", 870), ("930", 570), ("9", 540), ("2pm", 840), ("12am", 0), ("12:15 pm", 735), ("0:00", 0)] {
            assert_eq!(read_time(s), Some(t), "{s}");
        }
        assert!(["", "25", "12:60", "12345", "ab"].iter().all(|s| read_time(s).is_none()));
    }
    #[test]
    fn regras_vao_e_voltam() {
        let d = time::day(2027, 3, 1);
        // 28/12/2026 é segunda.
        let s = time::day(2026, 12, 28) * DAY + 600;
        for (all, z) in [(true, ""), (false, "America/Sao_Paulo"), (false, "")] {
            for i in 1..RULES.len() {
                for u in [Some(d), None] {
                    let (k, _, until) = split_rule(&join_rule(RULES[i], u, all, z), z, s);
                    assert_eq!((k, until), (i, u));
                }
            }
        }
        for (r, i) in [("", 0), ("FREQ=WEEKLY;INTERVAL=2", 6), ("FREQ=WEEKLY;WKST=SU;BYDAY=MO", 2), ("FREQ=MONTHLY;BYMONTHDAY=28", 4), ("FREQ=MONTHLY;BYDAY=4MO", 6), ("FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=28", 5), ("FREQ=WEEKLY;COUNT=5", 6), ("FREQ=HOURLY", 6)] {
            assert_eq!(split_rule(r, "", s).0, i, "{r}");
        }
        let (i, days, _) = split_rule("FREQ=WEEKLY;BYDAY=WE,MO", "", s);
        assert_eq!((i, base_rule(i, &days, s).as_str()), (2, "FREQ=WEEKLY;BYDAY=MO,WE"));
        assert_eq!(base_rule(2, &[true, false, false, false, false, false, false], s), "FREQ=WEEKLY");
        assert_eq!(base_rule(2, &[false; 7], s), "FREQ=WEEKLY");
    }
    #[test]
    fn avisos_na_hora_certa() {
        let d = time::day(2026, 12, 28) * DAY;
        let e = |start, alert, all, rule: &str| Event { uid: "x".into(), start, len: 60, all, alert, rule: rule.into(), ..Default::default() };
        let mut c = vec![Cal { kind: Kind::Mine, name: String::new(), color: 0, on: true, bad: false, events: vec![e(d + 600, Some(10), false, "FREQ=DAILY"), e(d, Some(-540), true, ""), e(d + DAY, Some(900), true, ""), e(d + 600, None, false, ""), e(d + 700, Some(0), false, "")] }];
        let mut got = vec![];
        for t in d..d + 2 * DAY {
            got.extend(due(&c, t - 1, t).iter().map(|s| (t - d, s.ev)));
        }
        assert_eq!(got, [(540, 1), (540, 2), (590, 0), (700, 4), (DAY + 590, 0)]);
        // Um intervalo maior não repete nem perde.
        assert_eq!(due(&c, d - 1, d + 2 * DAY - 1).len(), 5);
        c[0].on = false;
        assert!(due(&c, d - 1, d + DAY).is_empty());
    }
    #[test]
    fn agenda_no_disco() {
        let dir = std::env::temp_dir().join(format!("smooth-cal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let names = || {
            let mut v: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|f| f.file_name().to_string_lossy().chars().take(12).collect()).collect();
            v.sort();
            v
        };
        assert!(load(&dir).is_empty() && names().is_empty());
        assert!(lock::swap(&dir.join("agenda.ics"), ics::write(&[]).as_bytes()));
        assert!(load(&dir).is_empty());
        assert_eq!(names(), ["agenda.ics"]);
        let e = Event { uid: "a".into(), title: "Olá; mundo, \\ fim".into(), start: 600, len: 60, ..Default::default() };
        assert!(lock::swap(&dir.join("agenda.ics"), ics::write(&[e.clone()]).as_bytes()));
        assert_eq!(load(&dir), [e]);
        assert_eq!(names(), ["agenda.antes", "agenda.ics"]);
        std::fs::write(dir.join("agenda.ics"), [0xff, 0xfe, 1, 2]).unwrap();
        assert!(load(&dir).is_empty());
        assert_eq!(names(), ["agenda.antes", "agenda.ics", "agenda.ilegi"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn primeira_vez() {
        let d = time::day(2026, 12, 28) * DAY + 600;
        let e = |rule: &str| Event { start: d, len: 60, rule: rule.into(), ..Default::default() };
        assert_eq!(first(&e("FREQ=WEEKLY;BYDAY=TU")), d + DAY);
        assert_eq!(first(&e("FREQ=WEEKLY")), d);
        assert_eq!(first(&e("")), d);
    }
    #[test]
    fn colunas_e_faixas() {
        assert_eq!(columns(&[(0, 60), (30, 90), (60, 120), (200, 260)]), [(0, 2), (1, 2), (0, 2), (0, 1)]);
        assert_eq!(columns(&[(0, 100), (0, 100), (0, 100)]), [(0, 3), (1, 3), (2, 3)]);
        assert_eq!(lanes(&[(1, 5), (2, 2), (3, 6), (6, 7)]), [0, 1, 1, 0]);
    }
    #[test]
    fn links_da_anotacao() {
        let v = links("Reunião: https://meet.google.com/abc-defg-hij. Até!");
        assert_eq!((v.len(), v[0].0, v[0].2.as_str()), (1, 9, "https://meet.google.com/abc-defg-hij"));
        assert_eq!(host("https://a.com:8/x"), "a.com");
        assert_eq!(strip("<b>Oi</b><br>a &lt; b"), "Oi\na < b");
    }
}
