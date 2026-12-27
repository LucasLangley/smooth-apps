//! O texto de uma nota enquanto se escreve. No campo, as marcas de lista são espaços de larguras
//! diferentes, em cima dos quais a janela desenha a caixa ou o ponto; no disco são "- ", "[ ] " e "[x] ".
use smooth_base::field::Field;
use smooth_shapes::color::{rgb, Color, Palette};
use std::time::Instant;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub const TODO: char = '\u{2003}';
pub const DONE: char = '\u{2001}';
pub const DOT: char = '\u{2002}';
const MARKS: [(char, &str); 3] = [(TODO, "[ ] "), (DONE, "[x] "), (DOT, "- ")];

pub fn is_mark(c: char) -> bool {
    MARKS.iter().any(|m| m.0 == c)
}
fn read_mark(s: &str) -> Option<(char, usize)> {
    [("[] ", TODO), ("[X] ", DONE)].into_iter().chain(MARKS.map(|m| (m.1, m.0))).find(|m| s.starts_with(m.0)).map(|m| (m.1, m.0.len()))
}
/// Do disco, ou de fora, para o campo.
pub fn show(s: &str) -> String {
    let s: String = s.replace("\r\n", "\n").chars().map(|c| if is_mark(c) { ' ' } else { c }).filter(|c| matches!(c, '\n' | '\t') || !c.is_control()).collect();
    let line = |l: &str| read_mark(l).map_or(l.to_string(), |(c, n)| format!("{c} {}", &l[n..]));
    s.split('\n').map(line).collect::<Vec<_>>().join("\n")
}
fn with(s: &str, names: [&str; 3]) -> String {
    let line = |l: &str| MARKS.iter().zip(names).find_map(|(m, n)| Some(format!("{n}{}", l.strip_prefix(m.0)?.strip_prefix(' ')?))).unwrap_or(l.into());
    s.split('\n').map(line).collect::<Vec<_>>().join("\n")
}
/// Do campo para o disco, ou para copiar.
pub fn plain(s: &str) -> String {
    with(s, MARKS.map(|m| m.1))
}
/// Sem as marcas, para uma frase.
pub fn bare(s: &str) -> String {
    with(&show(s), [""; 3])
}
/// Uma linha do campo sem a marca, e qual era.
pub fn cut(s: &str) -> (Option<char>, &str) {
    let c = s.chars().next().filter(|c| is_mark(*c));
    (c, c.map_or(s, |c| s[c.len_utf8()..].trim_start()))
}

