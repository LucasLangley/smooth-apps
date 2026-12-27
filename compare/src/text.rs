//! Um texto em linhas, cada uma com o seu fim, e o que muda entre dois textos.
use crate::diff::{self, Hunk};
use smooth_base::tr;
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enc {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Ansi,
}
impl Enc {
    pub fn name(self) -> &'static str {
        match self {
            Enc::Utf8 => "UTF-8",
            Enc::Utf8Bom => tr!("UTF-8 com BOM"),
            Enc::Utf16Le => "UTF-16 LE",
            Enc::Utf16Be => "UTF-16 BE",
            Enc::Ansi => "Windows-1252",
        }
    }
}
/// O que o Windows-1252 põe entre 0x80 e 0x9F; os buracos ficam como estão, para voltar iguais.
const HIGH: [u16; 32] = [0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178];

pub fn decode(b: &[u8]) -> (String, Enc) {
    let wide = |b: &[u8], big: bool| {
        let u: Vec<u16> = b.chunks_exact(2).map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&u)
    };
    match b {
        [0xEF, 0xBB, 0xBF, rest @ ..] if std::str::from_utf8(rest).is_ok() => return (String::from_utf8_lossy(rest).into_owned(), Enc::Utf8Bom),
        [0xFF, 0xFE, rest @ ..] if rest.len() % 2 == 0 => return (wide(rest, false), Enc::Utf16Le),
        [0xFE, 0xFF, rest @ ..] if rest.len() % 2 == 0 => return (wide(rest, true), Enc::Utf16Be),
        _ => {}
    }
    if let Ok(s) = std::str::from_utf8(b) {
        return (s.to_string(), Enc::Utf8);
    }
    (b.iter().map(|c| if (0x80..0xA0).contains(c) { char::from_u32(HIGH[*c as usize - 0x80] as u32).unwrap() } else { *c as char }).collect(), Enc::Ansi)
}
/// `None` se há sinais que esta codificação não tem.
pub fn encode(s: &str, e: Enc) -> Option<Vec<u8>> {
    Some(match e {
        Enc::Utf8 => s.as_bytes().to_vec(),
        Enc::Utf8Bom => [&[0xEF, 0xBB, 0xBF], s.as_bytes()].concat(),
        Enc::Utf16Le => [0xFEFFu16].into_iter().chain(s.encode_utf16()).flat_map(|u| u.to_le_bytes()).collect(),
        Enc::Utf16Be => [0xFEFFu16].into_iter().chain(s.encode_utf16()).flat_map(|u| u.to_be_bytes()).collect(),
        Enc::Ansi => s
            .chars()
            .map(|c| match c as u32 {
                u @ (0..=0x7F | 0xA0..=0xFF) => Some(u as u8),
                u => HIGH.iter().position(|h| *h as u32 == u).map(|i| 0x80 + i as u8),
            })
            .collect::<Option<_>>()?,
    })
}

/// Como uma linha termina. Só a última pode não ter fim.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum End {
    None,
    Lf,
    CrLf,
    Cr,
}
impl End {
    pub fn sign(self) -> &'static str {
        ["", "\n", "\r\n", "\r"][self as usize]
    }
    pub fn name(self) -> &'static str {
        ["", "LF", "CRLF", "CR"][self as usize]
    }
}
#[derive(Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub end: End,
}
pub type Lines = Vec<Arc<Line>>;
pub fn split(s: &str) -> Lines {
    let (mut v, mut rest) = (vec![], s);
    while !rest.is_empty() {
        let i = rest.find(['\n', '\r']).unwrap_or(rest.len());
        let end = match &rest.as_bytes()[i..] {
            [] => End::None,
            [b'\n', ..] => End::Lf,
            [_, b'\n', ..] => End::CrLf,
            _ => End::Cr,
        };
        v.push(Arc::new(Line { text: rest[..i].into(), end }));
        rest = &rest[i + end.sign().len()..];
    }
    v
}
pub fn join(v: &[Arc<Line>]) -> String {
    let mut s = String::with_capacity(v.iter().map(|l| l.text.len() + 2).sum());
    for l in v {
        s.push_str(&l.text);
        s.push_str(l.end.sign());
    }
    s
}
/// O fim de linha mais usado, e se há mais de um tipo.
pub fn main_end(v: &[Arc<Line>]) -> (End, bool) {
    let n = |e: End| v.iter().filter(|l| l.end == e).count();
    let (lf, crlf, cr) = (n(End::Lf), n(End::CrLf), n(End::Cr));
    let e = if lf > crlf && lf >= cr { End::Lf } else if cr > crlf { End::Cr } else { End::CrLf };
    (e, [lf, crlf, cr].iter().filter(|n| **n > 0).count() > 1)
}

