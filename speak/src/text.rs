//! O texto: separar em frases, reconhecer a língua, abrir arquivos e contar o tempo.
use std::path::Path;

/// Um trecho que a voz lê de uma vez. Os lugares são contados em letras.
#[derive(Clone, Debug, PartialEq)]
pub struct Phrase {
    pub from: usize,
    pub to: usize,
    pub text: String,
    /// Acaba um parágrafo: a pausa é maior.
    pub rest: bool,
}
/// Acima disto uma frase é cortada numa vírgula: a voz demoraria a começar.
const LONG: usize = 480;
/// O que tem ponto e não acaba a frase.
const SHORT: [&str; 58] = [
    "sr", "sra", "srta", "srs", "dr", "dra", "drs", "prof", "profa", "eng", "exmo", "exma", "ilmo", "pe", "d", "sto", "sta", "av", "r", "al", "pág", "págs", "p", "pp", "n", "nº", "núm", "art", "fig", "vol", "cap", "ed", "ex",
    "obs", "tel", "séc", "aprox", "máx", "mín", "vs", "mr", "mrs", "ms", "jr", "st", "no", "vol", "etc", "i.e", "e.g", "p.ex", "a.c", "d.c", "u.s", "ph.d", "cf", "org", "dept",
];

fn ends(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…')
}
fn wide(c: char) -> bool {
    matches!(c, '。' | '！' | '？')
}
fn closes(c: char) -> bool {
    matches!(c, '"' | '\'' | '”' | '’' | '»' | ')' | ']')
}
/// Se o ponto em `i` é de uma abreviação, de uma inicial ou do número de uma lista.
fn shortened(t: &[char], i: usize, start: usize) -> bool {
    let from = t[start..i].iter().rposition(|c| c.is_whitespace() || matches!(c, '(' | '"' | '“' | '«' | '—')).map_or(start, |n| start + n + 1);
    let w: String = t[from..i].iter().collect::<String>().to_lowercase();
    let one = i - from == 1 && t[from].is_uppercase();
    let item = !w.is_empty() && w.len() <= 3 && w.chars().all(|c| c.is_ascii_digit()) && t[start..from].iter().all(|c| c.is_whitespace());
    one || item || w != "etc" && SHORT.contains(&w.as_str())
}
pub fn split(s: &str) -> Vec<Phrase> {
    let t: Vec<char> = s.chars().collect();
    let mut out = vec![];
    let (mut start, mut i) = (0, 0);
    while i < t.len() {
        let c = t[i];
        if c == '\n' {
            let next = t[i + 1..].iter().position(|c| !c.is_whitespace()).map(|n| i + 1 + n);
            let empty = next.is_none_or(|n| t[i + 1..n].contains(&'\n'));
            // Uma linha que continua em minúscula é a mesma frase, só quebrada para caber.
            if empty || next.is_some_and(|n| !t[n].is_lowercase()) {
                put(&t, start, i, true, &mut out);
                start = i + 1;
            }
        } else if wide(c) {
            put(&t, start, i + 1, false, &mut out);
            start = i + 1;
        } else if ends(c) {
            let mut e = i + 1;
            while e < t.len() && (ends(t[e]) || closes(t[e])) {
                e += 1;
            }
            let dots = c == '…' || t[i..e].iter().filter(|c| **c == '.').count() > 1;
            let next = t[e..].iter().find(|c| !c.is_whitespace());
            let apart = t.get(e).is_none_or(|c| c.is_whitespace());
            // "Espere... já vou" é uma frase só, e "3.14" também.
            let goes = next.is_some_and(|c| c.is_lowercase()) && (c == '.' || dots);
            if apart && !goes && (c != '.' || dots || !shortened(&t, i, start)) {
                put(&t, start, e, false, &mut out);
                start = e;
            }
            i = e;
            continue;
        }
        i += 1;
    }
    put(&t, start, t.len(), true, &mut out);
    out
}
fn put(t: &[char], mut a: usize, mut b: usize, rest: bool, out: &mut Vec<Phrase>) {
    while a < b && t[a].is_whitespace() {
        a += 1;
    }
    while b > a && t[b - 1].is_whitespace() {
        b -= 1;
    }
    // Uma linha só de enfeites não tem o que ler, mas marca o fim do parágrafo.
    if !t[a..b].iter().any(|c| c.is_alphanumeric()) {
        if let Some(l) = out.last_mut().filter(|_| rest) {
            l.rest = true;
        }
        return;
    }
    while b - a > LONG {
        let part = &t[a..a + LONG];
        let cut = part.iter().rposition(|c| matches!(c, ',' | ';' | ':')).filter(|n| *n > LONG / 3).or(part.iter().rposition(|c| c.is_whitespace())).map_or(LONG, |n| n + 1);
        out.push(Phrase { from: a, to: a + cut, text: flat(&t[a..a + cut]), rest: false });
        a += cut;
    }
    out.push(Phrase { from: a, to: b, text: flat(&t[a..b]), rest });
}
/// Sem quebras nem sinais invisíveis, e com o mesmo número de letras.
fn flat(t: &[char]) -> String {
    t.iter().map(|c| if c.is_control() { ' ' } else { *c }).collect()
}
/// A frase que contém a letra `at`, ou a seguinte.
pub fn find(v: &[Phrase], at: usize) -> Option<usize> {
    v.iter().position(|p| at < p.to).or(v.len().checked_sub(1))
}