fn chars(f: &Field) -> Vec<char> {
    f.string().chars().collect()
}
/// O começo e o fim da linha em que está esta letra.
fn line(t: &[char], at: usize) -> (usize, usize) {
    let a = t[..at].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
    (a, t[at..].iter().position(|c| *c == '\n').map_or(t.len(), |i| at + i))
}
fn mark(t: &[char], from: usize) -> Option<char> {
    t.get(from).copied().filter(|c| is_mark(*c) && t.get(from + 1) == Some(&' '))
}
/// O outro lado do trecho marcado.
fn anchor(f: &Field) -> usize {
    let (a, b) = f.span();
    if f.caret == a { b } else { a }
}
/// Troca um pedaço e deixa o cursor onde estava no texto.
fn swap(f: &mut Field, a: usize, b: usize, s: &str) {
    let n = s.chars().count();
    let go = |i: usize| if i >= b { i + n - (b - a) } else { i.min(a + n) };
    let (from, to) = (go(anchor(f)), go(f.caret));
    f.mark(a, b);
    f.insert(s);
    f.mark(from, to);
}
/// O cursor nunca para antes da marca de uma linha.
pub fn settle(f: &mut Field, back: bool) {
    let t = chars(f);
    let (a, _) = line(&t, f.caret);
    if f.span().0 == f.span().1 && f.caret < a + 2 && mark(&t, a).is_some() {
        let to = if back && a > 0 { a - 1 } else { a + 2 };
        f.mark(to, to);
    }
}
/// Uma marca só vale no começo da linha e com o espaço dela.
fn clean(f: &mut Field) {
    let t = chars(f);
    for i in (0..t.len()).rev().filter(|i| is_mark(t[*i])) {
        if i > 0 && t[i - 1] != '\n' || t.get(i + 1) != Some(&' ') {
            swap(f, i, i + 1, "");
        }
    }
}
pub fn write(f: &mut Field, c: char) {
    let t = chars(f);
    let (from, to) = f.span();
    let (a, _) = line(&t, from);
    if c == '\r' || c == '\n' {
        match mark(&t, a).filter(|_| from == to && from >= a + 2) {
            // Numa linha de lista vazia, Enter sai da lista.
            Some(_) if line(&t, from).1 == a + 2 => swap(f, a, a + 2, ""),
            Some(m) => f.insert(&format!("\n{} ", if m == DONE { TODO } else { m })),
            None => f.insert("\n"),
        }
    } else {
        f.insert(&c.to_string());
        if c == ' ' && from == to {
            let s = f.part(a, f.caret);
            if let Some((m, _)) = read_mark(&s).filter(|m| m.1 == s.len()) {
                let end = f.caret;
                f.mark(a, end);
                f.insert(&format!("{m} "));
            }
        }
    }
    clean(f);
}
pub fn paste(f: &mut Field, s: &str) {
    let s: String = s.chars().take(50_000).collect();
    f.insert(&show(&s));
    clean(f);
}
fn word(t: &[char], from: usize, right: bool) -> usize {
    let kind = |c: char| if c.is_whitespace() { 0 } else if c.is_alphanumeric() || c == '_' { 1 } else { 2 };
    let mut i = from;
    if right {
        let k = t.get(i).map(|c| kind(*c));
        while i < t.len() && Some(kind(t[i])) == k && k != Some(0) {
            i += 1;
        }
        while i < t.len() && kind(t[i]) == 0 && (t[i] != '\n' || i == from) {
            i += 1;
        }
    } else {
        while i > 0 && kind(t[i - 1]) == 0 && (t[i - 1] != '\n' || i == from) {
            i -= 1;
        }
        let k = i.checked_sub(1).map(|j| kind(t[j]));
        while i > 0 && Some(kind(t[i - 1])) == k && k != Some(0) {
            i -= 1;
        }
    }
    i
}
/// As teclas que mudam ou andam; as de subir e descer são de quem sabe onde as linhas quebram.
pub fn key(f: &mut Field, k: VIRTUAL_KEY, ctrl: bool, shift: bool) {
    let t = chars(f);
    let (from, to) = f.span();
    let (a, _) = line(&t, f.caret);
    match k {
        // Logo depois da marca, apagar tira a marca.
        VK_BACK if from == to && from == a + 2 && mark(&t, a).is_some() => swap(f, a, a + 2, ""),
        VK_BACK | VK_DELETE if ctrl && from == to => {
            let i = word(&t, from, k == VK_DELETE);
            f.mark(from, i);
            f.insert("");
        }
        VK_LEFT | VK_RIGHT if ctrl => {
            let i = word(&t, f.caret, k == VK_RIGHT);
            f.mark(if shift { anchor(f) } else { i }, i);
        }
        _ => {
            f.key(k, ctrl, shift);
        }
    }
    clean(f);
    settle(f, k == VK_LEFT || k == VK_BACK);
}
pub fn pick_word(f: &mut Field, at: usize) {
    let t = chars(f);
    let ok = |c: &char| c.is_alphanumeric() || *c == '_';
    let a = t[..at].iter().rposition(|c| !ok(c)).map_or(0, |i| i + 1);
    let b = t[at..].iter().position(|c| !ok(c)).map_or(t.len(), |i| at + i);
    f.mark(a, b);
}
/// Os começos das linhas tocadas pelo trecho marcado.
fn lines(f: &Field) -> Vec<usize> {
    let t = chars(f);
    let (from, to) = f.span();
    let mut v = vec![line(&t, from).0];
    v.extend((from..to).filter(|i| t[*i] == '\n').map(|i| i + 1));
    v
}
/// Nada, caixa, ponto, e nada de novo.
pub fn cycle(f: &mut Field) {
    let v = lines(f);
    let new = match mark(&chars(f), v[0]) {
        None => Some(TODO),
        Some(DOT) => None,
        Some(_) => Some(DOT),
    };
    for a in v.into_iter().rev() {
        let old = mark(&chars(f), a).map_or(0, |_| 2);
        swap(f, a, a + old, &new.map_or(String::new(), |c| format!("{c} ")));
    }
    settle(f, false);
}
/// Marca como feita, ou desmarca, a linha que começa em `a`.
pub fn check(f: &mut Field, a: usize) {
    match mark(&chars(f), a) {
        Some(TODO) => swap(f, a, a + 1, &DONE.to_string()),
        Some(DONE) => swap(f, a, a + 1, &TODO.to_string()),
        _ => {}
    }
}
pub fn check_here(f: &mut Field) {
    let v = lines(f);
    let t = chars(f);
    let all = v.iter().all(|a| mark(&t, *a) != Some(TODO));
    v.into_iter().filter(|a| mark(&t, *a) == Some(if all { DONE } else { TODO })).for_each(|a| check(f, a));
}
/// Cada linha com marca: qual, onde começa e onde acaba, em UTF-16; e onde começa, em letras.
pub fn marks(s: &str) -> Vec<(char, usize, usize, usize)> {
    let (mut v, mut u, mut n) = (vec![], 0, 0);
    for l in s.split('\n') {
        let (lu, ln) = (l.encode_utf16().count(), l.chars().count());
        if let Some(c) = l.chars().next().filter(|c| is_mark(*c)) {
            v.push((c, u, u + lu, n));
        }
        (u, n) = (u + lu + 1, n + ln + 1);
    }
    v
}

