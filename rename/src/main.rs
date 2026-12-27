//! Troca o nome de vários arquivos de uma vez. Recebe os caminhos pela entrada, mostra como cada
//! um fica e devolve os nomes pela saída; quem troca, e sabe voltar atrás, é o Smooth Files.
#![windows_subsystem = "windows"]
mod names;

use smooth_base::tr;
use names::{plan, split, Case, How};
use smooth_base::field::{Did, Field};
use smooth_base::ops;
use smooth_base::shell::{self, About, Desk, Program, Tone, Ui, BAR, PAD};
use smooth_base::style;
use smooth_base::win::{self, Ev};
use smooth_compose::{Align, Painter};
use smooth_shapes::{rect, Rect};
use std::io::{Read, Write};
use std::path::PathBuf;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Way(usize),
    Field(usize),
    Case(usize),
    Exact,
    Go,
    Quit,
}
const FIND: usize = 0;
const BY: usize = 1;
const NAME: usize = 2;
const FROM: usize = 3;
const CASES: [Case; 3] = [Case::Low, Case::High, Case::Words];
const ROW: f32 = 46.0;
const TOP: f32 = BAR + 50.0;

struct Rename {
    files: Vec<(PathBuf, bool)>,
    way: usize,
    /// O que procurar, por que trocar, o nome novo e o primeiro número.
    fields: [Field; 4],
    at: usize,
    /// Onde o texto de cada campo começa na janela.
    left: [f32; 4],
    /// Marcando com o ponteiro.
    held: bool,
    exact: bool,
    case: usize,
    new: Vec<(String, Option<&'static str>)>,
}
impl Rename {
    fn count(&mut self) {
        let s = |i: usize| self.fields[i].string();
        let how = match self.way {
            0 => How::Swap { find: s(FIND), by: s(BY), exact: self.exact },
            1 => How::Fresh { name: s(NAME), from: s(FROM).parse().unwrap_or(1) },
            _ => How::Case(CASES[self.case]),
        };
        self.new = plan(&self.files, &how);
    }
    fn old(&self, i: usize) -> String {
        self.files[i].0.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
    /// Quantos mudam e quantos não podem.
    fn sums(&self) -> (usize, usize) {
        let n = (0..self.files.len()).filter(|i| self.new[*i].0 != self.old(*i)).count();
        (n, self.new.iter().filter(|n| n.1.is_some()).count())
    }
    fn send(&self, d: &mut Desk<Self>) {
        let (n, bad) = self.sums();
        if n == 0 || bad > 0 {
            return;
        }
        let all: Vec<&str> = self.new.iter().map(|n| n.0.as_str()).collect();
        let mut o = std::io::stdout();
        let _ = o.write_all(all.join("\n").as_bytes()).and_then(|_| o.flush());
        d.quit();
    }
    fn mine(&self) -> &'static [usize] {
        [&[FIND, BY][..], &[NAME, FROM], &[]][self.way]
    }
    fn focus(&mut self, i: usize) {
        if self.at != i {
            self.at = i;
            self.fields[i].mark_all();
        }
    }
    fn list(&self, (w, h): (f32, f32)) -> Rect {
        let y = TOP + if self.way == 0 { 108.0 } else { 74.0 };
        rect(PAD, y, w - PAD * 2.0, h - y - PAD - 40.0 - 12.0)
    }
}
impl Program for Rename {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothRename", name: "Renomear", folder: "Smooth Rename", icon: '\u{E8AC}', size: (600.0, 640.0), min: (460.0, 460.0) };
    fn new(_: &mut Desk<Self>) -> Result<Self> {
        let mut s = String::new();
        let _ = std::io::stdin().read_to_string(&mut s);
        let files: Vec<_> = s.lines().map(PathBuf::from).filter(|p| p.file_name().is_some()).map(|p| (p.is_dir(), p)).map(|(d, p)| (p, d)).collect();
        let mut fields: [Field; 4] = Default::default();
        fields[FROM] = Field::new("1");
        // O nome novo começa com o que o primeiro já tem, sem o número do fim.
        if let Some((p, d)) = files.first() {
            let n = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let stem = split(&n, *d).0.trim_end_matches(|c: char| c.is_ascii_digit() || " _-()".contains(c));
            fields[NAME] = Field::new(stem);
            fields[NAME].mark_all();
        }
        let mut r = Rename { files, way: 0, fields, at: FIND, left: [0.0; 4], held: false, exact: false, case: 0, new: vec![] };
        r.count();
        Ok(r)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, (w, h)) = (ui.pal, ui.size);
        ui.choice(p, rect(PAD, BAR + 4.0, w - PAD * 2.0, 36.0), &[(tr!("Trocar texto"), Act::Way(0)), (tr!("Nome novo"), Act::Way(1)), (tr!("Maiúsculas"), Act::Way(2))], self.way);
        let half = (w - PAD * 3.0) / 2.0;
        let (a, b) = (rect(PAD, TOP + 22.0, half, 38.0), rect(PAD * 2.0 + half, TOP + 22.0, half, 38.0));
        let label = |p: &Painter, r: Rect, s: &str| p.text(s, rect(r.x + 4.0, r.y - 20.0, r.w - 8.0, 16.0), style(12.0, 500, pal.dim, Align::Left));
        match self.way {
            0 => {
                label(p, a, tr!("Trocar"));
                label(p, b, tr!("Por"));
                self.left[FIND] = ui.field(p, a, '\u{E721}', tr!("Este texto"), &self.fields[FIND], self.at == FIND, Act::Field(FIND));
                self.left[BY] = ui.field(p, b, '\u{E8AC}', tr!("Nada: só tira"), &self.fields[BY], self.at == BY, Act::Field(BY));
                p.text(tr!("Maiúsculas e minúsculas contam"), rect(PAD + 4.0, TOP + 72.0, w - 100.0, 24.0), style(13.0, 450, pal.dim, Align::Left));
                ui.switch(p, w - PAD - 46.0, TOP + 72.0, self.exact, Act::Exact);
            }
            1 => {
                let n = 116.0;
                let (a, b) = (rect(PAD, a.y, w - PAD * 3.0 - n, 38.0), rect(w - PAD - n, a.y, n, 38.0));
                label(p, a, tr!("Nome. Onde houver ### entra o número"));
                label(p, b, tr!("Começar em"));
                self.left[NAME] = ui.field(p, a, '\u{E8AC}', tr!("Praia ###"), &self.fields[NAME], self.at == NAME, Act::Field(NAME));
                self.left[FROM] = ui.field(p, b, '\0', "1", &self.fields[FROM], self.at == FROM, Act::Field(FROM));
            }
            _ => ui.choice(p, rect(PAD, TOP + 22.0, w - PAD * 2.0, 38.0), &[(tr!("tudo minúsculo"), Act::Case(0)), (tr!("TUDO MAIÚSCULO"), Act::Case(1)), (tr!("Cada Palavra"), Act::Case(2))], self.case),
        }
        let l = self.list(ui.size);
        ui.card(p, l);
        let (n, bad) = self.sums();
        let foot = h - PAD - 40.0;
        let (s, col) = match (n, bad) {
            (_, 1..) => (if bad == 1 { tr!("1 nome não serve").into() } else { tr!("{} nomes não servem", bad) }, pal.warn),
            (0, _) => (tr!("{} itens, nenhum muda", self.files.len()), pal.dim),
            (1, _) => (tr!("1 nome muda").into(), pal.dim),
            _ => (tr!("{} nomes mudam", n), pal.dim),
        };
        p.text(&s, rect(PAD + 4.0, foot, w - 260.0, 40.0), style(13.0, 500, col, Align::Left));
        ui.button(p, rect(w - PAD - 230.0, foot, 106.0, 40.0), tr!("Cancelar"), Tone::Plain, Act::Quit);
        ui.button(p, rect(w - PAD - 116.0, foot, 116.0, 40.0), tr!("Renomear"), if n > 0 && bad == 0 { Tone::Accent } else { Tone::Plain }, Act::Go);
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        Some((self.list(size).inset(1.0, 1.0), self.files.len() as f32 * ROW + 12.0))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w) = (ui.pal, ui.size.0);
        for i in 0..self.files.len() {
            let r = rect(16.0, 6.0 + i as f32 * ROW, w - 36.0, ROW);
            let (old, (new, bad)) = (self.old(i), &self.new[i]);
            if i > 0 {
                p.fill(rect(r.x, r.y, r.w, 1.0), 0.0, pal.line);
            }
            if *new == old {
                p.text(&old, r, style(13.0, 450, pal.dim, Align::Left));
                continue;
            }
            p.text(&old, rect(r.x, r.y + 5.0, r.w, 17.0), style(11.5, 400, pal.faint, Align::Left));
            let why = if bad.is_some() { 190.0 } else { 0.0 };
            p.text(new, rect(r.x, r.y + 21.0, r.w - why, 20.0), style(13.5, 600, if bad.is_some() { pal.warn } else { pal.text }, Align::Left));
            if let Some(b) = bad {
                p.text(b, rect(r.right() - why, r.y + 21.0, why, 20.0), style(12.0, 500, pal.warn, Align::Right));
            }
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        let Act::Field(n) = a else { return Ok(()) };
        let f = &mut self.fields[n];
        let i = d.gfx.shared.char_at(&f.string(), 13.0, 400, at.0 - self.left[n]);
        if self.held {
            f.caret = i;
        } else {
            f.mark(i, i);
        }
        (self.at, self.held) = (n, !end);
        d.paint();
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Way(i) => {
                self.way = i;
                if let Some(f) = self.mine().first() {
                    self.at = *f;
                }
            }
            Act::Field(i) => self.focus(i),
            Act::Case(i) => self.case = i,
            Act::Exact => self.exact = !self.exact,
            Act::Go => self.send(d),
            Act::Quit => d.quit(),
        }
        self.count();
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let mine = self.mine();
        let fits = |i: usize, c: char| if i == FROM { c.is_ascii_digit() } else { ops::allowed(c) };
        match e {
            Ev::Char(c) if mine.contains(&self.at) && fits(self.at, c) && !(win::held(VK_CONTROL) && !win::held(VK_MENU)) => {
                // Um número comprido demais não é número.
                if self.at != FROM || self.fields[FROM].string().len() < 7 || !self.fields[FROM].marked().is_empty() {
                    self.fields[self.at].insert(&c.to_string());
                }
            }
            Ev::Double(..) => self.fields[self.at].mark_all(),
            Ev::Key(k) => {
                let (k, ctrl, shift) = (VIRTUAL_KEY(k), win::held(VK_CONTROL), win::held(VK_SHIFT));
                match k {
                    VK_ESCAPE => d.quit(),
                    VK_RETURN => self.send(d),
                    VK_TAB if ctrl => return self.act(d, Act::Way((self.way + if shift { 2 } else { 1 }) % 3)),
                    VK_TAB => {
                        if let Some(i) = mine.iter().find(|i| **i != self.at) {
                            self.focus(*i);
                        }
                    }
                    _ if !mine.contains(&self.at) => return Ok(()),
                    VK_V if ctrl => {
                        let t: String = ops::text().unwrap_or_default().chars().filter(|c| fits(self.at, *c)).take(200).collect();
                        self.fields[self.at].insert(&t);
                    }
                    VK_C | VK_X if ctrl => {
                        let t = self.fields[self.at].marked();
                        if !t.is_empty() && ops::put_text(d.hwnd, &t).is_ok() && k == VK_X {
                            self.fields[self.at].insert("");
                        }
                    }
                    _ => {
                        if self.fields[self.at].key(k, ctrl, shift) == Did::Nothing {
                            return Ok(());
                        }
                    }
                }
            }
            _ => return Ok(()),
        }
        self.count();
        d.paint();
        Ok(())
    }
}
fn main() {
    shell::run::<Rename>();
}
