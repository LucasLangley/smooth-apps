//! Lê e grava .rtf: o do WordPad, o do Word e o que os programas põem na área de transferência.
use crate::docx::{heading, target};
use crate::form::{ansi, lost, picture, west, Why};
use crate::model::*;
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;
use windows::Win32::Globalization::{MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};

/// Mais grupos abertos, ou mais parágrafos, que isto não é um documento.
const DEEP: usize = 20_000;
const MANY: usize = 1_500_000;
const SYMBOL: u32 = 42;

/// Para onde vai o que se lê neste grupo.
#[derive(Clone, Copy, PartialEq, Debug)]
enum To {
    Text,
    Skip,
    Fonts,
    Colors,
    Styles,
    Info,
    Pict,
    Inst,
    Marker,
    Pn,
    PnAfter,
    Lists,
    ListOne,
    LevelText,
    Overs,
    Place,
    Props,
    Name,
    Value,
}
#[derive(Clone, Copy, PartialEq)]
struct Chars {
    font: i32,
    size: u16,
    bold: bool,
    italic: bool,
    under: bool,
    strike: bool,
    color: usize,
    mark: usize,
    /// Um a mais que o lugar em `links`.
    link: usize,
}
#[derive(Clone, Copy)]
struct Pn {
    mark: Mark,
    close: bool,
    start: u32,
    odd: bool,
}
const PN: Pn = Pn { mark: Mark::Num, close: false, start: 1, odd: false };
#[derive(Clone, Copy)]
struct St {
    c: Chars,
    f: Fmt,
    to: To,
    /// Quantos sinais pular depois de um `\u`.
    uc: usize,
    sl: i32,
    times: bool,
    pn: Option<Pn>,
    ls: Option<i32>,
    level: Option<u8>,
    gone: bool,
    /// Onde o grupo começa no arquivo.
    from: usize,
    /// O grupo é um texto à parte: cabeçalho, nota, comentário.
    aside: bool,
}
#[derive(Default)]
struct Shot {
    hex: Vec<u8>,
    half: Option<u8>,
    w: i32,
    h: i32,
    sx: i32,
    sy: i32,
    alt: String,
    kind: u8,
}
type Row = (Para, Option<u32>);
struct Rd<'a> {
    b: &'a [u8],
    i: usize,
    st: St,
    stack: Vec<St>,
    bytes: Vec<u8>,
    wide: Vec<u16>,
    skip: usize,
    fonts: HashMap<i32, (Arc<str>, u32)>,
    font: (i32, u32, String),
    colors: Vec<Option<u32>>,
    rgb: Option<u32>,
    heads: HashMap<i32, u8>,
    style: (i32, String),
    links: Vec<Arc<str>>,
    inst: String,
    marker: Option<String>,
    pn: Pn,
    lists: HashMap<i32, Vec<Pn>>,
    list: (i32, Vec<Pn>),
    overs: HashMap<i32, i32>,
    shot: Shot,
    word: String,
    value: String,
    cur: Option<Para>,
    out: Vec<Row>,
    owe: bool,
    held: Vec<(Option<Para>, Vec<Row>, bool, usize)>,
    /// Notas (0), comentários (1), cabeçalhos (2) e rodapés (3).
    sides: [Vec<Row>; 4],
    notes: usize,
    said: usize,
    cp: u32,
    deff: i32,
    lost: u32,
    paper: Paper,
    about: Vec<(String, Vec<u8>)>,
    faces: HashMap<(i32, u16, u8, usize, usize, usize), Arc<Face>>,
}

pub fn read(b: &[u8]) -> Result<(Text, u32), Why> {
    let c = Chars { font: 0, size: 24, bold: false, italic: false, under: false, strike: false, color: 0, mark: 0, link: 0 };
    let st = St { c, f: Fmt::default(), to: To::Text, uc: 1, sl: 0, times: false, pn: None, ls: None, level: None, gone: false, from: 0, aside: false };
    let mut r = Rd {
        b,
        i: 0,
        st,
        stack: vec![],
        bytes: vec![],
        wide: vec![],
        skip: 0,
        fonts: HashMap::new(),
        font: (0, 0, String::new()),
        colors: vec![],
        rgb: None,
        heads: HashMap::new(),
        style: (0, String::new()),
        links: vec![],
        inst: String::new(),
        marker: None,
        pn: PN,
        lists: HashMap::new(),
        list: (0, vec![]),
        overs: HashMap::new(),
        shot: Shot::default(),
        word: String::new(),
        value: String::new(),
        cur: None,
        out: vec![],
        owe: false,
        held: vec![],
        sides: Default::default(),
        notes: 0,
        said: 0,
        cp: 1252,
        deff: 0,
        lost: 0,
        paper: Paper { w: 12240, h: 15840, l: 1800, t: 1440, r: 1800, b: 1440 },
        about: vec![],
        faces: HashMap::new(),
    };
    r.go()?;
    r.finish()
}
fn page(charset: i32, cp: u32) -> u32 {
    match charset {
        0 => 1252,
        2 => SYMBOL,
        77 => 10000,
        128 => 932,
        129 => 949,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        255 => 437,
        _ => cp,
    }
}
fn from_page(b: &[u8], cp: u32) -> String {
    if cp == SYMBOL {
        return b.iter().map(|c| if *c >= 0x20 { char::from_u32(0xF000 + *c as u32).unwrap_or('?') } else { *c as char }).collect();
    }
    if cp == 1252 || b.is_ascii() {
        return b.iter().map(|c| west(*c)).collect();
    }
    let mut o = vec![0u16; b.len() * 2 + 2];
    let n = unsafe { MultiByteToWideChar(cp, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut o)) };
    if n > 0 { String::from_utf16_lossy(&o[..n as usize]) } else { b.iter().map(|c| west(*c)).collect() }
}

