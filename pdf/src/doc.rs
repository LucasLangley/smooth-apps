//! O arquivo PDF por dentro: objetos, tabelas e páginas. O desenho das páginas é do Windows; isto
//! serve para achar o texto e para guardar marcas. O arquivo vem de fora, então nada aqui confia
//! no que está escrito: todo lugar é conferido e toda volta tem fim.
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Obj {
    Null,
    Bool(bool),
    Num(f64),
    Str(Vec<u8>),
    Name(String),
    Arr(Vec<Obj>),
    Dict(Dict),
    /// O dicionário e onde começam os dados no arquivo.
    Stream(Dict, usize),
    Ref(u32),
    /// Uma palavra solta: um comando, ou `obj`, `endobj`…
    Word(String),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dict(pub Vec<(String, Obj)>);
impl Dict {
    pub fn get(&self, k: &str) -> &Obj {
        self.0.iter().rev().find(|x| x.0 == k).map_or(&Obj::Null, |x| &x.1)
    }
    pub fn set(&mut self, k: &str, v: Obj) {
        self.0.retain(|x| x.0 != k);
        self.0.push((k.into(), v));
    }
}
impl Obj {
    pub fn num(&self) -> Option<f64> {
        if let Obj::Num(n) = self { Some(*n) } else { None }
    }
    pub fn name(&self) -> &str {
        if let Obj::Name(n) = self { n } else { "" }
    }
    pub fn dict(&self) -> Option<&Dict> {
        match self {
            Obj::Dict(d) | Obj::Stream(d, _) => Some(d),
            _ => None,
        }
    }
    pub fn arr(&self) -> &[Obj] {
        if let Obj::Arr(v) = self { v } else { &[] }
    }
    pub fn write(&self, o: &mut Vec<u8>) {
        match self {
            Obj::Null => o.extend(b"null"),
            Obj::Bool(b) => o.extend(if *b { &b"true"[..] } else { b"false" }),
            Obj::Num(n) if n.fract() == 0.0 && n.abs() < 1e15 => o.extend(format!("{}", *n as i64).bytes()),
            Obj::Num(n) => o.extend(format!("{n:.4}").bytes()),
            Obj::Str(s) => {
                o.push(b'<');
                s.iter().for_each(|b| o.extend(format!("{b:02X}").bytes()));
                o.push(b'>');
            }
            Obj::Name(n) => {
                o.push(b'/');
                for b in n.chars().map(|c| c as u32 as u8) {
                    if b.is_ascii_graphic() && !DELIM.contains(&b) && b != b'#' { o.push(b) } else { o.extend(format!("#{b:02X}").bytes()) }
                }
            }
            Obj::Arr(v) => {
                o.push(b'[');
                for (i, x) in v.iter().enumerate() {
                    if i > 0 {
                        o.push(b' ');
                    }
                    x.write(o);
                }
                o.push(b']');
            }
            Obj::Dict(d) | Obj::Stream(d, _) => {
                o.extend(b"<<");
                for (k, v) in &d.0 {
                    Obj::Name(k.clone()).write(o);
                    o.push(b' ');
                    v.write(o);
                }
                o.extend(b">>");
            }
            Obj::Ref(n) => o.extend(format!("{n} 0 R").bytes()),
            Obj::Word(w) => o.extend(w.bytes()),
        }
    }
}

const DELIM: &[u8] = b"()<>[]{}/%";
fn blank(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}
/// Lê objetos de um trecho de bytes.
pub struct Lexer<'a> {
    pub b: &'a [u8],
    pub at: usize,
    /// Num fluxo de comandos não há referências, e "1 0 R" seria outra coisa.
    pub refs: bool,
}
impl<'a> Lexer<'a> {
    pub fn new(b: &'a [u8], at: usize, refs: bool) -> Lexer<'a> {
        Lexer { b, at, refs }
    }
    fn peek(&self) -> Option<u8> {
        self.b.get(self.at).copied()
    }
    pub fn skip(&mut self) {
        while let Some(c) = self.peek() {
            if c == b'%' {
                while self.peek().is_some_and(|c| c != 10 && c != 13) {
                    self.at += 1;
                }
            } else if blank(c) {
                self.at += 1;
            } else {
                break;
            }
        }
    }
    pub fn next(&mut self) -> Option<Obj> {
        self.one(0)
    }
    fn one(&mut self, deep: usize) -> Option<Obj> {
        self.skip();
        let c = self.peek()?;
        if deep > 64 {
            return None;
        }
        match c {
            b'/' => {
                self.at += 1;
                Some(Obj::Name(self.label()))
            }
            b'(' => Some(Obj::Str(self.string())),
            b'<' if self.b.get(self.at + 1) == Some(&b'<') => {
                self.at += 2;
                let mut d = vec![];
                loop {
                    self.skip();
                    match self.peek()? {
                        b'>' => {
                            self.at = (self.at + 2).min(self.b.len());
                            return Some(Obj::Dict(Dict(d)));
                        }
                        b'/' => {
                            self.at += 1;
                            let k = self.label();
                            self.skip();
                            if self.peek() == Some(b'>') {
                                continue;
                            }
                            d.push((k, self.one(deep + 1)?));
                        }
                        // Lixo no meio: passa por cima.
                        _ => {
                            self.one(deep + 1)?;
                        }
                    }
                }
            }
            b'<' => {
                self.at += 1;
                let mut v = vec![];
                let mut half = None;
                while let Some(c) = self.peek() {
                    self.at += 1;
                    if c == b'>' {
                        break;
                    }
                    if let Some(n) = (c as char).to_digit(16) {
                        match half.take() {
                            None => half = Some(n),
                            Some(h) => v.push((h * 16 + n) as u8),
                        }
                    }
                }
                v.extend(half.map(|h| (h * 16) as u8));
                Some(Obj::Str(v))
            }
            b'[' => {
                self.at += 1;
                let mut v = vec![];
                loop {
                    self.skip();
                    if self.peek()? == b']' {
                        self.at += 1;
                        return Some(Obj::Arr(v));
                    }
                    v.push(self.one(deep + 1)?);
                }
            }
            b')' | b'>' | b']' | b'{' | b'}' => {
                self.at += 1;
                Some(Obj::Word((c as char).to_string()))
            }
            b'0'..=b'9' | b'+' | b'-' | b'.' => {
                let from = self.at;
                let n = self.number();
                if self.refs && n >= 0.0 && n.fract() == 0.0 && self.b[from].is_ascii_digit() {
                    let keep = self.at;
                    self.skip();
                    if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        self.number();
                        self.skip();
                        if self.peek() == Some(b'R') && self.b.get(self.at + 1).is_none_or(|c| blank(*c) || DELIM.contains(c)) {
                            self.at += 1;
                            return Some(Obj::Ref(n as u32));
                        }
                    }
                    self.at = keep;
                }
                Some(Obj::Num(n))
            }
            _ => {
                let from = self.at;
                while self.peek().is_some_and(|c| !blank(c) && !DELIM.contains(&c)) {
                    self.at += 1;
                }
                Some(match &self.b[from..self.at] {
                    b"true" => Obj::Bool(true),
                    b"false" => Obj::Bool(false),
                    b"null" => Obj::Null,
                    w => Obj::Word(w.iter().map(|b| *b as char).collect()),
                })
            }
        }
    }
    fn number(&mut self) -> f64 {
        let (mut v, mut neg, mut frac) = (0.0f64, false, 0.0f64);
        while let Some(c) = self.peek() {
            match c {
                b'-' => neg = true,
                b'+' => {}
                b'.' if frac == 0.0 => frac = 1.0,
                b'0'..=b'9' => {
                    let d = (c - b'0') as f64;
                    if frac > 0.0 {
                        frac /= 10.0;
                        v += d * frac;
                    } else {
                        v = v * 10.0 + d;
                    }
                }
                _ => break,
            }
            self.at += 1;
        }
        if neg { -v } else { v }
    }
    fn label(&mut self) -> String {
        let mut s = String::new();
        while let Some(c) = self.peek().filter(|c| !blank(*c) && !DELIM.contains(c)) {
            self.at += 1;
            let hex = |i: usize| self.b.get(self.at + i).and_then(|c| (*c as char).to_digit(16));
            match (c, hex(0), hex(1)) {
                (b'#', Some(a), Some(b)) => {
                    s.push((a * 16 + b) as u8 as char);
                    self.at += 2;
                }
                _ => s.push(c as char),
            }
        }
        s
    }
    fn string(&mut self) -> Vec<u8> {
        self.at += 1;
        let (mut v, mut deep) = (vec![], 1);
        while let Some(c) = self.peek() {
            self.at += 1;
            match c {
                b'(' => deep += 1,
                b')' => {
                    deep -= 1;
                    if deep == 0 {
                        break;
                    }
                }
                b'\\' => {
                    let Some(e) = self.peek() else { break };
                    self.at += 1;
                    match e {
                        b'n' => v.push(10),
                        b'r' => v.push(13),
                        b't' => v.push(9),
                        b'b' => v.push(8),
                        b'f' => v.push(12),
                        b'0'..=b'7' => {
                            let mut n = (e - b'0') as u32;
                            for _ in 0..2 {
                                match self.peek() {
                                    Some(d @ b'0'..=b'7') => {
                                        n = n * 8 + (d - b'0') as u32;
                                        self.at += 1;
                                    }
                                    _ => break,
                                }
                            }
                            v.push(n as u8);
                        }
                        13 => {
                            if self.peek() == Some(10) {
                                self.at += 1;
                            }
                        }
                        10 => {}
                        e => v.push(e),
                    }
                    continue;
                }
                _ => {}
            }
            v.push(c);
        }
        v
    }
}
fn find(b: &[u8], what: &[u8], from: usize) -> Option<usize> {
    b.get(from..)?.windows(what.len()).position(|w| w == what).map(|i| i + from)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    At(usize),
    /// Dentro de um pacote de objetos.
    In(u32, u32),
}
pub struct File {
    pub data: Arc<Vec<u8>>,
    places: HashMap<u32, Place>,
    pub trailer: Dict,
    /// Onde começa a última tabela, e se ela é do jeito novo.
    pub last: Option<(usize, bool)>,
    seen: RefCell<HashMap<u32, Rc<Obj>>>,
    packs: RefCell<HashMap<u32, Rc<Pack>>>,
}
/// Um pacote de objetos aberto: os dados, onde eles começam, e o número e o lugar de cada um.
type Pack = (Vec<u8>, usize, Vec<(u32, usize)>);
#[derive(Clone, Debug)]
pub struct Page {
    pub id: u32,
    pub dict: Dict,
    pub res: Obj,
    /// O que se vê: esquerda, embaixo, direita, em cima.
    pub crop: [f64; 4],
    /// Quantos quartos de volta, no sentido do relógio.
    pub turn: u8,
}
const BIG: usize = 128 << 20;

