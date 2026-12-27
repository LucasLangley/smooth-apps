//! Abre páginas simples: parágrafos, títulos, listas, links e o jeito das letras. Só lê.
use crate::model::*;
use std::sync::Arc;

#[derive(Clone)]
struct Now {
    tag: String,
    face: Face,
    side: Side,
    pre: bool,
}
fn entity(s: &str) -> Option<char> {
    if let Some(n) = s.strip_prefix('#') {
        let v = match n.strip_prefix(['x', 'X']) {
            Some(h) => u32::from_str_radix(h, 16),
            None => n.parse(),
        };
        return v.ok().and_then(char::from_u32);
    }
    Some(match s {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{A0}',
        "copy" => '©',
        "reg" => '®',
        "euro" => '€',
        "mdash" => '\u{2014}',
        "ndash" => '\u{2013}',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "bull" => '•',
        "deg" => '°',
        "ordf" => 'ª',
        "ordm" => 'º',
        _ => {
            // á, ê, ç e as outras: a letra e o nome do acento.
            let c = s.chars().next()?;
            let mark = match &s[c.len_utf8()..] {
                "acute" => 0x301,
                "grave" => 0x300,
                "circ" => 0x302,
                "tilde" => 0x303,
                "uml" => 0x308,
                "cedil" => 0x327,
                _ => return None,
            };
            const ALL: [(char, u32, char); 52] = [
                ('a', 0x301, 'á'), ('e', 0x301, 'é'), ('i', 0x301, 'í'), ('o', 0x301, 'ó'), ('u', 0x301, 'ú'), ('y', 0x301, 'ý'), ('A', 0x301, 'Á'), ('E', 0x301, 'É'), ('I', 0x301, 'Í'), ('O', 0x301, 'Ó'), ('U', 0x301, 'Ú'), ('Y', 0x301, 'Ý'),
                ('a', 0x300, 'à'), ('e', 0x300, 'è'), ('i', 0x300, 'ì'), ('o', 0x300, 'ò'), ('u', 0x300, 'ù'), ('A', 0x300, 'À'), ('E', 0x300, 'È'), ('I', 0x300, 'Ì'), ('O', 0x300, 'Ò'), ('U', 0x300, 'Ù'),
                ('a', 0x302, 'â'), ('e', 0x302, 'ê'), ('i', 0x302, 'î'), ('o', 0x302, 'ô'), ('u', 0x302, 'û'), ('A', 0x302, 'Â'), ('E', 0x302, 'Ê'), ('I', 0x302, 'Î'), ('O', 0x302, 'Ô'), ('U', 0x302, 'Û'),
                ('a', 0x303, 'ã'), ('o', 0x303, 'õ'), ('n', 0x303, 'ñ'), ('A', 0x303, 'Ã'), ('O', 0x303, 'Õ'), ('N', 0x303, 'Ñ'),
                ('a', 0x308, 'ä'), ('e', 0x308, 'ë'), ('i', 0x308, 'ï'), ('o', 0x308, 'ö'), ('u', 0x308, 'ü'), ('y', 0x308, 'ÿ'), ('A', 0x308, 'Ä'), ('E', 0x308, 'Ë'), ('I', 0x308, 'Ï'), ('O', 0x308, 'Ö'), ('U', 0x308, 'Ü'),
                ('c', 0x327, 'ç'), ('C', 0x327, 'Ç'), ('s', 0x327, 'ş'),
            ];
            ALL.iter().find(|x| x.0 == c && x.1 == mark)?.2
        }
    })
}
fn plain(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut rest = s;
    while let Some((a, b)) = rest.split_once('&') {
        o.push_str(a);
        let known = b.find(';').filter(|n| *n < 12).and_then(|n| Some((entity(b.get(..n)?)?, n)));
        match known {
            Some((c, n)) => {
                o.push(c);
                rest = &b[n + 1..];
            }
            None => {
                o.push('&');
                rest = b;
            }
        }
    }
    o + rest
}
fn attr(tag: &str, name: &str) -> Option<String> {
    // As letras minúsculas de alguns alfabetos têm outro tamanho: por isso só o ASCII muda.
    let low = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = low[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let rest = tag[from..].trim_start();
        if !low[..at].ends_with(|c: char| c.is_ascii_whitespace() || c == '"' || c == '\'') {
            continue;
        }
        let Some(v) = rest.strip_prefix('=').map(str::trim_start) else { continue };
        let v = match v.chars().next()? {
            q @ ('"' | '\'') => v[1..].split(q).next()?,
            _ => v.split(|c: char| c.is_whitespace() || c == '>').next()?,
        };
        return Some(plain(v));
    }
    None
}
fn color(s: &str) -> Option<u32> {
    let h = s.trim().strip_prefix('#')?;
    match h.len() {
        6 => u32::from_str_radix(h, 16).ok(),
        3 => u32::from_str_radix(h, 16).ok().map(|v| (v >> 8 & 15) * 0x110000 | (v >> 4 & 15) * 0x1100 | (v & 15) * 0x11),
        _ => None,
    }
}
fn css(n: &mut Now, s: &str) {
    for d in s.split(';') {
        let Some((k, v)) = d.split_once(':') else { continue };
        let v = v.trim();
        match k.trim().to_ascii_lowercase().as_str() {
            "color" => n.face.color = color(v).or(n.face.color),
            "background" | "background-color" => n.face.mark = color(v).or(n.face.mark),
            "font-weight" => n.face.bold = v == "bold" || v.parse::<u32>().is_ok_and(|w| w >= 600),
            "font-style" => n.face.italic = v == "italic",
            "text-decoration" => (n.face.under, n.face.strike) = (v.contains("underline"), v.contains("line-through")),
            "text-align" => n.side = match v { "center" => Side::Center, "right" => Side::Right, "justify" => Side::Both, _ => Side::Left },
            "font-size" => {
                let v = v.strip_suffix("pt").map(|v| (v, 2.0)).or(v.strip_suffix("px").map(|v| (v, 1.5))).and_then(|(v, k)| Some(v.trim().parse::<f32>().ok()? * k));
                if let Some(v) = v {
                    n.face.size = v.clamp(8.0, 400.0) as u16;
                }
            }
            _ => {}
        }
    }
}
const BLOCKS: [&str; 22] = ["p", "div", "h1", "h2", "h3", "h4", "h5", "h6", "li", "ul", "ol", "tr", "table", "blockquote", "pre", "section", "article", "header", "footer", "body", "hr", "title"];
pub fn read(s: &str) -> Text {
    let mut t = Text::default();
    let base = Now { tag: String::new(), face: (*t.base).clone(), side: Side::Left, pre: false };
    let mut stack: Vec<Now> = vec![base.clone()];
    let mut lists: Vec<Mark> = vec![];
    let mut out: Vec<Arc<Para>> = vec![];
    let mut cur = Para::new(t.base.clone(), Fmt::new());
    let mut rest = s;
    let mut item: Option<List> = None;
    while !rest.is_empty() {
        let now = stack.last().unwrap_or(&base).clone();
        let n = rest.find('<').unwrap_or(rest.len());
        if n > 0 {
            let mut p = plain(&rest[..n]);
            if now.pre {
                p = p.replace("\r\n", "\u{2028}").replace('\n', "\u{2028}");
            } else {
                // Vários espaços valem um, e nenhum no começo do parágrafo.
                let lead = p.starts_with([' ', '\t', '\r', '\n']) && !cur.text.is_empty() && !cur.text.ends_with([' ', TURN]);
                let tail = p.ends_with([' ', '\t', '\r', '\n']);
                let w = p.split([' ', '\t', '\r', '\n']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
                p = if w.is_empty() { if lead { " ".into() } else { String::new() } } else { format!("{}{w}{}", if lead { " " } else { "" }, if tail { " " } else { "" }) };
            }
            cur.push(&p, &Arc::new(now.face.clone()));
            rest = &rest[n..];
            continue;
        }
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.split_once("-->").map_or("", |r| r.1);
            continue;
        }
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        let shut = tag.starts_with('/');
        let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
        if BLOCKS.contains(&name.as_str()) {
            while cur.text.ends_with(' ') && !now.pre {
                let n = cur.text.len() - 1;
                cur = cur.part(0, n);
            }
            if !cur.text.is_empty() {
                let mut done = std::mem::replace(&mut cur, Para::new(t.base.clone(), Fmt::new()));
                done.fmt.side = now.side;
                if let Some(l) = item.take() {
                    (done.fmt.list, done.fmt.pad, done.fmt.first) = (Some(l), STEP * (l.level as i32 + 1), -360);
                }
                if let Some(h) = stack.iter().find_map(|n| n.tag.strip_prefix('h')?.parse::<u8>().ok().filter(|h| *h <= 3)) {
                    done.fmt.head = h;
                }
                out.push(Arc::new(done));
            }
        }
        if shut {
            if matches!(name.as_str(), "ul" | "ol") {
                lists.pop();
            }
            if let Some(i) = stack.iter().rposition(|n| n.tag == name).filter(|i| *i > 0) {
                stack.truncate(i);
            }
            continue;
        }
        if matches!(name.as_str(), "script" | "style" | "head" | "template") {
            let low = rest.to_ascii_lowercase();
            rest = low.find(&format!("</{name}")).map_or("", |i| &rest[i..]);
            continue;
        }
        if matches!(name.as_str(), "br" | "hr" | "img" | "meta" | "link" | "input" | "!doctype" | "") || tag.ends_with('/') || stack.len() > 500 {
            if name == "br" {
                cur.push("\u{2028}", &Arc::new(now.face));
            }
            continue;
        }
        let mut n = Now { tag: name.clone(), ..now };
        match name.as_str() {
            "b" | "strong" | "th" => n.face.bold = true,
            "i" | "em" | "cite" => n.face.italic = true,
            "u" | "ins" => n.face.under = true,
            "s" | "strike" | "del" => n.face.strike = true,
            "mark" => n.face.mark = Some(0xffff00),
            "pre" => (n.pre, n.face.font) = (true, "Consolas".into()),
            "code" | "kbd" => n.face.font = "Consolas".into(),
            "a" => {
                if let Some(l) = attr(tag, "href").filter(|l| l.starts_with("http") || l.starts_with("mailto:")) {
                    (n.face.link, n.face.under, n.face.color) = (Some(l.as_str().into()), true, Some(crate::LINK));
                }
            }
            "h1" | "h2" | "h3" => {
                let q = crate::docx::heading(&t.base, name.as_bytes()[1] - b'0');
                (n.face.size, n.face.bold) = (q.size, true);
            }
            "ul" => lists.push(Mark::Dot),
            "ol" => lists.push(Mark::Num),
            "li" => item = Some(List { mark: lists.last().copied().unwrap_or(Mark::Dot), level: lists.len().saturating_sub(1).min(8) as u8, close: false, start: None }),
            _ => {}
        }
        if let Some(s) = attr(tag, "style") {
            css(&mut n, &s);
        }
        stack.push(n);
    }
    if !cur.text.trim().is_empty() || out.is_empty() {
        out.push(Arc::new(cur));
    }
    t.paras = out;
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pagina_simples() {
        let t = read("<!DOCTYPE html><html><head><style>p{}</style></head><body><h1>T&iacute;tulo</h1>\n<p style='text-align:center'>Um <b>dois</b>  tr&ecirc;s<br>quatro &amp; &lt;5</p><ul><li>a<li><a href=\"https://exemplo.com\">b</a></ul><script>x < 1</script>fim");
        let s: Vec<&str> = t.paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(s, ["Título", "Um dois três\u{2028}quatro & <5", "a", "b", "fim"]);
        assert_eq!((t.paras[0].fmt.head, t.paras[1].fmt.side), (1, Side::Center));
        assert!(t.paras[1].runs[1].face.bold && t.paras[2].fmt.list.is_some() && t.paras[3].runs[0].face.link.is_some());
        t.paras.iter().for_each(|p| p.sound());
        for s in ["<", "<a", "<a href=", "&", "&;", "&é;", "<p style='color:#é12'>x", "<!--", "</p></p>x", "<ß href='İ'>é"] {
            read(s);
        }
    }
}