impl Rd<'_> {
    fn go(&mut self) -> Result<(), Why> {
        while let Some(c) = self.b.get(self.i).copied() {
            let at = self.i;
            self.i += 1;
            match c {
                b'{' => {
                    self.flush();
                    self.skip = 0;
                    if self.stack.len() >= DEEP {
                        return Err(Why::Broken);
                    }
                    self.stack.push(self.st);
                    (self.st.from, self.st.aside) = (at, false);
                    // Um nome de lista ou de cor não passa para dentro.
                    if self.st.to == To::ListOne {
                        self.st.to = To::Lists;
                    }
                }
                b'}' => {
                    self.flush();
                    self.skip = 0;
                    // O último parágrafo pode não ter fim, e o jeito dele é o deste grupo.
                    if self.stack.len() == 1 && self.st.to == To::Text && self.cur.is_some() {
                        self.end();
                    }
                    let Some(up) = self.stack.pop() else { return Ok(()) };
                    self.leave(up, at);
                    if self.stack.is_empty() {
                        return Ok(());
                    }
                }
                b'\\' => self.control()?,
                b'\r' | b'\n' => {}
                c => self.byte(c),
            }
            if self.out.len() > MANY {
                return Err(Why::Big);
            }
        }
        // Acabou no meio: mostra o que há, e avisa antes de gravar por cima.
        self.flush();
        while let Some(up) = self.stack.pop() {
            self.leave(up, self.b.len().saturating_sub(1));
        }
        self.lost |= lost::OTHER;
        Ok(())
    }
    fn byte(&mut self, c: u8) {
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        if self.st.to == To::Pict {
            if let Some(d) = (c as char).to_digit(16) {
                match self.shot.half.take() {
                    Some(h) => self.shot.hex.push(h << 4 | d as u8),
                    None => self.shot.half = Some(d as u8),
                }
            }
            return;
        }
        if !self.wide.is_empty() {
            self.flush();
        }
        if self.st.to != To::Skip {
            self.bytes.push(c);
        }
    }
    fn flush(&mut self) {
        if !self.wide.is_empty() {
            let s = String::from_utf16_lossy(&std::mem::take(&mut self.wide));
            self.say(&s);
        }
        if !self.bytes.is_empty() {
            let cp = match self.st.to {
                To::Text => self.fonts.get(&self.st.c.font).map_or(self.cp, |f| f.1),
                To::Fonts if self.font.1 != SYMBOL && self.font.1 != 0 => self.font.1,
                _ => self.cp,
            };
            let b = std::mem::take(&mut self.bytes);
            let s = from_page(&b, cp);
            self.say(&s);
        }
    }
    /// Um pedaço de texto já lido, para onde ele for agora.
    fn say(&mut self, s: &str) {
        match self.st.to {
            To::Text => {
                if self.st.gone {
                    return;
                }
                let f = self.face();
                let fmt = self.st.f;
                let p = self.cur.get_or_insert_with(|| Para::new(f.clone(), fmt));
                p.push(s, &f);
            }
            To::Fonts => {
                for c in s.chars() {
                    if c == ';' {
                        let n = std::mem::take(&mut self.font.2);
                        let n = n.trim();
                        if !n.is_empty() {
                            let cp = if self.font.1 == 0 { self.cp } else { self.font.1 };
                            self.fonts.insert(self.font.0, (n.into(), cp));
                        }
                    } else {
                        self.font.2.push(c);
                    }
                }
            }
            To::Colors => {
                for _ in s.chars().filter(|c| *c == ';') {
                    self.colors.push(self.rgb.take());
                }
            }
            To::Styles => self.style.1.push_str(s),
            To::Inst if self.inst.len() < 10_000 => self.inst.push_str(s),
            To::Marker => self.marker.get_or_insert_default().push_str(s),
            To::PnAfter => self.pn.close |= s.contains(')'),
            To::LevelText => {
                if let Some(l) = self.list.1.last_mut() {
                    l.close |= s.contains(')');
                }
            }
            To::Place | To::Name => self.word.push_str(s),
            To::Value if self.value.len() < 10_000 => self.value.push_str(s),
            _ => {}
        }
    }
    fn face(&mut self) -> Arc<Face> {
        let c = self.st.c;
        let bits = c.bold as u8 | (c.italic as u8) << 1 | (c.under as u8) << 2 | (c.strike as u8) << 3;
        let key = (c.font, c.size, bits, c.color, c.mark, c.link);
        if let Some(f) = self.faces.get(&key) {
            return f.clone();
        }
        let color = |i: usize| self.colors.get(i).copied().flatten();
        let f = Arc::new(Face {
            font: self.fonts.get(&c.font).or_else(|| self.fonts.get(&self.deff)).map_or("Times New Roman".into(), |f| f.0.clone()),
            size: c.size,
            bold: c.bold,
            italic: c.italic,
            under: c.under,
            strike: c.strike,
            color: if c.color > 0 { color(c.color) } else { None },
            mark: if c.mark > 0 { color(c.mark) } else { None },
            link: c.link.checked_sub(1).and_then(|i| self.links.get(i).cloned()),
            pic: None,
        });
        self.faces.insert(key, f.clone());
        f
    }
    fn end(&mut self) {
        self.flush();
        let face = self.face();
        let s = self.st;
        let mut p = self.cur.take().unwrap_or_else(|| Para::new(face.clone(), s.f));
        (p.fmt, p.face) = (s.f, face);
        if p.face.link.is_some() {
            p.face = Arc::new(Face { link: None, ..(*p.face).clone() });
        }
        p.fmt.fresh |= std::mem::take(&mut self.owe);
        p.fmt.line = match s.sl {
            0 => Line::Times(240),
            n if s.times => Line::Times(n.clamp(1, 31680) as u16),
            n if n < 0 => Line::Exact((-n).clamp(1, 31680) as u16),
            n => Line::Least(n.clamp(1, 31680) as u16),
        };
        let marker = self.marker.take();
        let mut n = None;
        let own = s.ls.and_then(|l| self.lists.get(self.overs.get(&l)?)?.get(s.level.unwrap_or(0) as usize).copied()).or(s.pn);
        if let Some(l) = own {
            let level = s.level.unwrap_or((p.fmt.pad.max(1) - 1).div_euclid(STEP).clamp(0, 8) as u8);
            p.fmt.list = Some(List { mark: l.mark, level, close: l.close, start: None });
            // O número escrito ao lado é o que a pessoa via; sem ele, vale a conta simples.
            n = marker.as_deref().and_then(|m| numeral(m, l.mark));
            let usual = marker.as_deref().is_none_or(|m| matches!(m.trim(), "" | "\u{B7}" | "\u{F0B7}" | "•" | "o" | "§" | "\u{F0A7}" | "◦" | "▪"));
            if l.odd || l.mark == Mark::Dot && !usual {
                self.lost |= lost::LIST;
            }
        } else if let Some(m) = marker {
            // Um marcador de lista que não se sabe de onde vem: fica como texto.
            let f = p.face.clone();
            let mut q = Para::new(f.clone(), p.fmt);
            q.push(&m, &f);
            q.add(&p);
            p = q;
        }
        self.out.push((p, n));
    }
    fn begin_side(&mut self, kind: usize) {
        self.flush();
        if self.held.len() > 50 {
            self.st.to = To::Skip;
            return;
        }
        self.held.push((self.cur.take(), std::mem::take(&mut self.out), std::mem::take(&mut self.owe), kind));
        (self.st.to, self.st.aside) = (To::Text, true);
        (self.st.f, self.st.pn, self.st.ls) = (Fmt::default(), None, None);
    }
    /// Fecha um grupo: guarda o que ele juntou e volta ao de fora.
    fn leave(&mut self, up: St, at: usize) {
        let st = self.st;
        if st.aside {
            if self.cur.is_some() {
                self.end();
            }
            if let Some((cur, out, owe, kind)) = self.held.pop() {
                let mut own = std::mem::replace(&mut self.out, out);
                (self.cur, self.owe) = (cur, owe);
                if own.iter().any(|p| !p.0.text.trim().is_empty()) {
                    self.lost |= [lost::FOOT, lost::COMMENT, lost::HEADER, lost::HEADER][kind];
                    if kind < 2 {
                        let n = if kind == 0 { self.notes } else { self.said };
                        let p = &mut own[0].0;
                        let mut q = Para::new(p.face.clone(), p.fmt);
                        let f = p.pen(0);
                        q.push(&if kind == 0 { format!("[{n}] ") } else { format!("[C{n}] ") }, &f);
                        q.add(p);
                        *p = q;
                    }
                    self.sides[kind].append(&mut own);
                }
            }
        }
        self.st = up;
        if st.to == up.to {
            return;
        }
        match st.to {
            To::Info => {
                let raw = &self.b[st.from..=at.min(self.b.len() - 1)];
                if raw.ends_with(b"}") && !raw.windows(4).any(|w| w == b"\\bin") {
                    self.about.push(("info".into(), raw.to_vec()));
                }
            }
            To::Pict => self.picture(),
            To::Pn => self.st.pn = Some(self.pn),
            To::ListOne => {
                let l = std::mem::take(&mut self.list);
                self.lists.insert(l.0, l.1);
            }
            To::Place => {
                let n = std::mem::take(&mut self.word);
                let n = n.trim();
                if n != "_GoBack" && !n.starts_with("_Toc") && !n.starts_with("_Hlk") {
                    self.lost |= lost::PLACE;
                }
            }
            To::Value => {
                let (n, v) = (std::mem::take(&mut self.word), std::mem::take(&mut self.value));
                if n.trim() == "wzDescription" {
                    self.shot.alt = v.trim().into();
                }
            }
            _ => {}
        }
    }
    fn picture(&mut self) {
        let s = std::mem::take(&mut self.shot);
        let size = |v: i32, k: i32| (v.max(0) as i64 * if k > 0 { k as i64 } else { 100 } / 100).clamp(0, 31680) as u32;
        let data = match s.kind {
            1 => Some(s.hex),
            2 => dib(&s.hex),
            3 => film(&s.hex).and_then(dib),
            _ => None,
        };
        match data.and_then(|b| picture(b, size(s.w, s.sx), size(s.h, s.sy), s.alt)) {
            Some(p) if self.st.to == To::Text => {
                let f = self.face();
                let fmt = self.st.f;
                self.cur.get_or_insert_with(|| Para::new(f.clone(), fmt)).push_pic(Arc::new(p), &f);
            }
            Some(_) => {}
            None => self.lost |= lost::IMAGE,
        }
    }

    fn control(&mut self) -> Result<(), Why> {
        let Some(c) = self.b.get(self.i).copied() else { return Ok(()) };
        if !c.is_ascii_alphabetic() {
            self.i += 1;
            match c {
                b'\'' => {
                    let h = self.b.get(self.i..self.i + 2).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                    if let Some(v) = h {
                        self.i += 2;
                        // Em `\'0a` há um sinal, não um fim de linha do arquivo.
                        self.byte(v);
                    }
                }
                b'*' => {
                    // Um destino que se pode ignorar: a palavra vem a seguir.
                    let rest = &self.b[self.i..];
                    let n = rest.iter().take_while(|c| c.is_ascii_whitespace()).count();
                    let w: Vec<u8> = rest.iter().skip(n + 1).take_while(|c| c.is_ascii_alphabetic()).copied().collect();
                    let w = String::from_utf8(w).unwrap_or_default();
                    const KNOWN: &[&str] = &["shppict", "fldinst", "pn", "listtable", "listoverridetable", "bkmkstart", "annotation", "atnid", "shpinst", "sp", "picprop", "ud", "footnote", "cs", "ts", "upr", "listtext", "pntext", "nonshppict", "stylesheet", "info"];
                    const QUIET: &[&str] = &["generator", "themedata", "colorschememapping", "latentstyles", "datastore", "rsidtbl", "defchp", "defpap", "wgrffmtfilter", "mmathPr", "falt", "panose", "listpicture", "bkmkend", "atnauthor", "atndate", "atnref", "atrfstart", "atrfend", "atnparent", "blipuid", "objclass", "objdata", "fldtitle", "expandedcolortbl", "xmlnstbl", "pgptbl", "revtbl", "oldcprops", "oldpprops", "pgdsctbl"];
                    if !KNOWN.contains(&w.as_str()) {
                        self.flush();
                        self.lost |= if QUIET.contains(&w.as_str()) || w.starts_with("pnseclvl") || self.st.to == To::Skip { 0 } else { lost::OTHER };
                        self.st.to = To::Skip;
                    }
                }
                b'~' => self.sign('\u{A0}'),
                b'_' => self.sign('\u{2011}'),
                b'-' => self.sign('\u{AD}'),
                b'\r' | b'\n' => self.word("par", None)?,
                b'\t' => self.sign('\t'),
                b'{' | b'}' | b'\\' => self.byte(c),
                _ => {}
            }
            return Ok(());
        }
        let from = self.i;
        while self.b.get(self.i).is_some_and(|c| c.is_ascii_alphabetic()) && self.i - from < 40 {
            self.i += 1;
        }
        let b = self.b;
        let w = std::str::from_utf8(&b[from..self.i]).unwrap_or("");
        let at = self.i;
        if b.get(self.i) == Some(&b'-') {
            self.i += 1;
        }
        let digits = self.i;
        while b.get(self.i).is_some_and(|c| c.is_ascii_digit()) && self.i - digits < 11 {
            self.i += 1;
        }
        if self.i == digits {
            self.i = at;
        }
        let n = std::str::from_utf8(&b[at..self.i]).ok().and_then(|s| s.parse::<i64>().ok()).map(|n| n.clamp(-i32::MAX as i64, i32::MAX as i64) as i32);
        if b.get(self.i) == Some(&b' ') {
            self.i += 1;
        }
        self.word(w, n)
    }
    fn sign(&mut self, c: char) {
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        self.flush();
        self.say(c.encode_utf8(&mut [0; 4]));
    }
    fn word(&mut self, w: &str, n: Option<i32>) -> Result<(), Why> {
        if w == "bin" {
            let n = n.unwrap_or(0).max(0) as usize;
            let to = self.i.saturating_add(n).min(self.b.len());
            if self.st.to == To::Pict {
                self.shot.hex.extend_from_slice(&self.b[self.i..to]);
            }
            self.i = to;
            return Ok(());
        }
        if self.skip > 0 && w != "u" {
            // Uma palavra também conta como um sinal pulado.
            self.skip -= 1;
            return Ok(());
        }
        if w == "u" {
            self.skip = 0;
            if !self.bytes.is_empty() {
                self.flush();
            }
            if self.st.to != To::Skip {
                self.wide.push(n.unwrap_or(0) as u16);
            }
            self.skip = self.st.uc;
            return Ok(());
        }
        self.flush();
        if self.st.to == To::Skip {
            return Ok(());
        }
        let (on, v) = (n != Some(0), n.unwrap_or(0));
        let cl = |v: i32| v.clamp(-31680, 31680);
        let up = |v: i32| v.clamp(0, 31680) as u16;
        if self.st.to == To::Info {
            return Ok(());
        }
        if self.list_word(w, v) {
            return Ok(());
        }
        match w {
            // Destinos.
            "fonttbl" => self.st.to = To::Fonts,
            "colortbl" => self.st.to = To::Colors,
            "stylesheet" => self.st.to = To::Styles,
            "info" => self.st.to = To::Info,
            "listtable" => self.st.to = To::Lists,
            "listoverridetable" => self.st.to = To::Overs,
            "pntext" | "listtext" => {
                self.st.to = To::Marker;
                self.marker = Some(String::new());
            }
            "pn" => (self.st.to, self.pn) = (To::Pn, PN),
            "fldinst" => {
                self.inst.clear();
                self.st.to = To::Inst;
            }
            "fldrslt" => {
                let s = std::mem::take(&mut self.inst);
                match target(&s) {
                    Some(l) => {
                        self.links.push(l);
                        self.st.c.link = self.links.len();
                    }
                    None => self.lost |= lost::FIELD,
                }
            }
            "pict" => {
                self.shot = Shot::default();
                self.st.to = To::Pict;
            }
            // Nelas, só os nomes e valores interessam.
            "picprop" | "sp" => self.st.to = To::Props,
            "sn" | "bkmkstart" => {
                self.word.clear();
                self.st.to = if w == "sn" { To::Name } else { To::Place };
            }
            "sv" => self.st.to = To::Value,
            "nonshppict" | "shprslt" | "atnid" => self.st.to = To::Skip,
            "do" | "ud" => {
                self.lost |= lost::SHAPE;
                self.st.to = To::Skip;
            }
            "header" | "headerl" | "headerr" | "headerf" => self.begin_side(2),
            "footer" | "footerl" | "footerr" | "footerf" => self.begin_side(3),
            "footnote" => {
                self.notes += 1;
                let n = self.notes;
                self.say(&format!("[{n}]"));
                self.begin_side(0);
            }
            "annotation" => {
                self.said += 1;
                let n = self.said;
                self.say(&format!("[C{n}]"));
                self.begin_side(1);
            }
            "object" | "shp" => self.lost |= lost::SHAPE,
            "result" | "shptxt" => {}

            // O arquivo.
            "ansicpg" => self.cp = if v > 0 { v as u32 } else { 1252 },
            "mac" => self.cp = 10000,
            "pc" => self.cp = 437,
            "pca" => self.cp = 850,
            "deff" => (self.deff, self.st.c.font) = (v, v),
            "uc" => self.st.uc = v.clamp(0, 100) as usize,
            "paperw" => self.paper.w = v,
            "paperh" => self.paper.h = v,
            "margl" => self.paper.l = v,
            "margr" => self.paper.r = v,
            "margt" => self.paper.t = v.saturating_abs(),
            "margb" => self.paper.b = v.saturating_abs(),

            // Tabelas de fontes, cores e estilos.
            "f" if self.st.to == To::Fonts => (self.font.0, self.font.1) = (v, 0),
            "fcharset" => self.font.1 = if v == 1 { 0 } else { page(v, self.cp) },
            "cpg" if self.st.to == To::Fonts && v > 0 => self.font.1 = v as u32,
            "red" | "green" | "blue" => {
                let s = match w {
                    "red" => 16,
                    "green" => 8,
                    _ => 0,
                };
                let c = self.rgb.unwrap_or(0);
                self.rgb = Some(c & !(0xff << s) | (v.clamp(0, 255) as u32) << s);
            }
            "s" => {
                if self.st.to == To::Styles {
                    self.name_style();
                    self.style.0 = v;
                } else {
                    self.name_style();
                    self.st.f.head = self.heads.get(&v).copied().unwrap_or(0);
                    if v != 0 && self.st.f.head == 0 && !self.plain_style(v) {
                        self.lost |= lost::STYLE;
                    }
                }
            }
            "cs" | "ts" | "ds" if self.st.to == To::Styles => {
                self.name_style();
                self.style.0 = -1;
            }
            "outlinelevel" if (0..3).contains(&v) => self.st.f.head = v as u8 + 1,

            // Letras.
            "plain" => self.st.c = Chars { font: self.deff, size: 24, bold: false, italic: false, under: false, strike: false, color: 0, mark: 0, link: self.st.c.link },
            "f" => self.st.c.font = v,
            "fs" => self.st.c.size = v.clamp(2, 3276) as u16,
            "b" => self.st.c.bold = on,
            "i" => self.st.c.italic = on,
            "ul" => self.st.c.under = on,
            "ulnone" => self.st.c.under = false,
            "strike" => self.st.c.strike = on,
            "striked" => {
                self.st.c.strike = on;
                self.lost |= if on { lost::LETTER } else { 0 };
            }
            "cf" => self.st.c.color = v.max(0) as usize,
            "highlight" | "chcbpat" | "cb" => self.st.c.mark = v.max(0) as usize,
            "sub" | "super" | "caps" | "scaps" | "outl" | "shad" | "embo" | "impr" | "v" | "webhidden" if on && self.st.to == To::Text => self.lost |= lost::LETTER,
            "expnd" | "expndtw" | "up" | "dn" if v != 0 && self.st.to == To::Text => self.lost |= lost::LETTER,
            "charscalex" if v != 100 && self.st.to == To::Text => self.lost |= lost::LETTER,
            "deleted" => {
                self.st.gone = on;
                self.lost |= if on { lost::CHANGES } else { 0 };
            }
            "revised" if on => self.lost |= lost::CHANGES,
            _ if w.starts_with("ul") && w != "ulc" && self.st.to == To::Text => {
                self.st.c.under = on;
                self.lost |= if on && w != "ulw" { lost::LETTER } else { 0 };
            }

            // Parágrafos.
            "pard" => {
                (self.st.f, self.st.pn, self.st.ls, self.st.level, self.st.sl, self.st.times) = (Fmt::default(), None, None, None, 0, false);
            }
            "ql" => self.st.f.side = Side::Left,
            "qc" => self.st.f.side = Side::Center,
            "qr" => self.st.f.side = Side::Right,
            "qj" | "qd" => self.st.f.side = Side::Both,
            "li" => self.st.f.pad = cl(v),
            "ri" => self.st.f.end = cl(v),
            "fi" => self.st.f.first = cl(v),
            "sb" => self.st.f.before = up(v),
            "sa" => self.st.f.after = up(v),
            "sbauto" if on => self.st.f.before = 280,
            "saauto" if on => self.st.f.after = 280,
            "sl" => self.st.sl = v,
            "slmult" => self.st.times = on,
            "pagebb" => self.st.f.fresh = on,
            "ls" => self.st.ls = Some(v),
            "ilvl" => self.st.level = Some(v.clamp(0, 8) as u8),
            "tx" | "tb" if self.st.to == To::Text => self.lost |= lost::TABS,
            "brdrt" | "brdrb" | "brdrl" | "brdrr" | "box" | "brdrbtw" if self.st.to == To::Text => self.lost |= lost::PARA,
            "cbpat" | "shading" if v != 0 && self.st.to == To::Text => self.lost |= lost::PARA,
            "rtlpar" if self.st.to == To::Text => self.lost |= lost::PARA,
            "cols" if v > 1 => self.lost |= lost::SECTION,
            "trowd" | "nestrow" => self.lost |= lost::TABLE,

            // Sinais.
            _ if !matches!(self.st.to, To::Text | To::Marker | To::Inst | To::Value | To::LevelText | To::Styles) => self.shot_word(w, v),
            "par" if self.st.to == To::Text => self.end(),
            "cell" | "nestcell" if self.st.to == To::Text => {
                self.lost |= lost::TABLE;
                if self.cur.is_some() {
                    self.end();
                }
            }
            "sect" if self.st.to == To::Text => {
                self.lost |= lost::SECTION;
                if self.cur.is_some() {
                    self.end();
                }
                self.owe = true;
            }
            "page" if self.st.to == To::Text => {
                if self.cur.as_ref().is_some_and(|p| !p.text.is_empty()) || self.owe {
                    self.end();
                }
                self.owe = true;
            }
            "line" | "softline" | "lbr" => self.sign(TURN),
            "column" => {
                self.lost |= lost::SECTION;
                self.sign(TURN);
            }
            "tab" => self.sign('\t'),
            "emdash" => self.sign('\u{2014}'),
            "endash" => self.sign('\u{2013}'),
            "lquote" => self.sign('\u{2018}'),
            "rquote" => self.sign('\u{2019}'),
            "ldblquote" => self.sign('\u{201C}'),
            "rdblquote" => self.sign('\u{201D}'),
            "bullet" => self.sign('\u{2022}'),
            "emspace" => self.sign('\u{2003}'),
            "enspace" => self.sign('\u{2002}'),
            "qmspace" => self.sign('\u{2005}'),
            "zwj" => self.sign('\u{200D}'),
            "zwnj" => self.sign('\u{200C}'),
            "ltrmark" => self.sign('\u{200E}'),
            "rtlmark" => self.sign('\u{200F}'),
            "chpgn" | "chdate" | "chtime" | "sectnum" => self.lost |= lost::FIELD,
            _ => {}
        }
        Ok(())
    }
    /// Fecha o nome do estilo que se estava lendo.
    fn name_style(&mut self) {
        let (n, s) = (self.style.0, std::mem::take(&mut self.style.1));
        let s = s.trim().trim_end_matches(';').trim().to_lowercase();
        if n < 0 || s.is_empty() {
            return;
        }
        let head = s.strip_prefix("heading ").or(s.strip_prefix("título ")).and_then(|h| h.parse::<u8>().ok()).filter(|h| (1..=3).contains(h));
        let plain = matches!(s.as_str(), "normal" | "list paragraph" | "no spacing" | "header" | "footer" | "footnote text" | "annotation text" | "body text" | "normal (web)");
        match head.or(plain.then_some(0)) {
            Some(h) => self.heads.insert(n, h),
            None => self.heads.remove(&n),
        };
    }
    fn plain_style(&self, n: i32) -> bool {
        self.heads.get(&n) == Some(&0)
    }
    /// Palavras que só valem dentro das tabelas de listas ou do `\pn`.
    fn list_word(&mut self, w: &str, v: i32) -> bool {
        let nfc = |v: i32| (match v { 1 => Mark::RomanUp, 2 => Mark::RomanLow, 3 => Mark::Up, 4 => Mark::Low, 23 => Mark::Dot, _ => Mark::Num }, !matches!(v, 0..=4 | 23));
        match self.st.to {
            To::Lists | To::ListOne | To::LevelText => match w {
                "list" => {
                    self.st.to = To::ListOne;
                    self.list = (0, vec![]);
                }
                "listlevel" => {
                    if self.list.1.len() < 9 {
                        self.list.1.push(PN);
                    }
                }
                "levelnfc" | "levelnfcn" => {
                    if let Some(l) = self.list.1.last_mut() {
                        (l.mark, l.odd) = nfc(v);
                    }
                }
                "levelstartat" => {
                    if let Some(l) = self.list.1.last_mut() {
                        l.start = v.clamp(0, 32000) as u32;
                    }
                }
                "listid" => self.list.0 = v,
                "leveltext" => self.st.to = To::LevelText,
                "listname" | "levelnumbers" => self.st.to = To::Skip,
                "u" | "uc" => return false,
                _ => {}
            },
            To::Overs => match w {
                "listid" => self.list.0 = v,
                "ls" => {
                    self.overs.insert(v, self.list.0);
                }
                _ => {}
            },
            To::Pn | To::PnAfter => match w {
                "pnlvlblt" => self.pn.mark = Mark::Dot,
                "pndec" => self.pn.mark = Mark::Num,
                "pnlcltr" => self.pn.mark = Mark::Low,
                "pnucltr" => self.pn.mark = Mark::Up,
                "pnlcrm" => self.pn.mark = Mark::RomanLow,
                "pnucrm" => self.pn.mark = Mark::RomanUp,
                "pncard" | "pnord" | "pnordt" => self.pn.odd = true,
                "pnstart" => self.pn.start = v.clamp(0, 32000) as u32,
                "pntxta" => self.st.to = To::PnAfter,
                "pntxtb" => self.st.to = To::Skip,
                _ => {}
            },
            _ => return false,
        }
        true
    }
    fn shot_word(&mut self, w: &str, v: i32) {
        if self.st.to != To::Pict {
            return;
        }
        let s = &mut self.shot;
        match w {
            "pngblip" | "jpegblip" => s.kind = 1,
            "dibitmap" => s.kind = 2,
            "wmetafile" => s.kind = 3,
            "picwgoal" => s.w = v,
            "pichgoal" => s.h = v,
            "picscalex" => s.sx = v,
            "picscaley" => s.sy = v,
            "piccropl" | "piccropr" | "piccropt" | "piccropb" if v != 0 => self.lost |= lost::IMAGE,
            _ => {}
        }
    }
    fn finish(mut self) -> Result<(Text, u32), Why> {
        if self.cur.is_some() || self.out.is_empty() || self.owe {
            self.end();
        }
        for (i, name) in [smooth_base::tr!("Notas"), smooth_base::tr!("Comentários"), smooth_base::tr!("Cabeçalho"), smooth_base::tr!("Rodapé")].into_iter().enumerate() {
            let v = std::mem::take(&mut self.sides[i]);
            if v.is_empty() {
                continue;
            }
            let f = Arc::new(Face { bold: true, ..(*v[0].0.face).clone() });
            let mut p = Para::new(f.clone(), Fmt { before: 240, ..Fmt::default() });
            p.push(name, &f);
            self.out.push((p, None));
            self.out.extend(v);
        }
        let mut count = Count::default();
        let paras = self.out.drain(..).map(|(mut p, n)| {
            if let (Some(l), Some(n)) = (p.fmt.list, n) {
                if l.mark != Mark::Dot && count.clone().next(&p.fmt) != n {
                    p.fmt.list = Some(List { start: Some(n.min(65_000) as u16), ..l });
                }
            }
            count.next(&p.fmt);
            Arc::new(p)
        }).collect();
        self.st.c = Chars { font: self.deff, size: 24, bold: false, italic: false, under: false, strike: false, color: 0, mark: 0, link: 0 };
        let base = self.face();
        if self.cp != 1252 {
            self.about.push(("cpg".into(), self.cp.to_string().into_bytes()));
        }
        Ok((Text { paras, paper: self.paper.sane(), base, about: self.about }, self.lost))
    }
}
/// Um DIB é um BMP sem o cabeçalho do arquivo.
fn dib(d: impl AsRef<[u8]>) -> Option<Vec<u8>> {
    let d = d.as_ref();
    let u = |i: usize| Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?));
    let (head, bits, how, colors) = (u(0)?, *d.get(14)? as u32, u(16)?, u(32)?);
    if !(40..=124).contains(&head) || colors > 256 {
        return None;
    }
    let table = if colors > 0 { colors * 4 } else if bits <= 8 { 4 << bits } else { 0 } + if how == 3 && head == 40 { 12 } else { 0 };
    let mut b = b"BM".to_vec();
    b.extend((d.len() as u32 + 14).to_le_bytes());
    b.extend([0; 4]);
    b.extend((14 + head + table).to_le_bytes());
    b.extend(d);
    Some(b)
}
/// O WordPad guarda as fotos dentro de um desenho do Windows (WMF): acha a foto nele.
fn film(b: &[u8]) -> Option<Vec<u8>> {
    let n4 = |i: usize| Some(u32::from_le_bytes(b.get(i..i.checked_add(4)?)?.try_into().ok()?) as usize);
    let mut i = if n4(0)? == 0x9AC6_CDD7 { 40 } else { 18 };
    loop {
        let (size, what) = (n4(i)?.checked_mul(2)?, n4(i + 4)? & 0xffff);
        if size < 6 || what == 0 {
            return None;
        }
        let skip = match what {
            0x0F43 => 28,
            0x0B41 => 26,
            0x0940 => 22,
            _ => 0,
        };
        if skip > 0 && size > skip + 40 {
            return Some(b.get(i + skip..i.checked_add(size)?)?.to_vec());
        }
        i = i.checked_add(size)?;
    }
}

