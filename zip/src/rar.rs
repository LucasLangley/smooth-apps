//! Rar com senha, no formato de 2013 para cá (rar5). Aqui só se tira a cifra: a cópia aberta do
//! arquivo é montada na hora, aos pedaços, e quem a lê é o leitor do Windows.
use crate::blake::Blake;
use crate::chain::{missing, Chain};
use crate::crc;
use crate::lock::{wrong, Cbc};
use crate::other::{Pour, Reel};
use crate::read::{bad, Item, Why};
use std::ffi::c_void;
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom};
use std::path::Path;
use windows::Win32::Security::Cryptography::*;

const SIGN: &[u8] = b"Rar!\x1a\x07\x01\x00";
fn broken() -> Error {
    bad("o rar está estragado")
}
/// Como um pedaço foi trancado.
#[derive(Clone, PartialEq)]
struct Lock {
    salt: [u8; 16],
    power: u8,
    /// Para saber se a senha é a certa; quase todos têm.
    check: Option<[u8; 8]>,
}
/// O que sai da senha: a chave, e o tempero das somas.
struct Keys {
    aes: [u8; 32],
    sum: [u8; 32],
}
impl Lock {
    fn keys(&self, key: &str) -> Result<Keys> {
        // Mais do que isto o próprio WinRAR recusa.
        if self.power > 24 {
            return Err(broken());
        }
        let turn = |more: u64| -> Result<[u8; 32]> {
            let mut o = [0; 32];
            unsafe { BCryptDeriveKeyPBKDF2(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(key.as_bytes()), Some(&self.salt), (1 << self.power) + more, &mut o, 0) }.ok().map_err(|_| Error::other("o Windows não fez a conta da senha"))?;
            Ok(o)
        };
        if let Some(c) = self.check {
            let mut mine = [0u8; 8];
            turn(32)?.iter().enumerate().for_each(|(i, b)| mine[i % 8] ^= b);
            if mine != c {
                return Err(wrong());
            }
        }
        Ok(Keys { aes: turn(0)?, sum: turn(16)? })
    }
}
/// O que se sabe de um arquivo de dentro.
#[derive(Clone)]
struct Piece {
    lock: Option<Lock>,
    /// As somas dos dados, a que houver, e se elas também dependem da senha.
    crc: Option<u32>,
    blake: Option<[u8; 32]>,
    salted: bool,
}
#[derive(Clone)]
enum Part {
    Head(Vec<u8>),
    /// O cabeçalho de um arquivo compactado e trancado: o tamanho certo dos dados que vêm a
    /// seguir, sem o enchimento da cifra, só se descobre com a senha.
    Late { flags: u64, extra: Vec<u8>, body: Vec<u8> },
    /// Onde está, aos pedaços, quanto ocupa e quanto disso interessa.
    Data { segs: Vec<Seg>, size: u64, give: u64, lock: Option<(Lock, [u8; 16])> },
}
/// Onde começa e quanto ocupa.
type Seg = (u64, u64);
pub(crate) struct Book {
    /// O nome parece de pedaço, mas é um arquivo inteiro.
    alone: bool,
    parts: Vec<Part>,
    pieces: Vec<Piece>,
    /// Só os cabeçalhos, sem dado nenhum: num rar sólido, o leitor descompactaria tudo só para
    /// passar de um nome ao outro.
    names: Vec<u8>,
}

