//! O texto de uma página e onde está cada letra.
use crate::doc::{Dict, File, Lexer, Obj, Page};
use smooth_base::files::plain;
use std::collections::HashMap;
use std::rc::Rc;

/// Esquerda, embaixo, direita, em cima, nas medidas da página.
pub type Area = [f32; 4];
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub chars: Vec<char>,
    /// Um por letra; espaços e linhas que só deduzimos têm largura zero.
    pub areas: Vec<Area>,
}
type M = [f64; 6];
/// Primeiro `a`, depois `b`.
fn mul(a: M, b: M) -> M {
    [a[0] * b[0] + a[1] * b[2], a[0] * b[1] + a[1] * b[3], a[2] * b[0] + a[3] * b[2], a[2] * b[1] + a[3] * b[3], a[4] * b[0] + a[5] * b[2] + b[4], a[4] * b[1] + a[5] * b[3] + b[5]]
}
fn go(m: &M, x: f64, y: f64) -> (f64, f64) {
    (x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5])
}

// Larguras das fontes que todo leitor de PDF tem, da letra 32 à 126, em milésimos.
const HELV: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611,
    722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];
const BOLD: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611,
    722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584,
];
const TIMES: [u16; 95] = [
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 722, 667, 667, 722, 611, 556, 722, 722, 333, 389, 722, 611, 889, 722, 722, 556, 722, 667, 556, 611,
    722, 722, 944, 722, 722, 611, 333, 278, 333, 469, 500, 333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500, 278, 778, 500, 500, 500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541,
];
fn standard(font: &str, c: char) -> f32 {
    if font.contains("Courier") || font.contains("Mono") {
        return 600.0;
    }
    let t = if font.contains("Times") || font.contains("Serif") { &TIMES } else if font.contains("Bold") { &BOLD } else { &HELV };
    let base = plain(&c.to_string()).chars().next().map_or(c, |b| if c.is_uppercase() { b.to_ascii_uppercase() } else { b });
    t.get((base as usize).wrapping_sub(32)).copied().unwrap_or(556) as f32
}
/// Do 128 ao 159 no Windows; daí em diante é igual ao Unicode.
const WIN: [char; 32] = [
    '€', '•', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '•', 'Ž', '•', '•', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '•', 'ž', 'Ÿ',
];
const MAC: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»… ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";
fn win(b: u8) -> char {
    if (128..160).contains(&b) { WIN[b as usize - 128] } else { b as char }
}
/// O nome que as fontes dão a cada letra.
fn glyph(n: &str) -> Option<char> {
    let n = n.split('.').next().unwrap_or(n);
    let mut c = n.chars();
    if let (Some(a), None) = (c.next(), c.next()) {
        return Some(a);
    }
    for p in ["uni", "u"] {
        if let Some(h) = n.strip_prefix(p).filter(|h| h.len() >= 4 && h.is_ascii()) {
            if let Some(c) = u32::from_str_radix(&h[..if p == "uni" { 4 } else { h.len() }], 16).ok().and_then(char::from_u32) {
                return Some(c);
            }
        }
    }
    const NAMES: &[(&str, char)] = &[
        ("space", ' '), ("exclam", '!'), ("quotedbl", '"'), ("numbersign", '#'), ("dollar", '$'), ("percent", '%'), ("ampersand", '&'), ("quotesingle", '\''), ("quoteright", '’'), ("quoteleft", '‘'), ("parenleft", '('), ("parenright", ')'), ("asterisk", '*'), ("plus", '+'), ("comma", ','), ("hyphen", '-'), ("minus", '−'), ("period", '.'), ("slash", '/'),
        ("zero", '0'), ("one", '1'), ("two", '2'), ("three", '3'), ("four", '4'), ("five", '5'), ("six", '6'), ("seven", '7'), ("eight", '8'), ("nine", '9'), ("colon", ':'), ("semicolon", ';'), ("less", '<'), ("equal", '='), ("greater", '>'), ("question", '?'), ("at", '@'), ("bracketleft", '['), ("backslash", '\\'), ("bracketright", ']'), ("asciicircum", '^'), ("underscore", '_'), ("grave", '`'),
        ("braceleft", '{'), ("bar", '|'), ("braceright", '}'), ("asciitilde", '~'), ("exclamdown", '¡'), ("cent", '¢'), ("sterling", '£'), ("yen", '¥'), ("section", '§'), ("copyright", '©'), ("registered", '®'), ("trademark", '™'), ("ordfeminine", 'ª'), ("ordmasculine", 'º'), ("degree", '°'), ("plusminus", '±'), ("mu", 'µ'), ("paragraph", '¶'), ("periodcentered", '·'), ("questiondown", '¿'),
        ("quotedblleft", '“'), ("quotedblright", '”'), ("quotedblbase", '„'), ("quotesinglbase", '‚'), ("guillemotleft", '«'), ("guillemotright", '»'), ("guilsinglleft", '‹'), ("guilsinglright", '›'), ("endash", '–'), ("emdash", '—'), ("bullet", '•'), ("ellipsis", '…'), ("dagger", '†'), ("daggerdbl", '‡'), ("perthousand", '‰'), ("Euro", '€'), ("fi", 'ﬁ'), ("fl", 'ﬂ'), ("ff", 'ﬀ'), ("ffi", 'ﬃ'), ("ffl", 'ﬄ'),
        ("AE", 'Æ'), ("ae", 'æ'), ("OE", 'Œ'), ("oe", 'œ'), ("Oslash", 'Ø'), ("oslash", 'ø'), ("germandbls", 'ß'), ("dotlessi", 'ı'), ("multiply", '×'), ("divide", '÷'), ("onehalf", '½'), ("onequarter", '¼'), ("threequarters", '¾'), ("onesuperior", '¹'), ("twosuperior", '²'), ("threesuperior", '³'), ("nbspace", ' '), ("sfthyphen", '-'),
    ];
    if let Some(x) = NAMES.iter().find(|x| x.0 == n) {
        return Some(x.1);
    }
    // "atilde": a letra e o acento.
    const MARKS: &[(&str, &str)] = &[
        ("acute", "aáeéiíoóuúyýcćnńsśzźAÁEÉIÍOÓUÚYÝCĆNŃSŚZŹ"),
        ("grave", "aàeèiìoòuùAÀEÈIÌOÒUÙ"),
        ("circumflex", "aâeêiîoôuûAÂEÊIÎOÔUÛ"),
        ("tilde", "aãoõnñAÃOÕNÑ"),
        ("dieresis", "aäeëiïoöuüyÿAÄEËIÏOÖUÜYŸ"),
        ("cedilla", "cçsşCÇSŞ"),
        ("ring", "aåuůAÅUŮ"),
        ("caron", "sšzžcčeěrřSŠZŽCČEĚRŘ"),
    ];
    let first = n.chars().next()?;
    let v: Vec<char> = MARKS.iter().find(|m| m.0 == n.get(first.len_utf8()..).unwrap_or(""))?.1.chars().collect();
    v.chunks_exact(2).find(|p| p[0] == first).map(|p| p[1])
}