/// Desfazer e refazer. O que se digita sem parar volta de uma vez.
#[derive(Default)]
pub struct Past {
    back: Vec<(String, usize)>,
    next: Vec<(String, usize)>,
    typing: Option<Instant>,
}
impl Past {
    /// Como estava antes de uma mudança.
    pub fn push(&mut self, was: (String, usize), typing: bool, now: Instant) {
        let same = typing && self.typing.is_some_and(|t| now.duration_since(t).as_millis() < 900);
        self.typing = typing.then_some(now);
        self.next.clear();
        if !same {
            self.back.push(was);
            if self.back.len() > 300 {
                self.back.remove(0);
            }
        }
    }
    pub fn go(&mut self, f: &mut Field, redo: bool) -> bool {
        let (from, to) = if redo { (&mut self.next, &mut self.back) } else { (&mut self.back, &mut self.next) };
        let Some((s, at)) = from.pop() else { return false };
        to.push((f.string(), f.caret));
        *f = Field::new(&s);
        f.mark(at, at);
        self.typing = None;
        true
    }
}

/// As cores de uma nota: o papel, a faixa de cima, e o que se escreve nele.
pub struct Ink {
    pub back: Color,
    pub strip: Color,
    pub pal: Palette,
}
pub fn ink(color: u8, dark: bool) -> Ink {
    let (h, s) = [(48.0, 1.0), (125.0, 0.62), (208.0, 0.9), (336.0, 0.9), (268.0, 0.9), (220.0, 0.12)][color as usize % 6];
    let c = |s2: f32, l: f32| Color::from_hsl(h, s * s2, l);
    let (back, strip, accent) = if dark { (c(0.32, 0.165), c(0.36, 0.225), c(0.75, 0.7)) } else { (c(0.95, if color == 0 { 0.82 } else { 0.89 }), c(0.88, if color == 0 { 0.74 } else { 0.82 }), c(0.75, 0.32)) };
    let mut pal = Palette::new(dark, accent, 0.62);
    (pal.solid, pal.text) = (back, if dark { rgb(0xf4f4f2) } else { rgb(0x1b1a17) });
    Ink { back, strip, pal }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn typed(s: &str) -> Field {
        let mut f = Field::default();
        s.chars().for_each(|c| write(&mut f, c));
        f
    }
    #[test]
    fn marcas_vao_e_voltam() {
        for s in ["", "oi", "- a\n- b", "[ ] pão\n[x] leite\n\nfim - não [ ] é lista", "[ ] ", "-sem espaço\n [ ] recuada"] {
            assert_eq!(plain(&show(s)), s);
        }
        assert_eq!(plain(&show("[X] a\r\n[] b\u{2003}c")), "[x] a\n[ ] b c");
        assert_eq!(bare("[ ] a\n[x] b\n- c"), "a\nb\nc");
        assert_eq!((cut(&show("[x] é")), cut("é")), ((Some(DONE), "é"), (None, "é")));
    }
    #[test]
    fn escrever_listas() {
        assert_eq!(plain(&typed("- pão\nleite\n\nfim").string()), "- pão\n- leite\nfim");
        assert_eq!(plain(&typed("[ ] a\nb").string()), "[ ] a\n[ ] b");
        // No meio da linha é só texto.
        assert_eq!(typed("a - b").string(), "a - b");
        // Depois de uma feita, a próxima começa por fazer.
        let mut f = typed("[x] a");
        write(&mut f, '\r');
        assert_eq!(plain(&f.string()), "[x] a\n[ ] ");
        key(&mut f, VK_BACK, false, false);
        assert_eq!(plain(&f.string()), "[x] a\n");
    }
    #[test]
    fn o_cursor_pula_a_marca() {
        let mut f = typed("ab\n- cd");
        for _ in 0..2 {
            key(&mut f, VK_LEFT, false, false);
        }
        assert_eq!(f.caret, 5);
        key(&mut f, VK_LEFT, false, false);
        assert_eq!(f.caret, 2);
        key(&mut f, VK_RIGHT, false, false);
        assert_eq!(f.caret, 5);
        // Juntar as linhas desfaz a marca do meio.
        f.mark(2, 2);
        key(&mut f, VK_DELETE, false, false);
        assert_eq!((f.string().as_str(), f.caret), ("ab cd", 2));
    }
    #[test]
    fn alternar_e_marcar() {
        let mut f = typed("um");
        for s in ["[ ] um", "- um", "um"] {
            cycle(&mut f);
            assert_eq!((plain(&f.string()).as_str(), f.caret), (s, if s == "um" { 2 } else { 4 }));
        }
        let mut f = Field::new("a\nb\nc");
        f.mark(0, 3);
        cycle(&mut f);
        assert_eq!(plain(&f.string()), "[ ] a\n[ ] b\nc");
        check(&mut f, 0);
        assert_eq!(plain(&f.string()), "[x] a\n[ ] b\nc");
        f.mark(0, 7);
        check_here(&mut f);
        assert_eq!(plain(&f.string()), "[x] a\n[x] b\nc");
        check_here(&mut f);
        assert_eq!(plain(&f.string()), "[ ] a\n[ ] b\nc");
        assert_eq!(marks("é\n\u{2003} 😀\nx"), [(TODO, 2, 6, 2)]);
    }
    #[test]
    fn palavras() {
        let t: Vec<char> = "uma casa, azul\nfim".chars().collect();
        assert_eq!((word(&t, 0, true), word(&t, 4, true), word(&t, 14, false), word(&t, 4, false)), (4, 8, 10, 0));
        let mut f = Field::new("uma casa azul");
        key(&mut f, VK_BACK, true, false);
        assert_eq!(f.string(), "uma casa ");
        pick_word(&mut f, 5);
        assert_eq!(f.marked(), "casa");
    }
    #[test]
    fn desfazer() {
        let (mut p, mut f, t) = (Past::default(), Field::new(""), Instant::now());
        for (i, c) in "oi".chars().enumerate() {
            p.push((f.string(), f.caret), true, t + std::time::Duration::from_millis(i as u64 * 100));
            write(&mut f, c);
        }
        p.push((f.string(), f.caret), false, t);
        paste(&mut f, " mundo");
        assert!(p.go(&mut f, false) && f.string() == "oi");
        assert!(p.go(&mut f, false) && f.string().is_empty() && !p.go(&mut f, false));
        assert!(p.go(&mut f, true) && p.go(&mut f, true) && f.string() == "oi mundo" && !p.go(&mut f, true));
    }
    #[test]
    fn da_para_ler_em_todas_as_cores() {
        for dark in [false, true] {
            for c in 0..6 {
                let i = ink(c, dark);
                assert!(i.pal.text.contrast(i.back) > 9.0 && i.pal.text.contrast(i.strip) > 7.0, "{c} {dark}");
                assert!(i.pal.accent.contrast(i.back) > 4.0, "{c} {dark} {}", i.pal.accent.contrast(i.back));
            }
        }
    }
}