/// Os campos de um cabeçalho. Nada nele é de confiança.
struct Text<'a>(&'a [u8]);
impl<'a> Text<'a> {
    fn cut(&mut self, n: u64) -> Result<&'a [u8]> {
        let n = usize::try_from(n).ok().filter(|n| *n <= self.0.len()).ok_or_else(broken)?;
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn num(&mut self) -> Result<u64> {
        let mut v = 0u64;
        for i in 0..10 {
            let b = self.cut(1)?[0];
            v |= ((b & 127) as u64).checked_shl(i * 7).unwrap_or(0);
            if b < 128 {
                return Ok(v);
            }
        }
        Err(broken())
    }
    fn four(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.cut(4)?.try_into().unwrap()))
    }
    /// O sal e a prova, iguais no arquivo e no cabeçalho.
    fn lock(&mut self, flags: u64, iv: bool) -> Result<(Lock, [u8; 16])> {
        let power = self.cut(1)?[0];
        let salt = self.cut(16)?.try_into().unwrap();
        let start = if iv { self.cut(16)?.try_into().unwrap() } else { [0; 16] };
        let mut check = None;
        if flags & 1 != 0 {
            let c: [u8; 8] = self.cut(8)?.try_into().unwrap();
            let sum = self.cut(4)?;
            let mut h = [0; 32];
            let ok = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, &c, &mut h) }.is_ok();
            // Uma prova estragada não prova nada.
            check = (ok && h[..4] == *sum).then_some(c);
        }
        Ok((Lock { salt, power, check }, start))
    }
}
fn put(o: &mut Vec<u8>, mut v: u64) {
    while v > 127 {
        o.push(v as u8 | 128);
        v >>= 7;
    }
    o.push(v as u8);
}
/// Um cabeçalho outra vez inteiro, com o tamanho e a soma.
fn head(kind: u64, flags: u64, extra: &[u8], data: u64, body: &[u8]) -> Vec<u8> {
    let mut b = vec![];
    put(&mut b, kind);
    // "Tem dados, e são zero" é diferente de não ter: sem a marca, o leitor recusa o arquivo.
    let some = data > 0 || flags & 2 != 0;
    put(&mut b, flags & !3 | !extra.is_empty() as u64 | some as u64 * 2);
    if !extra.is_empty() {
        put(&mut b, extra.len() as u64);
    }
    if some {
        put(&mut b, data);
    }
    b.extend_from_slice(body);
    b.extend_from_slice(extra);
    let mut o = vec![];
    put(&mut o, b.len() as u64);
    o.extend(b);
    let mut all = crc(0, &o).to_le_bytes().to_vec();
    all.extend(o);
    all
}
/// Separa a cifra do resto do que acompanha um cabeçalho: a chave, o começo, e se a soma é temperada.
type Shut = (Lock, [u8; 16], bool);
fn sort(extra: &[u8]) -> Result<(Vec<(u64, &[u8])>, Option<Shut>)> {
    let (mut left, mut lock, mut e) = (vec![], None, Text(extra));
    while !e.0.is_empty() {
        let n = e.num()?;
        let r = e.cut(n)?;
        let mut t = Text(r);
        match t.num()? {
            1 => {
                let (version, how) = (t.num()?, t.num()?);
                if version != 0 {
                    return Err(Error::new(ErrorKind::Unsupported, "usa uma cifra que este programa não conhece"));
                }
                let (l, iv) = t.lock(how, true)?;
                lock = Some((l, iv, how & 2 != 0));
            }
            kind => left.push((kind, r)),
        }
    }
    Ok((left, lock))
}
/// O cabeçalho que começa em `at`, e onde ele acaba. Nada no fim do arquivo.
fn take(f: &mut Chain, at: u64, keys: Option<&Keys>) -> Result<Option<(Vec<u8>, u64)>> {
    f.seek(SeekFrom::Start(at))?;
    let mut raw = vec![];
    let mut more = |raw: &mut Vec<u8>, n: usize| -> Result<usize> {
        let had = raw.len();
        Read::by_ref(f).take(n as u64).read_to_end(raw)?;
        Ok(raw.len() - had)
    };
    // Quatro da soma e até três do tamanho.
    let size = |b: &[u8]| -> Result<usize> {
        let mut t = Text(&b[4..b.len().min(7)]);
        let had = t.0.len();
        let n = t.num()? as usize;
        if n == 0 || n > 2 << 20 { Err(broken()) } else { Ok(4 + had - t.0.len() + n) }
    };
    let (b, end) = match keys {
        None => {
            if more(&mut raw, 7)? < 7 {
                return Ok(None);
            }
            let n = size(&raw)?;
            if n > 7 && more(&mut raw, n - 7)? < n - 7 {
                return Err(broken());
            }
            (raw, at + n as u64)
        }
        Some(k) => {
            if more(&mut raw, 32)? < 32 {
                return Ok(None);
            }
            let mut c = Cbc::new(&k.aes, raw[..16].try_into().unwrap())?;
            let mut b = c.open(&raw[16..])?;
            let n = size(&b)?;
            let left = n.next_multiple_of(16) - 16;
            let mut rest = vec![];
            if more(&mut rest, left)? < left {
                return Err(broken());
            }
            b.extend(c.open(&rest)?);
            b.truncate(n);
            (b, at + 32 + left as u64)
        }
    };
    let n = size(&b)?;
    if u32::from_le_bytes(b[..4].try_into().unwrap()) != crc(0, &b[4..n]) {
        return Err(broken());
    }
    let skip = b[4..].iter().position(|b| *b < 128).unwrap_or(0) + 5;
    Ok(Some((b[skip..n].to_vec(), end)))
}

