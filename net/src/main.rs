//! Rede: se a internet responde, por onde passa, de quem é um nome, quem está em casa e quanto se usa.
#![windows_subsystem = "windows"]
mod home;
mod probe;

use home::{Card, Peer};
use probe::{Echo, Record, TEST};
use smooth_base::field::{Did, Field};
use smooth_base::shell::{self, About, Desk, Program, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{files, ops, style, tr};
use smooth_compose::{Align, Painter};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::collections::{BTreeMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Page(usize),
    Field,
    Go,
    Router,
    Internet,
    Copy(usize),
    Card(usize),
    Fact(usize),
}
const PING: usize = 0;
const PATH: usize = 1;
const NAMES: usize = 2;
const HOME: usize = 3;
const FLOW: usize = 4;
const TICK: usize = MINE;
const TOP: f32 = BAR + 4.0;
const ROW: f32 = 52.0;
/// Quantas respostas o gráfico guarda, e quantos segundos de consumo.
const MANY: usize = 90;

#[derive(Clone, Default)]
struct Hop {
    ip: Option<IpAddr>,
    name: Option<String>,
    ms: f32,
    last: bool,
}
enum Got {
    Found(IpAddr),
    Fail(String),
    Echo(Option<f32>),
    Hop(u8, Hop),
    Name(u8, String),
    Records(usize, Vec<Record>),
    Peer(Peer),
    Step(usize),
    End,
}
struct App {
    page: usize,
    field: Field,
    left: f32,
    held: bool,
    /// O serviço em andamento: respostas de outro, mais antigo, não valem.
    turn: u64,
    stop: Option<Arc<AtomicBool>>,
    who: Option<IpAddr>,
    wrong: Option<String>,
    marks: VecDeque<Option<f32>>,
    asked: u32,
    lost: u32,
    sum: f64,
    worst: f32,
    hops: BTreeMap<u8, Hop>,
    names: Vec<(usize, Record)>,
    asked_names: bool,
    peers: BTreeMap<Ipv4Addr, Peer>,
    step: (usize, usize),
    looked: bool,
    cards: Vec<Card>,
    card: usize,
    flow: VecDeque<(f32, f32)>,
    last: Option<(Instant, u64, u64)>,
    ticks: u64,
    small: bool,
    tx: Sender<(u64, Got)>,
    rx: Receiver<(u64, Got)>,
}
fn ms(v: f32) -> String {
    let s = if v < 1.0 {
        return tr!("menos de 1 ms").into();
    } else if v < 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.0}")
    };
    format!("{} ms", s.replace('.', smooth_base::lang::comma()))
}
/// Bits por segundo, como a internet é vendida.
fn speed(bytes: f32) -> String {
    let b = bytes * 8.0;
    let (v, u) = if b >= 1e9 { (b / 1e9, "Gbps") } else if b >= 1e6 { (b / 1e6, "Mbps") } else { (b / 1e3, "Kbps") };
    let s = if v < 10.0 && u != "Kbps" { format!("{v:.1}") } else { format!("{v:.0}") };
    format!("{} {u}", s.replace('.', smooth_base::lang::comma()))
}
fn life(s: u32) -> String {
    match s {
        0..=119 => tr!("vale {} s", s),
        120..=7199 => tr!("vale {} min", s / 60),
        7200..=172_799 => tr!("vale {} h", s / 3600),
        _ => tr!("vale {} dias", s / 86_400),
    }
}
/// O que os números querem dizer.
fn verdict(mean: f32, lost: f32) -> &'static str {
    match (mean, lost) {
        (_, l) if l >= 99.9 => tr!("Ninguém responde"),
        (_, l) if l > 5.0 => tr!("Instável: respostas se perdem no caminho"),
        (m, _) if m < 30.0 => tr!("Ótima, até para jogos e chamadas"),
        (m, _) if m < 80.0 => tr!("Boa para tudo"),
        (m, _) if m < 200.0 => tr!("Lenta para jogos, boa para o resto"),
        _ => tr!("Muito lenta"),
    }
}
impl App {
    fn halt(&mut self) {
        if let Some(s) = self.stop.take() {
            s.store(true, Ordering::Relaxed);
        }
        self.turn += 1;
    }
    /// Começa um serviço em outra linha de execução, com o que ele tem para contar.
    fn work(&mut self, d: &Desk<Self>, f: impl FnOnce(Arc<AtomicBool>, Arc<dyn Fn(Got) + Send + Sync>) + Send + 'static) {
        self.halt();
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = Some(stop.clone());
        self.wrong = None;
        let (tx, bell, turn) = (self.tx.clone(), d.bell(), self.turn);
        let say = Arc::new(move |g| {
            let _ = tx.send((turn, g));
            bell();
        });
        std::thread::spawn(move || {
            f(stop, say.clone());
            say(Got::End);
        });
    }
    fn target(&mut self, d: &mut Desk<Self>) -> Option<String> {
        let s = probe::clean(&self.field.string());
        if s.is_empty() {
            d.say(tr!("Escreva um endereço"));
            return None;
        }
        Some(s)
    }
    fn go(&mut self, d: &mut Desk<Self>) {
        if self.stop.is_some() {
            self.halt();
            return;
        }
        match self.page {
            PING => {
                let Some(s) = self.target(d) else { return };
                (self.who, self.asked, self.lost, self.sum, self.worst) = (None, 0, 0, 0.0, 0.0);
                self.marks.clear();
                self.work(d, move |stop, say| {
                    let ip = match probe::find(&s) {
                        Ok(ip) => ip,
                        Err(e) => return say(Got::Fail(e)),
                    };
                    say(Got::Found(ip));
                    let mut n = 0;
                    while !stop.load(Ordering::Relaxed) {
                        let t = Instant::now();
                        say(Got::Echo(match probe::echo(ip, 128, 2000, n) {
                            Echo::There(ms) => Some(ms),
                            _ => None,
                        }));
                        n += 1;
                        std::thread::sleep(Duration::from_millis(if TEST { 30 } else { 1000 }).saturating_sub(t.elapsed()));
                    }
                });
            }
            PATH => {
                let Some(s) = self.target(d) else { return };
                self.who = None;
                self.hops.clear();
                self.work(d, move |stop, say| {
                    let ip = match probe::find(&s) {
                        Ok(ip) => ip,
                        Err(e) => return say(Got::Fail(e)),
                    };
                    say(Got::Found(ip));
                    // Cada passo pergunta por si, todos quase juntos: não se espera um para tentar o outro.
                    std::thread::scope(|x| {
                        for ttl in 1..=30u8 {
                            let (stop, say) = (&stop, &say);
                            x.spawn(move || {
                                std::thread::sleep(Duration::from_millis(ttl as u64 * 40));
                                let mut hop = Hop::default();
                                for n in 0..3 {
                                    if stop.load(Ordering::Relaxed) {
                                        return;
                                    }
                                    let (who, ms, last) = match probe::echo(ip, ttl, 1500, n) {
                                        Echo::There(ms) => (ip, ms, true),
                                        Echo::Midway(a, ms) => (a, ms, false),
                                        Echo::Lost => continue,
                                    };
                                    if hop.ip.is_none() || ms < hop.ms {
                                        hop = Hop { ip: Some(who), name: None, ms, last };
                                    }
                                }
                                let who = hop.ip;
                                say(Got::Hop(ttl, hop));
                                if let Some(n) = who.and_then(probe::called) {
                                    say(Got::Name(ttl, n));
                                }
                            });
                        }
                    });
                });
            }
            NAMES => {
                let Some(s) = self.target(d) else { return };
                self.names.clear();
                self.asked_names = true;
                self.work(d, move |_, say| {
                    let ip: Option<IpAddr> = s.parse().ok();
                    let name = ip.map_or(s, probe::backwards);
                    std::thread::scope(|x| {
                        for k in 0..probe::KINDS.len() {
                            // De um endereço se pergunta o nome; de um nome, o resto.
                            if (probe::KINDS[k].0 == "PTR") == ip.is_some() {
                                let (name, say) = (&name, &say);
                                x.spawn(move || say(Got::Records(k, probe::records(name, k))));
                            }
                        }
                    });
                });
            }
            HOME => {
                self.cards = home::cards(self.ticks);
                let Some((ip, prefix)) = self.cards.iter().find_map(|c| Some((c.ip?, c.prefix))) else {
                    self.wrong = Some(tr!("Este computador não está em nenhuma rede").into());
                    return;
                };
                let all = match home::around(ip, prefix) {
                    Ok(v) => v,
                    Err(e) => {
                        self.wrong = Some(e);
                        return;
                    }
                };
                self.peers.clear();
                self.step = (0, all.len());
                self.looked = true;
                self.work(d, move |stop, say| {
                    let (a, b) = (say.clone(), say.clone());
                    home::sweep(all, stop, move |p| a(Got::Peer(p)), move |n| b(Got::Step(n)));
                });
            }
            _ => {}
        }
    }
    /// Os passos do caminho até o destino; depois dele, as respostas se repetem.
    fn path(&self) -> Vec<(u8, &Hop)> {
        let end = self.hops.iter().find(|h| h.1.last).map_or(u8::MAX, |h| *h.0);
        // Sem destino, os silenciosos do fim não contam.
        let seen = self.hops.iter().filter(|h| h.1.ip.is_some()).map(|h| *h.0).max().unwrap_or(0);
        self.hops.iter().map(|h| (*h.0, h.1)).filter(|h| h.0 <= end && (h.0 <= seen || self.stop.is_none() && h.0 == seen + 1)).collect()
    }
    fn sample(&mut self) {
        self.ticks += 1;
        self.cards = home::cards(self.ticks);
        self.card = self.card.min(self.cards.len().saturating_sub(1));
        let Some(c) = self.cards.get(self.card) else { return };
        let now = Instant::now();
        if let Some((t, got, sent)) = self.last {
            let s = if TEST { 1.0 } else { (now - t).as_secs_f32().max(0.1) };
            self.flow.push_back((c.got.saturating_sub(got) as f32 / s, c.sent.saturating_sub(sent) as f32 / s));
            if self.flow.len() > MANY {
                self.flow.pop_front();
            }
        }
        self.last = Some((now, c.got, c.sent));
    }
    fn facts(&self) -> Vec<(&'static str, String)> {
        let Some(c) = self.cards.get(self.card) else { return vec![] };
        let show = |v: Option<Ipv4Addr>| v.map(|i| i.to_string()).unwrap_or_default();
        let link = if c.mbps >= 1000 { format!("{} Gbps", c.mbps as f32 / 1000.0) } else if c.mbps > 0 { format!("{} Mbps", c.mbps) } else { String::new() };
        vec![(tr!("Endereço"), show(c.ip)), (tr!("Endereço IPv6"), c.six.clone()), (tr!("Roteador"), show(c.gate)), ("DNS", c.dns.clone()), (tr!("Endereço físico"), c.mac.clone()), (tr!("Ligação"), link)].into_iter().filter(|f| !f.1.is_empty()).collect()
    }
    fn area(&self, (w, h): (f32, f32)) -> Rect {
        let y = TOP + if self.page <= NAMES { 48.0 } else { 0.0 };
        rect(PAD, y, w - 2.0 * PAD, h - y - PAD)
    }
    fn draw_ping(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect) {
        let pal = ui.pal;
        let good = self.asked - self.lost;
        let mean = (self.sum / good.max(1) as f64) as f32;
        let part = self.lost as f32 * 100.0 / self.asked.max(1) as f32;
        let now = self.marks.back().copied().flatten();
        let head = match &self.wrong {
            Some(e) => e.clone(),
            None if self.asked == 0 => tr!("Perguntando…").into(),
            None => verdict(mean, part).into(),
        };
        let c = if self.wrong.is_some() || self.asked > 0 && part > 5.0 { pal.warn } else { pal.text };
        p.text(&head, rect(r.x + 20.0, r.y + 14.0, r.w - 40.0, 28.0), style(18.0, 650, c, Align::Left));
        if let Some(ip) = self.who {
            p.text(&if self.asked == 1 { tr!("{} · 1 pergunta", ip) } else { tr!("{} · {} perguntas", ip, self.asked) }, rect(r.x + 20.0, r.y + 42.0, r.w - 40.0, 20.0), style(12.5, 450, pal.dim, Align::Left));
        }
        if self.asked == 0 {
            return;
        }
        let four = [(tr!("Agora"), now.map_or(tr!("sem resposta").into(), ms)), (tr!("Média"), if good > 0 { ms(mean) } else { "–".into() }), (tr!("Pior"), if good > 0 { ms(self.worst) } else { "–".into() }), (tr!("Perdidas"), format!("{}%", part.round()))];
        let w = (r.w - 40.0 - 3.0 * 10.0) / 4.0;
        for (i, (name, v)) in four.iter().enumerate() {
            let b = rect(r.x + 20.0 + i as f32 * (w + 10.0), r.y + 76.0, w, 66.0);
            p.fill(b, 12.0, pal.well);
            p.text(name, rect(b.x + 14.0, b.y + 9.0, b.w - 28.0, 18.0), style(12.0, 550, pal.dim, Align::Left));
            p.text(v, rect(b.x + 14.0, b.y + 28.0, b.w - 20.0, 28.0), style(if b.w < 130.0 { 15.0 } else { 19.0 }, 650, pal.text, Align::Left));
        }
        // Uma barra por pergunta; as perdidas ficam vermelhas e de alto a baixo.
        let g = rect(r.x + 20.0, r.y + 162.0, r.w - 40.0, r.h - 162.0 - 20.0);
        if g.h < 40.0 {
            return;
        }
        let most = self.marks.iter().flatten().fold(20.0f32, |a, b| a.max(*b)) * 1.15;
        let step = g.w / MANY as f32;
        for q in [0.5, 1.0] {
            let y = g.bottom() - g.h * q;
            p.fill(rect(g.x, y, g.w, 1.0), 0.0, pal.line);
            p.text(&ms(most * q), rect(g.right() - 90.0, y + 3.0, 88.0, 16.0), style(11.0, 450, pal.faint, Align::Right));
        }
        for (i, m) in self.marks.iter().enumerate() {
            let x = g.right() - (self.marks.len() - i) as f32 * step;
            let (h, c) = match m {
                Some(v) => ((g.h * v / most).max(3.0), if *v > 200.0 { pal.warn } else { pal.accent }),
                None => (g.h, pal.bad.alpha(0.55)),
            };
            p.fill(rect(x, g.bottom() - h, (step - 2.0).max(1.5), h), 2.0, c);
        }
    }
    fn draw_flow(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect) {
        let pal = ui.pal;
        let Some(c) = self.cards.get(self.card) else {
            p.text(tr!("Este computador não está em nenhuma rede"), r, style(14.0, 550, pal.dim, Align::Center));
            return;
        };
        let mut y = r.y + 14.0;
        if self.cards.len() > 1 {
            let all: Vec<(&str, Act)> = self.cards.iter().take(4).enumerate().map(|(i, c)| (c.name.as_str(), Act::Card(i))).collect();
            ui.choice(p, rect(r.x + 16.0, y, (all.len() as f32 * 150.0).min(r.w - 32.0), 34.0), &all, self.card);
        } else {
            p.icon(if c.wifi { '\u{E701}' } else { '\u{E839}' }, rect(r.x + 16.0, y, 30.0, 34.0), 17.0, pal.accent);
            p.text(&c.name, rect(r.x + 52.0, y, r.w - 70.0, 34.0), style(15.0, 650, pal.text, Align::Left));
        }
        y += 46.0;
        let facts = self.facts();
        let rows = facts.len().div_ceil(2) as f32;
        let tall = r.bottom() - y - rows * 46.0 - 18.0;
        let (now, w) = (self.flow.back().copied().unwrap_or_default(), (r.w - 32.0 - 12.0) / 2.0);
        let green = Color { a: 1.0, ..pal.good };
        for (i, (name, v, total, c)) in [(tr!("Chegando"), now.0, c.got, pal.accent), (tr!("Saindo"), now.1, c.sent, green)].into_iter().enumerate() {
            let b = rect(r.x + 16.0 + i as f32 * (w + 12.0), y, w, tall);
            p.fill(b, 12.0, pal.well);
            p.text(name, rect(b.x + 14.0, b.y + 10.0, b.w - 28.0, 18.0), style(12.0, 550, pal.dim, Align::Left));
            p.text(&speed(v), rect(b.x + 14.0, b.y + 28.0, b.w - 28.0, 32.0), style(22.0, 650, pal.text, Align::Left));
            p.text(&tr!("{} desde que ligou", files::size(total)), rect(b.x + 14.0, b.y + 60.0, b.w - 28.0, 18.0), style(12.0, 450, pal.faint, Align::Left));
            let all: Vec<f32> = self.flow.iter().map(|f| if i == 0 { f.0 } else { f.1 }).collect();
            let most = all.iter().fold(12_500.0f32, |a, b| a.max(*b)) * 1.1;
            let mut v = vec![0.0; MANY - all.len().min(MANY)];
            v.extend(all.iter().map(|x| x / most));
            let g = rect(b.x + 2.0, b.y + 88.0, b.w - 4.0, b.h - 98.0);
            if g.h > 20.0 {
                p.chart(g, &v, 2.0, c, true);
            }
        }
        y = r.bottom() - rows * 46.0 - 6.0;
        for (i, (name, v)) in facts.iter().enumerate() {
            let b = rect(r.x + 16.0 + (i % 2) as f32 * (w + 12.0), y + (i / 2) as f32 * 46.0, w, 42.0);
            p.text(name, rect(b.x + 12.0, b.y + 3.0, b.w - 24.0, 16.0), style(11.5, 500, pal.dim, Align::Left));
            p.text(v, rect(b.x + 12.0, b.y + 19.0, b.w - 24.0, 18.0), style(13.0, 550, pal.text, Align::Left));
            ui.push_tip(b, Act::Fact(i), tr!("Copiar"));
        }
    }
    /// O que dizer quando a lista está vazia.
    fn hint(&self) -> (char, String, &'static str) {
        if let Some(e) = &self.wrong {
            return ('\u{E783}', e.clone(), "");
        }
        let busy = self.stop.is_some();
        match self.page {
            PING => ('\u{E9D9}', tr!("A internet responde?").into(), tr!("Pergunta a um endereço, uma vez por segundo, e mostra quanto a resposta demora.")),
            PATH if busy => ('\u{E707}', tr!("Procurando o caminho…").into(), ""),
            PATH => ('\u{E707}', tr!("Por onde passa a conexão").into(), tr!("Mostra cada aparelho entre você e o endereço, e onde fica lento.")),
            NAMES if busy => ('\u{E774}', tr!("Perguntando…").into(), ""),
            NAMES if self.asked_names => ('\u{E774}', tr!("Ninguém conhece esse nome").into(), ""),
            NAMES => ('\u{E774}', tr!("O que há atrás de um nome").into(), tr!("Endereços, e-mail e quem cuida dele. Com um endereço, procura o nome.")),
            HOME if busy => ('\u{E703}', tr!("Procurando…").into(), ""),
            HOME if self.looked => ('\u{E703}', tr!("Ninguém respondeu").into(), ""),
            _ => ('\u{E703}', tr!("Quem está na sua rede").into(), tr!("Procura os aparelhos ligados ao mesmo roteador. Nada sai da sua casa.")),
        }
    }
    /// O texto de cada linha, para copiar.
    fn copies(&self) -> Vec<String> {
        match self.page {
            PATH => self.path().iter().map(|(n, h)| format!("{n}\t{}\t{}\t{}", h.ip.map(|i| i.to_string()).unwrap_or("*".into()), h.name.clone().unwrap_or_default(), if h.ip.is_some() { ms(h.ms) } else { String::new() })).collect(),
            NAMES => self.names.iter().map(|n| n.1.value.clone()).collect(),
            HOME => self.peers.values().map(|p| format!("{}\t{}\t{}", p.ip, p.mac, p.name.clone().unwrap_or_default())).collect(),
            _ => vec![],
        }
    }
    fn count(&self) -> usize {
        match self.page {
            PATH => self.path().len(),
            NAMES => self.names.len(),
            HOME => self.peers.len(),
            _ => 0,
        }
    }
    fn copy(&self, d: &mut Desk<Self>, s: &str) {
        if ops::put_text(d.hwnd, s).is_ok() {
            d.say(tr!("Copiado"));
        }
    }
}
impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothNet", name: "Rede", folder: if cfg!(debug_assertions) { "Smooth Net Teste" } else { "Smooth Net" }, icon: '\u{E774}', size: (900.0, 640.0), min: (720.0, 520.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, rx) = channel();
        let arg = |s: &str| std::env::args().any(|a| a == s);
        let page = ["--resposta", "--caminho", "--nomes", "--aparelhos", "--consumo"].iter().position(|s| arg(s)).or(d.saved("pagina").and_then(|s| s.parse().ok())).unwrap_or(0).min(FLOW);
        let mut a = App {
            page,
            field: Field::new(d.saved("endereco").unwrap_or_default()),
            left: 0.0,
            held: false,
            turn: 0,
            stop: None,
            who: None,
            wrong: None,
            marks: VecDeque::new(),
            asked: 0,
            lost: 0,
            sum: 0.0,
            worst: 0.0,
            hops: BTreeMap::new(),
            names: vec![],
            asked_names: false,
            peers: BTreeMap::new(),
            step: (0, 0),
            looked: false,
            cards: vec![],
            card: 0,
            flow: VecDeque::new(),
            last: None,
            ticks: 0,
            small: false,
            tx,
            rx,
        };
        if TEST && arg("--exemplo") {
            a.field = Field::new("www.exemplo.com.br");
            for _ in 0..MANY {
                a.sample();
            }
            if page != FLOW {
                a.go(d);
            }
        }
        a.sample();
        d.timer(TICK, 1000);
        Ok(a)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, size) = (ui.pal, ui.size);
        let b = ui.bar;
        let all = [(tr!("Resposta"), Act::Page(0)), (tr!("Caminho"), Act::Page(1)), (tr!("Nomes"), Act::Page(2)), (tr!("Aparelhos"), Act::Page(3)), (tr!("Consumo"), Act::Page(4))];
        ui.choice(p, rect(b.x + 10.0, b.cy() - 18.0, 470.0f32.min(b.w - 10.0), 36.0), &all, self.page);
        let busy = self.stop.is_some();
        if self.page <= NAMES {
            let w = size.0 - 2.0 * PAD;
            let go = 116.0;
            let quick = if self.page == NAMES { 0.0 } else { 196.0 };
            self.left = ui.field(p, rect(PAD, TOP, w - go - quick - 8.0, 38.0), '\u{E774}', tr!("Endereço, como exemplo.com.br"), &self.field, true, Act::Field);
            if quick > 0.0 {
                let x = size.0 - PAD - go - quick;
                ui.button(p, rect(x, TOP, 94.0, 38.0), tr!("Roteador"), Tone::Plain, Act::Router);
                ui.button(p, rect(x + 100.0, TOP, 88.0, 38.0), tr!("Internet"), Tone::Plain, Act::Internet);
            }
            let s = if busy { tr!("Parar") } else { [tr!("Testar"), tr!("Ver caminho"), tr!("Procurar")][self.page] };
            ui.button(p, rect(size.0 - PAD - go, TOP, go, 38.0), s, if busy { Tone::Plain } else { Tone::Accent }, Act::Go);
        }
        let r = self.area(size);
        ui.card(p, r);
        match self.page {
            FLOW => return self.draw_flow(p, ui, r),
            PING if busy || self.asked > 0 => return self.draw_ping(p, ui, r),
            _ => {}
        }
        if self.count() == 0 {
            let (icon, s, more) = self.hint();
            let y = r.cy() - 80.0;
            p.icon(icon, rect(r.x, y, r.w, 56.0), 38.0, if self.wrong.is_some() { pal.warn } else { pal.accent });
            p.text(&s, rect(r.x + 20.0, y + 62.0, r.w - 40.0, 28.0), style(17.0, 650, pal.text, Align::Center));
            p.text(more, rect(r.x + 20.0, y + 92.0, r.w - 40.0, 22.0), style(13.0, 450, pal.dim, Align::Center));
            if self.page == HOME && !busy {
                ui.button(p, rect(r.cx() - 90.0, y + 128.0, 180.0, 40.0), tr!("Procurar aparelhos"), Tone::Accent, Act::Go);
            }
            return;
        }
        // O cabeçalho da lista.
        let n = self.count();
        let s = match self.page {
            PATH => match (self.who, n) {
                (Some(ip), 1) => tr!("1 passo até {}", ip),
                (Some(ip), n) => tr!("{} passos até {}", n, ip),
                _ => String::new(),
            },
            NAMES if n == 1 => tr!("1 resposta").into(),
            NAMES => tr!("{} respostas", n),
            _ if n == 1 => tr!("1 aparelho").into(),
            _ => tr!("{} aparelhos", n),
        };
        p.text(&s, rect(r.x + 18.0, r.y + 6.0, r.w - 250.0, 34.0), style(12.5, 600, pal.dim, Align::Left));
        if self.page == HOME {
            let b = rect(r.right() - 178.0, r.y + 7.0, 170.0, 32.0);
            if busy {
                p.fill(b, 10.0, pal.track);
                p.fill(rect(b.x, b.y, (b.w * self.step.0 as f32 / self.step.1.max(1) as f32).max(20.0), b.h), 10.0, pal.accent.alpha(0.4));
                p.text(tr!("Parar"), b, style(13.0, 600, pal.text, Align::Center));
                ui.hit(b, Act::Go);
            } else {
                ui.button(p, b, tr!("Procurar de novo"), Tone::Plain, Act::Go);
            }
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        let (r, n) = (self.area(size), self.count());
        (n > 0).then(|| (rect(r.x + 1.0, r.y + 44.0, r.w - 2.0, r.h - 50.0), n as f32 * ROW + 4.0))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w) = (ui.pal, ui.size.0);
        let line = |i: usize| rect(8.0, i as f32 * ROW, w - 22.0, ROW - 4.0);
        let two = |p: &Painter, r: Rect, x: f32, a: &str, b: &str, dim: bool| {
            let y = if b.is_empty() { r.y + 14.0 } else { r.y + 5.0 };
            p.text(a, rect(r.x + x, y, r.w - x - 190.0, 20.0), style(13.5, 600, if dim { pal.faint } else { pal.text }, Align::Left));
            p.text(b, rect(r.x + x, r.y + 25.0, r.w - x - 190.0, 18.0), style(12.0, 450, pal.dim, Align::Left));
        };
        match self.page {
            PATH => {
                let all = self.path();
                let most = all.iter().map(|h| h.1.ms).fold(10.0f32, f32::max);
                for (i, (n, h)) in all.iter().enumerate() {
                    let r = line(i);
                    if i + 1 < all.len() {
                        p.fill(rect(r.x + 24.0, r.cy(), 2.0, ROW), 0.0, pal.line);
                    }
                    let c = rect(r.x + 11.0, r.cy() - 14.0, 28.0, 28.0);
                    p.fill(c, 14.0, pal.solid);
                    p.fill(c, 14.0, if h.last { pal.accent } else { pal.track });
                    p.text(&n.to_string(), c, style(12.0, 650, if h.last { pal.on_accent } else { pal.dim }, Align::Center));
                    match h.ip {
                        Some(ip) => {
                            let ip = ip.to_string();
                            two(p, r, 54.0, h.name.as_deref().unwrap_or(&ip), if h.name.is_some() { &ip } else { "" }, false);
                            let bar = 90.0 * h.ms / most;
                            p.fill(rect(r.right() - 188.0, r.cy() - 3.0, 90.0, 6.0), 3.0, pal.track);
                            p.fill(rect(r.right() - 188.0, r.cy() - 3.0, bar.max(6.0), 6.0), 3.0, if h.ms > 200.0 { pal.warn } else { pal.accent });
                            p.text(&if h.ms < 1.0 { "< 1 ms".into() } else { ms(h.ms) }, rect(r.right() - 90.0, r.y, 80.0, r.h), style(13.0, 600, pal.text, Align::Right));
                        }
                        None => two(p, r, 54.0, tr!("Não se apresenta"), tr!("Muitos aparelhos passam a conexão adiante e não respondem"), true),
                    }
                    ui.hit(r, Act::Copy(i));
                }
            }
            NAMES => {
                for (i, (_, x)) in self.names.iter().enumerate() {
                    let r = line(i);
                    let c = rect(r.x + 10.0, r.cy() - 13.0, 66.0, 26.0);
                    p.fill(c, 8.0, pal.accent.alpha(0.2));
                    p.text(x.kind, c, style(12.0, 700, pal.accent, Align::Center));
                    two(p, r, 90.0, &x.value, probe::meaning(x.kind), false);
                    p.text(&life(x.life), rect(r.right() - 150.0, r.y, 140.0, r.h), style(12.0, 450, pal.faint, Align::Right));
                    ui.hit(r, Act::Copy(i));
                }
            }
            HOME => {
                let c = self.cards.first();
                for (i, x) in self.peers.values().enumerate() {
                    let r = line(i);
                    let (me, gate) = (c.is_some_and(|c| c.ip == Some(x.ip)), c.is_some_and(|c| c.gate == Some(x.ip)));
                    let (icon, what) = if me { ('\u{E977}', tr!("Este computador")) } else if gate { ('\u{E839}', tr!("Roteador")) } else if x.hidden { ('\u{E8EA}', tr!("Talvez um celular")) } else { ('\u{E772}', "") };
                    p.icon(icon, rect(r.x + 8.0, r.y, 36.0, r.h), 18.0, if me || gate { pal.accent } else { pal.dim });
                    two(p, r, 54.0, x.name.as_deref().unwrap_or(tr!("Não disse o nome")), &format!("{}   ·   {}", x.ip, x.mac), x.name.is_none());
                    p.text(what, rect(r.right() - 180.0, r.y, 170.0, r.h), style(12.0, 500, pal.dim, Align::Right));
                    ui.hit(r, Act::Copy(i));
                }
            }
            _ => {}
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        if a == Act::Field {
            let i = d.gfx.shared.char_at(&self.field.string(), 13.0, 400, at.0 - self.left);
            if self.held {
                self.field.caret = i;
            } else {
                self.field.mark(i, i);
            }
            self.held = !end;
            d.paint();
        }
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Field => {}
            Act::Page(n) => {
                if n != self.page {
                    self.halt();
                    (self.page, self.wrong) = (n, None);
                    d.jump(0.0);
                    d.store();
                }
            }
            Act::Go => {
                self.go(d);
                d.store();
            }
            Act::Router | Act::Internet => {
                self.cards = home::cards(self.ticks);
                let ip = if a == Act::Internet { Some(Ipv4Addr::new(1, 1, 1, 1)) } else { self.cards.iter().find_map(|c| c.gate) };
                match ip {
                    Some(ip) => {
                        self.field = Field::new(&ip.to_string());
                        self.halt();
                        self.go(d);
                    }
                    None => d.say(tr!("Este computador não está em nenhuma rede")),
                }
            }
            Act::Copy(i) => {
                if let Some(s) = self.copies().get(i) {
                    self.copy(d, s);
                }
            }
            Act::Card(i) => {
                (self.card, self.last) = (i, None);
                self.flow.clear();
                self.sample();
            }
            Act::Fact(i) => {
                if let Some(f) = self.facts().get(i) {
                    self.copy(d, &f.1);
                }
            }
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        match e {
            Ev::Timer(TICK) => {
                self.small = unsafe { windows::Win32::UI::WindowsAndMessaging::IsIconic(d.hwnd).as_bool() };
                if self.page != FLOW || self.small {
                    return Ok(());
                }
                self.sample();
            }
            Ev::Wake => {
                let all: Vec<_> = self.rx.try_iter().collect();
                for (turn, g) in all {
                    if turn != self.turn {
                        continue;
                    }
                    match g {
                        Got::Found(ip) => self.who = Some(ip),
                        Got::Fail(e) => self.wrong = Some(e),
                        Got::Echo(m) => {
                            self.asked += 1;
                            match m {
                                Some(v) => (self.sum, self.worst) = (self.sum + v as f64, self.worst.max(v)),
                                None => self.lost += 1,
                            }
                            self.marks.push_back(m);
                            if self.marks.len() > MANY {
                                self.marks.pop_front();
                            }
                        }
                        Got::Hop(n, h) => {
                            self.hops.insert(n, h);
                        }
                        Got::Name(n, s) => {
                            if let Some(h) = self.hops.get_mut(&n) {
                                h.name = Some(s);
                            }
                        }
                        Got::Records(k, v) => {
                            self.names.extend(v.into_iter().map(|r| (k, r)));
                            self.names.sort_by_key(|n| n.0);
                        }
                        Got::Peer(p) => {
                            self.peers.insert(p.ip, p);
                        }
                        Got::Step(n) => self.step.0 = self.step.0.max(n),
                        Got::End => self.stop = None,
                    }
                }
            }
            Ev::Char(c) if !c.is_control() && self.page <= NAMES && self.field.string().chars().count() < 253 => self.field.insert(&c.to_string()),
            Ev::Double(..) if self.page <= NAMES => self.field.mark_all(),
            Ev::Key(k) => match VIRTUAL_KEY(k) {
                VK_ESCAPE if self.stop.is_some() => self.halt(),
                VK_ESCAPE => d.quit(),
                VK_TAB if ctrl => return self.act(d, Act::Page((self.page + if shift { 4 } else { 1 }) % 5)),
                VK_RETURN | VK_F5 if self.page != FLOW => {
                    // Outro endereço na caixa: para o de antes e começa este.
                    if self.page <= NAMES {
                        self.halt();
                    }
                    return self.act(d, Act::Go);
                }
                VK_C if ctrl && self.field.marked().is_empty() && self.count() > 0 => {
                    let s = self.copies().join("\r\n");
                    self.copy(d, &s);
                }
                _ if self.page > NAMES => return Ok(()),
                VK_V if ctrl => {
                    let t: String = ops::text().unwrap_or_default().lines().next().unwrap_or_default().chars().filter(|c| !c.is_control()).take(253).collect();
                    self.field.insert(&probe::clean(&t));
                }
                VK_C | VK_X if ctrl => {
                    let s = self.field.marked();
                    if !s.is_empty() && ops::put_text(d.hwnd, &s).is_ok() && VIRTUAL_KEY(k) == VK_X {
                        self.field.insert("");
                    }
                }
                k => {
                    if self.field.key(k, ctrl, shift) == Did::Nothing {
                        return Ok(());
                    }
                }
            },
            _ => return Ok(()),
        }
        d.paint();
        Ok(())
    }
    fn closing(&mut self, _: &mut Desk<Self>) -> bool {
        self.halt();
        true
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("pagina", self.page.to_string()), ("endereco", probe::clean(&self.field.string()))]
    }
}
fn main() {
    shell::run::<App>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeros_para_gente() {
        assert!(ms(0.4).contains("1 ms") && ms(27.6) == "28 ms" && matches!(ms(4.25).as_str(), "4,2 ms" | "4.2 ms" | "4,3 ms" | "4.3 ms"));
        assert_eq!(speed(12_500_000.0), "100 Mbps");
        assert_eq!(speed(12_500.0), "100 Kbps");
        assert_ne!(verdict(20.0, 0.0), verdict(20.0, 12.0));
        assert_ne!(verdict(0.0, 100.0), verdict(0.0, 0.0));
    }
}
