//! O arquivo `.reg`: escrever, ler e dizer o que ele vai mudar.
use crate::edit::{snapshot, Edit, Limit, Tree};
use crate::store::{Key, Oops, Reg, Val};
use crate::value::*;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

const HEAD: &str = "Windows Registry Editor Version 5.00";
const OLD: &str = "REGEDIT4";

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}
/// Uma linha de valor; os bytes em hexa quebram perto da coluna 80, como faz o do Windows.
fn line(v: &Val) -> String {
    let name = if v.name.is_empty() { "@".into() } else { quote(&v.name) } + "=";
    if v.kind == SZ {
        let (s, _) = text(&v.data);
        // Só o texto que volta igual vai como texto.
        if pack(&s) == v.data && !s.contains(char::is_control) {
            return name + &quote(&s);
        }
    }
    if v.kind == DWORD && v.data.len() == 4 {
        return format!("{name}dword:{:08x}", number(DWORD, &v.data).unwrap_or(0));
    }
    let mut out = name + &if v.kind == BINARY { "hex:".into() } else { format!("hex({:x}):", v.kind) };
    let mut col = out.chars().count();
    for (i, b) in v.data.iter().enumerate() {
        if col > 76 {
            out.push_str("\\\r\n  ");
            col = 2;
        }
        out.push_str(&format!("{b:02x}"));
        if i + 1 < v.data.len() {
            out.push(',');
        }
        col += 3;
    }
    out
}
fn section(k: &Key, vals: &[Val]) -> String {
    let mut s = format!("[{}]\r\n", k.full());
    let (a, b): (Vec<&Val>, Vec<&Val>) = vals.iter().partition(|v| v.name.is_empty());
    for v in a.into_iter().chain(b) {
        s += &line(v);
        s += "\r\n";
    }
    s + "\r\n"
}
/// O arquivo com estas chaves inteiras.
pub fn write(all: &[(Key, Tree)]) -> Vec<u8> {
    fn go(k: &Key, t: &Tree, s: &mut String) {
        s.push_str(&section(k, &t.vals));
        t.kids.iter().for_each(|(n, t)| go(&k.join(n), t, s));
    }
    let mut s = format!("\u{feff}{HEAD}\r\n\r\n");
    all.iter().for_each(|(k, t)| go(k, t, &mut s));
    bytes(&s)
}
/// Grava uma chave direto no arquivo, sem guardar tudo na memória. Devolve quantas chaves foram e
/// quantas não se pôde ler.
pub fn export(reg: &dyn Reg, k: &Key, out: &mut dyn Write, stop: &AtomicBool) -> std::io::Result<(usize, usize)> {
    out.write_all(&bytes(&format!("\u{feff}{HEAD}\r\n\r\n")))?;
    let (mut done, mut shut) = (0, 0);
    let mut todo = vec![(k.clone(), false)];
    while let Some((k, linked)) = todo.pop() {
        if stop.load(Ordering::Relaxed) {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        match reg.read(&k, true) {
            Ok(f) => {
                out.write_all(&bytes(&section(&k, &f.vals)))?;
                done += 1;
                // Um atalho dentro de outro poderia dar voltas sem fim.
                if !(f.link && linked) {
                    todo.extend(f.kids.iter().rev().map(|n| (k.join(n), linked || f.link)));
                }
            }
            Err(Oops::Missing) => {}
            Err(_) => shut += 1,
        }
    }
    Ok((done, shut))
}

/// A página de código que os programas antigos deste Windows usam. A do processo não serve: os
/// programas Smooth pedem UTF-8.
fn ansi_page() -> u32 {
    use windows::Win32::Globalization::*;
    let mut n = 0u32;
    let to = unsafe { std::slice::from_raw_parts_mut(&mut n as *mut u32 as *mut u16, 2) };
    let got = unsafe { GetLocaleInfoEx(LOCALE_NAME_SYSTEM_DEFAULT, LOCALE_IDEFAULTANSICODEPAGE | LOCALE_RETURN_NUMBER, Some(to)) };
    if got == 0 || n == 0 { 1252 } else { n }
}
fn from_ansi(b: &[u8], page: u32) -> String {
    use windows::Win32::Globalization::{MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
    if b.is_empty() {
        return String::new();
    }
    unsafe {
        let n = MultiByteToWideChar(page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, None);
        let mut u = vec![0u16; n.max(0) as usize];
        MultiByteToWideChar(page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut u));
        String::from_utf16_lossy(&u)
    }
}
fn decode(b: &[u8], page: u32) -> String {
    let wide = |b: &[u8], f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    match b {
        [0xff, 0xfe, r @ ..] => wide(r, u16::from_le_bytes),
        [0xfe, 0xff, r @ ..] => wide(r, u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, r @ ..] => String::from_utf8_lossy(r).into_owned(),
        [b'W', 0, ..] => wide(b, u16::from_le_bytes),
        b if !b.starts_with(OLD.as_bytes()) && std::str::from_utf8(b).is_ok() => String::from_utf8_lossy(b).into_owned(),
        b => from_ansi(b, page),
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Script {
    pub edits: Vec<Edit>,
    /// Linhas que não dá para entender.
    pub bad: Vec<usize>,
}
struct Cur<'a> {
    s: &'a str,
    line: usize,
}
impl<'a> Cur<'a> {
    fn peek(&self) -> Option<char> {
        self.s.chars().next()
    }
    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.s = &self.s[c.len_utf8()..];
        self.line += (c == '\n') as usize;
        Some(c)
    }
    fn blanks(&mut self) {
        while self.peek().is_some_and(|c| c == ' ' || c == '\t') {
            self.next();
        }
    }
    /// O resto da linha.
    fn rest(&mut self) -> &'a str {
        let n = self.s.find('\n').unwrap_or(self.s.len());
        let l = &self.s[..n];
        self.s = &self.s[(n + 1).min(self.s.len())..];
        self.line += 1;
        l.trim()
    }
    /// Um texto entre aspas; pode ter quebras de linha dentro.
    fn quoted(&mut self) -> Option<String> {
        if self.next()? != '"' {
            return None;
        }
        let mut s = String::new();
        loop {
            match self.next()? {
                '"' => return Some(s),
                '\\' => match self.next()? {
                    c @ ('\\' | '"') => s.push(c),
                    c => s.extend(['\\', c]),
                },
                c => s.push(c),
            }
        }
    }
    /// Se só falta um comentário, ou nada, para acabar a linha.
    fn ends(&mut self) -> bool {
        let r = self.rest();
        r.is_empty() || r.starts_with(';')
    }
    /// Os bytes em hexa, que seguem na linha de baixo quando esta acaba em `\`.
    fn bytes(&mut self) -> Option<Vec<u8>> {
        let mut all = String::new();
        loop {
            let l = self.rest();
            let l = l.split(';').next().unwrap_or("").trim_end();
            match l.strip_suffix('\\') {
                Some(l) => all += l,
                None => {
                    all += l;
                    break;
                }
            }
        }
        // Cada byte entre vírgulas, com um ou dois algarismos.
        all.split(',').map(str::trim).filter(|x| !x.is_empty()).map(|x| u8::from_str_radix(x, 16).ok().filter(|_| x.len() <= 2)).collect()
    }
}
/// `None` quando não é um arquivo `.reg`.
pub fn read(raw: &[u8]) -> Option<Script> {
    read_in(raw, ansi_page())
}
fn read_in(raw: &[u8], page: u32) -> Option<Script> {
    let s = decode(raw, page);
    let mut c = Cur { s: s.trim_start_matches('\u{feff}'), line: 1 };
    while c.peek().is_some_and(char::is_whitespace) {
        c.next();
    }
    let head = c.rest();
    let old = head == OLD;
    if !old && !head.eq_ignore_ascii_case(HEAD) {
        return None;
    }
    let mut out = Script::default();
    let mut at: Option<Key> = None;
    loop {
        while c.peek().is_some_and(char::is_whitespace) {
            c.next();
        }
        let line = c.line;
        let Some(first) = c.peek() else { break };
        let before = c.s;
        let ok = match first {
            ';' => {
                c.rest();
                true
            }
            '[' => {
                let l = c.rest();
                // O nome da chave também pode ter colchetes.
                let name = l.rfind(']').map(|n| &l[1..n]).unwrap_or("");
                let cut = name.strip_prefix('-');
                at = Key::parse(cut.unwrap_or(name));
                match (&at, cut) {
                    (Some(k), Some(_)) if !k.path.is_empty() => {
                        out.edits.push(Edit::Drop(k.clone(), false));
                        at = None;
                        true
                    }
                    (Some(k), None) => {
                        out.edits.push(Edit::Make(k.clone()));
                        true
                    }
                    _ => {
                        at = None;
                        false
                    }
                }
            }
            _ => match value(&mut c, old, page) {
                Some((name, v)) => match &at {
                    Some(k) => {
                        out.edits.push(match v {
                            Some((kind, data)) => Edit::Set(k.clone(), Val { name, kind, data }),
                            None => Edit::Unset(k.clone(), name),
                        });
                        true
                    }
                    None => false,
                },
                None => {
                    // Volta e pula só esta linha: aspas sem fim engoliriam o resto do arquivo.
                    c = Cur { s: before, line };
                    c.rest();
                    false
                }
            },
        };
        if !ok {
            out.bad.push(line);
        }
    }
    Some(out)
}
type Datum = Option<(u32, Vec<u8>)>;
fn value(c: &mut Cur, old: bool, page: u32) -> Option<(String, Datum)> {
    let name = if c.peek() == Some('@') {
        c.next();
        String::new()
    } else {
        c.quoted()?
    };
    c.blanks();
    if c.next()? != '=' {
        return None;
    }
    c.blanks();
    if c.peek()? == '"' {
        let s = c.quoted()?;
        return c.ends().then_some((name, Some((SZ, pack(&s)))));
    }
    if c.peek()? == '-' {
        c.next();
        return c.ends().then_some((name, None));
    }
    let n = c.s.find([':', '\n'])?;
    let kind = c.s[..n].trim().to_ascii_lowercase();
    if !c.s[n..].starts_with(':') {
        return None;
    }
    c.s = &c.s[n + 1..];
    if kind == "dword" {
        let l = c.rest();
        let l = l.split(';').next().unwrap_or("").trim();
        let v = u32::from_str_radix(l, 16).ok().filter(|_| l.len() <= 8)?;
        return Some((name, Some((DWORD, v.to_le_bytes().to_vec()))));
    }
    let kind = match kind.strip_prefix("hex")? {
        "" => BINARY,
        k => u32::from_str_radix(k.strip_prefix('(')?.strip_suffix(')')?.trim(), 16).ok()?,
    };
    let b = c.bytes()?;
    // No formato antigo os textos em hexa têm um byte por letra.
    let b = if old && matches!(kind, SZ | EXPAND | MULTI) { bytes(&from_ansi(&b, page)) } else { b };
    Some((name, Some((kind, b))))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Made,
    Added,
    Changed,
    Cut,
    Dropped,
}
/// O que um arquivo vai mudar neste Registro. O que já está igual fica de fora.
#[derive(Debug, Default)]
pub struct Plan {
    pub edits: Vec<Edit>,
    /// O tipo, onde, e o que muda.
    pub rows: Vec<(What, Key, String)>,
    pub same: usize,
    pub bad: Vec<usize>,
    /// A primeira chave que a permissão não deixa mudar.
    pub denied: Option<Key>,
    /// Uma chave a apagar tem um atalho para outra dentro.
    pub linked: Option<Key>,
    /// Apaga uma chave grande demais para guardar.
    pub lost: bool,
}
impl Plan {
    pub fn count(&self, w: What) -> usize {
        self.rows.iter().filter(|r| r.0 == w).count()
    }
}
pub fn plan(reg: &dyn Reg, s: Script, most: Limit) -> Plan {
    let mut p = Plan { bad: s.bad, ..Default::default() };
    // Como o Registro vai estar no meio do caminho, sem mudar nada ainda.
    let mut gone: Vec<Key> = vec![];
    let mut made: HashSet<String> = HashSet::new();
    let mut vals: HashMap<(String, String), Option<Val>> = HashMap::new();
    let mut can: HashMap<String, bool> = HashMap::new();
    let exists = |k: &Key, gone: &[Key], made: &HashSet<String>| made.contains(&k.id()) || !gone.iter().any(|g| k.within(g)) && reg.exists(k);
    for e in s.edits {
        let k = e.key().clone();
        // Quem manda é a chave que já existe mais perto.
        let near = k.trail().into_iter().rev().find(|k| reg.exists(k)).unwrap_or(Key::root(k.root));
        let drop = matches!(e, Edit::Drop(..));
        let may = *can.entry(format!("{drop}{}", near.id())).or_insert_with(|| reg.may(&near, drop && near == k));
        let before = p.edits.len();
        match &e {
            Edit::Make(_) => {
                for a in k.trail() {
                    if !exists(&a, &gone, &made) {
                        made.insert(a.id());
                        p.rows.push((What::Made, a.clone(), String::new()));
                        if a == k {
                            p.edits.push(e.clone());
                        }
                    }
                }
            }
            Edit::Drop(..) => {
                if !exists(&k, &gone, &made) {
                    p.same += 1;
                    continue;
                }
                let r = if gone.iter().any(|g| k.within(g)) { Ok(Tree::default()) } else { snapshot(reg, &k, most) };
                match r {
                    Err(Oops::Big) => p.lost = true,
                    Err(Oops::Link) => p.linked = p.linked.take().or(Some(k.clone())),
                    Err(Oops::Denied) => p.denied = p.denied.take().or(Some(k.clone())),
                    _ => {}
                }
                made.retain(|m| *m != k.id() && !m.starts_with(&format!("{}\\", k.id())));
                vals.retain(|v, _| v.0 != k.id() && !v.0.starts_with(&format!("{}\\", k.id())));
                gone.push(k.clone());
                p.rows.push((What::Dropped, k.clone(), String::new()));
                p.edits.push(Edit::Drop(k.clone(), r == Err(Oops::Big)));
            }
            Edit::Set(_, Val { name, .. }) | Edit::Unset(_, name) => {
                let id = (k.id(), crate::store::low(name));
                let now = match vals.get(&id) {
                    Some(v) => v.clone(),
                    None if gone.iter().any(|g| k.within(g)) => None,
                    None => reg.value(&k, name).unwrap_or(None),
                };
                let new = if let Edit::Set(_, v) = &e { Some(v.clone()) } else { None };
                if now.as_ref().map(|v| (v.kind, &v.data)) == new.as_ref().map(|v| (v.kind, &v.data)) {
                    p.same += 1;
                    continue;
                }
                let n = if name.is_empty() { smooth_base::tr!("(Padrão)").to_string() } else { name.clone() };
                let s = |v: &Val| show(v.kind, &v.data);
                p.rows.push(match (&now, &new) {
                    (Some(a), Some(b)) => (What::Changed, k.clone(), format!("{n}: {} → {}", s(a), s(b))),
                    (_, Some(b)) => (What::Added, k.clone(), format!("{n}: {}", s(b))),
                    _ => (What::Cut, k.clone(), n),
                });
                vals.insert(id, new);
                p.edits.push(e.clone());
            }
            _ => {}
        }
        if p.edits.len() > before && !may {
            p.denied = p.denied.take().or(Some(near));
        }
    }
    p
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::tests::{k, val};
    use crate::edit::{at_stake, run, MOST};
    use crate::store::Fake;

    fn all_kinds() -> Vec<Val> {
        vec![
            val("", SZ, pack("padrão \"entre aspas\" C:\\pasta\\")),
            val("nome \"com\" \\ barra", SZ, pack("")),
            val("quebra", SZ, pack("linha 1\r\nlinha 2")),
            val("sem fim", SZ, bytes("abc")),
            val("ímpar", SZ, vec![1, 2, 3]),
            val("expansível", EXPAND, pack("%PATH%;🎈")),
            val("binário", BINARY, (0..=255).collect()),
            val("binário vazio", BINARY, vec![]),
            val("nada", NONE, vec![7]),
            val("dword", DWORD, vec![0xef, 0xbe, 0xad, 0xde]),
            val("dword torto", DWORD, vec![1, 2]),
            val("be", 5, vec![0, 0, 0, 9]),
            val("várias", MULTI, pack_many("um\ndois\ntrês")),
            val("qword", QWORD, vec![1, 2, 3, 4, 5, 6, 7, 8]),
            val("estranho", 0x2000_0001, vec![1; 90]),
        ]
    }
    #[test]
    fn ida_e_volta() {
        let f = Fake::empty();
        let top = k("HKCU\\Software\\Vai [e] volta");
        let edits: Vec<Edit> = all_kinds().into_iter().flat_map(|v| [Edit::Set(top.clone(), v.clone()), Edit::Set(top.join("dentro"), v)]).chain([Edit::Make(top.join("vazia"))]).collect();
        run(&f, &edits, MOST).1.unwrap();
        let t = snapshot(&f, &top, MOST).unwrap();
        let raw = write(&[(top.clone(), t.clone())]);
        assert_eq!(raw[..2], [0xff, 0xfe]);
        let s = decode(&raw, 1252);
        assert!(s.starts_with("Windows Registry Editor Version 5.00\r\n\r\n[HKEY_CURRENT_USER\\Software\\Vai [e] volta]\r\n@=\"padrão"));
        assert!(s.contains("\"dword\"=dword:deadbeef\r\n") && s.contains("\"qword\"=hex(b):01,02,03,04,05,06,07,08\r\n") && s.contains(",\\\r\n  "));
        assert!(s.lines().all(|l| l.chars().count() <= 80));
        let r = read(&raw).unwrap();
        assert_eq!(r.bad, Vec::<usize>::new());
        let g = Fake::empty();
        run(&g, &r.edits, MOST).1.unwrap();
        assert_eq!(snapshot(&g, &top, MOST).unwrap(), t);
        // O que se grava aos poucos é o mesmo arquivo.
        let mut b = vec![];
        assert_eq!(export(&f, &top, &mut b, &AtomicBool::new(false)).unwrap(), (3, 0));
        let g = Fake::empty();
        run(&g, &read(&b).unwrap().edits, MOST).1.unwrap();
        assert_eq!(snapshot(&g, &top, MOST).unwrap(), t);
        assert!(export(&f, &top, &mut vec![], &AtomicBool::new(true)).is_err());
    }
    #[test]
    fn le_o_que_outros_escrevem() {
        let s = "Windows Registry Editor Version 5.00\r\n\r\n; comentário\r\n[HKEY_CURRENT_USER\\Software\\A]\r\n@=\"x\" ; fim\r\n\"b\" = hex:01, 2,\\ \r\n   0A,\\\r\n\tff\r\n\"velho\"=-\r\n@=-\r\n\"d\"=dword:1F\r\n\"n\"=\"duas\r\nlinhas\"\r\n\r\n[-HKEY_CURRENT_USER\\Software\\B]\r\n[hkey_local_machine\\Software\\C]";
        let a = k("HKCU\\Software\\A");
        let want = vec![
            Edit::Make(a.clone()),
            Edit::Set(a.clone(), val("", SZ, pack("x"))),
            Edit::Set(a.clone(), val("b", BINARY, vec![1, 2, 10, 255])),
            Edit::Unset(a.clone(), "velho".into()),
            Edit::Unset(a.clone(), "".into()),
            Edit::Set(a.clone(), val("d", DWORD, vec![0x1f, 0, 0, 0])),
            Edit::Set(a.clone(), val("n", SZ, pack("duas\r\nlinhas"))),
            Edit::Drop(k("HKCU\\Software\\B"), false),
            Edit::Make(k("HKLM\\Software\\C")),
        ];
        // Em UTF-8, com e sem marca, e em UTF-16.
        for raw in [s.as_bytes().to_vec(), format!("\u{feff}{s}").into_bytes(), bytes(&format!("\u{feff}{s}")), s.replace("\r\n", "\n").replace("duas\n", "duas\r\n").into_bytes()] {
            assert_eq!(read_in(&raw, 1252), Some(Script { edits: want.clone(), bad: vec![] }));
        }
    }
    #[test]
    fn regedit4_em_ansi() {
        // "ação" com um byte por letra, no texto e nos bytes em hexa.
        let raw = b"REGEDIT4\r\n\r\n[HKEY_CURRENT_USER\\Software\\A\xe7\xe3o]\r\n\"\xe9\"=\"a\xe7\xe3o\"\r\n\"e\"=hex(2):25,61,\xe7\r\n\"m\"=hex(7):61,e7,00,62,00,00\r\n\"x\"=hex(2):25,e7,25,00\r\n";
        let r = read_in(raw, 1252).unwrap();
        let a = k("HKCU\\Software\\Ação");
        assert_eq!(r.edits, vec![Edit::Make(a.clone()), Edit::Set(a.clone(), val("é", SZ, pack("ação"))), Edit::Set(a.clone(), val("m", MULTI, pack_many("aç\nb"))), Edit::Set(a.clone(), val("x", EXPAND, pack("%ç%")))]);
        assert_eq!(r.bad, vec![5]);
        assert!(ansi_page() > 0);
    }
    #[test]
    fn arquivo_invalido() {
        for raw in [&b""[..], b"oi", b"[HKEY_CURRENT_USER\\A]\r\n", b"\xff\xfe", b"\x89PNG\r\n\x1a\n\0\0", b"Windows Registry Editor Version 9.00\r\n"] {
            assert_eq!(read(raw), None);
        }
        // As linhas ruins ficam de fora e são ditas; as boas valem.
        let s = "REGEDIT4\n\"solto\"=\"x\"\n[HKEY_NADA\\A]\n\"a\"=\"b\"\n[-HKEY_CURRENT_USER]\n[HKEY_CURRENT_USER\\A]\n\"aberto=\"x\n\"d\"=dword:123456789\n\"h\"=hex:1,zz\n\"h\"=hex(z):1\nlixo\n\"ok\"=\"sim\"\n\"fim\"=\"sem aspas";
        let r = read(s.as_bytes()).unwrap();
        assert_eq!(r.bad, vec![2, 3, 4, 5, 7, 8, 9, 10, 11, 13]);
        assert_eq!(r.edits, vec![Edit::Make(k("HKCU\\A")), Edit::Set(k("HKCU\\A"), val("ok", SZ, pack("sim")))]);
    }
    #[test]
    fn diz_o_que_muda() {
        let f = Fake::sample();
        let s = "REGEDIT4\n[HKEY_CURRENT_USER\\Software\\Exemplo\\Novo\\Dentro]\n\"a\"=\"b\"\n[HKEY_CURRENT_USER\\Software\\Exemplo\\Editor]\n\"Tema\"=\"claro\"\n\"Aberturas\"=dword:2a\n\"Pasta\"=-\n\"nem existe\"=-\n[-HKEY_CURRENT_USER\\Software\\Exemplo\\Editor\\Atalhos]\n[HKEY_CURRENT_USER\\Software\\Exemplo\\Editor\\Atalhos]\n\"Abrir\"=\"Ctrl+O\"\n[-HKEY_CURRENT_USER\\Nada]\n";
        let p = plan(&f, read(s.as_bytes()).unwrap(), MOST);
        assert_eq!([What::Made, What::Added, What::Changed, What::Cut, What::Dropped].map(|w| p.count(w)), [3, 2, 1, 1, 1]);
        assert_eq!((p.same, p.denied.clone(), p.lost), (3, None, false));
        // Desfazer devolve tudo, e a cópia guardada antes também.
        let top = k("HKCU\\Software");
        let was = snapshot(&f, &top, MOST).unwrap();
        let copy = write(&at_stake(&f, &p.edits, MOST).unwrap());
        let (back, r) = run(&f, &p.edits, MOST);
        assert_eq!(r, Ok(()));
        assert_eq!(f.read(&k("HKCU\\Software\\Exemplo\\Editor\\Atalhos"), true).unwrap().vals.len(), 1);
        // Aplicar outra vez só repete o apagar e pôr de volta.
        assert_eq!(plan(&f, read(s.as_bytes()).unwrap(), MOST).count(What::Changed), 0);
        run(&f, &back, MOST).1.unwrap();
        assert_eq!(snapshot(&f, &top, MOST).unwrap(), was);
        run(&f, &p.edits, MOST).1.unwrap();
        run(&f, &read(&copy).unwrap().edits, MOST).1.unwrap();
        assert_eq!(snapshot(&f, &k("HKCU\\Software\\Exemplo\\Editor"), MOST).unwrap(), was.kids.iter().find(|x| x.0 == "Exemplo").unwrap().1.kids.iter().find(|x| x.0 == "Editor").unwrap().1);
        let p = plan(&f, read(b"REGEDIT4\n[HKEY_LOCAL_MACHINE\\SOFTWARE\\Novo]\n[-HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet]\n").unwrap(), MOST);
        assert_eq!((p.denied, p.linked), (Some(k("HKLM\\SOFTWARE")), Some(k("HKLM\\SYSTEM\\CurrentControlSet"))));
        let p = plan(&f, read(b"REGEDIT4\n[-HKEY_CLASSES_ROOT\\CLSID]\n").unwrap(), Limit(100, 1000));
        assert!(p.lost && p.edits == [Edit::Drop(k("HKCR\\CLSID"), true)]);
    }
}
