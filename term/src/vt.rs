//! A tela de um terminal: recebe o que os programas escrevem, com as ordens de cor e de cursor no
//! meio, e guarda o que está em cada quadrado.
use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Ink {
    #[default]
    Plain,
    Pal(u8),
    Rgb(u8, u8, u8),
}
pub const BOLD: u16 = 1;
pub const DIM: u16 = 2;
pub const UNDER: u16 = 8;
pub const SWAP: u16 = 16;
pub const HIDE: u16 = 32;
pub const STRIKE: u16 = 64;
/// Ocupa dois quadrados; o segundo é `TAIL`.
pub const WIDE: u16 = 128;
pub const TAIL: u16 = 256;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cell {
    pub c: char,
    pub fg: Ink,
    pub bg: Ink,
    pub how: u16,
}
pub const BLANK: Cell = Cell { c: ' ', fg: Ink::Plain, bg: Ink::Plain, how: 0 };

#[derive(Clone, Default, Debug)]
pub struct Line {
    /// O que falta até o fim da linha está em branco.
    pub cells: Vec<Cell>,
    /// Continua na linha de baixo.
    pub wraps: bool,
}
impl Line {
    fn set(&mut self, x: usize, c: Cell) {
        if self.cells.len() <= x {
            self.cells.resize(x + 1, BLANK);
        }
        self.cells[x] = c;
    }
    pub fn at(&self, x: usize) -> Cell {
        self.cells.get(x).copied().unwrap_or(BLANK)
    }
    fn trim(&mut self) {
        while self.cells.last() == Some(&BLANK) {
            self.cells.pop();
        }
    }
    pub fn text(&self, from: usize, to: usize) -> String {
        self.cells.iter().take(to).skip(from).filter(|c| c.how & TAIL == 0).map(|c| c.c).collect()
    }
}

#[derive(Clone, Copy, Default)]
struct Pen {
    x: usize,
    y: usize,
    fg: Ink,
    bg: Ink,
    how: u16,
    /// Escreveu no último quadrado: a próxima letra desce.
    full: bool,
    lines: bool,
}
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Mouse {
    #[default]
    Off,
    Press,
    Drag,
}
#[derive(Default)]
struct Buf {
    lines: VecDeque<Line>,
    pen: Pen,
    kept: Pen,
}
#[derive(Default)]
enum State {
    #[default]
    Text,
    Esc,
    /// Depois de `ESC (` e parecidos: falta uma letra.
    Set(char),
    Csi(String),
    Osc(String),
    /// Uma mensagem que não interessa, até o fim dela.
    Skip,
}
pub struct Screen {
    pub cols: usize,
    pub rows: usize,
    buf: Buf,
    /// A outra tela, enquanto um programa de tela cheia usa a dele.
    other: Buf,
    pub alt: bool,
    top: usize,
    bottom: usize,
    state: State,
    /// ESC dentro de uma mensagem: pode ser o fim dela.
    ending: bool,
    bytes: Vec<u8>,
    last: char,
    pub title: String,
    /// A pasta, quando o programa conta.
    pub dir: String,
    pub shown: bool,
    /// O programa pediu o cursor em bloco.
    pub block: bool,
    /// As setas mandam outro código.
    pub keys: bool,
    pub brackets: bool,
    pub focus: bool,
    pub mouse: Mouse,
    pub sgr: bool,
    wrap: bool,
    insert: bool,
    origin: bool,
    tabs: Vec<bool>,
    /// Quantas linhas já saíram do começo do histórico.
    pub gone: usize,
    /// O que responder ao programa.
    pub reply: Vec<u8>,
    pub rang: bool,
}
const HISTORY: usize = 10_000;