/// O que não conta como diferença.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    pub space: bool,
    pub case: bool,
    pub end: bool,
}
impl Rules {
    pub fn key(&self, s: &str) -> String {
        let s = if self.space { s.split_whitespace().collect::<Vec<_>>().join(" ") } else { s.to_string() };
        if self.case { s.to_lowercase() } else { s }
    }
}
pub const NONE: u32 = u32::MAX;
/// Uma linha da tela: a linha de cada lado, e o trecho a que ela pertence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub a: u32,
    pub b: u32,
    pub hunk: u32,
}
#[derive(Default)]
pub struct Match {
    pub hunks: Vec<Hunk>,
    pub rows: Vec<Row>,
    /// A linha da tela em que cada trecho começa, e quantas ele ocupa.
    pub spots: Vec<Range<usize>>,
}
/// Quanto uma linha combina com o começo de um trecho: depois de uma linha vazia, e menos recuada.
fn rank(v: &[Arc<Line>], i: usize) -> i32 {
    let Some(l) = v.get(i) else { return 0 };
    let blank = |l: &Line| l.text.trim().is_empty();
    let fresh = if i == 0 || blank(&v[i - 1]) { 60 } else { 0 };
    if blank(l) {
        return fresh - 45;
    }
    fresh - l.text.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum::<i32>().min(40)
}
pub fn compare(a: &[Arc<Line>], b: &[Arc<Line>], how: Rules) -> Match {
    let key = |l: &Arc<Line>| (how.key(&l.text), if how.end { End::None } else { l.end });
    let (ia, ib) = diff::ids(a.iter().map(key), b.iter().map(key));
    let mut hunks = diff::hunks(&ia, &ib);
    diff::slide(&mut hunks, &ia, &ib, &|i| rank(a, i), &|i| rank(b, i));
    let (mut rows, mut spots) = (Vec::with_capacity(a.len().max(b.len())), Vec::with_capacity(hunks.len()));
    let (mut i, mut j, mut work) = (0, 0, 3_000_000);
    let row = |a: Option<usize>, b: Option<usize>, h: u32| Row { a: a.map_or(NONE, |i| i as u32), b: b.map_or(NONE, |i| i as u32), hunk: h };
    for (n, h) in hunks.iter().enumerate() {
        rows.extend((i..h.a.start).zip(j..).map(|(x, y)| row(Some(x), Some(y), NONE)));
        let from = rows.len();
        let text = |v: &[Arc<Line>], r: &Range<usize>| -> Vec<usize> { r.clone().filter(|i| *i < v.len()).collect() };
        let (la, lb) = (text(a, &h.a), text(b, &h.b));
        let (ta, tb): (Vec<&str>, Vec<&str>) = (la.iter().map(|i| a[*i].text.as_str()).collect(), lb.iter().map(|i| b[*i].text.as_str()).collect());
        rows.extend(diff::pair(&ta, &tb, &mut work).into_iter().map(|(x, y)| row(x.map(|x| x + h.a.start), y.map(|y| y + h.b.start), n as u32)));
        spots.push(from..rows.len());
        (i, j) = (h.a.end, h.b.end);
    }
    rows.extend((i..a.len()).zip(j..).map(|(x, y)| row(Some(x), Some(y), NONE)));
    Match { hunks, rows, spots }
}
/// Uma troca de linhas num dos lados, que se pode desfazer.
#[derive(Clone)]
pub struct Edit {
    pub at: usize,
    pub old: Lines,
    pub new: Lines,
}
impl Edit {
    pub fn go(&self, v: &mut Lines) {
        v.splice(self.at..self.at + self.old.len(), self.new.iter().cloned());
    }
    pub fn back(&self, v: &mut Lines) {
        v.splice(self.at..self.at + self.new.len(), self.old.iter().cloned());
    }
}
/// Leva estas linhas de `from` para o lugar de `at` em `to`. Se o fim de linha não conta, fica o do
/// arquivo que recebe; e nunca sobra uma linha sem fim no meio.
pub fn take(from: &[Arc<Line>], r: Range<usize>, to: &[Arc<Line>], at: Range<usize>, how: Rules) -> Edit {
    let main = main_end(if to.iter().any(|l| l.end != End::None) { to } else { from }).0;
    let with = |l: &Arc<Line>, end: End| if l.end == end { l.clone() } else { Arc::new(Line { text: l.text.clone(), end }) };
    let last = at.end == to.len();
    let mut new: Lines = from[r].iter().map(|l| if how.end || l.end == End::None && !last { with(l, main) } else { l.clone() }).collect();
    // No fim do arquivo, com ou sem a última quebra: como já era.
    if let Some(l) = new.last_mut().filter(|_| last && how.end && to.last().is_some_and(|l| l.end == End::None)) {
        *l = with(l, End::None);
    }
    let mut start = at.start;
    if let Some(l) = start.checked_sub(1).map(|i| &to[i]).filter(|l| l.end == End::None && !new.is_empty()) {
        new.insert(0, with(l, main));
        start -= 1;
    }
    let n = new.len();
    for l in new.iter_mut().take(n.saturating_sub(1)) {
        if l.end == End::None {
            *l = with(l, main);
        }
    }
    Edit { at: start, old: to[start..at.end].to_vec(), new }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ALL: Rules = Rules { space: false, case: false, end: false };
    const EASY: Rules = Rules { space: true, case: true, end: true };
    #[test]
    fn linhas_vao_e_voltam() {
        for s in ["", "a", "a\n", "a\r\nb\rc\n\n\r\r\nfim", "\n", "\r"] {
            assert_eq!(join(&split(s)), s);
        }
        assert_eq!(split("a\n").len(), 1);
        assert_eq!(split("a\n\nb").iter().map(|l| l.end).collect::<Vec<_>>(), [End::Lf, End::Lf, End::None]);
        assert_eq!(main_end(&split("a\nb\nc\r\n")), (End::Lf, true));
        assert_eq!(main_end(&split("a")), (End::CrLf, false));
    }
    #[test]
    fn codificacoes() {
        for e in [Enc::Utf8Bom, Enc::Utf16Le, Enc::Utf16Be, Enc::Utf8] {
            let b = encode("ação € 😀\r\nfim", e).unwrap();
            assert_eq!(decode(&b), ("ação € 😀\r\nfim".to_string(), e));
        }
        let b = encode("preço “10 €”", Enc::Ansi).unwrap();
        assert_eq!(decode(&b), ("preço “10 €”".to_string(), Enc::Ansi));
        assert!(encode("😀", Enc::Ansi).is_none());
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(encode(&decode(&all).0, Enc::Ansi).unwrap(), all);
    }
    #[test]
    fn regras() {
        let n = |a: &str, b: &str, r: Rules| compare(&split(a), &split(b), r).hunks.len();
        assert_eq!(n("A  b\r\n", " a b\n", ALL), 1);
        assert_eq!(n("A  b\r\n", " a b\n", EASY), 0);
        assert_eq!(n("a\n", "a", ALL), 1);
        assert_eq!(n("a\n", "a", Rules { end: true, ..ALL }), 0);
        assert_eq!(n("a\n", "A\n", Rules { case: true, ..ALL }), 0);
        assert_eq!(n("ab\n", "a b\n", EASY), 1);
        assert_eq!(n("", "", ALL), 0);
    }
    /// As linhas da tela mostram cada linha dos dois textos uma vez, na ordem.
    fn whole(m: &Match, a: usize, b: usize) {
        let pick = |f: fn(&Row) -> u32| m.rows.iter().map(f).filter(|i| *i != NONE).collect::<Vec<_>>();
        assert_eq!(pick(|r| r.a), (0..a as u32).collect::<Vec<_>>());
        assert_eq!(pick(|r| r.b), (0..b as u32).collect::<Vec<_>>());
        for (n, s) in m.spots.iter().enumerate() {
            assert!(!s.is_empty() && m.rows[s.clone()].iter().all(|r| r.hunk == n as u32));
        }
        assert!(m.rows.iter().all(|r| r.hunk != NONE || r.a != NONE && r.b != NONE));
    }
    #[test]
    fn levar_tudo_deixa_igual() {
        let mut seed = 0x2545F4914F6CDD1Du64;
        let mut roll = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for t in 0..1500 {
            let mut text = |ends: &[&str]| {
                let n = roll(14);
                let mut s: String = (0..n).map(|_| ["a", "b c", "  b C", "", "fim x y z", "fim x y w"][roll(6) as usize].to_string() + ends[roll(ends.len() as u64) as usize]).collect();
                if roll(3) == 0 {
                    s.push_str("sem fim");
                }
                s
            };
            let ends: &[&str] = if t % 2 == 0 { &["\n"] } else { &["\n", "\r\n", "\r"] };
            let (a, b) = (split(&text(ends)), split(&text(ends)));
            for how in [ALL, EASY, Rules { end: true, ..ALL }] {
                let m = compare(&a, &b, how);
                whole(&m, a.len(), b.len());
                // De A para B, e de B para A, um trecho de cada vez, refazendo a comparação.
                for right in [true, false] {
                    let (mut x, mut y) = (a.clone(), b.clone());
                    let (mut edits, mut turns) = (vec![], 0);
                    loop {
                        let m = compare(&x, &y, how);
                        let Some(h) = m.hunks.get(m.hunks.len() / 2).cloned() else { break };
                        let e = if right { take(&x, h.a, &y, h.b, how) } else { take(&y, h.b, &x, h.a, how) };
                        e.go(if right { &mut y } else { &mut x });
                        for v in [&x, &y] {
                            assert!(v.iter().rev().skip(1).all(|l| l.end != End::None));
                        }
                        edits.push(e);
                        turns += 1;
                        assert!(turns < 60, "não termina: {:?} {:?} {how:?}", join(&a), join(&b));
                    }
                    if how == ALL {
                        assert_eq!(join(&x), join(&y));
                    }
                    for e in edits.iter().rev() {
                        e.back(if right { &mut y } else { &mut x });
                    }
                    assert_eq!((x, y), (a.clone(), b.clone()));
                }
            }
        }
    }
    #[test]
    fn cada_arquivo_com_o_seu_fim() {
        let how = Rules { end: true, ..ALL };
        let (a, b) = (split("um\ndois\ntres"), split("um\r\ntres"));
        let m = compare(&a, &b, how);
        let mut y = b.clone();
        take(&a, m.hunks[0].a.clone(), &b, m.hunks[0].b.clone(), how).go(&mut y);
        assert_eq!(join(&y), "um\r\ndois\r\ntres");
        let m = compare(&b, &a, how);
        let mut y = b.clone();
        assert_eq!(m.hunks.len(), 1);
        take(&a, 0..3, &b, 2..2, how).go(&mut y);
        assert_eq!(join(&y), "um\r\ntres\r\num\r\ndois\r\ntres");
    }
}
