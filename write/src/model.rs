//! O documento: parágrafos, trechos com o mesmo jeito e edição com desfazer. Nada aqui sabe de janela.
use std::sync::Arc;

/// O lugar de uma imagem no meio do texto.
pub const PIC: char = '\u{FFFC}';
/// Outra linha no mesmo parágrafo.
pub const TURN: char = '\u{2028}';
/// Meio centímetro e pouco: quanto cada nível de recuo anda, em 1/20 de ponto.
pub const STEP: i32 = 720;

/// Parágrafo, e byte dentro dele.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Pos {
    pub line: usize,
    pub at: usize,
}
pub fn pos(line: usize, at: usize) -> Pos {
    Pos { line, at }
}

/// Uma imagem como veio do arquivo. O tamanho no papel é em 1/20 de ponto.
#[derive(Clone, Debug, PartialEq)]
pub struct Pic {
    pub data: Arc<Vec<u8>>,
    pub jpeg: bool,
    pub w: u32,
    pub h: u32,
    pub alt: String,
}
/// O jeito das letras.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub font: Arc<str>,
    /// Em meios pontos.
    pub size: u16,
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub strike: bool,
    /// Sem cor, é a do papel: preta no branco, clara no escuro.
    pub color: Option<u32>,
    pub mark: Option<u32>,
    pub link: Option<Arc<str>>,
    pub pic: Option<Arc<Pic>>,
}
impl Default for Face {
    fn default() -> Face {
        Face { font: "Calibri".into(), size: 22, bold: false, italic: false, under: false, strike: false, color: None, mark: None, link: None, pic: None }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Side {
    #[default]
    Left,
    Center,
    Right,
    Both,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    /// 240 é o simples.
    Times(u16),
    Exact(u16),
    Least(u16),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Dot,
    Num,
    Low,
    Up,
    RomanLow,
    RomanUp,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct List {
    pub mark: Mark,
    pub level: u8,
    /// Termina em `)` em vez de ponto.
    pub close: bool,
    /// Não segue a conta: começa daqui.
    pub start: Option<u16>,
}
/// O jeito do parágrafo; medidas em 1/20 de ponto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fmt {
    pub side: Side,
    /// Título 1 a 3; 0 é texto.
    pub head: u8,
    pub list: Option<List>,
    pub pad: i32,
    pub end: i32,
    pub first: i32,
    pub before: u16,
    pub after: u16,
    pub line: Line,
    /// Começa numa página nova.
    pub fresh: bool,
}
impl Default for Fmt {
    fn default() -> Fmt {
        Fmt { side: Side::Left, head: 0, list: None, pad: 0, end: 0, first: 0, before: 0, after: 0, line: Line::Times(240), fresh: false }
    }
}
impl Fmt {
    /// O de um documento novo.
    pub fn new() -> Fmt {
        Fmt { after: 120, line: Line::Times(276), ..Fmt::default() }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// Em bytes.
    pub len: usize,
    pub face: Arc<Face>,
}
/// A soma dos trechos é sempre o texto todo, e dois vizinhos nunca são iguais.
#[derive(Clone, Debug, PartialEq)]
pub struct Para {
    pub text: String,
    pub runs: Vec<Run>,
    pub fmt: Fmt,
    /// O jeito do fim do parágrafo: vale para escrever num vazio.
    pub face: Arc<Face>,
}

/// O que se pode guardar de cada sinal: controles ficam de fora, e o lugar de imagem só com imagem.
fn clean(c: char) -> Option<char> {
    match c {
        '\t' | TURN => Some(c),
        '\u{B}' => Some(TURN),
        PIC | '\u{FFFE}' | '\u{FFFF}' | '\u{2029}' | '\u{85}' => None,
        c if c.is_control() => None,
        c => Some(c),
    }
}
impl Para {
    pub fn new(face: Arc<Face>, fmt: Fmt) -> Para {
        Para { text: String::new(), runs: vec![], fmt, face }
    }
    fn grow(&mut self, len: usize, face: &Arc<Face>) {
        if len == 0 {
            return;
        }
        match self.runs.last_mut() {
            Some(r) if Arc::ptr_eq(&r.face, face) || r.face == *face => r.len += len,
            _ => self.runs.push(Run { len, face: face.clone() }),
        }
    }
    /// Texto que vem de fora.
    pub fn push(&mut self, s: &str, face: &Arc<Face>) {
        let from = self.text.len();
        self.text.extend(s.chars().filter_map(clean));
        let len = self.text.len() - from;
        if face.pic.is_some() {
            self.grow(len, &Arc::new(Face { pic: None, ..(**face).clone() }));
        } else {
            self.grow(len, face);
        }
    }
    pub fn push_pic(&mut self, pic: Arc<Pic>, face: &Face) {
        self.text.push(PIC);
        self.grow(PIC.len_utf8(), &Arc::new(Face { pic: Some(pic), ..face.clone() }));
    }
    pub fn add(&mut self, o: &Para) {
        self.text.push_str(&o.text);
        for r in &o.runs {
            self.grow(r.len, &r.face);
        }
    }
    /// De onde até onde vai cada trecho.
    pub fn spans(&self) -> impl Iterator<Item = (usize, usize, &Arc<Face>)> {
        let mut at = 0;
        self.runs.iter().map(move |r| {
            at += r.len;
            (at - r.len, at, &r.face)
        })
    }
    pub fn part(&self, a: usize, b: usize) -> Para {
        let mut o = Para { text: self.text[a..b].into(), runs: vec![], fmt: self.fmt, face: self.face.clone() };
        for (s, e, f) in self.spans() {
            o.grow(e.min(b).saturating_sub(s.max(a)), f);
        }
        o
    }
    /// O jeito do que se escrever neste lugar: o da letra de antes. Um link não passa do fim dele.
    pub fn pen(&self, at: usize) -> Arc<Face> {
        let Some((_, end, f)) = self.spans().find(|(s, e, _)| *s < at && at <= *e).or_else(|| self.spans().next()) else { return self.face.clone() };
        if f.pic.is_none() && (f.link.is_none() || at != 0 && at != end) {
            return f.clone();
        }
        let mut q = Face { pic: None, ..(**f).clone() };
        if q.link.take().is_some() {
            (q.under, q.color) = (false, None);
        }
        Arc::new(q)
    }
    pub fn paint(&mut self, a: usize, b: usize, f: &dyn Fn(&mut Face)) {
        let mut o = Para { text: String::new(), runs: vec![], fmt: self.fmt, face: self.face.clone() };
        for (s, e, q) in self.spans() {
            let (x, y) = (a.clamp(s, e), b.clamp(s, e));
            o.grow(x - s, q);
            if y > x {
                let mut n = (**q).clone();
                f(&mut n);
                o.grow(y - x, &Arc::new(n));
            }
            o.grow(e - y.max(x), q);
        }
        self.runs = o.runs;
    }
    /// A imagem neste lugar.
    pub fn pic(&self, at: usize) -> Option<Arc<Pic>> {
        self.spans().find(|(s, e, _)| *s <= at && at < *e).and_then(|x| x.2.pic.clone())
    }
    #[cfg(test)]
    pub fn sound(&self) {
        assert_eq!(self.runs.iter().map(|r| r.len).sum::<usize>(), self.text.len());
        assert!(self.runs.iter().all(|r| r.len > 0) && self.runs.windows(2).all(|w| w[0].face != w[1].face));
        for (a, b, f) in self.spans() {
            assert!(self.text.is_char_boundary(a));
            assert!(self.text[a..b].chars().all(|c| (c == PIC) == f.pic.is_some()));
        }
    }
}

/// As medidas do papel, em 1/20 de ponto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paper {
    pub w: i32,
    pub h: i32,
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}
impl Default for Paper {
    fn default() -> Paper {
        Paper { w: 11906, h: 16838, l: 1418, t: 1418, r: 1418, b: 1418 }
    }
}
impl Paper {
    /// Medidas de um arquivo podem ser qualquer coisa; aqui viram um papel possível.
    pub fn sane(mut self) -> Paper {
        self.w = self.w.clamp(2880, 31680);
        self.h = self.h.clamp(2880, 31680);
        let (l, r) = (self.l.clamp(0, self.w), self.r.clamp(0, self.w));
        let (t, b) = (self.t.clamp(0, self.h), self.b.clamp(0, self.h));
        (self.l, self.r) = if l + r > self.w - 1440 { (720, 720) } else { (l, r) };
        (self.t, self.b) = if t + b > self.h - 1440 { (720, 720) } else { (t, b) };
        self
    }
    /// Largura e altura do que se escreve.
    pub fn room(&self) -> (i32, i32) {
        (self.w - self.l - self.r, self.h - self.t - self.b)
    }
}

/// O conteúdo, como é lido e gravado. Copiar custa pouco: os parágrafos são divididos, não refeitos.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub paras: Vec<Arc<Para>>,
    pub paper: Paper,
    /// O jeito de quem não diz nenhum.
    pub base: Arc<Face>,
    /// Autor, título e datas, guardados como vieram: nome da parte e o que há nela.
    pub about: Vec<(String, Vec<u8>)>,
}
impl Default for Text {
    fn default() -> Text {
        let base = Arc::new(Face::default());
        Text { paras: vec![Arc::new(Para::new(base.clone(), Fmt::new()))], paper: Paper::default(), base, about: vec![] }
    }
}
impl Text {
    pub fn plain(s: &str) -> Text {
        let mut t = Text::default();
        let face = t.base.clone();
        let v: Vec<Arc<Para>> = lines(s).map(|l| {
            let mut p = Para::new(face.clone(), Fmt::default());
            p.push(l, &face);
            Arc::new(p)
        }).collect();
        t.paras = v;
        t
    }
    /// Tem algo que um arquivo só de texto não guarda.
    pub fn rich(&self) -> bool {
        let f = self.paras[0].face.font.clone();
        self.paras.iter().any(|p| {
            let odd = |q: &Face| q.bold || q.italic || q.under || q.strike || q.color.is_some() || q.mark.is_some() || q.link.is_some() || q.pic.is_some() || q.size != self.base.size || q.font != f;
            p.fmt.head > 0 || p.fmt.list.is_some() || p.fmt.side != Side::Left || p.fmt.pad != 0 || p.fmt.first != 0 || p.fmt.fresh || p.runs.iter().any(|r| odd(&r.face))
        })
    }
}
/// As linhas de um texto, com qualquer fim de linha; a última pode ser vazia.
pub fn lines(s: &str) -> impl Iterator<Item = &str> {
    s.split('\n').flat_map(|l| l.strip_suffix('\r').unwrap_or(l).split('\r'))
}
/// O texto de um trecho, sem formato, com o sinal das listas.
pub fn flat(paras: &[Arc<Para>], eol: &str) -> String {
    let mut o = String::new();
    let mut c = Count::default();
    for (i, p) in paras.iter().enumerate() {
        if i > 0 {
            o.push_str(eol);
        }
        let n = c.next(&p.fmt);
        if let Some(l) = &p.fmt.list {
            (0..l.level).for_each(|_| o.push('\t'));
            o.push_str(&label(l, n));
            o.push('\t');
        }
        for ch in p.text.chars() {
            match ch {
                TURN => o.push_str(eol),
                PIC => {}
                c => o.push(c),
            }
        }
    }
    o
}

/// A conta das listas: um parágrafo fora de lista zera tudo.
#[derive(Clone, Default)]
pub struct Count([u32; 9]);
impl Count {
    pub fn next(&mut self, f: &Fmt) -> u32 {
        let Some(l) = &f.list else {
            self.0 = [0; 9];
            return 0;
        };
        let i = l.level.min(8) as usize;
        self.0[i + 1..].fill(0);
        self.0[i] = if l.mark == Mark::Dot { 0 } else { l.start.map_or(self.0[i] + 1, |n| n as u32) };
        self.0[i]
    }
}
/// O número deste parágrafo, contando desde o começo da lista dele.
pub fn number(paras: &[Arc<Para>], at: usize) -> u32 {
    let from = paras[..at].iter().rposition(|p| p.fmt.list.is_none()).map_or(0, |i| i + 1);
    let mut c = Count::default();
    let mut n = 0;
    paras[from..=at].iter().for_each(|p| n = c.next(&p.fmt));
    n
}
pub fn label(l: &List, n: u32) -> String {
    let s = match l.mark {
        Mark::Dot => return ["•", "◦", "▪"][l.level as usize % 3].into(),
        Mark::Num => n.to_string(),
        Mark::Low | Mark::Up => {
            // Depois de z vem aa, bb, como nos outros editores.
            let k = n.max(1) - 1;
            let c = (b'a' + (k % 26) as u8) as char;
            let s = c.to_string().repeat((k / 26 + 1).min(8) as usize);
            if l.mark == Mark::Up { s.to_uppercase() } else { s }
        }
        Mark::RomanLow | Mark::RomanUp => {
            let s = roman(n);
            if l.mark == Mark::RomanUp { s.to_uppercase() } else { s }
        }
    };
    s + if l.close { ")" } else { "." }
}
fn roman(mut n: u32) -> String {
    if n == 0 || n > 3999 {
        return n.to_string();
    }
    let mut s = String::new();
    for (v, t) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
        while n >= v {
            s.push_str(t);
            n -= v;
        }
    }
    s
}
/// O contrário de `label`: que número está escrito.
pub fn numeral(s: &str, m: Mark) -> Option<u32> {
    let s = s.trim().trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    match m {
        Mark::Dot => None,
        Mark::Num => s.parse().ok(),
        Mark::Low | Mark::Up => {
            let c = s.chars().next().filter(|c| c.is_ascii_lowercase() && s.chars().all(|x| x == *c))?;
            Some((s.len() as u32 - 1) * 26 + (c as u8 - b'a') as u32 + 1)
        }
        Mark::RomanLow | Mark::RomanUp => {
            let v = |c| Some(match c { 'i' => 1u32, 'v' => 5, 'x' => 10, 'l' => 50, 'c' => 100, 'd' => 500, 'm' => 1000, _ => return None });
            let d: Vec<u32> = s.chars().map(v).collect::<Option<_>>()?;
            let n = d.iter().enumerate().fold(0i64, |n, (i, x)| if d.get(i + 1).is_some_and(|y| y > x) { n - *x as i64 } else { n + *x as i64 });
            u32::try_from(n).ok().filter(|n| *n > 0)
        }
    }
}

