//! Uma calculadora com o vidro e as molas do Smooth.
#![windows_subsystem = "windows"]
mod sum;
mod units;

use smooth_base::lang;
use smooth_base::tr;
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Ui, BAR, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, style};
use smooth_compose::{Align, Painter};
use smooth_shapes::{rect, Rect};
use sum::{bits, in_base, show, solve, Oops};
use units::{convert, ALL};
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Plain,
    Science,
    Bits,
    Units,
}
const MODES: [(Mode, &str, &str, char); 4] = [(Mode::Plain, "Padrão", "Ctrl+1", '\u{E8EF}'), (Mode::Science, "Científica", "Ctrl+2", '\u{E9D9}'), (Mode::Bits, "Programador", "Ctrl+3", '\u{E943}'), (Mode::Units, "Conversor", "Ctrl+4", '\u{E8AB}')];

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Key(&'static str),
    Pick,
    Mode(Mode),
    History,
    Forget,
    Again(usize),
    Angle,
    Base(u32),
    Expr,
    Copy,
    Paste,
    PickKind,
    Kind(usize),
    PickUnit(bool),
    Unit(bool, usize),
    Swap,
}

struct Calc {
    mode: Mode,
    expr: Field,
    /// O que está em cima é um resultado: o próximo algarismo começa outra conta.
    done: bool,
    oops: Option<Oops>,
    degrees: bool,
    base: u32,
    past: Vec<(String, String)>,
    /// Uma letra já escreve "sen(": o resto da palavra digitada não entra de novo.
    eat: &'static str,
    history: bool,
    kind: usize,
    from: usize,
    to: usize,
    /// Onde começa o texto da conta e o tamanho da letra, para o clique achar o lugar.
    text: (f32, f32),
}

const PLAIN: [[&str; 4]; 5] = [["C", "( )", "%", "÷"], ["7", "8", "9", "×"], ["4", "5", "6", "−"], ["1", "2", "3", "+"], ["±", "0", ",", "="]];
const SCIENCE: [[&str; 3]; 5] = [["sen", "cos", "tan"], ["sen⁻¹", "cos⁻¹", "tan⁻¹"], ["ln", "log", "√"], ["x²", "x^y", "n!"], ["π", "e", "1/x"]];
const BITS: [[&str; 5]; 6] = [["A", "C", "⌫", "%", "÷"], ["B", "7", "8", "9", "×"], ["C ", "4", "5", "6", "−"], ["D", "1", "2", "3", "+"], ["E", "(", "0", ")", "="], ["F", "E⃗", "OU", "XOU", "~"]];
const UNITS: [[&str; 3]; 4] = [["7", "8", "9"], ["4", "5", "6"], ["1", "2", "3"], ["±", "0", ","]];

fn name(k: &str) -> &str {
    match k {
        "E⃗" => "E",
        "~" => tr!("NÃO"),
        "," => lang::comma(),
        k => lang::find(k.trim()),
    }
}

/// A conta por dentro é sempre a mesma, com vírgula e "sen"; em inglês ela só aparece diferente.
fn swap(s: &str) -> String {
    s.chars().map(|c| if c == ',' { '.' } else if c == '.' { ',' } else { c }).collect()
}
fn shown(s: &str) -> String {
    if lang::english() { swap(s).replace("sen", "sin").replace(" XOU ", " XOR ").replace(" OU ", " OR ") } else { s.into() }
}

