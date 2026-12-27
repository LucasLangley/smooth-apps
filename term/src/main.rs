#![windows_subsystem = "windows"]
//! Smooth Terminal: PowerShell, Prompt de comando e outros em abas, com o cursor que desliza.
mod grid;
mod pty;
mod vt;

use smooth_base::tr;
use grid::{Grid, Marks, Spot};
use pty::{Pty, Shell};
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, style};
use smooth_compose::{Align, Painter};
use smooth_shapes::{rect, Rect};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use vt::{Mouse, Screen};
use windows::core::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const SCROLL: usize = MINE;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    New,
    Open(usize),
    Pick,
    Usual,
    Tab(usize),
    Shut(usize),
    ShutNow(usize),
    More,
    Find,
    Hide,
    Next,
    Prev,
    First,
    Sheet,
    Copy,
    Paste,
    PasteNow,
    All,
    Clear,
    Zoom(i32),
    Full,
    Leave,
}

struct Tab {
    scr: Screen,
    pty: Option<Pty>,
    shell: usize,
    /// Terminou com erro, e a aba ficou para mostrar.
    over: bool,
    /// De onde até onde está marcado.
    sel: Option<(Spot, Spot)>,
    up: f32,
    /// Escreveu algo desde a última vez que foi vista.
    news: bool,
    /// Quando abriu ou mudou de tamanho: o que se escreve logo depois não é novidade.
    calm: Instant,
}
impl Tab {
    fn span(&self) -> Option<(Spot, Spot)> {
        self.sel.map(|(a, b)| (a.min(b), a.max(b))).filter(|(a, b)| a != b)
    }
    fn send(&self, b: impl Into<Vec<u8>>) {
        if let Some(p) = &self.pty {
            p.send(b);
        }
    }
}

struct Term {
    shells: Vec<Shell>,
    usual: usize,
    tabs: Vec<Tab>,
    at: usize,
    grid: Grid,
    dir: PathBuf,
    active: bool,
    finding: bool,
    /// Digitando na busca, e não no terminal.
    typing: bool,
    first: Field,
    from: f32,
    marks: Vec<(usize, usize, usize)>,
    now: Option<usize>,
    /// A tecla já virou um comando daqui: a letra que vem dela não vai para o programa.
    eaten: bool,
    selecting: bool,
    grip: Option<f32>,
    /// Marcando de palavra em palavra, ou de linha em linha.
    unit: Option<(Spot, Spot)>,
    lines: bool,
    double: Option<(Instant, (f32, f32))>,
    /// Onde o programa soube do mouse pela última vez.
    told: Option<Spot>,
    paste: String,
    leaving: bool,
}

/// O que cada tecla sem letra manda ao programa.
fn code(k: VIRTUAL_KEY, ctrl: bool, alt: bool, shift: bool, app: bool) -> Option<String> {
    let m = 1 + i32::from(shift) + 2 * i32::from(alt) + 4 * i32::from(ctrl);
    let letter = |c: char, ss3: bool| Some(if m > 1 { format!("\x1b[1;{m}{c}") } else if ss3 { format!("\x1bO{c}") } else { format!("\x1b[{c}") });
    let num = |n: i32| Some(if m > 1 { format!("\x1b[{n};{m}~") } else { format!("\x1b[{n}~") });
    match k {
        VK_UP => letter('A', app),
        VK_DOWN => letter('B', app),
        VK_RIGHT => letter('C', app),
        VK_LEFT => letter('D', app),
        VK_HOME => letter('H', app),
        VK_END => letter('F', app),
        VK_INSERT => num(2),
        VK_DELETE => num(3),
        VK_PRIOR => num(5),
        VK_NEXT => num(6),
        VK_F1 | VK_F2 | VK_F3 | VK_F4 => letter(['P', 'Q', 'R', 'S'][(k.0 - VK_F1.0) as usize], true),
        _ if (VK_F5.0..=VK_F12.0).contains(&k.0) => num([15, 17, 18, 19, 20, 21, 23, 24][(k.0 - VK_F5.0) as usize]),
        VK_TAB if shift => Some("\x1b[Z".into()),
        _ => None,
    }
}
/// O nome de uma aba, pelo título que o programa deu.
fn name(title: &str, shell: &str) -> String {
    let t = title.trim();
    if t.to_lowercase().contains(".exe") {
        // O cmd põe o comando que está rodando depois do caminho dele.
        return t.split_once(" - ").map_or(shell, |s| s.1).trim().to_string();
    }
    if t.is_empty() { shell.into() } else { t.into() }
}
/// Um caminho pronto para um comando.
fn quoted(p: &Path) -> String {
    let s = p.to_string_lossy();
    if s.contains(|c: char| " &()';,".contains(c)) { format!("\"{s}\"") } else { s.into_owned() }
}

