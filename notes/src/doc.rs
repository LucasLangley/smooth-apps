//! O texto: linhas, edição com desfazer, busca e como ele vai para o arquivo.
use smooth_base::tr;

/// Linha, e byte dentro dela.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Pos {
    pub line: usize,
    pub at: usize,
}
pub fn pos(line: usize, at: usize) -> Pos {
    Pos { line, at }
}
/// A partir de `line`, `old` linhas viraram `new`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    pub line: usize,
    pub old: usize,
    pub new: usize,
}
#[derive(Clone, Debug)]
struct Edit {
    at: Pos,
    old: String,
    new: String,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    Type,
    Erase,
    Other,
}
#[derive(Clone, Debug)]
struct Step {
    id: u64,
    edits: Vec<Edit>,
    /// Cursor e a outra ponta do trecho marcado, antes de tudo.
    before: (Pos, Pos),
    why: Why,
}
pub struct Doc {
    pub lines: Vec<String>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    next: u64,
    saved: Option<u64>,
    /// A próxima letra começa outro passo de desfazer.
    sealed: bool,
    pub changes: Vec<Change>,
    /// Muda a cada edição.
    pub version: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enc {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Ansi,
}
impl Enc {
    pub const ALL: [Enc; 5] = [Enc::Utf8, Enc::Utf8Bom, Enc::Utf16Le, Enc::Utf16Be, Enc::Ansi];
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eol {
    CrLf,
    Lf,
    Cr,
}
impl Eol {
    pub fn name(self) -> &'static str {
        match self {
            Eol::CrLf => "Windows (CRLF)",
            Eol::Lf => "Unix (LF)",
            Eol::Cr => tr!("Mac antigo (CR)"),
        }
    }
    pub fn sign(self) -> &'static str {
        match self {
            Eol::CrLf => "\r\n",
            Eol::Lf => "\n",
            Eol::Cr => "\r",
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
/// O fim de linha mais usado, e se há mais de um tipo.
pub fn ending(s: &str) -> (Eol, bool) {
    let crlf = s.matches("\r\n").count();
    let (lf, cr) = (s.matches('\n').count() - crlf, s.matches('\r').count() - crlf);
    let e = if lf > crlf && lf >= cr { Eol::Lf } else if cr > crlf { Eol::Cr } else { Eol::CrLf };
    (e, [crlf, lf, cr].iter().filter(|n| **n > 0).count() > 1)
}
fn split(s: &str) -> Vec<String> {
    s.replace("\r\n", "\n").replace('\r', "\n").split('\n').map(String::from).collect()
}

impl Doc {
    pub fn new(s: &str) -> Doc {
        Doc { lines: split(s), undo: vec![], redo: vec![], next: 1, saved: Some(0), sealed: true, changes: vec![], version: 0 }
    }
    pub fn text(&self, eol: Eol) -> String {
        self.lines.join(eol.sign())
    }
    fn id(&self) -> u64 {
        self.undo.last().map_or(0, |s| s.id)
    }
    pub fn dirty(&self) -> bool {
        self.saved != Some(self.id())
    }
    pub fn mark_saved(&mut self) {
        self.saved = Some(self.id());
        self.sealed = true;
    }
    /// O que está aqui não é o que está no arquivo.
    pub fn mark_changed(&mut self) {
        self.saved = None;
    }
    pub fn seal(&mut self) {
        self.sealed = true;
    }
    pub fn end(&self) -> Pos {
        pos(self.lines.len() - 1, self.lines.last().unwrap().len())
    }
    pub fn clamp(&self, p: Pos) -> Pos {
        let line = p.line.min(self.lines.len() - 1);
        let l = &self.lines[line];
        let mut at = p.at.min(l.len());
        while !l.is_char_boundary(at) {
            at -= 1;
        }
        pos(line, at)
    }
    pub fn part(&self, a: Pos, b: Pos) -> String {
        if a.line == b.line {
            return self.lines[a.line][a.at..b.at].to_string();
        }
        let mut s = self.lines[a.line][a.at..].to_string();
        for l in &self.lines[a.line + 1..b.line] {
            s.push('\n');
            s += l;
        }
        s.push('\n');
        s + &self.lines[b.line][..b.at]
    }
    /// Quantos sinais há entre dois lugares, contando os fins de linha.
    pub fn count(&self, a: Pos, b: Pos) -> usize {
        if a.line == b.line {
            return self.lines[a.line][a.at..b.at].chars().count();
        }
        self.lines[a.line][a.at..].chars().count() + 1 + self.lines[a.line + 1..b.line].iter().map(|l| l.chars().count() + 1).sum::<usize>() + self.lines[b.line][..b.at].chars().count()
    }
    fn raw(&mut self, a: Pos, b: Pos, s: &str) -> Pos {
        let tail = self.lines[b.line].split_off(b.at);
        let mut new = s.split('\n');
        let first = new.next().unwrap();
        let mut fresh: Vec<String> = new.map(String::from).collect();
        self.version += 1;
        self.changes.push(Change { line: a.line, old: b.line - a.line + 1, new: fresh.len() + 1 });
        self.lines[a.line].truncate(a.at);
        self.lines[a.line] += first;
        let end = match fresh.last_mut() {
            Some(l) => {
                let at = l.len();
                *l += &tail;
                pos(a.line + fresh.len(), at)
            }
            None => {
                let at = self.lines[a.line].len();
                self.lines[a.line] += &tail;
                pos(a.line, at)
            }
        };
        self.lines.splice(a.line + 1..=b.line, fresh);
        end
    }
    /// Troca o que está entre `a` e `b`. `marks`: o cursor e a outra ponta, para voltar a eles.
    pub fn replace(&mut self, a: Pos, b: Pos, s: &str, marks: (Pos, Pos), why: Why) -> Pos {
        let s = &s.replace("\r\n", "\n").replace('\r', "\n");
        let old = self.part(a, b);
        if old.is_empty() && s.is_empty() {
            return a;
        }
        let end = self.raw(a, b, s);
        self.redo.clear();
        let e = Edit { at: a, old, new: s.clone() };
        // Letras seguidas voltam juntas; um espaço ou uma linha nova começa outro passo.
        let sealed = std::mem::take(&mut self.sealed);
        if let Some(l) = self.undo.last_mut().filter(|l| !sealed && l.why == why && why != Why::Other && l.edits.len() == 1) {
            let p = &mut l.edits[0];
            if why == Why::Type && e.old.is_empty() && !s.contains('\n') && !(s == " " && !p.new.ends_with(' ')) && !p.new.contains('\n') && e.at == pos(p.at.line, p.at.at + p.new.len()) {
                p.new += s;
                return end;
            }
            if why == Why::Erase && p.new.is_empty() && e.new.is_empty() && !e.old.contains('\n') && !p.old.contains('\n') {
                if pos(e.at.line, e.at.at + e.old.len()) == p.at {
                    p.old = e.old + &p.old;
                    p.at = e.at;
                    return end;
                }
                if e.at == p.at {
                    p.old += &e.old;
                    return end;
                }
            }
        }
        self.undo.push(Step { id: self.next, edits: vec![e], before: marks, why });
        self.next += 1;
        if self.undo.len() > 4000 {
            self.undo.remove(0);
        }
        end
    }
    /// Várias trocas num passo só. As posições são as de antes, em ordem.
    pub fn replace_all(&mut self, all: &[(Pos, Pos, String)], marks: (Pos, Pos)) {
        if all.is_empty() {
            return;
        }
        let mut edits = vec![];
        for (a, b, s) in all.iter().rev() {
            let old = self.part(*a, *b);
            self.raw(*a, *b, s);
            edits.push(Edit { at: *a, old, new: s.clone() });
        }
        self.redo.clear();
        self.undo.push(Step { id: self.next, edits, before: marks, why: Why::Other });
        self.next += 1;
        self.sealed = true;
    }
    fn past(a: Pos, s: &str) -> Pos {
        match s.rfind('\n') {
            Some(i) => pos(a.line + s.matches('\n').count(), s.len() - i - 1),
            None => pos(a.line, a.at + s.len()),
        }
    }
    /// Volta um passo; devolve o cursor e a outra ponta.
    pub fn undo(&mut self) -> Option<(Pos, Pos)> {
        let s = self.undo.pop()?;
        for e in s.edits.iter().rev() {
            self.raw(e.at, Self::past(e.at, &e.new), &e.old);
        }
        let b = s.before;
        self.redo.push(s);
        self.sealed = true;
        Some(b)
    }
    pub fn redo(&mut self) -> Option<Pos> {
        let s = self.redo.pop()?;
        let mut at = Pos::default();
        for e in &s.edits {
            at = self.raw(e.at, Self::past(e.at, &e.old), &e.new);
        }
        self.undo.push(s);
        self.sealed = true;
        Some(at)
    }
    pub fn can(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }

    // ---- andar -----------------------------------------------------------------------------

    /// Um sinal para trás, sem parar no meio de um acento ou de um emoji composto.
    pub fn left(&self, p: Pos) -> Pos {
        if p.at == 0 {
            return if p.line == 0 { p } else { pos(p.line - 1, self.lines[p.line - 1].len()) };
        }
        let l = &self.lines[p.line];
        let mut at = 0;
        let mut q = pos(p.line, 0);
        while q.at < p.at {
            at = q.at;
            q = pos(p.line, step(l, q.at));
        }
        pos(p.line, at)
    }
    pub fn right(&self, p: Pos) -> Pos {
        let l = &self.lines[p.line];
        if p.at >= l.len() {
            return if p.line + 1 < self.lines.len() { pos(p.line + 1, 0) } else { p };
        }
        pos(p.line, step(l, p.at))
    }
    pub fn word_left(&self, p: Pos) -> Pos {
        if p.at == 0 {
            return self.left(p);
        }
        let s: Vec<(usize, char)> = self.lines[p.line][..p.at].char_indices().collect();
        let mut i = s.len();
        while i > 0 && s[i - 1].1.is_whitespace() {
            i -= 1;
        }
        let k = if i > 0 { kind(s[i - 1].1) } else { 0 };
        while i > 0 && kind(s[i - 1].1) == k {
            i -= 1;
        }
        pos(p.line, s.get(i).map_or(p.at, |c| c.0))
    }
    pub fn word_right(&self, p: Pos) -> Pos {
        let l = &self.lines[p.line];
        if p.at >= l.len() {
            return self.right(p);
        }
        let s: Vec<(usize, char)> = l[p.at..].char_indices().collect();
        let k = kind(s[0].1);
        let mut i = 0;
        while i < s.len() && kind(s[i].1) == k && k != 0 {
            i += 1;
        }
        while i < s.len() && s[i].1.is_whitespace() {
            i += 1;
        }
        pos(p.line, s.get(i).map_or(l.len(), |c| p.at + c.0))
    }
    /// A palavra em volta.
    pub fn word(&self, p: Pos) -> (Pos, Pos) {
        let l = &self.lines[p.line];
        let Some(k) = l[p.at..].chars().next().or_else(|| l[..p.at].chars().last()).map(kind) else { return (p, p) };
        let mut from = p.at;
        for (i, c) in l[..p.at].char_indices().rev() {
            if kind(c) != k {
                break;
            }
            from = i;
        }
        let to = l[p.at..].char_indices().find(|c| kind(c.1) != k).map_or(l.len(), |c| p.at + c.0);
        (pos(p.line, from), pos(p.line, to))
    }

    /// Tudo o que é igual a `q`: linha, começo e fim.
    pub fn find(&self, q: &str, case: bool) -> Vec<(usize, usize, usize)> {
        let fold = |c: char| if case { c } else { c.to_lowercase().next().unwrap_or(c) };
        let q: Vec<char> = q.chars().map(fold).collect();
        let mut v = vec![];
        let Some(first) = q.first() else { return v };
        for (n, l) in self.lines.iter().enumerate() {
            let mut from = 0;
            for (i, c) in l.char_indices() {
                if i < from || fold(c) != *first {
                    continue;
                }
                let mut rest = l[i..].char_indices();
                if q.iter().all(|x| rest.next().is_some_and(|c| fold(c.1) == *x)) {
                    from = i + rest.next().map_or(l.len() - i, |c| c.0);
                    v.push((n, i, from));
                    if v.len() >= 50_000 {
                        return v;
                    }
                }
            }
        }
        v
    }
}
fn kind(c: char) -> u8 {
    if c.is_whitespace() { 0 } else if c.is_alphanumeric() || c == '_' { 1 } else { 2 }
}
/// O começo do próximo sinal.
fn step(l: &str, from: usize) -> usize {
    let mut it = l[from..].char_indices();
    let mut last = it.next().map(|c| c.1);
    for (i, c) in it {
        let joined = matches!(c as u32, 0x300..=0x36F | 0xFE00..=0xFE0F | 0x200D | 0x20D0..=0x20FF | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F) || last == Some('\u{200D}');
        if !joined {
            return from + i;
        }
        last = Some(c);
    }
    l.len()
}
#[cfg(test)]
mod tests {
    use super::*;
    const O: Pos = Pos { line: 0, at: 0 };
    fn all(d: &Doc) -> String {
        d.text(Eol::Lf)
    }
    #[test]
    fn edita_e_desfaz() {
        let mut d = Doc::new("um\r\ndois\ntrês");
        assert_eq!(d.lines.len(), 3);
        let e = d.replace(pos(0, 2), pos(1, 2), "X\nY\nZ", (O, O), Why::Other);
        assert_eq!((all(&d).as_str(), e), ("umX\nY\nZis\ntrês", pos(2, 1)));
        assert_eq!(d.changes, [Change { line: 0, old: 2, new: 3 }]);
        assert!(d.dirty());
        d.undo();
        assert_eq!(all(&d), "um\ndois\ntrês");
        assert!(!d.dirty());
        assert_eq!(d.redo(), Some(pos(2, 1)));
        assert_eq!(all(&d), "umX\nY\nZis\ntrês");
    }
    #[test]
    fn letras_voltam_juntas() {
        let mut d = Doc::new("");
        let mut p = O;
        for c in ["o", "i", " ", "l", "á"] {
            p = d.replace(p, p, c, (p, p), Why::Type);
        }
        d.undo();
        assert_eq!(all(&d), "oi");
        d.mark_saved();
        d.undo();
        assert_eq!(all(&d), "");
        assert!(d.dirty());
        d.redo();
        assert!(!d.dirty());
        // Salvar no meio de uma palavra não esconde o que veio depois.
        p = d.replace(pos(0, 2), pos(0, 2), "a", (O, O), Why::Type);
        d.mark_saved();
        d.replace(p, p, "b", (O, O), Why::Type);
        assert!(d.dirty());
    }
    #[test]
    fn troca_tudo_num_passo() {
        let mut d = Doc::new("Gato gato\nGATO");
        let v: Vec<_> = d.find("gato", false).into_iter().map(|(l, a, b)| (pos(l, a), pos(l, b), "cachorro\n!".to_string())).collect();
        assert_eq!(v.len(), 3);
        d.replace_all(&v, (O, O));
        assert_eq!(all(&d), "cachorro\n! cachorro\n!\ncachorro\n!");
        d.undo();
        assert_eq!(all(&d), "Gato gato\nGATO");
        d.redo();
        assert_eq!(all(&d), "cachorro\n! cachorro\n!\ncachorro\n!");
        assert_eq!(d.find("CACHORRO", true).len(), 0);
    }
    #[test]
    fn anda_por_sinais_inteiros() {
        let d = Doc::new("a👨‍👩‍👧é fim_1, ok");
        let p = d.right(pos(0, 1));
        assert_eq!(&d.lines[0][1..p.at], "👨‍👩‍👧");
        assert_eq!(d.left(p), pos(0, 1));
        let f = d.lines[0].find("fim").unwrap();
        assert_eq!(d.word_right(pos(0, f)).at, f + 5);
        assert_eq!(d.word_left(pos(0, f + 5)).at, f);
        assert_eq!(d.word(pos(0, f + 2)), (pos(0, f), pos(0, f + 5)));
    }
    #[test]
    fn vai_e_volta_do_arquivo() {
        for e in Enc::ALL {
            let s = "ação € “aspas”\r\nfim";
            let b = encode(s, e).unwrap();
            assert_eq!(decode(&b), (s.to_string(), e), "{e:?}");
        }
        let every: Vec<u8> = (0..=255).collect();
        let (s, e) = decode(&every);
        assert_eq!((encode(&s, e).unwrap(), e), (every, Enc::Ansi));
        assert_eq!(encode("日本", Enc::Ansi), None);
        assert_eq!(ending("a\nb\nc\r\n"), (Eol::Lf, true));
        assert_eq!(ending("sem linha"), (Eol::CrLf, false));
    }
}