impl Calc {
    fn answer(&self) -> std::result::Result<String, Oops> {
        let e = self.expr.string();
        match self.mode {
            Mode::Bits => bits(&e, self.base).map(|v| in_base(v, self.base)),
            _ => solve(&e, self.degrees).map(show),
        }
    }
    fn number(&self) -> f64 {
        solve(&self.expr.string(), true).unwrap_or(0.0)
    }
    /// Põe pontos nos números, sem mexer onde está o cursor.
    fn tidy(&mut self) {
        if self.mode == Mode::Bits && self.base != 10 {
            return;
        }
        let s: Vec<char> = self.expr.string().chars().collect();
        let caret = self.expr.caret;
        let mut out = String::new();
        let (mut i, mut at) = (0, 0);
        let mut n = 0;
        while i < s.len() {
            let from = i;
            while i < s.len() && (s[i].is_ascii_digit() || s[i] == '.') {
                i += 1;
            }
            if i > from {
                // Depois da vírgula ou de um expoente não há pontos.
                let plain = from > 0 && (s[from - 1] == ',' || s[from - 1] == 'E' || from > 1 && matches!(s[from - 1], '+' | '−') && s[from - 2] == 'E');
                let digits: Vec<(usize, char)> = (from..i).filter(|j| s[*j] != '.').map(|j| (j, s[j])).collect();
                for (j, (was, c)) in digits.iter().enumerate() {
                    if !plain && j > 0 && (digits.len() - j) % 3 == 0 {
                        out.push('.');
                        n += 1;
                    }
                    out.push(*c);
                    n += 1;
                    if was + 1 <= caret {
                        at = n;
                    }
                }
            } else {
                out.push(s[i]);
                i += 1;
                n += 1;
                if i <= caret {
                    at = n;
                }
            }
        }
        self.expr = Field::new(&out);
        self.expr.mark(at, at);
    }
    fn put(&mut self, s: &str) {
        self.expr.insert(s);
        self.tidy();
    }
    /// O que vem logo antes do cursor.
    fn before(&self) -> Option<char> {
        let (a, _) = self.expr.span();
        self.expr.part(0, a).trim_end().chars().last()
    }
    fn press(&mut self, d: &mut Desk<Self>, k: &'static str) -> Result<()> {
        self.oops = None;
        let done = std::mem::take(&mut self.done);
        let operator = matches!(k, "+" | "−" | "×" | "÷" | "E⃗" | "OU" | "XOU" | "<<" | ">>") || k == "%" && self.mode == Mode::Bits;
        // Depois do igual, um número começa outra conta, e um sinal continua com o resultado.
        let continues = operator || matches!(k, "%" | "x²" | "x^y" | "n!" | "±" | "1/x" | "⌫" | "=");
        if done && !continues {
            self.expr = Field::default();
        }
        match k {
            "C" => {
                self.expr = Field::default();
            }
            "⌫" => {
                if done {
                    self.expr = Field::default();
                } else {
                    let (a, b) = self.expr.span();
                    // Um ponto não conta, e um nome como "sen(" sai inteiro.
                    let s = self.expr.part(0, a);
                    let n = ["sen⁻¹(", "cos⁻¹(", "tan⁻¹(", "sen(", "cos(", "tan(", "log(", "ln(", "√(", " XOU ", " OU ", " E⃗ "].iter().find(|w| s.ends_with(**w)).map_or_else(
                        || if s.ends_with(' ') { 3 } else if s.ends_with('.') { 2 } else { 1 },
                        |w| w.chars().count(),
                    );
                    if a == b {
                        self.expr.mark(a.saturating_sub(n), a);
                    }
                    self.put("");
                }
            }
            "=" => return self.equals(d),
            "( )" => {
                let s = self.expr.part(0, self.expr.span().0);
                let open = s.matches('(').count() as i32 - s.matches(')').count() as i32;
                let after = self.before().is_some_and(|c| c.is_ascii_digit() || matches!(c, ')' | '%' | '!' | '²' | 'π' | 'e'));
                self.put(if open > 0 && after { ")" } else { "(" });
            }
            "±" => {
                let s = self.expr.string();
                let t = match s.strip_prefix("−(").and_then(|t| t.strip_suffix(')')) {
                    Some(t) => t.to_string(),
                    None if s.is_empty() => "−".into(),
                    None if s == "−" => String::new(),
                    None if s.chars().all(|c| c.is_ascii_digit() || ",.".contains(c)) => format!("−{s}"),
                    None if s.starts_with('−') && s.chars().skip(1).all(|c| c.is_ascii_digit() || ",.".contains(c)) => s.chars().skip(1).collect(),
                    None => format!("−({s})"),
                };
                self.expr = Field::new(&t);
            }
            "," => {
                let (a, _) = self.expr.span();
                let s = self.expr.part(0, a);
                let last = s.rsplit(|c: char| !c.is_ascii_digit() && c != ',' && c != '.').next().unwrap_or("");
                if !last.contains(',') {
                    self.put(if last.is_empty() { "0," } else { "," });
                }
            }
            "sen" | "cos" | "tan" | "sen⁻¹" | "cos⁻¹" | "tan⁻¹" | "ln" | "log" | "√" => self.put(&format!("{k}(")),
            "x²" => self.put("²"),
            "x^y" => self.put("^"),
            "n!" => self.put("!"),
            "1/x" => {
                let s = self.expr.string();
                self.expr = Field::new(&if s.is_empty() { "1 ÷ ".into() } else { format!("1 ÷ ({s})") });
            }
            _ if operator => {
                match self.before() {
                    // Um sinal no lugar do outro; o menos também serve de negativo.
                    Some(c) if "+−×÷%".contains(c) && self.expr.string().ends_with(' ') && k != "−" => {
                        let n = self.expr.string().chars().count();
                        self.expr.mark(n.saturating_sub(3), n);
                    }
                    None | Some('(') if k != "−" => return Ok(()),
                    _ => {}
                }
                if matches!(self.before(), None | Some('(')) { self.put(k) } else { self.put(&format!(" {k} ")) }
            }
            k => self.put(k.trim()),
        }
        d.paint();
        Ok(())
    }
    fn equals(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if self.expr.is_empty() || self.mode == Mode::Units {
            return Ok(());
        }
        match self.answer() {
            Ok(v) => {
                let e = self.expr.string();
                if e != v {
                    self.past.retain(|p| p.0 != e);
                    self.past.insert(0, (e, v.clone()));
                    self.past.truncate(60);
                }
                self.expr = Field::new(&v);
                self.done = true;
            }
            Err(e) => self.oops = Some(e),
        }
        d.paint();
        Ok(())
    }
    /// Onde ficam as teclas: a grade, e o tamanho de cada uma.
    fn keys(&self, size: (f32, f32)) -> Rect {
        let top = BAR + match self.mode {
            Mode::Bits => 246.0,
            Mode::Units => 236.0,
            _ => 156.0,
        };
        rect(PAD, top, self.wide(size) - PAD * 2.0, size.1 - top - PAD)
    }
    /// Com espaço de sobra o histórico fica ao lado.
    fn beside(&self, w: f32) -> bool {
        w >= 720.0 && self.mode != Mode::Units
    }
    fn wide(&self, size: (f32, f32)) -> f32 {
        if self.beside(size.0) { size.0 - 280.0 } else { size.0 }
    }
    fn grid(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect, rows: &[&[&'static str]]) {
        let pal = ui.pal;
        let gap = 6.0;
        let (cols, n) = (rows[0].len() as f32, rows.len() as f32);
        let (w, h) = ((r.w - gap * (cols - 1.0)) / cols, (r.h - gap * (n - 1.0)) / n);
        for (y, row) in rows.iter().enumerate() {
            for (x, k) in row.iter().enumerate() {
                let c = rect(r.x + x as f32 * (w + gap), r.y + y as f32 * (h + gap), w, h);
                let digit = k.len() == 1 && k.as_bytes()[0].is_ascii_digit() || *k == ",";
                let hex = self.mode == Mode::Bits && matches!(*k, "A" | "B" | "C " | "D" | "E" | "F");
                let off = self.mode == Mode::Bits && k.trim().chars().next().is_some_and(|c| (hex || c.is_ascii_digit()) && !c.is_digit(self.base));
                let (back, ink) = match *k {
                    "=" => (pal.accent, pal.on_accent),
                    "÷" | "×" | "−" | "+" => (pal.accent.alpha(0.18), pal.accent),
                    "C" => (pal.track, pal.bad),
                    _ if digit || hex => (pal.raised.alpha(pal.raised.a * 0.75), pal.text),
                    _ => (pal.track.alpha(pal.track.a * 0.7), pal.text),
                };
                let dim = if off { 0.3 } else { 1.0 };
                p.fill(c, 14.0, back.alpha(back.a * dim));
                p.stroke(c, 14.0, 1.0, pal.line.alpha(pal.line.a * 0.6));
                let s = name(k);
                let size = if s.chars().count() > 3 { 13.0 } else if digit || hex { 20.0 } else if s.chars().count() > 1 { 15.0 } else { 19.0 };
                if *k == "⌫" { p.icon('\u{E750}', c, 17.0, ink) } else { p.text(s, c, style(size, if digit { 500 } else { 550 }, ink.alpha(ink.a * dim), Align::Center)) }
                if !off {
                    ui.round(c, 14.0, Act::Key(k));
                }
            }
        }
    }
    fn pasted(&mut self, s: &str) {
        let s: String = s.trim().chars().filter(|c| !c.is_control()).take(200).collect();
        let s = if lang::english() { swap(&s) } else { s };
        // 1234.56 e 1,234.56 vêm de programas em inglês; aqui a vírgula é que separa os centavos.
        let dot = s.rfind('.').is_some_and(|i| s.rfind(',').is_none_or(|j| j < i) && s.matches('.').count() == 1 && s.len() - i - 1 != 3);
        let s = if dot && self.mode != Mode::Bits { s.replace(',', "").replace('.', ",") } else { s };
        if std::mem::take(&mut self.done) {
            self.expr = Field::default();
        }
        self.put(&s.replace('*', "×").replace('/', "÷").replace('-', "−"));
    }
}

impl Program for Calc {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothCalc", name: "Calculadora", folder: "Smooth Calc", icon: '\u{E8EF}', size: (372.0, 600.0), min: (330.0, 500.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let n = |k: &str| d.saved(k).and_then(|v| v.parse::<usize>().ok());
        let kind = n("grupo").filter(|k| *k < ALL.len()).unwrap_or(0);
        let mut c = Calc {
            mode: n("modo").and_then(|m| MODES.get(m)).map_or(Mode::Plain, |m| m.0),
            expr: Field::default(),
            done: false,
            oops: None,
            degrees: d.saved("angulo") != Some("radianos"),
            base: n("base").filter(|b| [2, 8, 10, 16].contains(b)).unwrap_or(10) as u32,
            past: vec![],
            eat: "",
            history: false,
            kind,
            from: ALL[kind].start.0,
            to: ALL[kind].start.1,
            text: (0.0, 13.0),
        };
        if c.mode == Mode::Units {
            c.expr = Field::new("1");
            c.done = true;
        }
        Ok(c)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![
            ("modo", MODES.iter().position(|m| m.0 == self.mode).unwrap_or(0).to_string()),
            ("angulo", if self.degrees { "graus" } else { "radianos" }.into()),
            ("base", self.base.to_string()),
            ("grupo", self.kind.to_string()),
        ]
    }

    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let w = self.wide(ui.size);
        let mode = MODES.iter().find(|m| m.0 == self.mode).unwrap();
        let b = rect(ui.bar.right() - 34.0, 11.0, 34.0, 34.0);
        if self.mode != Mode::Units && !self.beside(ui.size.0) {
            ui.icon(p, b, '\u{E81C}', self.history, tr!("Histórico"), Act::History);
        }
        // O nome do modo abre a escolha.
        let r = rect(PAD, BAR, p.measure(lang::t(mode.1), 13.0, 600) + 54.0, 32.0);
        p.icon(mode.3, rect(r.x + 8.0, r.y, 18.0, r.h), 13.0, pal.accent);
        p.text(lang::t(mode.1), rect(r.x + 32.0, r.y, r.w, r.h), style(13.0, 600, pal.text, Align::Left));
        p.icon('\u{E70D}', rect(r.right() - 20.0, r.y, 14.0, r.h), 8.0, pal.dim);
        ui.hit(r, Act::Pick);
        if self.mode == Mode::Science {
            let a = rect(w - PAD - 116.0, BAR, 76.0, 32.0);
            p.text(if self.degrees { tr!("Graus") } else { tr!("Radianos") }, a, style(12.0, 600, pal.accent, Align::Center));
            ui.hit(a, Act::Angle);
        }

        if self.mode == Mode::Units {
            return self.draw_units(p, ui);
        }
        if self.mode != Mode::Bits {
            ui.icon(p, rect(w - PAD - 36.0, BAR - 1.0, 34.0, 34.0), '\u{E750}', false, tr!("Apagar o último"), Act::Key("⌫"));
        }
        // A conta em cima, pequena, e o resultado grande, que muda enquanto se escreve.
        let e = self.expr.string();
        let answer = self.answer();
        let big = match (&answer, self.oops) {
            (_, Some(o)) => o.text().to_string(),
            (Ok(v), _) => shown(v),
            (Err(Oops::Unfinished), _) if e.is_empty() => "0".into(),
            (Err(Oops::Unfinished), _) => String::new(),
            (Err(o), _) => o.text().into(),
        };
        let room = w - PAD * 2.0 - 16.0;
        let line = rect(PAD + 8.0, BAR + 40.0, room, 30.0);
        let fit = |p: &Painter, s: &str, size: f32, weight: u16| (size * (room - 4.0) / p.measure(s, size, weight).max(1.0)).clamp(12.0, size);
        let up = if self.done { self.past.first().map(|q| format!("{} =", shown(&q.0))).unwrap_or_default() } else { shown(&e) };
        let size = fit(p, &up, 19.0, 450);
        let long = p.measure(&up, size, 450);
        let x = line.right() - long.min(room);
        p.clip(line.inset(-3.0, 0.0));
        let (s, t) = self.expr.span();
        if s != t && !self.done {
            let (s, t) = (p.measure(&shown(&self.expr.part(0, s)), size, 450), p.measure(&shown(&self.expr.part(0, t)), size, 450));
            p.fill(rect(x + s, line.y + 3.0, t - s, 24.0), 4.0, pal.accent.alpha(0.35));
        }
        p.text(&up, rect(x, line.y, long + 8.0, line.h), style(size, 450, pal.dim, Align::Left));
        p.unclip();
        self.text = (x, size);
        if !self.done {
            let at = p.measure(&shown(&self.expr.part(0, self.expr.caret)), size, 450);
            ui.caret = Some(rect((x + at).min(line.right()), line.y + 5.0, 1.5, 20.0));
        }
        ui.text(line, Act::Expr);
        let bad = self.oops.is_some() || matches!(answer, Err(o) if o != Oops::Unfinished);
        let size = if bad { 20.0 } else { fit(p, &big, 44.0, 600) };
        let r = rect(PAD + 8.0, BAR + 74.0, room, 66.0);
        p.text(&big, r, style(size, 600, if bad { pal.bad } else { pal.text }, Align::Right));

        let r = self.keys(ui.size);
        if self.mode == Mode::Bits {
            let v = bits(&e, self.base).unwrap_or(0);
            for (i, (b, s)) in [(16, "HEX"), (10, "DEC"), (8, "OCT"), (2, "BIN")].into_iter().enumerate() {
                let q = rect(PAD, BAR + 142.0 + i as f32 * 24.0, w - PAD * 2.0, 23.0);
                let on = b == self.base;
                if on {
                    p.fill(q, 8.0, pal.accent.alpha(0.16));
                }
                p.text(s, rect(q.x + 10.0, q.y, 40.0, q.h), style(11.0, 650, if on { pal.accent } else { pal.dim }, Align::Left));
                let t = in_base(v, b);
                let size = (12.5 * (q.w - 66.0) / p.measure(&t, 12.5, 500).max(1.0)).clamp(6.5, 12.5);
                p.text(&shown(&t), rect(q.x + 54.0, q.y, q.w - 60.0, q.h), style(size, 500, pal.text, Align::Left));
                ui.hit(q, Act::Base(b));
            }
        }
        if self.beside(ui.size.0) {
            let h = rect(w, BAR, ui.size.0 - w - PAD, ui.size.1 - BAR - PAD);
            ui.card(p, h);
            p.text(tr!("Histórico"), rect(h.x + 16.0, h.y + 8.0, 120.0, 30.0), style(13.0, 650, pal.text, Align::Left));
            if !self.past.is_empty() {
                ui.icon(p, rect(h.right() - 42.0, h.y + 6.0, 34.0, 34.0), '\u{E74D}', false, tr!("Limpar o histórico"), Act::Forget);
            }
        } else if self.history {
            ui.card(p, r);
            if !self.past.is_empty() {
                ui.icon(p, rect(r.right() - 42.0, r.y + 6.0, 34.0, 34.0), '\u{E74D}', false, tr!("Limpar o histórico"), Act::Forget);
            }
            p.text(tr!("Histórico"), rect(r.x + 16.0, r.y + 8.0, 120.0, 30.0), style(13.0, 650, pal.text, Align::Left));
        }
        if self.history && !self.beside(ui.size.0) {
            return;
        }
        match self.mode {
            Mode::Bits => {
                let rows: Vec<&[&'static str]> = BITS.iter().map(|r| &r[..]).collect();
                self.grid(p, ui, r, &rows);
            }
            Mode::Science => {
                // Com pouca largura as funções vão para cima, menores.
                let rows: Vec<&[&'static str]> = PLAIN.iter().map(|r| &r[..]).collect();
                if r.w >= 480.0 {
                    let f: Vec<&[&'static str]> = SCIENCE.iter().map(|r| &r[..]).collect();
                    let a = (r.w - 6.0) * 3.0 / 7.0;
                    self.grid(p, ui, rect(r.x, r.y, a, r.h), &f);
                    self.grid(p, ui, rect(r.x + a + 6.0, r.y, r.w - a - 6.0, r.h), &rows);
                } else {
                    const TIGHT: [[&str; 5]; 3] = [["sen", "cos", "tan", "ln", "log"], ["sen⁻¹", "cos⁻¹", "tan⁻¹", "√", "x²"], ["x^y", "n!", "π", "e", "1/x"]];
                    let f: Vec<&[&'static str]> = TIGHT.iter().map(|r| &r[..]).collect();
                    let a = (r.h * 0.29).round();
                    self.grid(p, ui, rect(r.x, r.y, r.w, a), &f);
                    self.grid(p, ui, rect(r.x, r.y + a + 6.0, r.w, r.h - a - 6.0), &rows);
                }
            }
            _ => {
                let rows: Vec<&[&'static str]> = PLAIN.iter().map(|r| &r[..]).collect();
                self.grid(p, ui, r, &rows);
            }
        }
    }

    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        let tall = self.past.len().max(1) as f32 * 58.0 + 8.0;
        if self.beside(size.0) {
            let w = self.wide(size);
            return Some((rect(w + 6.0, BAR + 44.0, size.0 - w - PAD - 12.0, size.1 - BAR - PAD - 50.0), tall));
        }
        let r = self.keys(size);
        (self.history && self.mode != Mode::Units).then(|| (rect(r.x + 6.0, r.y + 44.0, r.w - 12.0, r.h - 50.0), tall))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        if self.past.is_empty() {
            p.text(tr!("As contas que você fizer aparecem aqui"), rect(4.0, 4.0, ui.size.0 - 8.0, 50.0), style(12.5, 400, pal.dim, Align::Center));
        }
        for (i, (e, v)) in self.past.iter().enumerate() {
            let r = rect(2.0, i as f32 * 58.0, ui.size.0 - 12.0, 54.0);
            p.text(&shown(e), rect(r.x + 10.0, r.y + 5.0, r.w - 20.0, 18.0), style(12.0, 400, pal.dim, Align::Right));
            p.text(&shown(v), rect(r.x + 10.0, r.y + 23.0, r.w - 20.0, 26.0), style(18.0, 600, pal.text, Align::Right));
            ui.hit(r, Act::Again(i));
        }
    }

    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Key(k) => return self.press(d, k),
            Act::Pick => {
                let rows: Vec<Row<Act>> = MODES.iter().map(|m| Row::Item(Item { icon: m.3, text: lang::t(m.1), keys: m.2, on: true, red: false, act: Act::Mode(m.0) })).collect();
                return d.menu((PAD, BAR + 34.0), &rows);
            }
            Act::Mode(m) => {
                if m != self.mode {
                    // Um número simples passa para o outro modo; uma conta, não.
                    let v = if self.mode == Mode::Bits { bits(&self.expr.string(), self.base).ok().map(|v| v as f64) } else { solve(&self.expr.string(), self.degrees).ok() };
                    self.mode = m;
                    (self.history, self.oops) = (false, None);
                    self.expr = Field::new(&match (m, v) {
                        (Mode::Units, None) => "1".into(),
                        (_, None) => String::new(),
                        (Mode::Bits, Some(v)) => in_base(v as i64, self.base),
                        (_, Some(v)) => show(v),
                    });
                    self.done = !self.expr.is_empty();
                    if self.done && self.mode != Mode::Units {
                        self.expr.mark_all();
                        self.done = false;
                    }
                }
            }
            Act::History => self.history = !self.history,
            Act::Forget => self.past.clear(),
            Act::Again(i) => {
                if let Some(q) = self.past.get(i) {
                    self.expr = Field::new(&q.0);
                    (self.done, self.oops, self.history) = (false, None, false);
                }
            }
            Act::Angle => self.degrees = !self.degrees,
            Act::Base(b) => {
                let v = bits(&self.expr.string(), self.base);
                self.base = b;
                self.expr = Field::new(&v.map(|v| in_base(v, b)).unwrap_or_default());
                self.done = false;
            }
            Act::Expr => {}
            Act::Copy => {
                let s = match self.mode {
                    Mode::Units => Ok(show(convert(self.kind, self.from, self.to, self.number()))),
                    _ => self.answer(),
                };
                if let Ok(s) = s {
                    if ops::put_text(d.hwnd, &shown(&s)).is_ok() {
                        d.say(tr!("Resultado copiado"));
                    }
                }
            }
            Act::Paste => {
                if let Some(s) = ops::text() {
                    self.pasted(&s);
                }
            }
            Act::PickKind => {
                let rows: Vec<Row<Act>> = ALL.iter().enumerate().map(|(i, k)| Row::Item(Item { icon: k.icon, text: lang::t(k.name), keys: "", on: true, red: false, act: Act::Kind(i) })).collect();
                return d.menu((PAD, BAR + 72.0), &rows);
            }
            Act::Kind(i) => (self.kind, self.from, self.to) = (i, ALL[i].start.0, ALL[i].start.1),
            Act::PickUnit(top) => {
                let on = if top { self.from } else { self.to };
                let rows: Vec<Row<Act>> = ALL[self.kind].units.iter().enumerate().map(|(i, u)| Row::Item(Item { icon: if i == on { '\u{E73E}' } else { ' ' }, text: lang::t(u.name), keys: lang::t(u.sign), on: true, red: false, act: Act::Unit(top, i) })).collect();
                return d.menu((PAD + 12.0, BAR + if top { 114.0 } else { 200.0 }), &rows);
            }
            Act::Unit(top, i) => {
                // Escolher a mesma dos dois lados troca uma pela outra.
                if top {
                    if i == self.to {
                        self.to = self.from;
                    }
                    self.from = i;
                } else {
                    if i == self.from {
                        self.from = self.to;
                    }
                    self.to = i;
                }
            }
            Act::Swap => std::mem::swap(&mut self.from, &mut self.to),
        }
        d.paint();
        Ok(())
    }

    fn drag(&mut self, d: &mut Desk<Self>, _a: Act, at: (f32, f32), _end: bool) -> Result<()> {
        if self.done {
            return Ok(());
        }
        let i = d.gfx.shared.char_at(&shown(&self.expr.string()), self.text.1, 450, at.0 - self.text.0);
        if _end || self.expr.span().0 != self.expr.span().1 { self.expr.caret = i } else { self.expr.mark(i, i) }
        Ok(())
    }

    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Menu(x, y) => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                let item = |icon, text, keys, act| Row::Item(Item { icon, text, keys, on: true, red: false, act });
                return d.menu(at, &[item('\u{E8C8}', tr!("Copiar o resultado"), "Ctrl+C", Act::Copy), item('\u{E77F}', tr!("Colar"), "Ctrl+V", Act::Paste)]);
            }
            Ev::Char(c) => {
                if c.is_control() || win::held(VK_CONTROL) && !win::held(VK_MENU) {
                    return Ok(());
                }
                let eat = std::mem::take(&mut self.eat);
                if let Some(i) = eat.find(c) {
                    self.eat = &eat[i + c.len_utf8()..];
                    return Ok(());
                }
                let all: Vec<&'static str> = match self.mode {
                    Mode::Bits => BITS.iter().flatten().copied().collect(),
                    Mode::Units => UNITS.iter().flatten().copied().collect(),
                    _ => PLAIN.iter().flatten().copied().chain(SCIENCE.iter().flatten().copied()).collect(),
                };
                let up = c.to_ascii_uppercase();
                let k = match c {
                    '*' | 'x' => "×",
                    '/' => "÷",
                    '-' => "−",
                    '.' | ',' => ",",
                    '=' => "=",
                    '(' | ')' => {
                        if self.mode != Mode::Units {
                            if std::mem::take(&mut self.done) {
                                self.expr = Field::default();
                            }
                            self.put(if c == '(' { "(" } else { ")" });
                            d.paint();
                        }
                        return Ok(());
                    }
                    '^' => "x^y",
                    '!' => "n!",
                    'r' if self.mode != Mode::Bits => "√",
                    'p' if self.mode != Mode::Bits => "π",
                    's' if self.mode == Mode::Science => "sen",
                    'c' | 'o' if self.mode == Mode::Science => "cos",
                    't' if self.mode == Mode::Science => "tan",
                    'l' if self.mode == Mode::Science => "ln",
                    '&' => "E⃗",
                    '|' => "OU",
                    _ if self.mode == Mode::Bits && up.is_ascii_alphabetic() => match up {
                        'C' => "C ",
                        _ => all.iter().copied().find(|k| k.starts_with(up) && k.len() == 1).unwrap_or(""),
                    },
                    c => all.iter().copied().find(|k| k.chars().eq([c])).unwrap_or(""),
                };
                let allowed = k.trim().chars().next().is_some_and(|c| self.mode != Mode::Bits || !c.is_ascii_hexdigit() || c.is_digit(self.base) || k == "E⃗");
                if !k.is_empty() && allowed && (all.contains(&k) || self.mode == Mode::Plain) {
                    if self.mode == Mode::Science {
                        self.eat = match c {
                            's' => "ein(",
                            'c' => "os(",
                            'o' => "s(",
                            't' => "an(",
                            'l' => "n(",
                            _ => "",
                        };
                    }
                    d.flash(Act::Key(k))?;
                    return self.press(d, k);
                }
            }
            Ev::Key(c) => {
                let (k, ctrl, shift) = (VIRTUAL_KEY(c), win::held(VK_CONTROL), win::held(VK_SHIFT));
                match k {
                    VK_RETURN => {
                        d.flash(Act::Key("="))?;
                        return self.press(d, "=");
                    }
                    VK_ESCAPE => {
                        if std::mem::take(&mut self.history) {
                            d.paint();
                            return Ok(());
                        }
                        d.flash(Act::Key("C"))?;
                        return self.press(d, "C");
                    }
                    VK_BACK => {
                        d.flash(Act::Key("⌫"))?;
                        return self.press(d, "⌫");
                    }
                    VK_C if ctrl => return self.act(d, Act::Copy),
                    VK_V if ctrl => return self.act(d, Act::Paste),
                    VK_H if ctrl && self.mode != Mode::Units => return self.act(d, Act::History),
                    VK_W if ctrl => d.quit(),
                    VK_1 | VK_2 | VK_3 | VK_4 if ctrl => return self.act(d, Act::Mode(MODES[(c - VK_1.0) as usize].0)),
                    _ => {
                        self.done &= !matches!(k, VK_LEFT | VK_RIGHT | VK_HOME | VK_END);
                        match self.expr.key(k, ctrl, shift) {
                            Did::Changed => self.tidy(),
                            Did::Moved => {}
                            Did::Nothing => return Ok(()),
                        }
                        d.paint();
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl Calc {
    fn draw_units(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let w = ui.size.0;
        let k = &ALL[self.kind];
        let r = rect(PAD, BAR + 38.0, p.measure(lang::t(k.name), 13.0, 550) + 58.0, 32.0);
        p.fill(r, 10.0, pal.track);
        p.icon(k.icon, rect(r.x + 9.0, r.y, 18.0, r.h), 13.0, pal.dim);
        p.text(lang::t(k.name), rect(r.x + 34.0, r.y, r.w, r.h), style(13.0, 550, pal.text, Align::Left));
        p.icon('\u{E70D}', rect(r.right() - 20.0, r.y, 14.0, r.h), 8.0, pal.dim);
        ui.hit(r, Act::PickKind);
        let v = self.number();
        let e = self.expr.string();
        let out = show(convert(self.kind, self.from, self.to, v));
        for (i, (s, u, on)) in [(if e.is_empty() { "0".to_string() } else { e }, self.from, true), (out, self.to, false)].into_iter().enumerate() {
            let c = rect(PAD, BAR + 78.0 + i as f32 * 78.0, w - PAD * 2.0, 72.0);
            ui.card(p, c);
            if on {
                p.stroke(c, 16.0, 1.4, pal.accent.alpha(0.6));
            }
            let u = &k.units[u];
            let b = rect(c.x + 8.0, c.y + 6.0, p.measure(lang::t(u.name), 12.0, 550) + 34.0, 26.0);
            p.text(lang::t(u.name), rect(b.x + 8.0, b.y, b.w, b.h), style(12.0, 550, pal.dim, Align::Left));
            p.icon('\u{E70D}', rect(b.right() - 20.0, b.y, 14.0, b.h), 7.0, pal.dim);
            ui.hit(b, Act::PickUnit(on));
            let s = shown(&s);
            let room = c.w - 32.0 - p.measure(lang::t(u.sign), 14.0, 500) - 10.0;
            let size = (26.0 * room / p.measure(&s, 26.0, 600).max(1.0)).clamp(11.0, 26.0);
            let long = p.measure(&s, size, 600).min(room);
            p.text(&s, rect(c.x + 16.0, c.y + 30.0, long + 4.0, 36.0), style(size, 600, if on { pal.text } else { pal.accent }, Align::Left));
            p.text(lang::t(u.sign), rect(c.x + 16.0 + long + 9.0, c.y + 34.0, 60.0, 32.0), style(14.0, 500, pal.dim, Align::Left));
        }
        let s = rect(w - PAD - 50.0, BAR + 136.0, 34.0, 34.0);
        p.fill(s, 10.0, pal.solid.mix(pal.text, 0.12).alpha(1.0));
        p.stroke(s, 10.0, 1.0, pal.line);
        ui.icon(p, s, '\u{E8CB}', false, tr!("Trocar os lados"), Act::Swap);
        let r = self.keys(ui.size);
        let rows: Vec<&[&'static str]> = UNITS.iter().map(|r| &r[..]).collect();
        let a = (r.w - 6.0) * 0.75 - 1.5;
        self.grid(p, ui, rect(r.x, r.y, a, r.h), &rows);
        self.grid(p, ui, rect(r.x + a + 6.0, r.y, r.w - a - 6.0, r.h), &[&["C"], &["⌫"]]);
    }
}

fn main() {
    shell::run::<Calc>();
}
