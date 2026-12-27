//! A previsão do tempo das cidades que a pessoa escolhe, com os dados abertos da Open-Meteo.
#![windows_subsystem = "windows"]
mod data;
mod fake;
mod net;
mod sky;

use data::{clock, compass, long_day, part, short_day, span, Cast, Date, Hour, Speed, Town, Units, DAY, SPEEDS};
use fake::clock as unix;
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, style, tr};
use smooth_compose::{Align, Painter, TextStyle};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const TICK: usize = MINE;
const ASK: usize = MINE + 1;
/// De quanto em quanto tempo buscar de novo, em segundos; depois de falhar, antes disso.
const EVERY: i64 = 30 * 60;
const RETRY: i64 = 5 * 60;
const MOST: usize = 20;
const FOOT: f32 = 30.0;
const TOWN: f32 = 58.0;
const HERO: f32 = 152.0;
const HOURS: f32 = 226.0;
const LINE: f32 = 40.0;
const GAP: f32 = 10.0;
const SITE: &str = "https://open-meteo.com/";

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Search,
    Clear,
    Town(usize),
    Found(usize),
    First(usize),
    Drop(usize),
    Undo,
    Refresh,
    More,
    Hot(bool),
    Speed(Speed),
    Day(i64),
    Now,
    Credit,
}
type Answer<T> = std::result::Result<T, String>;
enum News {
    Cast(String, Answer<(String, String)>),
    /// Acabou a rodada.
    End,
    Towns(u32, Answer<Vec<Town>>),
}
/// O que a busca de cidades tem a mostrar.
enum Found {
    Idle,
    Wait,
    Towns(Vec<Town>),
    Wrong(String),
}

struct Weather {
    dir: PathBuf,
    towns: Vec<Town>,
    at: usize,
    /// Por cidade: quando veio, e o que veio.
    casts: HashMap<String, (i64, Cast)>,
    units: Units,
    query: Field,
    left: f32,
    found: Found,
    pick: usize,
    turn: u32,
    /// O dia aberto; sem um, as próximas 24 horas.
    day: Option<i64>,
    /// A hora sob o ponteiro.
    over: Option<usize>,
    side: f32,
    wrong: Option<String>,
    busy: bool,
    tried: i64,
    gone: Vec<(usize, Town)>,
    size: (f32, f32),
    tx: Sender<News>,
    rx: Receiver<News>,
}

/// Onde fica cada parte do conteúdo, para uma largura.
struct Plan {
    warn: Rect,
    hero: Rect,
    hours: Rect,
    days: Rect,
    grid: Rect,
    cols: usize,
}
const CARD: f32 = 98.0;
const CARDS: usize = 8;
fn plan(w: f32, days: usize, warn: bool) -> Plan {
    let mut y = 0.0;
    let mut cut = |h: f32| {
        let r = rect(0.0, y, w, h);
        y += h + if h > 0.0 { GAP } else { 0.0 };
        r
    };
    let warn = cut(if warn { 40.0 } else { 0.0 });
    let (hero, hours) = (cut(HERO), cut(HOURS));
    let list = days as f32 * LINE + 50.0;
    if w >= 600.0 {
        let r = cut(list.max(4.0 * CARD + 3.0 * GAP));
        let half = (w * 0.54).floor();
        return Plan { warn, hero, hours, days: rect(0.0, r.y, half, r.h), grid: rect(half + GAP, r.y, w - half - GAP, r.h), cols: 2 };
    }
    let cols = if w >= 480.0 { 4 } else { 2 };
    let n = CARDS.div_ceil(cols) as f32;
    let grid = cut(n * CARD + (n - 1.0) * GAP);
    Plan { warn, hero, hours, days: cut(list), grid, cols }
}
fn row(icon: char, text: &'static str, keys: &'static str, act: Act) -> Row<Act> {
    Row::Item(Item { icon, text, keys, act, on: true, red: false })
}
/// Uma palavra para um número, pela faixa em que ele cai.
fn band(v: f32, all: &[(f32, &'static str)], last: &'static str) -> &'static str {
    all.iter().find(|b| v < b.0).map_or(last, |b| b.1)
}
fn upper(s: &str) -> String {
    let mut c = s.chars();
    c.next().into_iter().flat_map(char::to_uppercase).chain(c).collect()
}
/// Quem usa polegadas também costuma usar °F e milhas.
fn native() -> Units {
    use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IMEASURE};
    let mut b = [0u16; 4];
    let us = !cfg!(debug_assertions) && unsafe { GetLocaleInfoEx(None, LOCALE_IMEASURE, Some(&mut b)) } > 1 && b[0] == b'1' as u16;
    if us { Units { hot: true, speed: Speed::Mph } } else { Units { hot: false, speed: Speed::Kmh } }
}

