//! As contas. Lê a expressão como ela aparece na tela: `12,5 × (3 + 4)`.
use smooth_base::tr;
use std::iter::Peekable;
use std::vec::IntoIter;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Op(char),
    Name(String),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Oops {
    /// Ainda falta escrever.
    Unfinished,
    ByZero,
    /// Não existe, como a raiz de um negativo.
    Undefined,
    TooBig,
}
impl Oops {
    pub fn text(self) -> &'static str {
        match self {
            Oops::Unfinished => tr!("Expressão incompleta"),
            Oops::ByZero => tr!("Não dá para dividir por zero"),
            Oops::Undefined => tr!("Não existe resultado"),
            Oops::TooBig => tr!("Grande demais"),
        }
    }
}
type Res<T> = Result<T, Oops>;

fn tokens(s: &str) -> Res<Vec<Tok>> {
    let c: Vec<char> = s.chars().collect();
    let mut v = vec![];
    let mut i = 0;
    while i < c.len() {
        let from = i;
        match c[i] {
            ' ' | '.' => i += 1,
            '0'..='9' | ',' => {
                while i < c.len() && (c[i].is_ascii_digit() || c[i] == ',' || c[i] == '.') {
                    i += 1;
                }
                // 1,5e+20: o expoente vem de um resultado grande.
                if i < c.len() && c[i] == 'E' {
                    i += 1;
                    while i < c.len() && (c[i].is_ascii_digit() || (c[i - 1] == 'E' && matches!(c[i], '+' | '-' | '−'))) {
                        i += 1;
                    }
                }
                let t: String = c[from..i].iter().filter(|x| **x != '.').map(|x| if *x == ',' { '.' } else if *x == '−' { '-' } else { *x }).collect();
                v.push(Tok::Num(t.parse().map_err(|_| Oops::Unfinished)?));
            }
            x if x.is_alphabetic() && x != 'π' => {
                while i < c.len() && c[i].is_alphabetic() && c[i] != 'π' {
                    i += 1;
                }
                // sen⁻¹
                if c[i..].starts_with(&['⁻', '¹']) {
                    i += 2;
                }
                v.push(Tok::Name(c[from..i].iter().collect()));
            }
            x => {
                v.push(Tok::Op(match x {
                    '*' => '×',
                    '/' => '÷',
                    '-' => '−',
                    x => x,
                }));
                i += 1;
            }
        }
    }
    Ok(v)
}

