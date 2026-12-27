//! Segurança: como estão as proteções do Windows, o que o antivírus achou, e procurar vírus.
//! O antivírus continua sendo o do Windows (ou o que a pessoa instalou): isto é a janela dele.
//! Nada aqui desliga proteção nenhuma.
#![windows_subsystem = "windows"]
mod hunt;
mod read;

use hunt::{End, Job};
use read::{Care, Fate, Threat};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{boss, files, ops, pick, style, tr};
use smooth_compose::{Align, Painter};
use smooth_shapes::{rect, Rect};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Quick,
    Full,
    FullNow,
    Folder,
    List,
    Stop,
    Leave,
    Again,
    WallOn,
    /// Abre onde se muda a proteção desta linha.
    Fix(usize),
    Row(usize),
    CopyName(usize),
    CopyPlace(usize),
    Learn(usize),
    History,
    Windows,
}
enum Got {
    Care(Box<Care>),
    End(Job, End),
    Wall(Result<()>),
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Mood {
    Good,
    /// Podia ser melhor, mas não é um risco agora.
    Soft,
    Warn,
    Bad,
}
/// Onde se muda.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Where {
    Nowhere,
    /// Uma tela do Windows: só ele pode mexer nisto.
    Windows(&'static str),
    Wall,
    WallOn,
    List,
}
struct Line {
    icon: char,
    name: &'static str,
    sub: String,
    mood: Mood,
    to: Where,
}
struct Work {
    job: Job,
    since: Instant,
    stop: Arc<AtomicBool>,
}
struct App {
    care: Option<Care>,
    lines: Vec<Line>,
    work: Option<Work>,
    /// O que a última procura deu.
    said: Option<(String, Mood)>,
    /// O que já tinha sido achado quando a procura começou.
    seen: Vec<String>,
    /// A procura terminou e falta ler de novo o que foi achado.
    due: Option<(Job, End)>,
    leave: bool,
    tx: Sender<Got>,
    rx: Receiver<Got>,
}
const TICK: usize = MINE;
const ROW: f32 = 62.0;
const HEAD: f32 = 34.0;
const GAP: f32 = 14.0;
const TOP: f32 = 92.0;
const HUNT: f32 = 150.0;

/// As proteções, da que mais importa para a que menos.
fn lines(c: &Care) -> Vec<Line> {
    let mut v = vec![];
    let mut add = |icon, name, sub: &str, mood, to| v.push(Line { icon, name, sub: sub.into(), mood, to });
    let other = c.others.iter().find(|o| o.1);
    let page = "windowsdefender://threatsettings";
    if let Some(a) = c.av.as_ref().filter(|a| a.on) {
        if a.live {
            add('\u{EA18}', tr!("Proteção em tempo real"), tr!("Olha cada arquivo na hora em que ele é aberto"), Mood::Good, Where::Nowhere);
        } else {
            add('\u{EA18}', tr!("Proteção em tempo real"), tr!("Desligada: um vírus só é visto quando você verifica"), Mood::Bad, Where::Windows(page));
        }
        if a.age > 7 {
            add('\u{E895}', tr!("Lista de vírus"), &tr!("Não é atualizada há {} dias", a.age), Mood::Warn, Where::List);
        }
        if a.firm {
            add('\u{E72E}', tr!("Proteção contra adulteração"), tr!("Nenhum programa consegue desligar o antivírus"), Mood::Good, Where::Nowhere);
        } else {
            add('\u{E72E}', tr!("Proteção contra adulteração"), tr!("Desligada: um programa pode desligar o antivírus sem você ver"), Mood::Warn, Where::Windows(page));
        }
    } else if let Some((n, _)) = other {
        add('\u{EA18}', tr!("Antivírus"), &tr!("Quem cuida é o {}", n), Mood::Good, Where::Nowhere);
    } else {
        add('\u{EA18}', tr!("Antivírus"), if c.av.is_some() { tr!("Nenhum está ligado") } else { tr!("O Windows não respondeu") }, Mood::Bad, Where::Windows("windowsdefender:"));
    }
    match c.wall {
        Some([_, true, true]) => add('\u{E774}', tr!("Firewall"), tr!("Ligado em casa e em redes públicas"), Mood::Good, Where::Wall),
        Some([_, home, open]) => add('\u{E774}', tr!("Firewall"), if home || open { if home { tr!("Desligado em redes públicas") } else { tr!("Desligado em redes de casa") } } else { tr!("Desligado") }, Mood::Warn, Where::WallOn),
        None => {}
    }
    match c.ask {
        Some(true) => add('\u{E7EF}', tr!("Pedido de permissão"), tr!("O Windows pergunta antes de um programa mexer no sistema"), Mood::Good, Where::Nowhere),
        Some(false) => add('\u{E7EF}', tr!("Pedido de permissão"), tr!("Desligado: qualquer programa mexe no sistema sem perguntar"), Mood::Warn, Where::Windows("UserAccountControlSettings.exe")),
        None => {}
    }
    match c.core {
        Some(true) => add('\u{E950}', tr!("Integridade da memória"), tr!("Só entra no núcleo do Windows o que tem assinatura"), Mood::Good, Where::Nowhere),
        Some(false) => add('\u{E950}', tr!("Integridade da memória"), tr!("Desligada. Protege o núcleo do Windows, e pode custar um pouco em jogos"), Mood::Soft, Where::Windows("windowsdefender://coreisolation")),
        None => {}
    }
    match c.boot {
        Some(true) => add('\u{E7E8}', tr!("Inicialização segura"), tr!("Nada estranho abre antes do Windows"), Mood::Good, Where::Nowhere),
        _ => add('\u{E7E8}', tr!("Inicialização segura"), tr!("Desligada. Muda na tela da placa-mãe, ao ligar o computador"), Mood::Soft, Where::Nowhere),
    }
    match c.chip {
        Some(2) => add('\u{E964}', tr!("Chip de segurança"), "TPM 2.0", Mood::Good, Where::Nowhere),
        Some(1) => add('\u{E964}', tr!("Chip de segurança"), tr!("TPM antigo, anterior ao 2.0"), Mood::Soft, Where::Nowhere),
        Some(_) => add('\u{E964}', tr!("Chip de segurança"), tr!("Não encontrado, ou desligado na placa-mãe"), Mood::Soft, Where::Nowhere),
        None => {}
    }
    match c.disk {
        Some(true) => add('\u{EDA2}', tr!("Disco cifrado"), tr!("Fora deste computador, ninguém lê os seus arquivos"), Mood::Good, Where::Nowhere),
        Some(false) => add('\u{EDA2}', tr!("Disco cifrado"), tr!("Não. Quem levar o disco consegue ler os arquivos"), Mood::Soft, Where::Windows("ms-settings:deviceencryption")),
        None => {}
    }
    v
}
/// A frase de cima: o pior que há.
fn verdict(c: &Care, l: &[Line]) -> (Mood, String, String) {
    let loose = c.threats.iter().filter(|t| t.fate == Fate::Loose).count();
    if loose > 0 {
        return (Mood::Bad, tr!("Há uma ameaça para resolver").into(), tr!("Veja abaixo, em O que já foi encontrado").into());
    }
    for (m, s) in [(Mood::Bad, tr!("Este computador está desprotegido")), (Mood::Warn, tr!("Quase tudo certo"))] {
        let v: Vec<&str> = l.iter().filter(|x| x.mood == m).map(|x| x.name).collect();
        if !v.is_empty() {
            return (m, s.into(), tr!("Precisa de atenção: {}", v.join(", ")));
        }
    }
    (Mood::Good, tr!("Este computador está protegido").into(), tr!("O antivírus, o firewall e os avisos estão ligados").into())
}
fn fate(f: Fate) -> &'static str {
    match f {
        Fate::Held => tr!("isolada"),
        Fate::Gone => tr!("removida"),
        Fate::Cleaned => tr!("limpa"),
        Fate::Blocked => tr!("bloqueada"),
        Fate::Allowed => tr!("permitida por você"),
        Fate::Loose => tr!("ainda não resolvida"),
    }
}
fn took(s: u64) -> String {
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

impl App {
    fn load(&self, d: &Desk<Self>) {
        let (tx, bell) = (self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            let _ = tx.send(Got::Care(Box::new(read::all())));
            bell();
        });
    }
    fn threats(&self) -> &[Threat] {
        self.care.as_ref().map_or(&[], |c| &c.threats)
    }
    /// Se o antivírus que procura é o do Windows.
    fn ours(&self) -> bool {
        self.care.as_ref().and_then(|c| c.av.as_ref()).is_some_and(|a| a.on)
    }
    fn begin(&mut self, d: &mut Desk<Self>, job: Job) {
        if self.work.is_some() {
            d.say(tr!("Espere a que está em andamento, ou pare"));
            return;
        }
        if self.care.is_some() && !self.ours() {
            d.say(tr!("Quem procura vírus aqui é outro antivírus"));
            return;
        }
        self.said = None;
        self.seen = self.threats().iter().map(|t| t.id.clone()).collect();
        let w = Work { job: job.clone(), since: Instant::now(), stop: Default::default() };
        let (stop, tx, bell) = (w.stop.clone(), self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            let e = hunt::run(&job, stop);
            let _ = tx.send(Got::End(job, e));
            bell();
        });
        self.work = Some(w);
        d.timer(TICK, 500);
        d.paint();
    }
    /// O resultado, já com a lista do que foi achado lida de novo.
    fn result(&self, job: &Job, e: End) -> (String, Mood) {
        let new = self.threats().iter().filter(|t| !self.seen.contains(&t.id)).count();
        match (job, e) {
            (Job::List, End::Good) => (tr!("A lista de vírus está em dia").into(), Mood::Good),
            (Job::List, End::Stopped) | (_, End::Stopped) => (tr!("Parado no meio").into(), Mood::Soft),
            (Job::List, _) => (tr!("A lista não foi atualizada. Confira a internet").into(), Mood::Warn),
            (_, End::Good) if new == 0 => (tr!("Nenhuma ameaça encontrada").into(), Mood::Good),
            (_, End::Good) => (tr!("Ameaças encontradas e resolvidas: {}", new), Mood::Warn),
            (_, End::Left) if new > 0 => (tr!("Ameaças encontradas: {}. Veja abaixo", new), Mood::Bad),
            (_, End::Left | End::Failed) => (tr!("O Windows não conseguiu verificar tudo").into(), Mood::Warn),
        }
    }
    fn tall(&self) -> f32 {
        let list = |n: usize| HEAD + n as f32 * ROW + GAP;
        if self.care.is_none() {
            return TOP + GAP;
        }
        TOP + GAP + HUNT + GAP + list(self.lines.len()) + list(self.threats().len().max(1))
    }
    fn folder(d: &mut Desk<Self>) {
        d.modal(pick::dir, |me: &mut Self, d, p| {
            if let Some(p) = p {
                me.begin(d, Job::One(p));
            }
            Ok(())
        });
    }
    /// Um arquivo ou uma pasta que chegou de fora.
    fn take(&mut self, d: &mut Desk<Self>, v: Vec<PathBuf>) {
        if let Some(p) = v.into_iter().find(|p| p.is_absolute() && ops::exists(p)) {
            self.begin(d, Job::One(p));
        }
    }
    fn go(&self, d: &mut Desk<Self>, uri: &str) {
        if cfg!(debug_assertions) {
            d.say(uri);
        } else {
            ops::open_in("", Path::new(uri));
        }
    }
}

impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothGuard", name: "Segurança", folder: "Smooth Guard", icon: '\u{EA18}', size: (660.0, 760.0), min: (540.0, 440.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, rx) = channel();
        let mut a = App { care: None, lines: vec![], work: None, said: None, seen: vec![], due: None, leave: false, tx, rx };
        win::accept(d.hwnd);
        a.load(d);
        let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        if args.iter().any(|p| p.as_os_str() == "--rapida") {
            a.begin(d, Job::Quick);
        } else {
            a.take(d, args);
        }
        Ok(a)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        ui.icon(p, rect(ui.size.0 - 186.0, 10.0, 34.0, 34.0), '\u{E72C}', false, tr!("Atualizar (F5)"), Act::Again);
        ui.icon(p, rect(ui.size.0 - 224.0, 10.0, 34.0, 34.0), '\u{E8A7}', false, tr!("Abrir a tela do Windows"), Act::Windows);
    }
    fn body(&mut self, (w, h): (f32, f32)) -> Option<(Rect, f32)> {
        Some((rect(PAD, BAR, w - 2.0 * PAD, h - BAR - PAD), self.tall()))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (w, pal) = (ui.size.0 - 6.0, ui.pal);
        let ink = |m: Mood| match m {
            Mood::Good => pal.good,
            Mood::Soft => pal.dim,
            Mood::Warn => pal.warn,
            Mood::Bad => pal.bad,
        };
        // A frase de cima.
        let c = rect(0.0, 0.0, w, TOP);
        ui.card(p, c);
        let (mood, title, sub) = match &self.care {
            Some(k) => verdict(k, &self.lines),
            None => (Mood::Soft, tr!("Perguntando ao Windows…").into(), String::new()),
        };
        let b = rect(c.x + 18.0, c.cy() - 28.0, 56.0, 56.0);
        p.fill(b, 18.0, ink(mood).alpha(0.16));
        p.icon(if mood == Mood::Bad || mood == Mood::Warn { '\u{E7BA}' } else { '\u{EA18}' }, b, 26.0, ink(mood));
        let t = rect(c.x + 92.0, c.y, w - 110.0, c.h);
        if sub.is_empty() {
            p.text(&title, t, style(18.0, 650, pal.text, Align::Left));
        } else {
            p.text(&title, rect(t.x, c.y + 20.0, t.w, 28.0), style(18.0, 650, pal.text, Align::Left));
            p.text(&sub, rect(t.x, c.y + 49.0, t.w, 20.0), style(12.5, 450, pal.dim, Align::Left));
        }
        let Some(care) = &self.care else { return };
        // Procurar vírus.
        let c = rect(0.0, c.bottom() + GAP, w, HUNT);
        ui.card(p, c);
        p.text(tr!("Procurar vírus"), rect(c.x + 18.0, c.y + 14.0, 260.0, 22.0), style(14.5, 650, pal.text, Align::Left));
        let y = c.y + 100.0;
        if let Some(k) = &self.work {
            let what = match &k.job {
                Job::Quick => tr!("Verificação rápida").to_string(),
                Job::Full => tr!("Verificação completa").into(),
                Job::One(f) => tr!("Verificando {}", f.file_name().map_or(f.to_string_lossy(), |n| n.to_string_lossy())),
                Job::List => tr!("Baixando a lista de vírus").into(),
            };
            let s = k.since.elapsed();
            p.text(&what, rect(c.x + 18.0, c.y + 42.0, w - 130.0, 20.0), style(13.0, 500, pal.text, Align::Left));
            p.text(&took(s.as_secs()), rect(c.right() - 118.0, c.y + 42.0, 100.0, 20.0), style(13.0, 600, pal.dim, Align::Right));
            // O Windows não diz quanto falta: a barra só mostra que está andando.
            let bar = rect(c.x + 18.0, c.y + 74.0, w - 36.0, 6.0);
            p.fill(bar, 3.0, pal.track);
            let at = (s.as_secs_f32() * 0.45).fract() * 1.3 - 0.3;
            let (a, z) = (at.max(0.0), (at + 0.3).min(1.0));
            if z > a {
                p.fill(rect(bar.x + bar.w * a, bar.y, bar.w * (z - a), bar.h), 3.0, pal.accent);
            }
            ui.button(p, rect(c.x + 18.0, y, 92.0, 34.0), tr!("Parar"), Tone::Plain, Act::Stop);
            if k.job == Job::Full {
                p.text(tr!("Leva horas. Dá para usar o computador enquanto isso"), rect(c.x + 124.0, y, w - 142.0, 34.0), style(12.0, 450, pal.dim, Align::Left));
            }
        } else if let Some(a) = care.av.as_ref().filter(|a| a.on) {
            let last = |t: u64| if t == 0 { tr!("nunca").to_string() } else { files::when(t) };
            p.text(&tr!("Última rápida: {}   ·   Última completa: {}", last(a.quick), last(a.full)), rect(c.x + 18.0, c.y + 40.0, w - 36.0, 20.0), style(12.5, 450, pal.dim, Align::Left));
            match &self.said {
                Some((s, m)) => p.text(s, rect(c.x + 18.0, c.y + 62.0, w - 36.0, 20.0), style(12.5, 600, ink(*m), Align::Left)),
                None => p.text(&tr!("Lista de vírus: {}", last(a.list)), rect(c.x + 18.0, c.y + 62.0, w - 36.0, 20.0), style(12.5, 450, pal.dim, Align::Left)),
            }
            let mut x = c.x + 18.0;
            for (s, tone, act) in [(tr!("Verificar agora"), Tone::Accent, Act::Quick), (tr!("Completa"), Tone::Plain, Act::Full), (tr!("Uma pasta…"), Tone::Plain, Act::Folder), (tr!("Atualizar a lista"), Tone::Plain, Act::List)] {
                let bw = p.measure(s, 13.0, 600) + 32.0;
                ui.button(p, rect(x, y, bw, 34.0), s, tone, act);
                x += bw + 8.0;
            }
        } else {
            p.text(tr!("Aqui quem procura é o outro antivírus: abra o programa dele"), rect(c.x + 18.0, c.y + 44.0, w - 36.0, 20.0), style(12.5, 450, pal.dim, Align::Left));
        }
        // As proteções.
        let mut y = c.bottom() + GAP;
        let head = |p: &Painter, s: &str, y: f32| p.text(s, rect(4.0, y, w, HEAD - 8.0), style(12.5, 650, pal.dim, Align::Left));
        head(p, tr!("Proteções"), y);
        let c = rect(0.0, y + HEAD - 6.0, w, self.lines.len() as f32 * ROW);
        ui.card(p, c);
        for (i, l) in self.lines.iter().enumerate() {
            let r = rect(0.0, c.y + i as f32 * ROW, w, ROW);
            if !p.sees(r) {
                continue;
            }
            if i > 0 {
                p.fill(rect(r.x + 58.0, r.y, r.w - 74.0, 1.0), 0.0, pal.line);
            }
            p.icon(l.icon, rect(r.x + 14.0, r.cy() - 16.0, 32.0, 32.0), 17.0, pal.dim);
            let go = l.to != Where::Nowhere;
            let tw = r.w - 58.0 - 50.0 - if go { 106.0 } else { 0.0 };
            p.text(l.name, rect(r.x + 58.0, r.y + 12.0, tw, 20.0), style(13.5, 600, pal.text, Align::Left));
            p.text(&l.sub, rect(r.x + 58.0, r.y + 32.0, tw, 18.0), style(12.0, 450, pal.dim, Align::Left));
            p.icon(match l.mood {
                Mood::Good => '\u{E73E}',
                Mood::Soft => '\u{E946}',
                _ => '\u{E7BA}',
            }, rect(r.right() - 44.0, r.cy() - 14.0, 28.0, 28.0), 15.0, ink(l.mood));
            if go {
                let (s, tone) = match l.to {
                    Where::List => (tr!("Atualizar"), Tone::Accent),
                    Where::Wall => (tr!("Regras"), Tone::Plain),
                    _ if l.mood == Mood::Soft => (tr!("Ver"), Tone::Plain),
                    _ => (tr!("Ligar"), Tone::Accent),
                };
                ui.button(p, rect(r.right() - 148.0, r.cy() - 16.0, 96.0, 32.0), s, tone, Act::Fix(i));
            }
        }
        // O que já apareceu.
        y = c.bottom() + GAP;
        head(p, tr!("O que já foi encontrado"), y);
        let c = rect(0.0, y + HEAD - 6.0, w, care.threats.len().max(1) as f32 * ROW);
        ui.card(p, c);
        if care.threats.is_empty() {
            p.text(tr!("Nada até hoje"), c, style(13.0, 450, pal.dim, Align::Center));
        }
        for (i, t) in care.threats.iter().enumerate() {
            let r = rect(0.0, c.y + i as f32 * ROW, w, ROW);
            if !p.sees(r) {
                continue;
            }
            if i > 0 {
                p.fill(rect(r.x + 58.0, r.y, r.w - 74.0, 1.0), 0.0, pal.line);
            }
            ui.round(r.inset(4.0, 4.0), 12.0, Act::Row(i));
            let m = match t.fate {
                Fate::Loose => Mood::Bad,
                Fate::Allowed => Mood::Warn,
                _ => Mood::Soft,
            };
            p.icon('\u{EBE8}', rect(r.x + 14.0, r.cy() - 16.0, 32.0, 32.0), 17.0, ink(m));
            let name = if t.name.is_empty() { tr!("Sem nome") } else { &t.name };
            let when = files::when(t.when);
            let ww = p.measure(&when, 12.0, 450) + 8.0;
            p.text(name, rect(r.x + 58.0, r.y + 12.0, r.w - 58.0 - 26.0 - ww, 20.0), style(13.5, 600, pal.text, Align::Left));
            p.text(&when, rect(r.right() - 18.0 - ww, r.y + 12.0, ww, 20.0), style(12.0, 450, pal.dim, Align::Right));
            let file = t.files.first().map(|f| f.rsplit(['\\', '/']).next().unwrap_or(f)).unwrap_or("");
            let mut s = format!("{}, {}", read::kind(&t.name), fate(t.fate));
            if !file.is_empty() {
                s += &format!("   ·   {file}");
            }
            p.text(&s, rect(r.x + 58.0, r.y + 32.0, r.w - 76.0, 18.0), style(12.0, 450, if m == Mood::Soft { pal.dim } else { ink(m) }, Align::Left));
        }
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Quick => self.begin(d, Job::Quick),
            Act::Full => return d.ask(tr!("Verificar o computador todo?"), tr!("Costuma levar horas e deixa o disco ocupado. Deixe esta janela aberta: fechar para a verificação."), vec![Reply { text: tr!("Verificar tudo"), tone: Tone::Accent, act: Some(Act::FullNow) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]),
            Act::FullNow => self.begin(d, Job::Full),
            Act::Folder => Self::folder(d),
            Act::List => self.begin(d, Job::List),
            Act::Stop => {
                if let Some(w) = &self.work {
                    w.stop.store(true, Relaxed);
                }
            }
            Act::Leave => {
                self.leave = true;
                match &self.work {
                    // Fecha quando o verificador tiver parado.
                    Some(w) => w.stop.store(true, Relaxed),
                    None => d.quit(),
                }
            }
            Act::Again => {
                self.said = None;
                self.load(d);
            }
            Act::WallOn => {
                let (tx, bell) = (self.tx.clone(), d.bell());
                std::thread::spawn(move || {
                    let r = if cfg!(debug_assertions) { Ok(()) } else { boss::raise(&["firewall".into()]) };
                    let _ = tx.send(Got::Wall(r));
                    bell();
                });
            }
            Act::Fix(i) => match self.lines.get(i).map(|l| l.to) {
                Some(Where::Windows(u)) => self.go(d, u),
                Some(Where::Wall) => match ops::sibling("Manage").filter(|_| !cfg!(debug_assertions)) {
                    Some(x) => drop(std::process::Command::new(x).arg("--firewall").spawn()),
                    None => self.go(d, "windowsdefender://network"),
                },
                Some(Where::WallOn) => return d.ask(tr!("Ligar o firewall?"), tr!("Ele barra conexões que chegam sem você pedir. Um jogo ou servidor deste computador que recebe conexões pode precisar da sua liberação depois."), vec![Reply { text: tr!("Ligar"), tone: Tone::Accent, act: Some(Act::WallOn) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]),
                Some(Where::List) => self.begin(d, Job::List),
                _ => {}
            },
            Act::Row(i) => {
                if let Some(t) = self.threats().get(i) {
                    let r = |icon, text, on, act| Row::Item(Item { icon, text, keys: "", on, red: false, act });
                    let rows = [r('\u{E8C8}', tr!("Copiar o nome"), !t.name.is_empty(), Act::CopyName(i)), r('\u{E71B}', tr!("Copiar o caminho"), !t.files.is_empty(), Act::CopyPlace(i)), Row::Line, r('\u{E774}', tr!("Ler sobre ela no site da Microsoft"), !t.name.is_empty(), Act::Learn(i)), r('\u{E81C}', tr!("Restaurar ou apagar, no Windows"), true, Act::History)];
                    return d.menu(d.mouse.unwrap_or_default(), &rows);
                }
            }
            Act::CopyName(i) | Act::CopyPlace(i) => {
                if let Some(t) = self.threats().get(i) {
                    let s = if a == Act::CopyName(i) { t.name.clone() } else { t.files.join("\r\n") };
                    if ops::put_text(d.hwnd, &s).is_ok() {
                        d.say(tr!("Copiado"));
                    }
                }
            }
            Act::Learn(i) => {
                if let Some(t) = self.threats().get(i) {
                    ops::browse(&about(&t.name));
                }
            }
            Act::Windows => self.go(d, "windowsdefender:"),
            Act::History => self.go(d, "windowsdefender://threat"),
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Timer(TICK) => {
                if self.work.is_none() {
                    d.stop(TICK);
                }
                d.paint();
            }
            Ev::Wake => {
                while let Ok(g) = self.rx.try_recv() {
                    match g {
                        Got::Care(c) => {
                            self.lines = lines(&c);
                            // Uma procura pedida na linha de comando começa antes de a lista chegar.
                            if self.care.is_none() {
                                self.seen = c.threats.iter().map(|t| t.id.clone()).collect();
                            }
                            self.care = Some(*c);
                            if let Some((j, e)) = self.due.take() {
                                self.said = Some(self.result(&j, e));
                            }
                        }
                        Got::Wall(r) => {
                            match r {
                                Ok(()) => d.say(tr!("Firewall ligado")),
                                Err(e) if boss::refused(&e) => {}
                                Err(e) => d.say(tr!("O firewall não foi ligado: {}", e.message())),
                            }
                            self.load(d);
                        }
                        Got::End(j, e) => {
                            self.work = None;
                            if self.leave {
                                d.quit();
                                return Ok(());
                            }
                            self.due = Some((j, e));
                            self.load(d);
                        }
                    }
                }
                d.paint();
            }
            Ev::Drop => {
                let v = win::dropped();
                win::show(d.hwnd);
                self.take(d, v);
            }
            Ev::Key(k) => match VIRTUAL_KEY(k) {
                VK_ESCAPE if self.work.is_some() => return self.act(d, Act::Stop),
                VK_ESCAPE => d.quit(),
                VK_F5 => return self.act(d, Act::Again),
                VK_O if win::held(VK_CONTROL) => return self.act(d, Act::Folder),
                VK_RETURN if self.work.is_none() => return self.act(d, Act::Quick),
                _ => {}
            },
            _ => {}
        }
        Ok(())
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        let Some(w) = self.work.as_ref().filter(|_| !self.leave) else { return true };
        if win::leaving() {
            w.stop.store(true, Relaxed);
            return true;
        }
        let _ = d.ask(tr!("Parar a verificação?"), tr!("Fechar esta janela para o que está em andamento."), vec![Reply { text: tr!("Parar e fechar"), tone: Tone::Accent, act: Some(Act::Leave) }, Reply { text: tr!("Continuar"), tone: Tone::Plain, act: None }]);
        false
    }
}
/// A página da Microsoft sobre uma ameaça, a mesma que o Windows abre.
fn about(name: &str) -> String {
    let mut s = String::from("https://go.microsoft.com/fwlink/?linkid=37020&name=");
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { s.push(b as char) } else { s += &format!("%{b:02X}") }
    }
    s
}
fn main() {
    // A cópia com permissão: faz só isto e sai.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == boss::DO) {
        let r = if args[1..] == ["firewall"] && !cfg!(debug_assertions) { read::wall_on() } else { Err(windows::Win32::Foundation::E_INVALIDARG.into()) };
        std::process::exit(boss::code(r));
    }
    if win::hand_over(App::ABOUT.class, std::env::args_os().nth(1).filter(|a| a != "--rapida").map(PathBuf::from).as_deref()) {
        return;
    }
    shell::run::<App>();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn care() -> Care {
        Care { av: Some(read::Av { on: true, live: true, firm: true, ..Default::default() }), wall: Some([true; 3]), ask: Some(true), boot: Some(true), chip: Some(2), core: Some(true), disk: Some(false), ..Default::default() }
    }
    fn mood(c: &Care) -> Mood {
        verdict(c, &lines(c)).0
    }
    #[test]
    fn a_frase_de_cima_e_o_pior_que_ha() {
        let c = care();
        // O disco sem cifra é um aviso, não um risco de agora.
        assert_eq!(mood(&c), Mood::Good);
        assert_eq!(mood(&Care { wall: Some([true, true, false]), ..c.clone() }), Mood::Warn);
        let mut x = c.clone();
        x.av.as_mut().unwrap().firm = false;
        assert_eq!(mood(&x), Mood::Warn);
        x.av.as_mut().unwrap().live = false;
        assert_eq!(mood(&x), Mood::Bad);
        let t = |fate| Threat { id: "1".into(), name: "Virus:X".into(), when: 1, fate, files: vec![] };
        assert_eq!((mood(&Care { threats: vec![t(Fate::Held)], ..c.clone() }), mood(&Care { threats: vec![t(Fate::Loose)], ..c.clone() })), (Mood::Good, Mood::Bad));
        // Com outro antivírus ligado, o do Windows sai de cena.
        let mut y = Care { others: vec![("Outro".into(), true)], ..c };
        y.av.as_mut().unwrap().on = false;
        assert_eq!(mood(&y), Mood::Good);
        y.others[0].1 = false;
        assert_eq!(mood(&y), Mood::Bad);
        assert_eq!(mood(&Care::default()), Mood::Bad);
    }
    #[test]
    fn textos() {
        assert_eq!((took(9), took(75), took(3725)), ("0:09".into(), "1:15".into(), "1:02:05".into()));
        assert_eq!(about("Trojan:Win32/A b"), "https://go.microsoft.com/fwlink/?linkid=37020&name=Trojan%3AWin32%2FA%20b");
    }
}