impl Weather {
    fn town(&self) -> Option<&Town> {
        self.towns.get(self.at)
    }
    fn cast(&self) -> Option<&(i64, Cast)> {
        self.casts.get(&self.town()?.key())
    }
    fn file(&self, key: &str) -> PathBuf {
        self.dir.join("previsoes").join(format!("{key}.txt"))
    }
    fn side_w(&self) -> f32 {
        if self.size.0 >= 760.0 { 232.0 } else { 186.0 }
    }
    /// A lista de cidades, ou a de achados.
    fn list(&self) -> Rect {
        let top = BAR + 4.0 + 46.0;
        rect(PAD, top, self.side_w(), self.size.1 - top - FOOT - 4.0)
    }
    fn view(&self) -> Rect {
        let x = PAD * 2.0 + self.side_w();
        rect(x, BAR + 4.0, self.size.0 - x - 4.0, self.size.1 - BAR - 4.0 - FOOT)
    }
    fn plan(&self, w: f32) -> Plan {
        let days = self.cast().map_or(0, |(_, c)| c.ahead(c.now(unix())).len());
        plan(w, days, self.warning().is_some())
    }
    /// Por que o que se vê pode não ser o de agora.
    fn warning(&self) -> Option<String> {
        let (when, _) = self.cast()?;
        let why = self.wrong.as_ref()?;
        let at = data::here(*when);
        Some(match data::here(unix()).div_euclid(DAY) - at.div_euclid(DAY) {
            0 => tr!("{}. Esta é a previsão guardada de hoje às {}.", why, clock(at)),
            _ => tr!("{}. Esta é a previsão guardada de {}, às {}.", why, long_day(at.div_euclid(DAY)), clock(at)),
        })
    }
    fn hours<'a>(&self, c: &'a Cast) -> &'a [Hour] {
        match self.day {
            Some(d) => c.of_day(d),
            None => c.next(c.now(unix())),
        }
    }
    fn sub(&self, d: &mut Desk<Self>) {
        d.sub = if self.busy {
            tr!("Atualizando…").into()
        } else if let Some((t, _)) = self.cast() {
            tr!("Atualizado às {}", clock(data::here(*t)))
        } else {
            String::new()
        };
    }

    /// Busca a previsão das cidades, uma atrás da outra, fora da janela.
    fn pull(&mut self, d: &mut Desk<Self>, which: Vec<Town>) {
        if which.is_empty() {
            return;
        }
        (self.busy, self.tried) = (true, unix());
        let (tx, bell) = (self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            for t in which {
                let _ = tx.send(News::Cast(t.key(), net::cast(&t)));
                bell();
            }
            let _ = tx.send(News::End);
            bell();
        });
        self.sub(d);
        d.paint();
    }
    fn refresh(&mut self, d: &mut Desk<Self>) {
        if !self.busy {
            // A que está à vista vem primeiro.
            let mut v = self.towns.clone();
            if self.at < v.len() {
                v[..=self.at].rotate_right(1);
            }
            self.pull(d, v);
        }
    }
    fn came(&mut self, key: String, r: Answer<(String, String)>) {
        let r = r.and_then(|(main, air)| match data::read(&main) {
            Some(mut c) => {
                c.air = data::read_air(&air);
                Ok((c, main, air))
            }
            None => Err(tr!("O serviço de previsão não respondeu").to_string()),
        });
        match r {
            Ok((c, main, air)) => {
                self.wrong = None;
                // A cidade pode ter saído da lista enquanto a resposta vinha.
                if !self.towns.iter().any(|t| t.key() == key) {
                    return;
                }
                let flat = |s: &str| s.replace(['\r', '\n'], " ");
                smooth_base::lock::swap(&self.file(&key), format!("{}\n{}\n{}", unix(), flat(&main), flat(&air)).as_bytes());
                self.casts.insert(key, (unix(), c));
            }
            Err(e) => self.wrong = Some(e),
        }
    }
    fn load(&mut self) {
        for t in &self.towns {
            let read = || {
                let s = std::fs::read_to_string(self.file(&t.key())).ok()?;
                let mut l = s.lines();
                let (when, main, air) = (l.next()?.parse().ok()?, l.next()?, l.next().unwrap_or(""));
                Some((when, Cast { air: data::read_air(air), ..data::read(main)? }))
            };
            if let Some(c) = read() {
                self.casts.insert(t.key(), c);
            }
        }
    }

    fn open(&mut self, d: &mut Desk<Self>, i: usize) {
        self.at = i.min(self.towns.len().saturating_sub(1));
        (self.day, self.over) = (None, None);
        // O escolhido fica à vista na lista.
        let (y, h) = (self.at as f32 * TOWN, self.list().h);
        self.side = self.side.clamp((y + TOWN - h).max(0.0), y.max(0.0));
        self.sub(d);
        d.jump(0.0);
    }
    fn add(&mut self, d: &mut Desk<Self>, t: Town) {
        self.clear(d);
        if let Some(i) = self.towns.iter().position(|x| x.key() == t.key()) {
            return self.open(d, i);
        }
        if self.towns.len() >= MOST {
            return d.say(tr!("Cabem {} cidades. Tire uma para pôr outra.", MOST));
        }
        self.towns.push(t.clone());
        d.store();
        self.open(d, self.towns.len() - 1);
        self.pull(d, vec![t]);
    }
    fn clear(&mut self, d: &mut Desk<Self>) {
        self.query = Field::default();
        (self.found, self.pick) = (Found::Idle, 0);
        self.turn += 1;
        d.stop(ASK);
        d.paint();
    }
    fn typed(&mut self, d: &mut Desk<Self>) {
        self.turn += 1;
        self.pick = 0;
        // Com uma letra só, a procura não sabe responder.
        if self.query.string().trim().chars().count() < 2 {
            self.found = Found::Idle;
            d.stop(ASK);
        } else {
            if !matches!(self.found, Found::Towns(_)) {
                self.found = Found::Wait;
            }
            d.timer(ASK, 350);
        }
        d.paint();
    }
    fn ask(&mut self, d: &mut Desk<Self>) {
        let (tx, bell, turn, q) = (self.tx.clone(), d.bell(), self.turn, self.query.string().trim().to_string());
        std::thread::spawn(move || {
            let _ = tx.send(News::Towns(turn, net::towns(&q).map(|s| data::towns(&s))));
            bell();
        });
    }
    fn searching(&self) -> bool {
        !self.query.string().trim().is_empty()
    }
    /// Escolhe o dia seguinte ou o anterior; antes do primeiro estão as próximas 24 horas.
    fn step_day(&mut self, d: &mut Desk<Self>, by: i64) -> Result<()> {
        let Some((_, c)) = self.cast() else { return Ok(()) };
        let days: Vec<i64> = c.ahead(c.now(unix())).iter().map(|d| d.day).collect();
        let at = self.day.and_then(|d| days.iter().position(|x| *x == d)).map_or(-1, |i| i as i64);
        let to = (at + by).clamp(-1, days.len() as i64 - 1);
        self.choose(d, usize::try_from(to).ok().map(|i| days[i]))
    }
    /// Mostra as horas de um dia, e leva a vista até elas.
    fn choose(&mut self, d: &mut Desk<Self>, day: Option<i64>) -> Result<()> {
        (self.day, self.over) = (day, None);
        d.paint();
        let top = self.plan(self.view().w - 10.0).hours.y;
        if d.unrolled() > top {
            let m = d.theme.motion.sink();
            d.scroll_to(top - GAP, m)?;
        }
        Ok(())
    }

    fn draw_side(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let l = self.list();
        let f = rect(l.x, BAR + 4.0, l.w, 38.0);
        self.left = ui.field(p, f, '\u{E721}', tr!("Procurar cidade"), &self.query, true, Act::Search);
        if !self.query.is_empty() {
            ui.icon(p, rect(f.right() - 32.0, f.y + 6.0, 26.0, 26.0), '\u{E711}', false, "", Act::Clear);
        }
        let say = |p: &mut Painter, s: &str| p.text(s, rect(l.x + 6.0, l.y + 8.0, l.w - 12.0, 90.0), TextStyle { wrap: true, ..style(12.5, 400, pal.dim, Align::Left) });
        if self.searching() {
            match &self.found {
                Found::Idle => {}
                Found::Wait => say(p, tr!("Procurando…")),
                Found::Wrong(s) => say(p, s),
                Found::Towns(v) if v.is_empty() => say(p, &tr!("Nenhuma cidade com “{}”", self.query.string().trim())),
                Found::Towns(v) => {
                    for (i, t) in v.iter().enumerate() {
                        let r = rect(l.x, l.y + i as f32 * 50.0, l.w, 46.0);
                        if r.bottom() > l.bottom() {
                            break;
                        }
                        if i == self.pick {
                            p.fill(r, 12.0, pal.raised);
                        }
                        p.text(&t.name, rect(r.x + 12.0, r.y + 5.0, r.w - 24.0, 19.0), style(13.5, 600, pal.text, Align::Left));
                        p.text(&t.region, rect(r.x + 12.0, r.y + 24.0, r.w - 24.0, 16.0), style(11.5, 400, pal.dim, Align::Left));
                        ui.round(r, 12.0, Act::Found(i));
                    }
                }
            }
            return;
        }
        p.clip(l);
        let most = (self.towns.len() as f32 * TOWN - l.h).max(0.0);
        self.side = self.side.clamp(0.0, most);
        for (i, t) in self.towns.iter().enumerate() {
            let r = rect(l.x, l.y + i as f32 * TOWN - self.side, l.w, TOWN - 5.0);
            if r.bottom() < l.y || r.y > l.bottom() {
                continue;
            }
            if i == self.at {
                p.fill(r, 13.0, pal.raised);
            }
            let mut x = r.x + 12.0;
            let mut end = r.right() - 12.0;
            if let Some((_, c)) = self.casts.get(&t.key()) {
                let s = self.units.temp(c.temp);
                let w = p.measure(&s, 19.0, 500) + 2.0;
                p.text(&s, rect(end - w, r.y, w, r.h), style(19.0, 500, pal.text, Align::Right));
                end -= w + 8.0;
                if l.w > 200.0 {
                    sky::art(p, rect(x - 4.0, r.y + 9.0, 35.0, 35.0), data::sky(c.code), c.day, &pal);
                    x += 39.0;
                }
            }
            p.text(&t.name, rect(x, r.y + 8.0, end - x, 20.0), style(13.5, 600, pal.text, Align::Left));
            p.text(&t.region, rect(x, r.y + 28.0, end - x, 16.0), style(11.5, 400, pal.dim, Align::Left));
            let (a, b) = (r.y.max(l.y), r.bottom().min(l.bottom()));
            ui.round(rect(r.x, a, r.w, b - a), 13.0, Act::Town(i));
        }
        p.unclip();
    }
    fn draw_hero(&self, p: &Painter, ui: &Ui<Act>, r: Rect, t: &Town, c: &Cast) {
        let (pal, u) = (ui.pal, self.units);
        let now = c.now(unix());
        let small = r.w < 520.0;
        let side = if small { 84.0 } else { 148.0 };
        sky::art(p, rect(r.right() - side - 6.0, r.y, side, side), data::sky(c.code), c.day, &pal);
        let w = r.w - side - 16.0;
        p.text(&t.name, rect(r.x + 4.0, r.y, w, 28.0), style(21.0, 650, pal.text, Align::Left));
        let sub = [t.region.as_str(), &tr!("{} lá", clock(now))].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        p.text(&sub, rect(r.x + 4.0, r.y + 28.0, w, 18.0), style(12.5, 400, pal.dim, Align::Left));
        let big = u.temp(c.temp);
        let wide = p.measure(&big, 78.0, 300);
        p.text(&big, rect(r.x, r.y + 48.0, wide + 10.0, 100.0), style(78.0, 300, pal.text, Align::Left));
        let x = r.x + wide + 14.0;
        let w = if small { r.right() - x } else { r.right() - side - 16.0 - x };
        let y = r.y + if small { 82.0 } else { 66.0 };
        p.text(data::says(c.code), rect(x, y, w, 24.0), style(16.5, 600, pal.text, Align::Left));
        let mut lines = vec![];
        if let Some(f) = c.feels {
            lines.push(tr!("Sensação de {}", u.temp(f)));
        }
        if let Some(d) = c.ahead(now).first() {
            lines.push(tr!("Máxima {} · Mínima {}", u.temp(d.high), u.temp(d.low)));
        }
        for (i, s) in lines.iter().enumerate() {
            p.text(s, rect(x, y + 25.0 + i as f32 * 19.0, w, 19.0), style(13.0, 450, pal.dim, Align::Left));
        }
    }
    /// O meio de cada hora no gráfico.
    fn slot(r: Rect, n: usize) -> (f32, f32) {
        let (a, b) = (r.x + 34.0, r.right() - 34.0);
        (a, (b - a) / (n.max(2) - 1) as f32)
    }
    fn draw_hours(&self, p: &Painter, ui: &mut Ui<Act>, r: Rect, c: &Cast) {
        let (pal, u) = (ui.pal, self.units);
        ui.card(p, r);
        let v = self.hours(c);
        let title = match self.day {
            Some(d) => upper(&long_day(d)),
            None => tr!("Próximas 24 horas").into(),
        };
        let mut x = r.x + 16.0;
        if self.day.is_some() {
            ui.icon(p, rect(r.x + 8.0, r.y + 8.0, 28.0, 28.0), '\u{E72B}', false, tr!("Voltar às próximas 24 horas (Esc)"), Act::Now);
            x += 24.0;
        }
        let long = p.measure(&title, 13.5, 650);
        p.text(&title, rect(x, r.y + 12.0, (r.right() - x - 12.0).min(long + 4.0), 20.0), style(13.5, 650, pal.text, Align::Left));
        if v.len() < 2 {
            return p.text(tr!("Sem as horas deste dia"), r, style(13.0, 400, pal.dim, Align::Center));
        }
        let (from, step) = Self::slot(r, v.len());
        let at = |i: usize| from + i as f32 * step;
        let line = rect(from, r.y + 94.0, step * (v.len() - 1) as f32, 40.0);
        let floor = r.y + 186.0;
        // As barras primeiro: a linha passa por cima.
        let water = sky::rain(&pal);
        for (i, h) in v.iter().enumerate() {
            let high = h.rain.unwrap_or(0.0) / 100.0 * 34.0;
            if high > 0.5 {
                let w = (step * 0.56).clamp(4.0, 16.0);
                p.fill(rect(at(i) - w / 2.0, floor - high, w, high), 3.0, water.alpha(if self.over == Some(i) { 0.9 } else { 0.5 }));
            }
        }
        p.fill(rect(r.x + 16.0, floor, r.w - 32.0, 1.0), 0.0, pal.line);
        let ends = span(v.iter().map(|h| h.temp));
        let parts: Vec<f32> = v.iter().map(|h| part(h.temp, ends)).collect();
        let mean = v.iter().map(|h| h.temp).sum::<f32>() / v.len() as f32;
        let col = if pal.dark { sky::warm(mean) } else { sky::warm(mean).mix(Color::BLACK, 0.18) };
        p.chart(line, &data::smooth(&parts), 2.4, col, true);
        let every = if step * 3.0 >= 62.0 { 3 } else { 4 };
        for (i, h) in v.iter().enumerate().step_by(every) {
            let x = at(i);
            sky::art(p, rect(x - 14.0, r.y + 40.0, 28.0, 28.0), data::sky(h.code), h.day, &pal);
            let y = line.bottom() - parts[i] * line.h;
            p.circle(x, y, 3.2, col);
            p.text(&u.temp(h.temp), rect(x - 26.0, y - 23.0, 52.0, 18.0), style(12.5, 600, pal.text, Align::Center));
            let now = self.day.is_none() && i == 0;
            p.text(if now { tr!("Agora").to_string() } else { clock(h.at) }.as_str(), rect(x - 30.0, floor + 9.0, 60.0, 18.0), style(11.5, if now { 600 } else { 400 }, if now { pal.text } else { pal.dim }, Align::Center));
            if let Some(q) = h.rain.filter(|q| *q >= 10.0) {
                p.text(&format!("{q:.0}%"), rect(x - 24.0, floor - q / 100.0 * 34.0 - 16.0, 48.0, 15.0), style(10.5, 600, water, Align::Center));
            }
        }
        // O que se lê com o ponteiro numa hora.
        let s = match self.over.and_then(|i| Some((i, v.get(i)?))) {
            Some((i, h)) => {
                let y = line.bottom() - parts[i] * line.h;
                p.fill(rect(at(i) - 0.5, r.y + 72.0, 1.0, floor - r.y - 72.0), 0.0, pal.faint);
                p.circle(at(i), y, 5.0, pal.text);
                let rain = h.rain.map(|q| tr!("Chuva {}%", format!("{q:.0}")));
                [Some(clock(h.at)), Some(u.temp(h.temp)), Some(data::says(h.code).to_string()), rain].into_iter().flatten().collect::<Vec<_>>().join(" · ")
            }
            None => tr!("Temperatura e chance de chuva").into(),
        };
        let x = x + long + 16.0;
        p.text(&s, rect(x, r.y + 12.0, r.right() - 16.0 - x, 20.0), style(12.0, 450, if self.over.is_some() { pal.text } else { pal.faint }, Align::Right));
    }
    fn draw_days(&self, p: &Painter, ui: &mut Ui<Act>, r: Rect, days: &[Date], today: i64) {
        let (pal, u) = (ui.pal, self.units);
        ui.card(p, r);
        p.text(&tr!("Próximos {} dias", days.len()), rect(r.x + 16.0, r.y + 12.0, r.w - 32.0, 20.0), style(13.5, 650, pal.text, Align::Left));
        let ends = days.iter().fold((f32::MAX, f32::MIN), |(a, b), d| (a.min(d.low), b.max(d.high)));
        for (i, d) in days.iter().enumerate() {
            let q = rect(r.x + 6.0, r.y + 40.0 + i as f32 * LINE, r.w - 12.0, LINE);
            if self.day == Some(d.day) {
                p.fill(q.inset(0.0, 1.0), 11.0, pal.raised);
            }
            let name = if d.day == today { tr!("Hoje").to_string() } else { format!("{} {}", upper(short_day(d.day)), data::civil(d.day).2) };
            p.text(&name, rect(q.x + 10.0, q.y, 56.0, q.h), style(13.0, if d.day == today { 650 } else { 500 }, pal.text, Align::Left));
            sky::art(p, rect(q.x + 68.0, q.y + 6.0, 28.0, 28.0), data::sky(d.code), true, &pal);
            if let Some(c) = d.chance.filter(|c| *c >= 10.0) {
                p.text(&format!("{c:.0}%"), rect(q.x + 99.0, q.y, 34.0, q.h), style(11.5, 600, sky::rain(&pal), Align::Left));
            }
            p.text(&u.temp(d.low), rect(q.x + 130.0, q.y, 40.0, q.h), style(13.0, 500, pal.dim, Align::Right));
            p.text(&u.temp(d.high), rect(q.right() - 50.0, q.y, 40.0, q.h), style(13.0, 600, pal.text, Align::Right));
            let bar = rect(q.x + 180.0, q.cy() - 3.0, q.w - 180.0 - 54.0, 6.0);
            p.fill(bar, 3.0, pal.track);
            let (a, b) = (part(d.low, ends) * bar.w, part(d.high, ends) * bar.w);
            p.fill_gradient(rect(bar.x + a, bar.y, (b - a).max(6.0), bar.h), 3.0, &[(0.0, sky::warm(d.low)), (1.0, sky::warm(d.high))], true);
            ui.round(q.inset(0.0, 1.0), 10.0, Act::Day(d.day));
        }
    }
    fn draw_grid(&self, p: &Painter, ui: &Ui<Act>, r: Rect, cols: usize, c: &Cast) {
        let (pal, u) = (ui.pal, self.units);
        let now = c.now(unix());
        let (hour, today) = (c.next(now).first(), c.ahead(now).first());
        let none = || ("–".to_string(), tr!("Sem dados").to_string());
        let some = |v: Option<(String, String)>| v.unwrap_or_else(none);
        let ways = [tr!("Norte"), tr!("Nordeste"), tr!("Leste"), tr!("Sudeste"), tr!("Sul"), tr!("Sudoeste"), tr!("Oeste"), tr!("Noroeste")];
        let wind = c.wind.map(|w| {
            let way = c.from.map(|f| ways[compass(f)]);
            let gust = c.gust.map(|g| tr!("rajadas {}", u.wind(g)));
            (format!("{} {}", u.wind(w), u.unit()), [way.map(str::to_string), gust].into_iter().flatten().collect::<Vec<_>>().join(" · "))
        });
        let uv = hour.and_then(|h| h.uv).map(|v| {
            let b = band(v.round(), &[(3.0, tr!("Baixo")), (6.0, tr!("Moderado")), (8.0, tr!("Alto")), (11.0, tr!("Muito alto"))], tr!("Extremo"));
            (format!("{v:.0}"), today.and_then(|d| d.uv).map_or(b.into(), |m| tr!("{} · máx. {}", b, format!("{m:.0}"))))
        });
        let sun = today.map(|d| (d.rise.map_or("–".into(), clock), d.set.map_or("–".into(), clock)));
        let all: [(char, &str, (String, String)); CARDS] = [
            ('\u{E81D}', tr!("Vento"), some(wind)),
            ('\u{EB42}', tr!("Umidade"), some(c.humid.map(|h| (format!("{h:.0}%"), band(h, &[(30.0, tr!("Ar seco")), (61.0, tr!("Confortável"))], tr!("Ar úmido")).into())))),
            (' ', tr!("Chuva hoje"), some(today.and_then(|d| Some((data::water(d.rain?), d.chance.map_or(String::new(), |c| tr!("Chance de {}%", format!("{c:.0}")))))))),
            (' ', tr!("Sol"), sun.unwrap_or_else(none)),
            ('\u{E706}', tr!("Índice UV"), some(uv)),
            ('\u{E9D9}', tr!("Pressão"), some(c.press.map(|v| (format!("{v:.0} hPa"), band(v, &[(1009.0, tr!("Baixa")), (1021.0, tr!("Normal"))], tr!("Alta")).into())))),
            ('\u{E7B3}', tr!("Visibilidade"), some(hour.and_then(|h| h.sight).map(|m| (u.far(m), band(m, &[(1000.0, tr!("Muito ruim")), (4000.0, tr!("Ruim")), (10000.0, tr!("Razoável"))], tr!("Boa")).into())))),
            ('\u{E95E}', tr!("Qualidade do ar"), some(c.air.map(|a| (format!("{a:.0}"), band(a, &[(20.0, tr!("Boa")), (40.0, tr!("Razoável")), (60.0, tr!("Moderada")), (80.0, tr!("Ruim")), (100.0, tr!("Muito ruim"))], tr!("Péssima")).into())))),
        ];
        let rows = CARDS.div_ceil(cols);
        let high = (r.h - (rows - 1) as f32 * GAP) / rows as f32;
        let w = (r.w - (cols - 1) as f32 * GAP) / cols as f32;
        for (i, (icon, name, (big, sub))) in all.iter().enumerate() {
            let q = rect(r.x + (i % cols) as f32 * (w + GAP), r.y + (i / cols) as f32 * (high + GAP), w, high);
            ui.card(p, q);
            let t = q.inset(13.0, 0.0);
            let y = q.y + (q.h - CARD) / 2.0;
            match (i, c.from) {
                // O vento mostra para onde sopra.
                (0, Some(f)) if c.wind.is_some() => {
                    let (s, k) = (f.to_radians() + std::f32::consts::PI).sin_cos();
                    let (x, y) = (t.x + 7.0, y + 22.0);
                    let at = |a: f32, b: f32| (x + a * s - b * k, y - a * k - b * s);
                    p.line(&[at(-7.0, 0.0), at(7.0, 0.0)], 1.6, pal.accent);
                    p.line(&[at(2.0, -4.0), at(7.0, 0.0), at(2.0, 4.0)], 1.6, pal.accent);
                }
                (2, _) => [2.0, 7.5, 13.0].iter().for_each(|x| p.line(&[(t.x + x + 1.5, y + 17.0), (t.x + x - 1.5, y + 27.0)], 1.8, pal.accent)),
                // O sol no horizonte.
                (3, _) => {
                    p.arc(t.x + 7.5, y + 25.0, 5.0, 1.6, 0.75, 1.25, pal.accent);
                    p.line(&[(t.x, y + 27.5), (t.x + 15.0, y + 27.5)], 1.6, pal.accent);
                    p.line(&[(t.x + 7.5, y + 14.5), (t.x + 7.5, y + 16.5)], 1.6, pal.accent);
                }
                _ => p.icon(*icon, rect(t.x, y + 14.0, 15.0, 16.0), 13.0, pal.accent),
            }
            p.text(name, rect(t.x + 21.0, y + 13.0, t.w - 21.0, 18.0), style(12.0, 500, pal.dim, Align::Left));
            if i == 3 && today.is_some() {
                for (n, (icon, s)) in [('\u{E74A}', big), ('\u{E74B}', sub)].into_iter().enumerate() {
                    let y = y + 37.0 + n as f32 * 24.0;
                    p.icon(icon, rect(t.x, y, 15.0, 22.0), 11.0, pal.dim);
                    p.text(s, rect(t.x + 21.0, y, t.w - 21.0, 22.0), style(16.0, 600, pal.text, Align::Left));
                }
                continue;
            }
            p.text(big, rect(t.x, y + 35.0, t.w, 28.0), style(21.0, 600, pal.text, Align::Left));
            p.text(sub, rect(t.x, y + 64.0, t.w, 18.0), style(11.5, 400, pal.dim, Align::Left));
        }
    }
    /// Que hora do gráfico está sob o ponteiro.
    fn point(&self, d: &Desk<Self>, x: f32, y: f32) -> Option<usize> {
        let v = self.view();
        let (_, c) = self.cast().filter(|_| v.contains(x, y))?;
        let r = self.plan(v.w - 10.0).hours;
        let n = self.hours(c).len();
        let (x, y) = (x - v.x, y - v.y + d.unrolled());
        let (from, step) = Self::slot(r, n);
        let i = ((x - from) / step).round();
        (n > 1 && y > r.y + 38.0 && y < r.bottom() && i >= 0.0 && i < n as f32).then_some(i as usize)
    }
}

