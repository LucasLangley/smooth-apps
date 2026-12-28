//! O que os agentes escrevem, em Markdown, virando parágrafos, listas e blocos de código.
use crate::chart::Chart;
use smooth_base::files::plain;
use smooth_base::style;
use smooth_compose::painter::{Para, Type};
use smooth_compose::{Align, Painter};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Text,
    Head,
    /// O marcador, e quanto para dentro.
    Item(String, usize),
    Quote,
    Code,
    Rule,
    /// As linhas, a primeira com os nomes das colunas, e quais colunas vão à direita.
    Table(Vec<Vec<Block>>, Vec<bool>),
    Chart(Chart),
}
/// Os lugares são em unidades de UTF-16, como o Windows conta.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: Kind,
    pub text: String,
    pub bold: Vec<(usize, usize)>,
    pub code: Vec<(usize, usize)>,
    pub links: Vec<(usize, usize, String)>,
}
fn block(kind: Kind, s: &str) -> Block {
    let mut b = Block { kind, text: String::new(), bold: vec![], code: vec![], links: vec![] };
    inline(s, &mut b);
    b
}
fn units(s: &str) -> usize {
    s.encode_utf16().count()
}
fn web(s: &str) -> bool {
    s.starts_with("https://") || s.starts_with("http://")
}
/// Negrito, código e links no meio de uma frase. O que não fecha fica como está escrito.
fn inline(s: &str, b: &mut Block) {
    let (mut rest, mut at, mut bold) = (s, units(&b.text), None);
    let put = |b: &mut Block, s: &str, at: &mut usize| {
        b.text.push_str(s);
        *at += units(s);
    };
    while let Some(c) = rest.chars().next() {
        if let Some(r) = rest.strip_prefix("**") {
            match bold.take() {
                Some(from) if at > from => b.bold.push((from, at)),
                None if r.contains("**") && !r.starts_with(' ') => bold = Some(at),
                _ => put(b, "**", &mut at),
            }
            rest = r;
        } else if let Some((code, r)) = rest.strip_prefix('`').and_then(|r| r.split_once('`')).filter(|x| !x.0.is_empty()) {
            let from = at;
            put(b, code, &mut at);
            b.code.push((from, at));
            rest = r;
        } else if let Some((name, to, r)) = rest.strip_prefix('[').and_then(|r| r.split_once("](")).and_then(|(n, r)| r.split_once(')').map(|(t, r)| (n, t, r))).filter(|x| !x.0.is_empty() && !x.0.contains(['[', ']'])) {
            let from = at;
            put(b, &name.replace("**", "").replace('`', ""), &mut at);
            if web(to) {
                b.links.push((from, at, to.into()));
            }
            rest = r;
        } else if web(rest) {
            let n = rest.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | ')' | '`' | '*')).unwrap_or(rest.len());
            let url = rest[..n].trim_end_matches(['.', ',', ';', ':', '!', '?']);
            let from = at;
            put(b, url, &mut at);
            b.links.push((from, at, url.into()));
            rest = &rest[url.len()..];
        } else {
            put(b, c.encode_utf8(&mut [0; 4]), &mut at);
            rest = &rest[c.len_utf8()..];
        }
    }
}
/// O marcador no começo de uma linha: `- `, `* `, `3. `.
fn bullet(s: &str) -> Option<(String, &str)> {
    if let Some(r) = s.strip_prefix("- ").or(s.strip_prefix("* ")).or(s.strip_prefix("+ ")) {
        return Some(match r.strip_prefix("[ ] ").map(|r| ("☐", r)).or(r.strip_prefix("[x] ").map(|r| ("☑", r))) {
            Some((m, r)) => (m.into(), r),
            None => ("•".into(), r),
        });
    }
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    let r = s[n..].strip_prefix(". ").or(s[n..].strip_prefix(") "))?;
    (1..4).contains(&n).then(|| (format!("{}.", &s[..n]), r))
}
/// As células de uma linha de tabela. Uma barra dentro de código, ou com `\\` antes, é texto.
fn cells(r: &str) -> Vec<String> {
    let r = r.trim();
    let r = r.strip_prefix('|').unwrap_or(r);
    let (mut v, mut now, mut code, mut esc) = (vec![], String::new(), false, false);
    for c in r.chars() {
        match c {
            '|' if esc => {
                now.pop();
                now.push('|');
            }
            '|' if !code => v.push(std::mem::take(&mut now).trim().to_string()),
            _ => {
                code ^= c == '`';
                now.push(c);
            }
        }
        esc = c == '\\';
    }
    if !now.trim().is_empty() {
        v.push(now.trim().into());
    }
    v
}
/// Uma tabela: o título, as linhas e que colunas vão à direita. O texto dela é o que se cola numa planilha.
fn table(rows: &[&str]) -> Block {
    let rule = |r: &Vec<String>| !r.is_empty() && r.iter().all(|c| c.contains('-') && c.chars().all(|c| matches!(c, '-' | ':')));
    let all: Vec<Vec<String>> = rows.iter().map(|r| cells(r)).collect();
    let marks = all.iter().find(|r| rule(r)).cloned().unwrap_or_default();
    let v: Vec<Vec<Block>> = all.iter().filter(|r| !rule(r)).map(|r| r.iter().map(|c| block(Kind::Text, &c.replace("<br>", "\n"))).collect()).collect();
    let n = v.iter().map(Vec::len).max().unwrap_or(0);
    // Uma coluna só de números se lê pela direita.
    let right = (0..n).map(|i| match marks.get(i) {
        Some(m) if m.ends_with(':') => !m.starts_with(':'),
        Some(m) if m.starts_with(':') => false,
        _ => {
            let mut c = v.iter().skip(1).filter_map(|r| r.get(i)).map(|b| b.text.as_str()).filter(|s| !matches!(*s, "" | "-" | "—")).peekable();
            c.peek().is_some() && c.all(|s| crate::chart::number(s).is_some())
        }
    }).collect();
    let text = v.iter().map(|r| r.iter().map(|b| b.text.replace('\n', " ")).collect::<Vec<_>>().join("\t")).collect::<Vec<_>>().join("\n");
    Block { text, ..block(Kind::Table(v, right), "") }
}
pub fn parse(s: &str) -> Vec<Block> {
    let mut out: Vec<Block> = vec![];
    let all: Vec<&str> = s.lines().collect();
    // Se a linha de antes era do mesmo parágrafo.
    let (mut i, mut open) = (0, false);
    while i < all.len() {
        let (l, t) = (all[i], all[i].trim());
        i += 1;
        let was = std::mem::take(&mut open);
        if t.is_empty() {
            continue;
        }
        if let Some(f) = ["```", "~~~"].into_iter().find(|f| t.starts_with(f)) {
            // Um bloco que ainda está sendo escrito vai até o fim.
            let n = all[i..].iter().position(|l| l.trim() == f).unwrap_or(all.len() - i);
            let s = all[i..i + n].join("\n");
            // Só depois de fechado: pela metade, um gráfico mudaria de forma a cada palavra.
            let chart = (i + n < all.len() && ["grafico", "chart"].contains(&plain(t.trim_start_matches(f)).trim())).then(|| Chart::read(&s)).flatten();
            out.push(match chart {
                Some(c) => Block { text: c.sheet(), ..block(Kind::Chart(c), "") },
                None => Block { text: s.replace('\t', "    "), ..block(Kind::Code, "") },
            });
            i = (i + n + 1).min(all.len());
        } else if t.starts_with('|') && cells(t).len() <= WIDEST && all.get(i).is_some_and(|l| l.trim().starts_with('|')) {
            let n = all[i..].iter().take_while(|l| l.trim().starts_with('|')).count();
            out.push(table(&all[i - 1..i + n]));
            i += n;
        } else if t.len() >= 3 && ["-", "*", "_"].iter().any(|c| t.replace(' ', "").replace(c, "").is_empty()) {
            out.push(block(Kind::Rule, ""));
        } else if let Some(h) = t.strip_prefix('#').map(|t| t.trim_start_matches('#')).and_then(|t| t.strip_prefix(' ')) {
            out.push(block(Kind::Head, &h.replace("**", "")));
        } else if let Some((m, r)) = bullet(t) {
            let deep = l.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>() / 2;
            out.push(block(Kind::Item(m, deep.min(4)), r));
            open = true;
        } else if let Some(q) = t.strip_prefix('>') {
            match out.last_mut().filter(|b| was && b.kind == Kind::Quote) {
                Some(b) => {
                    b.text.push('\n');
                    inline(q.trim(), b);
                }
                None => out.push(block(Kind::Quote, q.trim())),
            }
            open = true;
        } else {
            match out.last_mut().filter(|b| was && b.kind != Kind::Quote) {
                Some(b) => {
                    b.text.push('\n');
                    inline(t, b);
                }
                None => out.push(block(Kind::Text, t)),
            }
            open = true;
        }
    }
    out
}

