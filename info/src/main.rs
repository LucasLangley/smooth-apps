//! Propriedades de arquivos, pastas e discos, e a escolha do programa que abre um arquivo.
#![windows_subsystem = "windows"]
mod apps;
mod check;
mod facts;
mod read;

use smooth_base::field::{Did, Field};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR};
use smooth_base::win::{self, Ev};
use smooth_base::{files, item, ops, pick, pic::Image, style, tr};
use smooth_compose::{Align, Bitmap, Painter, TextStyle};
use smooth_shapes::{rect, Rect};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use windows::core::Result;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Main,
    Facts,
    Rights,
    Check,
}
#[derive(Clone, Copy, PartialEq)]
enum Act {
    Tab(usize),
    Mark(bool),
    Trust,
    TrustNow,
    OpenWith,
    Reveal,
    Target,
    Disk,
    Windows,
    Copy(usize),
    Paste,
    Sums,
    App(usize),
    Browse,
    Always,
}
/// Uma linha do que rola na janela.
enum Row {
    Title(String),
    Pair(String, String),
    /// O mesmo, com um botão no fim da linha.
    Link(&'static str, String, char, &'static str, Act),
    /// Um texto solto, e se é um aviso.
    Note(String, bool),
    Switch(&'static str, Option<bool>, Act),
    Button(&'static str, char, Act),
    /// Total e livre.
    Drive(u64, u64),
    Code(usize, String),
    Paste,
    App(usize),
    Gap,
}
enum Back {
    Icon(Option<Image>),
    Users(Vec<String>),
    Facts(Vec<(String, Vec<(String, String)>)>),
    Rights(std::result::Result<(String, Vec<facts::Right>), String>),
    Seal(check::Seal),
    Sums(std::result::Result<Option<[String; 3]>, String>),
    Apps(Vec<apps::App>),
}
struct Info {
    v: Vec<PathBuf>,
    open: bool,
    tab: usize,
    tabs: Vec<Tab>,
    kind: String,
    dir: bool,
    drive: Option<(u64, u64)>,
    link: Option<read::Link>,
    times: read::Times,
    marks: [Option<bool>; 2],
    foreign: bool,
    taken: Option<u64>,
    opener: Option<String>,
    users: Vec<String>,
    sum: Arc<read::Sum>,
    icon: Option<Rc<Bitmap>>,
    facts: Option<Vec<(String, Vec<(String, String)>)>>,
    rights: Option<std::result::Result<(String, Vec<facts::Right>), String>>,
    seal: Option<check::Seal>,
    sums: Option<std::result::Result<[String; 3], String>>,
    adding: bool,
    done: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    paste: Field,
    left: f32,
    held: bool,
    apps: Option<Vec<(apps::App, Option<Rc<Bitmap>>)>>,
    pick: usize,
    rows: Vec<(Row, f32)>,
    tx: Sender<Back>,
    rx: Receiver<Back>,
}
const TICK: usize = shell::MINE;
const SIDE: f32 = 20.0;
const HEAD: f32 = 92.0;
const FOOT: f32 = 62.0;

/// Uma conta ou leitura que pode demorar, com o Windows preparado para ela.
fn away(tx: &Sender<Back>, ring: impl Fn() + Send + 'static, f: impl FnOnce() -> Back + Send + 'static) {
    let tx = tx.clone();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let _ = tx.send(f());
        ring();
        unsafe { CoUninitialize() };
    });
}
impl Info {
    fn one(&self) -> &Path {
        self.v.first().map(PathBuf::as_path).unwrap_or(Path::new(""))
    }
    fn alone(&self) -> bool {
        self.v.len() == 1
    }
    fn refresh(&mut self) {
        self.times = read::times(self.one());
        self.marks = read::marks(&self.v);
        self.foreign = !self.dir && self.v.iter().take(200).any(|p| read::foreign(p));
    }
    fn start(&mut self, d: &mut Desk<Self>) {
        let p = self.one().to_path_buf();
        let px = (64.0 * d.k) as i32;
        if self.open {
            let p2 = p.clone();
            away(&self.tx, d.bell(), move || Back::Apps(apps::list(&p2, (32.0 * d_k(px)) as i32)));
        } else {
            let (v, s, ring) = (self.v.clone(), self.sum.clone(), d.bell());
            std::thread::spawn(move || {
                read::sum(&v, &s);
                ring();
            });
        }
        if self.alone() && !self.dir {
            away(&self.tx, d.bell(), move || Back::Icon(apps::icon(&p, px)));
            let p = self.one().to_path_buf();
            away(&self.tx, d.bell(), move || Back::Users(smooth_base::disc::users(&p).into_iter().filter(|u| u.0 != std::process::id()).map(|u| u.1).collect()));
        }
    }
    /// O que a aba aberta precisa e ainda não foi lido.
    fn need(&mut self, d: &mut Desk<Self>) {
        let p = self.one().to_path_buf();
        match self.tabs[self.tab] {
            Tab::Facts if self.facts.is_none() => away(&self.tx, d.bell(), move || Back::Facts(facts::details(&p))),
            Tab::Rights if self.rights.is_none() => away(&self.tx, d.bell(), move || Back::Rights(facts::rights(&p).map_err(|e| e.message()))),
            Tab::Check if self.seal.is_none() => away(&self.tx, d.bell(), move || Back::Seal(check::seal(&p))),
            _ => {}
        }
        // Um arquivo pequeno se confere na hora; o grande espera a pessoa pedir.
        if self.tabs[self.tab] == Tab::Check && std::fs::metadata(self.one()).is_ok_and(|m| m.len() < 300 << 20) {
            self.add_up(d);
        }
    }
    fn add_up(&mut self, d: &mut Desk<Self>) {
        if self.adding || self.sums.is_some() {
            return;
        }
        self.adding = true;
        let (p, at, stop) = (self.one().to_path_buf(), self.done.clone(), self.stop.clone());
        away(&self.tx, d.bell(), move || Back::Sums(check::sums(&p, &at, &stop).map_err(|e| e.to_string())));
        d.timer(TICK, 120);
    }
    fn main_rows(&self) -> Vec<Row> {
        let mut v = vec![];
        if self.foreign {
            v.push(Row::Note(if self.alone() { tr!("Veio da internet. O Windows pode pedir para confirmar antes de abrir.") } else { tr!("Pelo menos um deles veio da internet. O Windows pode pedir para confirmar antes de abrir.") }.into(), true));
            v.push(Row::Button(if self.alone() { tr!("Confiar neste arquivo") } else { tr!("Confiar nestes arquivos") }, '\u{E73E}', Act::Trust));
            v.push(Row::Gap);
        }
        let pair = |v: &mut Vec<Row>, k: &str, s: String| {
            if !s.is_empty() {
                v.push(Row::Pair(k.into(), s))
            }
        };
        if let Some((all, free)) = self.drive {
            v.push(Row::Drive(all, free));
            pair(&mut v, tr!("Usado"), read::size(all - free));
            pair(&mut v, tr!("Livre"), read::size(free));
            pair(&mut v, tr!("Tamanho"), read::size(all));
            v.push(Row::Button(tr!("Ver o que ocupa"), '\u{EB05}', Act::Disk));
            return v;
        }
        let s = &self.sum;
        let (bytes, files, dirs, done) = (s.bytes.load(Relaxed), s.files.load(Relaxed), s.dirs.load(Relaxed), s.done.load(Relaxed));
        if self.alone() {
            pair(&mut v, tr!("Tipo"), self.kind.clone());
            if let Some(l) = &self.link {
                if !l.to.is_empty() {
                    v.push(Row::Link(tr!("Leva para"), l.to.clone(), '\u{E838}', tr!("Mostrar o original"), Act::Target));
                }
                pair(&mut v, tr!("Com"), l.with.clone());
                pair(&mut v, tr!("Começa em"), l.dir.clone());
                pair(&mut v, tr!("Anotação"), l.note.clone());
            } else if !self.dir {
                v.push(Row::Link(tr!("Abre com"), self.opener.clone().unwrap_or_else(|| tr!("Nenhum programa ainda").into()), '\u{E7AC}', tr!("Abrir com outro"), Act::OpenWith));
            }
        }
        if let Some(p) = self.one().parent() {
            v.push(Row::Link(tr!("Onde fica"), p.to_string_lossy().into_owned(), '\u{E838}', tr!("Mostrar na pasta"), Act::Reveal));
        }
        pair(&mut v, tr!("Tamanho"), if done { read::size(bytes) } else { tr!("{}, contando…", read::size(bytes)) });
        if let Some(t) = self.taken {
            pair(&mut v, tr!("Ocupa no disco"), read::size(t));
        }
        if self.dir || !self.alone() {
            let n = |n: u64, one: &str, many: String| if n == 1 { one.to_string() } else { many };
            let mut t = format!("{}, {}", n(files, tr!("1 arquivo"), tr!("{} arquivos", files)), n(dirs, tr!("1 pasta"), tr!("{} pastas", dirs)));
            let shut = s.shut.load(Relaxed);
            if shut > 0 {
                t += &format!(". {}", if shut == 1 { tr!("1 pasta não deixou olhar").to_string() } else { tr!("{} pastas não deixaram olhar", shut) });
            }
            pair(&mut v, tr!("Dentro"), t);
        }
        if self.alone() {
            for (k, t) in [(tr!("Criado"), self.times.made), (tr!("Mudado"), self.times.changed), (tr!("Aberto"), self.times.used)] {
                if t > 0 {
                    pair(&mut v, k, files::when(t));
                }
            }
            if !self.users.is_empty() {
                pair(&mut v, tr!("Em uso por"), self.users.join(", "));
            }
        }
        v.push(Row::Gap);
        if !self.dir {
            v.push(Row::Switch(tr!("Só leitura"), self.marks[0], Act::Mark(false)));
        }
        v.push(Row::Switch(tr!("Escondido"), self.marks[1], Act::Mark(true)));
        v
    }
    fn lay(&mut self, d: &mut Desk<Self>) {
        let mut v = vec![];
        if self.open {
            match &self.apps {
                None => v.push(Row::Note(tr!("Procurando os programas…").into(), false)),
                Some(a) => {
                    let n = a.iter().filter(|a| a.0.good).count();
                    for i in 0..a.len() {
                        if i == 0 && n > 0 {
                            v.push(Row::Title(tr!("Indicados").into()));
                        } else if i == n {
                            v.push(Row::Title(tr!("Outros").into()));
                        }
                        v.push(Row::App(i));
                    }
                    if a.is_empty() {
                        v.push(Row::Note(tr!("Nenhum programa disse que abre este tipo. Você pode escolher um você mesmo.").into(), false));
                    }
                }
            }
        } else {
            match self.tabs[self.tab] {
                Tab::Main => v = self.main_rows(),
                Tab::Facts => match &self.facts {
                    None => v.push(Row::Note(tr!("Lendo…").into(), false)),
                    Some(g) if g.is_empty() => v.push(Row::Note(tr!("Este arquivo não traz detalhes.").into(), false)),
                    Some(g) => {
                        for (t, all) in g {
                            if !t.is_empty() {
                                v.push(Row::Title(t.clone()));
                            }
                            v.extend(all.iter().map(|(k, x)| Row::Pair(k.clone(), x.chars().take(1500).collect())));
                        }
                    }
                },
                Tab::Rights => match &self.rights {
                    None => v.push(Row::Note(tr!("Lendo…").into(), false)),
                    Some(Err(e)) => v.push(Row::Note(tr!("Não deu para ler: {}", e), true)),
                    Some(Ok((boss, all))) => {
                        v.push(Row::Pair(tr!("De quem é").into(), boss.clone()));
                        v.push(Row::Title(tr!("Quem pode mexer").into()));
                        for r in all {
                            let mut s = if r.deny { tr!("Proibido: {}", r.what) } else { r.what.to_string() };
                            if r.given {
                                s += &format!(", {}", tr!("por causa da pasta de cima"));
                            }
                            v.push(Row::Pair(r.who.clone(), s));
                        }
                        if all.is_empty() {
                            v.push(Row::Note(tr!("Ninguém foi escolhido: vale o que o Windows decidir.").into(), false));
                        }
                        v.push(Row::Gap);
                        v.push(Row::Button(tr!("Mudar na janela do Windows"), '\u{E72E}', Act::Windows));
                    }
                },
                Tab::Check => {
                    let (s, bad) = match &self.seal {
                        None => (tr!("Lendo…").to_string(), false),
                        Some(check::Seal::None) => (tr!("Sem assinatura própria. É comum em documentos, e não quer dizer que haja algo errado.").into(), false),
                        Some(check::Seal::Good(w)) => (if w.is_empty() { tr!("Assinado, e não mudou desde então.").into() } else { tr!("Assinado por {}, e não mudou desde então.", w) }, false),
                        Some(check::Seal::Bad(w)) => (if w.is_empty() { tr!("A assinatura não confere: ele pode ter sido mudado.").into() } else { tr!("Diz ser de {}, mas a assinatura não confere.", w) }, true),
                    };
                    v.push(Row::Title(tr!("Assinatura").into()));
                    v.push(Row::Note(s, bad));
                    v.push(Row::Title(tr!("Códigos do arquivo").into()));
                    match &self.sums {
                        None if self.adding => v.push(Row::Note(tr!("Calculando, {}%", self.done.load(Relaxed) / 10), false)),
                        None => {
                            v.push(Row::Note(tr!("Servem para saber se um arquivo baixado é igual ao original. Este é grande e pode demorar.").into(), false));
                            v.push(Row::Button(tr!("Calcular"), '\u{E8EF}', Act::Sums));
                        }
                        Some(Err(e)) => v.push(Row::Note(tr!("Não deu para ler: {}", e), true)),
                        Some(Ok(s)) => {
                            v.extend(s.iter().enumerate().map(|(i, s)| Row::Code(i, s.clone())));
                            v.push(Row::Gap);
                            v.push(Row::Paste);
                            if let Some(r) = check::matches(s, &self.paste.string()) {
                                v.push(match r {
                                    Some(i) => Row::Note(tr!("É igual ao {}.", check::NAMES[i]), false),
                                    None => Row::Note(tr!("Não é igual a nenhum dos três. O arquivo não é o mesmo.").into(), true),
                                });
                            }
                        }
                    }
                }
            }
        }
        let w = d.size.0 - 2.0 * SIDE;
        let g = &d.gfx.shared;
        self.rows = v
            .into_iter()
            .map(|r| {
                let h = match &r {
                    Row::Title(_) => 40.0,
                    Row::Pair(_, s) => (g.measure(s, 13.5, 500, Some(w - KEY)).1 + 12.0).max(30.0),
                    Row::Link(_, s, ..) => (g.measure(s, 13.5, 500, Some(w - KEY - 42.0)).1 + 12.0).max(36.0),
                    Row::Note(s, _) => g.measure(s, 13.5, 450, Some(w)).1 + 14.0,
                    Row::Switch(..) => 42.0,
                    Row::Button(..) => 46.0,
                    Row::Drive(..) => 168.0,
                    Row::Code(..) => 58.0,
                    Row::Paste => 66.0,
                    Row::App(_) => 50.0,
                    Row::Gap => 12.0,
                };
                (r, h)
            })
            .collect();
        d.paint();
    }
    fn go(&mut self, d: &mut Desk<Self>, i: usize) {
        if i < self.tabs.len() && i != self.tab {
            self.tab = i;
            d.jump(0.0);
            self.need(d);
            self.lay(d);
        }
    }
    fn launch(&mut self, d: &mut Desk<Self>, i: usize) {
        let Some(a) = self.apps.as_ref().and_then(|v| v.get(i)) else { return };
        if cfg!(debug_assertions) || apps::open(&a.0.id, &self.v) {
            d.quit();
        } else {
            d.say(tr!("Esse programa não quis abrir"));
        }
    }
    /// Escolher outro com as setas mantém o escolhido à vista.
    fn see(&mut self, d: &mut Desk<Self>) {
        let mut y = 0.0;
        for (r, h) in &self.rows {
            if matches!(r, Row::App(i) if *i == self.pick) {
                let (at, room) = (d.unrolled(), d.size.1 - BAR - HEAD - FOOT);
                if y < at + 40.0 {
                    d.jump((y - 40.0).max(0.0));
                } else if y + h > at + room {
                    d.jump(y + h - room + 8.0);
                }
            }
            y += h;
        }
    }
}
/// O tamanho dos desenhos pequenos na escala da tela, a partir do grande.
fn d_k(px: i32) -> f32 {
    px as f32 / 64.0
}
const KEY: f32 = 148.0;