/// Quantos quadrados a letra ocupa.
pub fn width(c: char) -> usize {
    match c as u32 {
        0..=0x1f | 0x7f..=0x9f => 0,
        0x300..=0x36f | 0x200b..=0x200f | 0x2060 | 0x20d0..=0x20ff | 0xfe00..=0xfe0f | 0xfeff | 0x1f3fb..=0x1f3ff | 0xe0000..=0xe01ff => 0,
        0x1100..=0x115f | 0x231a..=0x231b | 0x23e9..=0x23ec | 0x23f0 | 0x23f3 | 0x25fd..=0x25fe | 0x2614..=0x2615 | 0x2648..=0x2653 => 2,
        0x267f | 0x2693 | 0x26a1 | 0x26aa..=0x26ab | 0x26bd..=0x26be | 0x26c4..=0x26c5 | 0x26ce | 0x26d4 | 0x26ea | 0x26f2..=0x26f3 | 0x26f5 | 0x26fa | 0x26fd => 2,
        0x2705 | 0x270a..=0x270b | 0x2728 | 0x274c | 0x274e | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27b0 | 0x27bf | 0x2b1b..=0x2b1c | 0x2b50 | 0x2b55 => 2,
        0x2e80..=0x303e | 0x3041..=0xa4cf | 0xa960..=0xa97f | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe6f | 0xff00..=0xff60 | 0xffe0..=0xffe6 => 2,
        0x1f004 | 0x1f0cf | 0x1f18e | 0x1f191..=0x1f19a | 0x1f200..=0x1f320 | 0x1f32d..=0x1f335 | 0x1f337..=0x1f37c | 0x1f37e..=0x1f393 | 0x1f3a0..=0x1f3ca => 2,
        0x1f3cf..=0x1f3d3 | 0x1f3e0..=0x1f3f0 | 0x1f3f4 | 0x1f3f8..=0x1f43e | 0x1f440 | 0x1f442..=0x1f4fc | 0x1f4ff..=0x1f53d | 0x1f54b..=0x1f54e | 0x1f550..=0x1f567 => 2,
        0x1f57a | 0x1f595..=0x1f596 | 0x1f5a4 | 0x1f5fb..=0x1f64f | 0x1f680..=0x1f6c5 | 0x1f6cc | 0x1f6d0..=0x1f6d2 | 0x1f6d5..=0x1f6d7 | 0x1f6dc..=0x1f6df | 0x1f6eb..=0x1f6ec | 0x1f6f4..=0x1f6fc => 2,
        0x1f7e0..=0x1f7eb | 0x1f90c..=0x1f93a | 0x1f93c..=0x1f945 | 0x1f947..=0x1f9ff | 0x1fa70..=0x1faff | 0x20000..=0x3fffd => 2,
        _ => 1,
    }
}

impl Screen {
    pub fn new(cols: usize, rows: usize) -> Screen {
        let full = |n| Buf { lines: (0..n).map(|_| Line::default()).collect(), ..Default::default() };
        Screen {
            cols,
            rows,
            buf: full(rows),
            other: full(rows),
            alt: false,
            top: 0,
            bottom: rows - 1,
            state: State::Text,
            ending: false,
            bytes: vec![],
            last: ' ',
            title: String::new(),
            dir: String::new(),
            shown: true,
            block: false,
            keys: false,
            brackets: false,
            focus: false,
            mouse: Mouse::Off,
            sgr: false,
            wrap: true,
            insert: false,
            origin: false,
            tabs: (0..1000).map(|i| i % 8 == 0).collect(),
            gone: 0,
            reply: vec![],
            rang: false,
        }
    }
    /// Tudo o que há, com o histórico antes da tela.
    pub fn len(&self) -> usize {
        self.buf.lines.len()
    }
    pub fn line(&self, i: usize) -> &Line {
        &self.buf.lines[i]
    }
    /// Coluna e linha do cursor, contando o histórico.
    pub fn cursor(&self) -> (usize, usize) {
        (self.buf.pen.x.min(self.cols - 1), self.len() - self.rows + self.buf.pen.y)
    }
    fn row(&mut self, y: usize) -> &mut Line {
        let i = self.buf.lines.len() - self.rows + y;
        &mut self.buf.lines[i]
    }
    fn empty(&self) -> Cell {
        Cell { bg: self.buf.pen.bg, ..BLANK }
    }
    fn blank(&self) -> Line {
        let e = self.empty();
        Line { cells: if e == BLANK { vec![] } else { vec![e; self.cols] }, wraps: false }
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        let fit = |b: &mut Buf, was: usize, alt: bool| {
            if rows < was {
                let mut over = was - rows;
                // Primeiro somem as linhas vazias de baixo do cursor; o resto sobe para o histórico.
                while over > 0 && b.pen.y + 1 < was && b.lines.back().is_some_and(|l| l.cells.iter().all(|c| *c == BLANK)) && b.pen.y < rows + over - 1 {
                    b.lines.pop_back();
                    over -= 1;
                }
                b.pen.y = b.pen.y.saturating_sub(over);
                if alt {
                    b.lines.drain(..over);
                }
            } else {
                (was..rows).for_each(|_| b.lines.push_back(Line::default()));
            }
            b.pen.y = b.pen.y.min(rows - 1);
            b.pen.x = b.pen.x.min(cols - 1);
            b.pen.full = false;
            b.kept.x = b.kept.x.min(cols - 1);
            b.kept.y = b.kept.y.min(rows - 1);
        };
        let was = self.rows;
        fit(&mut self.buf, was, self.alt);
        fit(&mut self.other, was, !self.alt);
        (self.cols, self.rows, self.top, self.bottom) = (cols, rows, 0, rows - 1);
    }
    /// Esquece o histórico, e fica só a tela.
    pub fn forget(&mut self) {
        let n = self.buf.lines.len() - self.rows;
        self.buf.lines.drain(..n);
        self.gone += n;
    }

