//! JSON no tamanho do que se usa aqui: ler uma linha, achar um campo, escrever outra.
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<J>),
    Map(Vec<(String, J)>),
}
/// O que vem de fora não pode esgotar a pilha.
const DEEP: usize = 200;

impl J {
    pub fn map<const N: usize>(v: [(&str, J); N]) -> J {
        J::Map(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }
    pub fn get(&self, k: &str) -> &J {
        const NONE: J = J::Null;
        match self {
            J::Map(v) => v.iter().find(|x| x.0 == k).map_or(&NONE, |x| &x.1),
            _ => &NONE,
        }
    }
    /// Um campo dentro de outro: `at("message.content")`.
    pub fn at(&self, path: &str) -> &J {
        path.split('.').fold(self, |j, k| j.get(k))
    }
    pub fn str(&self) -> &str {
        if let J::Str(s) = self { s } else { "" }
    }
    pub fn num(&self) -> f64 {
        if let J::Num(n) = self { *n } else { 0.0 }
    }
    pub fn yes(&self) -> bool {
        *self == J::Bool(true)
    }
    pub fn list(&self) -> &[J] {
        if let J::List(v) = self { v } else { &[] }
    }
    pub fn read(s: &str) -> Option<J> {
        let mut r = Reader { b: s.as_bytes(), i: 0 };
        let j = r.value(0)?;
        r.space();
        (r.i == r.b.len()).then_some(j)
    }
    pub fn write(&self) -> String {
        let mut o = String::new();
        self.put(&mut o);
        o
    }
    fn put(&self, o: &mut String) {
        match self {
            J::Null => o.push_str("null"),
            J::Bool(b) => o.push_str(if *b { "true" } else { "false" }),
            J::Num(n) if n.is_finite() => {
                let _ = write!(o, "{n}");
            }
            J::Num(_) => o.push_str("null"),
            J::Str(s) => quote(s, o),
            J::List(v) => {
                o.push('[');
                for (i, x) in v.iter().enumerate() {
                    if i > 0 {
                        o.push(',');
                    }
                    x.put(o);
                }
                o.push(']');
            }
            J::Map(v) => {
                o.push('{');
                for (i, (k, x)) in v.iter().enumerate() {
                    if i > 0 {
                        o.push(',');
                    }
                    quote(k, o);
                    o.push(':');
                    x.put(o);
                }
                o.push('}');
            }
        }
    }
}
impl From<&str> for J {
    fn from(s: &str) -> J {
        J::Str(s.into())
    }
}
impl From<String> for J {
    fn from(s: String) -> J {
        J::Str(s)
    }
}
impl From<f64> for J {
    fn from(n: f64) -> J {
        J::Num(n)
    }
}
impl From<bool> for J {
    fn from(b: bool) -> J {
        J::Bool(b)
    }
}
fn quote(s: &str, o: &mut String) {
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}
impl Reader<'_> {
    fn space(&mut self) {
        while self.b.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }
    fn eat(&mut self, s: &str) -> Option<()> {
        self.b[self.i..].starts_with(s.as_bytes()).then(|| self.i += s.len())
    }
    fn value(&mut self, deep: usize) -> Option<J> {
        if deep > DEEP {
            return None;
        }
        self.space();
        match self.b.get(self.i)? {
            b'n' => self.eat("null").map(|_| J::Null),
            b't' => self.eat("true").map(|_| J::Bool(true)),
            b'f' => self.eat("false").map(|_| J::Bool(false)),
            b'"' => self.text().map(J::Str),
            b'[' => {
                self.i += 1;
                let mut v = vec![];
                self.space();
                if self.eat("]").is_some() {
                    return Some(J::List(v));
                }
                loop {
                    v.push(self.value(deep + 1)?);
                    self.space();
                    if self.eat(",").is_none() {
                        return self.eat("]").map(|_| J::List(v));
                    }
                }
            }
            b'{' => {
                self.i += 1;
                let mut v = vec![];
                self.space();
                if self.eat("}").is_some() {
                    return Some(J::Map(v));
                }
                loop {
                    self.space();
                    let k = self.text()?;
                    self.space();
                    self.eat(":")?;
                    v.push((k, self.value(deep + 1)?));
                    self.space();
                    if self.eat(",").is_none() {
                        return self.eat("}").map(|_| J::Map(v));
                    }
                }
            }
            _ => {
                let from = self.i;
                while self.b.get(self.i).is_some_and(|c| matches!(c, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')) {
                    self.i += 1;
                }
                std::str::from_utf8(&self.b[from..self.i]).ok()?.parse().ok().map(J::Num)
            }
        }
    }
    fn hex(&mut self) -> Option<u32> {
        let s = self.b.get(self.i..self.i + 4)?;
        self.i += 4;
        u32::from_str_radix(std::str::from_utf8(s).ok()?, 16).ok()
    }
    fn text(&mut self) -> Option<String> {
        self.eat("\"")?;
        let mut o = vec![];
        loop {
            // O trecho até a próxima aspa ou barra entra inteiro.
            let n = self.b[self.i..].iter().position(|c| matches!(c, b'"' | b'\\'))?;
            o.extend_from_slice(&self.b[self.i..self.i + n]);
            self.i += n + 1;
            if self.b[self.i - 1] == b'"' {
                return String::from_utf8(o).ok();
            }
            let c = *self.b.get(self.i)?;
            self.i += 1;
            let c = match c {
                b'n' => '\n',
                b't' => '\t',
                b'r' => '\r',
                b'b' => '\u{8}',
                b'f' => '\u{c}',
                b'u' => {
                    let a = self.hex()?;
                    let mut n = a;
                    if (0xd800..0xdc00).contains(&a) && self.b[self.i..].starts_with(b"\\u") {
                        let was = self.i;
                        self.i += 2;
                        match self.hex()? {
                            b if (0xdc00..0xe000).contains(&b) => n = 0x10000 + ((a - 0xd800) << 10) + (b - 0xdc00),
                            _ => self.i = was,
                        }
                    }
                    char::from_u32(n).unwrap_or('\u{fffd}')
                }
                c => c as char,
            };
            o.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vai_e_volta() {
        let s = r#"{"a":[1,-2.5,true,null],"b":{"c":"é \"x\"\n\\"},"d":""}"#;
        assert_eq!(J::read(s).unwrap().write(), s);
        assert_eq!(J::read(r#" { "a" : "\u00e9\ud83d\ude00" } "#).unwrap().get("a").str(), "é😀");
        assert_eq!(J::read(s).unwrap().at("b.c").str(), "é \"x\"\n\\");
        assert_eq!(J::Str("\u{1}".into()).write(), "\"\\u0001\"");
    }
    #[test]
    fn o_que_nao_e_json() {
        for s in ["", "{", "[1,", "{\"a\"}", "\"abc", "\"\\u12", "nada", "{} x", "\"\\"] {
            assert_eq!(J::read(s), None, "{s}");
        }
        assert_eq!(J::read(&"[".repeat(100_000)), None);
        // Meio par de letras compostas não derruba.
        assert_eq!(J::read(r#""\ud83dx""#).unwrap().str(), "\u{fffd}x");
    }
}
