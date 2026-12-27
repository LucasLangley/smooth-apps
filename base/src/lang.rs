//! O idioma dos textos. O português é o original e fica no código; `lang/en.txt` tem o inglês, uma
//! linha por texto. Windows em português mostra português; em qualquer outra língua, inglês.
use std::collections::HashMap;
use std::fmt::{Display, Write};
use std::sync::OnceLock;
use windows::Win32::Globalization::GetUserDefaultUILanguage;

type Words = HashMap<String, String>;

/// `"português" = "inglês"`, com `\n`, `\r`, `\"`, `\\` e `\x1b` como no código.
fn parse(s: &str) -> Words {
    let line = |l: &str| {
        let (a, b) = l.trim().strip_prefix('"')?.strip_suffix('"')?.split_once("\" = \"")?;
        Some((plain(a), plain(b)))
    };
    s.lines().filter_map(line).collect()
}
fn plain(s: &str) -> String {
    let (mut o, mut c) = (String::with_capacity(s.len()), s.chars());
    while let Some(x) = c.next() {
        if x != '\\' {
            o.push(x);
            continue;
        }
        match c.next() {
            Some('n') => o.push('\n'),
            Some('r') => o.push('\r'),
            Some('x') => {
                let h: String = c.by_ref().take(2).collect();
                o.push(u8::from_str_radix(&h, 16).map_or('?', char::from));
            }
            Some(x) => o.push(x),
            None => {}
        }
    }
    o
}
fn words() -> &'static Words {
    static W: OnceLock<Words> = OnceLock::new();
    W.get_or_init(|| parse(include_str!("lang/en.txt")))
}
/// Se os textos saem em inglês. `SMOOTH_APPS_LANG=en` (ou `pt`) escolhe na mão.
pub fn english() -> bool {
    static E: OnceLock<bool> = OnceLock::new();
    *E.get_or_init(|| match std::env::var("SMOOTH_APPS_LANG") {
        Ok(s) if s.starts_with("en") => true,
        Ok(s) if s.starts_with("pt") => false,
        // Os dez bits de baixo são a língua, sem o país: 0x16 é o português.
        _ => cfg!(not(test)) && unsafe { GetUserDefaultUILanguage() } & 0x3ff != 0x16,
    })
}
pub fn t(s: &'static str) -> &'static str {
    find(s)
}
/// O mesmo para um texto que não mora no programa inteiro.
pub fn find(s: &str) -> &str {
    if english() { words().get(s).map_or(s, |x| x.as_str()) } else { s }
}
/// Põe os valores no texto. `{}` pega o próximo; `{0}` escolhe, para línguas de outra ordem.
pub fn fill(s: &'static str, v: &[&dyn Display]) -> String {
    put(t(s), v)
}
fn put(s: &str, v: &[&dyn Display]) -> String {
    let (mut o, mut next, mut rest) = (String::with_capacity(s.len() + 16), 0, s);
    while let Some((a, b)) = rest.split_once('{') {
        let (n, b) = b.split_once('}').unwrap_or(("", b));
        o.push_str(a);
        let i = n.parse().unwrap_or(next);
        next = i + 1;
        if let Some(x) = v.get(i) {
            let _ = write!(o, "{x}");
        }
        rest = b;
    }
    o + rest
}
/// O que separa os decimais.
pub fn comma() -> &'static str {
    if english() { "." } else { "," }
}
/// Para o que o Windows escreve por nós: datas, ordem das letras, forma dos sinais.
pub fn locale() -> &'static str {
    if english() { "en-US" } else { "pt-BR" }
}

/// Um texto na língua de quem usa: `tr!("Abrir")`, ou `tr!("{} de {}", a, b)`.
#[macro_export]
macro_rules! tr {
    ($s:literal) => {
        $crate::lang::t($s)
    };
    ($s:literal, $($v:expr),+ $(,)?) => {
        $crate::lang::fill($s, &[$(&$v as &dyn std::fmt::Display),+])
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn preenche() {
        assert_eq!(put("{} de {}", &[&1, &"dois"]), "1 de dois");
        assert_eq!(put("{2}-{1}-{0} {}", &[&"d", &"m", &"a"]), "a-m-d m");
        assert_eq!(put("nada", &[]), "nada");
        assert_eq!(parse(r#""a \"b\"\n" = "\x1b[m""#).get("a \"b\"\n").unwrap(), "\x1b[m");
    }
    fn sources(d: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            let n = e.file_name();
            if p.is_dir() && n != "target" && n != "vendor" && n != ".git" && n != "dist" {
                sources(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("base/src/lang.rs") {
                out.push(p);
            }
        }
    }
    /// Todo `tr!` tem o seu inglês, e com os mesmos espaços para valores.
    #[test]
    fn nada_sem_traducao() {
        let mut v = vec![];
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join(".."), &mut v);
        let (mut seen, mut miss) = (0, vec![]);
        for p in v {
            let s = std::fs::read_to_string(&p).unwrap();
            // `include_str!("` também termina assim.
            for part in s.replace("_str!", "").split("tr!(\"").skip(1) {
                let mut end = 0;
                let b = part.as_bytes();
                while b[end] != b'"' {
                    end += if b[end] == b'\\' { 2 } else { 1 };
                }
                seen += 1;
                let k = plain(&part[..end]);
                if !words().contains_key(&k) {
                    miss.push(format!("{}: {k}", p.display()));
                }
            }
        }
        assert!(seen > 500, "só achei {seen}");
        assert!(miss.is_empty(), "sem inglês:\n{}", miss.join("\n"));
        for (a, b) in words() {
            assert_eq!(a.matches('{').count(), b.matches('{').count(), "{a}");
        }
    }
}