impl Program for Info {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothInfo", name: "Propriedades", folder: "Smooth Info", icon: '\u{E946}', size: (500.0, 680.0), min: (440.0, 460.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let mut a: Vec<_> = std::env::args_os().skip(1).collect();
        let open = a.first().is_some_and(|s| s == "--abrir");
        if open {
            a.remove(0);
        }
        // Muitos de uma vez não cabem na linha de comando: vêm num arquivo, que some depois de lido.
        let v: Vec<PathBuf> = if a.first().is_some_and(|s| s == "--lista") {
            let p = PathBuf::from(a.get(1).cloned().unwrap_or_default());
            let s = std::fs::read_to_string(&p).unwrap_or_default();
            if p.starts_with(std::env::temp_dir()) {
                let _ = std::fs::remove_file(&p);
            }
            s.lines().filter(|s| !s.is_empty()).map(PathBuf::from).collect()
        } else {
            a.into_iter().map(PathBuf::from).collect()
        };
        let v: Vec<PathBuf> = v.into_iter().filter(|p| std::fs::symlink_metadata(p).is_ok()).collect();
        let (tx, rx) = channel();
        let one = v.first().cloned().unwrap_or_default();
        let (alone, dir) = (v.len() == 1, v.iter().all(|p| p.is_dir()));
        let drive = read::drive(&one).filter(|_| alone);
        let tabs = match (alone, drive.is_some(), dir) {
            (false, ..) => vec![Tab::Main],
            (_, true, _) | (_, _, true) => vec![Tab::Main, Tab::Rights],
            _ => vec![Tab::Main, Tab::Facts, Tab::Rights, Tab::Check],
        };
        let mut s = Info { open, tab: 0, tabs, kind: if alone { read::kind(&one) } else { String::new() }, dir, drive, link: read::link(&one).filter(|_| alone), times: Default::default(), marks: [None; 2], foreign: false, taken: read::taken(&one).filter(|_| alone && !dir), opener: read::opener(&one), users: vec![], sum: Arc::default(), icon: None, facts: None, rights: None, seal: None, sums: None, adding: false, done: Arc::default(), stop: Arc::default(), paste: Field::default(), left: 0.0, held: false, apps: None, pick: 0, rows: vec![], tx, rx, v };
        s.refresh();
        if open {
            d.title = tr!("Abrir com").into();
        }
        d.sub = if s.v.is_empty() { tr!("Não está mais aqui").into() } else if alone { name(&one) } else { tr!("{} itens", s.v.len()) };
        if !s.v.is_empty() {
            s.start(d);
        }
        // A conta de uma pasta grande aparece enquanto anda.
        if !open {
            d.timer(TICK, 120);
        }
        s.lay(d);
        Ok(s)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w, h) = (ui.pal, ui.size.0, ui.size.1);
        let pic = rect(SIDE, BAR + 4.0, 60.0, 60.0);
        if let Some(b) = &self.icon {
            p.image_fit(b, pic, 1.0);
        } else if self.drive.is_some() {
            p.icon('\u{EDA2}', pic, 44.0, pal.dim);
        } else if self.dir {
            item::folder(p, pic, &pal, None, false);
        } else if !self.alone() {
            p.icon('\u{E8C8}', pic, 40.0, pal.dim);
        }
        let s = if self.v.is_empty() { tr!("Não está mais aqui").to_string() } else if self.alone() { name(self.one()) } else { tr!("{} itens", self.v.len()) };
        let (x, tw) = (SIDE + 76.0, w - 2.0 * SIDE - 76.0);
        let t = p.height(&s, 17.0, 650, tw).min(46.0);
        p.text(&s, rect(x, pic.cy() - t / 2.0, tw, t + 2.0), TextStyle { wrap: true, ..style(17.0, 650, pal.text, Align::Left) });
        if self.open {
            let y = h - 50.0;
            let bw = (w - 2.0 * SIDE - 10.0) / 2.0;
            ui.button(p, rect(SIDE, y, bw, 38.0), tr!("Procurar outro…"), Tone::Plain, Act::Browse);
            ui.button(p, rect(SIDE + bw + 10.0, y, bw, 38.0), tr!("Abrir sempre com…"), Tone::Plain, Act::Always);
        } else if self.tabs.len() > 1 {
            let v: Vec<(&str, Act)> = self.tabs.iter().enumerate().map(|(i, t)| (match t { Tab::Main => tr!("Geral"), Tab::Facts => tr!("Detalhes"), Tab::Rights => tr!("Acesso"), Tab::Check => tr!("Conferir") }, Act::Tab(i))).collect();
            ui.choice(p, rect(SIDE, BAR + 76.0, w - 2.0 * SIDE, 38.0), &v, self.tab);
        }
    }
    fn body(&mut self, (w, h): (f32, f32)) -> Option<(Rect, f32)> {
        let top = BAR + if self.open || self.tabs.len() < 2 { 78.0 } else { 122.0 };
        let foot = if self.open { FOOT } else { 10.0 };
        Some((rect(SIDE - 10.0, top, w - 2.0 * SIDE + 20.0, h - top - foot), self.rows.iter().map(|r| r.1).sum::<f32>() + 14.0))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w) = (ui.pal, ui.size.0 - 20.0);
        let mut y = 4.0;
        let mut left = self.left;
        for (row, h) in &self.rows {
            let r = rect(10.0, y, w, *h);
            y += h;
            if !p.sees(r) {
                continue;
            }
            let wrap = |z: f32, b: u16, c| TextStyle { wrap: true, ..style(z, b, c, Align::Left) };
            match row {
                Row::Title(s) => p.text(s, rect(r.x, r.y + 12.0, r.w, 24.0), style(13.0, 650, pal.accent, Align::Left)),
                Row::Pair(k, s) => {
                    p.text(k, rect(r.x, r.y + 5.0, KEY - 12.0, 20.0), style(13.0, 500, pal.dim, Align::Left));
                    p.text(s, rect(r.x + KEY, r.y + 5.0, r.w - KEY, r.h - 6.0), wrap(13.5, 500, pal.text));
                }
                Row::Link(k, s, icon, tip, a) => {
                    // Com uma linha só, o texto fica na altura do botão.
                    let t = p.height(s, 13.5, 500, r.w - KEY - 42.0);
                    let up = ((r.h - t) / 2.0).min(9.0);
                    p.text(k, rect(r.x, r.y + up, KEY - 12.0, 20.0), style(13.0, 500, pal.dim, Align::Left));
                    p.text(s, rect(r.x + KEY, r.y + up, r.w - KEY - 42.0, t + 2.0), wrap(13.5, 500, pal.text));
                    ui.icon(p, rect(r.right() - 36.0, r.y + 1.0, 34.0, 34.0), *icon, false, tip, *a);
                }
                Row::Note(s, bad) => p.text(s, rect(r.x, r.y + 5.0, r.w, r.h - 6.0), wrap(13.5, 450, if *bad { pal.warn } else { pal.dim })),
                Row::Switch(s, on, a) => {
                    p.text(s, rect(r.x, r.y, r.w - 60.0, r.h), style(13.5, 550, pal.text, Align::Left));
                    if on.is_none() {
                        p.text(tr!("Alguns"), rect(r.x, r.y, r.w - 56.0, r.h), style(12.5, 500, pal.faint, Align::Right));
                    }
                    ui.switch(p, r.right() - 44.0, r.cy() - 12.0, *on == Some(true), *a);
                }
                Row::Button(s, icon, a) => {
                    let b = rect(r.x, r.y + 5.0, p.measure(s, 13.0, 600) + 52.0, 36.0);
                    p.fill(b, 11.0, pal.track);
                    p.icon(*icon, rect(b.x + 14.0, b.y, 16.0, b.h), 14.0, pal.text);
                    p.text(s, rect(b.x + 38.0, b.y, b.w - 42.0, b.h), style(13.0, 600, pal.text, Align::Left));
                    ui.round(b, 11.0, *a);
                }
                Row::Drive(all, free) => {
                    let used = 1.0 - *free as f32 / *all as f32;
                    let c = if used > 0.9 { pal.bad } else if used > 0.8 { pal.warn } else { pal.accent };
                    p.ring(r.cx(), r.y + 80.0, 60.0, 12.0, used, c, pal.track);
                    p.text(&format!("{:.0}%", used * 100.0), rect(r.cx() - 50.0, r.y + 60.0, 100.0, 26.0), style(22.0, 650, pal.text, Align::Center));
                    p.text(tr!("usado"), rect(r.cx() - 50.0, r.y + 86.0, 100.0, 18.0), style(12.0, 500, pal.dim, Align::Center));
                }
                Row::Code(i, s) => {
                    p.text(check::NAMES[*i], rect(r.x, r.y + 4.0, r.w, 18.0), style(12.0, 600, pal.dim, Align::Left));
                    p.text(s, rect(r.x, r.y + 24.0, r.w - 44.0, 24.0), style(13.0, 500, pal.text, Align::Left));
                    ui.icon(p, rect(r.right() - 36.0, r.y + 14.0, 34.0, 34.0), '\u{E8C8}', false, tr!("Copiar"), Act::Copy(*i));
                }
                Row::Paste => {
                    p.text(tr!("Compare com o código de quem publicou o arquivo"), rect(r.x, r.y, r.w, 18.0), style(12.0, 600, pal.dim, Align::Left));
                    left = ui.field(p, rect(r.x, r.y + 24.0, r.w, 38.0), '\0', tr!("Cole o código aqui"), &self.paste, true, Act::Paste);
                }
                Row::App(i) => {
                    let Some((a, b)) = self.apps.as_ref().and_then(|v| v.get(*i)) else { continue };
                    let c = r.inset(-6.0, 2.0);
                    if self.pick == *i {
                        p.fill(c, 11.0, pal.accent.alpha(0.18));
                    }
                    let pic = rect(c.x + 10.0, c.cy() - 16.0, 32.0, 32.0);
                    match b {
                        Some(b) => p.image_fit(b, pic, 1.0),
                        None => p.icon('\u{ECAA}', pic, 22.0, pal.dim),
                    }
                    p.text(&a.name, rect(pic.right() + 14.0, c.y, c.right() - pic.right() - 24.0, c.h), style(14.0, 550, pal.text, Align::Left));
                    ui.round(c, 11.0, Act::App(*i));
                }
                Row::Gap => {}
            }
        }
        self.left = left;
    }
    fn placed(&mut self, d: &mut Desk<Self>, _: bool) -> Result<()> {
        self.lay(d);
        Ok(())
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        if a == Act::Paste {
            let i = d.gfx.shared.char_at(&self.paste.string(), 13.0, 400, at.0 - self.left);
            if self.held {
                self.paste.caret = i;
            } else {
                self.paste.mark(i, i);
            }
            self.held = !end;
            d.paint();
        }
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Tab(i) => self.go(d, i),
            Act::Mark(hidden) => {
                let on = self.marks[hidden as usize] != Some(true);
                let bad = self.v.iter().filter(|p| read::mark(p, hidden, on).is_err()).count();
                if bad > 0 {
                    d.say(tr!("O Windows não deixou mudar"));
                }
                self.refresh();
            }
            Act::Trust => {
                return d.ask(tr!("Confiar neste arquivo?"), tr!("O Windows deixa de avisar que ele veio da internet. Só confie se você sabe quem fez."), vec![Reply { text: tr!("Confiar"), tone: Tone::Accent, act: Some(Act::TrustNow) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]);
            }
            Act::TrustNow => {
                if self.v.iter().filter(|p| read::foreign(p)).any(|p| read::trust(p).is_err()) {
                    d.say(tr!("O Windows não deixou mudar"));
                }
                self.refresh();
            }
            Act::OpenWith => ops::open_with(d.hwnd, &self.v),
            Act::Reveal => ops::reveal(self.one()),
            Act::Target => {
                if let Some(l) = &self.link {
                    ops::reveal(Path::new(&l.to));
                }
            }
            Act::Disk => ops::open_in("Disk", self.one()),
            Act::Windows => {
                let v = self.v.clone();
                if !cfg!(debug_assertions) {
                    d.modal(move |h| ops::properties_of_windows(h, &v), |_, _, _| Ok(()));
                }
            }
            Act::Copy(i) => {
                if let Some(Ok(s)) = &self.sums {
                    if ops::put_text(d.hwnd, &s[i]).is_ok() {
                        d.say(tr!("Copiado"));
                    }
                }
            }
            Act::Paste => {}
            Act::Sums => self.add_up(d),
            Act::App(i) => {
                self.pick = i;
                self.launch(d, i);
            }
            Act::Browse => {
                d.modal(|h| pick::open(h, &[(tr!("Programas"), "*.exe")]), |s: &mut Self, d, v: Vec<PathBuf>| {
                    if let Some(p) = v.first() {
                        if apps::with(p, &s.v) {
                            d.quit();
                        } else {
                            d.say(tr!("Esse programa não quis abrir"));
                        }
                    }
                    Ok(())
                });
            }
            Act::Always => {
                let p = self.one().to_path_buf();
                if !cfg!(debug_assertions) {
                    d.modal(move |h| apps::always(h, &p), |_, d, ok| {
                        if ok {
                            d.quit();
                        }
                        Ok(())
                    });
                }
            }
        }
        self.lay(d);
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        let paste = self.rows.iter().any(|r| matches!(r.0, Row::Paste));
        match e {
            Ev::Timer(TICK) => {
                if (self.sum.done.load(Relaxed) || self.open) && !self.adding {
                    d.stop(TICK);
                }
            }
            Ev::Wake => {
                while let Ok(b) = self.rx.try_recv() {
                    match b {
                        Back::Icon(i) => self.icon = i.map(|i| i.bitmap()),
                        Back::Users(v) => self.users = v,
                        Back::Facts(v) => self.facts = Some(v),
                        Back::Rights(r) => self.rights = Some(r),
                        Back::Seal(s) => self.seal = Some(s),
                        Back::Sums(r) => {
                            self.adding = false;
                            self.sums = r.transpose();
                        }
                        Back::Apps(v) => self.apps = Some(v.into_iter().map(|mut a| { let b = a.icon.take().map(|i| i.bitmap()); (a, b) }).collect()),
                    }
                }
            }
            Ev::Char(c) if paste && !c.is_control() && !(ctrl && !win::held(VK_MENU)) => self.paste.insert(&c.to_string()),
            Ev::Double(..) if paste => self.paste.mark_all(),
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                let n = self.tabs.len();
                match k {
                    VK_ESCAPE => {
                        d.quit();
                        return Ok(());
                    }
                    VK_TAB if n > 1 => self.go(d, (self.tab + if shift { n - 1 } else { 1 }) % n),
                    VK_UP | VK_DOWN if self.open => {
                        let all = self.apps.as_ref().map_or(0, Vec::len);
                        self.pick = if k == VK_UP { self.pick.saturating_sub(1) } else { (self.pick + 1).min(all.saturating_sub(1)) };
                        self.see(d);
                    }
                    VK_RETURN if self.open => self.launch(d, self.pick),
                    VK_V if ctrl && paste => {
                        let t: String = ops::text().unwrap_or_default().chars().filter(|c| !c.is_control()).take(400).collect();
                        self.paste.insert(&t);
                    }
                    VK_C if ctrl && paste => {
                        let t = self.paste.marked();
                        if !t.is_empty() {
                            let _ = ops::put_text(d.hwnd, &t);
                        }
                    }
                    _ if paste => {
                        if matches!(self.paste.key(k, ctrl, shift), Did::Nothing) {
                            return Ok(());
                        }
                    }
                    _ => return Ok(()),
                }
            }
            _ => return Ok(()),
        }
        self.lay(d);
        Ok(())
    }
    fn closing(&mut self, _: &mut Desk<Self>) -> bool {
        self.sum.stop.store(true, Relaxed);
        self.stop.store(true, Relaxed);
        true
    }
}
fn name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().trim_end_matches('\\').to_string())
}
fn main() {
    shell::run::<Info>();
}