struct Read {
    t: Peekable<IntoIter<Tok>>,
    degrees: bool,
}
impl Read {
    fn op(&mut self, all: &[char]) -> Option<char> {
        match self.t.peek() {
            Some(Tok::Op(c)) if all.contains(c) => {
                let c = *c;
                self.t.next();
                Some(c)
            }
            _ => None,
        }
    }
    fn sum(&mut self) -> Res<f64> {
        let mut a = self.product()?.0;
        while let Some(o) = self.op(&['+', '−']) {
            // 200 + 10% é 220: a porcentagem é do que veio antes.
            let (b, percent) = self.product()?;
            let b = if percent { a * b } else { b };
            a = if o == '+' { a + b } else { a - b };
        }
        Ok(a)
    }
    fn product(&mut self) -> Res<(f64, bool)> {
        let (mut a, mut percent) = self.sign()?;
        loop {
            let o = match self.op(&['×', '÷']) {
                Some(o) => o,
                // 2π e 3(4+1): multiplica sem sinal.
                None if matches!(self.t.peek(), Some(Tok::Num(_) | Tok::Name(_) | Tok::Op('(' | 'π' | '√'))) => '×',
                None => return Ok((a, percent)),
            };
            let b = self.sign()?.0;
            percent = false;
            if o == '÷' && b == 0.0 {
                return Err(if a == 0.0 { Oops::Undefined } else { Oops::ByZero });
            }
            a = if o == '×' { a * b } else { a / b };
        }
    }
    fn sign(&mut self) -> Res<(f64, bool)> {
        match self.op(&['−', '+']) {
            Some('−') => self.sign().map(|(v, p)| (-v, p)),
            Some(_) => self.sign(),
            None => self.power(),
        }
    }
    fn power(&mut self) -> Res<(f64, bool)> {
        let mut a = self.atom()?;
        let mut percent = false;
        while let Some(o) = self.op(&['%', '!', '²', '³']) {
            match o {
                '%' => (a, percent) = (a / 100.0, true),
                '²' => a *= a,
                '³' => a = a * a * a,
                _ => a = factorial(a)?,
            }
        }
        if self.op(&['^']).is_some() {
            // 2^3^2 é 2^(3^2), e 2^−1 vale.
            let b = self.sign()?.0;
            a = a.powf(b);
            if a.is_nan() {
                return Err(Oops::Undefined);
            }
        }
        Ok((a, percent))
    }
    fn atom(&mut self) -> Res<f64> {
        match self.t.next().ok_or(Oops::Unfinished)? {
            Tok::Num(v) => Ok(v),
            Tok::Op('π') => Ok(std::f64::consts::PI),
            Tok::Op('√') => {
                let v = self.atom()?;
                if v < 0.0 { Err(Oops::Undefined) } else { Ok(v.sqrt()) }
            }
            Tok::Op('(') => {
                let v = self.sum()?;
                // O parêntese que falta no fim fica por conta da calculadora.
                if self.op(&[')']).is_none() && self.t.peek().is_some() {
                    return Err(Oops::Unfinished);
                }
                Ok(v)
            }
            Tok::Name(n) => {
                if n == "e" {
                    return Ok(std::f64::consts::E);
                }
                let v = self.atom()?;
                self.function(&n, v)
            }
            Tok::Op(_) => Err(Oops::Unfinished),
        }
    }
    fn function(&self, n: &str, v: f64) -> Res<f64> {
        let turn = if self.degrees { std::f64::consts::PI / 180.0 } else { 1.0 };
        // O seno de 180° é zero, e não 0,0000000000000001.
        let clean = |v: f64| if v.abs() < 1e-15 { 0.0 } else { v };
        let r = match n {
            "sen" | "sin" => clean((v * turn).sin()),
            "cos" => clean((v * turn).cos()),
            "tan" | "tg" => {
                if (v * turn).cos().abs() < 1e-15 {
                    return Err(Oops::Undefined);
                }
                clean((v * turn).tan())
            }
            "sen⁻¹" => v.asin() / turn,
            "cos⁻¹" => v.acos() / turn,
            "tan⁻¹" => v.atan() / turn,
            "ln" if v > 0.0 => v.ln(),
            "log" if v > 0.0 => v.log10(),
            "abs" => v.abs(),
            "ln" | "log" => return Err(Oops::Undefined),
            _ => return Err(Oops::Unfinished),
        };
        if r.is_nan() { Err(Oops::Undefined) } else { Ok(r) }
    }
}
fn factorial(v: f64) -> Res<f64> {
    if v < 0.0 || v.fract() != 0.0 {
        return Err(Oops::Undefined);
    }
    if v > 170.0 {
        return Err(Oops::TooBig);
    }
    Ok((1..=v as u32).fold(1.0, |a, i| a * i as f64))
}

pub fn solve(s: &str, degrees: bool) -> Res<f64> {
    let mut r = Read { t: tokens(s)?.into_iter().peekable(), degrees };
    let v = r.sum()?;
    if r.t.peek().is_some() {
        return Err(Oops::Unfinished);
    }
    if v.is_nan() {
        return Err(Oops::Undefined);
    }
    if v.is_infinite() {
        return Err(Oops::TooBig);
    }
    Ok(v)
}