impl Book {
    /// Nada se é de um tipo que não conhecemos: aí o Windows tenta. Os sem senha também passam por
    /// aqui, porque o leitor dele não confere a soma do que não foi compactado.
    pub fn open(p: &Path, key: Option<&str>) -> Result<Option<(Book, Vec<Item>)>> {
        // Cortado às cegas, `x.rar.001` já chega aqui como um arquivo só.
        let sliced = crate::chain::sliced(p).is_some();
        let f = Chain::open(p)?;
        let vols = if sliced { vec![(0, f.len())] } else { f.spans() };
        Book::scan(p, f, vols, key, false)
    }
    fn scan(p: &Path, mut f: Chain, vols: Vec<(u64, u64)>, key: Option<&str>, alone: bool) -> Result<Option<(Book, Vec<Item>)>> {
        let mut b = Book { alone, parts: vec![Part::Head(SIGN.to_vec())], pieces: vec![], names: SIGN.to_vec() };
        let mut known: Vec<(Lock, Keys)> = vec![];
        // O arquivo que começou num pedaço e segue no próximo: onde está, e o primeiro cabeçalho.
        let mut hold: Option<(Vec<Seg>, Vec<u8>)> = None;
        let (mut more, mut done, mut hidden) = (false, false, false);
        for (n, (start, all)) in vols.iter().copied().enumerate() {
            let mut s = [0; 8];
            f.seek(SeekFrom::Start(start))?;
            if all - start < 8 || f.read_exact(&mut s).is_err() || s != SIGN {
                return if n == 0 { Ok(None) } else { Err(broken()) };
            }
            let (mut at, mut keys) = (start + 8, None);
            more = false;
            while at < all {
                let (h, end) = match take(&mut f, at, keys.map(|i: usize| &known[i].1)) {
                    Ok(Some(h)) => h,
                    Ok(None) => break,
                    // Cortado no meio: o que veio antes ainda serve.
                    Err(_) if !b.pieces.is_empty() => break,
                    Err(e) => return Err(e),
                };
                let mut t = Text(&h);
                let (kind, flags) = (t.num()?, t.num()?);
                let extra = if flags & 1 != 0 { t.num()? } else { 0 };
                let data = if flags & 2 != 0 { t.num()? } else { 0 };
                let body = t.cut((t.0.len() as u64).checked_sub(extra).ok_or_else(broken)?)?;
                let extra = t.0;
                at = end.checked_add(data).ok_or_else(broken)?;
                match kind {
                    // Daqui em diante até os nomes estão trancados.
                    4 => {
                        let mut t = Text(body);
                        let (version, how) = (t.num()?, t.num()?);
                        if version != 0 {
                            return Ok(None);
                        }
                        let key = key.ok_or_else(|| Error::new(ErrorKind::PermissionDenied, crate::NO_KEY))?;
                        let l = t.lock(how, false)?.0;
                        let i = match known.iter().position(|k| k.0 == l) {
                            Some(i) => i,
                            None => {
                                let k = l.keys(key)?;
                                // Sem a prova, só o primeiro cabeçalho diz se a senha é esta.
                                if l.check.is_none() && !matches!(take(&mut f, at, Some(&k)), Ok(Some(_))) {
                                    return Err(wrong());
                                }
                                known.push((l, k));
                                known.len() - 1
                            }
                        };
                        (keys, hidden) = (Some(i), true);
                    }
                    1 => {
                        let mut t = Text(body);
                        let how = t.num()?;
                        if how & 1 == 0 && vols.len() > 1 {
                            // O nome enganou: são arquivos inteiros, cada um por si.
                            let f = Chain::one(p)?;
                            let v = f.spans();
                            return Book::scan(p, f, v, key, true);
                        }
                        let number = if how & 2 != 0 { t.num()? } else { 0 };
                        if how & 1 != 0 && number != n as u64 {
                            return Err(missing());
                        }
                        if n == 0 {
                            // Daqui sai um arquivo só. No índice, sem dados, não há como ser sólido.
                            for (names, how) in [(false, how & !3), (true, how & !7)] {
                                let mut o = vec![];
                                put(&mut o, how);
                                o.extend_from_slice(t.0);
                                let h = head(1, flags, &[], 0, &o);
                                if names { b.names.extend(h) } else { b.parts.push(Part::Head(h)) }
                            }
                        }
                    }
                    2 => {
                        let (before, after) = (flags & 8 != 0, flags & 16 != 0);
                        if before != hold.is_some() {
                            return Err(if vols.len() > 1 { broken() } else { missing() });
                        }
                        let (mut segs, first) = hold.take().unwrap_or_else(|| (vec![], extra.to_vec()));
                        segs.push((end, data.min(all.saturating_sub(end))));
                        if after {
                            hold = Some((segs, first));
                        } else {
                            b.file(flags & !24, extra, &first, segs, data, body)?;
                        }
                    }
                    5 => {
                        more = Text(body).num()? & 1 != 0;
                        done = true;
                        break;
                    }
                    // Recuperação, comentários e o índice de abrir depressa: nada disso faz falta.
                    _ => {}
                }
            }
        }
        if more || hold.is_some() {
            return Err(missing());
        }
        if done {
            let h = head(5, 0, &[], 0, &[0]);
            b.names.extend(&h);
            b.parts.push(Part::Head(h));
        }
        let mut items = crate::other::list_of(&Reel::over(View::new(f, vec![Part::Head(b.names.clone())], None))?)?;
        for i in &mut items {
            let locked = b.pieces.get(i.at as usize).is_some_and(|p| p.lock.is_some()) || hidden;
            i.shut = (locked && !i.dir).then_some(Why::Locked);
        }
        Ok(Some((b, items)))
    }
    /// `extra` e `body` são os do último pedaço, onde está a soma do arquivo todo; `first` é o
    /// `extra` do primeiro, de onde a cifra começa. `last` é quanto o último diz que ocupa.
    fn file(&mut self, flags: u64, extra: &[u8], first: &[u8], segs: Vec<Seg>, last: u64, body: &[u8]) -> Result<()> {
        let mut t = Text(body);
        let (how, size, look) = (t.num()?, t.num()?, t.num()?);
        let time = if how & 2 != 0 { Some(t.four()?) } else { None };
        let sum = if how & 4 != 0 { Some(t.four()?) } else { None };
        let rest = t.0;
        let mut t = Text(rest);
        let pack = t.num()?;
        let method = pack >> 7 & 7;
        let (left, salted) = sort(extra)?;
        let salted = salted.is_some_and(|l| l.2);
        let lock = sort(first)?.1.map(|l| (l.0, l.1));
        let (mut o, mut x, mut blake) = (vec![], vec![], None);
        for (kind, r) in left {
            // Temperada com a senha, o leitor a acharia errada; e sem compactação ele nem a olha.
            if kind == 2 {
                let mut t = Text(r);
                if (t.num()?, t.num()?) == (2, 0) {
                    blake = Some(t.cut(32)?.try_into().unwrap());
                }
            } else {
                put(&mut x, r.len() as u64);
                x.extend_from_slice(r);
            }
        }
        put(&mut o, if lock.is_some() { how & !4 } else { how });
        put(&mut o, size);
        put(&mut o, look);
        o.extend(time.into_iter().flat_map(u32::to_le_bytes));
        o.extend(sum.filter(|_| lock.is_none()).into_iter().flat_map(u32::to_le_bytes));
        let mut n = o.clone();
        put(&mut n, pack & !0x40);
        n.extend_from_slice(t.0);
        // Um arquivo sem dado nenhum o leitor recusa: vai um byte, que ele pula.
        let one = (how & 1 == 0) as usize;
        self.names.extend(head(2, flags, &x, one as u64, &n));
        self.names.extend(&[0u8][..one]);
        o.extend_from_slice(rest);
        let there: u64 = segs.iter().map(|s| s.1).sum();
        let data = there - segs.last().map_or(0, |s| s.1) + last;
        // Sem compactação, o que completa o último bloco da cifra sairia junto.
        let give = if lock.is_some() && method == 0 { size.min(data) } else { data };
        self.parts.push(if lock.is_some() && method > 0 && give > 0 { Part::Late { flags, extra: x, body: o } } else { Part::Head(head(2, flags, &x, give, &o)) });
        if give > 0 {
            self.parts.push(Part::Data { segs, size: there, give, lock: lock.clone() });
        }
        self.pieces.push(Piece { lock: lock.map(|l| l.0), crc: sum, blake, salted });
        Ok(())
    }
    fn view(&self, p: &Path, key: Option<&str>) -> Result<Box<View>> {
        Ok(View::new(if self.alone { Chain::one(p)? } else { Chain::open(p)? }, self.parts.clone(), key))
    }
    /// Se a senha errada se denuncia sozinha, sem ser pelos dados saírem estragados.
    pub fn proves(&self) -> bool {
        self.pieces.iter().filter_map(|p| p.lock.as_ref()).all(|l| l.check.is_some())
    }
    /// Como `other::walk`.
    pub fn walk(&self, p: &Path, key: Option<&str>, items: &[&Item], each: &mut dyn FnMut(&Item, Pour) -> Result<()>) -> Result<()> {
        let mut known: Vec<(Lock, Keys)> = vec![];
        crate::other::walk_of(&Reel::over(self.view(p, key)?)?, items, &mut |i, pour| {
            let Some(piece) = self.pieces.get(i.at as usize) else { return each(i, pour) };
            each(i, &mut |out| {
                if let Some(l) = &piece.lock {
                    let key = key.ok_or_else(|| Error::new(ErrorKind::PermissionDenied, crate::NO_KEY))?;
                    if !known.iter().any(|k| k.0 == *l) {
                        known.push((l.clone(), l.keys(key)?));
                    }
                }
                let (mut c, mut long) = (0, piece.blake.map(|_| Blake::new()));
                pour(&mut |b| {
                    c = crc(c, b);
                    if let Some(l) = &mut long {
                        l.add(b);
                    }
                    out(b)
                })?;
                let mut long = long.map(Blake::end);
                if let Some((_, k)) = known.iter().find(|k| piece.salted && Some(&k.0) == piece.lock.as_ref()) {
                    let salt = |v: &[u8]| -> Result<[u8; 32]> {
                        let mut h = [0; 32];
                        unsafe { BCryptHash(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(&k.sum), v, &mut h) }.ok().map_err(|_| Error::other("o Windows não conferiu os dados"))?;
                        Ok(h)
                    };
                    long = long.map(|l| salt(&l)).transpose()?;
                    c = salt(&c.to_le_bytes())?.chunks_exact(4).fold(0, |c, b| c ^ u32::from_le_bytes(b.try_into().unwrap()));
                }
                if piece.crc.is_some_and(|x| x != c) || piece.blake != long { Err(bad("os dados estão estragados")) } else { Ok(()) }
            })
        })
    }
}

