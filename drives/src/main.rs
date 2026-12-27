//! Unidades: os discos do computador, a saúde deles e os cuidados que o Windows sabe ter.
#![windows_subsystem = "windows"]
mod boss;
mod dev;
mod job;

use dev::{Disk, Volume};
use job::{End, Task};
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{files, ops, style, tr};
use smooth_compose::{Align, Painter};
use smooth_shapes::{rect, Rect};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Row(char),
    Do(Task, char),
    Stop,
    More(char),
    Open(char),
    Disk(char),
    Clean,
    Name(char),
    Named,
    NoName,
    Field,
    Letters(char),
    Letter(char, char),
    Relet(char, char),
    Eject(u32),
    Format(char),
    Again,
}
enum Got {
    List(Vec<Disk>),
    End(Task, char, End),
    Out(std::result::Result<(), String>),
}
struct Work {
    task: Task,
    letter: char,
    at: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
}
struct App {
    disks: Vec<Disk>,
    ready: bool,
    work: Option<Work>,
    /// O que a última tarefa de cada unidade deu, para mostrar na linha dela.
    ends: Vec<(char, Task, End)>,
    name: Option<(char, Field)>,
    /// A unidade marcada pelo teclado.
    at: Option<char>,
    boss: bool,
    tx: Sender<Got>,
    rx: Receiver<Got>,
    bits: u32,
    /// O pedido que veio da janela sem permissão.
    todo: Option<Vec<String>>,
}
const WATCH: usize = MINE;
const ROW: f32 = 84.0;
const HEAD: f32 = 66.0;
const GAP: f32 = 12.0;
const DO: &str = "--fazer";
const LETTERS: [&str; 26] = ["A:", "B:", "C:", "D:", "E:", "F:", "G:", "H:", "I:", "J:", "K:", "L:", "M:", "N:", "O:", "P:", "Q:", "R:", "S:", "T:", "U:", "V:", "W:", "X:", "Y:", "Z:"];