impl Term {
    fn tab(&self) -> &Tab {
        &self.tabs[self.at]
    }
    fn name(&self, t: &Tab) -> String {
        name(&t.scr.title, self.shells[t.shell].name)
    }
    fn top(&self) -> f32 {
        if win::is_full() {
            return PAD + if self.finding { 44.0 } else { 0.0 };
        }
        BAR + if self.tabs.len() > 1 { 40.0 } else { 0.0 } + if self.finding { 44.0 } else { 0.0 }
    }
    fn sheet(&self, size: (f32, f32)) -> Rect {
        let y = self.top();
        rect(PAD, y, size.0 - PAD * 2.0, (size.1 - y - PAD).max(40.0))
    }
    /// Acerta o tamanho da folha, e o de todas as abas com ela.
    fn fit(&mut self, d: &Desk<Self>) -> Result<()> {
        self.grid.place(self.sheet(d.size).inset(1.0, 1.0))?;
        let (c, r) = self.grid.fits();
        for t in &mut self.tabs {
            if (t.scr.cols, t.scr.rows) != (c, r) {
                t.scr.resize(c, r);
                t.sel = None;
                t.calm = Instant::now();
                if let Some(p) = &t.pty {
                    p.resize(c, r);
                }
            }
        }
        if let Some(t) = self.tabs.get(self.at) {
            self.grid.follow(&t.scr, None)?;
        }
        Ok(())
    }
    fn print(&mut self, d: &Desk<Self>) -> Result<()> {
        let t = &self.tabs[self.at];
        let m = Marks { sel: t.span(), found: if self.finding { &self.marks } else { &[] }, now: self.now };
        self.grid.paint(&t.scr, &d.theme, self.active && !self.typing, &m)
    }
    /// Repinta a folha toda e a moldura.
    fn show(&mut self, d: &mut Desk<Self>) -> Result<()> {
        self.fit(d)?;
        let t = self.tab();
        let (title, shell) = (self.name(t), self.shells[t.shell].name);
        d.sub = if title == shell { t.scr.dir.clone() } else { shell.into() };
        d.title = title;
        d.free = if d.size.0 < 560.0 { 160.0 } else { 200.0 };
        d.paint();
        self.grid.stale();
        self.print(d)
    }
    fn open(&mut self, d: &mut Desk<Self>, shell: usize) -> Result<()> {
        let dir = self.tabs.get(self.at).map(|t| PathBuf::from(&t.scr.dir)).filter(|p| p.is_dir()).unwrap_or(self.dir.clone());
        let (c, r) = self.grid.fits();
        let mut t = Tab { scr: Screen::new(c, r), pty: None, shell, over: false, sel: None, up: 0.0, news: false, calm: Instant::now() };
        self.start(d, &mut t, &dir);
        self.leave();
        self.tabs.push(t);
        self.at = self.tabs.len() - 1;
        self.enter(d)
    }
    fn start(&self, d: &Desk<Self>, t: &mut Tab, dir: &Path) {
        t.over = false;
        match Pty::start(&self.shells[t.shell].line, dir, t.scr.cols, t.scr.rows, d.bell()) {
            Ok(p) => t.pty = Some(p),
            Err(e) => {
                t.over = true;
                t.scr.feed(tr!("\x1b[31mNão foi possível abrir: {}\x1b[m\r\nEnter tenta de novo.\r\n", e.message()).as_bytes());
            }
        }
    }
    /// Guarda onde a vista estava antes de ir para outra aba.
    fn leave(&mut self) {
        if let Some(t) = self.tabs.get_mut(self.at) {
            t.up = self.grid.up(&t.scr);
        }
    }
    fn enter(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let t = &mut self.tabs[self.at];
        t.news = false;
        self.grid.change(&t.scr, t.up)?;
        self.grid.appear(&d.theme)?;
        self.search(d, None)?;
        self.show(d)
    }
    fn go(&mut self, d: &mut Desk<Self>, i: usize) -> Result<()> {
        if i == self.at || i >= self.tabs.len() {
            return Ok(());
        }
        self.leave();
        self.at = i;
        self.enter(d)
    }
    fn shut(&mut self, d: &mut Desk<Self>, i: usize) -> Result<()> {
        if self.tabs.len() == 1 {
            self.leaving = true;
            d.quit();
            return Ok(());
        }
        let here = i == self.at;
        if !here {
            self.leave();
        }
        self.tabs.remove(i);
        if i < self.at || self.at == self.tabs.len() {
            self.at -= 1;
        }
        if here { self.enter(d) } else { self.show(d) }
    }
    /// Chegou coisa dos programas.
    fn hear(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let mut bar = false;
        let mut done = vec![];
        for (i, t) in self.tabs.iter_mut().enumerate() {
            let Some(p) = &t.pty else { continue };
            // Vê se acabou antes de ler: assim nada fica para trás.
            let over = p.over();
            let b = p.take();
            if !b.is_empty() {
                let was = (t.scr.title.clone(), t.scr.dir.clone(), t.scr.alt, t.news);
                t.scr.feed(&b);
                let r = std::mem::take(&mut t.scr.reply);
                if !r.is_empty() {
                    p.send(r);
                }
                t.news |= i != self.at && t.calm.elapsed() > Duration::from_millis(1500);
                bar |= was.0 != t.scr.title || was.1 != t.scr.dir || was.3 != t.news;
                if t.scr.alt != was.2 {
                    t.sel = None;
                    if i == self.at {
                        self.grid.change(&t.scr, 0.0)?;
                    }
                }
                // O que foi marcado pode ter sido esquecido.
                t.sel = t.sel.filter(|s| s.0 .0.min(s.1 .0) >= t.scr.gone);
                if i == self.at {
                    let on = if t.scr.alt { None } else { d.theme.motion.sink() };
                    self.grid.follow(&t.scr, on)?;
                }
            }
            if let Some(c) = over {
                t.pty = None;
                // Fechar com Ctrl+C também é sair por querer.
                if c == 0 || c == 0xC000013A {
                    done.push(i);
                } else {
                    t.over = true;
                    t.scr.feed(tr!("\x1b[m\x1b[?1049l\x1b[?25h\r\n\x1b[2mO programa terminou com o código {}. Enter abre de novo.\x1b[m\r\n", c as i32).as_bytes());
                    self.grid.stale();
                }
            }
        }
        for i in done.into_iter().rev() {
            self.shut(d, i)?;
            if self.leaving {
                return Ok(());
            }
            bar = true;
        }
        if self.finding {
            self.search(d, self.now)?;
        }
        if bar { self.show(d) } else { self.print(d) }
    }