/// A língua, pelas palavras que mais se repetem em cada uma. Sem certeza, `None`.
pub fn tongue(s: &str) -> Option<&'static str> {
    const W: [(&str, &str); 6] = [
        ("pt", "de a o que e do da em um para com não uma os no se na por mais as dos como mas ao ele das à seu sua ou quando muito nos já eu também só pelo pela até isso ela entre depois são você está"),
        ("en", "the of and to in is that it was for on are as with his they at be this from have or by one had not but what all were when we there can an your which their if will how she he you"),
        ("es", "de la que el en y a los se del las un por con no una su para es al lo como más pero sus le ya o fue este ha sí porque esta son entre está cuando muy sin sobre también me hasta hay donde"),
        ("fr", "de la le et les des en un du une que est pour qui dans a par plus pas au sur ne se ce il sont avec ou son je nous vous mais cette été être aux elle tout leur ont"),
        ("de", "der die und in den von zu das mit sich des auf für ist im dem nicht ein eine als auch es an werden aus er hat dass sie nach wird bei einer um am sind noch wie einem über"),
        ("it", "di e il la che in a per un è del non sono da una con le si dei nel alla più al come lo ha ma anche o della gli questo delle se io ci era molto essere"),
    ];
    let words: Vec<String> = s.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).take(3000).map(str::to_lowercase).collect();
    let mut n: Vec<(usize, &str)> = W.iter().map(|(l, all)| { let set: std::collections::HashSet<&str> = all.split(' ').collect(); (words.iter().filter(|w| set.contains(w.as_str())).count(), *l) }).collect();
    n.sort_by_key(|x| std::cmp::Reverse(x.0));
    (n[0].0 > n[1].0 && n[0].0 * 12 >= words.len()).then_some(n[0].1)
}

