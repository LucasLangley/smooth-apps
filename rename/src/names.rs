//! As contas: do nome de antes para o de depois.
use smooth_base::tr;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Case {
    Low,
    High,
    Words,
}
#[derive(Clone, Debug, PartialEq)]
pub enum How {
    /// Trocar um trecho por outro. `exact`: maiúsculas contam.
    Swap { find: String, by: String, exact: bool },
    /// Um nome novo com número: onde houver "#", ou no fim.
    Fresh { name: String, from: usize },
    Case(Case),
}
/// O nome e a extensão, com o ponto. Pastas não têm extensão.
pub fn split(p: &str, dir: bool) -> (&str, &str) {
    match p.rfind('.') {
        Some(i) if i > 0 && !dir => p.split_at(i),
        _ => (p, ""),
    }
}
/// Troca todos os `find`. Sem `exact`, "Foto" também acha "foto".
fn swap(s: &str, find: &str, by: &str, exact: bool) -> String {
    if find.is_empty() {
        return s.into();
    }
    if exact {
        return s.replace(find, by);
    }
    let low = |c: &char| c.to_lowercase().collect::<String>();
    let (s, f): (Vec<char>, Vec<char>) = (s.chars().collect(), find.chars().collect());
    let (mut out, mut i) = (String::new(), 0);
    while i < s.len() {
        if i + f.len() <= s.len() && s[i..i + f.len()].iter().map(low).eq(f.iter().map(low)) {
            out += by;
            i += f.len();
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
    out
}
fn words(s: &str) -> String {
    let mut start = true;
    s.chars()
        .flat_map(|c| {
            let v: Vec<char> = if start { c.to_uppercase().collect() } else { c.to_lowercase().collect() };
            start = !c.is_alphanumeric() && c != '\'';
            v
        })
        .collect()
}
/// "Praia ###" e 7 dão "Praia 007"; sem "#", o número vai no fim.
fn counted(name: &str, n: usize, wide: usize) -> String {
    let Some(a) = name.find('#') else { return format!("{} {n:0wide$}", name.trim_end()) };
    let len = name[a..].chars().take_while(|c| *c == '#').count();
    format!("{}{n:0len$}{}", &name[..a], &name[a + len..])
}
/// Cada nome novo, ou o que há de errado com ele.
pub fn plan(v: &[(PathBuf, bool)], how: &How) -> Vec<(String, Option<&'static str>)> {
    let old: Vec<String> = v.iter().map(|p| p.0.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
    let last = if let How::Fresh { from, .. } = how { from + v.len().max(1) - 1 } else { 0 };
    let wide = last.to_string().len();
    let new: Vec<String> = old
        .iter()
        .zip(v)
        .enumerate()
        .map(|(i, (o, p))| {
            let (stem, ext) = split(o, p.1);
            let s = match how {
                How::Swap { find, by, exact } => swap(stem, find, by, *exact),
                How::Fresh { name, .. } if name.trim().is_empty() => return o.clone(),
                How::Fresh { name, from } => counted(name, from + i, wide),
                How::Case(Case::Low) => stem.to_lowercase(),
                How::Case(Case::High) => stem.to_uppercase(),
                How::Case(Case::Words) => words(stem),
            };
            // O Windows não aceita espaço no começo sem confusão, nem ponto ou espaço no fim.
            let s = s.trim();
            if ext.is_empty() { s.trim_end_matches(['.', ' ']).to_string() } else { format!("{s}{ext}") }
        })
        .collect();
    let key = |p: &PathBuf, n: &str| (p.parent().map(|d| d.to_string_lossy().to_lowercase()).unwrap_or_default(), n.to_lowercase());
    let mut times: HashMap<_, usize> = HashMap::new();
    for (p, n) in v.iter().zip(&new) {
        *times.entry(key(&p.0, n)).or_default() += 1;
    }
    let from: std::collections::HashSet<_> = v.iter().zip(&old).map(|(p, o)| key(&p.0, o)).collect();
    v.iter()
        .zip(new)
        .zip(&old)
        .map(|((p, n), o)| {
            let k = key(&p.0, &n);
            let empty = split(&n, p.1).0.is_empty() || n.starts_with('.') && !o.starts_with('.');
            let bad = if n == *o {
                None
            } else if empty {
                Some(tr!("fica sem nome"))
            } else if n.encode_utf16().count() > 255 {
                Some(tr!("comprido demais"))
            } else if reserved(&n) {
                Some(tr!("o Windows reserva este nome"))
            } else if times[&k] > 1 {
                Some(tr!("repetido"))
            } else if !from.contains(&k) && smooth_base::ops::exists(&p.0.with_file_name(&n)) {
                Some(tr!("já existe"))
            } else {
                None
            };
            (n, bad)
        })
        .collect()
}
/// CON, NUL, COM1 e companhia são aparelhos, com qualquer extensão.
fn reserved(n: &str) -> bool {
    let s = n.split('.').next().unwrap_or("").trim_end().to_uppercase();
    ["CON", "PRN", "AUX", "NUL"].contains(&s.as_str()) || s.len() == 4 && (s.starts_with("COM") || s.starts_with("LPT")) && s.ends_with(|c: char| c.is_ascii_digit() && c != '0')
}

#[cfg(test)]
mod tests {
    use super::*;
    fn go(v: &[&str], how: How) -> Vec<String> {
        let v: Vec<_> = v.iter().map(|n| (PathBuf::from("Z:\\nada").join(n), false)).collect();
        plan(&v, &how).into_iter().map(|(n, e)| e.map_or(n.clone(), |e| format!("{n} !{e}"))).collect()
    }
    fn sw(f: &str, b: &str, exact: bool) -> How {
        How::Swap { find: f.into(), by: b.into(), exact }
    }
    #[test]
    fn contas() {
        assert_eq!(go(&["IMG_1.jpg", "img_2.JPG"], sw("img_", "Praia ", false)), ["Praia 1.jpg", "Praia 2.JPG"]);
        assert_eq!(go(&["IMG_1.jpg", "img_2.JPG"], sw("img_", "Praia ", true)), ["IMG_1.jpg", "Praia 2.JPG"]);
        // A extensão nunca muda, e o acento conta como letra.
        assert_eq!(go(&["ÁGUA jpg.jpg"], sw("água ", "", false)), ["jpg.jpg"]);
        assert_eq!(go(&["a.txt", "b.txt"], How::Fresh { name: "Nota".into(), from: 9 }), ["Nota 09.txt", "Nota 10.txt"]);
        assert_eq!(go(&["a.txt", "b.txt"], How::Fresh { name: "Dia ### fim".into(), from: 1 }), ["Dia 001 fim.txt", "Dia 002 fim.txt"]);
        assert_eq!(go(&["MEU ano-novo d'água.TXT"], How::Case(Case::Words)), ["Meu Ano-Novo D'água.TXT"]);
        assert_eq!(go(&["Ação.PDF"], How::Case(Case::High)), ["AÇÃO.PDF"]);
        assert_eq!(go(&["a.txt"], How::Fresh { name: "  ".into(), from: 1 }), ["a.txt"]);
    }
    #[test]
    fn avisa_o_que_nao_da() {
        assert_eq!(go(&["a1.txt", "a2.txt"], sw("1", "2", true)), ["a2.txt !repetido", "a2.txt"]);
        assert_eq!(go(&["foto.txt"], sw("foto", "", true)), [".txt !fica sem nome"]);
        assert_eq!(go(&["x.txt"], sw("x", "nul", true)), ["nul.txt !o Windows reserva este nome"]);
        // Trocar entre si pode.
        assert_eq!(go(&["2.txt", "1.txt"], How::Fresh { name: "#".into(), from: 1 }), ["1.txt", "2.txt"]);
    }
}