impl File {
    pub fn open(data: impl Into<Arc<Vec<u8>>>) -> File {
        let mut f = File { data: data.into(), places: HashMap::new(), trailer: Dict::default(), last: None, seen: Default::default(), packs: Default::default() };
        f.tables();
        if f.pages().is_empty() {
            // A tabela está errada ou falta: acha os objetos um por um.
            f.rebuild();
            f.last = None;
        }
        f
    }
    pub fn locked(&self) -> bool {
        !matches!(self.trailer.get("Encrypt"), Obj::Null)
    }
    fn tables(&mut self) -> Option<()> {
        let tail = self.data.len().saturating_sub(2048);
        let at = (tail..self.data.len()).rev().find(|i| self.data[*i..].starts_with(b"startxref"))?;
        let mut next = Lexer::new(&self.data, at + 9, false).next()?.num().map(|n| n as usize);
        let mut been = HashSet::new();
        while let Some(at) = next.take().filter(|a| *a < self.data.len()) {
            if !been.insert(at) || been.len() > 4096 {
                break;
            }
            let mut l = Lexer::new(&self.data, at, true);
            l.skip();
            let old = self.data[l.at..].starts_with(b"xref");
            let d = if old { self.table(l.at + 4)? } else { self.stream_table(at)? };
            if self.last.is_none() {
                self.last = Some((at, !old));
                self.trailer = d.clone();
            } else {
                for (k, v) in &d.0 {
                    if matches!(self.trailer.get(k), Obj::Null) {
                        self.trailer.set(k, v.clone());
                    }
                }
            }
            if let Some(n) = d.get("XRefStm").num().filter(|_| old) {
                self.stream_table(n as usize);
            }
            next = d.get("Prev").num().map(|n| n as usize);
        }
        Some(())
    }
    fn table(&mut self, at: usize) -> Option<Dict> {
        let data = std::mem::take(&mut self.data);
        let mut l = Lexer::new(&data, at, false);
        let r = loop {
            match l.next() {
                Some(Obj::Num(first)) => {
                    let Some(n) = l.next().and_then(|o| o.num()) else { break None };
                    for i in 0..n as u32 {
                        let (Some(o), Some(_), Some(Obj::Word(w))) = (l.next().and_then(|o| o.num()), l.next(), l.next()) else { break };
                        if w == "n" && o > 0.0 {
                            self.places.entry(first as u32 + i).or_insert(Place::At(o as usize));
                        }
                    }
                }
                Some(Obj::Word(w)) if w == "trailer" => {
                    l.refs = true;
                    break match l.next() {
                        Some(Obj::Dict(d)) => Some(d),
                        _ => None,
                    };
                }
                _ => break None,
            }
        };
        self.data = data;
        r
    }
    fn stream_table(&mut self, at: usize) -> Option<Dict> {
        let (_, Obj::Stream(d, s)) = self.object(at)? else { return None };
        let b = self.unpack(&d, s)?;
        let w: Vec<usize> = d.get("W").arr().iter().filter_map(|n| n.num()).map(|n| (n as usize).min(8)).collect();
        if w.len() < 3 {
            return None;
        }
        let long: usize = w.iter().sum();
        let mut index: Vec<u32> = d.get("Index").arr().iter().filter_map(|n| n.num()).map(|n| n as u32).collect();
        if index.is_empty() {
            index = vec![0, d.get("Size").num()? as u32];
        }
        let mut rows = b.chunks_exact(long.max(1));
        for p in index.chunks_exact(2) {
            for i in 0..p[1] {
                let Some(r) = rows.next() else { return Some(d) };
                let n = |a: usize, n: usize| r[a..a + n].iter().fold(0u64, |v, b| v << 8 | *b as u64);
                let kind = if w[0] == 0 { 1 } else { n(0, w[0]) };
                let (a, b) = (n(w[0], w[1]), n(w[0] + w[1], w[2]));
                let place = match kind {
                    1 => Place::At(a as usize),
                    2 => Place::In(a as u32, b as u32),
                    _ => continue,
                };
                self.places.entry(p[0].saturating_add(i)).or_insert(place);
            }
        }
        Some(d)
    }
    fn rebuild(&mut self) {
        self.places.clear();
        self.seen.take();
        self.packs.take();
        let d = &self.data;
        let mut trailer = self.trailer.clone();
        let mut i = 0;
        while let Some(p) = find(d, b"obj", i) {
            i = p + 3;
            if p >= 3 && &d[p - 3..p] == b"end" {
                continue;
            }
            // Para trás: "12 0 ".
            let back = |mut p: usize| {
                while p > 0 && blank(d[p - 1]) {
                    p -= 1;
                }
                let e = p;
                while p > 0 && d[p - 1].is_ascii_digit() {
                    p -= 1;
                }
                (p < e).then_some((p, e))
            };
            let Some((n, _)) = back(p).and_then(|(g, _)| back(g)) else { continue };
            if let Some(id) = Lexer::new(d, n, false).next().and_then(|o| o.num()) {
                self.places.insert(id as u32, Place::At(n));
            }
        }
        let mut i = 0;
        while let Some(p) = find(d, b"trailer", i) {
            i = p + 7;
            if let Some(Obj::Dict(t)) = Lexer::new(d, i, true).next() {
                t.0.into_iter().for_each(|(k, v)| trailer.set(&k, v));
            }
        }
        self.trailer = trailer;
        let mut ids: Vec<u32> = self.places.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            let o = self.get(id);
            let Some(t) = o.dict() else { continue };
            match t.get("Type").name() {
                "ObjStm" => {
                    if let Some(p) = self.pack(id) {
                        for (i, (n, _)) in p.2.iter().enumerate() {
                            self.places.entry(*n).or_insert(Place::In(id, i as u32));
                        }
                    }
                }
                "Catalog" => self.trailer.set("Root", Obj::Ref(id)),
                "XRef" if matches!(self.trailer.get("Encrypt"), Obj::Null) => self.trailer.set("Encrypt", t.get("Encrypt").clone()),
                _ => {}
            }
        }
    }
    /// O objeto que começa neste lugar, e o número dele.
    fn object(&self, at: usize) -> Option<(u32, Obj)> {
        let mut l = Lexer::new(&self.data, at, false);
        let id = l.next()?.num()? as u32;
        l.next()?.num()?;
        if l.next()? != Obj::Word("obj".into()) {
            return None;
        }
        l.refs = true;
        let o = l.next()?;
        let Obj::Dict(d) = o else { return Some((id, o)) };
        l.skip();
        if !self.data[l.at.min(self.data.len())..].starts_with(b"stream") {
            return Some((id, Obj::Dict(d)));
        }
        let mut s = l.at + 6;
        if self.data.get(s) == Some(&13) {
            s += 1;
        }
        if self.data.get(s) == Some(&10) {
            s += 1;
        }
        Some((id, Obj::Stream(d, s)))
    }
    pub fn get(&self, id: u32) -> Rc<Obj> {
        if let Some(o) = self.seen.borrow().get(&id) {
            return o.clone();
        }
        // Enquanto se lê, ele vale nada: um objeto que aponta para si mesmo acaba aqui.
        self.seen.borrow_mut().insert(id, Rc::new(Obj::Null));
        let o = match self.places.get(&id) {
            Some(Place::At(p)) => self.object(*p).filter(|o| o.0 == id).map(|o| o.1),
            Some(Place::In(p, i)) => self.pack(*p).and_then(|p| {
                let at = p.2.get(*i as usize).filter(|x| x.0 == id).or_else(|| p.2.iter().find(|x| x.0 == id))?.1;
                Lexer::new(&p.0, p.1 + at, true).next()
            }),
            None => None,
        };
        let o = Rc::new(o.unwrap_or(Obj::Null));
        self.seen.borrow_mut().insert(id, o.clone());
        o
    }
    fn pack(&self, id: u32) -> Option<Rc<Pack>> {
        if let Some(p) = self.packs.borrow().get(&id) {
            return Some(p.clone());
        }
        let Some(Place::At(at)) = self.places.get(&id) else { return None };
        let (_, Obj::Stream(d, s)) = self.object(*at)? else { return None };
        let b = self.unpack(&d, s)?;
        let (n, first) = (d.get("N").num()? as usize, d.get("First").num()? as usize);
        let mut l = Lexer::new(&b, 0, false);
        let v = (0..n.min(1 << 16)).map_while(|_| Some((l.next()?.num()? as u32, l.next()?.num()? as usize))).collect();
        let p = Rc::new((b, first, v));
        self.packs.borrow_mut().insert(id, p.clone());
        Some(p)
    }
    /// Segue a referência, se for uma.
    pub fn at(&self, o: &Obj) -> Obj {
        let mut o = o.clone();
        for _ in 0..16 {
            match o {
                Obj::Ref(n) => o = (*self.get(n)).clone(),
                o => return o,
            }
        }
        Obj::Null
    }
    /// Um valor de dicionário, já seguido.
    pub fn of(&self, d: &Dict, k: &str) -> Obj {
        self.at(d.get(k))
    }
    /// Os dados de um fluxo, abertos. `None` quando é uma imagem ou algo que não sabemos abrir.
    pub fn unpack(&self, d: &Dict, s: usize) -> Option<Vec<u8>> {
        let whole = self.data.get(s..)?;
        let ends = |n: usize| whole.get(n..).is_some_and(|r| r[..r.len().min(20)].windows(9).any(|w| w == b"endstream"));
        let n = match self.of(d, "Length").num().map(|n| n as usize).filter(|n| ends(*n)) {
            Some(n) => n,
            None => find(whole, b"endstream", 0)?,
        };
        let list = |o: Obj| match o {
            Obj::Arr(v) => v.iter().map(|o| self.at(o)).collect(),
            Obj::Null => vec![],
            o => vec![o],
        };
        let filters = list(self.of(d, "Filter"));
        let mut parms = list(self.of(d, "DecodeParms"));
        parms.resize(filters.len(), Obj::Null);
        let mut b = whole[..n].to_vec();
        for (f, p) in filters.iter().zip(&parms) {
            b = match f.name() {
                "FlateDecode" | "Fl" => flate(&b),
                "LZWDecode" | "LZW" => lzw(&b, p.dict().and_then(|p| self.of(p, "EarlyChange").num()) != Some(0.0)),
                "ASCIIHexDecode" | "AHx" => {
                    b.insert(0, b'<');
                    match Lexer::new(&b, 0, false).next()? {
                        Obj::Str(s) => s,
                        _ => return None,
                    }
                }
                "ASCII85Decode" | "A85" => a85(&b),
                "RunLengthDecode" | "RL" => runs(&b),
                _ => return None,
            };
            if let Some(p) = p.dict() {
                let n = |k: &str, or: usize| self.of(p, k).num().map_or(or, |n| n.clamp(0.0, 1e6) as usize);
                b = unpredict(b, n("Predictor", 1), n("Colors", 1).clamp(1, 32), n("BitsPerComponent", 8).clamp(1, 16), n("Columns", 1).max(1));
            }
        }
        Some(b)
    }
    pub fn pages(&self) -> Vec<Page> {
        let root = self.of(&self.trailer, "Root");
        let Some(top) = root.dict().map(|r| r.get("Pages").clone()) else { return vec![] };
        let (mut out, mut been) = (vec![], HashSet::new());
        self.branch(&top, &Dict::default(), &mut out, &mut been, 0);
        out
    }
    fn branch(&self, o: &Obj, from: &Dict, out: &mut Vec<Page>, been: &mut HashSet<u32>, deep: usize) {
        let Obj::Ref(id) = o else { return };
        if deep > 48 || !been.insert(*id) || out.len() > 100_000 {
            return;
        }
        let o = self.get(*id);
        let Some(d) = o.dict() else { return };
        let mut down = from.clone();
        for k in ["Resources", "MediaBox", "CropBox", "Rotate"] {
            if !matches!(d.get(k), Obj::Null) {
                down.set(k, d.get(k).clone());
            }
        }
        if let Obj::Arr(v) = self.of(d, "Kids") {
            for k in &v {
                self.branch(k, &down, out, been, deep + 1);
            }
            return;
        }
        let area = |k: &str| {
            let v: Vec<f64> = self.of(&down, k).arr().iter().filter_map(|o| self.at(o).num()).collect();
            (v.len() == 4).then(|| [v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
        };
        let media = area("MediaBox").unwrap_or([0.0, 0.0, 612.0, 792.0]);
        let c = area("CropBox").unwrap_or(media);
        let c = [c[0].max(media[0]), c[1].max(media[1]), c[2].min(media[2]), c[3].min(media[3])];
        let crop = if c[2] - c[0] > 1.0 && c[3] - c[1] > 1.0 { c } else { media };
        let turn = (self.of(&down, "Rotate").num().unwrap_or(0.0) / 90.0).round() as i64;
        out.push(Page { id: *id, dict: d.clone(), res: self.of(&down, "Resources"), crop, turn: turn.rem_euclid(4) as u8 });
    }
    /// Os comandos de desenho de uma página.
    pub fn content(&self, p: &Page) -> Vec<u8> {
        let v = match self.of(&p.dict, "Contents") {
            Obj::Arr(v) => v.iter().map(|o| self.at(o)).collect(),
            o => vec![o],
        };
        let mut out = vec![];
        for o in v {
            if let Obj::Stream(d, s) = o {
                out.extend(self.unpack(&d, s).unwrap_or_default());
                out.push(10);
            }
        }
        out
    }
    /// O maior número de objeto em uso.
    pub fn most(&self) -> u32 {
        let size = self.trailer.get("Size").num().map_or(0, |n| (n as u32).saturating_sub(1));
        self.places.keys().copied().max().unwrap_or(0).max(size)
    }
}

/// Um fluxo cortado ainda vale até onde foi.
fn flate(b: &[u8]) -> Vec<u8> {
    let open = |b: &[u8]| {
        let mut out: Vec<u8> = vec![];
        let _ = smooth_zip::inflate::inflate(&mut &*b, &mut |p| {
            out.extend(p);
            if out.len() > BIG { Err(smooth_zip::stopped()) } else { Ok(()) }
        });
        out
    };
    // Os dois primeiros bytes são do zlib.
    let zlib = b.len() > 2 && b[0] & 15 == 8 && (b[0] as u32 * 256 + b[1] as u32).is_multiple_of(31);
    open(if zlib { &b[2..] } else { b })
}
fn lzw(b: &[u8], early: bool) -> Vec<u8> {
    let mut out: Vec<u8> = vec![];
    // Cada código é um trecho do que já saiu: onde começa e o tamanho.
    let mut all: Vec<(usize, usize)> = vec![];
    let (mut wide, mut hold, mut n, mut last) = (9, 0u32, 0, None::<(usize, usize)>);
    for x in b {
        hold = hold << 8 | *x as u32;
        n += 8;
        while n >= wide {
            let c = (hold >> (n - wide) & ((1 << wide) - 1)) as usize;
            n -= wide;
            if c == 256 {
                all.clear();
                (wide, last) = (9, None);
                continue;
            }
            if c == 257 || out.len() > BIG {
                return out;
            }
            let at = out.len();
            if c < 256 {
                out.push(c as u8);
            } else if let Some((s, l)) = all.get(c - 258).copied() {
                out.extend_from_within(s..s + l);
            } else if let (Some((s, l)), true) = (last, c - 258 == all.len()) {
                out.extend_from_within(s..s + l);
                out.push(out[s]);
            } else {
                return out;
            }
            let now = (at, out.len() - at);
            // O que veio antes mais a primeira letra deste: no que já saiu, estão lado a lado.
            if let Some((s, l)) = last {
                if all.len() < 4096 - 258 {
                    all.push((s, l + 1));
                }
            }
            last = Some(now);
            let next = all.len() + 258 + early as usize + 1;
            wide = if next > 2048 { 12 } else if next > 1024 { 11 } else if next > 512 { 10 } else { 9 };
        }
    }
    out
}
fn a85(b: &[u8]) -> Vec<u8> {
    let (mut out, mut v, mut n) = (vec![], 0u32, 0);
    for c in b {
        match c {
            b'~' => break,
            b'z' if n == 0 => out.extend([0; 4]),
            b'!'..=b'u' => {
                v = v.wrapping_mul(85).wrapping_add((c - b'!') as u32);
                n += 1;
                if n == 5 {
                    out.extend(v.to_be_bytes());
                    (v, n) = (0, 0);
                }
            }
            _ => {}
        }
    }
    if n > 1 {
        for _ in n..5 {
            v = v.wrapping_mul(85).wrapping_add(84);
        }
        out.extend(&v.to_be_bytes()[..n - 1]);
    }
    out
}
fn runs(b: &[u8]) -> Vec<u8> {
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() && b[i] != 128 && out.len() < BIG {
        let n = b[i] as usize;
        if n < 128 {
            out.extend(&b[(i + 1).min(b.len())..(i + 2 + n).min(b.len())]);
            i += n + 2;
        } else {
            out.extend(std::iter::repeat_n(b.get(i + 1).copied().unwrap_or(0), 257 - n));
            i += 2;
        }
    }
    out
}
fn unpredict(b: Vec<u8>, how: usize, colors: usize, bits: usize, cols: usize) -> Vec<u8> {
    if how < 2 {
        return b;
    }
    let (bpp, row) = ((colors * bits).div_ceil(8), (colors * bits * cols).div_ceil(8));
    if how == 2 {
        let mut b = b;
        if bits == 8 {
            for r in b.chunks_mut(row) {
                for i in bpp..r.len() {
                    r[i] = r[i].wrapping_add(r[i - bpp]);
                }
            }
        }
        return b;
    }
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut up = vec![0u8; row];
    for r in b.chunks(row + 1) {
        let mut now = vec![0u8; row];
        for (i, x) in r[1..].iter().enumerate() {
            let (l, u, c) = (if i >= bpp { now[i - bpp] } else { 0 }, up[i], if i >= bpp { up[i - bpp] } else { 0 });
            let add = match r[0] {
                1 => l,
                2 => u,
                3 => ((l as u32 + u as u32) / 2) as u8,
                4 => {
                    let p = l as i32 + u as i32 - c as i32;
                    let (a, b, d) = ((p - l as i32).abs(), (p - u as i32).abs(), (p - c as i32).abs());
                    if a <= b && a <= d { l } else if b <= d { u } else { c }
                }
                _ => 0,
            };
            now[i] = x.wrapping_add(add);
        }
        out.extend(&now[..r.len() - 1]);
        up = now;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn show(s: &str) -> String {
        let mut o = vec![];
        Lexer::new(s.as_bytes(), 0, true).next().unwrap().write(&mut o);
        String::from_utf8(o).unwrap()
    }
    #[test]
    fn le_objetos() {
        assert_eq!(show("<< /A 1 /B [ 2 0 R -3.5 (a\\(b\\)\\101) ] /C#20D /E%nota\n /F true>>"), "<</A 1/B [2 0 R -3.5000 <6128622941>]/C#20D /E/F true>>");
        assert_eq!(show("<4 1 4>"), "<4140>");
        assert_eq!(show("[1 0 R 1 0 5]"), "[1 0 R 1 0 5]");
        let mut l = Lexer::new(b"((a)b\\\nc) Tj", 0, false);
        assert_eq!(l.next(), Some(Obj::Str(b"(a)bc".to_vec())));
        assert_eq!(l.next(), Some(Obj::Word("Tj".into())));
        // Fundo demais ou cortado: acaba, sem estourar.
        assert!(Lexer::new("[".repeat(5000).as_bytes(), 0, true).next().is_none());
        assert!(Lexer::new(b"<</A", 0, true).next().is_none());
    }
    #[test]
    fn abre_os_filtros() {
        assert_eq!(a85(b"87cURD]i,\"Ebo80~>"), b"Hello World!");
        assert_eq!(runs(&[2, b'a', b'b', b'c', 254, b'x', 128]), b"abcxxx");
        assert_eq!(lzw(&[0x80, 0x0B, 0x60, 0x50, 0x22, 0x0C, 0x0C, 0x85, 0x01], true), [45, 45, 45, 45, 45, 65, 45, 45, 45, 66]);
        assert_eq!(unpredict(vec![2, 1, 2, 2, 1, 1], 12, 1, 8, 2), [1, 2, 2, 3]);
    }
}
