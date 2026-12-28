//! O que os agentes escrevem, em Markdown, virando parágrafos, listas e blocos de código.
use smooth_base::style;
use smooth_compose::painter::{Para, Type};
use smooth_compose::{Align, Painter};
use smooth_shapes::color::Palette;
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
/// Uma tabela, com as colunas alinhadas por espaços.
fn table(rows: &[&str]) -> String {
    let cells = |r: &str| r.trim().trim_matches('|').split('|').map(|c| c.trim().replace("**", "").replace('`', "")).collect::<Vec<_>>();
    let v: Vec<Vec<String>> = rows.iter().map(|r| cells(r)).filter(|r| !r.iter().all(|c| c.chars().all(|c| matches!(c, '-' | ':')))).collect();
    let wide: Vec<usize> = (0..v.iter().map(Vec::len).max().unwrap_or(0)).map(|i| v.iter().filter_map(|r| r.get(i)).map(|c| c.chars().count()).max().unwrap_or(0)).collect();
    v.iter().map(|r| r.iter().zip(&wide).map(|(c, w)| format!("{c:<w$}")).collect::<Vec<_>>().join("   ").trim_end().to_string()).collect::<Vec<_>>().join("\n")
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
            out.push(Block { text: all[i..i + n].join("\n").replace('\t', "    "), ..block(Kind::Code, "") });
            i = (i + n + 1).min(all.len());
        } else if t.starts_with('|') && all.get(i).is_some_and(|l| l.trim().starts_with('|')) {
            let n = all[i..].iter().take_while(|l| l.trim().starts_with('|')).count();
            out.push(Block { text: table(&all[i - 1..i + n]), ..block(Kind::Code, "") });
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
    pub code: Type,
}
impl Types {
    pub fn new(p: &Painter) -> Option<Types> {
        let s = p.shared();
        let mono = ["Cascadia Mono", "Consolas"].into_iter().find(|f| s.has_family(f)).unwrap_or("Courier New");
        Some(Types { text: s.kind("", 13.5, 450, true, 21.0).ok()?, head: s.kind("", 15.5, 700, true, 24.0).ok()?, code: s.kind(mono, 12.5, 400, true, 18.0).ok()? })
    }
}
struct Laid {
    b: Block,
    para: Para,
    x: f32,
    y: f32,
}
/// Um texto já quebrado em linhas para uma largura.
pub struct Page {
    v: Vec<Laid>,
    pub w: f32,
    pub h: f32,
    /// O tamanho do texto de que saiu: um que cresce se refaz.
    pub of: usize,
}
const HEAD: f32 = 26.0;
impl Page {
    pub fn new(p: &Painter, t: &Types, s: &str, w: f32) -> Page {
        let (mut v, mut y): (Vec<Laid>, f32) = (vec![], 0.0);
        for b in parse(s) {
            let (kind, x, pad) = match &b.kind {
                Kind::Head => (&t.head, 0.0, 0.0),
                Kind::Item(_, d) => (&t.text, 22.0 + *d as f32 * 18.0, 0.0),
                Kind::Quote => (&t.text, 14.0, 0.0),
                Kind::Code => (&t.code, 12.0, HEAD + 10.0),
                _ => (&t.text, 0.0, 0.0),
            };
            let Ok(mut para) = p.shared().para(kind, &b.text, w - x - if b.kind == Kind::Code { 12.0 } else { 0.0 }, 0.0) else { continue };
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
            let h = if b.kind == Kind::Rule { 9.0 } else { para.height + pad };
            v.push(Laid { b, para, x, y });
            y += h;
        }
        Page { v, w, h: y, of: s.len() }
    }
    /// `click` recebe onde se pode clicar: um link, ou copiar um bloco de código.
    pub fn draw(&self, p: &mut Painter, pal: &Palette, x: f32, y: f32, mut click: impl FnMut(Rect, Click)) {
        for (i, l) in self.v.iter().enumerate() {
            let (lx, ly) = (x + l.x, y + l.y);
            if !p.sees(rect(x, ly, self.w, l.para.height + HEAD + 12.0)) {
                continue;
            }
            match &l.b.kind {
                Kind::Rule => {
                    p.fill(rect(x, ly + 4.0, self.w, 1.0), 0.0, pal.line);
                    continue;
                }
                Kind::Item(m, _) => p.text(m, rect(lx - 24.0, ly, 19.0, 21.0), style(if m.len() > 2 && m.ends_with('.') { 12.0 } else { 13.0 }, 600, pal.dim, Align::Right)),
                Kind::Quote => p.fill(rect(x + 2.0, ly + 2.0, 3.0, l.para.height - 4.0), 1.5, pal.accent.alpha(0.55)),
                Kind::Code => {
                    let r = rect(x, ly, self.w, l.para.height + HEAD + 10.0);
                    p.fill(r, 11.0, pal.well);
                    p.stroke(r, 11.0, 1.0, pal.line);
                    let c = rect(r.right() - 30.0, r.y + 3.0, 24.0, 22.0);
                    p.icon('\u{E8C8}', c, 11.5, pal.dim);
                    click(c, Click::Copy(i));
                    p.para(&l.para, lx, ly + HEAD, pal.text);
                    continue;
                }
                _ => {}
            }
            for (a, b) in &l.b.code {
                for q in l.para.boxes(*a, *b) {
                    p.fill(rect(lx + q.x - 3.0, ly + q.y + 2.0, q.w + 6.0, 18.0), 5.0, pal.track);
                }
            }
            p.para(&l.para, lx, ly, if l.b.kind == Kind::Quote { pal.dim } else { pal.text });
            for (n, (a, b, _)) in l.b.links.iter().enumerate() {
                let v = l.para.boxes(*a, *b);
                p.para_in(&l.para, lx, ly, &v, pal.accent);
                for q in v {
                    let r = rect(lx + q.x, ly + q.y, q.w, q.h);
                    p.fill(rect(r.x, r.y + 18.0, r.w, 1.0), 0.0, pal.accent.alpha(0.5));
                    click(r, Click::Link(i, n));
                }
            }
        }
    }
    /// O que há num clique: o texto do bloco, ou o que o link mostra e aonde leva.
    pub fn code(&self, i: usize) -> Option<&str> {
        self.v.get(i).map(|l| l.b.text.as_str())
    }
    pub fn link(&self, i: usize, n: usize) -> Option<(String, &str)> {
        let b = &self.v.get(i)?.b;
        let (from, to, url) = b.links.get(n)?;
        Some((String::from_utf16_lossy(&b.text.encode_utf16().skip(*from).take(to - from).collect::<Vec<_>>()), url))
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
        assert_eq!(kinds("| a | bb |\n|---|:--|\n| ccc | d |"), [(Kind::Code, "a     bb\nccc   d".to_string())]);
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