/// Tabelas que levam os códigos de uma fonte a letras ou a desenhos.
#[derive(Default)]
struct Map {
    /// Quantos bytes tem cada código, conforme o começo dele: tamanho, de, até.
    wide: Vec<(usize, u32, u32)>,
    text: HashMap<u32, String>,
    cids: Vec<(u32, u32, u32)>,
}
fn code(b: &[u8]) -> u32 {
    b.iter().take(4).fold(0, |v, b| v << 8 | *b as u32)
}
fn wide(b: &[u8]) -> String {
    char::decode_utf16(b.chunks(2).map(|c| c.iter().fold(0u16, |v, b| v << 8 | *b as u16))).filter_map(|c| c.ok()).filter(|c| *c != '\0').collect()
}
impl Map {
    fn read(b: &[u8]) -> Map {
        let mut m = Map::default();
        let mut l = Lexer::new(b, 0, false);
        let mut v: Vec<Obj> = vec![];
        let s = |o: &Obj| if let Obj::Str(s) = o { Some(s.clone()) } else { None };
        while let Some(o) = l.next() {
            let Obj::Word(w) = o else {
                v.push(o);
                continue;
            };
            match w.as_str() {
                "endcodespacerange" => {
                    for p in v.chunks_exact(2) {
                        if let (Some(a), Some(b)) = (s(&p[0]), s(&p[1])) {
                            m.wide.push((a.len().clamp(1, 4), code(&a), code(&b)));
                        }
                    }
                }
                "endbfchar" => {
                    for p in v.chunks_exact(2) {
                        if let (Some(a), Some(b)) = (s(&p[0]), s(&p[1])) {
                            m.text.insert(code(&a), wide(&b));
                        }
                    }
                }
                "endbfrange" => {
                    for p in v.chunks_exact(3) {
                        let (Some(a), Some(b)) = (s(&p[0]), s(&p[1])) else { continue };
                        let (a, b) = (code(&a), code(&b).min(code(&a).saturating_add(0xffff)));
                        match &p[2] {
                            Obj::Arr(v) => {
                                for (i, x) in (a..=b).zip(v) {
                                    m.text.insert(i, wide(&s(x).unwrap_or_default()));
                                }
                            }
                            Obj::Str(t) if t.len() >= 2 => {
                                let last = code(&t[t.len() - 2..]);
                                for i in a..=b {
                                    let mut t = t.clone();
                                    let n = t.len();
                                    t[n - 2..].copy_from_slice(&((last + i - a) as u16).to_be_bytes());
                                    m.text.insert(i, wide(&t));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                "endcidrange" => {
                    for p in v.chunks_exact(3) {
                        if let (Some(a), Some(b), Some(c)) = (s(&p[0]), s(&p[1]), p[2].num()) {
                            m.cids.push((code(&a), code(&b), c as u32));
                        }
                    }
                }
                "endcidchar" => {
                    for p in v.chunks_exact(2) {
                        if let (Some(a), Some(c)) = (s(&p[0]), p[1].num()) {
                            m.cids.push((code(&a), code(&a), c as u32));
                        }
                    }
                }
                _ => {}
            }
            v.clear();
        }
        m
    }
}
struct Font {
    /// Fontes compostas: cada letra pode ter mais de um byte.
    many: bool,
    map: Map,
    cmap: Option<Map>,
    letters: Vec<char>,
    widths: HashMap<u32, f32>,
    /// A largura de quem não está na lista; negativa: a das fontes comuns.
    rest: f32,
    name: String,
    up: f32,
    down: f32,
    /// De milésimos para a medida do texto.
    k: f32,
}
impl Font {
    fn new(f: &File, d: &Dict) -> Font {
        let sub = f.of(d, "Subtype").name().to_string();
        let name = f.of(d, "BaseFont").name().to_string();
        let map = match f.of(d, "ToUnicode") {
            Obj::Stream(d, s) => Map::read(&f.unpack(&d, s).unwrap_or_default()),
            _ => Map::default(),
        };
        let mut o = Font { many: sub == "Type0", map, cmap: None, letters: vec![], widths: HashMap::new(), rest: -1.0, name, up: 0.9, down: -0.22, k: 0.001 };
        let under = f.of(d, "DescendantFonts").arr().first().map(|o| f.at(o));
        let inner = under.as_ref().and_then(|o| o.dict()).unwrap_or(d);
        if let Some(x) = f.of(inner, "FontDescriptor").dict() {
            let n = |k: &str| f.of(x, k).num().map(|n| n as f32 / 1000.0);
            o.up = n("Ascent").filter(|v| (0.4..1.3).contains(v)).unwrap_or(o.up);
            o.down = n("Descent").map(|v| -v.abs()).filter(|v| (-0.6..-0.05).contains(v)).unwrap_or(o.down);
            if !o.many {
                o.rest = n("MissingWidth").map_or(o.rest, |n| n * 1000.0);
            }
        }
        if o.many {
            if let Obj::Stream(d, s) = f.of(d, "Encoding") {
                o.cmap = Some(Map::read(&f.unpack(&d, s).unwrap_or_default()));
            }
            o.rest = f.of(inner, "DW").num().unwrap_or(1000.0) as f32;
            let w = f.of(inner, "W");
            let w: Vec<Obj> = w.arr().iter().map(|o| f.at(o)).collect();
            let mut i = 0;
            while i + 1 < w.len() {
                let Some(a) = w[i].num().map(|n| n as u32) else { break };
                if let Obj::Arr(v) = &w[i + 1] {
                    for (j, x) in v.iter().enumerate() {
                        o.widths.insert(a + j as u32, f.at(x).num().unwrap_or(0.0) as f32);
                    }
                    i += 2;
                } else {
                    let (Some(b), Some(x)) = (w[i + 1].num(), w.get(i + 2).and_then(|x| x.num())) else { break };
                    for j in a..=(b as u32).min(a.saturating_add(0xffff)) {
                        o.widths.insert(j, x as f32);
                    }
                    i += 3;
                }
            }
            return o;
        }
        let first = f.of(d, "FirstChar").num().unwrap_or(0.0) as u32;
        for (i, x) in f.of(d, "Widths").arr().iter().enumerate().take(256) {
            o.widths.insert(first + i as u32, f.at(x).num().unwrap_or(0.0) as f32);
        }
        if sub == "Type3" {
            o.k = f.of(d, "FontMatrix").arr().first().and_then(|n| f.at(n).num()).map_or(0.001, |n| n.abs() as f32);
        }
        let enc = f.of(d, "Encoding");
        let base = enc.dict().map_or(enc.name().to_string(), |e| f.of(e, "BaseEncoding").name().to_string());
        let mac: Vec<char> = MAC.chars().collect();
        o.letters = (0..=255u8).map(|b| if base == "MacRomanEncoding" && b > 127 { mac.get(b as usize - 128).copied().unwrap_or(' ') } else { win(b) }).collect();
        if let Some(e) = enc.dict() {
            let mut at = 0usize;
            for x in f.of(e, "Differences").arr() {
                match f.at(x) {
                    Obj::Num(n) => at = n as usize,
                    Obj::Name(n) => {
                        if let (Some(l), Some(c)) = (o.letters.get_mut(at), glyph(&n)) {
                            *l = c;
                        }
                        at += 1;
                    }
                    _ => {}
                }
            }
        }
        o
    }
    /// Cada letra: o texto, a largura e se é o espaço de um byte só.
    fn read(&self, s: &[u8], mut each: impl FnMut(&str, f32, bool)) {
        let mut i = 0;
        while i < s.len() {
            if !self.many {
                let c = s[i] as u32;
                let l = self.letters[s[i] as usize];
                let w = self.widths.get(&c).copied().unwrap_or(if self.rest >= 0.0 { self.rest } else { standard(&self.name, l) });
                match self.map.text.get(&c).filter(|t| !t.is_empty()) {
                    Some(t) => each(t, w, c == 32),
                    None => each(l.encode_utf8(&mut [0; 4]), w, c == 32),
                }
                i += 1;
                continue;
            }
            let ways = self.cmap.as_ref().map(|m| &m.wide).filter(|w| !w.is_empty());
            let n = ways.and_then(|w| w.iter().find(|w| i + w.0 <= s.len() && (w.1..=w.2).contains(&code(&s[i..i + w.0])))).map_or(2, |w| w.0).min(s.len() - i);
            let c = code(&s[i..i + n]);
            let cid = self.cmap.as_ref().and_then(|m| m.cids.iter().find(|r| (r.0..=r.1).contains(&c))).map_or(c, |r| r.2 + c - r.0);
            let w = self.widths.get(&cid).copied().unwrap_or(self.rest);
            each(self.map.text.get(&c).filter(|t| !t.is_empty()).map_or("\u{fffd}", |t| t), w, n == 1 && c == 32);
            i += n;
        }
    }
}

#[derive(Clone)]
struct State {
    ctm: M,
    font: Option<Rc<Font>>,
    size: f64,
    space: f64,
    word: f64,
    wide: f64,
    lead: f64,
    rise: f64,
}
struct Reader<'a> {
    f: &'a File,
    out: Text,
    fonts: HashMap<u32, Rc<Font>>,
    /// Onde a última letra terminou, para onde ia, e o tamanho dela.
    last: Option<((f64, f64), (f64, f64), f64)>,
}
/// Uma página não tem mais letras do que isto; se tem, é um arquivo feito para travar.
const MOST: usize = 400_000;

impl Text {
    pub fn of(f: &File, p: &Page) -> Text {
        let mut r = Reader { f, out: Text::default(), fonts: HashMap::new(), last: None };
        let s = State { ctm: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], font: None, size: 0.0, space: 0.0, word: 0.0, wide: 1.0, lead: 0.0, rise: 0.0 };
        r.run(&f.content(p), &p.res, s, 0);
        r.out
    }
    /// Se dá para ler: uma página escaneada não tem letras, e algumas fontes não dizem quais são.
    pub fn good(&self) -> bool {
        let n = self.chars.iter().filter(|c| !c.is_whitespace()).count();
        n > 0 && self.chars.iter().filter(|c| **c == '\u{fffd}').count() * 2 < n
    }
    /// Os trechos que combinam: de, até (sem incluir). Não olha acentos nem quebras de linha.
    pub fn find(&self, q: &str) -> Vec<(usize, usize)> {
        let squeeze = |s: &str| plain(s).split_whitespace().collect::<Vec<_>>().join(" ");
        let q: Vec<char> = squeeze(q).chars().collect();
        if q.is_empty() {
            return vec![];
        }
        let (mut low, mut from): (Vec<char>, Vec<usize>) = (vec![], vec![]);
        for (i, c) in self.chars.iter().enumerate() {
            if c.is_whitespace() {
                // A palavra cortada no fim da linha volta a ser uma só.
                if *c == '\n' && low.last() == Some(&'-') && low.len() > 1 && low[low.len() - 2].is_alphabetic() && self.chars.get(i + 1).is_some_and(|c| c.is_lowercase()) {
                    low.pop();
                    from.pop();
                } else if low.last().is_some_and(|c| *c != ' ') {
                    low.push(' ');
                    from.push(i);
                }
                continue;
            }
            for l in plain(c.encode_utf8(&mut [0; 4])).chars() {
                low.push(l);
                from.push(i);
            }
        }
        let (mut out, mut i) = (vec![], 0);
        while i + q.len() <= low.len() {
            if low[i..i + q.len()] == q[..] {
                out.push((from[i], from[i + q.len() - 1] + 1));
                i += q.len();
            } else {
                i += 1;
            }
        }
        out
    }
    /// As faixas que cobrem um trecho, uma por linha.
    pub fn bands(&self, from: usize, to: usize) -> Vec<Area> {
        let mut v: Vec<Area> = vec![];
        for a in &self.areas[from.min(self.areas.len())..to.min(self.areas.len())] {
            if a[2] - a[0] <= 0.0 {
                continue;
            }
            match v.last_mut() {
                Some(l) if (l[3].min(a[3]) - l[1].max(a[1])) > 0.5 * (a[3] - a[1]).min(l[3] - l[1]) && a[0] >= l[0] - 1.0 && a[0] - l[2] < (a[3] - a[1]) * 3.0 => {
                    *l = [l[0].min(a[0]), l[1].min(a[1]), l[2].max(a[2]), l[3].max(a[3])];
                }
                _ => v.push(*a),
            }
        }
        v
    }
    pub fn string(&self, from: usize, to: usize) -> String {
        self.chars[from.min(self.chars.len())..to.min(self.chars.len())].iter().filter(|c| **c != '\u{fffd}').collect()
    }
    /// A letra mais perto de um ponto, contando se é antes ou depois dela.
    pub fn near(&self, x: f32, y: f32) -> Option<usize> {
        let far = |a: &Area| {
            let dx = (a[0] - x).max(x - a[2]).max(0.0);
            let dy = (a[1] - y).max(y - a[3]).max(0.0);
            // Estar na mesma linha importa mais do que estar perto para o lado.
            dy * 4.0 + dx
        };
        let i = (0..self.areas.len()).filter(|i| self.areas[*i][2] > self.areas[*i][0]).min_by(|a, b| far(&self.areas[*a]).total_cmp(&far(&self.areas[*b])))?;
        Some(if x > (self.areas[i][0] + self.areas[i][2]) / 2.0 { i + 1 } else { i })
    }
    /// A palavra em volta de uma letra.
    pub fn word(&self, i: usize) -> (usize, usize) {
        let good = |c: &char| c.is_alphanumeric() || *c == '-' || *c == '_';
        // Na metade direita da última letra, o lugar já é o seguinte.
        let i = if self.chars.get(i).is_some_and(good) { i } else { i.saturating_sub(1) };
        let a = (0..i).rev().take_while(|j| good(&self.chars[*j])).last().unwrap_or(i);
        let b = (i..self.chars.len()).take_while(|j| good(&self.chars[*j])).last().map_or(i + 1, |j| j + 1);
        (a, b.min(self.chars.len()))
    }
    pub fn push(&mut self, s: &str, a: Area) {
        // Uma ligadura vale as letras dela, cada uma com a sua parte da largura.
        let s = match s {
            "ﬁ" => "fi",
            "ﬂ" => "fl",
            "ﬀ" => "ff",
            "ﬃ" => "ffi",
            "ﬄ" => "ffl",
            s => s,
        };
        let n = s.chars().count().max(1) as f32;
        for (i, c) in s.chars().enumerate() {
            let w = (a[2] - a[0]) / n;
            self.chars.push(if c == '\u{a0}' || c == '\t' { ' ' } else { c });
            self.areas.push([a[0] + w * i as f32, a[1], a[0] + w * (i + 1) as f32, a[3]]);
        }
    }
    pub fn gap(&mut self, c: char) {
        let at = self.areas.last().map_or([0.0; 4], |a| [a[2], a[1], a[2], a[3]]);
        self.chars.push(c);
        self.areas.push(at);
    }
}
impl Reader<'_> {
    fn font(&mut self, res: &Obj, name: &str) -> Option<Rc<Font>> {
        let all = self.f.of(res.dict()?, "Font");
        let o = all.dict()?.get(name).clone();
        if let Obj::Ref(id) = o {
            if let Some(f) = self.fonts.get(&id) {
                return Some(f.clone());
            }
        }
        let d = self.f.at(&o);
        let f = Rc::new(Font::new(self.f, d.dict()?));
        if let Obj::Ref(id) = o {
            self.fonts.insert(id, f.clone());
        }
        Some(f)
    }
    fn show(&mut self, st: &State, tm: &mut M, s: &[u8]) {
        let Some(font) = st.font.clone() else { return };
        let (last, out) = (&mut self.last, &mut self.out);
        font.read(s, |t, w, space| {
            let w = w as f64 * font.k as f64;
            let m = mul([st.size * st.wide, 0.0, 0.0, st.size, 0.0, st.rise], mul(*tm, st.ctm));
            let step = (w * st.size + st.space + if space { st.word } else { 0.0 }) * st.wide;
            *tm = mul([1.0, 0.0, 0.0, 1.0, step, 0.0], *tm);
            if out.chars.len() >= MOST {
                return;
            }
            let from = go(&m, 0.0, 0.0);
            let (dx, dy) = (m[0], m[1]);
            let long = dx.hypot(dy).max(1e-9);
            let dir = (dx / long, dy / long);
            let tall = m[2].hypot(m[3]);
            if let Some((end, d, size)) = *last {
                let (x, y) = (from.0 - end.0, from.1 - end.1);
                let (along, across) = (x * d.0 + y * d.1, (x * d.1 - y * d.0).abs());
                let size = size.max(tall);
                let ended = out.chars.last().is_none_or(|c| c.is_whitespace());
                if across > size * 0.45 || along < -size * 1.5 {
                    if out.chars.last().is_some_and(|c| *c != '\n') {
                        out.gap('\n');
                    }
                } else if along > size * 0.17 && !ended && !t.starts_with(' ') {
                    out.gap(' ');
                }
            }
            let c = [go(&m, 0.0, font.down as f64), go(&m, w, font.down as f64), go(&m, 0.0, font.up as f64), go(&m, w, font.up as f64)];
            let min = |f: fn(&(f64, f64)) -> f64| c.iter().map(f).fold(f64::MAX, f64::min) as f32;
            let max = |f: fn(&(f64, f64)) -> f64| c.iter().map(f).fold(f64::MIN, f64::max) as f32;
            let a = [min(|p| p.0), min(|p| p.1), max(|p| p.0), max(|p| p.1)];
            if a.iter().all(|v| v.is_finite()) {
                out.push(t, a);
                *last = Some((go(&m, w, 0.0), dir, tall));
            }
        });
    }
    fn run(&mut self, b: &[u8], res: &Obj, mut st: State, deep: usize) {
        let mut l = Lexer::new(b, 0, false);
        let (mut v, mut stack): (Vec<Obj>, Vec<State>) = (vec![], vec![]);
        const ID: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        let (mut tm, mut line) = (ID, ID);
        while let Some(o) = l.next() {
            let Obj::Word(w) = o else {
                if v.len() < 512 {
                    v.push(o);
                }
                continue;
            };
            let n = |i: usize| v.get(i).and_then(|o| o.num()).unwrap_or(0.0);
            let six = || [n(0), n(1), n(2), n(3), n(4), n(5)];
            match w.as_str() {
                "q" if stack.len() < 512 => stack.push(st.clone()),
                "Q" => st = stack.pop().unwrap_or(st),
                "cm" => st.ctm = mul(six(), st.ctm),
                "BT" => (tm, line) = (ID, ID),
                "Tf" => {
                    st.font = self.font(res, v.first().map_or("", |o| o.name()));
                    st.size = n(1);
                }
                "Tc" => st.space = n(0),
                "Tw" => st.word = n(0),
                "Tz" => st.wide = n(0) / 100.0,
                "TL" => st.lead = n(0),
                "Ts" => st.rise = n(0),
                "Td" | "TD" => {
                    if w == "TD" {
                        st.lead = -n(1);
                    }
                    line = mul([1.0, 0.0, 0.0, 1.0, n(0), n(1)], line);
                    tm = line;
                }
                "Tm" => (tm, line) = (six(), six()),
                "T*" | "'" | "\"" => {
                    if w == "\"" {
                        (st.word, st.space) = (n(0), n(1));
                    }
                    line = mul([1.0, 0.0, 0.0, 1.0, 0.0, -st.lead], line);
                    tm = line;
                    if let Some(Obj::Str(s)) = v.last().filter(|_| w != "T*") {
                        self.show(&st, &mut tm, s);
                    }
                }
                "Tj" => {
                    if let Some(Obj::Str(s)) = v.first() {
                        self.show(&st, &mut tm, s);
                    }
                }
                "TJ" => {
                    for x in v.first().map_or(&[][..], |o| o.arr()) {
                        match x {
                            Obj::Str(s) => self.show(&st, &mut tm, s),
                            Obj::Num(k) => tm = mul([1.0, 0.0, 0.0, 1.0, -k / 1000.0 * st.size * st.wide, 0.0], tm),
                            _ => {}
                        }
                    }
                }
                "Do" if deep < 8 && self.out.chars.len() < MOST => {
                    let all = res.dict().map(|r| self.f.of(r, "XObject")).unwrap_or(Obj::Null);
                    let x = all.dict().map(|a| self.f.of(a, v.first().map_or("", |o| o.name()))).unwrap_or(Obj::Null);
                    if let Obj::Stream(d, s) = x {
                        if self.f.of(&d, "Subtype").name() == "Form" {
                            let m: Vec<f64> = self.f.of(&d, "Matrix").arr().iter().filter_map(|o| o.num()).collect();
                            let mut inner = st.clone();
                            if let Ok(m) = <M>::try_from(m) {
                                inner.ctm = mul(m, st.ctm);
                            }
                            let own = self.f.of(&d, "Resources");
                            let r = if own.dict().is_some() { &own } else { res };
                            self.run(&self.f.unpack(&d, s).unwrap_or_default(), r, inner, deep + 1);
                        }
                    }
                }
                // Uma imagem no meio dos comandos: pula os dados.
                "ID" => {
                    let from = l.at + 1;
                    let end = b.get(from..).and_then(|r| r.windows(4).position(|w| w[0].is_ascii_whitespace() && &w[1..3] == b"EI" && w[3].is_ascii_whitespace()));
                    l.at = end.map_or(b.len(), |i| from + i + 3);
                }
                _ => {}
            }
            v.clear();
        }
    }
}
