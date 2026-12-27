//! Limpeza: mostra o que sobrou no disco e apaga só o que a pessoa deixar marcado.
#![windows_subsystem = "windows"]
mod boss;
mod spare;

use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::Ev;
use smooth_base::{files, ops, style, tr};
use smooth_compose::{Align, Painter};
use smooth_motion::Animated;
use smooth_shapes::{rect, Rect};
use spare::{How, Kind, Sum};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Turn(usize),
    Open(usize),
    Clean,
    CleanNow,
    Stop,
    Again,
    Boss,
    Old,
}
enum Done {
    Size(usize, Sum),
    Cut(usize, Sum),
    End,
}
#[derive(PartialEq, Clone, Copy)]
enum Job {
    Rest,
    Looking,
    Cutting,
}
struct App {
    kinds: Vec<Kind>,
    sums: Vec<Option<Sum>>,
    on: Vec<bool>,
    job: Job,
    /// Qual está sendo limpo.
    now: Option<usize>,
    live: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    /// O que a última limpeza fez.
    out: Option<Sum>,
    failed: bool,
    room: Option<(u64, u64)>,
    boss: bool,
    old: bool,
    /// O número grande corre até o valor novo.
    big: Animated,
    at: usize,
    keys: bool,
}
const TICK: usize = MINE;
const TOP: f32 = BAR + 116.0;
const ROW: f32 = 58.0;
const HEAD: f32 = 34.0;
/// A pessoa que abriu a janela de administrador: se for outra conta, o que é dela não aparece.
const FROM: &str = "--de";

impl App {
    fn drive(&self) -> PathBuf {
        PathBuf::from(format!("{}\\", std::env::var("SystemDrive").unwrap_or("C:".into())))
    }
    fn look(&mut self, d: &mut Desk<Self>) {
        self.job = Job::Looking;
        self.sums = vec![None; self.kinds.len()];
        self.stop = Default::default();
        self.room = if cfg!(debug_assertions) { Some((182_400_000_000, 511_000_000_000)) } else { spare::room(&self.drive()) };
        self.old = if cfg!(debug_assertions) { true } else { spare::old_windows() };
        let (bell, tx, stop, kinds, boss) = (d.bell(), self.tx.clone(), self.stop.clone(), self.kinds.clone(), self.boss);
        std::thread::spawn(move || {
            for (i, k) in kinds.iter().enumerate() {
                let s = if cfg!(debug_assertions) { fake(i) } else if k.boss && !boss { Sum::default() } else { spare::measure(k, &AtomicU64::new(0), &stop) };
                let _ = tx.send(Done::Size(i, s));
                bell();
            }
            let _ = tx.send(Done::End);
            bell();
        });
        d.paint();
    }
    fn cut(&mut self, d: &mut Desk<Self>) {
        let todo: Vec<(usize, Kind)> = self.picked().map(|i| (i, self.kinds[i].clone())).collect();
        if todo.is_empty() || self.job != Job::Rest {
            return;
        }
        self.job = Job::Cutting;
        self.now = Some(todo[0].0);
        self.live.store(0, Ordering::Relaxed);
        self.stop = Default::default();
        (self.out, self.failed) = (Some(Sum::default()), false);
        let (bell, tx, stop, live, h) = (d.bell(), self.tx.clone(), self.stop.clone(), self.live.clone(), d.hwnd.0 as isize);
        std::thread::spawn(move || {
            for (i, k) in todo {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let s = if cfg!(debug_assertions) {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    live.fetch_add(fake(i).size, Ordering::Relaxed);
                    Sum { kept: i as u64 % 3, ..fake(i) }
                } else {
                    spare::clean(&k, h, &live, &stop)
                };
                let _ = tx.send(Done::Cut(i, s));
                bell();
            }
            let _ = tx.send(Done::End);
            bell();
        });
        d.timer(TICK, 60);
        d.paint();
    }
    fn may(&self, i: usize) -> bool {
        let k = &self.kinds[i];
        (!k.boss || self.boss) && (k.how == How::Parts || self.sums[i].is_some_and(|s| s.count > 0))
    }
    fn picked(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.kinds.len()).filter(|i| self.on[*i] && self.may(*i))
    }
    fn total(&self) -> u64 {
        self.picked().filter_map(|i| self.sums[i]).map(|s| s.size).sum()
    }
    fn aim(&mut self, d: &Desk<Self>) {
        let to = (self.total() as f32 / 1e6).max(0.0);
        if (self.big.target() - to).abs() > 0.01 {
            self.big.go(Instant::now(), to, d.theme.motion.follow());
        }
    }
    /// Onde começa cada linha; antes da primeira do Windows vai um título.
    fn row(&self, i: usize) -> f32 {
        let boss = self.kinds[..=i].iter().filter(|k| k.boss).count() > 0;
        HEAD + i as f32 * ROW + if boss { HEAD + 8.0 } else { 0.0 }
    }
    fn lead(&self) -> usize {
        self.kinds.iter().position(|k| k.boss).unwrap_or(self.kinds.len())
    }
}
/// Tamanhos inventados, para a versão de teste.
fn fake(i: usize) -> Sum {
    let size = [1_842_000_000, 96_400_000, 41_200_000, 635_000_000, 210_700_000, 3_120_000_000, 512_300_000, 2_260_000_000, 804_000_000, 18_300_000, 0, 73_500_000, 0][i.min(12)];
    Sum { size, count: size / 1_500_000, kept: 0 }
}

impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothClean", name: "Limpeza", folder: "Smooth Clean", icon: '\u{EA99}', size: (720.0, 700.0), min: (520.0, 420.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, rx) = channel();
        let args: Vec<String> = std::env::args().collect();
        let boss = boss::elevated() || (cfg!(debug_assertions) && args.iter().any(|a| a == "--chefe"));
        let mut kinds = spare::kinds();
        // Aberta com a senha de outra conta, só cuida do que é do Windows.
        let me = std::env::var("USERPROFILE").unwrap_or_default();
        if boss && args.iter().position(|a| a == FROM).and_then(|i| args.get(i + 1)).is_some_and(|p| !p.eq_ignore_ascii_case(&me)) {
            kinds.retain(|k| k.boss);
        }
        let saved = d.saved("marcados");
        let on = kinds.iter().map(|k| saved.as_ref().map_or(k.on, |s| if s.split(' ').any(|x| x == k.key) { true } else { k.on && !s.split(' ').any(|x| x.strip_prefix('-') == Some(k.key)) })).collect();
        let n = kinds.len();
        let mut a = App { kinds, sums: vec![None; n], on, job: Job::Rest, now: None, live: Default::default(), stop: Default::default(), tx, rx, out: None, failed: false, room: None, boss, old: false, big: Animated::new(0.0), at: 0, keys: false };
        a.look(d);
        Ok(a)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (w, pal) = (ui.size.0, ui.pal);
        let c = rect(PAD, BAR, w - 2.0 * PAD, 104.0);
        ui.card(p, c);
        let now = Instant::now();
        let cutting = self.job == Job::Cutting;
        let done = self.job == Job::Rest && self.out.is_some();
        let bw = 128.0;
        let big = if cutting { files::size(self.live.load(Ordering::Relaxed)) } else if let (true, Some(o)) = (done, self.out) { files::size(o.size) } else { files::size((self.big.value(now).max(0.0) as f64 * 1e6) as u64) };
        let what = match self.job {
            Job::Looking => tr!("Medindo…").to_string(),
            Job::Cutting => self.now.map(|i| tr!("Limpando: {}", self.kinds[i].name)).unwrap_or_default(),
            Job::Rest => match self.out {
                Some(o) if self.failed => tr!("Liberados. O Windows não conseguiu arrumar as peças antigas; {} itens ficaram.", o.kept),
                Some(o) if o.kept > 0 => tr!("Liberados. {} itens em uso ficaram.", o.kept),
                Some(_) => tr!("Liberados.").into(),
                None => tr!("para liberar").into(),
            },
        };
        let left = c.w - bw - 52.0;
        p.text(&big, rect(c.x + 20.0, c.y + 12.0, left, 40.0), style(30.0, 650, if done { pal.good } else { pal.text }, Align::Left));
        p.text(&what, rect(c.x + 20.0, c.y + 50.0, left, 20.0), style(12.5, 500, pal.dim, Align::Left));
        if let Some((free, all)) = self.room.filter(|r| r.1 > 0) {
            // O disco: usado, e a parte que a limpeza devolve.
            let r = rect(c.x + 20.0, c.y + 80.0, left - 150.0, 6.0);
            let used = 1.0 - free as f32 / all as f32;
            let back = if self.out.is_some() { 0.0 } else { (self.total() as f32 / all as f32).min(used) };
            p.fill(r, 3.0, pal.track);
            p.fill(rect(r.x, r.y, r.w * used, r.h), 3.0, pal.accent);
            if back * r.w > 1.0 {
                p.fill(rect(r.x + r.w * (used - back), r.y, r.w * back, r.h), 3.0, pal.good);
            }
            p.text(&tr!("{} livres", files::size(free)), rect(r.right() + 12.0, r.y - 7.0, 138.0, 20.0), style(12.0, 500, pal.faint, Align::Left));
        }
        let b = rect(c.right() - bw - 18.0, c.y + 32.0, bw, 40.0);
        if cutting {
            ui.button(p, b, tr!("Parar"), Tone::Plain, Act::Stop);
        } else if done {
            ui.button(p, b, tr!("Medir de novo"), Tone::Plain, Act::Again);
        } else if self.job == Job::Rest && self.picked().next().is_some() {
            ui.button(p, b, tr!("Limpar"), Tone::Accent, Act::Clean);
        } else {
            p.fill(b, 11.0, pal.track);
            p.text(tr!("Limpar"), b, style(13.0, 600, pal.faint, Align::Center));
        }
    }
    fn body(&mut self, (w, h): (f32, f32)) -> Option<(Rect, f32)> {
        let n = self.kinds.len();
        Some((rect(PAD, TOP, w - 2.0 * PAD, h - TOP - PAD), if n == 0 { 0.0 } else { self.row(n - 1) + ROW + if self.old { ROW + 4.0 } else { 0.0 } + if self.boss { 0.0 } else { 4.0 } }))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (w, pal) = (ui.size.0, ui.pal);
        let title = |p: &Painter, s: &str, y: f32| p.text(s, rect(10.0, y, w - 20.0, HEAD - 6.0), style(12.5, 600, pal.dim, Align::Left));
        let lead = self.lead();
        if lead > 0 {
            title(p, tr!("Da sua conta"), 2.0);
        }
        if lead < self.kinds.len() {
            let y = self.row(lead) - HEAD + 2.0;
            title(p, tr!("Do Windows"), y);
            if !self.boss {
                let s = tr!("Abrir como administrador");
                let bw = p.measure(s, 12.5, 600) + 28.0;
                ui.button(p, rect(w - bw - 6.0, y - 4.0, bw, 28.0), s, Tone::Plain, Act::Boss);
            }
        }
        for i in 0..self.kinds.len() {
            let k = &self.kinds[i];
            let r = rect(0.0, self.row(i), w - 6.0, ROW - 6.0);
            if !p.sees(r) {
                continue;
            }
            let locked = k.boss && !self.boss;
            let can = self.may(i) && self.job == Job::Rest;
            let on = self.on[i] && self.may(i);
            ui.card(p, r);
            if self.keys && self.at == i {
                p.stroke(r, 14.0, 1.5, pal.accent);
            }
            // A caixa de marcar.
            let b = rect(r.x + 16.0, r.cy() - 10.0, 20.0, 20.0);
            if on {
                p.fill(b, 6.0, pal.accent);
                p.icon('\u{E73E}', b, 12.0, pal.on_accent);
            } else {
                p.stroke(b, 6.0, 1.5, if self.may(i) { pal.dim } else { pal.line });
            }
            let faint = locked || (!self.may(i) && self.sums[i].is_some());
            p.icon(k.icon, rect(r.x + 48.0, r.y, 24.0, r.h), 17.0, if faint { pal.faint } else { pal.dim });
            let size = match (k.how, self.sums[i]) {
                _ if locked => String::new(),
                (How::Parts, _) => String::new(),
                (_, None) => "…".into(),
                (_, Some(s)) if s.count == 0 => tr!("Nada").into(),
                (_, Some(s)) => files::size(s.size),
            };
            let folder = can && k.how != How::Parts;
            let long = r.w - 84.0 - 150.0;
            p.text(k.name, rect(r.x + 82.0, r.y + 7.0, long, 20.0), style(13.5, 550, if faint { pal.dim } else { pal.text }, Align::Left));
            p.text(k.about, rect(r.x + 82.0, r.y + 26.0, long + if size.is_empty() { 140.0 } else { 0.0 }, 18.0), style(12.0, 450, pal.faint, Align::Left));
            p.text(&size, rect(r.right() - 150.0, r.y, 100.0, r.h), style(13.5, 600, if on { pal.text } else { pal.dim }, Align::Right));
            if can {
                ui.round(r, 14.0, Act::Turn(i));
            }
            if folder {
                ui.icon(p, rect(r.right() - 42.0, r.cy() - 16.0, 32.0, 32.0), '\u{E838}', false, tr!("Abrir a pasta"), Act::Open(i));
            }
        }
        if self.old && !self.kinds.is_empty() {
            let r = rect(0.0, self.row(self.kinds.len() - 1) + ROW + 4.0, w - 6.0, ROW - 6.0);
            ui.card(p, r);
            p.icon('\u{E8B7}', rect(r.x + 48.0, r.y, 24.0, r.h), 17.0, pal.dim);
            p.text(tr!("A instalação anterior do Windows ainda está guardada"), rect(r.x + 82.0, r.y + 7.0, r.w - 230.0, 20.0), style(13.5, 550, pal.text, Align::Left));
            p.text(tr!("Serve para voltar atrás. O próprio Windows é que a tira"), rect(r.x + 82.0, r.y + 26.0, r.w - 230.0, 18.0), style(12.0, 450, pal.faint, Align::Left));
            ui.button(p, rect(r.right() - 132.0, r.cy() - 16.0, 120.0, 32.0), tr!("Configurações"), Tone::Plain, Act::Old);
        }
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Turn(i) if self.may(i) && self.job == Job::Rest => {
                self.on[i] ^= true;
                (self.at, self.out) = (i, None);
                self.aim(d);
                d.timer(TICK, 15);
                d.store();
            }
            Act::Open(i) => match self.kinds[i].how {
                How::Bin => {
                    if !ops::sibling("Bin").is_some_and(|x| std::process::Command::new(x).spawn().is_ok()) {
                        boss::open(windows::core::w!("shell:RecycleBinFolder"));
                    }
                }
                _ => {
                    if let Some(r) = self.kinds[i].roots.iter().find(|r| r.dir.is_dir()) {
                        ops::open_in("Files", &r.dir);
                    }
                }
            },
            Act::Clean if self.job == Job::Rest && self.picked().next().is_some() => {
                let names: Vec<&str> = self.picked().map(|i| self.kinds[i].name).collect();
                let bin = self.picked().any(|i| self.kinds[i].how == How::Bin);
                let mut body = tr!("Sai de vez, sem passar pela Lixeira:\n{}.", names.join(", "));
                if bin {
                    body += "\n\n";
                    body += tr!("A Lixeira está marcada: o que há nela não volta mais.");
                }
                let title = if self.total() > 0 { tr!("Apagar {}?", files::size(self.total())) } else { tr!("Limpar agora?").into() };
                d.ask(title, body, vec![Reply { text: tr!("Limpar"), tone: if bin { Tone::Red } else { Tone::Accent }, act: Some(Act::CleanNow) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }])?;
            }
            Act::CleanNow => self.cut(d),
            Act::Stop => self.stop.store(true, Ordering::Relaxed),
            Act::Again if self.job == Job::Rest => {
                self.out = None;
                self.look(d);
            }
            Act::Boss => {
                let me = std::env::var("USERPROFILE").unwrap_or_default();
                if boss::elevate(d.hwnd, &[FROM, &me]) {
                    d.quit();
                }
            }
            Act::Old => boss::open(windows::core::w!("ms-settings:storagesense")),
            _ => {}
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Timer(TICK) => {
                if self.job != Job::Cutting && self.big.settled(Instant::now()) {
                    d.stop(TICK);
                }
                d.paint();
            }
            Ev::Wake => {
                while let Ok(x) = self.rx.try_recv() {
                    match x {
                        Done::Size(i, s) => self.sums[i] = Some(s),
                        Done::Cut(i, s) => {
                            if let Some(o) = &mut self.out {
                                *o = Sum { size: o.size + s.size, count: o.count + s.count, kept: o.kept + if self.kinds[i].how == How::Parts { 0 } else { s.kept } };
                            }
                            self.failed |= self.kinds[i].how == How::Parts && s.kept > 0;
                            self.sums[i] = Some(Sum::default());
                            let next = self.picked().find(|n| *n > i);
                            self.now = next.or(self.now);
                        }
                        Done::End => {
                            if self.job == Job::Cutting && !cfg!(debug_assertions) {
                                self.room = spare::room(&self.drive());
                            }
                            (self.job, self.now) = (Job::Rest, None);
                        }
                    }
                }
                self.aim(d);
                d.timer(TICK, if self.job == Job::Cutting { 60 } else { 15 });
                d.paint();
            }
            Ev::Key(k) => {
                let n = self.kinds.len();
                match VIRTUAL_KEY(k) {
                    VK_ESCAPE if self.job == Job::Cutting => return self.act(d, Act::Stop),
                    VK_ESCAPE => d.quit(),
                    VK_F5 => return self.act(d, Act::Again),
                    VK_RETURN => return self.act(d, Act::Clean),
                    VK_SPACE if self.keys && n > 0 => return self.act(d, Act::Turn(self.at)),
                    k @ (VK_DOWN | VK_UP) if n > 0 => {
                        self.at = if !self.keys { self.at } else if k == VK_DOWN { (self.at + 1).min(n - 1) } else { self.at.saturating_sub(1) };
                        self.keys = true;
                        let y = self.row(self.at);
                        let long = d.size.1 - TOP - PAD;
                        if y - HEAD < d.unrolled() {
                            d.scroll_to(y - HEAD, d.theme.motion.sink())?;
                        } else if y + ROW > d.unrolled() + long {
                            d.scroll_to(y + ROW - long, d.theme.motion.sink())?;
                        }
                        d.paint();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        // Fechar no meio para depois do arquivo da vez.
        self.stop.store(true, Ordering::Relaxed);
        let _ = d;
        true
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("marcados", self.kinds.iter().zip(&self.on).map(|(k, on)| if *on { k.key.to_string() } else { format!("-{}", k.key) }).collect::<Vec<_>>().join(" "))]
    }
}
fn main() {
    shell::run::<App>();
}
