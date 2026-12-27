//! Lê XML aos poucos: só o que um .docx usa. DTD é recusada inteira, e com ela as entidades de fora.
use std::borrow::Cow;
use std::collections::HashMap;

/// Mais fundo que isto não é um documento de verdade.
const DEEP: usize = 200;

#[derive(Debug, PartialEq)]
pub struct Bad;
#[derive(Debug, PartialEq)]
pub enum Tok<'a> {
    Open(Tag<'a>),
    Close,
    Text(Cow<'a, str>),
}
#[derive(Debug, PartialEq)]
pub struct Tag<'a> {
    pub name: Cow<'a, str>,
    pub attrs: Vec<(Cow<'a, str>, Cow<'a, str>)>,
}
impl Tag<'_> {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.0 == k).map(|a| &*a.1)
    }
    /// O atributo `w:val`, que quase tudo usa.
    pub fn val(&self) -> Option<&str> {
        self.get("w:val")
    }
    pub fn num(&self, k: &str) -> Option<i32> {
        // Há quem grave medidas com casas decimais.
        let v: f64 = self.get(k)?.trim().parse().ok()?;
        v.is_finite().then_some(v.clamp(-1e9, 1e9) as i32)
    }
    /// Uma opção de ligar: sem valor, está ligada.
    pub fn on(&self) -> bool {
        !matches!(self.val(), Some("0" | "false" | "off" | "none"))
    }
}
pub struct Xml<'a> {
    s: &'a str,
    at: usize,
    deep: usize,
    /// Um `<a/>` ainda deve o fechamento.
    owed: bool,
    /// Os apelidos deste arquivo que não são os de costume.
    alias: HashMap<String, &'static str>,
}
/// Os endereços podem ser os da versão "strict", com outro começo; o fim diz qual é.
fn usual(uri: &str) -> Option<&'static str> {
    let has = |s: &str| uri.ends_with(s);
    Some(if has("/wordprocessingml/2006/main") || has("/wordprocessingml/main") || has("/word/2003/wordml") { "w" }
        else if has("/officeDocument/relationships") || has("/officeDocument/2006/relationships") { "r" }
        else if has("/drawingml/main") || has("/drawingml/2006/main") { "a" }
        else if has("/drawingml/2006/wordprocessingDrawing") || has("/drawingml/wordprocessingDrawing") { "wp" }
        else if has("/drawingml/2006/picture") || has("/drawingml/picture") { "pic" }
        else if has("/markup-compatibility/2006") { "mc" }
        else if has("/officeDocument/2006/math") || has("/officeDocument/math") { "m" }
        else if uri == "urn:schemas-microsoft-com:vml" { "v" }
        else { return None })
}
impl<'a> Xml<'a> {
    pub fn new(s: &'a str) -> Xml<'a> {
        Xml { s, at: 0, deep: 0, owed: false, alias: HashMap::new() }
    }
    fn named(&self, n: &'a str) -> Cow<'a, str> {
        if self.alias.is_empty() {
            return n.into();
        }
        let (p, l) = n.split_once(':').unwrap_or(("", n));
        self.alias.get(p).map_or(n.into(), |a| format!("{a}:{l}").into())
    }
    pub fn next(&mut self) -> Result<Option<Tok<'a>>, Bad> {
        if std::mem::take(&mut self.owed) {
            self.deep -= 1;
            return Ok(Some(Tok::Close));
        }
        loop {
            let rest = &self.s[self.at..];
            if rest.is_empty() {
                return if self.deep == 0 { Ok(None) } else { Err(Bad) };
            }
            if !rest.starts_with('<') {
                let n = rest.find('<').unwrap_or(rest.len());
                self.at += n;
                return Ok(Some(Tok::Text(plain(&rest[..n])?)));
            }
            let skip = |end: &str| rest.find(end).map(|i| i + end.len()).ok_or(Bad);
            if rest.starts_with("<?") {
                self.at += skip("?>")?;
            } else if rest.starts_with("<!--") {
                self.at += skip("-->")?;
            } else if let Some(t) = rest.strip_prefix("<![CDATA[") {
                let n = t.find("]]>").ok_or(Bad)?;
                self.at += 9 + n + 3;
                return Ok(Some(Tok::Text(t[..n].into())));
            } else if rest.starts_with("<!") {
                return Err(Bad);
            } else if rest.starts_with("</") {
                self.at += skip(">")?;
                self.deep = self.deep.checked_sub(1).ok_or(Bad)?;
                return Ok(Some(Tok::Close));
            } else {
                return self.open().map(|t| Some(Tok::Open(t)));
            }
        }
    }
    fn open(&mut self) -> Result<Tag<'a>, Bad> {
        let s = self.s;
        let b = s.as_bytes();
        let mut i = self.at + 1;
        let word = |i: &mut usize| {
            let from = *i;
            while *i < b.len() && !matches!(b[*i], b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>' | b'=' | b'<') {
                *i += 1;
            }
            &s[from..*i]
        };
        let name = word(&mut i);
        if name.is_empty() {
            return Err(Bad);
        }
        let mut raw: Vec<(&'a str, Cow<'a, str>)> = vec![];
        loop {
            while b.get(i).is_some_and(|c| c.is_ascii_whitespace()) {
                i += 1;
            }
            match b.get(i) {
                Some(b'>') => {
                    i += 1;
                    break;
                }
                Some(b'/') if b.get(i + 1) == Some(&b'>') => {
                    i += 2;
                    self.owed = true;
                    break;
                }
                Some(_) => {
                    let k = word(&mut i);
                    while b.get(i).is_some_and(|c| c.is_ascii_whitespace() || *c == b'=') {
                        i += 1;
                    }
                    let q = *b.get(i).filter(|q| **q == b'"' || **q == b'\'').ok_or(Bad)?;
                    let n = s[i + 1..].find(q as char).ok_or(Bad)?;
                    if k.is_empty() || raw.len() > 400 {
                        return Err(Bad);
                    }
                    raw.push((k, plain(&s[i + 1..i + 1 + n])?));
                    i += n + 2;
                }
                None => return Err(Bad),
            }
        }
        self.at = i;
        self.deep += 1;
        if self.deep > DEEP {
            return Err(Bad);
        }
        for (k, v) in &raw {
            let p = if *k == "xmlns" { "" } else if let Some(p) = k.strip_prefix("xmlns:") { p } else { continue };
            if let Some(u) = usual(v).filter(|u| *u != p) {
                self.alias.insert(p.into(), u);
            }
        }
        let attrs = raw.into_iter().map(|(k, v)| (if k.contains(':') { self.named(k) } else { k.into() }, v)).collect();
        Ok(Tag { name: self.named(name), attrs })
    }
    /// Pula o que falta do elemento que acabou de abrir.
    pub fn skip(&mut self) -> Result<(), Bad> {
        let to = self.deep - 1;
        while self.deep > to {
            self.next()?;
        }
        Ok(())
    }
}
fn plain(s: &str) -> Result<Cow<'_, str>, Bad> {
    if !s.contains('&') {
        return Ok(s.into());
    }
    let mut o = String::with_capacity(s.len());
    let mut rest = s;
    while let Some((a, b)) = rest.split_once('&') {
        o.push_str(a);
        let (n, b) = b.split_once(';').ok_or(Bad)?;
        o.push(match n {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let n = n.strip_prefix('#').ok_or(Bad)?;
                let v = match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16),
                    None => n.parse(),
                };
                v.ok().and_then(char::from_u32).unwrap_or('\u{FFFD}')
            }
        });
        rest = b;
    }
    o.push_str(rest);
    Ok(o.into())
}
/// Para pôr um texto dentro de um XML.
pub fn safe(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '&' => o.push_str("&amp;"),
            '"' => o.push_str("&quot;"),
            '\u{FFFE}' | '\u{FFFF}' => {}
            c if c.is_control() && c != '\t' => {}
            c => o.push(c),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn all(s: &str) -> Result<Vec<String>, Bad> {
        let mut x = Xml::new(s);
        let mut v = vec![];
        while let Some(t) = x.next()? {
            v.push(match t {
                Tok::Open(t) => format!("<{}{}", t.name, t.attrs.iter().filter(|a| !a.0.starts_with("xmlns")).map(|a| format!(" {}={}", a.0, a.1)).collect::<String>()),
                Tok::Close => ">".into(),
                Tok::Text(t) => t.into_owned(),
            });
        }
        Ok(v)
    }
    #[test]
    fn le_o_que_importa() {
        let s = "<?xml version='1.0'?><!-- <x> --><w:a w:val='1 &gt; 0' b=\"\"><c/>oi &#233;&#x1F600;&amp;<![CDATA[<b>]]></w:a>";
        assert_eq!(all(s).unwrap(), ["<w:a w:val=1 > 0 b=", "<c", ">", "oi é😀&", "<b>", ">"]);
        // Outro apelido para o mesmo endereço.
        let s = "<ns0:p xmlns:ns0='http://schemas.openxmlformats.org/wordprocessingml/2006/main' ns0:val='x'/>";
        assert_eq!(all(s).unwrap(), ["<w:p w:val=x", ">"]);
    }
    #[test]
    fn recusa_sem_cair() {
        for s in ["<a>", "</a>", "<a b=c/>", "<a b='c>", "<", "<a", "<!DOCTYPE a [<!ENTITY x SYSTEM 'file:///c:/x'>]><a>&x;</a>", "<a>&x;</a>", "<a>&nada</a>", "<!-- ", "<![CDATA[", "<é ã"] {
            assert!(all(s).is_err(), "{s}");
        }
        assert!(all(&"<a>".repeat(100_000)).is_err());
    }
}
