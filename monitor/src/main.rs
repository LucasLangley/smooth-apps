//! O uso do computador ao longo do tempo: processador, memória, discos, rede, placa de vídeo e os contadores do Windows.
#![windows_subsystem = "windows"]
mod fake;
mod meter;
mod panel;
mod past;

use meter::{num, parts, path, percent, rate, Dev, Frame, Kind, Order};
use past::{top, top_bytes, Past};
use smooth_base::field::{Did, Field};
use smooth_base::shell::{self, About, Desk, Program, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::menu::{Item, Row};
use smooth_base::{boot, files, lang, ops, pick, style, tr};
use smooth_compose::{Align, Painter};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Show(usize),
    Span(usize),
    Cores(bool),
    Pause,
    Record,
    Copy,
    Tasks,
    Add,
    Remove(usize),
    Field,
    Choose(usize),
    Back,
    Fact(usize),
    /// O menu do painel que fica na tela, e o que há nele.
    Float,
    FloatOn,
    FloatItem(usize),
    FloatTall,
    FloatThru,
    FloatBoot,
}
/// A escolha de um contador: o assunto, depois o quê, depois de quem.
#[derive(Default)]
struct Choice {
    field: Field,
    topics: Vec<String>,
    topic: Option<String>,
    what: Vec<String>,
    who: Vec<String>,
    chosen: Option<String>,
    at: usize,
    /// Esperando o Windows responder.
    wait: bool,
}
enum Heard {
    Topics(Vec<String>),
    Items(String, Vec<String>, Vec<String>),
}
/// O que está sendo guardado numa planilha.
struct Log {
    file: std::fs::File,
    path: PathBuf,
    devs: Vec<(String, bool)>,
    mine: Vec<String>,
    rows: usize,
}
impl Log {
    /// As colunas ficam as mesmas até o fim, mesmo que um aparelho saia no meio.
    fn begin(p: &Path, devs: &[Dev], mine: Vec<String>) -> std::io::Result<Log> {
        let mut file = std::fs::File::create(p)?;
        // A marca no começo diz ao Excel que os acentos são UTF-8.
        write!(file, "\u{feff}{}\r\n", heads(devs, &mine).iter().map(|s| cell(s)).collect::<Vec<_>>().join(sep()))?;
        Ok(Log { file, path: p.into(), devs: devs.iter().map(|d| (d.id.clone(), d.flow())).collect(), mine, rows: 0 })
    }
    fn row(&mut self, at: &str, devs: &[Dev], mine: &[(&str, Option<f64>)]) {
        let n = |x: f64| if x.fract() == 0.0 { format!("{x:.0}") } else { format!("{x:.2}").replace('.', lang::comma()) };
        let mut v = vec![at.to_string()];
        for (id, flow) in &self.devs {
            let d = devs.iter().find(|d| d.id == *id);
            for i in 0..1 + *flow as usize {
                v.push(d.map_or(String::new(), |d| n(if *flow { d.now[i].round() } else { d.now[i] } as f64)));
            }
        }
        for p in &self.mine {
            v.push(mine.iter().find(|m| m.0 == p).and_then(|m| m.1).map_or(String::new(), n));
        }
        if write!(self.file, "{}\r\n", v.join(sep())).is_ok() {
            self.rows += 1;
        }
    }
}
struct App {
    devs: Vec<Dev>,
    past: HashMap<String, [Past; 2]>,
    cores: Vec<Past>,
    /// Os contadores escolhidos.
    mine: Vec<(String, Past, Option<f64>)>,
    /// O escolhido na lista. O último cartão é o dos contadores.
    on: String,
    span: usize,
    split: bool,
    hush: bool,
    /// Onde o ponteiro está, e onde ficou o gráfico.
    mouse: Option<(f32, f32)>,
    choice: Option<Choice>,
    left: f32,
    held: bool,
    log: Option<Log>,
    count: usize,
    order: Option<Sender<Order>>,
    rx: Option<Receiver<Frame>>,
    tell: Sender<Heard>,
    heard: Receiver<Heard>,
}
const TICK: usize = MINE;
const LIST: f32 = 248.0;
const ROW: f32 = 70.0;
const LINE: f32 = 40.0;
const TOP: f32 = BAR + 4.0;
const SPANS: [usize; 3] = [60, 600, 3600];
const MINE_ID: &str = "contadores";
/// Mais que isto num gráfico só, ninguém entende.
const MANY: usize = 8;