    pub fn feed(&mut self, b: &[u8]) {
        self.bytes.extend_from_slice(b);
        let all = std::mem::take(&mut self.bytes);
        let mut rest = &all[..];
        loop {
            match std::str::from_utf8(rest) {
                Ok(s) => {
                    s.chars().for_each(|c| self.put(c));
                    return;
                }
                Err(e) => {
                    let (good, bad) = rest.split_at(e.valid_up_to());
                    // Já se sabe que é texto.
                    String::from_utf8_lossy(good).chars().for_each(|c| self.put(c));
                    match e.error_len() {
                        Some(n) => {
                            self.put('\u{fffd}');
                            rest = &bad[n..];
                        }
                        // Falta o resto de uma letra: vem na próxima.
                        None => {
                            self.bytes = bad.to_vec();
                            return;
                        }
                    }
                }
            }
        }
    }
    fn put(&mut self, c: char) {
        match std::mem::take(&mut self.state) {
            State::Text => match c {
                '\u{1b}' => self.state = State::Esc,
                c if (c as u32) < 32 || c == '\u{7f}' => self.control(c),
                '\u{9b}' => self.state = State::Csi(String::new()),
                c => self.write(c),
            },
            State::Esc => self.escape(c),
            State::Set(k) => {
                if k == '(' {
                    self.buf.pen.lines = c == '0';
                }
                if k == '#' && c == '8' {
                    let (w, h) = (self.cols, self.rows);
                    (0..h).for_each(|y| self.row(y).cells = vec![Cell { c: 'E', ..BLANK }; w]);
                }
            }
            State::Csi(mut s) => match c {
                '\u{1b}' => self.state = State::Esc,
                '\u{18}' | '\u{1a}' => {}
                '\u{40}'..='\u{7e}' => self.order(&s, c),
                c if (c as u32) < 32 => {
                    self.control(c);
                    self.state = State::Csi(s);
                }
                c => {
                    if s.len() < 256 {
                        s.push(c);
                    }
                    self.state = State::Csi(s);
                }
            },
            State::Osc(mut s) => {
                if c == '\u{7}' || c == '\u{9c}' || self.ending && c == '\\' {
                    self.ending = false;
                    self.told(&s);
                } else if self.ending {
                    self.ending = false;
                    self.escape(c);
                } else {
                    if c == '\u{1b}' {
                        self.ending = true;
                    } else if s.len() < 4096 {
                        s.push(c);
                    }
                    self.state = State::Osc(s);
                }
            }
            State::Skip => {
                if c == '\u{7}' || c == '\u{9c}' || self.ending && c == '\\' {
                    self.ending = false;
                } else {
                    self.ending = c == '\u{1b}';
                    self.state = State::Skip;
                }
            }
        }
    }
    fn control(&mut self, c: char) {
        match c {
            '\u{7}' => self.rang = true,
            '\u{8}' => {
                self.buf.pen.x = self.buf.pen.x.min(self.cols - 1).saturating_sub(1);
                self.buf.pen.full = false;
            }
            '\t' => self.tab(1),
            '\n' | '\u{b}' | '\u{c}' => self.down(),
            '\r' => (self.buf.pen.x, self.buf.pen.full) = (0, false),
            _ => {}
        }
    }
    fn tab(&mut self, n: usize) {
        for _ in 0..n {
            let x = self.buf.pen.x;
            self.buf.pen.x = (x + 1..self.cols).find(|i| self.tabs.get(*i) == Some(&true)).unwrap_or(self.cols - 1);
        }
    }
    fn down(&mut self) {
        self.buf.pen.full = false;
        if self.buf.pen.y == self.bottom {
            self.scroll(1);
        } else if self.buf.pen.y + 1 < self.rows {
            self.buf.pen.y += 1;
        }
    }
    /// A parte que rola sobe `n` linhas; o que sai por cima vai para o histórico.
    fn scroll(&mut self, n: usize) {
        for _ in 0..n.min(self.rows * 2) {
            let base = self.buf.lines.len() - self.rows;
            let new = self.blank();
            if self.top == 0 && !self.alt {
                self.buf.lines[base].trim();
                self.buf.lines.insert(base + self.bottom + 1, new);
                if self.buf.lines.len() > self.rows + HISTORY {
                    self.buf.lines.pop_front();
                    self.gone += 1;
                }
            } else {
                self.buf.lines.remove(base + self.top);
                self.buf.lines.insert(base + self.bottom, new);
            }
        }
    }
    fn unscroll(&mut self, from: usize, n: usize) {
        for _ in 0..n.min(self.rows) {
            let base = self.buf.lines.len() - self.rows;
            let new = self.blank();
            self.buf.lines.remove(base + self.bottom);
            self.buf.lines.insert(base + from, new);
        }
    }
    fn write(&mut self, c: char) {
        let c = if self.buf.pen.lines { drawn(c) } else { c };
        let w = width(c).min(self.cols);
        if w == 0 {
            return;
        }
        self.last = c;
        let (wrap, cols) = (self.wrap, self.cols);
        if self.buf.pen.full || self.buf.pen.x + w > cols {
            if wrap {
                let y = self.buf.pen.y;
                self.row(y).wraps = true;
                self.down();
                self.buf.pen.x = 0;
            } else {
                self.buf.pen.x = cols - w;
            }
            self.buf.pen.full = false;
        }
        let p = self.buf.pen;
        let insert = self.insert;
        let l = self.row(p.y);
        if insert && l.cells.len() > p.x {
            (0..w).for_each(|_| l.cells.insert(p.x, BLANK));
            l.cells.truncate(cols);
        }
        // Escrever em metade de uma letra larga apaga a outra metade.
        if l.at(p.x).how & TAIL != 0 && p.x > 0 {
            l.set(p.x - 1, BLANK);
        }
        if l.at(p.x + w - 1).how & WIDE != 0 {
            l.set(p.x + w, BLANK);
        }
        let cell = Cell { c, fg: p.fg, bg: p.bg, how: p.how | if w == 2 { WIDE } else { 0 } };
        l.set(p.x, cell);
        if w == 2 {
            l.set(p.x + 1, Cell { c: ' ', how: p.how | TAIL, ..cell });
        }
        if p.x + w == cols {
            l.wraps = false;
            self.buf.pen.x = cols - 1;
            self.buf.pen.full = true;
        } else {
            self.buf.pen.x = p.x + w;
        }
    }
    fn escape(&mut self, c: char) {
        match c {
            '[' => self.state = State::Csi(String::new()),
            ']' => self.state = State::Osc(String::new()),
            'P' | 'X' | '^' | '_' => self.state = State::Skip,
            '(' | ')' | '*' | '+' | '#' | '%' | ' ' => self.state = State::Set(c),
            '7' => self.buf.kept = self.buf.pen,
            '8' => self.buf.pen = self.buf.kept,
            'D' => self.down(),
            'E' => {
                self.down();
                self.buf.pen.x = 0;
            }
            'M' => {
                self.buf.pen.full = false;
                if self.buf.pen.y == self.top {
                    self.unscroll(self.top, 1);
                } else {
                    self.buf.pen.y = self.buf.pen.y.saturating_sub(1);
                }
            }
            'H' => {
                let x = self.buf.pen.x;
                if let Some(t) = self.tabs.get_mut(x) {
                    *t = true;
                }
            }
            'c' => {
                let (gone, cols, rows) = (self.gone + self.len(), self.cols, self.rows);
                *self = Screen { gone, title: std::mem::take(&mut self.title), dir: std::mem::take(&mut self.dir), ..Screen::new(cols, rows) };
            }
            '\u{1b}' => self.state = State::Esc,
            _ => {}
        }
    }
    fn told(&mut self, s: &str) {
        let (n, v) = s.split_once(';').unwrap_or((s, ""));
        let clean = |s: &str| s.chars().filter(|c| !c.is_control()).take(300).collect::<String>();
        match n {
            "0" | "2" => self.title = clean(v),
            "9" => {
                if let Some(d) = v.strip_prefix("9;") {
                    self.dir = clean(d.trim_matches('"'));
                }
            }
            _ => {}
        }
    }
    fn order(&mut self, s: &str, c: char) {
        let mark = s.chars().next().filter(|c| "?>=<".contains(*c));
        let s = if mark.is_some() { &s[1..] } else { s };
        let end = s.find(|c: char| (' '..='/').contains(&c)).unwrap_or(s.len());
        let (s, mid) = s.split_at(end);
        let v: Vec<Option<usize>> = s.split(';').map(|x| x.split(':').next().unwrap_or("").parse().ok()).collect();
        let raw = |i: usize| v.get(i).copied().flatten().unwrap_or(0);
        // Zero e nada querem dizer um.
        let n = |i: usize| raw(i).clamp(1, 9999);
        let (cols, rows) = (self.cols, self.rows);
        match (mark, mid, c) {
            (Some('?'), "", 'h' | 'l') => v.iter().flatten().for_each(|m| self.mode(*m, c == 'h')),
            (None, "", 'h' | 'l') if raw(0) == 4 => self.insert = c == 'h',
            (None, "", 'm') => self.paint(s),
            (None, " ", 'q') => self.block = matches!(raw(0), 1 | 2),
            (None, "!", 'p') => {
                (self.top, self.bottom, self.shown, self.origin, self.insert, self.wrap, self.keys) = (0, rows - 1, true, false, false, true, false);
                self.buf.pen = Pen { x: self.buf.pen.x, y: self.buf.pen.y, ..Default::default() };
            }
            (None, "", 'c') if raw(0) == 0 => self.reply.extend(b"\x1b[?62;22c"),
            (Some('>'), "", 'c') => self.reply.extend(b"\x1b[>0;10;1c"),
            (None, "", 'n') => match raw(0) {
                5 => self.reply.extend(b"\x1b[0n"),
                6 => {
                    let p = self.buf.pen;
                    self.reply.extend(format!("\x1b[{};{}R", p.y + 1 - if self.origin { self.top.min(p.y) } else { 0 }, p.x + 1).bytes());
                }
                _ => {}
            },
            (None, "", _) => {
                let p = &mut self.buf.pen;
                if !"bmr".contains(c) {
                    p.full = false;
                }
                let (first, last) = if self.origin { (self.top, self.bottom) } else { (0, rows - 1) };
                match c {
                    'A' => p.y = p.y.saturating_sub(n(0)).max(if p.y >= self.top { self.top } else { 0 }),
                    'B' | 'e' => p.y = (p.y + n(0)).min(if p.y <= self.bottom { self.bottom } else { rows - 1 }),
                    'C' | 'a' => p.x = (p.x + n(0)).min(cols - 1),
                    'D' => p.x = p.x.saturating_sub(n(0)),
                    'E' => (p.x, p.y) = (0, (p.y + n(0)).min(rows - 1)),
                    'F' => (p.x, p.y) = (0, p.y.saturating_sub(n(0))),
                    'G' | '`' => p.x = (n(0) - 1).min(cols - 1),
                    'd' => p.y = (first + n(0) - 1).min(last),
                    'H' | 'f' => (p.y, p.x) = ((first + n(0) - 1).min(last), (n(1) - 1).min(cols - 1)),
                    'I' => self.tab(n(0).min(cols)),
                    'Z' => {
                        for _ in 0..n(0).min(cols) {
                            p.x = (0..p.x).rev().find(|i| self.tabs.get(*i) == Some(&true)).unwrap_or(0);
                        }
                    }
                    'g' => match raw(0) {
                        0 => {
                            if let Some(t) = self.tabs.get_mut(p.x) {
                                *t = false;
                            }
                        }
                        _ => self.tabs.fill(false),
                    },
                    'J' => {
                        let y = p.y;
                        match raw(0) {
                            0 => {
                                self.rub(0);
                                (y + 1..rows).for_each(|y| *self.row(y) = self.blank());
                            }
                            1 => {
                                self.rub(1);
                                (0..y).for_each(|y| *self.row(y) = self.blank());
                            }
                            2 => (0..rows).for_each(|y| *self.row(y) = self.blank()),
                            3 => self.forget(),
                            _ => {}
                        }
                    }
                    'K' => self.rub(raw(0)),
                    'X' => {
                        let (x, y, e) = (p.x, p.y, self.empty());
                        (x..(x + n(0)).min(cols)).for_each(|x| self.row(y).set(x, e));
                    }
                    'P' => {
                        let (x, y, e) = (p.x, p.y, self.empty());
                        let l = self.row(y);
                        let to = (x + n(0)).min(l.cells.len());
                        if x < to {
                            l.cells.drain(x..to);
                            if e != BLANK {
                                l.cells.resize(cols, e);
                            }
                        }
                    }
                    '@' => {
                        let (x, y, e) = (p.x, p.y, self.empty());
                        let l = self.row(y);
                        if x < l.cells.len() {
                            (0..n(0).min(cols)).for_each(|_| l.cells.insert(x, e));
                            l.cells.truncate(cols);
                        }
                    }
                    'L' | 'M' if (self.top..=self.bottom).contains(&p.y) => {
                        let y = p.y;
                        p.x = 0;
                        if c == 'L' {
                            self.unscroll(y, n(0));
                        } else {
                            for _ in 0..n(0).min(rows) {
                                let base = self.buf.lines.len() - rows;
                                let new = self.blank();
                                self.buf.lines.remove(base + y);
                                self.buf.lines.insert(base + self.bottom, new);
                            }
                        }
                    }
                    'S' => self.scroll(n(0)),
                    'T' => self.unscroll(self.top, n(0)),
                    'b' => {
                        let l = self.last;
                        (0..n(0).min(cols * rows)).for_each(|_| self.write(l));
                    }
                    'r' => {
                        let (a, b) = (n(0) - 1, if raw(1) == 0 { rows } else { raw(1) }.min(rows) - 1);
                        if a < b {
                            (self.top, self.bottom) = (a, b);
                            (p.x, p.full) = (0, false);
                            p.y = if self.origin { a } else { 0 };
                        }
                    }
                    's' => self.buf.kept = self.buf.pen,
                    'u' => self.buf.pen = self.buf.kept,
                    't' if raw(0) == 18 => self.reply.extend(format!("\x1b[8;{rows};{cols}t").bytes()),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    /// Apaga na linha: daqui ao fim, do começo até aqui, ou toda.
    fn rub(&mut self, how: usize) {
        let (p, e, cols) = (self.buf.pen, self.empty(), self.cols);
        let l = self.row(p.y);
        match how {
            0 => {
                l.cells.truncate(p.x);
                l.wraps = false;
                if e != BLANK {
                    if l.cells.len() < p.x {
                        l.cells.resize(p.x, BLANK);
                    }
                    l.cells.resize(cols, e);
                }
            }
            1 => (0..=p.x.min(cols - 1)).for_each(|x| l.set(x, e)),
            2 => {
                l.cells = if e == BLANK { vec![] } else { vec![e; cols] };
                l.wraps = false;
            }
            _ => {}
        }
    }
    fn mode(&mut self, m: usize, on: bool) {
        match m {
            1 => self.keys = on,
            6 => {
                self.origin = on;
                (self.buf.pen.x, self.buf.pen.y) = (0, if on { self.top } else { 0 });
            }
            7 => self.wrap = on,
            25 => self.shown = on,
            1000 => self.mouse = if on { Mouse::Press } else { Mouse::Off },
            1002 | 1003 => self.mouse = if on { Mouse::Drag } else { Mouse::Off },
            1004 => self.focus = on,
            1006 => self.sgr = on,
            2004 => self.brackets = on,
            47 | 1047 | 1049 if on != self.alt => {
                if m == 1049 && on {
                    self.buf.kept = self.buf.pen;
                }
                std::mem::swap(&mut self.buf, &mut self.other);
                self.alt = on;
                (self.top, self.bottom) = (0, self.rows - 1);
                if on {
                    let pen = self.other.pen;
                    self.buf = Buf { lines: (0..self.rows).map(|_| Line::default()).collect(), pen, kept: Pen::default() };
                } else if m == 1049 {
                    self.buf.pen = self.buf.kept;
                }
            }
            _ => {}
        }
    }
    fn paint(&mut self, s: &str) {
        let p = &mut self.buf.pen;
        let mut it = s.split(';');
        while let Some(x) = it.next() {
            // "38:2::r:g:b" e "38;2;r;g;b" dizem a mesma coisa.
            let mut sub = x.split(':');
            let n: u16 = sub.next().unwrap_or("").parse().unwrap_or(0);
            let more: Vec<&str> = sub.collect();
            match n {
                0 => (p.fg, p.bg, p.how) = (Ink::Plain, Ink::Plain, 0),
                1 => p.how |= BOLD,
                2 => p.how |= DIM,
                4 if more.first() == Some(&"0") => p.how &= !UNDER,
                4 | 21 => p.how |= UNDER,
                7 => p.how |= SWAP,
                8 => p.how |= HIDE,
                9 => p.how |= STRIKE,
                22 => p.how &= !(BOLD | DIM),
                24 => p.how &= !UNDER,
                27 => p.how &= !SWAP,
                28 => p.how &= !HIDE,
                29 => p.how &= !STRIKE,
                30..=37 => p.fg = Ink::Pal(n as u8 - 30),
                40..=47 => p.bg = Ink::Pal(n as u8 - 40),
                90..=97 => p.fg = Ink::Pal(n as u8 - 82),
                100..=107 => p.bg = Ink::Pal(n as u8 - 92),
                39 => p.fg = Ink::Plain,
                49 => p.bg = Ink::Plain,
                38 | 48 | 58 => {
                    let num = |s: Option<&str>| s.and_then(|s| s.parse::<u8>().ok()).unwrap_or(0);
                    let ink = if more.is_empty() {
                        match it.next() {
                            Some("5") => Some(Ink::Pal(num(it.next()))),
                            Some("2") => Some(Ink::Rgb(num(it.next()), num(it.next()), num(it.next()))),
                            _ => None,
                        }
                    } else {
                        let l = more.len();
                        match more[0] {
                            "5" if l > 1 => Some(Ink::Pal(num(Some(more[1])))),
                            "2" if l > 3 => Some(Ink::Rgb(num(Some(more[l - 3])), num(Some(more[l - 2])), num(Some(more[l - 1])))),
                            _ => None,
                        }
                    };
                    match (n, ink) {
                        (38, Some(i)) => p.fg = i,
                        (48, Some(i)) => p.bg = i,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
}
/// O alfabeto antigo de traços.
fn drawn(c: char) -> char {
    const SET: &str = "◆▒␉␌␍␊°±␤␋┘┐┌└┼⎺⎻─⎼⎽├┤┴┬│≤≥π≠£·";
    if ('`'..='~').contains(&c) { SET.chars().nth(c as usize - 96).unwrap_or(c) } else { c }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn show(s: &Screen) -> Vec<String> {
        (0..s.len()).map(|i| s.line(i).text(0, 999).trim_end().to_string()).collect()
    }
    fn run(cols: usize, rows: usize, t: &str) -> Screen {
        let mut s = Screen::new(cols, rows);
        s.feed(t.as_bytes());
        s
    }
    #[test]
    fn texto_quebra_e_sobe() {
        let s = run(5, 2, "abcdefg\r\nx\r\ny");
        assert_eq!(show(&s), ["abcde", "fg", "x", "y"]);
        assert!(s.line(0).wraps && !s.line(1).wraps);
        assert_eq!(s.cursor(), (1, 3));
        // No último quadrado ainda não desceu.
        let s = run(3, 2, "abc\rZ");
        assert_eq!(show(&s), ["Zbc", ""]);
    }
    #[test]
    fn cores() {
        let s = run(20, 2, "\x1b[1;31mA\x1b[0;38;5;200;48;2;1;2;3mB\x1b[38:2::9:8:7mC\x1b[97;4mD\x1b[24;39mE\x1b[mF");
        let c = |x| s.line(0).at(x);
        assert_eq!((c(0).fg, c(0).how), (Ink::Pal(1), BOLD));
        assert_eq!((c(1).fg, c(1).bg, c(1).how), (Ink::Pal(200), Ink::Rgb(1, 2, 3), 0));
        assert_eq!(c(2).fg, Ink::Rgb(9, 8, 7));
        assert_eq!((c(3).fg, c(3).how), (Ink::Pal(15), UNDER));
        assert_eq!((c(4).fg, c(4).how), (Ink::Plain, 0));
        assert_eq!(c(5), Cell { c: 'F', ..BLANK });
    }
    #[test]
    fn cursor_e_apagar() {
        let s = run(10, 3, "0123456789\x1b[2;3Hxy\x1b[1;5H\x1b[K\x1b[3;1Habc\x1b[1K\x1b[2;4H\x1b[1@.\x1b[1;1H\x1b[2P");
        assert_eq!(show(&s), ["23", "  x.y", ""]);
    }
    #[test]
    fn faixa_que_rola() {
        // Só o meio rola; as outras linhas ficam e nada vai para o histórico.
        let s = run(4, 4, "a\r\nb\r\nc\r\nd\x1b[2;3r\x1b[3;1H\n!");
        assert_eq!(show(&s), ["a", "c", "!", "d"]);
        let s = run(4, 3, "a\r\nb\r\nc\x1b[1;1H\x1bM^");
        assert_eq!(show(&s), ["^", "a", "b"]);
        let s = run(4, 4, "a\r\nb\r\nc\r\nd\x1b[2;1H\x1b[L+\x1b[4;1H\x1b[1A\x1b[M");
        assert_eq!(show(&s), ["a", "+", "c", ""]);
    }
    #[test]
    fn tela_cheia_devolve_a_antiga() {
        let mut s = run(8, 2, "antes\x1b[?1049h\x1b[2J\x1b[Hdentro\r\n\n\n");
        assert_eq!((s.alt, s.len()), (true, 2));
        s.feed(b"\x1b[?1049l!");
        assert_eq!(show(&s), ["antes!", ""]);
    }
    #[test]
    fn letras_largas_e_partidas() {
        let mut s = Screen::new(6, 2);
        let t = "é你🙂".as_bytes();
        // Chegando um byte de cada vez.
        t.iter().for_each(|b| s.feed(&[*b]));
        assert_eq!(show(&s)[0], "é你🙂");
        assert_eq!((s.line(0).at(1).how, s.line(0).at(2).how, s.cursor().0), (WIDE, TAIL, 5));
        s.feed("\x1b[1;3Hx".as_bytes());
        assert_eq!(show(&s)[0], "é x🙂");
    }
    #[test]
    fn titulo_pasta_e_respostas() {
        let mut s = run(20, 3, "\x1b]0;Meu título\x07\x1b]9;9;\"C:\\x\"\x1b\\ok\x1b[6n\x1b[c\x1bPlixo\x1b\\!");
        assert_eq!((s.title.as_str(), s.dir.as_str(), show(&s)[0].as_str()), ("Meu título", "C:\\x", "ok!"));
        assert_eq!(std::mem::take(&mut s.reply), b"\x1b[1;3R\x1b[?62;22c");
        s.feed(b"\x1b[?2004h\x1b[?1h\x1b[?1002h\x1b[?1006h\x1b[?25l");
        assert!(s.brackets && s.keys && s.sgr && !s.shown && s.mouse == Mouse::Drag);
    }
    #[test]
    fn mudar_o_tamanho() {
        let mut s = run(10, 4, "a\r\nb");
        s.resize(6, 2);
        assert_eq!((show(&s), s.cursor()), (vec!["a".to_string(), "b".into()], (1, 1)));
        s.feed(b"\r\nc");
        s.resize(6, 1);
        assert_eq!((s.len(), s.cursor()), (3, (1, 2)));
        s.resize(6, 3);
        assert_eq!((s.len(), s.cursor()), (5, (1, 2)));
        s.forget();
        assert_eq!((show(&s), s.gone), (vec!["c".to_string(), "".into(), "".into()], 2));
    }
    #[test]
    fn qualquer_lixo_nao_derruba() {
        let mut n = 12345u64;
        let mut s = Screen::new(7, 3);
        let bits: Vec<&[u8]> = vec![b"\x1b[", b"\x1b]", b"\x1b", b";", b"999999999999", b"0", b"3", b"H", b"r", b"L", b"M", b"P", b"@", b"X", b"J", b"K", b"b", b"S", b"T", b"?1049h", b"?1049l", b"?6h", b"\x07", b"\n", b"\xf0\x9f", b"\x99\x82", b"abc", b"\t", b"Z", b"c", b"\x1bM", b"\x1b7", b"\x1b8", "你".as_bytes()];
        for i in 0..200_000 {
            n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            s.feed(bits[(n >> 33) as usize % bits.len()]);
            if i % 50 == 0 {
                s.resize(1 + (n >> 40) as usize % 12, 1 + (n >> 50) as usize % 6);
            }
            assert!(s.len() >= s.rows && s.cursor().1 < s.len());
        }
    }
}