// ---- gravar ----------------------------------------------------------------------------------

fn put(o: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '\\' | '{' | '}' => {
                o.push('\\');
                o.push(c);
            }
            '\t' => o.push_str("\\tab "),
            TURN => o.push_str("\\line "),
            '\u{A0}' => o.push_str("\\~"),
            ' '..='~' => o.push(c),
            c => match ansi(c).filter(|b| *b >= 0xA1) {
                Some(b) => {
                    let _ = write!(o, "\\'{b:02x}");
                }
                None => c.encode_utf16(&mut [0; 2]).iter().for_each(|u| {
                    let _ = write!(o, "\\u{}?", *u as i16);
                }),
            },
        }
    }
}
struct Tables {
    fonts: Vec<Arc<str>>,
    colors: Vec<u32>,
}
impl Tables {
    fn font(&mut self, f: &Arc<str>) -> usize {
        self.fonts.iter().position(|x| x == f).unwrap_or_else(|| {
            self.fonts.push(f.clone());
            self.fonts.len() - 1
        })
    }
    fn color(&mut self, c: u32) -> usize {
        1 + self.colors.iter().position(|x| *x == c).unwrap_or_else(|| {
            self.colors.push(c);
            self.colors.len() - 1
        })
    }
    fn face(&mut self, o: &mut String, f: &Face) {
        let _ = write!(o, "\\plain\\f{}\\fs{}", self.font(&f.font), f.size);
        for (on, w) in [(f.bold, "\\b"), (f.italic, "\\i"), (f.under, "\\ul"), (f.strike, "\\strike")] {
            if on {
                o.push_str(w);
            }
        }
        if let Some(c) = f.color {
            let _ = write!(o, "\\cf{}", self.color(c));
        }
        if let Some(c) = f.mark {
            let i = self.color(c);
            let _ = write!(o, "\\highlight{i}\\chcbpat{i}");
        }
        o.push(' ');
    }
}
fn shot(o: &mut String, p: &Pic) {
    let (w, h) = crate::form::dims(&p.data).unwrap_or((1, 1));
    o.push_str("{\\pict");
    if !p.alt.is_empty() {
        o.push_str("{\\*\\picprop{\\sp{\\sn wzDescription}{\\sv ");
        put(o, &p.alt);
        o.push_str("}}}");
    }
    let _ = write!(o, "\\{}\\picw{w}\\pich{h}\\picwgoal{}\\pichgoal{}\n", if p.jpeg { "jpegblip" } else { "pngblip" }, p.w, p.h);
    o.reserve(p.data.len() * 2 + p.data.len() / 60);
    for l in p.data.chunks(64) {
        for b in l {
            for d in [b >> 4, b & 15] {
                o.push(char::from_digit(d as u32, 16).unwrap_or('0'));
            }
        }
        o.push('\n');
    }
    o.push('}');
}
pub fn write(t: &Text) -> Vec<u8> {
    body(&t.paras, t, true)
}
/// Só um trecho, para a área de transferência: o último parágrafo não termina em `\par`.
pub fn piece(paras: &[Arc<Para>], t: &Text) -> Vec<u8> {
    body(paras, t, false)
}
fn body(paras: &[Arc<Para>], t: &Text, whole: bool) -> Vec<u8> {
    let mut q = Tables { fonts: vec![t.base.font.clone()], colors: vec![] };
    let mut o = String::new();
    let mut count = Count::default();
    for (i, p) in paras.iter().enumerate() {
        let f = &p.fmt;
        let n = count.next(f);
        o.push_str("\\pard");
        if let Some(l) = &f.list {
            let s = label(l, n);
            if l.mark == Mark::Dot {
                // As bolinhas saem na fonte Symbol, que todo Windows tem.
                let _ = write!(o, "{{\\pntext\\f{}\\'b7\\tab}}{{\\*\\pn\\pnlvlblt\\pnf{0}\\pnindent0{{\\pntxtb\\'b7}}}}", q.font(&"Symbol".into()));
            } else {
                let kind = match l.mark {
                    Mark::Low => "pnlcltr",
                    Mark::Up => "pnucltr",
                    Mark::RomanLow => "pnlcrm",
                    Mark::RomanUp => "pnucrm",
                    _ => "pndec",
                };
                let _ = write!(o, "{{\\pntext {s}\\tab}}{{\\*\\pn\\pnlvlbody\\pnindent0\\pnstart{n}\\{kind}{{\\pntxta{}}}}}", if l.close { ")" } else { "." });
            }
            let _ = write!(o, "\\ilvl{}", l.level);
        }
        if (1..=3).contains(&f.head) {
            let _ = write!(o, "\\s{0}\\outlinelevel{1}\\keepn", f.head, f.head - 1);
        }
        o.push_str(match f.side {
            Side::Left => "",
            Side::Center => "\\qc",
            Side::Right => "\\qr",
            Side::Both => "\\qj",
        });
        if f.fresh {
            o.push_str("\\pagebb");
        }
        for (v, w) in [(f.pad, "li"), (f.end, "ri"), (f.first, "fi"), (f.before as i32, "sb"), (f.after as i32, "sa")] {
            if v != 0 {
                let _ = write!(o, "\\{w}{v}");
            }
        }
        let _ = match f.line {
            Line::Times(240) => Ok(()),
            Line::Times(n) => write!(o, "\\sl{n}\\slmult1"),
            Line::Least(n) => write!(o, "\\sl{n}\\slmult0"),
            Line::Exact(n) => write!(o, "\\sl-{n}\\slmult0"),
        };
        let mut last: Option<Face> = None;
        for (a, b, face) in p.spans() {
            if let Some(l) = &face.link {
                o.push_str("{\\field{\\*\\fldinst{HYPERLINK ");
                let (sign, l) = l.strip_prefix('#').map_or(("\"", &**l), |l| ("\\\\l \"", l));
                o.push_str(sign);
                // Aspas no endereço fechariam o campo antes da hora.
                put(&mut o, &l.replace('"', "%22"));
                o.push_str("\"}}{\\fldrslt{");
            }
            q.face(&mut o, face);
            match &face.pic {
                Some(p) => (0..(b - a) / PIC.len_utf8()).for_each(|_| shot(&mut o, p)),
                // Nesta fonte os bytes comuns querem dizer outros sinais.
                None if &*face.font == "Symbol" => p.text[a..b].encode_utf16().for_each(|u| {
                    let _ = write!(o, "\\u{}?", u as i16);
                }),
                None => put(&mut o, &p.text[a..b]),
            }
            if face.link.is_some() {
                o.push_str("}}}");
            }
            last = Some((**face).clone());
        }
        if last.is_none_or(|l| l != *p.face || l.link.is_some()) {
            q.face(&mut o, &p.face);
        }
        if whole || i + 1 < paras.len() {
            o.push_str("\\par\n");
        }
    }
    let get = |k: &str| t.about.iter().find(|a| a.0 == k).map(|a| String::from_utf8_lossy(&a.1).into_owned());
    let cpg = get("cpg").filter(|c| c.bytes().all(|b| b.is_ascii_digit())).unwrap_or("1252".into());
    let mut h = format!("{{\\rtf1\\ansi\\ansicpg{cpg}\\uc1\\deff0{{\\fonttbl");
    for (i, f) in q.fonts.iter().enumerate() {
        let _ = write!(h, "{{\\f{i}\\fnil\\fcharset{} ", if &**f == "Symbol" { 2 } else { 0 });
        put(&mut h, &f.replace(';', " "));
        h.push_str(";}");
    }
    h.push_str("}\n{\\colortbl ;");
    for c in &q.colors {
        let _ = write!(h, "\\red{}\\green{}\\blue{};", c >> 16 & 255, c >> 8 & 255, c & 255);
    }
    h.push_str("}\n{\\stylesheet{\\s0 Normal;}");
    for i in 1..=3 {
        let f = heading(&t.base, i);
        let _ = write!(h, "{{\\s{i}\\outlinelevel{}\\b\\fs{} heading {i};}}", i - 1, f.size);
    }
    h.push_str("}\n{\\*\\generator Smooth Write;}\n");
    let mut out = h.into_bytes();
    if whole {
        // Título, autor e datas voltam como vieram, sem passar por aqui.
        if let Some(i) = t.about.iter().find(|a| a.0 == "info") {
            out.extend(&i.1);
        }
        let p = t.paper;
        out.extend(format!("\\paperw{}\\paperh{}\\margl{}\\margr{}\\margt{}\\margb{}{}\n", p.w, p.h, p.l, p.r, p.t, p.b, if p.w > p.h { "\\landscape" } else { "" }).bytes());
    }
    out.extend(o.into_bytes());
    out.extend(b"}\r\n\0".iter().take(if whole { 3 } else { 4 }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn all(s: &[u8]) -> (Vec<String>, Text, u32) {
        let (t, l) = read(s).unwrap();
        t.paras.iter().for_each(|p| p.sound());
        (t.paras.iter().map(|p| p.text.clone()).collect(), t, l)
    }
    #[test]
    fn o_do_wordpad() {
        let s = br#"{\rtf1\ansi\ansicpg1252\deff0\nouicompat\deflang1046{\fonttbl{\f0\fnil\fcharset0 Calibri;}{\f1\fnil\fcharset2 Symbol;}{\f2\fnil\fcharset204 Arial;}}
{\colortbl ;\red255\green0\blue0;\red0\green0\blue255;}
{\*\generator Riched20 10.0.19041}\viewkind4\uc1
\pard\sa200\sl276\slmult1\f0\fs22\lang22 A\'e7\'e3o \b forte\b0  e \cf1\i cor\cf0\i0\par
\pard{\pntext\f1\'B7\tab}{\*\pn\pnlvlblt\pnf1\pnindent0{\pntxtb\'B7}}\fi-360\li720 um\par
{\pntext\f1\'B7\tab}dois\par
\pard\qc\f2\'cf\f0\u8364?\u-10179?\u-8704?{\{x\}}{\field{\*\fldinst{HYPERLINK "https://exemplo.com"}}{\fldrslt{\cf2\ul aqui}}}\ulnone\par
}"#;
        let (v, t, lost) = all(s);
        assert_eq!(v, ["Ação forte e cor", "um", "dois", "П€😀{x}aqui"]);
        assert_eq!(lost, 0);
        assert_eq!((t.paras[0].fmt.after, t.paras[0].fmt.line, t.paras[3].fmt.side), (200, Line::Times(276), Side::Center));
        assert!(t.paras[0].runs[1].face.bold && t.paras[0].runs[3].face.color == Some(0xff0000));
        assert!(t.paras[1].fmt.list.is_some_and(|l| l.mark == Mark::Dot) && t.paras[2].fmt.list.is_some());
        assert_eq!(t.paras[3].runs.last().unwrap().face.link.as_deref(), Some("https://exemplo.com"));
        assert_eq!(&*t.paras[0].runs[0].face.font, "Calibri");
    }
    #[test]
    fn o_que_se_perde_aparece() {
        let (v, _, l) = all(br"{\rtf1{\header topo\par}\trowd a\cell b\cell\row texto{\footnote nota}{\*\novidade xyz} fim\page outra}");
        assert!(l & lost::TABLE > 0 && l & lost::HEADER > 0 && l & lost::FOOT > 0 && l & lost::OTHER > 0);
        assert!(v.iter().any(|s| s == "a") && v.iter().any(|s| s == "topo") && v.contains(&"texto[1] fim".to_string()) && v.contains(&"[1] nota".to_string()));
        // Cortado no meio, mostra o que há e avisa.
        let (v, _, l) = all(br"{\rtf1 come\'e7o {\b mei");
        assert!(v == ["começo mei"] && l & lost::OTHER > 0);
    }
    #[test]
    fn lista_do_word_e_numeros() {
        let (_, t, l) = all(br"{\rtf1{\*\listtable{\list{\listlevel\levelnfc0\levelstartat3{\leveltext\'02\'00);}{\levelnumbers\'01;}}{\listname ;}\listid77}}{\*\listoverridetable{\listoverride\listid77\listoverridecount0\ls1}}\pard\ls1{\listtext 3)\tab}um\par{\listtext 4)\tab}dois\par}");
        let g = t.paras[0].fmt.list.unwrap();
        assert!(g.close && g.mark == Mark::Num && l == 0, "{g:?} {l}");
        assert_eq!((number(&t.paras, 0), number(&t.paras, 1)), (3, 4));
    }
    #[test]
    fn fundo_demais_nao_derruba() {
        assert!(read(&[b"{\\rtf1".to_vec(), vec![b'{'; 100_000]].concat()).is_err());
        assert!(read(&[b"{\\rtf1".to_vec(), b"{\\footnote ".repeat(5_000)].concat()).is_ok());
        for s in ["{\\rtf1\\bin99999999999 x", "{\\rtf1{\\pict\\pngblip 8", "{\\rtf1\\u", "{\\rtf1\\'", "{\\rtf1\\*", "{\\rtf1}}}}", "{\\rtf1\\li99999999999\\fs-3\\cf999 x}"] {
            let _ = read(s.as_bytes());
        }
    }
}