/// Pontos a cada três algarismos.
pub fn group(whole: &str) -> String {
    let n = whole.len();
    let mut s = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (n - i) % 3 == 0 {
            s.push('.');
        }
        s.push(c);
    }
    s
}
/// Como se escreve no Brasil, sem as sobras do arredondamento do computador.
pub fn show(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    let sign = if v < 0.0 { "−" } else { "" };
    if !(1e-9..1e15).contains(&a) {
        let s = format!("{a:.9e}");
        let (m, e) = s.split_once('e').unwrap();
        let m = if m.contains('.') { m.trim_end_matches('0').trim_end_matches('.') } else { m };
        let e = if let Some(e) = e.strip_prefix('-') { format!("−{e}") } else { format!("+{e}") };
        return format!("{sign}{}E{e}", m.replace('.', ","));
    }
    let digits = (13 - a.log10().floor() as i32).clamp(0, 20) as usize;
    let s = format!("{a:.digits$}");
    let (w, f) = s.split_once('.').unwrap_or((&s, ""));
    let f = f.trim_end_matches('0');
    format!("{sign}{}{}{f}", group(w), if f.is_empty() { "" } else { "," })
}

/// Contas com inteiros de 64 bits, na base em que a pessoa escreve.
pub fn bits(s: &str, base: u32) -> Res<i64> {
    let c: Vec<char> = s.chars().filter(|c| !c.is_whitespace() && *c != '.').collect();
    let mut i = 0;
    let v = level(&c, &mut i, base, 0)?;
    if i < c.len() { Err(Oops::Unfinished) } else { Ok(v) }
}
/// Do que se junta por último para o que se junta primeiro.
const LEVELS: [&[&str]; 6] = [&["OU"], &["XOU"], &["E⃗"], &["<<", ">>"], &["+", "−"], &["×", "÷", "%"]];
fn level(c: &[char], i: &mut usize, base: u32, n: usize) -> Res<i64> {
    if n == LEVELS.len() {
        return unit(c, i, base);
    }
    let mut a = level(c, i, base, n + 1)?;
    'more: loop {
        for o in LEVELS[n] {
            let w: Vec<char> = o.chars().collect();
            if c[*i..].starts_with(&w) {
                *i += w.len();
                let b = level(c, i, base, n + 1)?;
                a = match *o {
                    "OU" => a | b,
                    "XOU" => a ^ b,
                    "E⃗" => a & b,
                    "<<" => if (0..64).contains(&b) { a << b } else { 0 },
                    ">>" => a >> b.clamp(0, 63),
                    "+" => a.wrapping_add(b),
                    "−" => a.wrapping_sub(b),
                    "×" => a.wrapping_mul(b),
                    _ if b == 0 => return Err(Oops::ByZero),
                    "÷" => a.wrapping_div(b),
                    _ => a.wrapping_rem(b),
                };
                continue 'more;
            }
        }
        return Ok(a);
    }
}
fn unit(c: &[char], i: &mut usize, base: u32) -> Res<i64> {
    match c.get(*i) {
        Some('−') => {
            *i += 1;
            unit(c, i, base).map(i64::wrapping_neg)
        }
        Some('~') => {
            *i += 1;
            unit(c, i, base).map(|v| !v)
        }
        Some('(') => {
            *i += 1;
            let v = level(c, i, base, 0)?;
            match c.get(*i) {
                Some(')') => *i += 1,
                None => {}
                _ => return Err(Oops::Unfinished),
            }
            Ok(v)
        }
        _ => {
            let from = *i;
            // O "E" de uma conta tem uma seta em cima; o do hexadecimal, não.
            while c.get(*i).is_some_and(|x| x.is_digit(base)) && c.get(*i + 1) != Some(&'\u{20D7}') {
                *i += 1;
            }
            if from == *i {
                return Err(Oops::Unfinished);
            }
            let s: String = c[from..*i].iter().collect();
            // FFFFFFFFFFFFFFFF é −1.
            u64::from_str_radix(&s, base).map(|v| v as i64).map_err(|_| Oops::TooBig)
        }
    }
}
pub fn in_base(v: i64, base: u32) -> String {
    let chunk = |s: String, n: usize| {
        let c: Vec<char> = s.chars().rev().collect();
        c.chunks(n).map(|p| p.iter().collect::<String>()).collect::<Vec<_>>().join(" ").chars().rev().collect::<String>()
    };
    match base {
        16 => chunk(format!("{v:X}"), 4),
        8 => chunk(format!("{v:o}"), 3),
        2 => chunk(format!("{v:b}"), 4),
        _ => format!("{}{}", if v < 0 { "−" } else { "" }, group(&v.unsigned_abs().to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(e: &str) -> String {
        solve(e, true).map(show).unwrap_or_else(|e| format!("{e:?}"))
    }
    #[test]
    fn contas() {
        assert_eq!(s("0,1 + 0,2"), "0,3");
        assert_eq!(s("2 + 3 × 4"), "14");
        assert_eq!(s("(2 + 3) × 4"), "20");
        assert_eq!(s("(2 + 3"), "5");
        assert_eq!(s("1.234,5 × 2"), "2.469");
        assert_eq!(s("200 + 10%"), "220");
        assert_eq!(s("200 − 10%"), "180");
        assert_eq!(s("200 × 10%"), "20");
        assert_eq!(s("50%"), "0,5");
        assert_eq!(s("−3²"), "−9");
        assert_eq!(s("2^3^2"), "512");
        assert_eq!(s("2^−1"), "0,5");
        assert_eq!(s("10 ÷ 3"), "3,3333333333333");
        assert_eq!(s("1 ÷ 3 × 3"), "1");
        assert_eq!(s("9 − −1"), "10");
    }
    #[test]
    fn cientifica() {
        assert_eq!(s("sen(30)"), "0,5");
        assert_eq!(s("sen(180)"), "0");
        assert_eq!(s("cos(90)"), "0");
        assert_eq!(s("tan(90)"), "Undefined");
        assert_eq!(s("tan(45)"), "1");
        assert_eq!(s("sen⁻¹(1)"), "90");
        assert_eq!(s("√(16) + √9"), "7");
        assert_eq!(s("5!"), "120");
        assert_eq!(s("2π"), "6,2831853071796");
        assert_eq!(s("3(4 + 1)"), "15");
        assert_eq!(s("ln(e)"), "1");
        assert_eq!(s("log(1000)"), "3");
        assert_eq!(show(solve("sen(π ÷ 2)", false).unwrap()), "1");
    }
    #[test]
    fn erros_e_grandes() {
        assert_eq!(s("1 ÷ 0"), "ByZero");
        assert_eq!(s("√(−1)"), "Undefined");
        assert_eq!(s("2 +"), "Unfinished");
        assert_eq!(s("171!"), "TooBig");
        assert_eq!(s("10^20"), "1E+20");
        assert_eq!(s("1E+20 ÷ 10"), "1E+19");
        assert_eq!(s("1 ÷ 10^12"), "1E−12");
        assert_eq!(s("999999999999 + 1"), "1.000.000.000.000");
        assert_eq!(s("1E−12 × 10^12"), "1");
    }
    #[test]
    fn programador() {
        assert_eq!(bits("FF + 1", 16), Ok(256));
        assert_eq!(bits("C E⃗ A", 16), Ok(8));
        assert_eq!(bits("CE E⃗ F", 16), Ok(14));
        assert_eq!(bits("1100 OU 11", 2), Ok(15));
        assert_eq!(bits("6 XOU 3", 10), Ok(5));
        assert_eq!(bits("1 << 4 + 1", 10), Ok(32));
        assert_eq!(bits("~0", 10), Ok(-1));
        assert_eq!(bits("7 ÷ 0", 10), Err(Oops::ByZero));
        assert_eq!(in_base(-1, 16), "FFFF FFFF FFFF FFFF");
        assert_eq!(in_base(255, 2), "1111 1111");
        assert_eq!(in_base(-1500, 10), "−1.500");
    }
}