/// Enche `b` a partir de `pos`, contado como se os pedaços fossem um só.
fn pull(f: &mut Chain, segs: &[Seg], mut pos: u64, mut b: &mut [u8]) -> Result<()> {
    for (at, size) in segs {
        if pos >= *size {
            pos -= size;
            continue;
        }
        let (now, rest) = b.split_at_mut((size - pos).min(b.len() as u64) as usize);
        f.seek(SeekFrom::Start(at + pos))?;
        f.read_exact(now)?;
        (b, pos) = (rest, 0);
        if b.is_empty() {
            break;
        }
    }
    if b.is_empty() { Ok(()) } else { Err(broken()) }
}
/// O rar como seria sem a senha, e num pedaço só, do começo ao fim.
pub(crate) struct View {
    f: Chain,
    parts: Vec<Part>,
    /// Em que parte está, e quanto dela já foi.
    at: usize,
    gone: u64,
    key: Option<String>,
    known: Vec<(Lock, Keys)>,
    now: Option<Cbc>,
    blank: bool,
    buf: Vec<u8>,
    pub oops: Option<Error>,
}
impl View {
    fn new(f: Chain, parts: Vec<Part>, key: Option<&str>) -> Box<View> {
        Box::new(View { f, parts, at: 0, gone: 0, key: key.map(Into::into), known: vec![], now: None, blank: false, buf: vec![], oops: None })
    }
    /// A cifra aberta do começo dos dados, ou nada sem a senha certa.
    fn unlock(&mut self, l: &Lock, iv: [u8; 16]) -> Result<Option<Cbc>> {
        let Some(key) = self.key.as_deref() else { return Ok(None) };
        if !self.known.iter().any(|k| k.0 == *l) {
            match l.keys(key) {
                Ok(k) => self.known.push((l.clone(), k)),
                Err(e) if e.kind() == ErrorKind::PermissionDenied => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        self.known.iter().find(|k| k.0 == *l).map(|k| Cbc::new(&k.1.aes, iv)).transpose()
    }
    /// Onde os dados compactados acabam: segue de bloco em bloco até o que se diz o último.
    fn exact(&mut self, segs: &[Seg], size: u64, mut c: Cbc, iv: [u8; 16]) -> Option<u64> {
        let mut pos = 0u64;
        loop {
            let from = pos / 16 * 16;
            let mut raw = [0u8; 48];
            // Um bloco antes, que é de onde a cifra continua.
            let back = if from == 0 { 0 } else { 16 };
            let n = (size - from).min(32) as usize;
            pull(&mut self.f, segs, from - back, &mut raw[16 - back as usize..16 + n]).ok()?;
            c.jump(if from == 0 { iv } else { raw[..16].try_into().unwrap() });
            let b = c.open(&raw[16..16 + n]).ok()?;
            let b = &b[(pos - from) as usize..];
            let flags = *b.first()?;
            let many = (flags >> 3 & 3) as usize + 1;
            let long = b.get(2..2 + many).filter(|_| many < 4)?;
            if long.iter().fold(0x5a ^ flags, |c, b| c ^ b) != b[1] {
                return None;
            }
            pos += 2 + many as u64 + long.iter().rev().fold(0, |n, b| n << 8 | *b as u64);
            if flags & 0x40 != 0 {
                return (pos <= size).then_some(pos);
            }
            if pos >= size {
                return None;
            }
        }
    }
    fn next(&mut self) -> Result<()> {
        let Some(part) = self.parts.get(self.at) else {
            self.buf.clear();
            return Ok(());
        };
        let (segs, size, give, lock) = match part {
            Part::Head(h) => {
                self.buf.clone_from(h);
                self.at += 1;
                return Ok(());
            }
            Part::Late { flags, extra, body } => {
                let (flags, extra, body) = (*flags, extra.clone(), body.clone());
                let Some(Part::Data { segs, size, give, lock: Some((l, iv)) }) = self.parts.get(self.at + 1).cloned() else { return Err(broken()) };
                let real = match self.unlock(&l, iv)? {
                    Some(c) => self.exact(&segs, size, c, iv).unwrap_or(give),
                    None => give,
                };
                if let Some(Part::Data { give, .. }) = self.parts.get_mut(self.at + 1) {
                    *give = real;
                }
                self.buf = head(2, flags, &extra, real, &body);
                self.at += 1;
                return Ok(());
            }
            Part::Data { segs, size, give, lock } => (segs.clone(), *size, *give, lock.clone()),
        };
        if self.gone == 0 {
            (self.now, self.blank) = (None, false);
            if let Some((l, iv)) = lock {
                // O leitor espia os dados já ao abrir. Sem a senha certa recebe zeros: quem pede o
                // conteúdo já passou pela conferência em `walk`.
                self.now = self.unlock(&l, iv)?;
                self.blank = self.now.is_none();
            }
        }
        let n = (size.saturating_sub(self.gone)).min(1 << 16) as usize;
        self.buf.resize(n, 0);
        if self.blank {
            self.buf.fill(0);
        } else {
            pull(&mut self.f, &segs, self.gone, &mut self.buf)?;
        }
        if n == 0 || self.now.is_some() && n % 16 != 0 {
            return Err(broken());
        }
        if let Some(c) = &mut self.now {
            self.buf = c.open(&self.buf)?;
        }
        self.buf.truncate((give - self.gone).min(n as u64) as usize);
        self.gone += self.buf.len() as u64;
        if self.gone >= give {
            (self.at, self.gone) = (self.at + 1, 0);
        }
        Ok(())
    }
    /// O que o leitor do Windows chama. `me` é um `View` que só ele usa enquanto lê.
    pub unsafe extern "C" fn read(_: *mut c_void, me: *mut c_void, out: *mut *const c_void) -> isize {
        let me = &mut *(me as *mut View);
        match me.next() {
            Ok(()) => {
                *out = me.buf.as_ptr() as _;
                me.buf.len() as isize
            }
            Err(e) => {
                me.oops = Some(e);
                -30
            }
        }
    }
    /// Pular os dados que ninguém pediu poupa abrir a cifra deles.
    pub unsafe extern "C" fn skip(_: *mut c_void, me: *mut c_void, want: i64) -> i64 {
        let me = &mut *(me as *mut View);
        match me.parts.get(me.at) {
            Some(Part::Data { give, .. }) if want as u64 >= give - me.gone && want > 0 => {
                let n = give - me.gone;
                (me.at, me.gone) = (me.at + 1, 0);
                n as i64
            }
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Archive, NO_KEY};
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};
    const RAR: &str = "C:\\Program Files\\WinRAR\\Rar.exe";
    fn make(d: &Path, how: &[&str], name: &str) -> PathBuf {
        let o = std::process::Command::new(RAR).current_dir(d).args(["a", "-r", "-idq"]).args(how).args([name, "Coisas"]).output().unwrap();
        assert!(o.status.success(), "{how:?}");
        d.join(name)
    }
    fn place(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-rar-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Coisas/vazia")).unwrap();
        std::fs::write(d.join("Coisas/ação.txt"), "olá é").unwrap();
        std::fs::write(d.join("Coisas/vazio.txt"), "").unwrap();
        let mut x = 1u32;
        let big: Vec<u8> = (0..900_000u32)
            .map(|i| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if i < 500_000 { (i / 700 * (i % 90)) as u8 } else { (x >> 24) as u8 }
            })
            .collect();
        std::fs::write(d.join("Coisas/grande.bin"), big).unwrap();
        std::fs::copy("C:\\Windows\\System32\\cmd.exe", d.join("Coisas/prog.exe")).unwrap();
        d
    }
    #[test]
    #[ignore = "precisa do WinRAR"]
    fn abre_os_do_winrar() {
        let d = place("a");
        for (n, w) in [&[][..], &["-s"], &["-m0"], &["-m5", "-md4m"], &["-htb"], &["-rr5"], &["-s", "-qo+"]].iter().enumerate() {
            for hide in [false, true] {
                let mut how = w.to_vec();
                how.push(if hide { "-hpse gredo1" } else { "-pse gredo1" });
                let z = make(&d, &how, &format!("{n}{hide}.rar"));
                let key = "se gredo1";
                if hide {
                    let e = Archive::open(&z).err().unwrap();
                    assert_eq!((e.kind(), e.to_string().as_str()), (ErrorKind::PermissionDenied, NO_KEY));
                    assert_eq!(Archive::open_with(&z, Some("outra")).err().unwrap().to_string(), "senha errada");
                }
                let mut a = Archive::open_with(&z, Some(key)).unwrap_or_else(|e| panic!("{how:?}: {e}"));
                assert!(a.asks() && a.fits(), "{how:?}");
                a.key = Some("outra".into());
                assert!(!a.fits(), "{how:?}");
                a.key = Some(key.into());
                let to = d.join("fora");
                a.extract(a.items.iter(), "", &to, &mut |_| true).unwrap_or_else(|e| panic!("{how:?}: {e}"));
                for f in ["ação.txt", "vazio.txt", "grande.bin", "prog.exe"] {
                    assert!(std::fs::read(to.join("Coisas").join(f)).unwrap() == std::fs::read(d.join("Coisas").join(f)).unwrap(), "{how:?}: {f}");
                }
                assert!(to.join("Coisas/vazia").is_dir());
                // O último sozinho: os de antes são pulados, ou lidos sem aparecer.
                let one = a.items.iter().find(|i| i.name.ends_with("prog.exe")).unwrap();
                let mut b = vec![];
                a.read(one, &mut b, &mut |_| true).unwrap();
                assert_eq!(b.len() as u64, one.size);
                assert!(one.time > 0);
                std::fs::remove_dir_all(to).unwrap();
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    #[ignore = "precisa do WinRAR"]
    fn solido_sem_senha_do_meio() {
        let d = place("c");
        for how in [&["-s"][..], &[]] {
            let z = make(&d, how, &format!("s{}.rar", how.len()));
            let a = Archive::open(&z).unwrap();
            for i in a.items.iter().filter(|i| !i.dir) {
                let mut b = vec![];
                a.read(i, &mut b, &mut |_| true).unwrap_or_else(|e| panic!("{how:?} {}: {e}", i.name));
                assert!(b == std::fs::read(d.join(&i.name)).unwrap(), "{how:?} {}", i.name);
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    #[ignore = "precisa do WinRAR"]
    fn junta_os_pedacos() {
        let d = place("d");
        let ways = [&["-v150k"][..], &["-v20k"], &["-v150k", "-s"], &["-v77777b", "-m0"], &["-v150k", "-htb"]];
        for (n, w) in ways.iter().enumerate() {
            for lock in ["", "-psol", "-hpsol"] {
                let mut how = w.to_vec();
                how.extend(Some(lock).filter(|l| !l.is_empty()));
                let sub = d.join(format!("{n}{lock}"));
                std::fs::create_dir(&sub).unwrap();
                make(&d, &how, &format!("{n}{lock}/x.rar"));
                let mut all: Vec<_> = std::fs::read_dir(&sub).unwrap().map(|e| e.unwrap().path()).collect();
                all.sort();
                assert!(all.len() > 2, "{how:?}");
                // Por um do meio.
                let z = &all[1];
                let a = Archive::open_with(z, (!lock.is_empty()).then_some("sol")).unwrap_or_else(|e| panic!("{how:?}: {e}"));
                assert_eq!(a.asks(), !lock.is_empty());
                if !lock.is_empty() {
                    assert!(a.fits());
                    if lock == "-psol" {
                        assert!(!Archive::open_with(z, Some("lua")).unwrap().fits());
                    }
                }
                let to = sub.join("fora");
                a.extract(a.items.iter(), "", &to, &mut |_| true).unwrap_or_else(|e| panic!("{how:?}: {e}"));
                for f in ["ação.txt", "vazio.txt", "grande.bin", "prog.exe"] {
                    assert!(std::fs::read(to.join("Coisas").join(f)).unwrap() == std::fs::read(d.join("Coisas").join(f)).unwrap(), "{how:?}: {f}");
                }
                // Sem o último, sem um do meio ou sem o primeiro.
                for g in [all.last().unwrap(), &all[1], &all[0]] {
                    let away = sub.join("longe");
                    std::fs::rename(g, &away).unwrap();
                    let from = if *g == all[0] { &all[1] } else { &all[0] };
                    let e = Archive::open_with(from, (!lock.is_empty()).then_some("sol")).err().unwrap();
                    assert_eq!(e.to_string(), crate::MISSING, "{how:?} {g:?}");
                    std::fs::rename(&away, g).unwrap();
                }
            }
        }
        // Com nome de pedaço, mas cada um inteiro.
        make(&d, &["-pa"], "y.part1.rar");
        let y = make(&d, &["-pa"], "y.part2.rar");
        let a = Archive::open_with(&y, Some("a")).unwrap();
        assert!(a.fits() && a.items.len() == 6);
        std::fs::remove_dir_all(d).unwrap();
    }
    /// Um arquivo mexido em qualquer lugar dá erro, e nunca derruba nem trava o programa.
    #[test]
    #[ignore = "precisa do WinRAR"]
    fn estragado_nao_derruba() {
        let d = place("b");
        std::fs::write(d.join("Coisas/grande.bin"), "de novo e de novo, ".repeat(900)).unwrap();
        std::fs::remove_file(d.join("Coisas/prog.exe")).unwrap();
        let (mut x, mut silent) = (7u32, 0);
        for (k, how) in [&["-pa"][..], &["-hpa"], &["-m0"], &["-m3"], &["-m0", "-htb"], &["-m0", "-htb", "-pa"]].iter().enumerate() {
            let good = std::fs::read(make(&d, how, &format!("{k}.rar"))).unwrap();
            let z = d.join("x.rar");
            for turn in 0..250 {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let mut b = good.clone();
                let i = 8 + (x >> 8) as usize % (b.len() - 8);
                if turn % 9 == 0 { b.truncate(i) } else { b[i] ^= (x >> 3) as u8 | 1 }
                std::fs::write(&z, &b).unwrap();
                if let Ok(Some((book, items))) = super::Book::open(&z, Some("a")) {
                    let _ = book.walk(&z, Some("a"), &items.iter().collect::<Vec<_>>(), &mut |i, pour| {
                        let mut v = vec![];
                        let ok = pour(&mut |b| {
                            v.extend_from_slice(b);
                            if v.len() > 50 << 20 { Err(crate::stopped()) } else { Ok(()) }
                        });
                        // O que sai sem erro tem de ser o que entrou.
                        let real = std::fs::read(d.join(&i.name)).unwrap_or_default();
                        silent += (ok.is_ok() && !i.dir && v != real) as usize;
                        Ok(())
                    });
                }
            }
        }
        // O mesmo com um dos pedaços de um dividido.
        for lock in ["-m0", "-pa"] {
            let sub = d.join(&lock[1..]);
            std::fs::create_dir(&sub).unwrap();
            std::fs::copy("C:\\Windows\\System32\\where.exe", d.join("Coisas/prog.exe")).unwrap();
            make(&d, &[lock, "-v5k"], &format!("{}/x.rar", &lock[1..]));
            let all: Vec<_> = std::fs::read_dir(&sub).unwrap().map(|e| e.unwrap().path()).collect();
            assert!(all.len() > 2);
            for turn in 0..150 {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let one = &all[(x >> 20) as usize % all.len()];
                let good = std::fs::read(one).unwrap();
                let mut b = good.clone();
                let i = (x >> 8) as usize % b.len();
                if turn % 9 == 0 { b.truncate(i) } else { b[i] ^= (x >> 3) as u8 | 1 }
                std::fs::write(one, &b).unwrap();
                if let Ok(Some((book, items))) = super::Book::open(&all[0], Some("a")) {
                    let _ = book.walk(&all[0], Some("a"), &items.iter().collect::<Vec<_>>(), &mut |i, pour| {
                        let mut v = vec![];
                        let ok = pour(&mut |b| {
                            v.extend_from_slice(b);
                            if v.len() > 50 << 20 { Err(crate::stopped()) } else { Ok(()) }
                        });
                        silent += (ok.is_ok() && !i.dir && v != std::fs::read(d.join(&i.name)).unwrap_or_default()) as usize;
                        Ok(())
                    });
                }
                std::fs::write(one, good).unwrap();
            }
        }
        assert_eq!(silent, 0);
        std::fs::remove_dir_all(d).unwrap();
    }
}