fn root(c: char) -> String {
    format!("{c}:\\")
}
fn title(v: &Volume) -> String {
    if v.name.is_empty() { tr!("Disco local ({}:)", v.letter) } else { format!("{} ({}:)", v.name, v.letter) }
}
/// O Windows não otimiza os formatos dos pen drives.
fn tunes(v: &Volume) -> bool {
    matches!(v.system.as_str(), "NTFS" | "ReFS")
}
fn tall(d: &Disk) -> f32 {
    HEAD + if d.vols.is_empty() { 0.0 } else { d.vols.len() as f32 * ROW + 4.0 } + GAP
}
/// O que se diz do disco na linha de cima.
fn facts(d: &Disk) -> String {
    let mut v = vec![match d.flash {
        Some(true) => "SSD".to_string(),
        Some(false) => tr!("Disco rígido").into(),
        None => String::new(),
    }];
    v.push(d.bus.into());
    v.push(files::size(d.all));
    if let Some(t) = d.heat {
        v.push(format!("{t} °C"));
    }
    if let Some(h) = d.health {
        v.push(tr!("ligado por {} horas", h.hours));
        v.push(tr!("{} gravados", files::size(h.written)));
    }
    v.retain(|s| !s.is_empty());
    v.join("  ·  ")
}
impl App {
    fn load(&self, d: &Desk<Self>) {
        let (tx, bell) = (self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            let _ = tx.send(Got::List(dev::list()));
            bell();
        });
    }
    fn vol(&self, c: char) -> Option<(&Disk, &Volume)> {
        self.disks.iter().find_map(|d| d.vols.iter().find(|v| v.letter == c).map(|v| (d, v)))
    }
    fn letters(&self) -> Vec<char> {
        self.disks.iter().flat_map(|d| d.vols.iter().map(|v| v.letter)).collect()
    }
    fn top(&self, c: char) -> Option<f32> {
        let mut y = 0.0;
        for d in &self.disks {
            if let Some(i) = d.vols.iter().position(|v| v.letter == c) {
                return Some(y + HEAD + i as f32 * ROW);
            }
            y += tall(d);
        }
        None
    }
    /// Sem permissão, abre outra janela que a tenha e deixa o pedido com ela.
    fn boss(&self, d: &mut Desk<Self>, args: &[&str]) -> bool {
        if self.boss {
            return true;
        }
        let mut v = vec![DO];
        v.extend(args);
        if boss::elevate(d.hwnd, &v) {
            d.quit();
        }
        false
    }
    fn begin(&mut self, d: &mut Desk<Self>, task: Task, c: char) {
        let Some((_, v)) = self.vol(c) else { return };
        let system = v.system.clone();
        if self.work.is_some() || task == Task::Tune && !tunes(v) {
            return;
        }
        let what = match task {
            Task::Tune => "otimizar",
            Task::Check => "verificar",
            Task::Mend => "consertar",
        };
        if !self.boss(d, &[what, &c.to_string()]) {
            return;
        }
        self.ends.retain(|e| e.0 != c);
        let w = Work { task, letter: c, at: Arc::new(AtomicU32::new(job::UNKNOWN)), stop: Default::default() };
        let (at, stop, tx, bell) = (w.at.clone(), w.stop.clone(), self.tx.clone(), d.bell());
        let ring = d.bell();
        std::thread::spawn(move || {
            let e = job::run(task, c, &system, at, stop, ring);
            let _ = tx.send(Got::End(task, c, e));
            bell();
        });
        self.work = Some(w);
        d.paint();
    }
    fn rename(&mut self, d: &mut Desk<Self>, c: char, name: &str) -> Result<()> {
        let Some((_, v)) = self.vol(c) else { return Ok(()) };
        let name = dev::clean(name, &v.system);
        if name == v.name {
            return Ok(());
        }
        // Um pen drive aceita sem permissão; os discos de dentro, não.
        match dev::rename(c, &name) {
            Ok(()) => {
                if let Some(v) = self.disks.iter_mut().flat_map(|d| &mut d.vols).find(|v| v.letter == c) {
                    v.name = name;
                }
            }
            Err(e) if !self.boss && e.code() == windows::Win32::Foundation::E_ACCESSDENIED => {
                self.boss(d, &["nome", &c.to_string(), &name]);
            }
            Err(e) => d.say(tr!("O nome não mudou: {}", e.message())),
        }
        Ok(())
    }
    fn relet(&mut self, d: &mut Desk<Self>, from: char, to: char) {
        if !self.boss(d, &["letra", &from.to_string(), &to.to_string()]) {
            return;
        }
        match dev::letter(from, to) {
            Ok(()) => {
                d.say(tr!("Agora é a unidade {}:", to));
                self.load(d);
            }
            Err(e) => d.say(tr!("A letra não mudou: {}", e.message())),
        }
    }
    /// O que a janela sem permissão pediu, assim que a lista chega.
    fn asked(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let Some(v) = self.todo.take().filter(|_| self.boss) else { return Ok(()) };
        let one = |i: usize| v.get(i).and_then(|s| s.chars().next()).filter(|c| c.is_ascii_uppercase());
        let Some(c) = one(1).filter(|c| self.vol(*c).is_some()) else { return Ok(()) };
        match v[0].as_str() {
            "otimizar" => self.begin(d, Task::Tune, c),
            "verificar" => self.begin(d, Task::Check, c),
            "consertar" => self.begin(d, Task::Mend, c),
            "nome" => return self.rename(d, c, v.get(2).map_or("", |s| s)),
            "letra" => {
                let home = self.vol(c).is_some_and(|v| v.1.home);
                if let Some(to) = one(2).filter(|t| !home && dev::free_letters().contains(t)) {
                    self.relet(d, c, to);
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn state(&self, v: &Volume) -> (String, u8) {
        if let Some(w) = self.work.as_ref().filter(|w| w.letter == v.letter) {
            let what = match w.task {
                Task::Tune => tr!("Otimizando"),
                Task::Check => tr!("Verificando"),
                Task::Mend => tr!("Consertando"),
            };
            let p = w.at.load(Relaxed);
            return (if p == job::UNKNOWN { format!("{what}…") } else { format!("{what}… {p}%") }, 0);
        }
        if let Some((_, t, e)) = self.ends.iter().find(|e| e.0 == v.letter) {
            return match (t, e) {
                (Task::Tune, End::Good) => (tr!("Otimizado agora").into(), 1),
                (Task::Tune, End::Failed) => (tr!("O Windows não conseguiu otimizar").into(), 2),
                (_, End::Mended) | (Task::Mend, End::Good) => (tr!("Consertado").into(), 1),
                (_, End::Good) => (tr!("Nenhum defeito").into(), 1),
                (_, End::Bad) if v.home => (tr!("Tem defeitos. O Windows conserta ao reiniciar").into(), 2),
                (_, End::Bad) => (tr!("Tem defeitos").into(), 2),
                (Task::Mend, End::Failed) => (tr!("Não deu para consertar: feche o que usa esta unidade").into(), 2),
                (_, End::Failed) => (tr!("Não deu para verificar").into(), 2),
                (_, End::Stopped) => (tr!("Parado no meio").into(), 0),
            };
        }
        let s = match v.tuned {
            Some(0) => tr!("otimizado hoje").into(),
            Some(1) => tr!("otimizado ontem").into(),
            Some(n) => tr!("otimizado há {} dias", n),
            None => String::new(),
        };
        let mut o = vec![tr!("{} livres de {}", files::size(v.free), files::size(v.all)), v.system.clone(), s];
        o.retain(|s| !s.is_empty());
        (o.join("  ·  "), 0)
    }
    fn more(&self, d: &mut Desk<Self>, c: char) -> Result<()> {
        let (Some((k, v)), Some(y)) = (self.vol(c), self.top(c)) else { return Ok(()) };
        let i = |icon, text: &'static str, keys: &'static str, act| Row::Item(Item { icon, text, keys, on: true, red: false, act });
        let mut rows = vec![i('\u{E838}', tr!("Abrir"), "Enter", Act::Open(c)), i('\u{EB05}', tr!("Ver o que ocupa"), "", Act::Disk(c))];
        if v.home {
            rows.push(i('\u{EA99}', tr!("Liberar espaço"), "", Act::Clean));
        }
        rows.push(Row::Line);
        rows.push(i('\u{E8AC}', tr!("Mudar o nome"), "F2", Act::Name(c)));
        if !v.home {
            rows.push(i('\u{E8D2}', tr!("Mudar a letra…"), "", Act::Letters(c)));
        }
        if k.loose && !v.home {
            rows.push(Row::Line);
            rows.push(i('\u{EA35}', tr!("Formatar…"), "", Act::Format(c)));
        }
        d.menu((d.size.0 - PAD - 290.0, BAR + y + 58.0 - d.unrolled()), &rows)
    }
}

impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothDrives", name: "Unidades", folder: "Smooth Drives", icon: '\u{EDA2}', size: (780.0, 680.0), min: (560.0, 420.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, rx) = channel();
        let args: Vec<String> = std::env::args().skip(1).collect();
        let todo = args.iter().position(|a| a == DO).map(|i| args[i + 1..].to_vec()).filter(|v| v.len() > 1);
        let a = App { disks: vec![], ready: false, work: None, ends: vec![], name: None, at: None, boss: boss::elevated() || cfg!(debug_assertions), tx, rx, bits: dev::bits(), todo };
        a.load(d);
        d.timer(WATCH, 1500);
        Ok(a)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        if self.ready && self.disks.is_empty() {
            p.text(tr!("O Windows não mostrou nenhum disco"), rect(0.0, BAR, ui.size.0, ui.size.1 - BAR), style(14.0, 500, ui.pal.dim, Align::Center));
        }
        let r = rect(ui.size.0 - 186.0, 10.0, 34.0, 34.0);
        ui.icon(p, r, '\u{E72C}', false, tr!("Atualizar (F5)"), Act::Again);
    }
    fn body(&mut self, (w, h): (f32, f32)) -> Option<(Rect, f32)> {
        Some((rect(PAD, BAR, w - 2.0 * PAD, h - BAR - PAD), self.disks.iter().map(tall).sum::<f32>()))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (w, pal) = (ui.size.0 - 6.0, ui.pal);
        let mut y = 0.0;
        for d in &self.disks {
            let c = rect(0.0, y, w, tall(d) - GAP);
            y += tall(d);
            if !p.sees(c) {
                continue;
            }
            ui.card(p, c);
            let ill = d.health.is_some_and(|h| h.alarm || h.worn >= 90 || h.spare < 10);
            p.icon(if d.loose { '\u{E88E}' } else { '\u{EDA2}' }, rect(c.x + 16.0, c.y + 13.0, 40.0, 40.0), 22.0, pal.accent);
            let mut x = c.right() - 16.0;
            if d.loose {
                ui.icon(p, rect(x - 34.0, c.y + 16.0, 34.0, 34.0), '\u{F847}', false, tr!("Ejetar"), Act::Eject(d.n));
                x -= 44.0;
            }
            if let Some(h) = d.health {
                // A saúde numa etiqueta: o que resta da vida prevista pelo fabricante.
                let (s, col) = if ill { (tr!("Faça uma cópia dos arquivos").to_string(), pal.bad) } else { (tr!("Saúde {}%", 100 - h.worn.min(100)), pal.good) };
                let tw = p.measure(&s, 12.0, 600) + 24.0;
                let r = rect(x - tw, c.y + 20.0, tw, 26.0);
                p.fill(r, 13.0, col.alpha(0.16));
                p.text(&s, r, style(12.0, 600, col, Align::Center));
                x -= tw + 10.0;
            }
            let model = if d.model.is_empty() { tr!("Disco {}", d.n) } else { d.model.clone() };
            p.text(&model, rect(c.x + 66.0, c.y + 13.0, x - c.x - 66.0, 21.0), style(14.5, 650, pal.text, Align::Left));
            p.text(&facts(d), rect(c.x + 66.0, c.y + 34.0, x - c.x - 66.0, 18.0), style(12.0, 450, pal.dim, Align::Left));
            for (i, v) in d.vols.iter().enumerate() {
                let r = rect(c.x + 8.0, c.y + HEAD + i as f32 * ROW, c.w - 16.0, ROW - 6.0);
                p.fill(r, 12.0, pal.well);
                if self.at == Some(v.letter) {
                    p.stroke(r, 12.0, 1.5, pal.accent);
                }
                ui.round(r, 12.0, Act::Row(v.letter));
                let b = rect(r.x + 12.0, r.cy() - 20.0, 40.0, 40.0);
                p.fill(b, 11.0, pal.accent.alpha(0.16));
                p.text(&v.letter.to_string(), b, style(17.0, 700, pal.accent, Align::Center));
                let work = self.work.as_ref().filter(|w| w.letter == v.letter);
                let buttons = if work.is_some() { 96.0 } else if tunes(v) { 2.0 * 92.0 + 6.0 + 40.0 } else { 132.0 };
                let t = rect(r.x + 64.0, r.y, r.w - 64.0 - buttons - 26.0, r.h);
                if let Some((_, f)) = self.name.as_ref().filter(|n| n.0 == v.letter) {
                    ui.field(p, rect(t.x - 8.0, t.y + 5.0, t.w + 8.0, 32.0), '\u{E8AC}', tr!("Nome da unidade"), f, true, Act::Field);
                } else {
                    p.text(&title(v), rect(t.x, t.y + 10.0, t.w, 21.0), style(13.5, 600, pal.text, Align::Left));
                }
                let bar = rect(t.x, t.y + 39.0, t.w, 6.0);
                p.fill(bar, 3.0, pal.track);
                let part = match work.map(|w| w.at.load(Relaxed)) {
                    Some(job::UNKNOWN) => 0.0,
                    Some(n) => n as f32 / 100.0,
                    None => 1.0 - v.free as f32 / v.all.max(1) as f32,
                };
                let full = work.is_none() && v.free < v.all / 10;
                if part * bar.w >= 1.0 {
                    p.fill(rect(bar.x, bar.y, (bar.w * part).max(6.0), bar.h), 3.0, if work.is_some() { pal.good } else if full { pal.bad } else { pal.accent });
                }
                let (s, kind) = self.state(v);
                p.text(&s, rect(t.x, t.y + 50.0, t.w, 18.0), style(12.0, 450, [pal.dim, pal.good, pal.warn][kind as usize], Align::Left));
                let mut x = r.right() - 12.0;
                if work.is_some() {
                    ui.button(p, rect(x - 84.0, r.cy() - 16.0, 84.0, 32.0), tr!("Parar"), Tone::Plain, Act::Stop);
                    continue;
                }
                ui.icon(p, rect(x - 34.0, r.cy() - 17.0, 34.0, 34.0), '\u{E712}', false, tr!("Mais"), Act::More(v.letter));
                x -= 40.0;
                let bad = !v.home && self.ends.iter().any(|e| e.0 == v.letter && e.2 == End::Bad);
                for (s, t) in [(if bad { tr!("Consertar") } else { tr!("Verificar") }, if bad { Task::Mend } else { Task::Check }), (tr!("Otimizar"), Task::Tune)] {
                    if t == Task::Tune && !tunes(v) {
                        continue;
                    }
                    let b = rect(x - 92.0, r.cy() - 16.0, 92.0, 32.0);
                    x -= 98.0;
                    if self.work.is_some() {
                        p.fill(b, 10.0, pal.track);
                        p.text(s, b, style(13.0, 600, pal.faint, Align::Center));
                    } else {
                        ui.button(p, b, s, if t == Task::Mend { Tone::Accent } else { Tone::Plain }, Act::Do(t, v.letter));
                    }
                }
            }
        }
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        if self.name.is_some() && !matches!(a, Act::Named | Act::NoName | Act::Field) {
            self.act(d, Act::Named)?;
        }
        match a {
            Act::Row(c) => self.at = Some(c),
            Act::Do(t, c) => self.begin(d, t, c),
            Act::Stop => {
                if let Some(w) = &self.work {
                    w.stop.store(true, Relaxed);
                }
            }
            Act::More(c) => {
                self.at = Some(c);
                self.more(d, c)?;
            }
            Act::Open(c) => ops::open_in("Files", Path::new(&root(c))),
            Act::Disk(c) => ops::open_in("Disk", Path::new(&root(c))),
            Act::Clean => ops::open_in("Clean", Path::new("")),
            Act::Name(c) => {
                if let Some((_, v)) = self.vol(c) {
                    let mut f = Field::new(&v.name);
                    f.mark_all();
                    self.name = Some((c, f));
                    self.at = Some(c);
                }
            }
            Act::Named => {
                if let Some((c, f)) = self.name.take() {
                    self.rename(d, c, &f.string())?;
                }
            }
            Act::NoName => self.name = None,
            Act::Field => {}
            Act::Letters(c) => {
                let y = self.top(c).unwrap_or(0.0);
                let rows: Vec<_> = dev::free_letters().into_iter().take(14).map(|to| Row::Item(Item { icon: '\u{EDA2}', text: LETTERS[(to as u8 - b'A') as usize], keys: "", on: true, red: false, act: Act::Letter(c, to) })).collect();
                d.menu((d.size.0 - PAD - 290.0, BAR + y + 58.0 - d.unrolled()), &rows)?;
            }
            Act::Letter(c, to) => d.ask(tr!("Trocar {}: por {}:?", c, to), tr!("Atalhos e programas que procuram algo em {}: deixam de achar, até você apontar para {}:.", c, to), vec![Reply { text: tr!("Trocar"), tone: Tone::Accent, act: Some(Act::Relet(c, to)) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }])?,
            Act::Relet(c, to) => self.relet(d, c, to),
            Act::Eject(n) => {
                if self.work.as_ref().is_some_and(|w| self.vol(w.letter).is_some_and(|v| v.0.n == n)) {
                    d.say(tr!("Espere a tarefa desta unidade terminar"));
                } else {
                    let (tx, bell) = (self.tx.clone(), d.bell());
                    std::thread::spawn(move || {
                        let _ = tx.send(Got::Out(dev::eject(n)));
                        bell();
                    });
                }
            }
            Act::Format(c) => {
                if !cfg!(debug_assertions) {
                    // A janela de formatar é a do Windows, com os avisos dela.
                    d.modal(move |h| unsafe { windows::Win32::UI::Shell::SHFormatDrive(h, c as u32 - 'A' as u32, windows::Win32::UI::Shell::SHFMT_ID_DEFAULT, windows::Win32::UI::Shell::SHFMT_OPT(0)) }, |p: &mut Self, d, _| {
                        p.load(d);
                        Ok(())
                    });
                }
            }
            Act::Again => {
                self.ends.clear();
                self.load(d);
            }
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Timer(WATCH) => {
                // Um pen drive entrou ou saiu.
                let now = dev::bits();
                if now != self.bits {
                    self.bits = now;
                    self.load(d);
                }
            }
            Ev::Wake => {
                while let Ok(g) = self.rx.try_recv() {
                    match g {
                        Got::List(v) => {
                            (self.disks, self.ready) = (v, true);
                            self.asked(d)?;
                        }
                        Got::End(t, c, e) => {
                            self.work = None;
                            self.ends.push((c, t, e));
                            if t == Task::Tune && e == End::Good {
                                self.load(d);
                            }
                        }
                        Got::Out(Ok(())) => {
                            d.say(tr!("Pode tirar com segurança"));
                            self.load(d);
                        }
                        Got::Out(Err(who)) if who.is_empty() => d.say(tr!("Ainda em uso. Feche o que está aberto nesta unidade e tente de novo")),
                        Got::Out(Err(who)) => d.say(tr!("Ainda em uso por {}", who)),
                    }
                }
                d.paint();
            }
            Ev::Char(c) => {
                if let Some((_, f)) = &mut self.name {
                    if !c.is_control() {
                        f.insert(&c.to_string());
                        d.paint();
                    }
                }
            }
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                if let Some((_, f)) = &mut self.name {
                    match k {
                        VK_RETURN => return self.act(d, Act::Named),
                        VK_ESCAPE => return self.act(d, Act::NoName),
                        k => {
                            if f.key(k, win::held(VK_CONTROL), win::held(VK_SHIFT)) != Did::Nothing {
                                d.paint();
                            }
                        }
                    }
                    return Ok(());
                }
                let v = self.letters();
                let at = self.at.and_then(|c| v.iter().position(|x| *x == c));
                match (k, self.at) {
                    (VK_ESCAPE, _) if self.work.is_some() => return self.act(d, Act::Stop),
                    (VK_ESCAPE, _) => d.quit(),
                    (VK_F5, _) => return self.act(d, Act::Again),
                    (VK_DOWN | VK_UP, _) if !v.is_empty() => {
                        let i = match at {
                            None => 0,
                            Some(i) if k == VK_DOWN => (i + 1).min(v.len() - 1),
                            Some(i) => i.saturating_sub(1),
                        };
                        self.at = Some(v[i]);
                        let (y, long) = (self.top(v[i]).unwrap_or(0.0), d.size.1 - BAR - PAD);
                        if y - HEAD < d.unrolled() {
                            d.scroll_to(y - HEAD, d.theme.motion.sink())?;
                        } else if y + ROW > d.unrolled() + long {
                            d.scroll_to(y + ROW - long, d.theme.motion.sink())?;
                        }
                        d.paint();
                    }
                    (VK_RETURN, Some(c)) => return self.act(d, Act::Open(c)),
                    (VK_F2, Some(c)) => return self.act(d, Act::Name(c)),
                    (VK_O, Some(c)) => return self.act(d, Act::Do(Task::Tune, c)),
                    (VK_V, Some(c)) => return self.act(d, Act::Do(Task::Check, c)),
                    (VK_APPS, Some(c)) => return self.act(d, Act::More(c)),
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn closing(&mut self, _: &mut Desk<Self>) -> bool {
        if let Some(w) = &self.work {
            w.stop.store(true, Relaxed);
        }
        true
    }
}
fn main() {
    shell::run::<App>();
}
