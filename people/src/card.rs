//! O formato que todas as agendas trocam (vCard 2.1, 3.0 e 4.0): lê os três e escreve o 3.0. O que
//! este programa não conhece fica guardado como veio e volta para o arquivo.
use crate::time::{civil, day, Born};
use smooth_base::files::plain;
use std::rc::Rc;
use std::sync::Arc;
use windows::Win32::Globalization::{MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};

/// Um telefone, e-mail, site ou endereço, com o que o arquivo dizia dele.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// Liga esta linha a outras do mesmo contato, como "item1".
    pub group: String,
    /// Um par para cada TYPE; os nomes em maiúsculas.
    pub params: Vec<(String, String)>,
    /// O rótulo escrito à mão por outro programa.
    pub own: String,
    /// Um só, a não ser nos endereços.
    pub parts: Vec<String>,
}
pub const LABELS: [&str; 5] = ["CELL", "HOME", "WORK", "FAX", "OTHER"];
/// As partes de um endereço.
pub const STREET: usize = 2;
pub const CITY: usize = 3;
pub const STATE: usize = 4;
pub const ZIP: usize = 5;
pub const COUNTRY: usize = 6;

impl Entry {
    pub fn new(label: &str, text: &str) -> Entry {
        let mut e = Entry { parts: vec![text.into()], ..Default::default() };
        e.set_label(label);
        e
    }
    pub fn place(label: &str) -> Entry {
        Entry { parts: vec![String::new(); 7], ..Entry::new(label, "") }
    }
    pub fn text(&self) -> &str {
        self.parts.first().map_or("", |s| s)
    }
    pub fn blank(&self) -> bool {
        self.parts.iter().all(|p| p.trim().is_empty())
    }
    /// Um de `LABELS`, o que foi escrito à mão, ou nada.
    pub fn label(&self) -> &str {
        if !self.own.is_empty() {
            return &self.own;
        }
        let has = |n: &[&str]| self.params.iter().any(|(k, v)| k == "TYPE" && n.iter().any(|n| v.eq_ignore_ascii_case(n)));
        if has(&["FAX", "HOMEFAX", "WORKFAX"]) {
            "FAX"
        } else if has(&["CELL", "MOBILE", "IPHONE"]) {
            "CELL"
        } else if has(&["WORK"]) {
            "WORK"
        } else if has(&["HOME"]) {
            "HOME"
        } else if has(&["OTHER"]) {
            "OTHER"
        } else {
            ""
        }
    }
    pub fn set_label(&mut self, l: &str) {
        self.own.clear();
        self.params.retain(|(k, v)| k != "TYPE" || !["CELL", "MOBILE", "IPHONE", "HOME", "WORK", "FAX", "HOMEFAX", "WORKFAX", "OTHER"].iter().any(|n| v.eq_ignore_ascii_case(n)));
        if LABELS.contains(&l) {
            self.params.push(("TYPE".into(), l.into()));
        } else {
            self.own = l.into();
        }
    }
    /// Um endereço numa linha só.
    pub fn line(&self) -> String {
        let p = |i: usize| self.parts.get(i).map_or("", |s| s.trim());
        let city = [p(CITY), p(STATE)].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" - ");
        let street = [p(STREET), p(1), p(0)].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", ");
        [&street, &city, p(ZIP), p(COUNTRY)].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", ").replace('\n', ", ")
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub id: String,
    /// O nome inteiro, como aparece.
    pub full: String,
    /// Sobrenome, nome, nome do meio, tratamento e o que vem depois.
    pub name: [String; 5],
    pub org: String,
    /// O que vem depois da empresa: departamento, equipe.
    pub unit: Vec<String>,
    pub role: String,
    pub phones: Vec<Entry>,
    pub mails: Vec<Entry>,
    pub places: Vec<Entry>,
    pub sites: Vec<Entry>,
    pub born: Option<Born>,
    pub note: String,
    pub groups: Vec<String>,
    pub photo: Option<Arc<Vec<u8>>>,
    pub star: bool,
    /// O dia em que foi para a lixeira.
    pub gone: Option<i64>,
    /// Contatos parecidos que a pessoa já disse serem outros.
    pub apart: Vec<String>,
    /// Linhas que não são nossas, já sem dobras.
    pub rest: Vec<String>,
}
impl Card {
    /// O nome inteiro a partir das partes; sem nome, a empresa ou o primeiro contato que houver.
    pub fn compose(&self) -> String {
        let n = &self.name;
        let s = [3, 1, 2, 0, 4].iter().map(|i| n[*i].trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        let or = |s: String, o: &str| if s.is_empty() { o.trim().to_string() } else { s };
        or(or(or(s, &self.org), self.mails.first().map_or("", |e| e.text())), self.phones.first().map_or("", |e| e.text()))
    }
    pub fn blank(&self) -> bool {
        self.full.trim().is_empty() && self.name.iter().all(|s| s.trim().is_empty()) && self.org.trim().is_empty() && self.role.is_empty() && self.note.is_empty() && self.born.is_none() && self.photo.is_none() && [&self.phones, &self.mails, &self.places, &self.sites].iter().all(|v| v.iter().all(Entry::blank))
    }
    /// Para a busca: o texto sem acentos, e só os números dos telefones.
    pub fn hay(&self) -> (String, String) {
        let mut s = format!("{}\n{}\n{}\n{}\n{}", self.full, self.name.join(" "), self.org, self.role, self.groups.join("\n"));
        for e in &self.mails {
            s = s + "\n" + e.text();
        }
        if let Some(n) = self.rest.iter().find_map(|l| l.strip_prefix("NICKNAME:")) {
            s = s + "\n" + &unescape(n);
        }
        (plain(&s), self.phones.iter().map(|e| digits(e.text())).collect::<Vec<_>>().join("\n"))
    }
}
pub fn digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}
pub fn fresh_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static N: AtomicU32 = AtomicU32::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    format!("{t:016x}-{:x}-{:x}@smooth", std::process::id(), N.fetch_add(1, Relaxed))
}

