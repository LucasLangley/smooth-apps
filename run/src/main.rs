//! A caixa Executar: abre programas, pastas, páginas e ferramentas do Windows pelo nome.
#![windows_subsystem = "windows"]
mod cmd;

use smooth_base::field::{Did, Field};
use smooth_base::files::plain;
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Tone, Ui, BAR};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, pick, style, tr};
use smooth_compose::{Align, Painter};
use smooth_shapes::{rect, Rect};
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Field,
    Go,
    Boss,
    Browse,
    Row(usize),
    Fill(usize),
    Forget(usize),
    ForgetAll,
}
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Past,
    Tool,
    /// Uma pasta ou um arquivo do caminho que está sendo escrito.
    Path,
}
struct Hint {
    kind: Kind,
    icon: char,
    name: String,
    text: String,
}
struct Run {
    field: Field,
    left: f32,
    held: bool,
    past: Vec<String>,
    hints: Vec<Hint>,
    /// O escolhido com as setas; sem nenhum, vale o que está escrito.
    at: Option<usize>,
    wrong: String,
}
const MOST: usize = 40;
const ROW: f32 = 44.0;
const TOP: f32 = BAR + 58.0;
const FOOT: f32 = 62.0;

impl Run {
    fn look(&mut self) {
        let s = self.field.string();
        let q = plain(s.trim());
        let past = |t: &String| Hint { kind: Kind::Past, icon: '\u{E81C}', name: t.clone(), text: t.clone() };
        self.at = None;
        self.hints = if q.is_empty() {
            self.past.iter().map(past).collect()
        } else {
            // Primeiro o que começa com o que foi escrito.
            let mut v: Vec<(u8, Hint)> = vec![];
            for t in &self.past {
                let p = plain(t);
                if p.contains(&q) && p != q {
                    v.push((if p.starts_with(&q) { 0 } else { 3 }, past(t)));
                }
            }
            for (name, text, icon) in cmd::TOOLS {
                let (n, c) = (plain(name()), plain(text));
                let rank = if c == q { 0 } else if n.starts_with(&q) || c.starts_with(&q) { 1 } else if n.split(' ').any(|w| w.starts_with(&q)) { 2 } else { continue };
                v.push((rank, Hint { kind: Kind::Tool, icon, name: name().into(), text: text.into() }));
            }
            v.sort_by_key(|x| x.0);
            let paths = cmd::complete(s.trim()).into_iter().map(|(t, dir)| {
                let n = t.trim_end_matches('\\').rsplit(['\\', '/']).next().unwrap_or_default().to_string();
                Hint { kind: Kind::Path, icon: if dir { '\u{E8B7}' } else { '\u{E8A5}' }, name: n, text: t }
            });
            paths.chain(v.into_iter().map(|x| x.1)).collect()
        };
    }
    fn note(&mut self, s: &str) {
        self.past.retain(|p| !p.eq_ignore_ascii_case(s));
        self.past.insert(0, s.into());
        self.past.truncate(MOST);
    }
    fn go(&mut self, d: &mut Desk<Self>, s: String, boss: bool) {
        let s = s.trim().to_string();
        if s.is_empty() {
            return;
        }
        match cmd::run(d.hwnd, &s, boss) {
            Ok(()) => {
                self.note(&s);
                d.store();
                d.quit();
            }
            Err(e) => {
                self.wrong = e;
                d.paint();
            }
        }
    }
    fn now(&self) -> String {
        self.at.and_then(|i| self.hints.get(i)).map_or_else(|| self.field.string(), |h| h.text.clone())
    }
    fn fill(&mut self, i: usize) {
        if let Some(h) = self.hints.get(i) {
            self.field = Field::new(&h.text);
            self.look();
        }
    }
    fn step(&mut self, d: &mut Desk<Self>, down: bool) {
        let n = self.hints.len();
        if n == 0 {
            return;
        }
        self.at = match (self.at, down) {
            (None, true) => Some(0),
            (None, false) => Some(n - 1),
            (Some(i), true) => Some((i + 1).min(n - 1)),
            (Some(0), false) => None,
            (Some(i), false) => Some(i - 1),
        };
        if let Some(i) = self.at {
            let (y, h, at) = (i as f32 * ROW, d.size.1 - TOP - FOOT, d.unrolled());
            if y < at {
                d.jump(y);
            } else if y + ROW + 8.0 > at + h {
                d.jump(y + ROW + 8.0 - h);
            }
        }
    }
}
impl Program for Run {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothRun", name: "Executar", folder: "Smooth Run", icon: '\u{E756}', size: (520.0, 440.0), min: (400.0, 300.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let mut past: Vec<String> = d.saved("historico").unwrap_or_default().split('\t').filter(|s| !s.is_empty()).map(str::to_string).collect();
        if cfg!(debug_assertions) {
            past = ["notepad", r"C:\Exemplo\projetos", "https://exemplo.com", "ping 192.0.2.1 -n 4"].map(str::to_string).to_vec();
        } else if d.saved("historico").is_none() {
            // Na primeira vez, o que a pessoa já usava na caixa do Windows.
            past = cmd::past();
        }
        let mut r = Run { field: Field::default(), left: 0.0, held: false, past, hints: vec![], at: None, wrong: String::new() };
        r.look();
        Ok(r)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, (w, h)) = (ui.pal, ui.size);
        self.left = ui.field(p, rect(16.0, BAR + 4.0, w - 32.0, 42.0), '\u{E756}', tr!("Programa, pasta, página ou comando"), &self.field, true, Act::Field);
        if self.hints.is_empty() && self.wrong.is_empty() {
            let s = if self.field.is_empty() { tr!("O que você abrir por aqui aparece nesta lista.") } else { tr!("Enter abre o que está escrito.") };
            p.text(s, rect(20.0, TOP, w - 40.0, h - TOP - FOOT), style(13.5, 450, pal.dim, Align::Center));
        }
        let y = h - 50.0;
        if !self.wrong.is_empty() {
            p.text(&self.wrong, rect(20.0, y - 32.0, w - 40.0, 24.0), style(13.0, 550, pal.warn, Align::Left));
        }
        let bw = (w - 32.0 - 20.0) / 3.0;
        ui.button(p, rect(16.0, y, bw, 38.0), tr!("Procurar…"), Tone::Plain, Act::Browse);
        ui.button(p, rect(26.0 + bw, y, bw, 38.0), tr!("Administrador"), Tone::Plain, Act::Boss);
        ui.button(p, rect(36.0 + bw * 2.0, y, bw, 38.0), tr!("Abrir"), Tone::Accent, Act::Go);
    }
    fn body(&mut self, (w, h): (f32, f32)) -> Option<(Rect, f32)> {
        let low = if self.wrong.is_empty() { 0.0 } else { 34.0 };
        Some((rect(8.0, TOP, w - 16.0, h - TOP - FOOT - low), self.hints.len() as f32 * ROW + 8.0))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w) = (ui.pal, ui.size.0);
        for (i, t) in self.hints.iter().enumerate() {
            let r = rect(8.0, i as f32 * ROW, w - 16.0, ROW - 2.0);
            if !p.sees(r) {
                continue;
            }
            if self.at == Some(i) {
                p.fill(r, 11.0, pal.accent.alpha(0.2));
            }
            ui.round(r, 11.0, Act::Row(i));
            p.icon(t.icon, rect(r.x + 12.0, r.y, 20.0, r.h), 16.0, if t.kind == Kind::Past { pal.dim } else { pal.accent });
            let tw = r.w - 60.0;
            if t.kind == Kind::Tool {
                let n = p.measure(&t.name, 14.0, 550).min(tw * 0.65);
                p.text(&t.name, rect(r.x + 46.0, r.y, n + 2.0, r.h), style(14.0, 550, pal.text, Align::Left));
                p.text(&t.text, rect(r.x + 46.0 + n + 14.0, r.y, tw - n - 14.0, r.h), style(12.5, 450, pal.faint, Align::Right));
            } else {
                p.text(&t.name, rect(r.x + 46.0, r.y, tw, r.h), style(14.0, 550, pal.text, Align::Left));
            }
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
            Act::Go => {
                let s = self.now();
                self.go(d, s, false);
            }
            Act::Boss => {
                let s = self.now();
                self.go(d, s, true);
            }
            Act::Row(i) => {
                // Uma pasta do caminho que está sendo escrito continua a escrita.
                if self.hints.get(i).is_some_and(|h| h.kind == Kind::Path && h.text.ends_with('\\')) {
                    self.fill(i);
                } else if let Some(h) = self.hints.get(i) {
                    let s = h.text.clone();
                    self.go(d, s, false);
                }
            }
            Act::Fill(i) => self.fill(i),
            Act::Forget(i) => {
                if let Some(h) = self.hints.get(i) {
                    let t = h.text.clone();
                    self.past.retain(|p| *p != t);
                    self.look();
                    d.store();
                }
            }
            Act::ForgetAll => {
                self.past.clear();
                self.look();
                d.store();
            }
            Act::Browse => d.modal(|h| pick::open(h, &[(tr!("Programas"), "*.exe;*.com;*.bat;*.cmd;*.lnk"), (tr!("Todos os arquivos"), "*.*")]), |s: &mut Self, d, v: Vec<std::path::PathBuf>| {
                if let Some(p) = v.first() {
                    let t = p.to_string_lossy();
                    s.field = Field::new(&if t.contains(' ') { format!("\"{t}\"") } else { t.into_owned() });
                    s.look();
                    d.paint();
                }
                Ok(())
            }),
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        let was = self.field.string();
        match e {
            Ev::Char(c) if !c.is_control() && !(ctrl && !win::held(VK_MENU)) => self.field.insert(&c.to_string()),
            Ev::Double(..) => self.field.mark_all(),
            Ev::Menu(x, y) => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                let i = ((at.1 - TOP + d.unrolled()) / ROW) as usize;
                let on = at.1 >= TOP && at.1 < d.size.1 - FOOT && i < self.hints.len();
                let item = |icon, text, on, red, act| Row::Item(Item { icon, text, keys: "", on, red, act });
                let mut v = vec![];
                if on {
                    v = vec![item('\u{E8E5}', tr!("Abrir"), true, false, Act::Row(i)), item('\u{E70F}', tr!("Escrever na caixa"), true, false, Act::Fill(i))];
                    if self.hints[i].kind == Kind::Past {
                        v.push(item('\u{E711}', tr!("Esquecer este"), true, false, Act::Forget(i)));
                    }
                    v.push(Row::Line);
                }
                v.push(item('\u{E74D}', tr!("Esquecer todos"), !self.past.is_empty(), true, Act::ForgetAll));
                return d.menu(at, &v);
            }
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                match k {
                    VK_RETURN => return self.act(d, if ctrl && shift { Act::Boss } else { Act::Go }),
                    VK_ESCAPE if self.at.is_some() => self.at = None,
                    VK_ESCAPE => {
                        d.quit();
                        return Ok(());
                    }
                    VK_UP | VK_DOWN => self.step(d, k == VK_DOWN),
                    VK_TAB => {
                        // Completa com o escolhido, ou com o primeiro do caminho.
                        let i = self.at.or_else(|| self.hints.iter().position(|h| h.kind == Kind::Path)).or(if self.hints.is_empty() { None } else { Some(0) });
                        if let Some(i) = i {
                            self.fill(i);
                        }
                    }
                    VK_DELETE if self.at.is_some_and(|i| self.hints[i].kind == Kind::Past) => return self.act(d, Act::Forget(self.at.unwrap())),
                    VK_V if ctrl => {
                        let t = ops::text().unwrap_or_default();
                        let t: String = t.lines().next().unwrap_or_default().chars().filter(|c| !c.is_control()).take(2000).collect();
                        self.field.insert(&t);
                    }
                    VK_C | VK_X if ctrl => {
                        let t = self.field.marked();
                        if !t.is_empty() && ops::put_text(d.hwnd, &t).is_ok() && k == VK_X {
                            self.field.insert("");
                        }
                    }
                    _ => {
                        if matches!(self.field.key(k, ctrl, shift), Did::Nothing) {
                            return Ok(());
                        }
                    }
                }
            }
            _ => return Ok(()),
        }
        if self.field.string() != was {
            self.wrong.clear();
            self.look();
            d.jump(0.0);
        }
        d.paint();
        Ok(())
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("historico", self.past.join("\t"))]
    }
}
fn main() {
    shell::run::<Run>();
}
