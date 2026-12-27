//! O que se fala com o servidor para ler: IMAP4rev1 (RFC 3501), com MOVE, UIDPLUS e SPECIAL-USE se houver.
use crate::wire::{Oops, Said, Wire};

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Nil,
    Text(Vec<u8>),
    List(Vec<Val>),
}
impl Val {
    pub fn str(&self) -> String {
        if let Val::Text(b) = self { String::from_utf8_lossy(b).into_owned() } else { String::new() }
    }
    pub fn list(&self) -> &[Val] {
        if let Val::List(v) = self { v } else { &[] }
    }
    fn is(&self, s: &str) -> bool {
        matches!(self, Val::Text(b) if b.eq_ignore_ascii_case(s.as_bytes()))
    }
}
/// Uma resposta inteira: a linha, e os pedaços contados que vieram no meio dela.
struct Reply {
    line: Vec<u8>,
    raw: std::collections::VecDeque<Vec<u8>>,
}
impl Reply {
    fn read(&mut self, at: &mut usize, deep: usize) -> Vec<Val> {
        let mut v = vec![];
        while let Some(&c) = self.line.get(*at) {
            match c {
                b' ' => *at += 1,
                b')' => {
                    *at += 1;
                    break;
                }
                b'(' => {
                    *at += 1;
                    if deep > 40 {
                        break;
                    }
                    let l = self.read(at, deep + 1);
                    v.push(Val::List(l));
                }
                b'"' => {
                    *at += 1;
                    let mut s = vec![];
                    while let Some(&c) = self.line.get(*at) {
                        *at += 1;
                        match c {
                            b'"' => break,
                            b'\\' => {
                                s.extend(self.line.get(*at));
                                *at += 1;
                            }
                            c => s.push(c),
                        }
                    }
                    v.push(Val::Text(s));
                }
                b'{' => {
                    while self.line.get(*at).is_some_and(|c| *c != b'}') {
                        *at += 1;
                    }
                    *at += 1;
                    v.push(Val::Text(self.raw.pop_front().unwrap_or_default()));
                }
                _ => {
                    let from = *at;
                    let mut inside = false;
                    while let Some(&c) = self.line.get(*at) {
                        match c {
                            b'[' => inside = true,
                            b']' => inside = false,
                            b' ' | b'(' | b')' if !inside => break,
                            _ => {}
                        }
                        *at += 1;
                    }
                    let w = &self.line[from..*at];
                    v.push(if w.eq_ignore_ascii_case(b"NIL") { Val::Nil } else { Val::Text(w.to_vec()) });
                }
            }
        }
        v
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Folder {
    /// O nome como o servidor o conhece.
    pub raw: String,
    pub name: String,
    pub role: Role,
}
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Role {
    Inbox,
    Flagged,
    Sent,
    Drafts,
    All,
    Junk,
    Trash,
    #[default]
    Plain,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Head {
    pub uid: u32,
    pub seen: bool,
    pub star: bool,
    pub answered: bool,
    pub size: u32,
    pub raw: Vec<u8>,
}
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Here {
    pub count: u32,
    /// Quando muda, os números das mensagens não valem mais.
    pub valid: u32,
}
pub struct Imap {
    wire: Wire,
    turn: u32,
    can: Vec<String>,
    pub here: Here,
}
/// Os nomes das pastas vêm em UTF-7 modificado: "Lixeira", "Itens enviados", "Rascunhos", "&AMk-tica".
pub fn unfold(s: &str) -> String {
    let mut o = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        o.push_str(&rest[..i]);
        let Some(end) = rest[i..].find('-') else { return s.into() };
        let code = &rest[i + 1..i + end];
        if code.is_empty() {
            o.push('&');
        } else {
            let b = crate::mime::unbase64(code.replace(',', "/").as_bytes());
            let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            o.push_str(&String::from_utf16_lossy(&u));
        }
        rest = &rest[i + end + 1..];
    }
    o + rest
}
fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}
/// Números seguidos viram faixas: 1,2,3,7 → "1:3,7".
pub fn spans(ids: &[u32]) -> String {
    let mut v = ids.to_vec();
    v.sort();
    v.dedup();
    let mut o: Vec<(u32, u32)> = vec![];
    for i in v {
        match o.last_mut() {
            Some(l) if l.1.checked_add(1) == Some(i) => l.1 = i,
            _ => o.push((i, i)),
        }
    }
    o.iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{a}:{b}") }).collect::<Vec<_>>().join(",")
}
const HEAD: &str = "BODY.PEEK[HEADER.FIELDS (DATE FROM TO CC REPLY-TO SUBJECT MESSAGE-ID REFERENCES CONTENT-TYPE)]";
/// A maior mensagem que se baixa inteira.
const MOST: usize = 60 << 20;

impl Imap {
    pub fn open(host: &str, port: u16, user: &str, word: &str) -> Said<Imap> {
        let mut i = Imap { wire: Wire::open(host, port, false)?, turn: 0, can: vec![], here: Here::default() };
        let hello = i.reply()?;
        if !hello.line.to_ascii_uppercase().starts_with(b"* OK") {
            return Err(Oops::No(String::from_utf8_lossy(&hello.line).into_owned()));
        }
        i.ability()?;
        let r = if i.has("AUTH=PLAIN") {
            let t = crate::mime::base64(format!("\0{user}\0{word}").as_bytes());
            if i.has("SASL-IR") { i.run(&[format!("AUTHENTICATE PLAIN {t}").as_bytes()]) } else { i.run(&[b"AUTHENTICATE PLAIN", t.as_bytes()]) }
        } else {
            i.run(&[format!("LOGIN {{{}}}", user.len()).as_bytes(), format!("{user} {{{}}}", word.len()).as_bytes(), word.as_bytes()])
        };
        r.map_err(|e| if let Oops::No(s) = e { Oops::Login(s) } else { e })?;
        i.ability()?;
        Ok(i)
    }
    fn ability(&mut self) -> Said<()> {
        self.can.clear();
        for mut r in self.run(&[b"CAPABILITY"])? {
            let v = r.read(&mut 2, 0);
            if v.first().is_some_and(|v| v.is("CAPABILITY")) {
                self.can = v.iter().map(|v| v.str().to_uppercase()).collect();
            }
        }
        Ok(())
    }
    pub fn has(&self, what: &str) -> bool {
        self.can.iter().any(|c| c == what)
    }
    fn reply(&mut self) -> Said<Reply> {
        let mut r = Reply { line: vec![], raw: Default::default() };
        let mut sum = 0usize;
        loop {
            r.line.extend(self.wire.line()?);
            let n = r.line.strip_suffix(b"}").and_then(|l| l.iter().rposition(|c| *c == b'{').and_then(|i| std::str::from_utf8(&l[i + 1..]).ok()?.trim_end_matches('+').parse::<usize>().ok()));
            let Some(n) = n else { return Ok(r) };
            sum = sum.saturating_add(n);
            if sum > 2 * MOST {
                return Err(Oops::Odd);
            }
            r.raw.push_back(self.wire.take(n)?);
        }
    }
    /// Manda um pedido, em pedaços se o servidor precisa dizer "pode mandar" no meio, e junta o que ele responde.
    fn run(&mut self, parts: &[&[u8]]) -> Said<Vec<Reply>> {
        self.turn += 1;
        let tag = format!("s{}", self.turn);
        let mut out = vec![];
        for (n, p) in parts.iter().enumerate() {
            let mut b = if n == 0 { format!("{tag} ").into_bytes() } else { vec![] };
            b.extend(*p);
            b.extend(b"\r\n");
            self.wire.send(&b)?;
            loop {
                let r = self.reply()?;
                if r.line.starts_with(b"+") {
                    if n + 1 < parts.len() {
                        break;
                    }
                    // Um "+" fora de hora é o servidor explicando por que recusou: a linha vazia pede a resposta final.
                    self.wire.send(b"\r\n")?;
                    continue;
                }
                if let Some(end) = r.line.strip_prefix(tag.as_bytes()).filter(|l| l.first() == Some(&b' ')) {
                    let s = String::from_utf8_lossy(&end[1..]).into_owned();
                    let (word, say) = s.split_once(' ').unwrap_or((&s, ""));
                    return if word.eq_ignore_ascii_case("OK") { Ok(out) } else { Err(Oops::No(say.trim().into())) };
                }
                if r.line.to_ascii_uppercase().starts_with(b"* BYE") {
                    return Err(Oops::Net);
                }
                out.push(r);
            }
        }
        Err(Oops::Odd)
    }
    pub fn folders(&mut self) -> Said<Vec<Folder>> {
        let mut all = vec![];
        for mut r in self.run(&[b"LIST \"\" \"*\""])? {
            let v = r.read(&mut 2, 0);
            let [kind, flags, by, name, ..] = &v[..] else { continue };
            if !kind.is("LIST") {
                continue;
            }
            let has = |s: &str| flags.list().iter().any(|f| f.is(s));
            if has("\\Noselect") || has("\\NonExistent") {
                continue;
            }
            let raw = name.str();
            let last = raw.rsplit(by.str().chars().next().unwrap_or('/')).next().unwrap_or(&raw);
            let role = if raw.eq_ignore_ascii_case("INBOX") {
                Role::Inbox
            } else {
                [("\\Flagged", Role::Flagged), ("\\Sent", Role::Sent), ("\\Drafts", Role::Drafts), ("\\All", Role::All), ("\\Junk", Role::Junk), ("\\Trash", Role::Trash)].into_iter().find(|r| has(r.0)).map_or(Role::Plain, |r| r.1)
            };
            all.push(Folder { name: unfold(last), role, raw });
        }
        // Servidores antigos não dizem para que serve cada pasta.
        for (role, names) in [(Role::Sent, &["sent", "sent items", "sent messages", "enviados", "itens enviados", "enviadas"][..]), (Role::Drafts, &["drafts", "rascunhos"]), (Role::Junk, &["junk", "spam", "junk e-mail", "lixo eletronico"]), (Role::Trash, &["trash", "deleted", "deleted items", "deleted messages", "lixeira", "itens excluidos"])] {
            if !all.iter().any(|f| f.role == role) {
                if let Some(f) = all.iter_mut().find(|f| f.role == Role::Plain && names.contains(&smooth_base::files::plain(&f.name).as_str())) {
                    f.role = role;
                }
            }
        }
        all.sort_by_key(|f| (f.role as u8, smooth_base::files::plain(&f.name)));
        Ok(all)
    }
    pub fn select(&mut self, raw: &str) -> Said<Here> {
        let mut h = Here::default();
        for mut r in self.run(&[format!("SELECT {}", quote(raw)).as_bytes()])? {
            let s = String::from_utf8_lossy(&r.line).to_uppercase();
            if let Some(n) = s.find("[UIDVALIDITY ").and_then(|i| s[i + 13..].split(']').next()?.trim().parse().ok()) {
                h.valid = n;
            }
            let v = r.read(&mut 2, 0);
            if v.get(1).is_some_and(|v| v.is("EXISTS")) {
                h.count = v[0].str().parse().unwrap_or(0);
            }
        }
        self.here = h;
        Ok(h)
    }
    /// Quantas mensagens há agora na pasta aberta, sem abrir de novo.
    pub fn beat(&mut self) -> Said<u32> {
        for mut r in self.run(&[b"NOOP"])? {
            let v = r.read(&mut 2, 0);
            if v.get(1).is_some_and(|v| v.is("EXISTS")) {
                self.here.count = v[0].str().parse().unwrap_or(self.here.count);
            } else if v.get(1).is_some_and(|v| v.is("EXPUNGE")) {
                self.here.count = self.here.count.saturating_sub(1);
            }
        }
        Ok(self.here.count)
    }
    pub fn unread(&mut self, raw: &str) -> Said<u32> {
        for mut r in self.run(&[format!("STATUS {} (UNSEEN)", quote(raw)).as_bytes()])? {
            let v = r.read(&mut 2, 0);
            if let Some(l) = v.get(2).filter(|_| v[0].is("STATUS")) {
                return Ok(l.list().get(1).and_then(|n| n.str().parse().ok()).unwrap_or(0));
            }
        }
        Ok(0)
    }
    fn fetch(&mut self, what: String) -> Said<Vec<Head>> {
        let mut all = vec![];
        for mut r in self.run(&[what.as_bytes()])? {
            let v = r.read(&mut 2, 0);
            if !v.get(1).is_some_and(|v| v.is("FETCH")) {
                continue;
            }
            let mut h = Head::default();
            for p in v.get(2).map_or(&[][..], Val::list).chunks(2) {
                let [k, x] = p else { continue };
                let k = k.str().to_uppercase();
                match k.as_str() {
                    "UID" => h.uid = x.str().parse().unwrap_or(0),
                    "RFC822.SIZE" => h.size = x.str().parse().unwrap_or(0),
                    "FLAGS" => {
                        let has = |s: &str| x.list().iter().any(|f| f.is(s));
                        (h.seen, h.star, h.answered) = (has("\\Seen"), has("\\Flagged"), has("\\Answered"));
                        if has("\\Deleted") {
                            h.uid = 0;
                            break;
                        }
                    }
                    _ if k.starts_with("BODY[") => {
                        if let Val::Text(b) = x {
                            h.raw = b.clone();
                        }
                    }
                    _ => {}
                }
            }
            if h.uid != 0 {
                all.push(h);
            }
        }
        Ok(all)
    }
    /// Os números e as marcas das `n` mais novas.
    pub fn newest(&mut self, n: u32) -> Said<Vec<Head>> {
        let c = self.here.count;
        if c == 0 {
            return Ok(vec![]);
        }
        self.fetch(format!("FETCH {}:{c} (UID FLAGS)", c.saturating_sub(n.max(1) - 1).max(1)))
    }
    pub fn heads(&mut self, ids: &[u32]) -> Said<Vec<Head>> {
        let mut all = vec![];
        for part in ids.chunks(100) {
            all.extend(self.fetch(format!("UID FETCH {} (UID FLAGS RFC822.SIZE {HEAD})", spans(part)))?);
        }
        Ok(all)
    }
    /// A mensagem inteira, sem marcar como lida.
    pub fn whole(&mut self, id: u32) -> Said<Vec<u8>> {
        let h = self.fetch(format!("UID FETCH {id} (UID FLAGS RFC822.SIZE)"))?.into_iter().find(|h| h.uid == id).ok_or(Oops::Odd)?;
        if h.size as usize > MOST {
            return Err(Oops::Odd);
        }
        self.fetch(format!("UID FETCH {id} (UID BODY.PEEK[])"))?.into_iter().find(|h| h.uid == id).map(|h| h.raw).ok_or(Oops::Odd)
    }
    pub fn flag(&mut self, ids: &[u32], flag: &str, on: bool) -> Said<()> {
        if ids.is_empty() {
            return Ok(());
        }
        self.run(&[format!("UID STORE {} {}FLAGS.SILENT ({flag})", spans(ids), if on { '+' } else { '-' }).as_bytes()]).map(|_| ())
    }
    pub fn send_to(&mut self, ids: &[u32], raw: &str) -> Said<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let ids = spans(ids);
        if self.has("MOVE") {
            return self.run(&[format!("UID MOVE {ids} {}", quote(raw)).as_bytes()]).map(|_| ());
        }
        self.run(&[format!("UID COPY {ids} {}", quote(raw)).as_bytes()])?;
        self.run(&[format!("UID STORE {ids} +FLAGS.SILENT (\\Deleted)").as_bytes()])?;
        self.sweep(&ids)
    }
    /// Apaga de vez, e só estas: sem UIDPLUS elas ficam marcadas, porque o EXPUNGE comum levaria junto o que outro programa marcou.
    pub fn erase(&mut self, ids: &[u32]) -> Said<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let ids = spans(ids);
        self.run(&[format!("UID STORE {ids} +FLAGS.SILENT (\\Deleted)").as_bytes()])?;
        self.sweep(&ids)
    }
    fn sweep(&mut self, ids: &str) -> Said<()> {
        if self.has("UIDPLUS") {
            self.run(&[format!("UID EXPUNGE {ids}").as_bytes()])?;
        }
        Ok(())
    }
    /// Os números das que têm estas palavras, das mais velhas para as mais novas.
    pub fn search(&mut self, what: &str) -> Said<Vec<u32>> {
        let what = what.replace(['\r', '\n'], " ");
        let r = self.run(&[format!("UID SEARCH CHARSET UTF-8 TEXT {{{}}}", what.len()).as_bytes(), what.as_bytes()])?;
        let mut all = vec![];
        for mut r in r {
            let v = r.read(&mut 2, 0);
            if v.first().is_some_and(|v| v.is("SEARCH")) {
                all.extend(v[1..].iter().filter_map(|v| v.str().parse::<u32>().ok()));
            }
        }
        all.sort();
        Ok(all)
    }
    pub fn put(&mut self, raw: &str, flags: &str, letter: &[u8]) -> Said<()> {
        self.run(&[format!("APPEND {} ({flags}) {{{}}}", quote(raw), letter.len()).as_bytes(), letter]).map(|_| ())
    }
    pub fn bye(mut self) {
        let _ = self.wire.send(b"bye LOGOUT\r\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn respostas() {
        let mut r = Reply { line: br#"* 12 FETCH (UID 7 FLAGS (\Seen $X) BODY[HEADER.FIELDS (DATE FROM)] {5} X NIL Y "a \"b\" (c")"#.to_vec(), raw: [b"abc)(".to_vec()].into() };
        let v = r.read(&mut 2, 0);
        let l = v[2].list();
        assert_eq!((v[0].str().as_str(), l.len(), l[3].list().len()), ("12", 10, 2));
        assert_eq!((l[4].str().as_str(), &l[5], &l[7], l[9].str().as_str()), ("BODY[HEADER.FIELDS (DATE FROM)]", &Val::Text(b"abc)(".to_vec()), &Val::Nil, "a \"b\" (c"));
        // Lixo não derruba.
        for s in ["", "* ", "* (((((", "* \"abc", "* {9", "* )", "* a[b c", "* \"\\"] {
            let n = 2.min(s.len());
            Reply { line: s.as_bytes().to_vec(), raw: Default::default() }.read(&mut { n }, 0);
        }
        Reply { line: vec![b'('; 100_000], raw: Default::default() }.read(&mut 0, 0);
    }
    #[test]
    fn nomes_e_faixas() {
        assert_eq!(unfold("[Gmail]/Lixo eletr&APQ-nico"), "[Gmail]/Lixo eletrônico");
        assert_eq!(unfold("A &- B &ZeVnLIqe-"), "A & B 日本語");
        assert_eq!(unfold("solto & fim"), "solto & fim");
        assert_eq!(spans(&[7, 1, 3, 2, 2, 9, 10]), "1:3,7,9:10");
        assert_eq!(quote(r#"a"b\c"#), r#""a\"b\\c""#);
    }
}