/// A partir de `line`, `old` parágrafos viraram `new`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    pub line: usize,
    pub old: usize,
    pub new: usize,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    Type,
    Erase,
    Other,
}
type Sel = (Pos, Pos);
struct Step {
    line: usize,
    old: Vec<Arc<Para>>,
    new: Vec<Arc<Para>>,
    before: Sel,
    after: Sel,
    why: Why,
    /// O estado antes e o depois, para saber se é o que está no arquivo.
    from: u64,
    to: u64,
}
/// Um texto que se edita. `sel` é sempre cursor e a outra ponta.
pub struct Doc {
    pub text: Text,
    undo: Vec<Step>,
    redo: Vec<Step>,
    sealed: bool,
    state: u64,
    last: u64,
    saved: Option<u64>,
    pub changes: Vec<Change>,
}
const DEEP: usize = 2000;

impl Doc {
    pub fn new(mut text: Text) -> Doc {
        if text.paras.is_empty() {
            text.paras.push(Arc::new(Para::new(text.base.clone(), Fmt::new())));
        }
        Doc { text, undo: vec![], redo: vec![], sealed: true, state: 1, last: 1, saved: Some(1), changes: vec![] }
    }
    pub fn paras(&self) -> &[Arc<Para>] {
        &self.text.paras
    }
    pub fn end(&self) -> Pos {
        let n = self.text.paras.len() - 1;
        pos(n, self.text.paras[n].text.len())
    }
    /// Muda a cada edição, e volta ao que era ao desfazer.
    pub fn state(&self) -> u64 {
        self.state
    }
    pub fn dirty(&self) -> bool {
        self.saved != Some(self.state)
    }
    pub fn mark_saved(&mut self, state: u64) {
        self.saved = Some(state);
        self.sealed = true;
    }
    /// O arquivo não tem mais o que está aqui.
    pub fn mark_changed(&mut self) {
        self.saved = None;
    }
    pub fn can(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }
    /// A próxima letra começa outro passo de desfazer.
    pub fn seal(&mut self) {
        self.sealed = true;
    }
    pub fn clamp(&self, p: Pos) -> Pos {
        let line = p.line.min(self.text.paras.len() - 1);
        let t = &self.text.paras[line].text;
        let mut at = p.at.min(t.len());
        while !t.is_char_boundary(at) {
            at -= 1;
        }
        pos(line, at)
    }
    fn put(&mut self, line: usize, old: usize, new: Vec<Arc<Para>>, before: Sel, after: Sel, why: Why) {
        let made = new.clone();
        let old: Vec<_> = self.text.paras.splice(line..line + old, new).collect();
        self.changes.push(Change { line, old: old.len(), new: made.len() });
        self.last += 1;
        let from = std::mem::replace(&mut self.state, self.last);
        self.redo.clear();
        let same = !self.sealed && why != Why::Other;
        self.sealed = false;
        if let Some(s) = self.undo.last_mut().filter(|s| same && s.why == why && s.after == before && s.new.len() == 1 && s.line == line && old.len() == 1) {
            (s.new, s.after, s.to) = (made, after, self.last);
            return;
        }
        self.undo.push(Step { line, old, new: made, before, after, why, from, to: self.last });
        if self.undo.len() > DEEP {
            self.undo.drain(..DEEP / 10);
        }
    }
    /// Troca o que está entre `a` e `b`. Com `keep`, os parágrafos novos ficam com o jeito do lugar.
    /// Devolve o fim do que entrou.
    pub fn swap(&mut self, a: Pos, b: Pos, mut frag: Vec<Para>, keep: bool, sel: Sel, why: Why) -> Pos {
        let (pa, pb) = (&self.text.paras[a.line], &self.text.paras[b.line]);
        let (head, tail) = (pa.part(0, a.at), pb.part(b.at, pb.text.len()));
        // Apagado desde o começo, o parágrafo que fica é o de baixo.
        let base = if a.at == 0 && a.line != b.line { pb.clone() } else { pa.clone() };
        if frag.is_empty() {
            frag.push(Para::new(base.face.clone(), base.fmt));
        }
        let n = frag.len();
        for (i, p) in frag.iter_mut().enumerate() {
            let own = !keep && !(i == 0 && !head.text.is_empty()) && !(i == n - 1 && !tail.text.is_empty());
            if !own || n == 1 && p.fmt == Fmt::default() {
                (p.fmt, p.face) = (base.fmt, base.face.clone());
                // Só o primeiro começa a página ou reinicia a conta.
                if i > 0 {
                    p.fmt.fresh = false;
                    p.fmt.list = p.fmt.list.map(|l| List { start: None, ..l });
                }
            }
        }
        let at = if n == 1 { head.text.len() } else { 0 } + frag[n - 1].text.len();
        frag[n - 1].add(&tail);
        let mut first = head;
        first.add(&frag[0]);
        (first.fmt, first.face) = (frag[0].fmt, frag[0].face.clone());
        frag[0] = first;
        let end = pos(a.line + n - 1, at);
        self.put(a.line, b.line - a.line + 1, frag.into_iter().map(Arc::new).collect(), sel, (end, end), why);
        end
    }
    pub fn insert(&mut self, a: Pos, b: Pos, s: &str, face: &Arc<Face>, sel: Sel, why: Why) -> Pos {
        let frag = lines(s).map(|l| {
            let mut p = Para::new(face.clone(), Fmt::default());
            p.push(l, face);
            p
        }).collect();
        self.swap(a, b, frag, true, sel, why)
    }
    /// Parte o parágrafo. Depois de um título vem texto comum.
    pub fn split(&mut self, a: Pos, b: Pos, sel: Sel) -> Pos {
        let p = &self.text.paras[b.line];
        let over = p.fmt.head > 0 && b.at == p.text.len();
        let (base, pen) = (self.text.base.clone(), self.text.paras[a.line].pen(a.at));
        let to = self.swap(a, b, vec![Para::new(pen.clone(), Fmt::default()), Para::new(pen, Fmt::default())], true, sel, Why::Other);
        let last = self.text.paras[a.line].pen(a.at);
        let q = Arc::make_mut(&mut self.text.paras[to.line]);
        if over {
            q.fmt = Fmt { head: 0, before: 0, side: q.fmt.side, ..Fmt::new() };
            q.face = base;
        } else if q.text.is_empty() {
            q.face = last;
        }
        let q = self.text.paras[to.line].clone();
        if let Some(s) = self.undo.last_mut().and_then(|s| s.new.last_mut()) {
            *s = q;
        }
        to
    }
    /// Muda o jeito das letras entre `a` e `b`.
    pub fn paint(&mut self, a: Pos, b: Pos, sel: Sel, f: impl Fn(&mut Face)) {
        let new: Vec<_> = (a.line..=b.line).map(|l| {
            let mut p = (*self.text.paras[l]).clone();
            let to = if l == b.line { b.at } else { p.text.len() };
            p.paint(if l == a.line { a.at } else { 0 }, to, &f);
            if l < b.line || p.text.is_empty() {
                let mut q = (*p.face).clone();
                f(&mut q);
                q.pic = None;
                p.face = Arc::new(q);
            }
            Arc::new(p)
        }).collect();
        self.change(a.line, new, sel);
    }
    /// Muda o jeito dos parágrafos de `a` a `b`.
    pub fn shape(&mut self, a: usize, b: usize, sel: Sel, f: impl Fn(&mut Para)) {
        let new = (a..=b).map(|l| {
            let mut p = (*self.text.paras[l]).clone();
            f(&mut p);
            Arc::new(p)
        }).collect();
        self.change(a, new, sel);
    }
    fn change(&mut self, line: usize, new: Vec<Arc<Para>>, sel: Sel) {
        if self.text.paras[line..line + new.len()] != new[..] {
            self.put(line, new.len(), new, sel, sel, Why::Other);
        }
    }
    /// Troca todos os achados de uma vez, num passo só. Cada um fica com o jeito da primeira letra.
    pub fn swap_all(&mut self, all: &[(usize, usize, usize)], s: &str, sel: Sel) {
        let (Some(first), Some(last)) = (all.first().map(|m| m.0), all.last().map(|m| m.0)) else { return };
        let mut new: Vec<_> = self.text.paras[first..=last].to_vec();
        let mut i = 0;
        while i < all.len() {
            let line = all[i].0;
            let old = self.text.paras[line].clone();
            let mut p = old.part(0, 0);
            let mut at = 0;
            while let Some((_, a, b)) = all.get(i).filter(|m| m.0 == line) {
                p.add(&old.part(at, *a));
                p.push(s, &old.pen(*a + 1));
                (at, i) = (*b, i + 1);
            }
            p.add(&old.part(at, old.text.len()));
            new[line - first] = Arc::new(p);
        }
        self.change(first, new, sel);
    }
    fn turn(&mut self, back: bool) -> Option<Sel> {
        let s = if back { self.undo.pop() } else { self.redo.pop() }?;
        let (cut, put) = if back { (s.new.len(), &s.old) } else { (s.old.len(), &s.new) };
        self.text.paras.splice(s.line..s.line + cut, put.iter().cloned());
        self.changes.push(Change { line: s.line, old: cut, new: put.len() });
        self.state = if back { s.from } else { s.to };
        self.sealed = true;
        let to = if back { s.before } else { s.after };
        if back { self.redo.push(s) } else { self.undo.push(s) }
        Some(to)
    }
    pub fn undo(&mut self) -> Option<Sel> {
        self.turn(true)
    }
    pub fn redo(&mut self) -> Option<Sel> {
        self.turn(false)
    }

