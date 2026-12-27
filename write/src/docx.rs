//! Lê e grava .docx. O que não se entende vira um aviso em `lost`; o texto sempre aparece.
use crate::form::{lost, picture, Why};
use crate::model::*;
use crate::pack::{self, Zip};
use crate::xml::{safe, Tag, Tok, Xml};
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;

type R<T> = Result<T, Why>;
impl From<crate::xml::Bad> for Why {
    fn from(_: crate::xml::Bad) -> Why {
        Why::Broken
    }
}
impl From<pack::Bad> for Why {
    fn from(b: pack::Bad) -> Why {
        match b {
            pack::Bad::Broken => Why::Broken,
            pack::Bad::Big => Why::Big,
            pack::Bad::Locked => Why::Locked,
        }
    }
}

/// As dezesseis cores do marca-texto do Word.
const PENS: [(&str, u32); 16] = [("yellow", 0xffff00), ("green", 0x00ff00), ("cyan", 0x00ffff), ("magenta", 0xff00ff), ("blue", 0x0000ff), ("red", 0xff0000), ("darkBlue", 0x000080), ("darkCyan", 0x008080), ("darkGreen", 0x008000), ("darkMagenta", 0x800080), ("darkRed", 0x800000), ("darkYellow", 0x808000), ("darkGray", 0x808080), ("lightGray", 0xc0c0c0), ("black", 0x000000), ("white", 0xffffff)];
const MARKS: [(&str, Mark); 6] = [("bullet", Mark::Dot), ("decimal", Mark::Num), ("lowerLetter", Mark::Low), ("upperLetter", Mark::Up), ("lowerRoman", Mark::RomanLow), ("upperRoman", Mark::RomanUp)];

/// Só o que um estilo ou trecho diz; o resto vem de quem está embaixo.
#[derive(Clone, Default)]
struct Letters {
    font: Option<Arc<str>>,
    size: Option<u16>,
    bold: Option<bool>,
    italic: Option<bool>,
    under: Option<bool>,
    strike: Option<bool>,
    color: Option<Option<u32>>,
    mark: Option<Option<u32>>,
    style: Option<String>,
}
impl Letters {
    fn over(&mut self, o: &Letters) {
        macro_rules! take { ($($f:ident),*) => { $(if o.$f.is_some() { self.$f = o.$f.clone(); })* } }
        take!(font, size, bold, italic, under, strike, color, mark);
    }
    fn face(&self, link: &Option<Arc<str>>) -> Face {
        Face {
            font: self.font.clone().unwrap_or("Times New Roman".into()),
            size: self.size.unwrap_or(20).clamp(2, 3276),
            bold: self.bold.unwrap_or(false),
            italic: self.italic.unwrap_or(false),
            under: self.under.unwrap_or(false),
            strike: self.strike.unwrap_or(false),
            color: self.color.flatten(),
            mark: self.mark.flatten(),
            link: link.clone(),
            pic: None,
        }
    }
}
#[derive(Clone, Default)]
struct Block {
    side: Option<Side>,
    pad: Option<i32>,
    end: Option<i32>,
    first: Option<i32>,
    before: Option<u16>,
    after: Option<u16>,
    line: Option<Line>,
    fresh: Option<bool>,
    outline: Option<u8>,
    num: Option<i32>,
    level: Option<u8>,
    tight: Option<bool>,
    style: Option<String>,
    letters: Letters,
}
impl Block {
    fn over(&mut self, o: &Block) {
        macro_rules! take { ($($f:ident),*) => { $(if o.$f.is_some() { self.$f = o.$f; })* } }
        take!(side, pad, end, first, before, after, line, fresh, outline, num, level, tight);
    }
}
#[derive(Clone, Default)]
struct Style {
    name: String,
    based: Option<String>,
    char: bool,
    block: Block,
    letters: Letters,
}
#[derive(Clone)]
struct Level {
    mark: Mark,
    close: bool,
    start: u16,
    odd: bool,
    pad: Option<i32>,
    first: Option<i32>,
}
impl Default for Level {
    fn default() -> Level {
        Level { mark: Mark::Num, close: false, start: 1, odd: false, pad: None, first: None }
    }
}
/// Uma lista de um parágrafo ainda por numerar: qual, e em que nível.
type Item = Option<(i32, u8)>;
#[derive(Default)]
struct Cur {
    para: Option<Para>,
    block: Block,
    letters: Letters,
    item: Item,
    /// Já apareceu uma quebra de página: o que vier depois começa noutra.
    broke: bool,
    /// A quebra veio do parágrafo de antes: este começa a página.
    owe: bool,
    /// O que estava dentro de caixas de texto; vem depois do parágrafo.
    after: Vec<(Para, Item, (Option<String>, bool))>,
}
struct Rd<'a> {
    zip: Zip<'a>,
    dir: String,
    rels: HashMap<String, (String, bool)>,
    pics: HashMap<String, Option<(Arc<Vec<u8>>, u32, u32)>>,
    styles: HashMap<String, Style>,
    normal: String,
    base: Letters,
    base_block: Block,
    theme: [Option<Arc<str>>; 2],
    abstracts: HashMap<i32, Vec<Level>>,
    nums: HashMap<i32, (i32, HashMap<u8, u16>)>,
    lost: u32,
    paper: Option<Paper>,
    out: Vec<(Para, Item, (Option<String>, bool))>,
    cur: Cur,
    link: Option<Arc<str>>,
    /// Campos abertos com `fldChar`: a instrução, e se já se está no resultado.
    fields: Vec<(String, bool, Option<Arc<str>>)>,
    /// Quando o mesmo jeito se repete, o mesmo `Arc` serve.
    last: Option<Arc<Face>>,
    size: usize,
}

fn local(s: &str) -> &str {
    s.rsplit(':').next().unwrap_or(s)
}
fn twips(t: &Tag, k: &str) -> Option<i32> {
    let s = t.get(k)?.trim();
    // A versão "strict" usa medidas com unidade.
    let unit = [("mm", 56.693), ("cm", 566.93), ("in", 1440.0), ("pt", 20.0), ("pc", 240.0)].iter().find_map(|(u, m)| Some(s.strip_suffix(u)?.trim().parse::<f64>().ok()? * m));
    match unit {
        Some(v) => Some(v.clamp(-31680.0, 31680.0) as i32),
        None => t.num(k).map(|v| v.clamp(-31680, 31680)),
    }
}
fn hex(s: &str) -> Option<u32> {
    (s.len() == 6).then(|| u32::from_str_radix(s, 16).ok()).flatten()
}
fn text(b: Vec<u8>) -> R<String> {
    let (s, _) = crate::form::decode(&b);
    if s.contains('\0') { Err(Why::Broken) } else { Ok(s) }
}

pub fn read(b: &[u8]) -> R<(Text, u32)> {
    let zip = Zip::open(b).ok_or(Why::Broken)?;
    let mut r = Rd {
        zip,
        dir: String::new(),
        rels: HashMap::new(),
        pics: HashMap::new(),
        styles: HashMap::new(),
        normal: String::new(),
        base: Letters::default(),
        base_block: Block::default(),
        theme: [None, None],
        abstracts: HashMap::new(),
        nums: HashMap::new(),
        lost: 0,
        paper: None,
        out: vec![],
        cur: Cur::default(),
        link: None,
        fields: vec![],
        last: None,
        size: 0,
    };
    let top = r.links("_rels/.rels")?;
    let main = top.iter().find(|x| x.1 .2.ends_with("/officeDocument")).map(|x| x.1 .0.trim_start_matches('/').to_string()).filter(|m| r.zip.has(m)).unwrap_or("word/document.xml".into());
    let Some(doc) = r.zip.read(&main)? else { return Err(if r.zip.has("xl/workbook.xml") || r.zip.has("ppt/presentation.xml") || r.zip.has("mimetype") { Why::Unknown } else { Why::Broken }) };
    r.dir = main.rsplit_once('/').map_or(String::new(), |d| format!("{}/", d.0));
    let file = main.rsplit('/').next().unwrap_or("").to_string();
    let rels = r.links(&format!("{}_rels/{file}.rels", r.dir))?;
    r.rels = rels.iter().map(|(k, v)| (k.clone(), (v.0.clone(), v.1))).collect();
    let part = |end: &str| rels.values().find(|v| v.2.ends_with(end)).map(|v| v.0.clone());
    if let Some(p) = part("/theme") {
        r.read_theme(&p)?;
    }
    if let Some(p) = part("/styles") {
        r.read_styles(&p)?;
    }
    if let Some(p) = part("/numbering") {
        r.read_numbers(&p)?;
    }
    r.unknown_parts();
    if let Some(b) = part("/settings").and_then(|p| r.zip.read(&p).ok()?) {
        let s = String::from_utf8_lossy(&b);
        if ["documentProtection", "trackRevisions", "writeProtection", "mailMerge"].iter().any(|k| s.contains(k)) {
            r.lost |= lost::OTHER;
        }
    }
    r.part(&text(doc)?, "w:body")?;
    // Notas, comentários e cabeçalhos: o texto vai para o fim, com um nome em cima.
    for (kind, name, bit) in [("/footnotes", "Notas", lost::FOOT), ("/endnotes", "Notas", lost::FOOT), ("/comments", "Comentários", lost::COMMENT), ("/header", "Cabeçalho", lost::HEADER), ("/footer", "Rodapé", lost::HEADER)] {
        let mut all: Vec<_> = rels.values().filter(|v| v.2.ends_with(kind)).map(|v| v.0.clone()).collect();
        all.sort();
        for p in all {
            r.aside(&p, name, bit)?;
        }
    }
    let about = ["docProps/core.xml", "docProps/app.xml", "docProps/custom.xml"].iter().filter_map(|n| Some((n.to_string(), r.zip.read(n).ok()??))).collect();
    r.finish(about)
}