/// O texto de um arquivo, seja qual for o jeito em que foi gravado.
pub fn decode(b: &[u8]) -> String {
    let wide = |f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    let s = match b {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => match std::str::from_utf8(b) {
            Ok(s) => s.trim_start_matches('\u{feff}').into(),
            Err(_) => ansi(b),
        },
    };
    s.replace("\r\n", "\n").replace('\r', "\n").replace('\0', "")
}
fn ansi(b: &[u8]) -> String {
    use windows::Win32::Globalization::{MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
    let mut u = vec![0u16; b.len()];
    let n = unsafe { MultiByteToWideChar(1252, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut u)) };
    String::from_utf16_lossy(&u[..n.max(0) as usize])
}
/// Em Markdown, os sinais são para os olhos: a voz não os lê.
pub fn unmark(s: &str) -> String {
    let mut code = false;
    let line = |l: &str| {
        if l.trim_start().starts_with("```") {
            code = !code;
            return None;
        }
        if code {
            return Some(l.to_string());
        }
        let l = l.trim_start().trim_start_matches('#').trim_start_matches(['>', ' ']);
        let l = ["- ", "* ", "+ "].iter().find_map(|m| l.strip_prefix(m)).unwrap_or(l);
        let (mut o, mut rest) = (String::new(), l);
        // De um link fica o texto, e de uma imagem a descrição.
        while let Some((a, b)) = rest.split_once('[') {
            match b.split_once("](").and_then(|(t, r)| Some((t, r.split_once(')')?.1))) {
                Some((t, r)) => {
                    o += a.strip_suffix('!').unwrap_or(a);
                    o += t;
                    rest = r;
                }
                None => {
                    o += a;
                    o.push('[');
                    rest = b;
                }
            }
        }
        o += rest;
        Some(o.replace("**", "").replace("__", "").replace(['*', '`'], ""))
    };
    s.lines().filter_map(line).collect::<Vec<_>>().join("\n")
}
pub fn load(p: &Path) -> std::io::Result<String> {
    let s = decode(&std::fs::read(p)?);
    let mark = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"));
    Ok(if mark { unmark(&s) } else { s })
}
/// "1:05" ou "1:02:07".
pub fn clock(s: f64) -> String {
    let s = s.max(0.0).round() as u64;
    if s < 3600 { format!("{}:{:02}", s / 60, s % 60) } else { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cut(s: &str) -> Vec<String> {
        let v = split(s);
        let t: Vec<char> = s.chars().collect();
        for p in &v {
            assert_eq!(p.text.chars().count(), p.to - p.from);
            assert_eq!(p.text, flat(&t[p.from..p.to]));
        }
        v.into_iter().map(|p| p.text).collect()
    }
    #[test]
    fn separa_em_frases() {
        assert_eq!(cut("Oi! Tudo bem? Sim."), ["Oi!", "Tudo bem?", "Sim."]);
        assert_eq!(cut("O Sr. Silva mora na Av. Central, n. 10. Ele saiu."), ["O Sr. Silva mora na Av. Central, n. 10.", "Ele saiu."]);
        assert_eq!(cut("J. R. Souza pagou R$ 1.234,56 e 3.14. Fim."), ["J. R. Souza pagou R$ 1.234,56 e 3.14.", "Fim."]);
        assert_eq!(cut("Espere... já vou. Será… Talvez."), ["Espere... já vou.", "Será…", "Talvez."]);
        assert_eq!(cut("“Venha cá.” Ela foi. (Ou não!) Foi?!"), ["“Venha cá.”", "Ela foi.", "(Ou não!)", "Foi?!"]);
        assert_eq!(cut("Pão, leite etc. Depois saiu."), ["Pão, leite etc.", "Depois saiu."]);
        assert_eq!(cut("1. Abra\n2. Feche a porta. Pronto"), ["1. Abra", "2. Feche a porta.", "Pronto"]);
        assert_eq!(cut("Veja www.exemplo.com/a.html agora."), ["Veja www.exemplo.com/a.html agora."]);
        assert_eq!(cut("你好。再见！"), ["你好。", "再见！"]);
    }
    #[test]
    fn linhas_e_paragrafos() {
        assert_eq!(cut("Título\n\numa linha que\ncontinua aqui. Fim\nOutra"), ["Título", "uma linha que continua aqui.", "Fim", "Outra"]);
        let v = split("Um. Dois.\n\nTrês.");
        assert_eq!(v.iter().map(|p| p.rest).collect::<Vec<_>>(), [false, true, true]);
        assert!(cut("").is_empty() && cut(" \n * * * \n--").is_empty());
        assert_eq!(find(&v, 0), Some(0));
        assert_eq!((find(&v, 4), find(&v, 999), find(&[], 0)), (Some(1), Some(2), None));
    }
    #[test]
    fn frase_comprida_e_cortada() {
        let s = "palavra e mais palavra, ".repeat(60);
        let v = split(&s);
        assert!(v.len() > 2 && v.iter().all(|p| p.to - p.from <= LONG));
        assert!(v[0].text.ends_with(','));
        assert_eq!(v.iter().map(|p| p.text.trim().len() + 1).sum::<usize>(), s.trim_end().len() + 1);
        assert!(split(&"x".repeat(2000)).len() >= 4);
    }
    #[test]
    fn reconhece_a_lingua() {
        assert_eq!(tongue("Quando a chuva parou, ele saiu para ver o rio que passava perto da casa."), Some("pt"));
        assert_eq!(tongue("When the rain stopped, he went out to see the river that was near the house."), Some("en"));
        assert_eq!(tongue("Cuando la lluvia paró, él salió para ver el río que pasaba cerca de los árboles."), Some("es"));
        assert_eq!((tongue(""), tongue("xyz 123 qwerty")), (None, None));
    }
    #[test]
    fn abre_de_varios_jeitos() {
        assert_eq!(decode("\u{feff}ação\r\nfim".as_bytes()), "ação\nfim");
        assert_eq!(decode(&[0xff, 0xfe, 0xe1, 0, b'b', 0]), "áb");
        assert_eq!(decode(&[0xfe, 0xff, 0, 0xe1]), "á");
        assert_eq!(decode(&[b'a', 0xe7, 0xe3, b'o', 0x93]), "ação“");
        assert_eq!(unmark("## Um *título*\n- item com [link](https://x.y) e **força**\n![foto](a.png)\n```\nlet a = b * c;\n```\n> `fim` [solto"), "Um título\nitem com link e força\nfoto\nlet a = b * c;\nfim [solto");
        assert_eq!((clock(5.4), clock(65.0), clock(3727.0)), ("0:05".into(), "1:05".into(), "1:02:07".into()));
    }
}