    fn search(&mut self, _d: &Desk<Self>, now: Option<usize>) -> Result<()> {
        self.marks = if self.finding { grid::find(&self.tab().scr, &self.first.string()) } else { vec![] };
        self.now = now.filter(|n| *n < self.marks.len());
        Ok(())
    }
    /// Vai ao achado seguinte, começando pelo mais recente.
    fn step(&mut self, d: &mut Desk<Self>, up: bool) -> Result<()> {
        let n = self.marks.len();
        if n == 0 {
            return self.show(d);
        }
        let i = match self.now {
            Some(i) if up => (i + n - 1) % n,
            Some(i) => (i + 1) % n,
            None => n - 1,
        };
        self.now = Some(i);
        let line = self.marks[i].0;
        self.grid.reveal(&self.tabs[self.at].scr, line, d.theme.motion.sink())?;
        self.show(d)
    }
    fn hide(&mut self, d: &mut Desk<Self>) -> Result<()> {
        (self.finding, self.typing, self.now) = (false, false, None);
        self.marks.clear();
        self.show(d)
    }

    /// Manda ao programa o que foi digitado, e volta ao fim.
    fn put(&mut self, d: &mut Desk<Self>, s: impl Into<Vec<u8>>) -> Result<()> {
        let s = s.into();
        let mut t = std::mem::replace(&mut self.tabs[self.at], Tab { scr: Screen::new(1, 1), pty: None, shell: 0, over: false, sel: None, up: 0.0, news: false, calm: Instant::now() });
        if t.over && s == b"\r" {
            let dir = Some(PathBuf::from(&t.scr.dir)).filter(|p| p.is_dir()).unwrap_or(self.dir.clone());
            self.start(d, &mut t, &dir);
        } else {
            t.send(s);
        }
        let marked = t.sel.take().is_some();
        self.tabs[self.at] = t;
        if !self.grid.stuck {
            self.grid.scroll(&self.tabs[self.at].scr, 1e6, d.theme.motion.sink())?;
        }
        if marked {
            self.grid.stale();
        }
        self.print(d)
    }
    fn pour(&mut self, d: &mut Desk<Self>, s: &str) -> Result<()> {
        // Um texto copiado não pode trazer ordens escondidas.
        let s: String = s.replace("\r\n", "\r").replace('\n', "\r").chars().filter(|c| !c.is_control() || "\r\t".contains(*c)).collect();
        let s = if self.tab().scr.brackets { format!("\x1b[200~{s}\x1b[201~") } else { s };
        self.put(d, s)
    }
    fn tell(&mut self, button: u8, at: Spot, down: bool) {
        let t = &self.tabs[self.at];
        let base = t.scr.gone + t.scr.len() - t.scr.rows;
        let (x, y) = (at.1 + 1, at.0.saturating_sub(base) + 1);
        let m = button + if win::held(VK_MENU) { 8 } else { 0 } + if win::held(VK_CONTROL) { 16 } else { 0 };
        if t.scr.sgr {
            t.send(format!("\x1b[<{m};{x};{y}{}", if down { 'M' } else { 'm' }));
        } else if x < 223 && y < 223 {
            t.send(vec![0x1b, b'[', b'M', 32 + if down { m } else { 3 }, 32 + x as u8, 32 + y as u8]);
        }
    }
    /// O programa quer o mouse para ele; Shift devolve.
    fn theirs(&self) -> bool {
        self.tab().scr.mouse != Mouse::Off && !win::held(VK_SHIFT)
    }
    fn stretch(&mut self, d: &mut Desk<Self>, at: (f32, f32)) -> Result<()> {
        let t = &mut self.tabs[self.at];
        if let Some((a, b)) = self.unit {
            let p = self.grid.at(&t.scr, at.0, at.1, false);
            let (c, e) = if self.lines { ((p.0, 0), (p.0, t.scr.cols)) } else { grid::word(&t.scr, p) };
            t.sel = Some(if c < a { (b, c) } else { (a, e.max(b)) });
        } else if let Some(s) = &mut t.sel {
            s.1 = self.grid.at(&t.scr, at.0, at.1, true);
        }
        self.grid.stale();
        self.print(d)
    }
    fn context(&mut self, d: &mut Desk<Self>, at: (f32, f32)) -> Result<()> {
        let i = |icon, text, keys, on, act| Row::Item(Item { icon, text, keys, on, red: false, act });
        let marked = self.tab().span().is_some();
        d.menu(at, &[
            i('\u{E8C8}', tr!("Copiar"), "Ctrl+Shift+C", marked, Act::Copy),
            i('\u{E77F}', tr!("Colar"), "Ctrl+V", self.tab().pty.is_some(), Act::Paste),
            Row::Line,
            i('\u{E8B3}', tr!("Marcar tudo"), "Ctrl+Shift+A", true, Act::All),
            i('\u{E721}', tr!("Procurar"), "Ctrl+Shift+F", true, Act::Find),
            i('\u{E894}', tr!("Limpar"), "Ctrl+Shift+K", true, Act::Clear),
        ])
    }
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let (ctrl, shift, alt) = (win::held(VK_CONTROL), win::held(VK_SHIFT), win::held(VK_MENU));
        self.eaten = true;
        if ctrl && shift && !alt {
            let a = match k {
                VK_T => Some(Act::New),
                VK_W => Some(Act::Shut(self.at)),
                VK_C => Some(Act::Copy),
                VK_V => Some(Act::Paste),
                VK_A => Some(Act::All),
                VK_F => Some(Act::Find),
                VK_K => Some(Act::Clear),
                _ => None,
            };
            if let Some(a) = a {
                return self.act(d, a);
            }
            let to = match k {
                VK_UP => -1.0,
                VK_DOWN => 1.0,
                VK_HOME => -1e6,
                VK_END => 1e6,
                _ => 0.0,
            };
            if to != 0.0 {
                return self.roll(d, to);
            }
        }
        if ctrl && !alt {
            match k {
                VK_TAB => {
                    let n = self.tabs.len();
                    return self.go(d, (self.at + if shift { n - 1 } else { 1 }) % n);
                }
                VK_OEM_PLUS | VK_ADD => return self.act(d, Act::Zoom(1)),
                VK_OEM_MINUS | VK_SUBTRACT if !shift => return self.act(d, Act::Zoom(-1)),
                VK_0 | VK_NUMPAD0 => return self.act(d, Act::Zoom(0)),
                VK_V if !shift && !self.typing => return self.act(d, Act::Paste),
                // Com algo marcado copia; sem nada, interrompe o programa como sempre.
                VK_C if !shift && !self.typing && self.tab().span().is_some() => return self.act(d, Act::Copy),
                _ => {}
            }
        }
        if k == VK_F11 {
            return self.act(d, Act::Full);
        }
        if self.typing {
            self.eaten = false;
            match k {
                VK_ESCAPE => return self.hide(d),
                VK_RETURN => return self.step(d, !shift),
                VK_UP => return self.step(d, true),
                VK_DOWN => return self.step(d, false),
                VK_V if ctrl => {
                    if let Some(s) = ops::text() {
                        self.first.insert(s.lines().next().unwrap_or(""));
                    }
                    self.search(d, None)?;
                    return self.step(d, true);
                }
                VK_C if ctrl => {
                    let _ = ops::put_text(d.hwnd, &self.first.marked());
                    return Ok(());
                }
                _ => {}
            }
            return match self.first.key(k, ctrl, shift) {
                Did::Nothing => Ok(()),
                _ => {
                    self.search(d, None)?;
                    self.step(d, true)
                }
            };
        }
        if shift && !ctrl && !alt {
            let page = self.tab().scr.rows as f32 - 2.0;
            match k {
                VK_INSERT => return self.act(d, Act::Paste),
                VK_PRIOR if !self.tab().scr.alt => return self.roll(d, -page),
                VK_NEXT if !self.tab().scr.alt => return self.roll(d, page),
                _ => {}
            }
        }
        self.eaten = false;
        match code(k, ctrl, alt, shift, self.tab().scr.keys) {
            Some(s) => {
                self.eaten = k == VK_TAB;
                self.put(d, s)
            }
            None if ctrl && !alt && k == VK_SPACE => {
                self.eaten = true;
                self.put(d, "\0")
            }
            None => Ok(()),
        }
    }
    fn roll(&mut self, d: &mut Desk<Self>, rows: f32) -> Result<()> {
        self.grid.scroll(&self.tabs[self.at].scr, rows, d.theme.motion.sink())?;
        self.print(d)
    }
}