impl Rd<'_> {
    /// As ligações de uma parte: destino, se é de fora, e o tipo.
    fn links(&mut self, name: &str) -> R<HashMap<String, (String, bool, String)>> {
        let mut m = HashMap::new();
        let Some(b) = self.zip.read(name)? else { return Ok(m) };
        let s = text(b)?;
        let mut x = Xml::new(&s);
        while let Some(t) = x.next()? {
            let Tok::Open(t) = t else { continue };
            if let (Some(i), Some(to)) = (t.get("Id"), t.get("Target")) {
                let out = t.get("TargetMode") == Some("External");
                let to = if out { to.to_string() } else if let Some(a) = to.strip_prefix('/') { a.into() } else { inside(&self.dir, to) };
                m.insert(i.to_string(), (to, out, t.get("Type").unwrap_or("").to_string()));
            }
        }
        Ok(m)
    }
    fn unknown_parts(&mut self) {
        for n in self.zip.names().map(str::to_string).collect::<Vec<_>>() {
            let known = n.ends_with('/') || n.ends_with(".rels") || n.starts_with("docprops/") || n.contains("/media/") || n == "[content_types].xml"
                || ["document.xml", "styles.xml", "styleswitheffects.xml", "numbering.xml", "settings.xml", "websettings.xml", "fonttable.xml", "footnotes.xml", "endnotes.xml", "comments.xml", "commentsextended.xml", "commentsids.xml", "commentsextensible.xml", "people.xml"].iter().any(|k| n.rsplit('/').next() == Some(k))
                || n.contains("/theme/") || n.contains("/header") || n.contains("/footer");
            if known && !n.contains("/glossary/") {
                continue;
            }
            if n.contains("vbaproject") || n.contains("vbadata") {
                self.lost |= lost::MACRO;
            } else if n.contains("/embeddings/") || n.contains("/charts/") || n.contains("/diagrams/") {
                self.lost |= lost::SHAPE;
            } else if !(n.starts_with("customxml/") && self.empty_sources(&n)) {
                self.lost |= lost::OTHER;
            }
        }
    }
    /// O Word põe em quase todo arquivo uma lista de fontes bibliográficas vazia.
    fn empty_sources(&mut self, n: &str) -> bool {
        n.contains("itemprops") || self.zip.read(n).ok().flatten().is_some_and(|b| {
            let s = String::from_utf8_lossy(&b);
            s.contains("officeDocument/2006/bibliography") && !s.contains(":Source>") && !s.contains("<Source>")
        })
    }
    fn read_theme(&mut self, p: &str) -> R<()> {
        let Some(b) = self.zip.read(p)? else { return Ok(()) };
        let s = text(b)?;
        let mut x = Xml::new(&s);
        let mut at = None;
        while let Some(t) = x.next()? {
            let Tok::Open(t) = t else { continue };
            match &*t.name {
                "a:majorFont" => at = Some(0),
                "a:minorFont" => at = Some(1),
                "a:latin" => {
                    if let (Some(i), Some(f)) = (at.take(), t.get("typeface").filter(|f| !f.is_empty())) {
                        self.theme[i] = Some(f.into());
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn read_styles(&mut self, p: &str) -> R<()> {
        let Some(b) = self.zip.read(p)? else { return Ok(()) };
        let s = text(b)?;
        let mut x = Xml::new(&s);
        // O que um estilo tem de estranho já conta quando o nome dele se perde.
        let was = self.lost;
        let mut style: Option<(String, Style)> = None;
        while let Some(t) = x.next()? {
            let Tok::Open(t) = t else { continue };
            match &*t.name {
                "w:style" => {
                    if let Some((k, v)) = style.take() {
                        self.styles.insert(k, v);
                    }
                    let id = t.get("w:styleId").unwrap_or("").to_string();
                    let kind = t.get("w:type").unwrap_or("paragraph");
                    if kind == "paragraph" && matches!(t.get("w:default"), Some("1" | "true" | "on")) {
                        self.normal = id.clone();
                    }
                    style = Some((id, Style { char: kind == "character", ..Style::default() }));
                }
                "w:name" => {
                    if let Some(s) = &mut style {
                        s.1.name = t.val().unwrap_or("").to_lowercase();
                    }
                }
                "w:basedOn" => {
                    if let Some(s) = &mut style {
                        s.1.based = t.val().map(str::to_string);
                    }
                }
                "w:pPr" => {
                    let b = self.block(&mut x)?;
                    match &mut style {
                        Some(s) => s.1.block = b,
                        None => self.base_block = b,
                    }
                }
                "w:rPr" => {
                    let l = self.letters(&mut x)?;
                    match &mut style {
                        Some(s) => s.1.letters = l,
                        None => self.base = l,
                    }
                }
                // O jeito de cada canto de uma tabela não interessa.
                "w:tblStylePr" | "w:latentStyles" => x.skip()?,
                _ => {}
            }
        }
        if let Some((k, v)) = style {
            self.styles.insert(k, v);
        }
        self.lost = was;
        Ok(())
    }
    fn read_numbers(&mut self, p: &str) -> R<()> {
        let Some(b) = self.zip.read(p)? else { return Ok(()) };
        let s = text(b)?;
        let mut x = Xml::new(&s);
        let was = self.lost;
        let (mut group, mut num, mut level, mut deep) = (None, None, 0usize, false);
        while let Some(t) = x.next()? {
            let Tok::Open(t) = t else { continue };
            let lv = |r: &mut Self, f: &dyn Fn(&mut Level)| {
                if let (Some(g), true) = (group, deep) {
                    if let Some(l) = r.abstracts.get_mut(&g).and_then(|v: &mut Vec<Level>| v.get_mut(level)) {
                        f(l);
                    }
                }
            };
            match &*t.name {
                "w:abstractNum" => {
                    group = t.num("w:abstractNumId");
                    (num, deep) = (None, false);
                    if let Some(g) = group {
                        self.abstracts.insert(g, vec![Level::default(); 9]);
                    }
                }
                "w:num" => {
                    (group, num) = (None, t.num("w:numId"));
                    if let Some(n) = num {
                        self.nums.insert(n, (-1, HashMap::new()));
                    }
                }
                "w:abstractNumId" => {
                    if let Some(n) = num.and_then(|n| self.nums.get_mut(&n)) {
                        n.0 = t.val().and_then(|v| v.parse().ok()).unwrap_or(-1);
                    }
                }
                "w:lvlOverride" | "w:lvl" => {
                    level = t.num("w:ilvl").unwrap_or(0).clamp(0, 8) as usize;
                    deep = true;
                }
                "w:startOverride" => {
                    if let Some(n) = num.and_then(|n| self.nums.get_mut(&n)) {
                        n.1.insert(level as u8, t.num("w:val").unwrap_or(1).clamp(0, 32000) as u16);
                    }
                }
                "w:start" => {
                    let n = t.num("w:val").unwrap_or(1).clamp(0, 32000) as u16;
                    lv(self, &|l| l.start = n);
                }
                "w:numFmt" => {
                    let m = t.val().and_then(|v| MARKS.iter().find(|m| m.0 == v)).map(|m| m.1);
                    lv(self, &|l| (l.mark, l.odd) = (m.unwrap_or(Mark::Num), l.odd || m.is_none()));
                }
                "w:lvlText" => {
                    let s = t.val().unwrap_or("").to_string();
                    lv(self, &|l| {
                        let own = format!("%{}", level + 1);
                        match l.mark {
                            // As bolinhas de sempre do Word, nas fontes de símbolos dele, e as nossas.
                            Mark::Dot => l.odd |= !matches!(s.as_str(), "\u{F0B7}" | "o" | "\u{F0A7}" | "•" | "◦" | "▪" | "·"),
                            _ => {
                                l.close = s.ends_with(')');
                                l.odd |= s != format!("{own}.") && s != format!("{own})");
                            }
                        }
                    });
                }
                "w:pPr" => {
                    let b = self.block(&mut x)?;
                    lv(self, &|l| (l.pad, l.first) = (b.pad, b.first));
                }
                "w:rPr" | "w:numPicBullet" => x.skip()?,
                _ => {}
            }
        }
        self.lost = was;
        Ok(())
    }
    /// O que está escrito num `w:rPr`, já consumido até o fim.
    fn letters(&mut self, x: &mut Xml) -> R<Letters> {
        let mut l = Letters::default();
        while let Some(t) = x.next()? {
            let t = match t {
                Tok::Open(t) => t,
                Tok::Close => break,
                Tok::Text(_) => continue,
            };
            let on = t.on();
            let some = t.num("w:val").unwrap_or(0);
            let mut odd = 0;
            match &*t.name {
                "w:rStyle" => l.style = t.val().map(str::to_string),
                "w:rFonts" => {
                    let theme = t.get("w:asciiTheme").or(t.get("w:hAnsiTheme"));
                    l.font = theme.and_then(|n| self.theme[if n.starts_with("major") { 0 } else { 1 }].clone()).or_else(|| t.get("w:ascii").or(t.get("w:hAnsi")).filter(|f| !f.is_empty()).map(|f| f.into()));
                }
                "w:sz" => l.size = t.num("w:val").map(|v| v.clamp(2, 3276) as u16),
                "w:b" => l.bold = Some(on),
                "w:i" => l.italic = Some(on),
                "w:u" => {
                    l.under = Some(on);
                    if on && !matches!(t.val(), Some("single" | "words") | None) || t.get("w:color").is_some_and(|c| c != "auto") {
                        odd = lost::LETTER;
                    }
                }
                "w:strike" => l.strike = Some(on),
                "w:dstrike" => {
                    if on {
                        (l.strike, odd) = (Some(true), lost::LETTER);
                    }
                }
                "w:color" => l.color = Some(t.val().and_then(hex)),
                "w:highlight" => l.mark = Some(t.val().and_then(|v| PENS.iter().find(|p| p.0 == v)).map(|p| p.1)),
                "w:shd" => {
                    let fill = t.get("w:fill").and_then(hex);
                    if l.mark.is_none() {
                        l.mark = Some(fill);
                    }
                    if !matches!(t.val(), None | Some("clear" | "nil")) {
                        odd = lost::LETTER;
                    }
                }
                "w:ins" | "w:del" | "w:rPrChange" | "w:moveFrom" | "w:moveTo" => odd = lost::CHANGES,
                "w:spacing" | "w:position" | "w:kern" if some == 0 => {}
                "w:kern" | "w:szCs" | "w:bCs" | "w:iCs" | "w:lang" | "w:noProof" | "w:webHidden" | "w:specVanish" | "w:cs" | "w:snapToGrid" | "w:eastAsianLayout" => {}
                "w:w" if some == 100 => {}
                "w:vertAlign" if t.val() == Some("baseline") => {}
                "w:effect" | "w:em" if !on => {}
                n if n.starts_with("w14:") && matches!(local(n), "ligatures" | "numForm" | "numSpacing" | "stylisticSets" | "cntxtAlts") => {}
                n if n.starts_with("w:") && !on => {}
                _ => odd = lost::LETTER,
            }
            self.lost |= odd;
            x.skip()?;
        }
        Ok(l)
    }
    fn block(&mut self, x: &mut Xml) -> R<Block> {
        let mut b = Block::default();
        while let Some(t) = x.next()? {
            let t = match t {
                Tok::Open(t) => t,
                Tok::Close => break,
                Tok::Text(_) => continue,
            };
            let on = t.on();
            let mut odd = 0;
            match &*t.name {
                "w:pStyle" => b.style = t.val().map(str::to_string),
                "w:jc" => {
                    b.side = Some(match t.val() {
                        Some("center") => Side::Center,
                        Some("right" | "end") => Side::Right,
                        Some("both" | "distribute") => Side::Both,
                        _ => Side::Left,
                    })
                }
                "w:ind" => {
                    b.pad = twips(&t, "w:left").or(twips(&t, "w:start"));
                    b.end = twips(&t, "w:right").or(twips(&t, "w:end"));
                    b.first = twips(&t, "w:hanging").map(|v| -v).or(twips(&t, "w:firstLine"));
                }
                "w:spacing" => {
                    let gap = |auto: &str, k: &str| if matches!(t.get(auto), Some("1" | "true" | "on")) { Some(280) } else { twips(&t, k).map(|v| v.clamp(0, 31680) as u16) };
                    b.before = gap("w:beforeAutospacing", "w:before");
                    b.after = gap("w:afterAutospacing", "w:after");
                    b.line = t.num("w:line").map(|v| v.clamp(1, 31680) as u16).map(|v| match t.get("w:lineRule") {
                        Some("exact") => Line::Exact(v),
                        Some("atLeast") => Line::Least(v),
                        _ => Line::Times(v),
                    });
                }
                "w:pageBreakBefore" => b.fresh = Some(on),
                "w:outlineLvl" => b.outline = t.num("w:val").map(|v| v.clamp(0, 9) as u8),
                "w:contextualSpacing" => b.tight = Some(on),
                "w:numPr" => {
                    while let Some(t) = x.next()? {
                        match t {
                            Tok::Open(t) => {
                                match &*t.name {
                                    "w:ilvl" => b.level = t.num("w:val").map(|v| v.clamp(0, 8) as u8),
                                    "w:numId" => b.num = t.num("w:val"),
                                    _ => self.lost |= lost::CHANGES,
                                }
                                x.skip()?;
                            }
                            Tok::Close => break,
                            Tok::Text(_) => {}
                        }
                    }
                    continue;
                }
                "w:rPr" => {
                    b.letters = self.letters(x)?;
                    continue;
                }
                "w:sectPr" => {
                    self.section(x)?;
                    self.lost |= lost::SECTION;
                    continue;
                }
                "w:tabs" => odd = lost::TABS,
                "w:pPrChange" => odd = lost::CHANGES,
                "w:framePr" => odd = lost::SHAPE,
                "w:widowControl" | "w:suppressAutoHyphens" | "w:autoSpaceDE" | "w:autoSpaceDN" | "w:adjustRightInd" | "w:snapToGrid" | "w:overflowPunct" | "w:kinsoku" | "w:wordWrap" | "w:topLinePunct" | "w:divId" | "w:cnfStyle" | "w:suppressOverlap" => {}
                "w:textAlignment" | "w:textDirection" => {}
                _ if !on => {}
                _ => odd = lost::PARA,
            }
            self.lost |= odd;
            x.skip()?;
        }
        Ok(b)
    }
    fn section(&mut self, x: &mut Xml) -> R<()> {
        let mut p = Paper::default();
        while let Some(t) = x.next()? {
            let t = match t {
                Tok::Open(t) => t,
                Tok::Close => break,
                Tok::Text(_) => continue,
            };
            let get = |k: &str, d: i32| twips(&t, k).unwrap_or(d);
            match &*t.name {
                "w:pgSz" => (p.w, p.h) = (get("w:w", p.w), get("w:h", p.h)),
                // Negativa quer dizer que o texto não desvia do cabeçalho; o tamanho é o mesmo.
                "w:pgMar" => (p.l, p.t, p.r, p.b) = (get("w:left", p.l), get("w:top", p.t).abs(), get("w:right", p.r), get("w:bottom", p.b).abs()),
                "w:cols" if t.num("w:num").unwrap_or(1) > 1 => self.lost |= lost::SECTION,
                "w:cols" | "w:docGrid" | "w:type" | "w:headerReference" | "w:footerReference" | "w:formProt" | "w:titlePg" | "w:footnotePr" | "w:endnotePr" => {}
                "w:sectPrChange" => self.lost |= lost::CHANGES,
                "w:vAlign" if t.val() == Some("top") => {}
                n if n.starts_with("w:") && t.val().is_some() && !t.on() => {}
                _ => self.lost |= lost::SECTION,
            }
            x.skip()?;
        }
        self.paper = Some(p.sane());
        Ok(())
    }
    /// O que o estilo e os de baixo dele dizem.
    fn style(&self, id: &str) -> (Block, Letters, bool) {
        let mut chain = vec![];
        let mut at = Some(id.to_string());
        while let Some(s) = at.as_ref().and_then(|a| self.styles.get(a)) {
            if chain.len() > 20 {
                break;
            }
            chain.push(s);
            at = s.based.clone();
        }
        let (mut b, mut l) = (Block::default(), Letters::default());
        for s in chain.iter().rev() {
            b.over(&s.block);
            l.over(&s.letters);
        }
        (b, l, chain.first().is_some_and(|s| s.char))
    }

    // ---- o texto ---------------------------------------------------------------------------

    /// Lê uma parte a partir do elemento `from`.
    fn part(&mut self, s: &str, from: &str) -> R<()> {
        let mut x = Xml::new(s);
        while let Some(t) = x.next()? {
            if matches!(&t, Tok::Open(t) if t.name == from) {
                self.kids(&mut x)?;
                self.close();
                return Ok(());
            }
        }
        Err(Why::Broken)
    }
    fn aside(&mut self, p: &str, name: &str, bit: u32) -> R<()> {
        let Some(b) = self.zip.read(p)? else { return Ok(()) };
        let s = text(b)?;
        let base = std::mem::take(&mut self.rels);
        let was = self.out.len();
        let links = match p.rsplit_once('/') {
            Some((d, f)) => self.links(&format!("{d}/_rels/{f}.rels"))?,
            None => HashMap::new(),
        };
        self.rels = links.into_iter().map(|(k, v)| (k, (v.0, v.1))).collect();
        let mut x = Xml::new(&s);
        x.next()?;
        while let Some(t) = x.next()? {
            let Tok::Open(t) = t else { continue };
            match &*t.name {
                "w:footnote" | "w:endnote" | "w:comment" => {
                    // Os riscos que separam as notas não são texto de ninguém.
                    if matches!(t.get("w:type"), Some("separator" | "continuationSeparator" | "continuationNotice")) {
                        x.skip()?;
                        continue;
                    }
                    let mark = format!("[{}{}] ", if bit == lost::COMMENT { "C" } else { "" }, t.get("w:id").unwrap_or(""));
                    let who = t.get("w:author").filter(|a| !a.is_empty()).map(|a| format!("{a}: ")).unwrap_or_default();
                    let from = self.out.len();
                    self.kids(&mut x)?;
                    self.close();
                    if let Some(q) = self.out.get_mut(from) {
                        let f = Arc::new(Letters::face(&self.base, &None));
                        let mut p = Para::new(q.0.face.clone(), q.0.fmt);
                        p.push(&(mark + &who), &f);
                        p.add(&q.0);
                        q.0 = p;
                    }
                }
                "w:hdr" | "w:ftr" | "w:footnotes" | "w:endnotes" | "w:comments" => {}
                n => {
                    let n = n.to_string();
                    self.elem(&n, &t, &mut x)?;
                    self.close();
                }
            }
        }
        self.rels = base;
        let blank = self.out[was..].iter().all(|p| p.0.text.trim().is_empty());
        if blank {
            self.out.truncate(was);
        } else {
            self.lost |= bit;
            let f = Arc::new(Face { bold: true, ..self.base.face(&None) });
            let mut p = Para::new(f.clone(), Fmt { before: 240, ..Fmt::default() });
            p.push(match name {
                "Notas" => smooth_base::tr!("Notas"),
                "Comentários" => smooth_base::tr!("Comentários"),
                "Cabeçalho" => smooth_base::tr!("Cabeçalho"),
                _ => smooth_base::tr!("Rodapé"),
            }, &f);
            self.out.insert(was, (p, None, (None, false)));
        }
        Ok(())
    }
    fn kids(&mut self, x: &mut Xml) -> R<()> {
        while let Some(t) = x.next()? {
            match t {
                Tok::Open(t) => {
                    let n = t.name.to_string();
                    self.elem(&n, &t, x)?;
                }
                Tok::Close => break,
                Tok::Text(_) => {}
            }
        }
        Ok(())
    }
    /// Um elemento qualquer, até o fechamento dele.
    fn elem(&mut self, name: &str, t: &Tag, x: &mut Xml) -> R<()> {
        match name {
            "w:p" => {
                let out = std::mem::take(&mut self.cur);
                let nested = out.para.is_some();
                self.cur.owe = out.broke && !nested;
                self.begin(&Block::default());
                self.kids(x)?;
                let broke = self.cur.broke;
                let from = self.out.len();
                self.close();
                if nested {
                    // Dentro de uma caixa de texto: espera o parágrafo de fora terminar.
                    let inner: Vec<_> = self.out.drain(from..).collect();
                    self.cur = out;
                    self.cur.after.extend(inner);
                } else {
                    (self.cur.broke, self.cur.owe) = (broke, false);
                }
            }
            "w:pPr" => {
                let b = self.block(x)?;
                self.begin(&b);
            }
            "w:r" => self.run(x)?,
            "w:hyperlink" => {
                let to = t.get("r:id").and_then(|i| self.rels.get(i)).map(|r| r.0.clone() + &t.get("w:anchor").map(|a| format!("#{a}")).unwrap_or_default());
                let to = to.or_else(|| {
                    self.lost |= lost::PLACE;
                    t.get("w:anchor").map(|a| format!("#{a}"))
                });
                let was = std::mem::replace(&mut self.link, to.map(|s| s.as_str().into()));
                self.kids(x)?;
                self.link = was;
            }
            "w:fldSimple" => {
                let to = t.get("w:instr").and_then(target);
                let was = self.link.clone();
                match to {
                    Some(l) => self.link = Some(l),
                    None => self.lost |= lost::FIELD,
                }
                self.kids(x)?;
                self.link = was;
            }
            "w:sectPr" => self.section(x)?,
            "w:tbl" => {
                self.lost |= lost::TABLE;
                self.kids(x)?;
            }
            "w:tr" | "w:tc" | "w:sdtContent" | "w:txbxContent" | "w:smartTag" => self.kids(x)?,
            "w:tblPr" | "w:tblGrid" | "w:trPr" | "w:tcPr" | "w:tblPrEx" | "w:proofErr" | "w:lastRenderedPageBreak" | "w:sdtEndPr" | "w:smartTagPr" | "w:permStart" | "w:permEnd" => x.skip()?,
            "w:sdt" => {
                self.lost |= lost::FIELD;
                self.kids(x)?;
            }
            "w:sdtPr" => x.skip()?,
            "w:bookmarkStart" => {
                if t.get("w:name").is_some_and(|n| n != "_GoBack" && !n.starts_with("_Toc") && !n.starts_with("_Hlk")) {
                    self.lost |= lost::PLACE;
                }
                x.skip()?;
            }
            "w:bookmarkEnd" => x.skip()?,
            "w:ins" | "w:moveTo" => {
                self.lost |= lost::CHANGES;
                self.kids(x)?;
            }
            "w:del" | "w:moveFrom" => {
                self.lost |= lost::CHANGES;
                x.skip()?;
            }
            "w:commentRangeStart" | "w:commentRangeEnd" => x.skip()?,
            n if n.starts_with("w:move") || n.starts_with("w:customXmlIns") || n.starts_with("w:customXmlDel") => {
                self.lost |= lost::CHANGES;
                x.skip()?;
            }
            "m:oMath" | "m:oMathPara" => {
                self.lost |= lost::MATH;
                let to = self.style_of();
                self.gather(x, &to)?;
            }
            "mc:AlternateContent" => {
                // A primeira escolha é a mais nova; as outras repetem o mesmo conteúdo.
                let mut done = false;
                while let Some(t) = x.next()? {
                    match t {
                        Tok::Open(_) if !done => {
                            done = true;
                            self.kids(x)?;
                        }
                        Tok::Open(_) => x.skip()?,
                        Tok::Close => break,
                        Tok::Text(_) => {}
                    }
                }
            }
            "w:drawing" => self.drawing(x)?,
            "w:pict" | "w:object" => {
                self.lost |= lost::SHAPE;
                self.kids(x)?;
            }
            "v:imagedata" => {
                if let Some(i) = t.get("r:id") {
                    self.image(&i.to_string(), 0, 0, String::new())?;
                }
                x.skip()?;
            }
            "w:background" => {
                self.lost |= lost::OTHER;
                x.skip()?;
            }
            _ => {
                // O que não se conhece pode ter texto dentro: ele aparece.
                self.lost |= if name.starts_with("w:") { lost::OTHER } else { lost::SHAPE };
                self.kids(x)?;
            }
        }
        Ok(())
    }
    fn gather(&mut self, x: &mut Xml, f: &Arc<Face>) -> R<()> {
        let mut deep = 1;
        while let Some(t) = x.next()? {
            match t {
                Tok::Open(_) => deep += 1,
                Tok::Close => deep -= 1,
                Tok::Text(s) if !s.trim().is_empty() => self.write(&s, f)?,
                Tok::Text(_) => {}
            }
            if deep == 0 {
                break;
            }
        }
        Ok(())
    }
    /// Começa o parágrafo, ou acerta o jeito dele quando o `pPr` chega.
    fn begin(&mut self, own: &Block) {
        let id = own.style.clone().unwrap_or(self.normal.clone());
        let (sb, sl, _) = self.style(&id);
        let name = self.styles.get(&id).map_or("", |s| s.name.as_str());
        let named = name.strip_prefix("heading ").and_then(|n| n.parse::<u8>().ok()).unwrap_or(0);
        let head = if named > 0 { named } else { own.outline.or(sb.outline).filter(|o| *o < 9).map_or(0, |o| o + 1) };
        let plain = own.style.is_none() || id == self.normal || (1..=3).contains(&named) || matches!(name, "list paragraph" | "no spacing" | "normal (web)" | "body text" | "header" | "footer" | "footnote text" | "annotation text" | "endnote text");
        if !plain {
            self.lost |= lost::STYLE;
        }
        let mut b = self.base_block.clone();
        b.over(&sb);
        let mut num = b.clone();
        num.over(own);
        let item = num.num.filter(|n| *n > 0).map(|n| (n, num.level.unwrap_or(0)));
        if let Some(l) = item.and_then(|i| self.level(i)) {
            // O recuo da lista vale mais que o do estilo, e menos que o do parágrafo.
            (b.pad, b.first) = (l.pad.or(b.pad), l.first.or(b.first));
        }
        b.over(own);
        let mut l = self.base.clone();
        l.over(&sl);
        let mut end = l.clone();
        if let Some(s) = &own.letters.style {
            end.over(&self.style(s).1);
        }
        end.over(&own.letters);
        let fmt = Fmt {
            side: b.side.unwrap_or_default(),
            head: if head <= 3 { head } else { 0 },
            list: None,
            pad: b.pad.unwrap_or(0),
            end: b.end.unwrap_or(0),
            first: b.first.unwrap_or(0),
            before: b.before.unwrap_or(0),
            after: b.after.unwrap_or(0),
            line: b.line.unwrap_or(Line::Times(240)),
            fresh: b.fresh.unwrap_or(false) || self.cur.owe,
        };
        self.cur.para = Some(Para::new(Arc::new(end.face(&None)), fmt));
        b.style = Some(id);
        (self.cur.block, self.cur.letters, self.cur.item) = (b, l, item);
    }
    fn level(&self, (n, l): (i32, u8)) -> Option<&Level> {
        self.abstracts.get(&self.nums.get(&n)?.0)?.get(l as usize)
    }
    /// O jeito das letras do parágrafo, sem nada de um trecho.
    fn style_of(&self) -> Arc<Face> {
        Arc::new(self.cur.letters.face(&self.link))
    }
    fn open(&mut self) -> R<&mut Para> {
        if self.cur.para.is_none() {
            self.begin(&Block::default());
        }
        if self.cur.broke {
            // Depois de uma quebra de página: se já havia algo, o parágrafo se parte ali.
            self.cur.broke = false;
            let p = self.cur.para.as_mut().ok_or(Why::Broken)?;
            if !p.text.is_empty() || p.fmt.fresh {
                let next = Para::new(p.face.clone(), Fmt { fresh: true, before: 0, ..p.fmt });
                let (item, tight) = (self.cur.item, self.tight());
                let old = std::mem::replace(self.cur.para.as_mut().ok_or(Why::Broken)?, next);
                self.out.push((old, item, tight));
                // A continuação não é outro item da lista.
                self.cur.item = None;
            } else if let Some(p) = &mut self.cur.para {
                p.fmt.fresh = true;
            }
        }
        self.cur.para.as_mut().ok_or(Why::Broken)
    }
    fn tight(&self) -> (Option<String>, bool) {
        (self.cur.block.style.clone(), self.cur.block.tight == Some(true))
    }
    fn close(&mut self) {
        let tight = self.tight();
        if let Some(p) = self.cur.para.take() {
            self.out.push((p, self.cur.item, tight));
        }
        self.out.append(&mut self.cur.after);
        self.cur.item = None;
    }
    fn write(&mut self, s: &str, f: &Arc<Face>) -> R<()> {
        self.size += s.len();
        if self.size > 200 << 20 || self.out.len() > 3_000_000 {
            return Err(Why::Big);
        }
        self.open()?.push(s, f);
        Ok(())
    }
    fn run(&mut self, x: &mut Xml) -> R<()> {
        let mut face = self.style_of();
        while let Some(t) = x.next()? {
            let t = match t {
                Tok::Open(t) => t,
                Tok::Close => break,
                Tok::Text(_) => continue,
            };
            let hidden = self.fields.last().is_some_and(|f| !f.1);
            match &*t.name {
                "w:rPr" => {
                    let own = self.letters(x)?;
                    let mut l = self.cur.letters.clone();
                    if let Some(s) = &own.style {
                        let (_, c, char) = self.style(s);
                        l.over(&c);
                        let name = self.styles.get(s).map_or("", |s| s.name.as_str());
                        if char && !matches!(name, "hyperlink" | "followedhyperlink" | "default paragraph font" | "strong" | "emphasis" | "footnote reference" | "annotation reference" | "endnote reference" | "page number") {
                            self.lost |= lost::STYLE;
                        }
                    }
                    l.over(&own);
                    let f = l.face(&self.link);
                    face = match &self.last {
                        Some(a) if **a == f => a.clone(),
                        _ => Arc::new(f),
                    };
                    self.last = Some(face.clone());
                    continue;
                }
                "w:t" | "m:t" => {
                    let keep = t.get("xml:space") == Some("preserve");
                    let mut s = String::new();
                    while let Some(t) = x.next()? {
                        match t {
                            Tok::Text(p) => s.push_str(&p),
                            Tok::Open(_) => x.skip()?,
                            Tok::Close => break,
                        }
                    }
                    // Texto onde só devia haver instruções: melhor mostrar que esconder.
                    self.lost |= if hidden { lost::FIELD } else { 0 };
                    // Fim de linha dentro do XML é só espaço.
                    let s = s.replace(['\r', '\n'], " ");
                    self.write(if keep { &s } else { s.trim_matches(' ') }, &face)?;
                    continue;
                }
                "w:tab" => self.write("\t", &face)?,
                "w:ptab" => {
                    self.lost |= lost::TABS;
                    self.write("\t", &face)?;
                }
                "w:cr" => self.write("\u{2028}", &face)?,
                "w:br" => match t.get("w:type") {
                    Some("page") => {
                        if self.cur.broke {
                            self.open()?;
                        }
                        self.cur.broke = true;
                    }
                    Some("column") => {
                        self.lost |= lost::SECTION;
                        self.write("\u{2028}", &face)?;
                    }
                    _ => self.write("\u{2028}", &face)?,
                },
                "w:noBreakHyphen" => self.write("\u{2011}", &face)?,
                "w:softHyphen" => self.write("\u{AD}", &face)?,
                "w:sym" => {
                    let c = t.get("w:char").and_then(|c| u32::from_str_radix(c, 16).ok()).and_then(char::from_u32);
                    let f = t.get("w:font").map(|f| Arc::new(Face { font: f.into(), ..(*face).clone() }));
                    if let Some(c) = c {
                        self.write(&c.to_string(), f.as_ref().unwrap_or(&face))?;
                    }
                }
                "w:footnoteReference" | "w:endnoteReference" | "w:commentReference" => {
                    let c = if t.name == "w:commentReference" { "C" } else { "" };
                    self.lost |= if c.is_empty() { lost::FOOT } else { lost::COMMENT };
                    let s = format!("[{c}{}]", t.get("w:id").unwrap_or(""));
                    self.write(&s, &face)?;
                }
                "w:footnoteRef" | "w:endnoteRef" | "w:annotationRef" | "w:separator" | "w:continuationSeparator" | "w:lastRenderedPageBreak" => {}
                "w:fldChar" => match t.get("w:fldCharType") {
                    Some("begin") if self.fields.len() < 100 => self.fields.push((String::new(), false, self.link.clone())),
                    Some("separate") => {
                        if let Some(f) = self.fields.last_mut() {
                            f.1 = true;
                            match target(&f.0) {
                                Some(l) => self.link = Some(l),
                                None => self.lost |= lost::FIELD,
                            }
                        }
                    }
                    Some("end") => {
                        if let Some(f) = self.fields.pop() {
                            if !f.1 {
                                self.lost |= lost::FIELD;
                            }
                            self.link = f.2;
                        }
                    }
                    _ => {}
                },
                "w:instrText" => {
                    while let Some(t) = x.next()? {
                        match t {
                            Tok::Text(p) => {
                                if let Some(f) = self.fields.last_mut().filter(|f| f.0.len() < 10_000) {
                                    f.0.push_str(&p);
                                }
                            }
                            Tok::Open(_) => x.skip()?,
                            Tok::Close => break,
                        }
                    }
                    continue;
                }
                "w:delText" | "w:delInstrText" => self.lost |= lost::CHANGES,
                "w:pgNum" | "w:dayLong" | "w:dayShort" | "w:monthLong" | "w:monthShort" | "w:yearLong" | "w:yearShort" => self.lost |= lost::FIELD,
                n => {
                    let n = n.to_string();
                    self.elem(&n, &t, x)?;
                    continue;
                }
            }
            x.skip()?;
        }
        Ok(())
    }
    fn drawing(&mut self, x: &mut Xml) -> R<()> {
        let (mut w, mut h, mut alt, mut to, mut deep) = (0, 0, String::new(), None, 1);
        let emu = |t: &Tag, k: &str| t.num(k).map_or(0, |v| (v.max(0) / 635) as u32);
        while let Some(t) = x.next()? {
            match t {
                Tok::Open(t) => {
                    deep += 1;
                    match &*t.name {
                        "wp:extent" if w == 0 => (w, h) = (emu(&t, "cx"), emu(&t, "cy")),
                        "wp:anchor" => self.lost |= lost::SHAPE,
                        "wp:docPr" if alt.is_empty() => alt = t.get("descr").unwrap_or("").into(),
                        "a:blip" => {
                            if to.is_none() {
                                to = t.get("r:embed").map(str::to_string);
                            }
                            if t.get("r:link").is_some() {
                                self.lost |= lost::IMAGE;
                            }
                        }
                        "a:srcRect" if t.attrs.iter().any(|a| a.1 != "0" && matches!(&*a.0, "l" | "t" | "r" | "b")) => self.lost |= lost::IMAGE,
                        "a:xfrm" if t.num("rot").unwrap_or(0) != 0 || t.get("flipH").is_some() || t.get("flipV").is_some() => self.lost |= lost::IMAGE,
                        "c:chart" | "wpc:wpc" | "wpg:wgp" | "dgm:relIds" => self.lost |= lost::SHAPE,
                        // Uma caixa de texto: o que está escrito nela aparece depois do parágrafo.
                        "w:txbxContent" => {
                            self.lost |= lost::SHAPE;
                            self.open()?;
                            self.kids(x)?;
                            deep -= 1;
                        }
                        "wps:wsp" => self.lost |= lost::SHAPE,
                        _ => {}
                    }
                }
                Tok::Close => deep -= 1,
                Tok::Text(_) => {}
            }
            if deep == 0 {
                break;
            }
        }
        match to {
            Some(i) => self.image(&i, w, h, alt),
            None => Ok(()),
        }
    }
    fn image(&mut self, id: &str, w: u32, h: u32, alt: String) -> R<()> {
        let Some((to, false)) = self.rels.get(id).cloned() else {
            self.lost |= lost::IMAGE;
            return Ok(());
        };
        if !self.pics.contains_key(&to) {
            let b = self.zip.read(&to)?;
            let odd = b.as_ref().is_some_and(|b| b.starts_with(b"GIF"));
            let p = b.and_then(|b| picture(b, 0, 0, String::new()));
            self.lost |= if odd { lost::IMAGE } else { 0 };
            self.pics.insert(to.clone(), p.map(|p| (p.data, p.w, p.h)));
        }
        let Some((data, pw, ph)) = self.pics[&to].clone() else {
            self.lost |= lost::IMAGE;
            return Ok(());
        };
        let jpeg = data.starts_with(&[0xff, 0xd8]);
        let (w, h) = if w == 0 || h == 0 { (pw, ph) } else { (w.clamp(15, 31680), h.clamp(15, 31680)) };
        let f = self.style_of();
        self.open()?.push_pic(Arc::new(Pic { data, jpeg, w, h, alt }), &f);
        Ok(())
    }
    /// Dá os números de verdade às listas e junta tudo.
    fn finish(mut self, about: Vec<(String, Vec<u8>)>) -> R<(Text, u32)> {
        // Parágrafos do mesmo estilo que pedem para ficar juntos.
        for i in 1..self.out.len() {
            let same = self.out[i].2 .0 == self.out[i - 1].2 .0;
            if same && self.out[i].2 .1 {
                self.out[i].0.fmt.before = 0;
            }
            if same && self.out[i - 1].2 .1 {
                self.out[i - 1].0.fmt.after = 0;
            }
        }
        let mut now: HashMap<i32, [Option<u32>; 9]> = HashMap::new();
        let mut begun = std::collections::HashSet::new();
        let mut count = Count::default();
        let out = std::mem::take(&mut self.out);
        let mut paras = Vec::with_capacity(out.len());
        for (mut p, item, _) in out {
            if let Some((l, i, abs)) = item.and_then(|i| Some((self.level(i)?.clone(), i, self.nums.get(&i.0)?))) {
                let at = i.1 as usize;
                let c = now.entry(abs.0).or_default();
                if begun.insert(i.0) {
                    for (lv, s) in &abs.1 {
                        c[*lv as usize] = (*s as u32).checked_sub(1);
                        if *s == 0 {
                            c[*lv as usize] = None;
                        }
                    }
                }
                let n = match c[at] {
                    Some(n) => n + 1,
                    None => abs.1.get(&i.1).copied().unwrap_or(l.start) as u32,
                };
                c[at] = Some(n);
                c[at + 1..].fill(None);
                if l.odd {
                    self.lost |= lost::LIST;
                }
                let mut list = List { mark: l.mark, level: i.1, close: l.close, start: None };
                p.fmt.list = Some(list);
                // Só guarda o número quando a conta simples daria outro.
                if l.mark != Mark::Dot && count.clone().next(&p.fmt) != n {
                    list.start = Some(n.min(65_000) as u16);
                    p.fmt.list = Some(list);
                }
            }
            count.next(&p.fmt);
            paras.push(Arc::new(p));
        }
        if paras.is_empty() {
            paras.push(Arc::new(Para::new(Arc::new(self.base.face(&None)), Fmt::default())));
        }
        // Uma quebra de página no fim de tudo: a página nova fica vazia.
        if self.cur.broke {
            let p = &paras[paras.len() - 1];
            paras.push(Arc::new(Para::new(p.face.clone(), Fmt { fresh: true, ..Fmt::default() })));
        }
        Ok((Text { paras, paper: self.paper.unwrap_or_default(), base: Arc::new(self.base.face(&None)), about }, self.lost))
    }
}
/// O endereço de um campo de link: `HYPERLINK "https://…"`.
pub fn target(s: &str) -> Option<Arc<str>> {
    let s = s.trim().strip_prefix("HYPERLINK")?.trim();
    let (s, place) = s.strip_prefix("\\l").map_or((s, false), |s| (s.trim(), true));
    let to = s.strip_prefix('"')?.split('"').next()?;
    (!to.is_empty()).then(|| if place { format!("#{to}").into() } else { to.into() })
}
/// `../media/a.png` a partir de `word/`.
fn inside(dir: &str, to: &str) -> String {
    let mut v: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for p in to.split('/') {
        match p {
            ".." => {
                v.pop();
            }
            "" | "." => {}
            p => v.push(p),
        }
    }
    v.join("/")
}

// ---- gravar ----------------------------------------------------------------------------------

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

/// Uma lista do jeito que o Word conta: o que já se usou dela.
#[derive(Default)]
struct Num {
    levels: [Option<(Mark, bool, u32)>; 9],
    now: [Option<u32>; 9],
}
#[derive(Default)]
struct Wr {
    rels: String,
    n: usize,
    links: HashMap<Arc<str>, usize>,
    pics: HashMap<usize, usize>,
    media: Vec<(String, Vec<u8>, bool)>,
    nums: Vec<Num>,
    drawn: usize,
}
/// Quanto o título já diz sozinho, no estilo dele.
pub fn heading(base: &Face, head: u8) -> Face {
    match head {
        1..=3 => Face { size: [40, 32, 26][head as usize - 1], bold: true, ..base.clone() },
        _ => base.clone(),
    }
}
fn letters(f: &Face, base: &Face) -> String {
    let mut o = String::new();
    if f.font != base.font {
        let n = safe(&f.font);
        let _ = write!(o, "<w:rFonts w:ascii=\"{n}\" w:hAnsi=\"{n}\" w:cs=\"{n}\" w:eastAsia=\"{n}\"/>");
    }
    for (a, b, n) in [(f.bold, base.bold, "b"), (f.italic, base.italic, "i"), (f.strike, base.strike, "strike")] {
        if a != b {
            let _ = write!(o, "<w:{n}{}/>", if a { "" } else { " w:val=\"0\"" });
        }
    }
    if f.color != base.color {
        let _ = match f.color {
            Some(c) => write!(o, "<w:color w:val=\"{c:06X}\"/>"),
            None => write!(o, "<w:color w:val=\"auto\"/>"),
        };
    }
    if f.size != base.size {
        let _ = write!(o, "<w:sz w:val=\"{0}\"/><w:szCs w:val=\"{0}\"/>", f.size);
    }
    let pen = f.mark.and_then(|m| PENS.iter().find(|p| p.1 == m));
    if let Some(p) = pen {
        let _ = write!(o, "<w:highlight w:val=\"{}\"/>", p.0);
    }
    if f.under != base.under {
        o.push_str(if f.under { "<w:u w:val=\"single\"/>" } else { "<w:u w:val=\"none\"/>" });
    }
    if let (Some(m), None) = (f.mark, pen) {
        let _ = write!(o, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{m:06X}\"/>");
    }
    if o.is_empty() { o } else { format!("<w:rPr>{o}</w:rPr>") }
}
impl Wr {
    fn rel(&mut self, kind: &str, to: &str, out: bool) -> usize {
        self.n += 1;
        let _ = write!(self.rels, "<Relationship Id=\"rId{}\" Type=\"{REL}/{kind}\" Target=\"{}\"{}/>", self.n, safe(to), if out { " TargetMode=\"External\"" } else { "" });
        self.n
    }
    /// A lista em que este item sai com o número `n`; se nenhuma serve, começa outra.
    fn num(&mut self, l: &List, n: u32, go: bool) -> usize {
        let at = l.level.min(8) as usize;
        let own = (l.mark, l.close);
        let fits = |c: &Num| match (&c.levels[at], c.now[at]) {
            (None, _) => true,
            (Some(x), now) => (x.0, x.1) == own && (l.mark == Mark::Dot || now.map_or(x.2, |v| v + 1) == n),
        };
        if !go || !self.nums.last().is_some_and(fits) {
            self.nums.push(Num::default());
        }
        let i = self.nums.len() - 1;
        let c = &mut self.nums[i];
        c.levels[at].get_or_insert((l.mark, l.close, n));
        c.now[at] = Some(n);
        c.now[at + 1..].fill(None);
        i + 1
    }
    fn para(&mut self, o: &mut String, p: &Para, num: Option<(usize, u8)>, base: &Face) {
        let f = &p.fmt;
        let mut q = String::new();
        let head = f.head.min(3);
        if head > 0 {
            let _ = write!(q, "<w:pStyle w:val=\"Heading{head}\"/>");
        } else if num.is_some() {
            q.push_str("<w:pStyle w:val=\"ListParagraph\"/>");
        }
        if f.fresh {
            q.push_str("<w:pageBreakBefore/>");
        }
        if let Some((n, l)) = num {
            let _ = write!(q, "<w:numPr><w:ilvl w:val=\"{l}\"/><w:numId w:val=\"{n}\"/></w:numPr>");
        }
        let line = match f.line {
            Line::Times(240) => String::new(),
            Line::Times(n) => format!(" w:line=\"{n}\" w:lineRule=\"auto\""),
            Line::Exact(n) => format!(" w:line=\"{n}\" w:lineRule=\"exact\""),
            Line::Least(n) => format!(" w:line=\"{n}\" w:lineRule=\"atLeast\""),
        };
        if f.before > 0 || f.after > 0 || !line.is_empty() {
            let _ = write!(q, "<w:spacing w:before=\"{}\" w:after=\"{}\"{line}/>", f.before, f.after);
        }
        if num.is_some() || f.pad != 0 || f.end != 0 || f.first != 0 {
            let _ = write!(q, "<w:ind w:left=\"{}\" w:right=\"{}\" w:{}=\"{}\"/>", f.pad, f.end, if f.first < 0 { "hanging" } else { "firstLine" }, f.first.abs());
        }
        match f.side {
            Side::Left => {}
            Side::Center => q.push_str("<w:jc w:val=\"center\"/>"),
            Side::Right => q.push_str("<w:jc w:val=\"right\"/>"),
            Side::Both => q.push_str("<w:jc w:val=\"both\"/>"),
        }
        let base = heading(base, head);
        q.push_str(&letters(&p.face, &base));
        o.push_str("<w:p>");
        if !q.is_empty() {
            let _ = write!(o, "<w:pPr>{q}</w:pPr>");
        }
        let mut link: Option<Arc<str>> = None;
        for (a, b, face) in p.spans() {
            if face.link != link {
                if link.is_some() {
                    o.push_str("</w:hyperlink>");
                }
                link = face.link.clone();
                match &link {
                    Some(l) if l.starts_with('#') => {
                        let _ = write!(o, "<w:hyperlink w:anchor=\"{}\">", safe(&l[1..]));
                    }
                    Some(l) => {
                        let i = match self.links.get(l) {
                            Some(i) => *i,
                            None => {
                                let i = self.rel("hyperlink", l, true);
                                self.links.insert(l.clone(), i);
                                i
                            }
                        };
                        let _ = write!(o, "<w:hyperlink r:id=\"rId{i}\">");
                    }
                    None => {}
                }
            }
            let look = letters(face, &base);
            if let Some(pic) = &face.pic {
                (0..(b - a) / PIC.len_utf8()).for_each(|_| self.pic(o, pic, &look));
                continue;
            }
            let _ = write!(o, "<w:r>{look}");
            let mut part = String::new();
            let flush = |o: &mut String, s: &mut String| {
                if !s.is_empty() {
                    let _ = write!(o, "<w:t xml:space=\"preserve\">{}</w:t>", safe(s));
                    s.clear();
                }
            };
            for c in p.text[a..b].chars() {
                match c {
                    '\t' | TURN => {
                        flush(o, &mut part);
                        o.push_str(if c == '\t' { "<w:tab/>" } else { "<w:br/>" });
                    }
                    c => part.push(c),
                }
            }
            flush(o, &mut part);
            o.push_str("</w:r>");
        }
        if link.is_some() {
            o.push_str("</w:hyperlink>");
        }
        o.push_str("</w:p>");
    }
    fn pic(&mut self, o: &mut String, p: &Pic, look: &str) {
        // A mesma imagem várias vezes entra uma vez só.
        let key = Arc::as_ptr(&p.data) as usize;
        let i = match self.pics.get(&key) {
            Some(i) => *i,
            None => {
                let name = format!("media/image{}.{}", self.pics.len() + 1, if p.jpeg { "jpeg" } else { "png" });
                let i = self.rel("image", &name, false);
                self.media.push((format!("word/{name}"), p.data.to_vec(), true));
                self.pics.insert(key, i);
                i
            }
        };
        self.drawn += 1;
        let (n, cx, cy, alt) = (self.drawn, p.w as u64 * 635, p.h as u64 * 635, safe(&p.alt));
        let _ = write!(o, "<w:r>{look}<w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{n}\" name=\"Imagem {n}\" descr=\"{alt}\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"Imagem {n}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"rId{i}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>");
    }
    fn numbering(&self) -> String {
        let mut o = format!("{HEAD}<w:numbering xmlns:w=\"{W}\">");
        for (i, n) in self.nums.iter().enumerate() {
            let _ = write!(o, "<w:abstractNum w:abstractNumId=\"{i}\"><w:multiLevelType w:val=\"hybridMultilevel\"/>");
            for l in 0..9 {
                let first = n.levels.iter().flatten().next().copied().unwrap_or((Mark::Dot, false, 1));
                let (m, close, start) = n.levels[l].unwrap_or((first.0, first.1, 1));
                let name = MARKS.iter().find(|x| x.1 == m).map_or("decimal", |x| x.0);
                let sign = match m {
                    Mark::Dot => label(&List { mark: m, level: l as u8, close, start: None }, 0),
                    _ => format!("%{}{}", l + 1, if close { ")" } else { "." }),
                };
                let _ = write!(o, "<w:lvl w:ilvl=\"{l}\"><w:start w:val=\"{start}\"/><w:numFmt w:val=\"{name}\"/><w:lvlText w:val=\"{sign}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{}\" w:hanging=\"360\"/></w:pPr></w:lvl>", 720 * (l + 1));
            }
            o.push_str("</w:abstractNum>");
        }
        for i in 0..self.nums.len() {
            let _ = write!(o, "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"{i}\"/></w:num>", i + 1);
        }
        o + "</w:numbering>"
    }
}
fn styles(base: &Face) -> String {
    let look = letters(&Face { mark: None, link: None, pic: None, ..base.clone() }, &Face { font: "".into(), size: 0, ..Face::default() });
    let mut o = format!("{HEAD}<w:styles xmlns:w=\"{W}\"><w:docDefaults><w:rPrDefault>{look}</w:rPrDefault><w:pPrDefault/></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>");
    for h in 1..=3 {
        let _ = write!(o, "<w:style w:type=\"paragraph\" w:styleId=\"Heading{h}\"><w:name w:val=\"heading {h}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:keepNext/><w:outlineLvl w:val=\"{}\"/></w:pPr>{}</w:style>", h - 1, letters(&heading(base, h), base));
    }
    o + "<w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\"><w:name w:val=\"List Paragraph\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/></w:style></w:styles>"
}
pub fn write(t: &Text) -> Option<Vec<u8>> {
    let mut w = Wr::default();
    w.rel("styles", "styles.xml", false);
    w.rel("numbering", "numbering.xml", false);
    w.rel("settings", "settings.xml", false);
    let mut o = format!("{HEAD}<w:document xmlns:w=\"{W}\" xmlns:r=\"{REL}\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\"><w:body>");
    let mut c = Count::default();
    let mut go = false;
    for p in &t.paras {
        let n = c.next(&p.fmt);
        let num = p.fmt.list.map(|l| (w.num(&l, n, go), l.level.min(8)));
        go = num.is_some();
        w.para(&mut o, p, num, &t.base);
    }
    let q = t.paper;
    let _ = write!(o, "<w:sectPr><w:pgSz w:w=\"{}\" w:h=\"{}\"{}/><w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>", q.w, q.h, if q.w > q.h { " w:orient=\"landscape\"" } else { "" }, q.t, q.r, q.b, q.l);
    let mut types = format!("{HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>");
    for (p, k) in [("document", "document.main"), ("styles", "styles"), ("numbering", "numbering"), ("settings", "settings")] {
        let _ = write!(types, "<Override PartName=\"/word/{p}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.{k}+xml\"/>");
    }
    const PACK: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    let mut top = format!("{HEAD}<Relationships xmlns=\"{PACK}\"><Relationship Id=\"rId1\" Type=\"{REL}/officeDocument\" Target=\"word/document.xml\"/>");
    let mut about = vec![];
    for (i, (name, data)) in t.about.iter().enumerate() {
        let (kind, link) = match name.as_str() {
            "docProps/core.xml" => ("application/vnd.openxmlformats-package.core-properties+xml", "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties".to_string()),
            "docProps/app.xml" => ("application/vnd.openxmlformats-officedocument.extended-properties+xml", format!("{REL}/extended-properties")),
            "docProps/custom.xml" => ("application/vnd.openxmlformats-officedocument.custom-properties+xml", format!("{REL}/custom-properties")),
            _ => continue,
        };
        let _ = write!(types, "<Override PartName=\"/{name}\" ContentType=\"{kind}\"/>");
        let _ = write!(top, "<Relationship Id=\"rId{}\" Type=\"{link}\" Target=\"{name}\"/>", i + 2);
        about.push((name.clone(), data.clone(), false));
    }
    let settings = format!("{HEAD}<w:settings xmlns:w=\"{W}\"><w:defaultTabStop w:val=\"720\"/><w:compat><w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat></w:settings>");
    let mut all = vec![
        ("[Content_Types].xml".to_string(), (types + "</Types>").into_bytes(), false),
        ("_rels/.rels".into(), (top + "</Relationships>").into_bytes(), false),
        ("word/document.xml".into(), o.into_bytes(), false),
        ("word/_rels/document.xml.rels".into(), format!("{HEAD}<Relationships xmlns=\"{PACK}\">{}</Relationships>", w.rels).into_bytes(), false),
        ("word/styles.xml".into(), styles(&t.base).into_bytes(), false),
        ("word/numbering.xml".into(), w.numbering().into_bytes(), false),
        ("word/settings.xml".into(), settings.into_bytes(), false),
    ];
    all.extend(about);
    all.append(&mut w.media);
    pack::write(&all)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn doc(body: &str, more: &[(&str, &str)]) -> Vec<u8> {
        let t = "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>";
        let r = format!("<Relationships xmlns=\"x\"><Relationship Id=\"rId1\" Type=\"{REL}/officeDocument\" Target=\"word/document.xml\"/></Relationships>");
        let d = format!("<w:document xmlns:w=\"{W}\" xmlns:r=\"{REL}\"><w:body>{body}</w:body></w:document>");
        let mut v = vec![("[Content_Types].xml".to_string(), t.as_bytes().to_vec(), false), ("_rels/.rels".into(), r.into_bytes(), false), ("word/document.xml".into(), d.into_bytes(), false)];
        v.extend(more.iter().map(|m| (m.0.to_string(), m.1.as_bytes().to_vec(), false)));
        pack::write(&v).unwrap()
    }
    fn all(b: &[u8]) -> (Vec<String>, Text, u32) {
        let (t, l) = read(b).unwrap();
        t.paras.iter().for_each(|p| p.sound());
        (t.paras.iter().map(|p| p.text.clone()).collect(), t, l)
    }
    #[test]
    fn estilos_e_campos() {
        let styles = format!("<w:styles xmlns:w=\"{W}\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Arial\"/><w:sz w:val=\"24\"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:styleId=\"T1\"><w:name w:val=\"heading 1\"/><w:rPr><w:b/><w:sz w:val=\"40\"/></w:rPr></w:style></w:styles>");
        let rels = format!("<Relationships xmlns=\"x\"><Relationship Id=\"a\" Type=\"{REL}/styles\" Target=\"styles.xml\"/></Relationships>");
        let b = doc("<w:p><w:pPr><w:pStyle w:val=\"T1\"/></w:pPr><w:r><w:t>Nome</w:t></w:r></w:p><w:p><w:pPr><w:jc w:val=\"both\"/></w:pPr><w:r><w:rPr><w:i/><w:color w:val=\"C00000\"/></w:rPr><w:t xml:space=\"preserve\">um </w:t></w:r><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText>HYPERLINK \"https://exemplo.com\"</w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>aqui</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>", &[("word/_rels/document.xml.rels", &rels), ("word/styles.xml", &styles)]);
        let (v, t, l) = all(&b);
        assert_eq!((v, l), (vec!["Nome".to_string(), "um aqui".into()], 0));
        let f = &t.paras[0].runs[0].face;
        assert_eq!((t.paras[0].fmt.head, f.size, f.bold, &*f.font), (1, 40, true, "Arial"));
        let r = &t.paras[1].runs;
        assert!(t.paras[1].fmt.side == Side::Both && r[0].face.italic && r[0].face.color == Some(0xC00000) && r[1].face.link.as_deref() == Some("https://exemplo.com"));
    }
    #[test]
    fn o_que_se_perde_aparece() {
        let rels = format!("<Relationships xmlns=\"x\"><Relationship Id=\"h\" Type=\"{REL}/header\" Target=\"header1.xml\"/><Relationship Id=\"c\" Type=\"{REL}/comments\" Target=\"comments.xml\"/></Relationships>");
        let head = format!("<w:hdr xmlns:w=\"{W}\"><w:p><w:r><w:t>topo</w:t></w:r></w:p></w:hdr>");
        let note = format!("<w:comments xmlns:w=\"{W}\"><w:comment w:id=\"0\"><w:p><w:r><w:t>dito</w:t></w:r></w:p></w:comment></w:comments>");
        let b = doc("<w:tbl><w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:t>x</w:t><w:commentReference w:id=\"0\"/></w:r><w:del><w:r><w:delText>foi</w:delText></w:r></w:del><w:ins><w:r><w:t>y</w:t></w:r></w:ins></w:p><w:sectPr><w:headerReference r:id=\"h\"/></w:sectPr>", &[("word/_rels/document.xml.rels", &rels), ("word/header1.xml", &head), ("word/comments.xml", &note)]);
        let (v, _, l) = all(&b);
        for (bit, n) in [(lost::TABLE, "tabela"), (lost::HEADER, "cabeçalho"), (lost::COMMENT, "comentário"), (lost::CHANGES, "alteração")] {
            assert!(l & bit > 0, "{n}");
        }
        assert!(v[..3] == ["a", "b", "x[C0]y"] && v.iter().any(|s| s == "topo") && v.iter().any(|s| s.ends_with("dito")), "{v:?}");
    }
    #[test]
    fn fundo_ou_com_entidades() {
        let deep = "<w:sdt><w:sdtContent>".repeat(5_000);
        assert!(read(&doc(&deep, &[])).is_err());
        let b = pack::write(&[("_rels/.rels".into(), format!("<Relationships><Relationship Id=\"r\" Type=\"{REL}/officeDocument\" Target=\"d.xml\"/></Relationships>").into_bytes(), false), ("d.xml".into(), b"<!DOCTYPE a [<!ENTITY b SYSTEM \"file:///c:/x\">]><a>&b;</a>".to_vec(), false)]).unwrap();
        assert!(read(&b).is_err());
    }
}