fn hue(pal: &Palette, i: usize) -> Color {
    let (h, _, _) = pal.accent.hsl();
    Color::from_hsl((h + [0.0, 160.0, 200.0, 285.0, 100.0, 240.0, 320.0, 60.0][i % 8]) % 360.0, 0.7, if pal.dark { 0.66 } else { 0.44 })
}
fn glyph(k: Kind) -> char {
    match k {
        Kind::Cpu => '\u{E950}',
        Kind::Mem => '\u{E964}',
        Kind::Disk => '\u{EDA2}',
        Kind::Net => '\u{E839}',
        Kind::Gpu => '\u{E7F4}',
    }
}
/// O teto de um contador: o que se mede em porcentagem vai até 100.
fn ceiling(p: &str, most: f32) -> f32 {
    if p.contains('%') && most <= 100.0 { 100.0 } else { top(most) }
}
fn cell(s: &str) -> String {
    if s.contains([';', ',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.into() }
}
/// As colunas da planilha: a hora, cada parte e cada contador.
fn heads(devs: &[Dev], mine: &[String]) -> Vec<String> {
    let mut v = vec![tr!("Hora").to_string()];
    for d in devs {
        match d.kind {
            Kind::Disk => v.extend([tr!("{}, lendo (B/s)", d.name), tr!("{}, gravando (B/s)", d.name)]),
            Kind::Net => v.extend([tr!("{}, baixando (B/s)", d.name), tr!("{}, enviando (B/s)", d.name)]),
            _ => v.push(format!("{} (%)", d.name)),
        }
    }
    v.extend(mine.iter().cloned());
    v
}
fn sep() -> &'static str {
    if lang::comma() == "," { ";" } else { "," }
}
impl App {
    fn history(&self) -> usize {
        SPANS[self.span.min(2)]
    }
    fn dev(&self) -> Option<&Dev> {
        self.devs.iter().find(|d| d.id == self.on)
    }
    fn on_mine(&self) -> bool {
        self.on == MINE_ID
    }
    /// Uma medida nova.
    fn take(&mut self, f: Frame) {
        for d in &f.devs {
            let p = self.past.entry(d.id.clone()).or_default();
            p[0].push(d.now[0]);
            p[1].push(d.now[1]);
            if d.kind == Kind::Cpu {
                self.cores.resize(d.parts.len(), Past::default());
                self.cores.iter_mut().zip(&d.parts).for_each(|(p, v)| p.push(*v));
            }
        }
        // O que foi desligado continua andando, vazio, enquanto houver o que mostrar dele.
        for (id, p) in &mut self.past {
            if f.devs.iter().all(|d| d.id != *id) {
                p.iter_mut().for_each(|p| p.push(f32::NAN));
            }
        }
        self.past.retain(|_, p| p[0].last(3600).any(|v| v.is_finite()));
        // Enquanto a troca de contadores não chega lá, a conta pode não bater.
        if f.mine.len() == self.mine.len() {
            for (m, v) in self.mine.iter_mut().zip(&f.mine) {
                m.1.push(v.map_or(f32::NAN, |v| v as f32));
                m.2 = *v;
            }
        }
        self.devs = f.devs;
        if !self.on_mine() && self.dev().is_none() {
            self.on = self.devs.first().map_or(MINE_ID.into(), |d| d.id.clone());
        }
        self.count += 1;
        self.write();
    }
    fn write(&mut self) {
        if let Some(l) = &mut self.log {
            l.row(&clock(), &self.devs, &self.mine.iter().map(|m| (m.0.as_str(), m.2)).collect::<Vec<_>>());
        }
    }
    fn watch(&self) {
        if let Some(o) = &self.order {
            let _ = o.send(Order::Watch(self.mine.iter().map(|m| m.0.clone()).collect()));
        }
    }
    fn go(&mut self, d: &mut Desk<Self>, id: String) {
        self.on = id;
        self.choice = None;
        d.paint();
    }
    fn index(&self) -> usize {
        self.devs.iter().position(|d| d.id == self.on).unwrap_or(self.devs.len())
    }
    /// Pergunta ao Windows fora da linha da janela: a primeira vez demora.
    fn ask(&mut self, d: &mut Desk<Self>, topic: Option<String>) {
        let (tx, ring) = (self.tell.clone(), d.bell());
        std::thread::spawn(move || {
            let test = cfg!(debug_assertions);
            let _ = tx.send(match topic {
                None => Heard::Topics(if test { fake::topics() } else { meter::topics() }),
                Some(t) => {
                    let (a, b) = if test { fake::items(&t) } else { meter::items(&t) };
                    Heard::Items(t, a, b)
                }
            });
            ring();
        });
    }
    /// As linhas da escolha de agora, já filtradas pela busca.
    fn rows(&self) -> Vec<&String> {
        let Some(c) = &self.choice else { return vec![] };
        let q = c.field.string().trim().to_lowercase();
        let all = if c.chosen.is_some() { &c.who } else if c.topic.is_some() { &c.what } else { &c.topics };
        all.iter().filter(|s| q.is_empty() || s.to_lowercase().contains(&q)).collect()
    }
    fn chose(&mut self, d: &mut Desk<Self>, i: usize) {
        let Some(s) = self.rows().get(i).map(|s| s.to_string()) else { return };
        let Some(c) = &mut self.choice else { return };
        let full = match (&c.topic, &c.chosen) {
            (None, _) => {
                (c.topic, c.wait) = (Some(s.clone()), true);
                (c.what, c.who) = (vec![], vec![]);
                self.ask(d, Some(s));
                None
            }
            (Some(t), None) if c.who.is_empty() => Some(path(t, None, &s)),
            (Some(_), None) => {
                c.chosen = Some(s);
                None
            }
            (Some(t), Some(w)) => Some(path(t, Some(&s), w)),
        };
        if let Some(c) = &mut self.choice {
            c.field.wipe();
            c.at = 0;
        }
        d.jump(0.0);
        if let Some(p) = full {
            self.choice = None;
            if self.mine.iter().any(|m| m.0 == p) {
                d.say(tr!("Este já está no gráfico"));
            } else {
                self.mine.push((p, Past::default(), None));
                self.watch();
                d.store();
            }
        }
    }
    fn back(&mut self) {
        let Some(c) = &mut self.choice else { return };
        c.field.wipe();
        c.at = 0;
        if c.chosen.take().is_none() && c.topic.take().is_none() {
            self.choice = None;
        }
    }
    fn record(&mut self, d: &mut Desk<Self>) {
        if let Some(l) = self.log.take() {
            d.say(tr!("{} linhas em {}", l.rows, l.path.file_name().unwrap_or_default().to_string_lossy()));
            if !cfg!(debug_assertions) {
                ops::reveal(&l.path);
            }
            return;
        }
        d.modal(|h| pick::save(h, &[(tr!("Planilha"), "*.csv")], "csv", tr!("Uso do computador")), |s: &mut Self, d, p| {
            if let Some(p) = p {
                match Log::begin(&p, &s.devs, s.mine.iter().map(|m| m.0.clone()).collect()) {
                    Ok(l) => {
                        s.log = Some(l);
                        d.say(tr!("Gravando uma linha por segundo"));
                    }
                    Err(e) => d.say(tr!("Não foi possível salvar: {}", e)),
                }
                d.paint();
            }
            Ok(())
        });
    }
    /// O que se vê, em texto.
    fn told(&self) -> String {
        let row = |a: &str, b: &str| format!("{a}\t{b}\r\n");
        match self.dev() {
            Some(d) => row(&d.name, &d.note) + &d.facts.iter().map(|f| row(f.0, &f.1)).collect::<String>(),
            None => self.mine.iter().map(|m| row(&m.0, &m.2.map_or(String::new(), num))).collect(),
        }
    }
    /// O fundo do gráfico, com a escala e o tempo.
    fn grid(&self, p: &Painter, pal: &Palette, r: Rect, most: &str) {
        for i in 1..4 {
            p.fill(rect(r.x, r.y + r.h * i as f32 / 4.0, r.w, 1.0), 0.0, pal.line.alpha(pal.line.a * 0.6));
        }
        let small = |a| style(11.0, 500, pal.faint, a);
        p.text(most, rect(r.x, r.y - 19.0, r.w, 16.0), small(Align::Right));
        let ago = [tr!("1 minuto atrás"), tr!("10 minutos atrás"), tr!("1 hora atrás")][self.span.min(2)];
        p.text(ago, rect(r.x, r.bottom() + 4.0, r.w, 16.0), small(Align::Left));
        p.text(tr!("agora"), rect(r.x, r.bottom() + 4.0, r.w, 16.0), small(Align::Right));
    }
    /// Uma linha no gráfico. Ela cresce da direita para a esquerda até haver tempo medido para encher.
    fn curve(&self, p: &Painter, r: Rect, past: &Past, most: f32, width: f32, col: Color, fill: bool) {
        let n = self.history();
        let points = ((r.w / 3.0) as usize).clamp(20, 400);
        let v: Vec<f32> = past.points(n, points).iter().map(|v| v / most).collect();
        let by = n.div_ceil(points).max(1);
        let w = r.w * ((v.len().saturating_sub(1)) as f32 / (n as f32 / by as f32 - 1.0).max(1.0)).min(1.0);
        p.chart(rect(r.right() - w, r.y, w, r.h), &v, width, col, fill);
    }
    /// O tempo sob o ponteiro: uma linha em pé e os valores daquela hora.
    fn hover(&self, p: &Painter, pal: &Palette, r: Rect, say: impl Fn(usize) -> Vec<(Color, String)>) {
        let Some((x, _)) = self.mouse.filter(|m| r.contains(m.0, m.1)) else { return };
        let ago = ((r.right() - x) / r.w * self.history() as f32).round() as usize;
        let v = say(ago);
        if v.is_empty() {
            return;
        }
        p.fill(rect(x - 0.5, r.y, 1.0, r.h), 0.0, pal.dim.alpha(0.6));
        let at = if ago == 0 { tr!("agora").to_string() } else if ago < 60 { tr!("há {} s", ago) } else { tr!("há {} min {} s", ago / 60, ago % 60) };
        let w = v.iter().map(|s| p.measure(&s.1, 12.5, 600) + 18.0).fold(p.measure(&at, 11.5, 500), f32::max) + 24.0;
        let h = 30.0 + v.len() as f32 * 19.0;
        let left = if x + w + 12.0 > r.right() { x - w - 12.0 } else { x + 12.0 };
        let b = rect(left.max(r.x), r.y + 8.0, w, h);
        p.fill(b, 10.0, pal.solid.alpha(0.96));
        p.stroke(b, 10.0, 1.0, pal.line);
        p.text(&at, rect(b.x + 12.0, b.y + 6.0, w, 16.0), style(11.5, 500, pal.dim, Align::Left));
        for (i, (c, s)) in v.iter().enumerate() {
            let y = b.y + 25.0 + i as f32 * 19.0;
            p.circle(b.x + 16.0, y + 8.0, 4.0, *c);
            p.text(s, rect(b.x + 28.0, y, w, 16.0), style(12.5, 600, pal.text, Align::Left));
        }
    }
    fn page(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect, d: &Dev) {
        let pal = ui.pal;
        // Os números, em quadrinhos.
        let cols = ((r.w + 8.0) / 168.0).floor().clamp(2.0, 6.0) as usize;
        let rows = d.facts.len().div_ceil(cols);
        let (cw, ch) = ((r.w + 8.0) / cols as f32 - 8.0, 50.0);
        let fy = r.bottom() - rows as f32 * (ch + 8.0) + 8.0;
        for (i, (name, v)) in d.facts.iter().enumerate() {
            let c = rect(r.x + (i % cols) as f32 * (cw + 8.0), fy + (i / cols) as f32 * (ch + 8.0), cw, ch);
            p.fill(c, 11.0, pal.card.alpha(pal.card.a * 0.62));
            p.stroke(c, 11.0, 1.0, pal.line);
            p.text(name, rect(c.x + 12.0, c.y + 7.0, c.w - 18.0, 15.0), style(11.5, 500, pal.dim, Align::Left));
            p.text(v, rect(c.x + 12.0, c.y + 23.0, c.w - 18.0, 20.0), style(14.5, 600, pal.text, Align::Left));
            ui.round(c, 11.0, Act::Fact(i));
        }
        let mut end = fy - 10.0;
        if d.kind == Kind::Mem {
            end -= 74.0;
            self.memory(p, &pal, rect(r.x, end + 10.0, r.w, 64.0), d);
        }
        let c = rect(r.x, r.y, r.w, end - r.y);
        ui.card(p, c);
        let split = d.kind == Kind::Cpu && self.split;
        let mut g = rect(c.x + 16.0, c.y + 44.0, c.w - 32.0, c.h - 72.0);
        if d.kind == Kind::Cpu {
            ui.choice(p, rect(c.x + 12.0, c.y + 9.0, 170.0, 30.0), &[(tr!("Total"), Act::Cores(false)), (tr!("Núcleos"), Act::Cores(true))], split as usize);
        }
        if split {
            g = rect(g.x, g.y + 4.0, g.w, c.bottom() - g.y - 18.0);
            return self.each(p, &pal, g);
        }
        let Some(h) = self.past.get(&d.id) else { return };
        let (one, two) = (hue(&pal, 0), hue(&pal, 1));
        let most = if d.flow() { top_bytes(h.iter().flat_map(|h| h.last(self.history())).filter(|v| v.is_finite()).fold(0.0, f32::max)) } else { 100.0 };
        self.grid(p, &pal, g, &if d.flow() { rate(most) } else { percent(100.0) });
        let names = if d.kind == Kind::Net { [tr!("Baixando"), tr!("Enviando")] } else { [tr!("Lendo"), tr!("Gravando")] };
        if d.flow() {
            let mut x = c.x + 18.0;
            for (n, col) in names.iter().zip([one, two]) {
                p.circle(x + 4.0, c.y + 24.0, 4.0, col);
                p.text(n, rect(x + 14.0, c.y + 14.0, 110.0, 20.0), style(12.5, 500, pal.dim, Align::Left));
                x += 32.0 + p.measure(n, 12.5, 500);
            }
        }
        p.clip(rect(g.x, g.y - 2.0, g.w, g.h + 3.0));
        self.curve(p, g, &h[0], most, 2.0, one, true);
        if d.flow() {
            self.curve(p, g, &h[1], most, 2.0, two, true);
        }
        p.unclip();
        self.hover(p, &pal, g, |s| {
            if d.flow() {
                h.iter().zip([one, two]).zip(names).filter_map(|((h, c), n)| Some((c, format!("{n} {}", rate(h.ago(s)?))))).collect()
            } else {
                h[0].ago(s).map(|v| (one, percent(v))).into_iter().collect()
            }
        });
    }
    /// Um gráfico para cada núcleo.
    fn each(&self, p: &mut Painter, pal: &Palette, r: Rect) {
        let n = self.cores.len().max(1);
        // As colunas que deixam cada quadro perto de duas vezes mais largo que alto, sem sobrar buraco na última fila.
        let cols = (1..=n).filter(|c| n % c == 0 || n % 2 == 1).min_by_key(|c| (((r.w / *c as f32) / (r.h / n.div_ceil(*c) as f32) - 2.0).abs() * 100.0) as u32).unwrap_or(1);
        let rows = n.div_ceil(cols);
        let (w, h) = ((r.w + 6.0) / cols as f32 - 6.0, (r.h + 6.0) / rows as f32 - 6.0);
        for (i, c) in self.cores.iter().enumerate() {
            let q = rect(r.x + (i % cols) as f32 * (w + 6.0), r.y + (i / cols) as f32 * (h + 6.0), w, h);
            p.fill(q, 7.0, pal.well);
            p.clip(q);
            self.curve(p, rect(q.x, q.y + 3.0, q.w, q.h - 3.0), c, 100.0, 1.5, hue(pal, 0), true);
            p.unclip();
            p.stroke(q, 7.0, 1.0, pal.line);
            if h > 26.0 {
                p.text(&percent(c.ago(0).unwrap_or(0.0)), rect(q.x, q.y + 3.0, q.w - 7.0, 16.0), style(11.0, 600, pal.dim, Align::Right));
            }
        }
    }
    /// De que a memória está cheia.
    fn memory(&self, p: &mut Painter, pal: &Palette, r: Rect, d: &Dev) {
        let all: f32 = d.parts.iter().sum::<f32>().max(1.0);
        let cols = [hue(pal, 0), hue(pal, 2), hue(pal, 1), pal.track];
        let bar = rect(r.x, r.y, r.w, 26.0);
        let mut x = bar.x;
        for (v, c) in d.parts.iter().zip(cols) {
            let w = (bar.w * v / all).max(3.0);
            p.fill(rect(x, bar.y, (w - 2.0).max(2.0), bar.h), 5.0, c);
            x += w;
        }
        let names = [tr!("Em uso"), tr!("A gravar"), tr!("Para reusar"), tr!("Livre")];
        let mut x = r.x;
        for ((v, c), n) in d.parts.iter().zip(cols).zip(names) {
            let s = format!("{n}  {}", files::size(*v as u64));
            p.circle(x + 5.0, r.y + 43.0, 4.0, c);
            p.text(&s, rect(x + 15.0, r.y + 34.0, r.w / 4.0 - 16.0, 18.0), style(12.0, 500, pal.dim, Align::Left));
            x += r.w / 4.0;
        }
    }
    fn counters(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect) {
        let pal = ui.pal;
        if self.mine.is_empty() {
            ui.card(p, r);
            let y = r.cy() - 100.0;
            p.icon('\u{E9D9}', rect(r.x, y, r.w, 50.0), 38.0, pal.accent);
            p.text(tr!("Junte aqui o que quiser acompanhar"), rect(r.x, y + 60.0, r.w, 26.0), style(17.0, 650, pal.text, Align::Center));
            let w = 420.0f32.min(r.w - 40.0);
            p.text(tr!("O Windows conta centenas de coisas: a fila de um disco, as falhas de um programa, os pacotes da rede."), rect(r.cx() - w / 2.0, y + 92.0, w, 40.0), smooth_compose::TextStyle { wrap: true, ..style(13.0, 450, pal.dim, Align::Center) });
            ui.button(p, rect(r.cx() - 100.0, y + 148.0, 200.0, 40.0), tr!("Escolher contador"), Tone::Accent, Act::Add);
            return;
        }
        let h = self.mine.len() as f32 * LINE + 38.0;
        let c = rect(r.x, r.y, r.w, r.h - h - 10.0);
        ui.card(p, c);
        let g = rect(c.x + 16.0, c.y + 30.0, c.w - 32.0, c.h - 58.0);
        self.grid(p, &pal, g, tr!("cada linha tem a sua escala"));
        p.clip(rect(g.x, g.y - 2.0, g.w, g.h + 3.0));
        let tops: Vec<f32> = self.mine.iter().map(|m| ceiling(&m.0, m.1.last(self.history()).filter(|v| v.is_finite()).fold(0.0, f32::max))).collect();
        for (i, m) in self.mine.iter().enumerate() {
            self.curve(p, g, &m.1, tops[i], 2.0, hue(&pal, i), self.mine.len() == 1);
        }
        p.unclip();
        self.hover(p, &pal, g, |s| self.mine.iter().enumerate().filter_map(|(i, m)| Some((hue(&pal, i), num(m.1.ago(s)? as f64)))).collect());
        // A tabela.
        let t = rect(r.x, c.bottom() + 10.0, r.w, h);
        ui.card(p, t);
        let cw = ((t.w - 260.0) / 5.0).clamp(54.0, 92.0);
        let col = |i: usize| t.right() - 44.0 - (5 - i) as f32 * cw;
        for (i, s) in [tr!("Agora"), tr!("Menor"), tr!("Média"), tr!("Maior"), tr!("Teto")].into_iter().enumerate() {
            p.text(s, rect(col(i), t.y + 8.0, cw - 8.0, 18.0), style(11.5, 500, pal.dim, Align::Right));
        }
        for (i, m) in self.mine.iter().enumerate() {
            let y = t.y + 30.0 + i as f32 * LINE;
            p.circle(t.x + 20.0, y + LINE / 2.0, 5.0, hue(&pal, i));
            let (topic, who, what) = parts(&m.0).unwrap_or(("", None, &m.0));
            let w = col(0) - t.x - 44.0;
            p.text(what, rect(t.x + 36.0, y + 3.0, w, 18.0), style(13.0, 600, pal.text, Align::Left));
            p.text(&who.map_or(topic.to_string(), |w| format!("{topic} · {w}")), rect(t.x + 36.0, y + 20.0, w, 16.0), style(11.5, 450, pal.dim, Align::Left));
            let s = m.1.sum(self.history());
            let show = |v: Option<f64>| v.map_or("–".to_string(), num);
            for (k, v) in [m.2, s.map(|s| s.0 as f64), s.map(|s| s.1 as f64), s.map(|s| s.2 as f64), Some(tops[i] as f64)].into_iter().enumerate() {
                p.text(&show(v), rect(col(k), y, cw - 8.0, LINE), style(13.0, if k == 0 { 650 } else { 450 }, if k == 0 { pal.text } else { pal.dim }, Align::Right));
            }
            ui.icon(p, rect(t.right() - 40.0, y + 5.0, 30.0, 30.0), '\u{E711}', false, tr!("Tirar do gráfico"), Act::Remove(i));
        }
    }
}
/// A hora daqui, como numa planilha.
fn clock() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}
impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothMonitor", name: "Monitor do computador", folder: "Smooth Monitor", icon: '\u{E9D9}', size: (1080.0, 740.0), min: (800.0, 600.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tell, heard) = channel();
        let mine: Vec<String> = d.saved("contadores").unwrap_or_default().split('\t').filter(|s| parts(s).is_some()).take(MANY).map(String::from).collect();
        let span = d.saved("tempo").and_then(|s| s.parse().ok()).unwrap_or(0).min(2);
        let mut a = App { devs: vec![], past: HashMap::new(), cores: vec![], mine: mine.into_iter().map(|p| (p, Past::default(), None)).collect(), on: d.saved("aberto").unwrap_or("cpu").into(), span, split: d.saved("nucleos") == Some("1"), hush: false, mouse: None, choice: None, left: 0.0, held: false, log: None, count: 0, order: None, rx: None, tell, heard };
        if let Some(s) = std::env::args().nth(1) {
            a.on = match s.as_str() {
                "--processador" => "cpu",
                "--memoria" => "mem",
                "--disco" => "disk0",
                "--video" => "gpu0",
                "--contadores" => MINE_ID,
                _ => "cpu",
            }
            .into();
        }
        if cfg!(debug_assertions) {
            for t in 0..900 {
                a.take(fake::frame(t, a.mine.len()));
            }
            d.timer(TICK, 1000);
        } else {
            let (o, r) = meter::start(d.bell());
            (a.order, a.rx) = (Some(o), Some(r));
            a.watch();
        }
        Ok(a)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, size) = (ui.pal, ui.size);
        if let Some(c) = &self.choice {
            let w = size.0 - 2.0 * PAD;
            ui.icon(p, rect(PAD, TOP, 38.0, 38.0), '\u{E72B}', false, tr!("Voltar"), Act::Back);
            let hint = if c.chosen.is_some() { tr!("De quem?") } else if c.topic.is_some() { tr!("O que contar?") } else { tr!("Sobre o quê?") };
            let from = [c.topic.as_deref(), c.chosen.as_deref()].into_iter().flatten().collect::<Vec<_>>().join("  ›  ");
            let tail = if from.is_empty() { 0.0 } else { (p.measure(&from, 13.0, 600) + 24.0).min(w * 0.5) };
            self.left = ui.field(p, rect(PAD + 46.0, TOP, w - 46.0 - tail, 38.0), '\u{E721}', hint, &c.field, true, Act::Field);
            p.text(&from, rect(size.0 - PAD - tail + 16.0, TOP, tail - 16.0, 38.0), style(13.0, 600, pal.dim, Align::Left));
            let b = rect(PAD, TOP + 48.0, w, size.1 - TOP - 48.0 - PAD);
            ui.card(p, b);
            if self.rows().is_empty() {
                p.text(if c.wait { tr!("Perguntando ao Windows…") } else { tr!("Nada com esse nome") }, b, style(13.5, 450, pal.dim, Align::Center));
            }
            return;
        }
        ui.card(p, rect(PAD, TOP, LIST, size.1 - TOP - PAD));
        let r = rect(LIST + 2.0 * PAD, TOP, size.0 - LIST - 3.0 * PAD, size.1 - TOP - PAD);
        let dev = self.dev().cloned();
        let (name, note) = match &dev {
            Some(d) => (d.name.clone(), d.note.clone()),
            None if self.on_mine() => (tr!("Contadores").into(), tr!("Os que você escolheu").to_string()),
            None => (tr!("Medindo…").into(), String::new()),
        };
        // Da direita para a esquerda: o tempo e os botões.
        let mut x = r.right() - 222.0;
        ui.choice(p, rect(x, r.y, 222.0, 36.0), &[(tr!("1 min"), Act::Span(0)), (tr!("10 min"), Act::Span(1)), (tr!("1 hora"), Act::Span(2))], self.span);
        let icons = [
            ('\u{E8A7}', false, tr!("Painel por cima de tudo"), Act::Float),
            ('\u{E9D5}', false, tr!("Ver os programas"), Act::Tasks),
            ('\u{E8C8}', false, tr!("Copiar os números"), Act::Copy),
            ('\u{E7C8}', self.log.is_some(), if self.log.is_some() { tr!("Parar de gravar a planilha") } else { tr!("Gravar numa planilha") }, Act::Record),
            (if self.hush { '\u{E768}' } else { '\u{E769}' }, self.hush, if self.hush { tr!("Continuar") } else { tr!("Pausar") }, Act::Pause),
        ];
        x -= 4.0;
        for (g, on, tip, a) in icons {
            x -= 38.0;
            ui.icon(p, rect(x, r.y, 36.0, 36.0), g, on, tip, a);
        }
        if self.on_mine() && !self.mine.is_empty() && self.mine.len() < MANY {
            x -= 38.0;
            ui.icon(p, rect(x, r.y, 36.0, 36.0), '\u{E710}', false, tr!("Escolher contador"), Act::Add);
        }
        let w = x - r.x - 10.0;
        p.text(&name, rect(r.x + 4.0, r.y - 2.0, w, 24.0), style(18.0, 650, pal.text, Align::Left));
        p.text(&note, rect(r.x + 4.0, r.y + 21.0, w, 17.0), style(12.0, 450, pal.dim, Align::Left));
        let page = rect(r.x, r.y + 48.0, r.w, r.h - 48.0);
        match &dev {
            Some(d) => self.page(p, ui, page, d),
            None if self.on_mine() => self.counters(p, ui, page),
            None => ui.card(p, page),
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        if self.choice.is_some() {
            return Some((rect(PAD + 1.0, TOP + 52.0, size.0 - 2.0 * PAD - 2.0, size.1 - TOP - 56.0 - PAD), self.rows().len() as f32 * LINE));
        }
        Some((rect(PAD + 1.0, TOP + 4.0, LIST - 2.0, size.1 - TOP - PAD - 8.0), (self.devs.len() + 1) as f32 * ROW))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w) = (ui.pal, ui.size.0);
        if let Some(c) = &self.choice {
            for (i, s) in self.rows().into_iter().enumerate() {
                let r = rect(6.0, i as f32 * LINE + 1.0, w - 20.0, LINE - 2.0);
                if !p.sees(r) {
                    continue;
                }
                if i == c.at {
                    p.fill(r, 9.0, pal.accent.alpha(0.2));
                }
                p.text(if s == "_Total" { tr!("Todos juntos") } else { s }, rect(r.x + 14.0, r.y, r.w - 44.0, r.h), style(13.5, 500, pal.text, Align::Left));
                // O último passo termina aqui; os outros levam a mais uma lista.
                let ends = c.chosen.is_some() || c.topic.is_some() && c.who.is_empty();
                p.icon(if ends { '\u{E710}' } else { '\u{E76C}' }, rect(r.right() - 34.0, r.y, 24.0, r.h), 12.0, pal.faint);
                ui.round(r, 9.0, Act::Choose(i));
            }
            return;
        }
        let at = self.index();
        for i in 0..=self.devs.len() {
            let r = rect(5.0, i as f32 * ROW + 2.0, w - 14.0, ROW - 4.0);
            if !p.sees(r) {
                continue;
            }
            if i == at {
                p.fill(r, 12.0, pal.accent.alpha(0.2));
            }
            let d = self.devs.get(i);
            let c = if i == at { pal.accent } else { pal.dim };
            p.icon(d.map_or('\u{E9D9}', |d| glyph(d.kind)), rect(r.x + 8.0, r.y + 9.0, 24.0, 20.0), 14.0, c);
            p.text(d.map_or(tr!("Contadores"), |d| &d.name), rect(r.x + 38.0, r.y + 9.0, r.w - 46.0, 20.0), style(13.5, 600, pal.text, Align::Left));
            // O gráfico de um minuto, pequeno, à direita de baixo.
            let g = rect(r.right() - 66.0, r.y + 32.0, 56.0, 24.0);
            let short = d.map_or_else(|| if self.mine.is_empty() { tr!("Escolher").to_string() } else { self.mine.len().to_string() }, |d| d.short.clone());
            p.text(&short, rect(r.x + 38.0, r.y + 33.0, r.w - 46.0 - 60.0, 20.0), style(11.5, 450, pal.dim, Align::Left));
            if let Some((d, h)) = d.and_then(|d| Some((d, self.past.get(&d.id)?))) {
                let v: Vec<f32> = if d.flow() { h[0].points(60, 30).iter().zip(h[1].points(60, 30)).map(|(a, b)| a + b).collect() } else { h[0].points(60, 30) };
                let most = if d.flow() { top_bytes(v.iter().copied().fold(0.0, f32::max)) } else { 100.0 };
                let full = v.len().saturating_sub(1) as f32 / 30.0;
                let k = g.w * full.min(1.0);
                p.clip(rect(g.x, g.y - 1.0, g.w, g.h + 1.0));
                p.chart(rect(g.right() - k, g.y, k, g.h), &v.iter().map(|v| v / most).collect::<Vec<_>>(), 1.5, hue(&pal, 0), true);
                p.unclip();
            }
            ui.round(r, 12.0, Act::Show(i));
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        if let (Act::Field, Some(c)) = (a, &mut self.choice) {
            let i = d.gfx.shared.char_at(&c.field.string(), 13.0, 400, at.0 - self.left);
            if self.held { c.field.caret = i } else { c.field.mark(i, i) }
            self.held = !end;
            d.paint();
        }
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Show(i) => {
                let id = self.devs.get(i).map_or(MINE_ID.into(), |d| d.id.clone());
                self.go(d, id);
            }
            Act::Span(i) => {
                self.span = i;
                d.store();
            }
            Act::Cores(on) => {
                self.split = on;
                d.store();
            }
            Act::Pause => {
                self.hush = !self.hush;
                match &self.order {
                    Some(o) => drop(o.send(Order::Pause(self.hush))),
                    None if self.hush => d.stop(TICK),
                    None => d.timer(TICK, 1000),
                }
            }
            Act::Record => self.record(d),
            Act::Copy => {
                let ok = ops::put_text(d.hwnd, &self.told()).is_ok();
                d.say(if ok { tr!("Números copiados") } else { tr!("Não deu para copiar") });
            }
            Act::Fact(i) => {
                if let Some(f) = self.dev().and_then(|d| d.facts.get(i)) {
                    let ok = ops::put_text(d.hwnd, &f.1).is_ok();
                    d.say(if ok { tr!("Copiado: {}", f.1) } else { tr!("Não deu para copiar").into() });
                }
            }
            Act::Float => {
                let (w, on) = (panel::Wish::load(), panel::open().is_some());
                let tick = |b: bool| if b { '\u{E73E}' } else { ' ' };
                let r = |b: bool, text, act| Row::Item(Item { icon: tick(b), text, keys: "", on: true, red: false, act });
                let mut v = vec![r(on, tr!("Mostrar na tela"), Act::FloatOn), Row::Line];
                v.extend(panel::ITEMS.iter().enumerate().map(|(i, x)| r(w.items.contains(&x.0), x.0.name(), Act::FloatItem(i))));
                v.extend([Row::Line, r(w.tall, tr!("Em pé, com gráficos"), Act::FloatTall), r(w.thru, tr!("O clique passa por ele"), Act::FloatThru), r(boot::on(Self::ABOUT.folder), tr!("Abrir com o Windows"), Act::FloatBoot)]);
                return d.menu(d.mouse.unwrap_or_default(), &v);
            }
            Act::FloatOn => match panel::open() {
                Some(h) => panel::close(h),
                None => {
                    if let (Ok(x), false) = (std::env::current_exe(), cfg!(debug_assertions)) {
                        let _ = std::process::Command::new(x).arg("--painel").spawn();
                    }
                }
            },
            Act::FloatItem(_) | Act::FloatTall | Act::FloatThru => {
                let mut w = panel::Wish::load();
                match a {
                    Act::FloatItem(i) => w.flip(panel::ITEMS[i].0),
                    Act::FloatTall => w.tall = !w.tall,
                    _ => w.thru = !w.thru,
                }
                w.save();
                if let Some(h) = panel::open() {
                    panel::tell(h);
                }
            }
            Act::FloatBoot => {
                let on = !boot::on(Self::ABOUT.folder);
                d.say(if !boot::set(Self::ABOUT.folder, on) { tr!("O Windows não deixou mudar") } else if on { tr!("O painel abre com o Windows") } else { tr!("O painel não abre mais com o Windows") });
            }
            Act::Tasks => {
                if let (Some(x), false) = (smooth_base::ops::sibling("Tasks"), cfg!(debug_assertions)) {
                    let _ = std::process::Command::new(x).spawn();
                }
            }
            Act::Add if self.mine.len() < MANY => {
                self.choice = Some(Choice { wait: true, ..Default::default() });
                d.jump(0.0);
                self.ask(d, None);
            }
            Act::Add => d.say(tr!("Cabem {} contadores no gráfico", MANY)),
            Act::Remove(i) if i < self.mine.len() => {
                self.mine.remove(i);
                self.watch();
                d.store();
            }
            Act::Remove(_) | Act::Field => {}
            Act::Choose(i) => self.chose(d, i),
            Act::Back => {
                self.back();
                d.jump(0.0);
            }
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        match e {
            Ev::Timer(TICK) => {
                let f = fake::frame(self.count, self.mine.len());
                self.take(f);
            }
            Ev::Wake => {
                for f in self.rx.as_ref().map(|r| r.try_iter().collect::<Vec<_>>()).unwrap_or_default() {
                    self.take(f);
                }
                for h in self.heard.try_iter().collect::<Vec<_>>() {
                    let Some(c) = &mut self.choice else { continue };
                    match h {
                        Heard::Topics(v) => (c.topics, c.wait) = (v, false),
                        // Pode ser a resposta de um assunto que a pessoa já deixou.
                        Heard::Items(t, a, b) if c.topic.as_ref() == Some(&t) => (c.what, c.who, c.wait) = (a, b, false),
                        Heard::Items(..) => {}
                    }
                }
            }
            Ev::Move(x, y) => {
                let was = self.mouse.replace((x as f32 / d.k, y as f32 / d.k));
                // Só o gráfico muda com o ponteiro.
                let over = |m: Option<(f32, f32)>| m.is_some_and(|m| m.0 > LIST + 2.0 * PAD && m.1 > TOP + 48.0);
                if self.choice.is_some() || !over(self.mouse) && !over(was) {
                    return Ok(());
                }
            }
            Ev::Leave => self.mouse = None,
            Ev::Char(c) if !ctrl && !c.is_control() => {
                let Some(q) = &mut self.choice else { return Ok(()) };
                q.field.insert(&c.to_string());
                q.at = 0;
                d.jump(0.0);
            }
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                let n = self.rows().len();
                if let Some(c) = &mut self.choice {
                    match k {
                        VK_ESCAPE => return self.act(d, Act::Back),
                        VK_BACK if c.field.is_empty() => return self.act(d, Act::Back),
                        VK_RETURN => {
                            let i = c.at;
                            return self.act(d, Act::Choose(i));
                        }
                        VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT if n > 0 => {
                            c.at = match k { VK_UP => c.at.saturating_sub(1), VK_DOWN => c.at + 1, VK_PRIOR => c.at.saturating_sub(10), _ => c.at + 10 }.min(n - 1);
                            let (y, h, from) = (c.at as f32 * LINE, d.size.1 - TOP - 56.0 - PAD, d.unrolled());
                            if y < from {
                                d.jump(y);
                            } else if y + LINE > from + h {
                                d.jump(y + LINE - h);
                            }
                        }
                        VK_V if ctrl => {
                            c.field.insert(&ops::text().unwrap_or_default().chars().filter(|c| !c.is_control()).take(200).collect::<String>());
                            c.at = 0;
                        }
                        _ => {
                            let was = c.field.string();
                            if c.field.key(k, ctrl, shift) == Did::Nothing {
                                return Ok(());
                            }
                            if c.field.string() != was {
                                c.at = 0;
                                d.jump(0.0);
                            }
                        }
                    }
                    d.paint();
                    return Ok(());
                }
                match k {
                    VK_UP | VK_DOWN => {
                        let i = self.index();
                        return self.act(d, Act::Show(if k == VK_UP { i.saturating_sub(1) } else { (i + 1).min(self.devs.len()) }));
                    }
                    VK_LEFT | VK_RIGHT => return self.act(d, Act::Span(if k == VK_LEFT { self.span.saturating_sub(1) } else { (self.span + 1).min(2) })),
                    VK_SPACE => return self.act(d, Act::Pause),
                    VK_C if ctrl => return self.act(d, Act::Copy),
                    VK_S if ctrl => return self.act(d, Act::Record),
                    VK_N if ctrl => {
                        self.on = MINE_ID.into();
                        return self.act(d, Act::Add);
                    }
                    _ => return Ok(()),
                }
            }
            _ => return Ok(()),
        }
        d.paint();
        Ok(())
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("aberto", self.on.clone()), ("tempo", self.span.to_string()), ("nucleos", (self.split as u8).to_string()), ("contadores", self.mine.iter().map(|m| m.0.as_str()).collect::<Vec<_>>().join("\t"))]
    }
}
fn main() {
    // O Windows, ao ligar, chama com `--fundo`: só o painel abre.
    if std::env::args().nth(1).is_some_and(|a| a == "--painel" || a == boot::QUIET) {
        if let Err(e) = panel::run(std::env::args().nth(1).is_some_and(|a| a == boot::QUIET)) {
            eprintln!("{e}");
        }
        return;
    }
    shell::run::<App>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colunas_da_planilha() {
        let f = fake::frame(3, 0);
        let v = heads(&f.devs, &["\\Memória\\Bytes, no total".into()]);
        // A hora, processador, memória, dois discos e uma rede com duas cada, a placa e o contador.
        assert_eq!(v.len(), 1 + 2 + 4 + 2 + 1 + 1);
        assert_eq!(cell(&v[v.len() - 1]), "\"\\Memória\\Bytes, no total\"");
        assert_eq!((cell("a\"b;"), cell("simples")), ("\"a\"\"b;\"".into(), "simples".into()));
        assert_eq!((ceiling("% ocupado", 12.0), ceiling("% de quatro", 230.0), ceiling("Fila", 3.0)), (100.0, 500.0, 5.0));
        let c = clock();
        assert!(c.len() == 19 && c.as_bytes()[10] == b' ');
    }
    #[test]
    fn grava_a_planilha() {
        let p = std::env::temp_dir().join(format!("smooth-monitor-{}.csv", std::process::id()));
        let mut f = fake::frame(3, 0);
        let mut l = Log::begin(&p, &f.devs, vec!["Fila; disco".into()]).unwrap();
        l.row("10:00", &f.devs, &[("Fila; disco", Some(2.5)), ("outro", Some(9.0))]);
        // Uma rede que saiu deixa as colunas dela vazias.
        f.devs.retain(|d| d.kind != Kind::Net);
        l.row("10:01", &f.devs, &[]);
        assert_eq!(l.rows, 2);
        drop(l);
        let s = std::fs::read_to_string(&p).unwrap();
        std::fs::remove_file(&p).unwrap();
        let v: Vec<&str> = s.trim_start_matches('\u{feff}').lines().collect();
        assert!(s.starts_with('\u{feff}') && v.len() == 3 && v[0].ends_with("\"Fila; disco\""));
        assert!(v[1].starts_with("10:00") && v[1].ends_with(&format!("2{}50", lang::comma())));
        assert_eq!([v[1].split(sep()).count(), v[2].split(sep()).count()], [11; 2]);
        assert!(v[2].contains(&sep().repeat(3)) && v[2].ends_with(sep()));
    }
}