/// A pasta que o Windows manda. De "C:\\" chega `C:"`, porque a barra escapa as aspas.
fn place(a: std::ffi::OsString) -> PathBuf {
    let s = a.to_string_lossy();
    let s = s.trim_end_matches('"');
    if s.ends_with(':') { format!("{s}\\").into() } else { s.into() }
}
impl Program for Term {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothTerm", name: "Terminal", folder: "Smooth Terminal", icon: '\u{E756}', size: (980.0, 620.0), min: (420.0, 260.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let shells = pty::shells();
        if shells.is_empty() {
            return Err(Error::new(windows::Win32::Foundation::E_FAIL, tr!("nenhum shell")));
        }
        let size = d.saved("letra").and_then(|v| v.parse().ok()).unwrap_or(14.0f32).clamp(8.0, 40.0);
        let usual = d.saved("shell").and_then(|v| shells.iter().position(|s| s.name == v)).unwrap_or(0);
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| "C:\\".into());
        let dir = std::env::args_os().nth(1).map(place).filter(|p| p.is_dir()).unwrap_or(home);
        let grid = Grid::new(&d.gfx, &d.front, &d.theme, d.k, size)?;
        let mut t = Term {
            shells,
            usual,
            tabs: vec![],
            at: 0,
            grid,
            dir,
            active: true,
            finding: false,
            typing: false,
            first: Field::default(),
            from: 0.0,
            marks: vec![],
            now: None,
            eaten: false,
            selecting: false,
            grip: None,
            unit: None,
            lines: false,
            double: None,
            told: None,
            paste: String::new(),
            leaving: false,
        };
        win::accept(d.hwnd);
        win::alt(true);
        t.fit(d)?;
        t.open(d, usual)?;
        Ok(t)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("letra", self.grid.size.to_string()), ("shell", self.shells[self.usual].name.into())]
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        let n = if self.leaving { 0 } else { self.tabs.iter().filter(|t| t.pty.as_ref().is_some_and(|p| p.busy())).count() };
        if n == 0 {
            return true;
        }
        let body = if n == 1 { tr!("Um programa ainda está rodando e vai ser encerrado.").to_string() } else { tr!("Em {} abas ainda há programas rodando, que vão ser encerrados.", n) };
        let _ = d.ask(tr!("Fechar o terminal?"), body, vec![Reply { text: tr!("Fechar"), tone: Tone::Red, act: Some(Act::Leave) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]);
        false
    }

    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let w = ui.size.0;
        let full = win::is_full();
        let mut y = if full { PAD } else { BAR };
        if !full {
            let mut x = ui.bar.right() - 34.0;
            for (g, tip, a, on) in [
                ('\u{E712}', tr!("Mais"), Act::More, false),
                ('\u{E721}', tr!("Procurar (Ctrl+Shift+F)"), Act::Find, self.finding),
                ('\u{E70D}', tr!("Abrir outro shell"), Act::Pick, false),
                ('\u{E710}', tr!("Nova aba (Ctrl+Shift+T)"), Act::New, false),
            ] {
                if x >= ui.bar.x - 2.0 {
                    ui.icon(p, rect(x, 11.0, 34.0, 34.0), g, on, tip, a);
                }
                x -= 36.0;
            }
            if self.tabs.len() > 1 {
                let each = self.each(w);
                for (i, t) in self.tabs.iter().enumerate() {
                    let r = rect(PAD + i as f32 * each, y, each - 4.0, 34.0);
                    let on = i == self.at;
                    p.fill(r, 10.0, if on { pal.raised } else { pal.well });
                    p.stroke(r, 10.0, 1.0, pal.line);
                    ui.hit(r, Act::Tab(i));
                    let close = each > 84.0 || on;
                    let room = r.w - if close { 40.0 } else { 14.0 };
                    p.text(&self.name(t), rect(r.x + 12.0, r.y, room - 4.0, r.h), style(12.5, if on { 600 } else { 450 }, if on { pal.text } else { pal.dim }, Align::Left));
                    if close {
                        let c = rect(r.right() - 29.0, r.y + 5.0, 24.0, 24.0);
                        if t.news {
                            p.circle(c.cx(), c.cy(), 3.5, pal.accent);
                        } else {
                            p.icon('\u{E8BB}', c, 8.0, pal.dim);
                        }
                        ui.round(c, 8.0, Act::Shut(i));
                    }
                }
                y += 40.0;
            }
        }
        if self.finding {
            let r = rect(PAD, y, (w - PAD * 2.0 - 190.0).clamp(120.0, 380.0), 36.0);
            self.from = ui.field(p, r, '\u{E721}', tr!("Procurar"), &self.first, self.typing, Act::First);
            let x = r.right() + 8.0;
            let n = self.marks.len();
            let s = match self.now {
                _ if self.first.is_empty() => String::new(),
                _ if n == 0 => "nada".into(),
                Some(i) => format!("{}/{n}", i + 1),
                None => n.to_string(),
            };
            p.text(&s, rect(x, y, 72.0, 36.0), style(12.0, 500, if n == 0 { pal.bad } else { pal.dim }, Align::Left));
            ui.icon(p, rect(x + 72.0, y + 1.0, 34.0, 34.0), '\u{E70E}', false, tr!("Anterior (Enter)"), Act::Prev);
            ui.icon(p, rect(x + 106.0, y + 1.0, 34.0, 34.0), '\u{E70D}', false, tr!("Próximo (Shift+Enter)"), Act::Next);
            ui.icon(p, rect(w - PAD - 34.0, y + 1.0, 34.0, 34.0), '\u{E8BB}', false, tr!("Fechar (Esc)"), Act::Hide);
        }
        let r = self.sheet(ui.size);
        p.fill(r, 14.0, pal.card.alpha(pal.card.a * 0.62));
        p.stroke(r, 14.0, 1.0, pal.line);
        ui.text(r, Act::Sheet);
    }

    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::New => self.open(d, self.usual),
            Act::Open(i) => self.open(d, i),
            Act::Pick => {
                let rows: Vec<Row<Act>> = self.shells.iter().enumerate().map(|(i, s)| Row::Item(Item { icon: if i == self.usual { '\u{E73E}' } else { ' ' }, text: s.name, keys: "", on: true, red: false, act: Act::Open(i) })).collect();
                d.menu((d.size.0 - 330.0, BAR - 6.0), &rows)
            }
            Act::Usual => {
                self.usual = self.tab().shell;
                d.store();
                d.say(tr!("As novas abas abrem com {}", self.shells[self.usual].name));
                Ok(())
            }
            Act::More => {
                let i = |icon, text, keys, on, act| Row::Item(Item { icon, text, keys, on, red: false, act });
                let usual = self.tab().shell == self.usual;
                d.menu((d.size.0 - 400.0, BAR - 6.0), &[
                    i('\u{E8A3}', tr!("Aumentar a letra"), "Ctrl +", true, Act::Zoom(1)),
                    i('\u{E71F}', tr!("Diminuir a letra"), "Ctrl −", true, Act::Zoom(-1)),
                    i('\u{E740}', tr!("Tela cheia"), "F11", true, Act::Full),
                    Row::Line,
                    i('\u{E894}', tr!("Limpar"), "Ctrl+Shift+K", true, Act::Clear),
                    i(if usual { '\u{E73E}' } else { ' ' }, tr!("Abrir sempre com este"), "", !usual, Act::Usual),
                ])
            }
            Act::Tab(i) => self.go(d, i),
            Act::Shut(i) => {
                if self.tabs[i].pty.as_ref().is_some_and(|p| p.busy()) {
                    return d.ask(tr!("Fechar a aba?"), tr!("O programa que está rodando nela vai ser encerrado."), vec![Reply { text: tr!("Fechar"), tone: Tone::Red, act: Some(Act::ShutNow(i)) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]);
                }
                self.shut(d, i)
            }
            Act::ShutNow(i) if i < self.tabs.len() => self.shut(d, i),
            Act::Find => {
                if let Some((a, b)) = self.tab().span().filter(|(a, b)| a.0 == b.0) {
                    self.first = Field::new(&grid::copy(&self.tab().scr, a, b));
                }
                (self.finding, self.typing) = (true, true);
                self.first.mark_all();
                self.search(d, None)?;
                self.show(d)
            }
            Act::Hide => self.hide(d),
            Act::Prev => self.step(d, true),
            Act::Next => self.step(d, false),
            Act::Copy => {
                let Some((a, b)) = self.tab().span() else { return Ok(()) };
                if ops::put_text(d.hwnd, &grid::copy(&self.tab().scr, a, b)).is_err() {
                    d.say(tr!("Outro programa está usando a área de transferência"));
                    return Ok(());
                }
                self.tabs[self.at].sel = None;
                self.grid.stale();
                d.say(tr!("Copiado"));
                self.print(d)
            }
            Act::Paste => {
                let Some(s) = ops::text() else { return Ok(()) };
                let s = s.trim_end_matches(['\r', '\n']).to_string();
                let n = s.lines().count();
                if n > 1 && !self.tab().scr.brackets {
                    self.paste = s;
                    return d.ask(tr!("Colar várias linhas?"), tr!("São {} linhas, e cada uma pode rodar assim que chegar ao terminal.", n), vec![Reply { text: tr!("Colar"), tone: Tone::Accent, act: Some(Act::PasteNow) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]);
                }
                self.pour(d, &s)
            }
            Act::PasteNow => {
                let s = std::mem::take(&mut self.paste);
                self.pour(d, &s)
            }
            Act::All => {
                let t = &mut self.tabs[self.at];
                let last = (0..t.scr.len()).rposition(|i| grid::vt_len(t.scr.line(i)) > 0).unwrap_or(0);
                t.sel = Some(((t.scr.gone, 0), (t.scr.gone + last, t.scr.cols)));
                self.grid.stale();
                self.print(d)
            }
            Act::Clear => {
                let t = &mut self.tabs[self.at];
                if t.scr.alt {
                    return Ok(());
                }
                t.scr.forget();
                t.sel = None;
                // O shell limpa a tela dele e escreve a linha de novo.
                t.send("\x0c");
                self.grid.change(&t.scr, 0.0)?;
                self.print(d)
            }
            Act::Zoom(by) => {
                let s = if by == 0 { 14.0 } else { (self.grid.size + by as f32).clamp(8.0, 40.0) };
                self.grid.set_size(s)?;
                self.show(d)?;
                d.say(tr!("Letra {}", s));
                Ok(())
            }
            Act::Full => {
                win::full(d.hwnd, !win::is_full());
                Ok(())
            }
            Act::Leave => {
                self.leaving = true;
                d.quit();
                Ok(())
            }
            Act::First | Act::Sheet | Act::ShutNow(_) => Ok(()),
        }
    }

    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        if a == Act::First {
            let to = d.gfx.shared.char_at(&self.first.string(), 13.0, 400, at.0 - self.from);
            let from = if self.selecting { let s = self.first.span(); if self.first.caret == s.0 { s.1 } else { s.0 } } else { to };
            self.first.mark(from, to);
            self.selecting = !end;
            self.typing = true;
            return self.show(d);
        }
        if a != Act::Sheet {
            return Ok(());
        }
        let spot = self.grid.at(&self.tab().scr, at.0, at.1, false);
        if !self.selecting && !end {
            self.selecting = true;
            if self.typing {
                self.typing = false;
                d.paint();
            }
            if let Some(t) = self.grid.thumb(&self.tab().scr).filter(|t| at.0 >= t.x - 5.0) {
                self.grip = Some(if at.1 >= t.y && at.1 <= t.bottom() { at.1 - t.y } else { t.h / 2.0 });
            } else if self.theirs() {
                self.told = Some(spot);
                self.tell(0, spot, true);
                return Ok(());
            } else if win::held(VK_CONTROL) {
                let (a, b) = grid::word(&self.tab().scr, spot);
                let s = grid::copy(&self.tab().scr, a, b);
                let s = s.trim_end_matches(['.', ':']);
                if s.starts_with("https://") || s.starts_with("http://") {
                    if !cfg!(debug_assertions) {
                        smooth_base::files::open(Path::new(s));
                    }
                    d.say(tr!("Abrindo no navegador"));
                }
                return Ok(());
            } else if self.double.take().is_some_and(|(t, p)| t.elapsed() < Duration::from_millis(450) && (p.0 - at.0).abs() + (p.1 - at.1).abs() < 8.0) {
                // Terceiro clique: a linha toda.
                self.unit = Some(((spot.0, 0), (spot.0, self.tab().scr.cols)));
                self.lines = true;
                self.tabs[self.at].sel = self.unit;
                return self.stretch(d, at);
            } else {
                let p = self.grid.at(&self.tab().scr, at.0, at.1, true);
                let t = &mut self.tabs[self.at];
                match &mut t.sel {
                    Some(s) if win::held(VK_SHIFT) => s.1 = p,
                    s => *s = Some((p, p)),
                }
                self.unit = None;
                self.grid.stale();
                return self.print(d);
            }
        }
        if self.told.is_some() {
            if end {
                self.tell(0, spot, false);
                (self.told, self.selecting) = (None, false);
            } else if self.told != Some(spot) && self.tab().scr.mouse == Mouse::Drag {
                self.told = Some(spot);
                self.tell(32, spot, true);
            }
            return Ok(());
        }
        if let Some(g) = self.grip {
            self.grid.drag_thumb(&self.tabs[self.at].scr, at.1, g)?;
            if end {
                (self.grip, self.selecting) = (None, false);
            }
            return self.print(d);
        }
        if end {
            (self.selecting, self.unit, self.lines) = (false, None, false);
            d.stop(SCROLL);
            return Ok(());
        }
        let v = self.grid.view;
        if at.1 < v.y || at.1 > v.bottom() { d.timer(SCROLL, 30) } else { d.stop(SCROLL) }
        self.stretch(d, at)
    }

    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let k = d.k;
        let dip = |x: i32, y: i32| (x as f32 / k, y as f32 / k);
        match e {
            Ev::Wake => self.hear(d),
            Ev::Key(c) => self.key(d, VIRTUAL_KEY(c)),
            Ev::Char(_) if std::mem::take(&mut self.eaten) => Ok(()),
            Ev::Char(c) if self.typing => {
                if c.is_control() || win::held(VK_CONTROL) && !win::held(VK_MENU) {
                    return Ok(());
                }
                self.first.insert(c.encode_utf8(&mut [0; 4]));
                self.search(d, None)?;
                self.step(d, true)
            }
            // O Windows troca estas duas: apagar uma letra é 7F, e a palavra é 08.
            Ev::Char('\u{8}') => self.put(d, "\x7f"),
            Ev::Char('\u{7f}') => self.put(d, "\x08"),
            Ev::Char(c) => self.put(d, c.encode_utf8(&mut [0; 4]).as_bytes()),
            Ev::Alt(c) if !self.typing => self.put(d, format!("\x1b{c}")),
            Ev::Double(x, y) => {
                let at = dip(x, y);
                if !self.grid.view.contains(at.0, at.1) {
                    self.first.mark_all();
                    d.paint();
                    return Ok(());
                }
                if self.theirs() || self.grid.thumb(&self.tab().scr).is_some_and(|t| at.0 >= t.x - 5.0) {
                    return self.drag(d, Act::Sheet, at, false);
                }
                let p = self.grid.at(&self.tab().scr, at.0, at.1, false);
                let w = grid::word(&self.tab().scr, p);
                self.tabs[self.at].sel = Some(w);
                (self.unit, self.lines, self.selecting) = (Some(w), false, true);
                self.double = Some((Instant::now(), at));
                self.stretch(d, at)
            }
            Ev::Right(x, y) | Ev::Middle(x, y) => {
                let at = dip(x, y);
                let middle = matches!(e, Ev::Middle(..));
                if self.grid.view.contains(at.0, at.1) {
                    if self.theirs() {
                        let p = self.grid.at(&self.tab().scr, at.0, at.1, false);
                        let b = if middle { 1 } else { 2 };
                        self.tell(b, p, true);
                        self.tell(b, p, false);
                    }
                } else if middle && self.tabs.len() > 1 && (BAR..BAR + 34.0).contains(&at.1) {
                    let i = ((at.0 - PAD) / self.each(d.size.0)).max(0.0) as usize;
                    if i < self.tabs.len() {
                        return self.act(d, Act::Shut(i));
                    }
                }
                Ok(())
            }
            Ev::Menu(x, y) => {
                let at = dip(x, y);
                if self.grid.view.contains(at.0, at.1) && !self.theirs() { self.context(d, at) } else { Ok(()) }
            }
            Ev::Wheel(n, x, y) => {
                let by = n as f32 / 120.0;
                if win::held(VK_CONTROL) {
                    return self.act(d, Act::Zoom(if by > 0.0 { 1 } else { -1 }));
                }
                let t = self.tab();
                if self.theirs() {
                    let at = dip(x, y);
                    let p = self.grid.at(&t.scr, at.0, at.1, false);
                    self.tell(if by > 0.0 { 64 } else { 65 }, p, true);
                    return Ok(());
                }
                if t.scr.alt {
                    // Um programa de tela cheia não tem histórico: a roda vira setas.
                    let s = code(if by > 0.0 { VK_UP } else { VK_DOWN }, false, false, false, t.scr.keys).unwrap_or_default();
                    t.send(s.repeat((by.abs() * 3.0).round().max(1.0) as usize));
                    return Ok(());
                }
                self.roll(d, -by * 3.0)
            }
            Ev::Timer(SCROLL) => {
                let (Some(at), v) = (d.mouse, self.grid.view) else { return Ok(()) };
                let by = if at.1 < v.y { at.1 - v.y } else { (at.1 - v.bottom()).max(0.0) };
                if by != 0.0 && self.selecting {
                    self.grid.scroll(&self.tabs[self.at].scr, by.signum() * (by.abs() / 20.0).ceil().min(6.0), None)?;
                    return self.stretch(d, at);
                }
                Ok(())
            }
            Ev::Active(on) => {
                self.active = on;
                if self.tab().scr.focus {
                    self.tab().send(if on { "\x1b[I" } else { "\x1b[O" });
                }
                self.grid.stale();
                self.print(d)
            }
            Ev::Drop => {
                let s: Vec<String> = win::dropped().iter().map(|p| quoted(p)).collect();
                self.pour(d, &s.join(" "))
            }
            _ => Ok(()),
        }
    }

    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            self.leave();
            let size = self.grid.size;
            self.grid = Grid::new(&d.gfx, &d.front, &d.theme, d.k, size)?;
            self.fit(d)?;
            let t = &self.tabs[self.at];
            self.grid.change(&t.scr, t.up)?;
        }
        self.show(d)
    }
}
impl Term {
    /// A largura de cada aba, com o vão.
    fn each(&self, w: f32) -> f32 {
        ((w - PAD * 2.0 + 4.0) / self.tabs.len() as f32).min(230.0)
    }
}