    /// Uma cópia do que está entre os dois lugares.
    pub fn piece(&self, a: Pos, b: Pos) -> Vec<Arc<Para>> {
        (a.line..=b.line).map(|l| {
            let p = &self.text.paras[l];
            let (from, to) = (if l == a.line { a.at } else { 0 }, if l == b.line { b.at } else { p.text.len() });
            if (from, to) == (0, p.text.len()) { p.clone() } else { Arc::new(p.part(from, to)) }
        }).collect()
    }
    pub fn left(&self, p: Pos) -> Pos {
        if p.at == 0 {
            return if p.line == 0 { p } else { pos(p.line - 1, self.text.paras[p.line - 1].text.len()) };
        }
        let t = &self.text.paras[p.line].text;
        // Um emoji pode ter muitas partes; mais que isto não existe.
        let mut from = p.at;
        for _ in 0..40 {
            from = t[..from].char_indices().next_back().map_or(0, |c| c.0);
        }
        let mut at = from;
        while step(t, at) < p.at {
            at = step(t, at);
        }
        pos(p.line, at)
    }
    pub fn right(&self, p: Pos) -> Pos {
        let t = &self.text.paras[p.line].text;
        if p.at >= t.len() {
            return if p.line + 1 < self.text.paras.len() { pos(p.line + 1, 0) } else { p };
        }
        pos(p.line, step(t, p.at))
    }
    pub fn word_left(&self, p: Pos) -> Pos {
        if p.at == 0 {
            return self.left(p);
        }
        let t = &self.text.paras[p.line].text;
        let mut at = p.at;
        let mut kind_now = None;
        for (i, c) in t[..p.at].char_indices().rev() {
            match (kind_now, kind(c)) {
                (None, 0) => {}
                (None, k) => kind_now = Some(k),
                (Some(a), b) if a != b => break,
                _ => {}
            }
            at = i;
        }
        pos(p.line, at)
    }
    pub fn word_right(&self, p: Pos) -> Pos {
        let t = &self.text.paras[p.line].text;
        if p.at >= t.len() {
            return self.right(p);
        }
        let k = t[p.at..].chars().next().map_or(0, kind);
        let mut gap = k == 0;
        for (i, c) in t[p.at..].char_indices() {
            gap |= kind(c) == 0;
            if kind(c) != 0 && (gap || kind(c) != k) {
                return pos(p.line, p.at + i);
            }
        }
        pos(p.line, t.len())
    }
    /// A palavra, ou os espaços, em volta deste lugar.
    pub fn word(&self, p: Pos) -> Sel {
        let t = &self.text.paras[p.line].text;
        let Some(k) = t[p.at..].chars().next().or_else(|| t[..p.at].chars().next_back()).map(kind) else { return (p, p) };
        let from = t[..p.at].char_indices().rev().take_while(|c| kind(c.1) == k).last().map_or(p.at, |c| c.0);
        let to = t[p.at..].char_indices().find(|c| kind(c.1) != k).map_or(t.len(), |c| p.at + c.0);
        (pos(p.line, from), pos(p.line, to))
    }
    /// Tudo o que é igual a `q`: parágrafo, começo e fim.
    pub fn find(&self, q: &str, case: bool) -> Vec<(usize, usize, usize)> {
        let fold = |c: char| if case { c } else { c.to_lowercase().next().unwrap_or(c) };
        let q: Vec<char> = q.chars().map(fold).collect();
        let mut v = vec![];
        let Some(first) = q.first() else { return v };
        for (n, p) in self.text.paras.iter().enumerate() {
            let mut from = 0;
            for (i, c) in p.text.char_indices() {
                if i < from || fold(c) != *first {
                    continue;
                }
                let mut rest = p.text[i..].char_indices();
                if q.iter().all(|x| rest.next().is_some_and(|c| fold(c.1) == *x)) {
                    from = i + rest.next().map_or(p.text.len() - i, |c| c.0);
                    v.push((n, i, from));
                }
            }
        }
        v
    }
}
/// O próximo lugar em que o cursor pode parar: um sinal com tudo o que se junta a ele.
fn step(t: &str, at: usize) -> usize {
    let mut it = t[at..].char_indices().peekable();
    let Some((_, first)) = it.next() else { return t.len() };
    let flag = |c: char| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
    let mut glue = false;
    let mut pair = flag(first);
    while let Some((i, c)) = it.peek().copied() {
        let on = matches!(c, '\u{300}'..='\u{36F}' | '\u{200D}' | '\u{FE00}'..='\u{FE0F}' | '\u{1F3FB}'..='\u{1F3FF}' | '\u{20D0}'..='\u{20FF}' | '\u{E0020}'..='\u{E007F}');
        if !on && !glue && !(pair && flag(c)) {
            return at + i;
        }
        pair = false;
        glue = c == '\u{200D}';
        it.next();
    }
    t.len()
}
fn kind(c: char) -> u8 {
    if c.is_alphanumeric() || c == '_' { 2 } else { !c.is_whitespace() as u8 }
}
pub fn words(s: &str) -> usize {
    s.split(|c: char| c.is_whitespace() || c == PIC).filter(|w| w.chars().any(char::is_alphanumeric)).count()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Números que parecem ao acaso, sempre os mesmos.
    pub struct Dice(pub u64);
    impl Dice {
        pub fn roll(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as usize % n.max(1)
        }
    }
    pub fn face(d: &mut Dice) -> Face {
        Face {
            font: ["Calibri", "Georgia", "Fonte São & <1>"][d.roll(3)].into(),
            size: [22, 22, 23, 48][d.roll(4)],
            bold: d.roll(3) == 0,
            italic: d.roll(4) == 0,
            under: d.roll(4) == 0,
            strike: d.roll(6) == 0,
            color: [None, None, Some(0xc00000), Some(0x123456)][d.roll(4)],
            mark: [None, None, None, Some(0xffff00), Some(0xe2efd9)][d.roll(5)],
            link: [None, None, None, Some("https://exemplo.com/a?b=1&c=\"2\"".into())][d.roll(4)].clone(),
            pic: None,
        }
    }
    pub const BITS: [&str; 10] = ["um", " ", "dois três ", "ação", "\t", "😀", "\u{2028}", "a<b>&\"c\"", "  dois espaços  ", "{chave}\\barra"];

    #[test]
    fn edita_e_desfaz_como_um_texto_simples() {
        for seed in 1..60 {
            let mut d = Dice(seed * 7919);
            let mut doc = Doc::new(Text::default());
            let mut plain = String::new();
            let mut past = vec![(doc.state(), plain.clone(), doc.text.clone())];
            let whole = |doc: &Doc| doc.paras().iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n");
            let flat = |doc: &Doc, p: Pos| doc.paras()[..p.line].iter().map(|p| p.text.len() + 1).sum::<usize>() + p.at;
            for _ in 0..120 {
                let any = |d: &mut Dice, doc: &Doc| {
                    let l = d.roll(doc.paras().len());
                    doc.clamp(pos(l, d.roll(doc.paras()[l].text.len() + 1)))
                };
                let (mut a, mut b) = (any(&mut d, &doc), any(&mut d, &doc));
                if a > b {
                    (a, b) = (b, a);
                }
                let (x, y) = (flat(&doc, a), flat(&doc, b));
                let f = Arc::new(face(&mut d));
                match d.roll(8) {
                    0..=2 => {
                        let s = BITS[d.roll(BITS.len())];
                        let to = doc.insert(a, a, s, &f, (a, a), Why::Type);
                        plain.insert_str(x, s);
                        assert_eq!(flat(&doc, to), x + s.len());
                    }
                    3 => {
                        let to = doc.insert(a, b, "x\r\ny\n", &f, (b, a), Why::Other);
                        plain.replace_range(x..y, "x\ny\n");
                        assert_eq!(flat(&doc, to), x + 4);
                    }
                    4 => {
                        let to = doc.split(a, b, (a, b));
                        plain.replace_range(x..y, "\n");
                        assert_eq!(to, pos(a.line + 1, 0));
                    }
                    5 => {
                        doc.swap(a, b, vec![], true, (a, b), Why::Erase);
                        plain.replace_range(x..y, "");
                    }
                    6 => doc.paint(a, b, (a, b), |q| q.bold = !q.bold),
                    _ => {
                        let piece: Vec<Para> = doc.piece(a, b).iter().map(|p| (**p).clone()).collect();
                        let c = any(&mut d, &doc);
                        let s: String = plain[x..y].into();
                        plain.insert_str(flat(&doc, c), &s);
                        doc.swap(c, c, piece, false, (c, c), Why::Other);
                    }
                }
                doc.paras().iter().for_each(|p| p.sound());
                assert_eq!(whole(&doc), plain, "semente {seed}");
                past.retain(|p| p.0 != doc.state());
                past.push((doc.state(), plain.clone(), doc.text.clone()));
            }
            // Cada volta cai num estado que existiu, e refazer chega ao mesmo fim.
            let end = doc.text.clone();
            let mut n = 0;
            while doc.undo().is_some() {
                n += 1;
                let was = past.iter().find(|p| p.0 == doc.state()).expect("estado conhecido");
                assert!(whole(&doc) == was.1 && doc.text == was.2);
            }
            assert!(n > 40 && !doc.dirty() && whole(&doc).is_empty());
            while doc.redo().is_some() {}
            assert!(doc.text == end && doc.dirty());
        }
    }
    #[test]
    fn escrever_junta_num_passo() {
        let mut d = Doc::new(Text::default());
        let f = d.text.base.clone();
        let mut at = pos(0, 0);
        for c in ["o", "i", " ", "a"] {
            at = d.insert(at, at, c, &f, (at, at), Why::Type);
        }
        d.mark_saved(d.state());
        at = d.insert(at, at, "b", &f, (at, at), Why::Type);
        assert!(d.dirty() && d.paras()[0].text == "oi ab");
        assert_eq!(d.undo(), Some((pos(0, 4), pos(0, 4))));
        assert!(!d.dirty() && d.paras()[0].text == "oi a");
        d.undo();
        assert!(d.paras()[0].text.is_empty() && d.dirty() && d.undo().is_none() && at.at == 5);
    }
    #[test]
    fn titulo_lista_e_link() {
        let mut d = Doc::new(Text::plain("Título\num"));
        d.shape(0, 0, Default::default(), |p| p.fmt.head = 1);
        let e = d.split(pos(0, 7), pos(0, 7), Default::default());
        assert_eq!((d.paras()[1].fmt.head, e), (0, pos(1, 0)));
        d.paint(pos(2, 0), pos(2, 2), Default::default(), |q| q.link = Some("https://a.b".into()));
        assert!(d.paras()[2].pen(1).link.is_some() && d.paras()[2].pen(2).link.is_none() && d.paras()[2].pen(0).link.is_none());
        let l = |mark, level, start| Fmt { list: Some(List { mark, level, close: false, start }), ..Fmt::default() };
        let mut c = Count::default();
        let n: Vec<u32> = [l(Mark::Num, 0, None), l(Mark::Low, 1, None), l(Mark::Low, 1, None), l(Mark::Num, 0, None), l(Mark::Low, 1, None), l(Mark::Num, 0, Some(9)), Fmt::default(), l(Mark::Num, 0, None)].iter().map(|f| c.next(f)).collect();
        assert_eq!(n, [1, 1, 2, 2, 1, 9, 0, 1]);
        for m in [Mark::Num, Mark::Low, Mark::Up, Mark::RomanLow, Mark::RomanUp] {
            for n in 1..120 {
                let s = label(&List { mark: m, level: 0, close: n % 2 == 0, start: None }, n);
                assert_eq!(numeral(&s, m), Some(n), "{s}");
            }
        }
    }
    #[test]
    fn anda_e_acha() {
        let d = Doc::new(Text::plain("Olá, mundo  👨‍👩‍👧 e\u{301}!\nAção AÇÃO"));
        let mut p = pos(0, 0);
        let mut n = 0;
        while p != d.end() {
            let q = d.right(p);
            assert!(q > p && d.left(q) == p, "{p:?} {q:?}");
            (p, n) = (q, n + 1);
        }
        assert_eq!(n, 12 + 1 + 1 + 1 + 1 + 1 + 9);
        assert_eq!(d.word(pos(0, 7)), (pos(0, 6), pos(0, 11)));
        assert_eq!((d.word_right(pos(0, 0)), d.word_left(pos(0, 11))), (pos(0, 4), pos(0, 6)));
        assert_eq!(d.word_right(pos(0, 6)), pos(0, 13));
        assert_eq!(d.find("ação", false).len(), 2);
        assert_eq!(d.find("ação", true).len(), 0);
        let mut d = d;
        let all = d.find("AÇÃO", false);
        d.swap_all(&all, "ato", Default::default());
        assert_eq!(d.paras()[1].text, "ato ato");
        assert_eq!(words("um, dois - três\u{2028}4 …"), 4);
        assert_eq!(lines("a\r\nb\rc\n").collect::<Vec<_>>(), ["a", "b", "c", ""]);
    }
}