/// Os tipos de letra, feitos uma vez.
pub struct Types {
    pub text: Type,
    head: Type,
    /// Numa tabela: o título de uma coluna, e uma célula.
    top: Type,
    cell: Type,
    pub code: Type,
}
impl Types {
    pub fn new(p: &Painter) -> Option<Types> {
        let s = p.shared();
        let mono = ["Cascadia Mono", "Consolas"].into_iter().find(|f| s.has_family(f)).unwrap_or("Courier New");
        Some(Types { text: s.kind("", 13.5, 450, true, 21.0).ok()?, head: s.kind("", 15.5, 700, true, 24.0).ok()?, top: s.kind("", 12.0, 650, true, 18.0).ok()?, cell: s.kind("", 13.0, 450, true, 19.0).ok()?, code: s.kind(mono, 12.5, 400, true, 18.0).ok()? })
    }
}
struct Laid {
    b: Block,
    para: Para,
    x: f32,
    y: f32,
    grid: Grid,
}
/// Onde ficam as células de uma tabela.
#[derive(Default)]
struct Grid {
    /// A linha e a coluna de cada uma, o texto e o lugar.
    cells: Vec<(usize, usize, Para, f32, f32)>,
    /// Onde cada linha acaba.
    ends: Vec<f32>,
    w: f32,
}
/// A folga dos lados e de cima de uma célula.
const CELL: (f32, f32) = (12.0, 6.0);
impl Grid {
    fn new(p: &Painter, t: &Types, rows: &[Vec<Block>], right: &[bool], w: f32) -> Grid {
        let para = |r: usize, b: &Block, w: f32| {
            let mut q = p.shared().para(if r == 0 { &t.top } else { &t.cell }, &b.text, w, 0.0).ok()?;
            q.heavy(&b.bold);
            Some(q)
        };
        let across = |b: &Block, q: &Para| if b.bold.is_empty() { q.width } else { q.boxes(0, units(&b.text)).iter().map(|q| q.right()).fold(0.0, f32::max) };
        let each = |f: &mut dyn FnMut(usize, usize, &Block)| rows.iter().enumerate().for_each(|(i, r)| r.iter().enumerate().for_each(|(j, b)| f(i, j, b)));
        let mut wide = vec![0.0f32; right.len()];
        each(&mut |i, j, b| {
            if let Some(q) = para(i, b, 1e4) {
                wide[j] = wide[j].max(across(b, &q).ceil() + 1.0);
            }
        });
        // O lugar do botão de copiar, no canto.
        let copy = 26.0;
        let room = w - wide.len() as f32 * CELL.0 * 2.0 - copy;
        if wide.iter().sum::<f32>() > room {
            // As estreitas ficam como são; as largas dividem o que sobra.
            let (mut left, mut open) = (room, (0..wide.len()).collect::<Vec<_>>());
            loop {
                let fair = left / open.len().max(1) as f32;
                let n = open.len();
                open.retain(|i| {
                    let fits = wide[*i] <= fair;
                    left -= if fits { wide[*i] } else { 0.0 };
                    !fits
                });
                if open.len() == n || open.is_empty() {
                    break;
                }
            }
            // E, entre elas, quem tem mais a dizer leva mais.
            let all: f32 = open.iter().map(|i| wide[*i].sqrt()).sum();
            open.iter().for_each(|i| wide[*i] = (left * wide[*i].sqrt() / all).max(30.0));
        }
        let (mut g, mut y) = (Grid { w: wide.iter().map(|w| w + CELL.0 * 2.0).sum::<f32>() + copy, ..Grid::default() }, 0.0);
        for (i, r) in rows.iter().enumerate() {
            let (mut x, mut h) = (0.0, 18.0f32);
            for (j, b) in r.iter().enumerate() {
                if let Some(q) = para(i, b, wide[j]) {
                    h = h.max(q.height);
                    let gap = if right[j] { (wide[j] - across(b, &q)).max(0.0) } else { 0.0 };
                    g.cells.push((i, j, q, x + CELL.0 + gap, y + CELL.1));
                }
                x += wide[j] + CELL.0 * 2.0;
            }
            y += h + CELL.1 * 2.0;
            g.ends.push(y);
        }
        g
    }
}
/// Um texto já quebrado em linhas para uma largura.
pub struct Page {
    v: Vec<Laid>,
    pub w: f32,
    /// Até onde o texto vai de verdade: o balão abraça isto.
    pub wide: f32,
    pub h: f32,
    /// O tamanho do texto de que saiu: um que cresce se refaz.
    pub of: usize,
}
const HEAD: f32 = 26.0;
/// Num clique, a linha, a coluna e o link de uma tabela vão num número só.
const WIDEST: usize = 64;
const LINKS: usize = 1000;
/// Um texto corrido, com o código marcado e os links em outra cor.
#[allow(clippy::too_many_arguments)]
fn run(p: &mut Painter, pal: &Palette, b: &Block, q: &Para, (x, y): (f32, f32), ink: Color, mark: Option<(usize, usize)>, mut link: impl FnMut(Rect, usize)) {
    for (from, to) in &b.code {
        for r in q.boxes(*from, *to) {
            p.fill(rect(x + r.x - 3.0, y + r.y + 2.0, r.w + 6.0, r.h.min(21.0) - 3.0), 5.0, pal.track);
        }
    }
    shade(p, pal, q, (x, y), mark);
    p.para(q, x, y, ink);
    for (n, (from, to, _)) in b.links.iter().enumerate().take(LINKS) {
        let v = q.boxes(*from, *to);
        p.para_in(q, x, y, &v, pal.accent);
        for r in v {
            let r = rect(x + r.x, y + r.y, r.w, r.h);
            p.fill(rect(r.x, r.bottom() - 3.0, r.w, 1.0), 0.0, pal.accent.alpha(0.5));
            link(r, n);
        }
    }
}
/// O fundo do trecho marcado.
fn shade(p: &Painter, pal: &Palette, q: &Para, (x, y): (f32, f32), mark: Option<(usize, usize)>) {
    for r in mark.map_or(vec![], |(a, b)| q.boxes(a, b)) {
        p.fill(rect(x + r.x, y + r.y, r.w.max(4.0), r.h), 3.0, pal.accent.alpha(if pal.dark { 0.5 } else { 0.32 }));
    }
}
/// Um lugar no texto: o bloco, a célula (0 fora de uma tabela) e a letra.
pub type Spot = (usize, usize, usize);
/// O pedaço de uma parte que está entre dois lugares.
fn cut((a, b): (Spot, Spot), part: (usize, usize), len: usize) -> Option<(usize, usize)> {
    let (first, last) = ((a.0, a.1), (b.0, b.1));
    if part < first || part > last {
        return None;
    }
    let (from, to) = (if part == first { a.2.min(len) } else { 0 }, if part == last { b.2.min(len) } else { len });
    (to > from).then_some((from, to))
}
fn slice(s: &str, from: usize, to: usize) -> String {
    String::from_utf16_lossy(&s.encode_utf16().skip(from).take(to - from).collect::<Vec<_>>())
}
struct Part<'a> {
    at: (usize, usize),
    b: &'a Block,
    para: &'a Para,
    x: f32,
    y: f32,
    /// De onde até onde, na vertical, o ponteiro fala dela.
    band: (f32, f32),
}
impl Page {
    /// As partes com texto que se marca, na ordem da leitura.
    fn parts(&self) -> Vec<Part<'_>> {
        let mut v = vec![];
        for (i, l) in self.v.iter().enumerate() {
            match &l.b.kind {
                Kind::Table(rows, _) => v.extend(l.grid.cells.iter().enumerate().map(|(n, (r, c, para, x, y))| {
                    let top = if *r == 0 { 0.0 } else { l.grid.ends[r - 1] };
                    Part { at: (i, n), b: &rows[*r][*c], para, x: *x, y: l.y + y, band: (l.y + top, l.y + l.grid.ends[*r]) }
                })),
                Kind::Rule => {}
                // Um gráfico entra inteiro, como a tabela dele.
                Kind::Chart(c) => v.push(Part { at: (i, 0), b: &l.b, para: &l.para, x: 0.0, y: l.y, band: (l.y, l.y + c.height()) }),
                k => {
                    let y = l.y + if *k == Kind::Code { HEAD } else { 0.0 };
                    v.push(Part { at: (i, 0), b: &l.b, para: &l.para, x: l.x, y, band: (y, y + l.para.height) });
                }
            }
        }
        v
    }
    /// O lugar do texto mais perto de um ponto da página.
    pub fn at(&self, x: f32, y: f32) -> Option<Spot> {
        let away = |v: f32, a: f32, b: f32| (a - v).max(v - b).max(0.0);
        let far = |q: &Part| (away(y, q.band.0, q.band.1), away(x, q.x, q.x + q.para.width));
        let q = self.parts().into_iter().min_by(|a, b| far(a).partial_cmp(&far(b)).unwrap_or(std::cmp::Ordering::Equal))?;
        if let Kind::Chart(_) = q.b.kind {
            return Some((q.at.0, 0, if y > (q.band.0 + q.band.1) / 2.0 { units(&q.b.text) } else { 0 }));
        }
        Some((q.at.0, q.at.1, q.para.at(x - q.x, (y - q.y).clamp(0.0, (q.para.height - 1.0).max(0.0))).min(units(&q.b.text))))
    }
    /// A linha em que um lugar está, na página.
    pub fn line(&self, s: Spot) -> Option<Rect> {
        let q = self.parts().into_iter().find(|q| q.at == (s.0, s.1))?;
        if let Kind::Chart(_) = q.b.kind {
            return Some(rect(200.0, if s.2 > 0 { q.band.1 - 20.0 } else { q.band.0 }, 1.0, 20.0));
        }
        let (x, y) = q.para.spot(s.2);
        Some(rect(q.x + x, q.y + y, 1.0, q.para.height / q.para.rows as f32))
    }
    /// A palavra em volta de um lugar.
    pub fn word(&self, s: Spot) -> Option<(Spot, Spot)> {
        let q = self.parts().into_iter().find(|q| q.at == (s.0, s.1))?;
        let t: Vec<char> = q.b.text.chars().flat_map(|c| std::iter::repeat_n(c, c.len_utf16())).collect();
        let on = |i: usize| t.get(i).is_some_and(|c| c.is_alphanumeric() || *c == '_');
        let i = if on(s.2) { s.2 } else { s.2.checked_sub(1).filter(|i| on(*i))? };
        let from = (0..i).rev().take_while(|i| on(*i)).last().unwrap_or(i);
        let to = (i..t.len()).take_while(|i| on(*i)).last().unwrap_or(i) + 1;
        Some(((s.0, s.1, from), (s.0, s.1, to)))
    }
    pub fn all(&self) -> (Spot, Spot) {
        ((0, 0, 0), (self.v.len(), 0, 0))
    }
    /// O texto entre dois lugares, sem os sinais do Markdown.
    pub fn marked(&self, m: (Spot, Spot)) -> String {
        let parts = self.parts();
        let mut out = String::new();
        let mut last: Option<(usize, usize)> = None;
        let item = |i: usize| matches!(self.v[i].b.kind, Kind::Item(..));
        let gap = |out: &mut String, last: Option<(usize, usize)>, i: usize, row: usize| match last {
            Some((l, r)) if l == i => out.push(if r == row { '\t' } else { '\n' }),
            Some((l, _)) => out.push_str(if item(l) && item(i) { "\n" } else { "\n\n" }),
            None => {}
        };
        for (i, l) in self.v.iter().enumerate() {
            for q in parts.iter().filter(|q| q.at.0 == i) {
                let Some((from, to)) = cut(m, q.at, units(&q.b.text)) else { continue };
                let row = l.grid.cells.get(q.at.1).map_or(0, |c| c.0);
                gap(&mut out, last, i, row);
                if let (Kind::Item(s, _), 0, true) = (&l.b.kind, from, m.0 .0 != m.1 .0) {
                    out.push_str(if s == "•" { "-" } else { s });
                    out.push(' ');
                }
                out.push_str(&slice(&q.b.text, from, to));
                last = Some((i, row));
            }
        }
        out
    }
    pub fn new(p: &Painter, t: &Types, s: &str, w: f32) -> Page {
        let (mut v, mut y, mut wide): (Vec<Laid>, f32, f32) = (vec![], 0.0, 0.0);
        for b in parse(s) {
            let (kind, x, pad) = match &b.kind {
                Kind::Head => (&t.head, 0.0, 0.0),
                Kind::Item(_, d) => (&t.text, 22.0 + *d as f32 * 18.0, 0.0),
                Kind::Quote => (&t.text, 14.0, 0.0),
                Kind::Code => (&t.code, 12.0, HEAD + 10.0),
                _ => (&t.text, 0.0, 0.0),
            };
            let grid = if let Kind::Table(rows, right) = &b.kind { Grid::new(p, t, rows, right, w) } else { Grid::default() };
            let drawn = match &b.kind {
                Kind::Table(..) => Some((grid.ends.last().copied().unwrap_or(0.0), grid.w)),
                Kind::Chart(c) => Some((c.height(), w.min(560.0))),
                _ => None,
            };
            let text = if drawn.is_some() { "" } else { &b.text };
            let Ok(mut para) = p.shared().para(kind, text, w - x - if b.kind == Kind::Code { 12.0 } else { 0.0 }, 0.0) else { continue };
            if !b.bold.is_empty() {
                para.heavy(&b.bold);
            }
            if let Some(l) = v.last() {
                y += match (&l.b.kind, &b.kind) {
                    (Kind::Item(..), Kind::Item(..)) => 3.0,
                    (_, Kind::Head) => 14.0,
                    (Kind::Head, _) => 4.0,
                    _ => 9.0,
                };
            }
            let h = drawn.map_or(if b.kind == Kind::Rule { 9.0 } else { para.height + pad }, |d| d.0);
            // O negrito alarga as letras depois da medida.
            let own = if b.bold.is_empty() { para.width } else { para.boxes(0, units(&b.text)).iter().map(|q| q.right()).fold(0.0, f32::max) };
            wide = wide.max(drawn.map_or(0.0, |d| d.1)).max(x + own + if b.kind == Kind::Code { 12.0 + 24.0 * (para.rows == 1) as u8 as f32 } else { 0.0 });
            v.push(Laid { b, para, x, y, grid });
            y += h;
        }
        Page { v, w, wide: (wide + 1.0).ceil().min(w), h: y, of: s.len() }
    }
    /// `click` recebe onde se pode clicar: um link, ou copiar um bloco de código.
    pub fn draw(&self, p: &mut Painter, pal: &Palette, x: f32, y: f32, mark: Option<(Spot, Spot)>, mut click: impl FnMut(Rect, Click)) {
        for (i, l) in self.v.iter().enumerate() {
            let (lx, ly) = (x + l.x, y + l.y);
            let on = |n: usize, b: &Block| mark.and_then(|m| cut(m, (i, n), units(&b.text)));
            let tall = match &l.b.kind {
                Kind::Table(..) => l.grid.ends.last().copied().unwrap_or(0.0),
                Kind::Chart(c) => c.height(),
                _ => l.para.height + HEAD + 12.0,
            };
            if !p.sees(rect(x, ly, self.w, tall)) {
                continue;
            }
            match &l.b.kind {
                Kind::Rule => {
                    p.fill(rect(x, ly + 4.0, self.wide, 1.0), 0.0, pal.line);
                    continue;
                }
                Kind::Item(m, _) => p.text(m, rect(lx - 24.0, ly, 19.0, 21.0), style(if m.len() > 2 && m.ends_with('.') { 12.0 } else { 13.0 }, 600, pal.dim, Align::Right)),
                Kind::Quote => p.fill(rect(x + 2.0, ly + 2.0, 3.0, l.para.height - 4.0), 1.5, pal.accent.alpha(0.55)),
                Kind::Code => {
                    let r = rect(x, ly, self.wide, l.para.height + HEAD + 10.0);
                    p.fill(r, 11.0, pal.well);
                    p.stroke(r, 11.0, 1.0, pal.line);
                    let c = rect(r.right() - 30.0, r.y + 3.0, 24.0, 22.0);
                    p.icon('\u{E8C8}', c, 11.5, pal.dim);
                    click(c, Click::Copy(i));
                    shade(p, pal, &l.para, (lx, ly + HEAD), on(0, &l.b));
                    p.para(&l.para, lx, ly + HEAD, pal.text);
                    continue;
                }
                Kind::Table(rows, _) => {
                    let g = &l.grid;
                    let r = rect(x, ly, g.w, tall);
                    p.fill(r, 11.0, pal.well);
                    p.stroke(r, 11.0, 1.0, pal.line);
                    for (n, y) in g.ends.iter().enumerate().take(g.ends.len() - 1) {
                        p.fill(rect(x + 1.0, ly + y, g.w - 2.0, 1.0), 0.0, if n == 0 { pal.faint.alpha(pal.faint.a * 0.7) } else { pal.line });
                    }
                    for (n, (i0, j, q, cx, cy)) in g.cells.iter().enumerate() {
                        let at = (x + cx, ly + cy);
                        if p.sees(rect(at.0, at.1, self.w, q.height)) {
                            run(p, pal, &rows[*i0][*j], q, at, if *i0 == 0 { pal.dim } else { pal.text }, on(n, &rows[*i0][*j]), |r, n| click(r, Click::Link(i, i0 * WIDEST * LINKS + j * LINKS + n)));
                        }
                    }
                    let c = rect(r.right() - 29.0, r.y + 4.0, 24.0, 22.0);
                    p.icon('\u{E8C8}', c, 11.5, pal.dim);
                    click(c, Click::Copy(i));
                    continue;
                }
                Kind::Chart(c) => {
                    let r = rect(x, ly, self.w.min(560.0), tall);
                    p.fill(r, 11.0, pal.well);
                    p.stroke(r, 11.0, 1.0, pal.line);
                    c.draw(p, pal, r);
                    if on(0, &l.b).is_some() {
                        p.fill(r, 11.0, pal.accent.alpha(0.2));
                        p.stroke(r, 11.0, 1.4, pal.accent);
                    }
                    let c = rect(r.right() - 31.0, r.y + 6.0, 24.0, 22.0);
                    p.icon('\u{E8C8}', c, 11.5, pal.dim);
                    click(c, Click::Copy(i));
                    continue;
                }
                _ => {}
            }
            let ink = if l.b.kind == Kind::Quote { pal.dim } else { pal.text };
            run(p, pal, &l.b, &l.para, (lx, ly), ink, on(0, &l.b), |r, n| click(r, Click::Link(i, n)));
        }
    }
    /// O que há num clique: o texto do bloco, ou o que o link mostra e aonde leva.
    pub fn code(&self, i: usize) -> Option<&str> {
        self.v.get(i).map(|l| l.b.text.as_str())
    }
    pub fn link(&self, i: usize, n: usize) -> Option<(String, &str)> {
        let mut b = &self.v.get(i)?.b;
        if let Kind::Table(rows, _) = &b.kind {
            b = rows.get(n / (WIDEST * LINKS))?.get(n / LINKS % WIDEST)?;
        }
        let (from, to, url) = b.links.get(n % LINKS)?;
        Some((slice(&b.text, *from, *to), url))
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Link(usize, usize),
    Copy(usize),
}