// ---- texto -----------------------------------------------------------------------------------

/// O que o Windows-1252 põe entre 0x80 e 0x9F.
const HIGH: [u16; 32] = [0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178];
fn western(b: &[u8]) -> String {
    b.iter().map(|c| if (0x80..0xA0).contains(c) { char::from_u32(HIGH[*c as usize - 0x80] as u32).unwrap_or('?') } else { *c as char }).collect()
}
/// UTF-8, ou o que os programas antigos usavam no lugar dele.
fn loose(b: &[u8]) -> String {
    std::str::from_utf8(b).map_or_else(|_| western(b), String::from)
}
fn charset(b: &[u8], name: &str) -> String {
    let n = name.to_ascii_uppercase().replace('_', "-");
    let page = match n.as_str() {
        "" | "UTF-8" | "US-ASCII" => return loose(b),
        "ISO-8859-1" | "LATIN1" | "WINDOWS-1252" | "CP1252" => return western(b),
        "SHIFT-JIS" | "SJIS" => 932,
        "GB2312" | "GBK" => 936,
        "EUC-KR" | "KS-C-5601-1987" => 949,
        "BIG5" => 950,
        "KOI8-R" => 20866,
        n => match (n.strip_prefix("ISO-8859-").and_then(|x| x.parse::<u32>().ok()), n.strip_prefix("WINDOWS-").and_then(|x| x.parse::<u32>().ok())) {
            (Some(x @ 2..=15), _) => 28590 + x,
            (_, Some(x @ 1250..=1258)) => x,
            _ => return loose(b),
        },
    };
    unsafe {
        let size = MultiByteToWideChar(page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, None);
        let mut w = vec![0u16; size.max(0) as usize];
        let n = MultiByteToWideChar(page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut w));
        if n <= 0 { loose(b) } else { String::from_utf16_lossy(&w[..n as usize]) }
    }
}
/// Um arquivo inteiro em UTF-8, venha em UTF-16 ou não. O que não for nenhum dos dois fica como está.
pub fn bytes(b: &[u8]) -> Vec<u8> {
    let wide = |b: &[u8], big: bool| {
        let u: Vec<u16> = b.chunks_exact(2).map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&u).into_bytes()
    };
    match b {
        [0xEF, 0xBB, 0xBF, r @ ..] => r.to_vec(),
        [0xFF, 0xFE, r @ ..] => wide(r, false),
        [0xFE, 0xFF, r @ ..] => wide(r, true),
        _ => b.to_vec(),
    }
}
/// Um arquivo inteiro como texto.
pub fn decode(b: &[u8]) -> String {
    loose(&bytes(b))
}
fn unescape(s: &str) -> String {
    let (mut o, mut c) = (String::with_capacity(s.len()), s.chars().peekable());
    while let Some(x) = c.next() {
        match (x, c.peek()) {
            ('\\', Some('n' | 'N')) => {
                c.next();
                o.push('\n');
            }
            ('\\', Some(y @ ('\\' | ';' | ',' | ':'))) => {
                o.push(*y);
                c.next();
            }
            // Uma barra que não protege nada é uma barra.
            _ => o.push(x),
        }
    }
    o
}
fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' | ';' | ',' => o.extend(['\\', c]),
            '\n' => o.push_str("\\n"),
            c if c.is_control() && c != '\t' => {}
            c => o.push(c),
        }
    }
    o
}
/// Parte onde há `sep`, a não ser atrás de uma barra.
fn cuts(s: &str, sep: char) -> Vec<String> {
    let (mut v, mut from, mut slash) = (vec![], 0, false);
    for (i, c) in s.char_indices() {
        if c == sep && !slash {
            v.push(unescape(&s[from..i]));
            from = i + 1;
        }
        slash = c == '\\' && !slash;
    }
    v.push(unescape(&s[from..]));
    v
}
fn quoted(b: &[u8]) -> Vec<u8> {
    let hex = |c: u8| (c as char).to_digit(16).map(|n| n as u8);
    let (mut o, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        match (b[i], b.get(i + 1).copied().and_then(hex), b.get(i + 2).copied().and_then(hex)) {
            (b'=', Some(h), Some(l)) => {
                o.push(h << 4 | l);
                i += 3;
            }
            (c, ..) => {
                o.push(c);
                i += 1;
            }
        }
    }
    o
}
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub fn pack(b: &[u8]) -> String {
    let mut o = String::with_capacity(b.len() * 4 / 3 + 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            o.push(if i <= c.len() { B64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    o
}
pub fn unpack(s: &str) -> Option<Vec<u8>> {
    let (mut o, mut n, mut k) = (Vec::with_capacity(s.len() * 3 / 4), 0u32, 0);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace()) {
        let v = match c {
            b'=' => break,
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        n = n << 6 | v as u32;
        k += 1;
        if k == 4 {
            o.extend([(n >> 16) as u8, (n >> 8) as u8, n as u8]);
            (n, k) = (0, 0);
        }
    }
    match k {
        2 => o.push((n >> 4) as u8),
        3 => o.extend([(n >> 10) as u8, (n >> 2) as u8]),
        _ => {}
    }
    Some(o)
}

// ---- ler -------------------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Line {
    group: String,
    name: String,
    params: Vec<(String, String)>,
    /// Ainda com as barras.
    value: String,
    base64: bool,
}
impl Line {
    fn param(&self, n: &str) -> &str {
        self.params.iter().find(|p| p.0 == n).map_or("", |p| p.1.as_str())
    }
    fn entry(self, parts: Vec<String>) -> Entry {
        Entry { group: self.group, params: self.params, own: String::new(), parts }
    }
    /// De volta a uma linha, para guardar o que não é nosso.
    fn raw(&self) -> String {
        let mut p = self.params.clone();
        if self.base64 {
            p.push(("ENCODING".into(), "b".into()));
        }
        format!("{}:{}", head(&self.group, &self.name, &p), self.value.replace('\n', "\\n"))
    }
}
fn head(group: &str, name: &str, params: &[(String, String)]) -> String {
    let mut o = if group.is_empty() { name.to_string() } else { format!("{group}.{name}") };
    let clean = |v: &str| {
        let v: String = v.chars().filter(|c| *c != '"' && !c.is_control()).collect();
        if v.contains([':', ';', ',']) { format!("\"{v}\"") } else { v }
    };
    let types: Vec<String> = params.iter().filter(|p| p.0 == "TYPE").map(|p| clean(&p.1)).collect();
    if !types.is_empty() {
        o = o + ";TYPE=" + &types.join(",");
    }
    for (k, v) in params.iter().filter(|p| p.0 != "TYPE") {
        o = o + ";" + k + "=" + &clean(v);
    }
    o
}
/// Onde o nome acaba: o primeiro dois-pontos fora de aspas.
fn colon(l: &[u8]) -> Option<usize> {
    let mut open = false;
    let i = l.iter().position(|c| {
        open ^= *c == b'"';
        *c == b':' && !open
    });
    i.or_else(|| l.iter().position(|c| *c == b':'))
}
fn is(l: &[u8], s: &str) -> bool {
    l.trim_ascii().eq_ignore_ascii_case(s.as_bytes())
}
/// 0 é texto comum; 1, quoted-printable; 2, base64.
fn coding(l: &[u8]) -> u8 {
    let Some(i) = colon(l) else { return 0 };
    let h = String::from_utf8_lossy(&l[..i]).to_ascii_uppercase();
    let mut p = h.split(';').skip(1).map(|p| p.strip_prefix("ENCODING=").unwrap_or(p));
    p.find_map(|p| match p {
        "QUOTED-PRINTABLE" => Some(1),
        "BASE64" | "B" => Some(2),
        _ => None,
    })
    .unwrap_or(0)
}
/// Junta as linhas dobradas, que cada versão dobra de um jeito.
fn unfold(b: &[u8]) -> Vec<Vec<u8>> {
    let by = if b.contains(&b'\n') { b'\n' } else { b'\r' };
    let (mut v, mut old, mut kind): (Vec<Vec<u8>>, _, _) = (vec![], false, 0);
    for l in b.split(|c| *c == by) {
        let l = l.strip_suffix(b"\r").unwrap_or(l);
        if let Some(last) = v.last_mut() {
            // Um fim de contato nunca é continuação: o arquivo é que está quebrado.
            if kind == 1 && last.ends_with(b"=") && !is(l, "END:VCARD") {
                last.pop();
                last.extend(l);
                continue;
            }
            if let [b' ' | b'\t', r @ ..] = l {
                // Na versão 2.1 o espaço faz parte do texto.
                last.extend(if kind == 2 { l.trim_ascii() } else if old { l } else { r });
                continue;
            }
            if kind == 2 && !l.is_empty() && l.iter().all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(c)) {
                last.extend(l);
                continue;
            }
        }
        if is(l, "BEGIN:VCARD") {
            old = false;
        } else if is(l, "VERSION:2.1") {
            old = true;
        }
        kind = coding(l);
        v.push(l.to_vec());
    }
    v
}
fn line(l: &[u8]) -> Option<Line> {
    let i = colon(l)?;
    let h = loose(&l[..i]);
    let (mut segs, mut from, mut open) = (vec![], 0, false);
    for (i, c) in h.char_indices() {
        open ^= c == '"';
        if c == ';' && !open {
            segs.push(&h[from..i]);
            from = i + 1;
        }
    }
    segs.push(&h[from..]);
    let (group, name) = segs[0].trim().rsplit_once('.').unwrap_or(("", segs[0].trim()));
    let word = |s: &str| s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
    if name.is_empty() || !word(name) || !group.split('.').all(word) {
        return None;
    }
    let mut o = Line { group: group.into(), name: name.to_ascii_uppercase(), ..Default::default() };
    let (mut set, mut qp) = (String::new(), false);
    for s in &segs[1..] {
        // Na versão 2.1 o valor vem sozinho: TEL;CELL;VOICE.
        let (k, v) = match s.split_once('=') {
            Some((k, v)) => (k.trim().to_ascii_uppercase(), v),
            None if ["QUOTED-PRINTABLE", "BASE64", "8BIT", "7BIT"].iter().any(|e| s.trim().eq_ignore_ascii_case(e)) => ("ENCODING".into(), *s),
            None => ("TYPE".into(), *s),
        };
        let v = v.trim().trim_matches('"');
        match k.as_str() {
            _ if v.is_empty() || k.is_empty() || !word(&k) => {}
            "ENCODING" => {
                qp |= v.eq_ignore_ascii_case("QUOTED-PRINTABLE");
                o.base64 |= v.eq_ignore_ascii_case("BASE64") || v.eq_ignore_ascii_case("B");
            }
            "CHARSET" => set = v.into(),
            "TYPE" => o.params.extend(v.split(',').map(str::trim).filter(|v| !v.is_empty()).map(|v| ("TYPE".to_string(), v.to_string()))),
            _ => o.params.push((k, v.into())),
        }
    }
    let v = &l[i + 1..];
    o.value = if qp { charset(&quoted(v), &set) } else { charset(v, &set) };
    o.value.retain(|c| c == '\n' || c == '\t' || !c.is_control());
    o.params.iter_mut().for_each(|p| p.1.retain(|c| c != '"' && !c.is_control()));
    o.params.retain(|p| !p.1.trim().is_empty());
    o.params.sort_by_key(|p| p.0 != "TYPE");
    Some(o)
}
/// Uma data de nascimento, nos jeitos em que ela aparece.
fn born(l: &Line) -> Option<Born> {
    let v = l.value.trim();
    let v = v.split(['T', ' ']).next()?;
    let (year, rest) = match v.strip_prefix("--") {
        Some(r) => (None, r),
        None => (Some(v.get(..4)?.parse::<i32>().ok()?), v.get(4..)?),
    };
    let d = digits(rest);
    if d.len() != 4 || !rest.chars().all(|c| c.is_ascii_digit() || c == '-') {
        return None;
    }
    let year = year.filter(|y| l.param("X-APPLE-OMIT-YEAR").parse() != Ok(*y));
    Born::new(year, d[..2].parse().ok()?, d[2..].parse().ok()?)
}
fn photo(l: &Line) -> Option<Vec<u8>> {
    let b = match l.value.trim().strip_prefix("data:") {
        Some(d) => unpack(d.split_once(";base64,")?.1)?,
        None if l.base64 => unpack(&l.value)?,
        None => return None,
    };
    (!b.is_empty()).then_some(b)
}
/// O rótulo que os programas da Apple escrevem à parte.
fn label(s: &str) -> String {
    let s = s.trim();
    let Some(s) = s.strip_prefix("_$!<").and_then(|s| s.strip_suffix(">!$_")) else { return unescape(s) };
    match s {
        "Mobile" => "CELL",
        "Home" => "HOME",
        "Work" => "WORK",
        "HomeFAX" | "WorkFAX" => "FAX",
        "Other" => "OTHER",
        s => s,
    }
    .into()
}
/// O contato, e, se for um grupo, quem está nele.
fn build(lines: Vec<Line>) -> (Card, Option<Vec<String>>) {
    let mut c = Card::default();
    let labels: Vec<(String, String)> = lines.iter().filter(|l| l.name == "X-ABLABEL" && !l.group.is_empty()).map(|l| (l.group.clone(), label(&l.value))).collect();
    let owned = |n: &str| matches!(n, "TEL" | "EMAIL" | "URL" | "ADR");
    let used: Vec<String> = lines.iter().filter(|l| owned(&l.name)).map(|l| l.group.clone()).collect();
    let (mut kind, mut who, mut named) = (false, vec![], false);
    for l in lines {
        let v = l.value.trim();
        let one = || unescape(v).trim().to_string();
        match l.name.as_str() {
            "VERSION" | "PRODID" => {}
            "UID" if c.id.is_empty() => c.id = v.into(),
            "FN" if c.full.is_empty() => c.full = one().replace('\n', " "),
            "N" if !named => {
                for (i, s) in cuts(v, ';').into_iter().take(5).enumerate() {
                    named |= !s.trim().is_empty();
                    c.name[i] = s.trim().replace('\n', " ");
                }
            }
            "ORG" if c.org.is_empty() && c.unit.is_empty() => {
                let mut p = cuts(v, ';').into_iter().map(|s| s.trim().to_string());
                c.org = p.next().unwrap_or_default();
                c.unit = p.collect();
                while c.unit.last().is_some_and(|s| s.is_empty()) {
                    c.unit.pop();
                }
            }
            "TITLE" if c.role.is_empty() => c.role = one(),
            "NOTE" => {
                let s = one();
                if !c.note.is_empty() && !s.is_empty() {
                    c.note.push('\n');
                }
                c.note += &s;
            }
            "TEL" | "EMAIL" | "URL" => {
                let mut s = one();
                let mut l = l;
                for p in ["tel:", "mailto:"] {
                    if s.get(..p.len()).is_some_and(|x| x.eq_ignore_ascii_case(p)) {
                        s.drain(..p.len());
                    }
                }
                l.params.retain(|p| p.0 != "VALUE");
                if !s.is_empty() {
                    let to = match l.name.as_str() {
                        "TEL" => &mut c.phones,
                        "EMAIL" => &mut c.mails,
                        _ => &mut c.sites,
                    };
                    to.push(l.entry(vec![s]));
                }
            }
            "ADR" => {
                let mut p: Vec<String> = cuts(v, ';').into_iter().map(|s| s.trim().to_string()).collect();
                p.resize(7, String::new());
                let e = l.entry(p);
                if !e.blank() {
                    c.places.push(e);
                }
            }
            "BDAY" if c.born.is_none() && born(&l).is_some() => c.born = born(&l),
            "PHOTO" if c.photo.is_none() && photo(&l).is_some() => c.photo = photo(&l).map(Arc::new),
            "CATEGORIES" => {
                for g in cuts(v, ',') {
                    let g = g.trim().trim_start_matches("* ");
                    match g.to_lowercase().as_str() {
                        "" | "mycontacts" => {}
                        "starred" => c.star = true,
                        _ if !c.groups.iter().any(|x| x == g) => c.groups.push(g.into()),
                        _ => {}
                    }
                }
            }
            "X-SMOOTH-STAR" => c.star = v == "1",
            "X-SMOOTH-GONE" => c.gone = v.get(..8).and_then(|_| Some(day(v[..4].parse().ok()?, v.get(4..6)?.parse().ok()?, v.get(6..8)?.parse().ok()?))),
            "X-SMOOTH-APART" => c.apart.push(one()),
            "X-ABLABEL" if used.contains(&l.group) && !l.group.is_empty() => {}
            "BEGIN" | "END" => {}
            n => {
                let group = v.eq_ignore_ascii_case("group");
                kind |= group && matches!(n, "KIND" | "X-ADDRESSBOOKSERVER-KIND");
                if matches!(n, "MEMBER" | "X-ADDRESSBOOKSERVER-MEMBER") {
                    who.push(v.trim_start_matches("urn:uuid:").to_string());
                }
                if !v.is_empty() {
                    c.rest.push(l.raw());
                }
            }
        }
    }
    for e in c.phones.iter_mut().chain(&mut c.mails).chain(&mut c.places).chain(&mut c.sites) {
        if let Some((_, l)) = labels.iter().find(|l| !e.group.is_empty() && l.0 == e.group) {
            if LABELS.contains(&l.as_str()) { e.set_label(l) } else { e.own = l.clone() }
        }
    }
    // Só o nome inteiro: a primeira palavra é o nome, e o resto o sobrenome. O que é só empresa, ou só e-mail, não se parte.
    if !named && !c.full.is_empty() && c.full != c.compose() {
        let (a, b) = c.full.split_once(' ').unwrap_or((&c.full, ""));
        c.name = [b.trim().into(), a.into(), String::new(), String::new(), String::new()];
    }
    if c.full.is_empty() {
        c.full = c.compose();
    }
    (c, kind.then_some(who))
}
/// Os contatos de um arquivo, e se tudo nele fez sentido.
pub fn read(b: &[u8]) -> (Vec<Card>, bool) {
    let b = bytes(b);
    let (mut all, mut crowds, mut good) = (vec![], vec![], true);
    let mut now: Option<Vec<Line>> = None;
    // Um contato dentro do outro (AGENT): vira um texto só, como na versão 3.0.
    let (mut nest, mut deep) = (String::new(), 0);
    let mut close = |v: Vec<Line>| {
        let (c, g) = build(v);
        match g {
            Some(who) => crowds.push((c, who)),
            None if c.blank() && c.rest.is_empty() => {}
            None => all.push(c),
        }
    };
    for l in unfold(&b) {
        if l.trim_ascii().is_empty() {
            continue;
        }
        let (begin, end) = (is(&l, "BEGIN:VCARD"), is(&l, "END:VCARD"));
        if deep > 0 {
            nest = nest + &loose(&l) + "\n";
            deep = deep + begin as i32 - end as i32;
            if let (0, Some(a)) = (deep, now.as_mut().and_then(|v| v.last_mut())) {
                a.value = escape(std::mem::take(&mut nest).trim_end());
            }
            continue;
        }
        match (&mut now, begin, end) {
            (Some(v), true, _) if v.last().is_some_and(|l| l.name == "AGENT" && l.value.trim().is_empty()) => (nest, deep) = ("BEGIN:VCARD\n".into(), 1),
            (_, true, _) => {
                // O de antes ficou sem fim.
                if let Some(v) = now.replace(vec![]) {
                    good = false;
                    close(v);
                }
            }
            (Some(_), _, true) => close(now.take().unwrap_or_default()),
            (Some(v), ..) => match (line(&l), v.last_mut()) {
                (Some(l), _) => v.push(l),
                // Um texto com quebras que alguém não escreveu direito.
                (None, Some(p)) if p.name == "NOTE" => p.value = escape(&format!("{}\n{}", unescape(&p.value), loose(&l).trim())),
                _ => good = false,
            },
            _ => good = false,
        }
    }
    if let Some(v) = now {
        good = false;
        close(v);
    }
    for (c, who) in crowds {
        let mut found = false;
        for m in all.iter_mut().filter(|m| !m.id.is_empty() && who.iter().any(|w| *w == m.id.trim_start_matches("urn:uuid:"))) {
            found = true;
            if !m.groups.contains(&c.full) {
                m.groups.push(c.full.clone());
            }
        }
        if !found {
            all.push(c);
        }
    }
    (all, good)
}

// ---- escrever --------------------------------------------------------------------------------

/// Numa linha de `rest`, o nome dela, sem o grupo.
pub fn rest_name(l: &str) -> &str {
    let h = &l[..l.find([':', ';']).unwrap_or(l.len())];
    h.rsplit_once('.').map_or(h, |x| x.1)
}
/// `own`: o arquivo deste programa, com a lixeira; para os outros vai só o que serve a eles.
pub fn write(all: &[Rc<Card>], own: bool) -> String {
    let mut o = String::new();
    let mut put = |s: &str| {
        // Linhas de até 75 bytes, sem partir uma letra ao meio.
        let mut n = 0;
        for c in s.chars() {
            if n + c.len_utf8() > 74 {
                o.push_str("\r\n ");
                n = 1;
            }
            o.push(c);
            n += c.len_utf8();
        }
        o.push_str("\r\n");
    };
    for c in all.iter().filter(|c| own || c.gone.is_none()) {
        put("BEGIN:VCARD");
        put("VERSION:3.0");
        if !c.id.is_empty() {
            put(&format!("UID:{}", c.id));
        }
        put(&format!("N:{}", c.name.iter().map(|s| escape(s)).collect::<Vec<_>>().join(";")));
        put(&format!("FN:{}", escape(&c.full)));
        if !c.org.is_empty() || !c.unit.is_empty() {
            put(&format!("ORG:{}", std::iter::once(&c.org).chain(&c.unit).map(|s| escape(s)).collect::<Vec<_>>().join(";")));
        }
        if !c.role.is_empty() {
            put(&format!("TITLE:{}", escape(&c.role)));
        }
        let sets = [("TEL", &c.phones), ("EMAIL", &c.mails), ("ADR", &c.places), ("URL", &c.sites)];
        let mut taken: Vec<String> = sets.iter().flat_map(|s| s.1).map(|e| e.group.clone()).collect();
        taken.extend(c.rest.iter().filter_map(|l| l[..l.find([':', ';']).unwrap_or(0)].rsplit_once('.').map(|x| x.0.to_string())));
        for (name, v) in sets {
            for e in v {
                let mut g = e.group.clone();
                if g.is_empty() && !e.own.is_empty() {
                    g = (1..).map(|n| format!("item{n}")).find(|g| !taken.contains(g)).unwrap_or_default();
                    taken.push(g.clone());
                }
                put(&format!("{}:{}", head(&g, name, &e.params), e.parts.iter().map(|s| escape(s)).collect::<Vec<_>>().join(";")));
                if !e.own.is_empty() {
                    put(&format!("{g}.X-ABLabel:{}", escape(&e.own)));
                }
            }
        }
        if let Some(b) = c.born {
            put(&match b.year {
                Some(y) => format!("BDAY:{y:04}-{:02}-{:02}", b.month, b.day),
                None => format!("BDAY:--{:02}-{:02}", b.month, b.day),
            });
        }
        if !c.note.is_empty() {
            put(&format!("NOTE:{}", escape(&c.note)));
        }
        if !c.groups.is_empty() {
            put(&format!("CATEGORIES:{}", c.groups.iter().map(|s| escape(s)).collect::<Vec<_>>().join(",")));
        }
        if let Some(b) = &c.photo {
            put(&format!("PHOTO;ENCODING=b;TYPE={}:{}", if b.starts_with(&[0x89, b'P']) { "PNG" } else { "JPEG" }, pack(b)));
        }
        for l in &c.rest {
            put(l);
        }
        if c.star {
            put("X-SMOOTH-STAR:1");
        }
        if own {
            for a in &c.apart {
                put(&format!("X-SMOOTH-APART:{}", escape(a)));
            }
            if let Some(d) = c.gone {
                let (y, m, d) = civil(d);
                put(&format!("X-SMOOTH-GONE:{y:04}{m:02}{d:02}"));
            }
        }
        put("END:VCARD");
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn back(v: &[Card]) -> Vec<Card> {
        let (r, good) = read(write(&v.iter().cloned().map(Rc::new).collect::<Vec<_>>(), true).as_bytes());
        assert!(good);
        r
    }
    fn texts(v: &[Entry]) -> Vec<(&str, &str)> {
        v.iter().map(|e| (e.label(), e.text())).collect()
    }
    #[test]
    fn versao_2_1() {
        let t = b"BEGIN:VCARD\r\nVERSION:2.1\r\nN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:Concei=C3=A7=C3=A3o;Jos=C3=A9;;;\r\nFN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:Jos=C3=A9 =\r\nConcei=C3=A7=C3=\r\n=A3o\r\nTEL;CELL;PREF:+55 11 95555-0101\r\nTEL;WORK;FAX:11 5555-0102\r\nEMAIL;INTERNET;HOME:jose@example.com\r\nADR;HOME;ENCODING=QUOTED-PRINTABLE:;;Rua A=2C 10=0D=0AFundos;Campinas;SP;13000-000;Brasil\r\nNOTE;ENCODING=QUOTED-PRINTABLE:um=0D=0Adois; tres\r\nPHOTO;ENCODING=BASE64;JPEG:/9j/4AAQ\r\n SkZJRg==\r\n\r\nX-GTALK;ENCODING=QUOTED-PRINTABLE:a=0Ab\r\nEND:VCARD\r\n";
        let (v, good) = read(t);
        assert!(good && v.len() == 1);
        let c = &v[0];
        assert_eq!((c.full.as_str(), c.name[0].as_str(), c.name[1].as_str()), ("José Conceição", "Conceição", "José"));
        assert_eq!(texts(&c.phones), [("CELL", "+55 11 95555-0101"), ("FAX", "11 5555-0102")]);
        assert_eq!(texts(&c.mails), [("HOME", "jose@example.com")]);
        assert_eq!(c.places[0].parts[STREET], "Rua A, 10\nFundos");
        assert_eq!(c.places[0].line(), "Rua A, 10, Fundos, Campinas - SP, 13000-000, Brasil");
        assert_eq!(c.note, "um\ndois; tres");
        assert_eq!(c.photo.as_ref().unwrap()[..], [0xff, 0xd8, 0xff, 0xe0, 0, 16, b'J', b'F', b'I', b'F']);
        assert_eq!(c.rest, ["X-GTALK:a\\nb"]);
        assert_eq!(back(&v), v);
        // Sem dizer que era UTF-8, e na codificação antiga do Windows.
        assert_eq!(read(b"BEGIN:VCARD\nVERSION:2.1\nFN:Jo\xe3o \x96 casa\nEND:VCARD").0[0].full, "João – casa");
        assert_eq!(read(b"BEGIN:VCARD\nVERSION:2.1\nFN;CHARSET=SHIFT_JIS:\x83\x65\nEND:VCARD").0[0].full, "テ");
        assert_eq!(read(b"BEGIN:VCARD\nVERSION:2.1\nFN;CHARSET=ISO-8859-2;ENCODING=QUOTED-PRINTABLE:=B1\nEND:VCARD").0[0].full, "ą");
        // Um contato dentro do outro não vira dois.
        let (v, good) = read(b"BEGIN:VCARD\nVERSION:2.1\nFN:Ana\nAGENT:\nBEGIN:VCARD\nVERSION:2.1\nFN:Bia\nEND:VCARD\nTEL:1\nEND:VCARD\n");
        assert!(good && v.len() == 1 && v[0].phones.len() == 1);
        assert_eq!(v[0].rest, ["AGENT:BEGIN:VCARD\\nVERSION:2.1\\nFN:Bia\\nEND:VCARD"]);
        assert_eq!(back(&v), v);
    }
    #[test]
    fn versao_3_e_4() {
        let t = "BEGIN:VCARD\r\nVERSION:3.0\r\nPRODID:-//Outro//\r\nN:Souza;Ana;Maria;Dra.;\r\nFN:Dra. Ana Maria Souza\r\nORG:Padaria Sol\\; Lua;Vendas;\r\nTITLE:Gerente\\, geral\r\nitem1.TEL;type=pref:5555-0103\r\nitem1.X-ABLabel:Praia\r\nitem2.URL;type=WORK:https\\://example.com/a\\,b\r\nitem2.X-ABLabel:_$!<HomePage>!$_\r\nitem3.X-ABRELATEDNAMES:Bia\r\nitem3.X-ABLabel:_$!<Sister>!$_\r\nBDAY;X-APPLE-OMIT-YEAR=1604:1604-04-12\r\nCATEGORIES:Família,Clube\\, do livro\r\nCATEGORIES:starred,myContacts\r\nNOTE:Linha 1\\nLinha 2 com dobra no me\r\n io C:\\dados\r\nIMPP;X-SERVICE-TYPE=Jabber:xmpp:ana@example.com\r\nPHOTO;VALUE=uri:https://example.com/a.jpg\r\nEND:VCARD\r\nBEGIN:VCARD\r\nVERSION:4.0\r\nUID:urn:uuid:1-2\r\nFN:Bruno Lima\r\nTEL;VALUE=uri;PREF=1;TYPE=\"voice,home\":tel:+1-555-555-0104\r\nBDAY:19900229\r\nBDAY:--0412\r\nPHOTO:data:image/png;base64,iVBORw==\r\nEND:VCARD\r\nBEGIN:VCARD\r\nVERSION:4.0\r\nKIND:group\r\nFN:Trabalho\r\nMEMBER:urn:uuid:1-2\r\nEND:VCARD\r\n";
        let (v, good) = read(t.as_bytes());
        assert!(good);
        assert_eq!(v.len(), 2);
        let a = &v[0];
        assert_eq!(a.name, ["Souza", "Ana", "Maria", "Dra.", ""].map(String::from));
        assert_eq!((a.org.as_str(), &a.unit[..], a.role.as_str()), ("Padaria Sol; Lua", &["Vendas".to_string()][..], "Gerente, geral"));
        assert_eq!(texts(&a.phones), [("Praia", "5555-0103")]);
        assert_eq!(texts(&a.sites), [("HomePage", "https://example.com/a,b")]);
        assert_eq!((a.born, a.star), (Born::new(None, 4, 12), true));
        assert_eq!(a.groups, ["Família", "Clube, do livro"]);
        assert_eq!(a.note, "Linha 1\nLinha 2 com dobra no meio C:\\dados");
        assert_eq!(a.rest, ["item3.X-ABRELATEDNAMES:Bia", "item3.X-ABLABEL:_$!<Sister>!$_", "IMPP;X-SERVICE-TYPE=Jabber:xmpp:ana@example.com", "PHOTO;VALUE=uri:https://example.com/a.jpg"]);
        let b = &v[1];
        assert_eq!((b.name[0].as_str(), b.name[1].as_str()), ("Lima", "Bruno"));
        assert_eq!(texts(&b.phones), [("HOME", "+1-555-555-0104")]);
        assert_eq!((b.born, b.groups.clone()), (Born::new(None, 4, 12), vec!["Trabalho".to_string()]));
        // A data que não existe não se perde, mas também não passa por aniversário.
        assert_eq!(b.rest, ["BDAY:19900229"]);
        assert_eq!(b.photo.as_ref().unwrap()[..], [0x89, b'P', b'N', b'G']);
        assert_eq!(back(&v), v);
        // Um rótulo nosso não toma o grupo de outra linha.
        let mut c = a.clone();
        c.mails.push(Entry::new("Cartório", "a@example.com"));
        let w = write(&[Rc::new(c.clone())], true);
        assert!(w.contains("item4.EMAIL:a@example.com") && w.split("\r\n").all(|l| l.len() <= 75));
        assert_eq!(back(&[c])[0].mails[0].label(), "Cartório");
    }
    #[test]
    fn nada_derruba() {
        let t = "BEGIN:VCARD\r\nVERSION:2.1\r\nN;ENCODING=QUOTED-PRINTABLE:S=C3=A3o;=\r\nJo\r\nPHOTO;BASE64:AAAA\r\n BBBB\r\n\r\nADR;TYPE=\"a:b;c\":;;R;C\r\nBDAY:1985-04-12T00:00:00Z\r\nNOTE:é\\\r\nX-SMOOTH-GONE:20261201\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:Zé\r\nEND:VCARD\r\n";
        for i in 0..t.len() {
            let _ = read(&t.as_bytes()[..i]);
            let _ = read(&t.as_bytes()[i..]);
            let mut b = t.as_bytes().to_vec();
            b[i] = b[i].wrapping_mul(31).wrapping_add(i as u8);
            // O que se entendeu, estragado ou não, se escreve e se lê outra vez igual.
            let v = read(&b).0;
            assert_eq!(back(&v), v, "{i}");
        }
        for (b, n) in [(&b""[..], 0), (b"\n\n", 0), (b"nada disso", 0), (b"BEGIN:VCARD\nFN:A\nBEGIN:VCARD\nFN:B\nEND:VCARD", 2), (b"END:VCARD", 0), (b"BEGIN:VCARD\nFN:A", 1), (b"BEGIN:VCARD\nNOTE;ENCODING=QUOTED-PRINTABLE:a=\nEND:VCARD\n", 1)] {
            let (v, good) = read(b);
            assert_eq!((v.len(), good), (n, b.trim_ascii().is_empty() || b.ends_with(b"D\n")), "{b:?}");
        }
        // Com BOM, em UTF-16, e só com CR.
        let s = "BEGIN:VCARD\rVERSION:3.0\rFN:Zoé\rEND:VCARD\r";
        let w: Vec<u8> = [0xFEFFu16].into_iter().chain(s.encode_utf16()).flat_map(|u| u.to_le_bytes()).collect();
        for b in [w, [&[0xEF, 0xBB, 0xBF], s.as_bytes()].concat()] {
            assert_eq!(read(&b).0[0].full, "Zoé");
        }
    }
    #[test]
    fn o_que_se_escreve_volta() {
        let c = Card {
            id: "a".into(),
            full: "Zé; da, Silva \\ fim".into(),
            name: ["da, Silva".into(), "Zé;".into(), "".into(), "".into(), "Jr.".into()],
            org: "A".into(),
            unit: vec!["".into(), "B".into()],
            phones: vec![Entry::new("CELL", "11 95555-0101"), Entry::new("FAX", "2")],
            places: vec![Entry { parts: ["", "ap 1", "Rua\nB", "C", "", "0", "BR"].map(String::from).to_vec(), ..Entry::place("WORK") }],
            born: Born::new(Some(985), 4, 1),
            note: "a\r\nEND:VCARD\nBEGIN:VCARD".replace('\r', ""),
            groups: vec!["x,y".into(), "z".into()],
            photo: Some(Arc::new((0..=255).cycle().take(1000).collect())),
            gone: Some(20000),
            apart: vec!["b;1".into()],
            star: true,
            ..Default::default()
        };
        assert_eq!(back(&[c.clone()]), [c.clone()]);
        // Para os outros programas não vai o que está na lixeira.
        assert!(write(&[Rc::new(c)], false).is_empty());
        for n in 0..20 {
            let b: Vec<u8> = (0..n).map(|i| (i * 37) as u8).collect();
            assert_eq!(unpack(&pack(&b)).unwrap(), b);
        }
        assert!(unpack("a*b").is_none());
    }
    #[test]
    fn rotulos_e_busca() {
        let mut e = Entry::new("CELL", "1");
        e.params.push(("TYPE".into(), "pref".into()));
        e.set_label("WORK");
        assert_eq!((e.label(), e.params.len()), ("WORK", 2));
        e.set_label("Sítio");
        assert_eq!((e.label(), e.params.len()), ("Sítio", 1));
        let c = Card { full: "José Conceição".into(), org: "Padaria Sol".into(), phones: vec![Entry::new("", "(11) 95555-0101")], mails: vec![Entry::new("", "Ze@Example.com")], ..Default::default() };
        let (s, n) = c.hay();
        assert!(s.contains("jose conceicao") && s.contains("padaria") && s.contains("ze@example.com") && n == "11955550101");
        assert_eq!(rest_name("item1.X-ABC;TYPE=a.b:c"), "X-ABC");
    }
}