impl Program for Weather {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothWeather", name: "Clima", folder: if cfg!(debug_assertions) { "Smooth Weather Teste" } else { "Smooth Weather" }, icon: '\u{E706}', size: (940.0, 700.0), min: (620.0, 480.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, rx) = channel();
        let scene = std::env::var("SMOOTH_WEATHER_TEMPO").unwrap_or_default();
        let towns = match cfg!(debug_assertions) {
            true if scene == "vazio" => vec![],
            true => fake::home(),
            false => data::read_towns(d.saved("cidades").unwrap_or("")),
        };
        let mut units = native();
        if let Some(t) = d.saved("graus") {
            units.hot = t == "F";
        }
        if let Some(s) = d.saved("vento").and_then(|s| SPEEDS.iter().find(|x| x.1 == s)) {
            units.speed = s.0;
        }
        let mut s = Weather {
            dir: shell::folder(Self::ABOUT.folder).unwrap_or_default(),
            towns,
            at: 0,
            casts: HashMap::new(),
            units,
            query: Field::default(),
            left: 0.0,
            found: Found::Idle,
            pick: 0,
            turn: 0,
            day: None,
            over: None,
            side: 0.0,
            wrong: None,
            busy: false,
            tried: 0,
            gone: vec![],
            size: d.size,
            tx,
            rx,
        };
        if cfg!(debug_assertions) {
            // Sem rede, a foto mostra o que ficou de cinco horas atrás.
            if scene == "sem-rede" {
                let then = unix() - 5 * 3600;
                for t in &s.towns {
                    s.casts.insert(t.key(), (then, data::read(&fake::make(t, "parcial", then).0).unwrap_or_default()));
                }
            }
        } else {
            s.load();
        }
        s.refresh(d);
        d.timer(TICK, 60_000);
        Ok(s)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("cidades", data::write_towns(&self.towns)), ("graus", if self.units.hot { "F" } else { "C" }.into()), ("vento", self.units.unit().into())]
    }
    fn placed(&mut self, d: &mut Desk<Self>, _: bool) -> Result<()> {
        self.size = d.size;
        d.free = 90.0;
        Ok(())
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, (w, h)) = (ui.pal, ui.size);
        if let Some((_, c)) = self.cast() {
            let now = c.now(unix());
            let near = |t: Option<i64>| t.is_some_and(|t| (t - now).abs() < 50);
            let edge = c.ahead(now).first().is_some_and(|d| near(d.rise) || near(d.set));
            let col = sky::air(data::sky(c.code), c.day, edge);
            p.fill_gradient(rect(0.0, 0.0, w, h), 0.0, &[(0.0, col.alpha(0.34)), (0.55, col.alpha(0.13)), (1.0, col.alpha(0.03))], false);
        }
        let b = ui.bar;
        let y = b.cy() - 17.0;
        ui.icon(p, rect(b.right() - 36.0, y, 34.0, 34.0), '\u{E712}', false, tr!("Unidades"), Act::More);
        if !self.towns.is_empty() {
            ui.icon(p, rect(b.right() - 74.0, y, 34.0, 34.0), '\u{E72C}', false, tr!("Atualizar (F5)"), Act::Refresh);
        }
        self.draw_side(p, ui);
        let s = tr!("Dados: Open-Meteo.com (CC BY 4.0)");
        let r = rect(w - 16.0 - p.measure(s, 11.0, 400) - 12.0, h - FOOT + 4.0, p.measure(s, 11.0, 400) + 14.0, 22.0);
        p.text(s, r, style(11.0, 400, pal.dim, Align::Center));
        ui.round(r, 10.0, Act::Credit);

        if self.cast().is_none() {
            let v = self.view();
            let (title, body) = match (self.towns.is_empty(), &self.wrong) {
                (true, _) => (tr!("Procure a sua cidade").to_string(), tr!("Escreva o nome dela à esquerda. O programa não usa a sua localização: só a cidade que você escolher vai para o serviço de previsão.").to_string()),
                (_, Some(s)) if !self.busy => (s.clone(), tr!("Ainda não há uma previsão guardada desta cidade. Aperte F5 para tentar de novo.").into()),
                _ => (tr!("Buscando a previsão…").into(), String::new()),
            };
            let r = v.center(v.w.min(360.0), 220.0);
            sky::art(p, rect(r.cx() - 48.0, r.y, 96.0, 96.0), data::Sky::Partly, true, &pal);
            p.text(&title, rect(r.x, r.y + 108.0, r.w, 26.0), style(18.0, 650, pal.text, Align::Center));
            p.text(&body, rect(r.x, r.y + 140.0, r.w, 80.0), TextStyle { wrap: true, ..style(13.0, 400, pal.dim, Align::Center) });
        }
    }
    fn body(&mut self, _: (f32, f32)) -> Option<(Rect, f32)> {
        self.cast()?;
        let v = self.view();
        let q = self.plan(v.w - 10.0);
        Some((v, q.days.bottom().max(q.grid.bottom()) + 8.0))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (Some(t), Some((_, c))) = (self.town(), self.cast()) else { return };
        let (pal, now) = (ui.pal, c.now(unix()));
        let q = self.plan(ui.size.0 - 10.0);
        if let Some(s) = self.warning() {
            p.fill(q.warn, 12.0, pal.warn.alpha(0.16));
            p.icon('\u{E7BA}', rect(q.warn.x + 12.0, q.warn.y, 18.0, q.warn.h), 14.0, pal.warn);
            p.text(&s, rect(q.warn.x + 40.0, q.warn.y, q.warn.w - 52.0, q.warn.h), style(12.5, 500, pal.text, Align::Left));
        }
        self.draw_hero(p, ui, q.hero, t, c);
        self.draw_hours(p, ui, q.hours, c);
        let days = c.ahead(now);
        if days.is_empty() {
            p.text(tr!("A previsão guardada já passou"), q.days, style(13.0, 400, pal.dim, Align::Center));
        } else {
            self.draw_days(p, ui, q.days, days, now.div_euclid(DAY));
        }
        self.draw_grid(p, ui, q.grid, q.cols, c);
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        if a == Act::Search && !end {
            let i = d.gfx.shared.char_at(&self.query.string(), 13.0, 400, at.0 - self.left);
            self.query.mark(i, i);
        }
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Search => {}
            Act::Clear => self.clear(d),
            Act::Town(i) => self.open(d, i),
            Act::Found(i) => {
                if let Found::Towns(v) = &self.found {
                    if let Some(t) = v.get(i).cloned() {
                        self.add(d, t);
                    }
                }
            }
            Act::First(i) => {
                let t = self.towns.remove(i);
                self.towns.insert(0, t);
                d.store();
                self.open(d, 0);
                d.say(tr!("Esta abre primeiro"));
            }
            Act::Drop(i) => {
                let t = self.towns.remove(i);
                let _ = std::fs::remove_file(self.file(&t.key()));
                d.say(tr!("{} saiu da lista. Ctrl+Z traz de volta.", t.name));
                self.gone.push((i, t));
                d.store();
                let to = if self.at > i { self.at - 1 } else { self.at };
                self.open(d, to);
            }
            Act::Undo => {
                if let Some((i, t)) = self.gone.pop().filter(|g| self.towns.iter().all(|t| t.key() != g.1.key())) {
                    let i = i.min(self.towns.len());
                    self.towns.insert(i, t.clone());
                    d.store();
                    self.open(d, i);
                    self.pull(d, vec![t]);
                }
            }
            Act::Refresh => self.refresh(d),
            Act::More => {
                let on = |yes: bool| if yes { '\u{E73E}' } else { ' ' };
                let mut v = vec![row(on(!self.units.hot), tr!("Graus Celsius (°C)"), "", Act::Hot(false)), row(on(self.units.hot), tr!("Graus Fahrenheit (°F)"), "", Act::Hot(true)), Row::Line];
                v.extend([tr!("Quilômetros por hora (km/h)"), tr!("Metros por segundo (m/s)"), tr!("Milhas por hora (mph)")].into_iter().zip(SPEEDS).map(|(s, (k, _))| row(on(self.units.speed == k), s, "", Act::Speed(k))));
                d.menu((d.size.0 - 130.0, 50.0), &v)?;
            }
            Act::Hot(h) => {
                self.units.hot = h;
                d.store();
                d.paint();
            }
            Act::Speed(s) => {
                self.units.speed = s;
                d.store();
                d.paint();
            }
            Act::Day(x) => self.choose(d, (self.day != Some(x)).then_some(x))?,
            Act::Now => self.choose(d, None)?,
            Act::Credit => ops::browse(SITE),
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => {
                while let Ok(n) = self.rx.try_recv() {
                    match n {
                        News::Cast(k, r) => self.came(k, r),
                        News::End => self.busy = false,
                        News::Towns(t, r) if t == self.turn => self.found = r.map_or_else(Found::Wrong, Found::Towns),
                        News::Towns(..) => {}
                    }
                }
                self.sub(d);
                d.paint();
            }
            Ev::Timer(TICK) => {
                if unix() - self.tried >= if self.wrong.is_some() { RETRY } else { EVERY } {
                    self.refresh(d);
                }
                d.paint();
            }
            Ev::Timer(ASK) => {
                d.stop(ASK);
                self.ask(d);
            }
            Ev::Move(x, y) => {
                let on = self.point(d, x as f32 / d.k, y as f32 / d.k);
                if std::mem::replace(&mut self.over, on) != on {
                    d.paint();
                }
            }
            Ev::Leave => {
                if self.over.take().is_some() {
                    d.paint();
                }
            }
            Ev::Wheel(n, x, y) if self.list().contains(x as f32 / d.k, y as f32 / d.k) => {
                self.side -= n as f32 / 120.0 * TOWN;
                d.paint();
            }
            Ev::Menu(x, y) => {
                let (at, l) = ((x as f32 / d.k, y as f32 / d.k), self.list());
                let i = ((at.1 - l.y + self.side) / TOWN) as usize;
                if l.contains(at.0, at.1) && !self.searching() && i < self.towns.len() {
                    let mut v = vec![];
                    if i > 0 {
                        v.push(row('\u{E74A}', tr!("Abrir esta primeiro"), "", Act::First(i)));
                    }
                    v.push(Row::Item(Item { icon: '\u{E74D}', text: tr!("Tirar da lista"), keys: if i == self.at { "Del" } else { "" }, on: true, red: true, act: Act::Drop(i) }));
                    d.menu(at, &v)?;
                }
            }
            Ev::Char(c) if !c.is_control() => {
                self.query.insert(&c.to_string());
                self.typed(d);
            }
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                let (ctrl, shift, idle) = (win::held(VK_CONTROL), win::held(VK_SHIFT), !self.searching());
                match k {
                    VK_F5 => self.refresh(d),
                    VK_Z if ctrl => self.act(d, Act::Undo)?,
                    VK_V if ctrl => {
                        if let Some(s) = ops::text() {
                            self.query.insert(s.lines().next().unwrap_or("").trim());
                            self.typed(d);
                        }
                    }
                    VK_ESCAPE if !self.query.is_empty() => self.clear(d),
                    VK_ESCAPE if self.day.is_some() => self.choose(d, None)?,
                    VK_RETURN if !idle => self.act(d, Act::Found(self.pick))?,
                    VK_UP | VK_DOWN if !idle => {
                        if let Found::Towns(v) = &self.found {
                            self.pick = if k == VK_UP { self.pick.saturating_sub(1) } else { (self.pick + 1).min(v.len().saturating_sub(1)) };
                            d.paint();
                        }
                    }
                    VK_UP => self.open(d, self.at.saturating_sub(1)),
                    VK_DOWN => self.open(d, self.at + 1),
                    VK_LEFT if self.query.is_empty() => self.step_day(d, -1)?,
                    VK_RIGHT if self.query.is_empty() => self.step_day(d, 1)?,
                    VK_PRIOR | VK_NEXT => {
                        let by = self.view().h * if k == VK_PRIOR { -0.8 } else { 0.8 };
                        let m = d.theme.motion.sink();
                        d.scroll_to(d.unrolled() + by, m)?;
                    }
                    VK_DELETE if self.query.is_empty() && self.at < self.towns.len() => self.act(d, Act::Drop(self.at))?,
                    _ => match self.query.key(k, ctrl, shift) {
                        Did::Changed => self.typed(d),
                        _ => d.paint(),
                    },
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn main() {
    shell::run::<Weather>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn as_partes_nao_se_cobrem() {
        for w in [390.0, 480.0, 599.0, 600.0, 690.0, 1400.0] {
            for warn in [false, true] {
                let q = plan(w, 10, warn);
                let all = [q.warn, q.hero, q.hours, q.days, q.grid];
                for (i, a) in all.iter().enumerate() {
                    assert!(a.right() <= w + 0.5);
                    for b in &all[i + 1..] {
                        assert!(a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y, "{w}: {a:?} {b:?}");
                    }
                }
            }
        }
    }
    #[test]
    fn faixas() {
        let f = |v| band(v, &[(3.0, "a"), (6.0, "b")], "c");
        assert_eq!((f(2.9), f(3.0), f(6.0)), ("a", "b", "c"));
        assert_eq!(upper("às dez"), "Às dez");
    }
}