#[cfg(test)]
mod tests {
    use super::*;
    fn kinds(s: &str) -> Vec<(Kind, String)> {
        parse(s).into_iter().map(|b| (b.kind, b.text)).collect()
    }
    #[test]
    fn blocos() {
        let v = kinds("# Título **x**\num\ndois\n\ntrês\n- a\n  - b\n2. c\n- [x] d\n> q\n> r\n\n---\n```rust\nfn a() {\n\n}\n```\nfim");
        let item = |m: &str, d| Kind::Item(m.into(), d);
        let want = [(Kind::Head, "Título x"), (Kind::Text, "um\ndois"), (Kind::Text, "três"), (item("•", 0), "a"), (item("•", 1), "b"), (item("2.", 0), "c"), (item("☑", 0), "d"), (Kind::Quote, "q\nr"), (Kind::Rule, ""), (Kind::Code, "fn a() {\n\n}"), (Kind::Text, "fim")];
        assert_eq!(v, want.map(|(k, s)| (k, s.to_string())));
        // Ainda sendo escrito.
        assert_eq!(kinds("```\nlet a"), [(Kind::Code, "let a".to_string())]);
        assert_eq!(kinds("```"), [(Kind::Code, String::new())]);
        let v = parse("| Área | **27/12** | Total |\n|---|:--|---|\n| `a|b` | [x](https://a.b) c\\|d | R$ 1.200,50 |\n| só uma |\nfim");
        let Kind::Table(rows, right) = &v[0].kind else { panic!("{v:?}") };
        assert_eq!((v.len(), rows.len(), right.as_slice(), v[0].text.as_str()), (2, 3, &[false, false, true][..], "Área\t27/12\tTotal\na|b\tx c|d\tR$ 1.200,50\nsó uma"));
        assert_eq!((rows[0][1].bold.len(), rows[1][1].links.len(), rows[1][0].code.len()), (1, 1, 1));
        let g = |end: &str| parse(&format!("```gráfico\ntipo: barras\na: 1\nb: 2{end}")).remove(0).kind;
        assert!(matches!(g("\n```"), Kind::Chart(_)) && g("") == Kind::Code && g(" x\n```") == Kind::Code, "inteiro, ainda escrevendo e torto");
    }
    #[test]
    fn dentro_da_frase() {
        let b = &parse("😀 **forte** e `co*de` em [site](https://a.b/c) ou https://x.y/z. Fim")[0];
        assert_eq!(b.text, "😀 forte e co*de em site ou https://x.y/z. Fim");
        // O emoji conta como dois.
        assert_eq!((&b.bold[..], &b.code[..]), (&[(3, 8)][..], &[(11, 16)][..]));
        assert_eq!(b.links, [(20, 24, "https://a.b/c".to_string()), (28, 41, "https://x.y/z".to_string())]);
        for s in ["2 ** 3", "a ` b", "[x](y", "**", "*a*", "nota[1]"] {
            assert_eq!(parse(s)[0].text, s);
        }
        // Só endereço da internet vira link.
        assert!(parse("[abrir](file:///c:/x.exe)")[0].links.is_empty());
    }
}