fn main() {
    // Quem abriu o terminal pode ter mandado ignorar Ctrl+C, e os programas daqui herdariam isso.
    unsafe {
        let _ = windows::Win32::System::Console::SetConsoleCtrlHandler(None, false);
    }
    shell::run::<Term>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn teclas_e_nomes() {
        let c = |k, ctrl, shift, app| code(k, ctrl, false, shift, app).unwrap();
        assert_eq!((c(VK_UP, false, false, false), c(VK_UP, false, false, true), c(VK_LEFT, true, false, true)), ("\x1b[A".into(), "\x1bOA".into(), "\x1b[1;5D".into()));
        assert_eq!((c(VK_DELETE, false, false, false), c(VK_F1, false, false, false), c(VK_F12, false, true, false), c(VK_TAB, false, true, false)), ("\x1b[3~".into(), "\x1bOP".into(), "\x1b[24;2~".into(), "\x1b[Z".into()));
        assert!(code(VK_A, true, false, false, false).is_none());
        assert_eq!(name("C:\\W\\cmd.exe - ping x", "Prompt"), "ping x");
        assert_eq!((name("C:\\W\\cmd.exe", "Prompt"), name(" ", "Prompt"), name("vim", "Prompt")), ("Prompt".into(), "Prompt".into(), "vim".into()));
        assert_eq!((quoted(Path::new("C:\\a b")), quoted(Path::new("C:\\ab"))), ("\"C:\\a b\"".into(), "C:\\ab".into()));
    }
}
