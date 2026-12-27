//! 7z com senha, ou compactado de um jeito que o leitor do Windows erra, como PPMd. Os outros continuam com ele.
use crate::bzip::Bzip;
use crate::chain::Chain;
use crate::crc;
use crate::inflate::Piped;
use crate::lock::{wrong, Cbc};
use crate::lzma::{fill, Bcj, Bcj2, Delta, Lzma, Lzma2, Src};
use crate::other::Pour;
use crate::ppmd::Ppmd;
use crate::read::{bad, safe, Item, Why};
use std::io::{BufReader, Error, ErrorKind, Read, Result, Seek, SeekFrom};
use std::path::Path;
use windows::Win32::Security::Cryptography::*;

fn broken() -> Error {
    bad("o 7z está estragado")
}
/// O índice não passa disto nem com um milhão de arquivos.
const BIG: u64 = 256 << 20;
const AES: u64 = 0x06f1_0701;
/// Os que sabemos desfazer, além da AES.
const PPMD: u64 = 0x30401;
/// O que o leitor do Windows também sabe.
const COMMON: [u64; 8] = [0, 0x21, 0x30101, 0x40108, 0x40202, 4, 0x303_0103, 0x303_011b];
fn known(id: u64) -> bool {
    COMMON.contains(&id) || [3, 0x40109, PPMD, AES].contains(&id) || crate::jumps::of(id).is_some()
}

struct Coder {
    id: u64,
    ins: usize,
    outs: usize,
    props: Vec<u8>,
}
/// Um bloco: por quais contas os dados passam até saírem.
struct Folder {
    coders: Vec<Coder>,
    /// De que saída vem cada entrada.
    binds: Vec<(usize, usize)>,
    /// As entradas que vêm direto do arquivo.
    packs: Vec<usize>,
    sizes: Vec<u64>,
    sum: Option<u32>,
    /// O primeiro pedaço dele no arquivo.
    first: usize,
}
impl Folder {
    fn main(&self) -> usize {
        (0..self.sizes.len()).find(|o| !self.binds.iter().any(|b| b.1 == *o)).unwrap_or(0)
    }
    fn size(&self) -> u64 {
        self.sizes[self.main()]
    }
    fn locked(&self) -> bool {
        self.coders.iter().any(|c| c.id == AES)
    }
}
#[derive(Default)]
struct Streams {
    /// Onde está e que tamanho tem cada pedaço do arquivo.
    packs: Vec<(u64, u64)>,
    folders: Vec<Folder>,
    /// Os arquivos de cada bloco: tamanho e conferência.
    subs: Vec<Vec<(u64, Option<u32>)>>,
}
pub(crate) struct Book {
    s: Streams,
    /// Em que bloco e em que lugar dele está cada arquivo; os vazios não estão em nenhum.
    spots: Vec<Option<(usize, usize)>>,
}

/// O índice, lido aos poucos. Nada nele é de confiança.
struct Text<'a>(&'a [u8]);
impl<'a> Text<'a> {
    fn cut(&mut self, n: u64) -> Result<&'a [u8]> {
        let n = usize::try_from(n).ok().filter(|n| *n <= self.0.len()).ok_or_else(broken)?;
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.cut(1)?[0])
    }
    fn four(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.cut(4)?.try_into().unwrap()))
    }
    fn eight(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.cut(8)?.try_into().unwrap()))
    }
    fn num(&mut self) -> Result<u64> {
        let first = self.byte()?;
        let (mut mask, mut v) = (0x80u8, 0u64);
        for i in 0..8 {
            if first & mask == 0 {
                return Ok(v + (((first & (mask - 1)) as u64) << (8 * i)));
            }
            v |= (self.byte()? as u64) << (8 * i);
            mask >>= 1;
        }
        Ok(v)
    }
    /// Quantos vêm a seguir. Cada um ocupa ao menos um bit do que resta.
    fn count(&mut self) -> Result<usize> {
        let n = self.num()?;
        if n > self.0.len() as u64 * 8 { Err(broken()) } else { Ok(n as usize) }
    }
    fn expect(&mut self, id: u64) -> Result<()> {
        if self.num()? == id { Ok(()) } else { Err(broken()) }
    }
    fn bits(&mut self, n: usize) -> Result<Vec<bool>> {
        let b = self.cut(n.div_ceil(8) as u64)?;
        Ok((0..n).map(|i| b[i / 8] & 0x80 >> (i % 8) != 0).collect())
    }
    fn some(&mut self, n: usize) -> Result<Vec<bool>> {
        if self.byte()? != 0 { Ok(vec![true; n]) } else { self.bits(n) }
    }
    fn sums(&mut self, n: usize) -> Result<Vec<Option<u32>>> {
        self.some(n)?.into_iter().map(|b| if b { self.four().map(Some) } else { Ok(None) }).collect()
    }
    fn folder(&mut self, first: usize) -> Result<Folder> {
        let n = self.num()?;
        if !(1..=32).contains(&n) {
            return Err(broken());
        }
        let mut coders = vec![];
        for _ in 0..n {
            let b = self.byte()?;
            if b & 0xc0 != 0 || b & 15 > 8 {
                return Err(broken());
            }
            let id = self.cut((b & 15) as u64)?.iter().fold(0, |v, b| v << 8 | *b as u64);
            let (ins, outs) = if b & 0x10 != 0 { (self.num()?, self.num()?) } else { (1, 1) };
            if !(1..=32).contains(&ins) || outs != 1 {
                return Err(broken());
            }
            let n = if b & 0x20 != 0 { self.num()? } else { 0 };
            coders.push(Coder { id, ins: ins as usize, outs: outs as usize, props: self.cut(n)?.to_vec() });
        }
        let (ins, outs) = (coders.iter().map(|c| c.ins).sum::<usize>(), coders.iter().map(|c| c.outs).sum::<usize>());
        let mut binds: Vec<(usize, usize)> = vec![];
        for _ in 1..outs {
            let (i, o) = (self.num()?, self.num()?);
            if i >= ins as u64 || o >= outs as u64 || binds.iter().any(|b| b.0 as u64 == i || b.1 as u64 == o) {
                return Err(broken());
            }
            binds.push((i as usize, o as usize));
        }
        let mut packs: Vec<usize> = vec![];
        match (ins + 1).checked_sub(outs).filter(|n| *n > 0).ok_or_else(broken)? {
            1 => packs.extend((0..ins).find(|i| !binds.iter().any(|b| b.0 == *i))),
            n => {
                for _ in 0..n {
                    let i = self.num()?;
                    if i >= ins as u64 || packs.contains(&(i as usize)) || binds.iter().any(|b| b.0 as u64 == i) {
                        return Err(broken());
                    }
                    packs.push(i as usize);
                }
            }
        }
        Ok(Folder { coders, binds, packs, sizes: vec![], sum: None, first })
    }
    fn streams(&mut self) -> Result<Streams> {
        let mut s = Streams::default();
        let mut id = self.num()?;
        if id == 6 {
            let mut at = self.num()?.checked_add(32).ok_or_else(broken)?;
            let n = self.count()?;
            loop {
                match self.num()? {
                    0 => break,
                    9 => {
                        for _ in 0..n {
                            let k = self.num()?;
                            s.packs.push((at, k));
                            at = at.checked_add(k).ok_or_else(broken)?;
                        }
                    }
                    10 => drop(self.sums(n)?),
                    _ => return Err(broken()),
                }
            }
            id = self.num()?;
        }
        if id == 7 {
            self.expect(11)?;
            let n = self.count()?;
            if self.byte()? != 0 {
                return Err(broken());
            }
            let mut first = 0;
            for _ in 0..n {
                let f = self.folder(first)?;
                first += f.packs.len();
                s.folders.push(f);
            }
            if first > s.packs.len() {
                return Err(broken());
            }
            self.expect(12)?;
            for f in &mut s.folders {
                for _ in 0..f.coders.len() {
                    f.sizes.push(self.num()?);
                }
            }
            loop {
                match self.num()? {
                    0 => break,
                    10 => {
                        let v = self.sums(n)?;
                        s.folders.iter_mut().zip(v).for_each(|(f, c)| f.sum = c);
                    }
                    _ => return Err(broken()),
                }
            }
            id = self.num()?;
        }
        let mut counts = vec![1; s.folders.len()];
        if id == 8 {
            id = self.num()?;
            if id == 13 {
                for c in &mut counts {
                    *c = self.count()?;
                }
                id = self.num()?;
            }
            for (f, n) in s.folders.iter().zip(&counts) {
                let mut left = f.size();
                let mut v = vec![];
                for _ in 1..*n {
                    if id != 9 {
                        return Err(broken());
                    }
                    let k = self.num()?;
                    left = left.checked_sub(k).ok_or_else(broken)?;
                    v.push((k, None));
                }
                if *n > 0 {
                    v.push((left, if *n == 1 { f.sum } else { None }));
                }
                s.subs.push(v);
            }
            if id == 9 {
                id = self.num()?;
            }
            while id != 0 {
                if id == 10 {
                    let holes = s.subs.iter_mut().flatten().filter(|x| x.1.is_none()).map(|x| &mut x.1);
                    let holes: Vec<_> = holes.collect();
                    let v = self.sums(holes.len())?;
                    holes.into_iter().zip(v).for_each(|(h, c)| *h = c);
                } else {
                    let n = self.num()?;
                    self.cut(n)?;
                }
                id = self.num()?;
            }
            id = self.num()?;
        } else {
            s.subs = s.folders.iter().map(|f| vec![(f.size(), f.sum)]).collect();
        }
        if id == 0 { Ok(s) } else { Err(broken()) }
    }
    fn files(&mut self, s: &Streams) -> Result<(Vec<Item>, Vec<Option<(usize, usize)>>)> {
        let n = self.count()?;
        let (mut names, mut times, mut looks) = (vec![], vec![0u64; n], vec![0u32; n]);
        let (mut empty, mut plain) = (vec![false; n], vec![]);
        loop {
            let id = self.num()?;
            if id == 0 {
                break;
            }
            let size = self.num()?;
            let mut t = Text(self.cut(size)?);
            match id {
                14 => empty = t.bits(n)?,
                15 => plain = t.bits(empty.iter().filter(|e| **e).count())?,
                17 => {
                    if t.byte()? != 0 {
                        return Err(broken());
                    }
                    let w: Vec<u16> = t.0.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    names = w.split(|c| *c == 0).take(n).map(String::from_utf16_lossy).collect();
                }
                20 | 21 => {
                    let some = t.some(n)?;
                    if t.byte()? != 0 {
                        return Err(broken());
                    }
                    for i in (0..n).filter(|i| some[*i]) {
                        if id == 20 { times[i] = t.eight()? } else { looks[i] = t.four()? }
                    }
                }
                _ => {}
            }
        }
        if names.len() != n {
            return Err(broken());
        }
        let mut order = s.subs.iter().enumerate().flat_map(|(f, v)| (0..v.len()).map(move |k| (f, k)));
        let mut plain = plain.into_iter();
        let (mut items, mut spots) = (vec![], vec![]);
        for (i, name) in names.into_iter().enumerate() {
            let spot = if empty[i] { None } else { Some(order.next().ok_or_else(broken)?) };
            spots.push(spot);
            let dir = spot.is_none() && !plain.next().unwrap_or(false) || looks[i] & 0x10 != 0;
            // Atalhos ficam de fora: podem apontar para longe.
            if looks[i] & 0x400 != 0 || looks[i] & 0x8000 != 0 && looks[i] >> 28 == 0xa {
                continue;
            }
            let Some(name) = safe(&name) else { continue };
            let (size, sum) = spot.map_or((0, None), |(f, k)| s.subs[f][k]);
            let shut = spot.and_then(|(f, _)| {
                let f = &s.folders[f];
                if f.coders.iter().any(|c| !known(c.id)) { Some(Why::Method) } else { f.locked().then_some(Why::Locked) }
            });
            items.push(Item { name, dir, size: if dir { 0 } else { size }, packed: 0, time: times[i], crc: sum.unwrap_or(0), shut, seal: None, method: 0, at: i as u64 });
        }
        Ok((items, spots))
    }
}

/// AES-256 em CBC.
struct Aes {
    src: Src,
    key: Cbc,
    buf: Vec<u8>,
    at: usize,
}
/// A chave que sai da senha: meio milhão de voltas de SHA-256.
fn grind(key: &str, salt: &[u8], power: u32) -> Result<[u8; 32]> {
    let no = || Error::other("o Windows não fez a conta da senha");
    let word: Vec<u8> = key.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = [0u8; 32];
    if power == 63 {
        out.iter_mut().zip(salt.iter().chain(&word)).for_each(|(a, b)| *a = *b);
        return Ok(out);
    }
    // Mais do que isto levaria minutos: ninguém usa.
    if power > 24 {
        return Err(Error::new(ErrorKind::Unsupported, "usa uma cifra que este programa não conhece"));
    }
    let mut h = BCRYPT_HASH_HANDLE::default();
    unsafe {
        BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut h, None, None, 0).ok().map_err(|_| no())?;
        let (mut b, mut ok) = (vec![], true);
        for i in 0..1u64 << power {
            b.extend_from_slice(salt);
            b.extend_from_slice(&word);
            b.extend_from_slice(&i.to_le_bytes());
            if b.len() > 1 << 16 {
                ok &= BCryptHashData(h, &b, 0).is_ok();
                b.clear();
            }
        }
        ok &= b.is_empty() || BCryptHashData(h, &b, 0).is_ok();
        b.fill(0);
        ok &= BCryptFinishHash(h, &mut out, 0).is_ok();
        let _ = BCryptDestroyHash(h);
        if ok { Ok(out) } else { Err(no()) }
    }
}
impl Aes {
    fn new(src: Src, props: &[u8], key: &str) -> Result<Aes> {
        let mut t = Text(props);
        let a = t.byte()?;
        let (salt, begin) = if a & 0xc0 == 0 {
            (&[][..], &[][..])
        } else {
            let b = t.byte()?;
            let (s, i) = ((a >> 7 & 1) + (b >> 4), (a >> 6 & 1) + (b & 15));
            (t.cut(s as u64)?, t.cut(i as u64)?)
        };
        let mut iv = [0; 16];
        iv[..begin.len()].copy_from_slice(begin);
        let mut k = grind(key, salt, (a & 63) as u32)?;
        let c = Cbc::new(&k, iv);
        k.fill(0);
        Ok(Aes { src, key: c?, buf: vec![], at: 0 })
    }
}
impl Read for Aes {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        if self.at == self.buf.len() {
            let mut v = vec![0; 1 << 16];
            let n = fill(&mut self.src, &mut v)?;
            if n % 16 != 0 {
                return Err(broken());
            }
            self.buf = self.key.open(&v[..n])?;
            self.at = 0;
        }
        let n = b.len().min(self.buf.len() - self.at);
        b[..n].copy_from_slice(&self.buf[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

impl Streams {
    /// De onde sai o conteúdo do bloco `n`.
    fn open(&self, p: &Path, n: usize, key: &str) -> Result<Src> {
        let f = &self.folders[n];
        self.pull(p, f, f.main(), key, 0)
    }
    fn pull(&self, p: &Path, f: &Folder, out: usize, key: &str, deep: usize) -> Result<Src> {
        // Contas em círculo não têm fim.
        if deep > f.coders.len() {
            return Err(broken());
        }
        // Cada conta tem uma saída só: o número da saída é o da conta.
        let (c, all) = (&f.coders[out], f.sizes[out]);
        let base: usize = f.coders[..out].iter().map(|c| c.ins).sum();
        let mut ins = vec![];
        for i in base..base + c.ins {
            ins.push(match f.binds.iter().find(|b| b.0 == i) {
                Some(b) => self.pull(p, f, b.1, key, deep + 1)?,
                None => {
                    let k = f.packs.iter().position(|x| *x == i).ok_or_else(broken)?;
                    let (at, size) = self.packs[f.first + k];
                    let mut r = Chain::open(p)?;
                    r.seek(SeekFrom::Start(at))?;
                    Box::new(BufReader::with_capacity(1 << 16, r).take(size))
                }
            });
        }
        let four = ins.len() == 4;
        let mut ins = ins.into_iter();
        let one = ins.next().ok_or_else(broken)?;
        let r: Src = match c.id {
            0x303_011b if four => {
                let mut next = || ins.next().ok_or_else(broken);
                Box::new(Bcj2::new(one, next()?, next()?, next()?)?)
            }
            _ if c.ins != 1 => return Err(broken()),
            0 => one,
            3 => Box::new(Delta::new(one, &c.props)?),
            0x21 => Box::new(Lzma2::new(one, &c.props, all)?),
            0x30101 => Box::new(Lzma::new(one, &c.props, all)?),
            0x40108 | 0x40109 => Box::new(Piped::new(one, c.id == 0x40109)),
            0x40202 => Box::new(Bzip::new(one)),
            PPMD => Box::new(Ppmd::new(one, &c.props, all)?),
            AES => Box::new(Aes::new(one, &c.props, key)?),
            id => Box::new(Bcj::new(one, id, &c.props)?.ok_or_else(|| Error::new(ErrorKind::Unsupported, "usa uma compactação que este programa não conhece"))?),
        };
        Ok(Box::new(r.take(all)))
    }
}

impl Book {
    /// Nada se o Windows sabe lê-lo sozinho. Sem `key`, um que esconde até os nomes
    /// dá `PermissionDenied`.
    pub fn open(p: &Path, key: Option<&str>) -> Result<Option<(Book, Vec<Item>)>> {
        let mut f = Chain::open(p)?;
        let mut h = [0u8; 32];
        if fill(&mut f, &mut h)? < 32 || !h.starts_with(b"7z\xbc\xaf\x27\x1c") {
            return Ok(None);
        }
        let mut t = Text(&h[8..]);
        if t.four()? != crc(0, &h[12..]) {
            return Err(broken());
        }
        let (at, size, sum) = (t.eight()?, t.eight()?, t.four()?);
        if size == 0 {
            return Ok(None);
        }
        if size > BIG {
            return Err(broken());
        }
        f.seek(SeekFrom::Start(at.checked_add(32).ok_or_else(broken)?))?;
        let mut b = vec![];
        f.take(size).read_to_end(&mut b)?;
        if b.len() as u64 != size || crc(0, &b) != sum {
            return Err(broken());
        }
        let mut hidden = false;
        // O índice pode estar compactado, e até mais de uma vez.
        for _ in 0..4 {
            let mut t = Text(&b);
            match t.num()? {
                1 => {
                    let mut id = t.num()?;
                    if id == 2 {
                        while t.num()? != 0 {
                            let n = t.num()?;
                            t.cut(n)?;
                        }
                        id = t.num()?;
                    }
                    if id == 3 {
                        t.streams()?;
                        id = t.num()?;
                    }
                    let mut s = Streams::default();
                    if id == 4 {
                        s = t.streams()?;
                        id = t.num()?;
                    }
                    let (items, spots) = if id == 5 { t.files(&s)? } else { (vec![], vec![]) };
                    let all = || s.folders.iter().flat_map(|f| &f.coders).map(|c| c.id);
                    // Sem senha, só o que ele não saberia, e se dermos conta de tudo.
                    let any = hidden || s.folders.iter().any(Folder::locked) || all().any(|c| !COMMON.contains(&c)) && all().all(known);
                    return Ok(any.then_some((Book { s, spots }, items)));
                }
                23 => {
                    let s = t.streams()?;
                    let f = s.folders.first().ok_or_else(broken)?;
                    if f.locked() {
                        hidden = true;
                        if key.is_none() {
                            return Err(Error::new(ErrorKind::PermissionDenied, crate::NO_KEY));
                        }
                    }
                    if f.size() > BIG {
                        return Err(broken());
                    }
                    let mut v = vec![];
                    let r = s.open(p, 0, key.unwrap_or_default()).and_then(|mut r| r.read_to_end(&mut v));
                    let whole = r.is_ok() && v.len() as u64 == f.size() && f.sum.is_none_or(|c| c == crc(0, &v));
                    match r {
                        _ if whole => {}
                        Err(e) if ![ErrorKind::InvalidData, ErrorKind::UnexpectedEof].contains(&e.kind()) => return Err(e),
                        // Com a senha errada sai lixo.
                        _ if f.locked() => return Err(wrong()),
                        _ => return Err(broken()),
                    }
                    b = v;
                }
                _ => return Err(broken()),
            }
        }
        Err(broken())
    }
    /// Como `other::walk`: cada bloco é lido uma vez só, do começo até o último pedido.
    pub fn walk(&self, p: &Path, key: Option<&str>, items: &[&Item], each: &mut dyn FnMut(&Item, Pour) -> Result<()>) -> Result<()> {
        let mut v = items.to_vec();
        v.sort_by_key(|i| i.at);
        let mut open: Option<(usize, Result<Src>, usize)> = None;
        for i in v {
            let Some((f, k)) = self.spots.get(i.at as usize).copied().flatten() else {
                each(i, &mut |_| Ok(()))?;
                continue;
            };
            let mut pour = |out: &mut dyn FnMut(&[u8]) -> Result<()>| {
                match i.shut {
                    Some(Why::Method) => return Err(Error::new(ErrorKind::Unsupported, "usa uma compactação que este programa não conhece")),
                    Some(Why::Locked) if key.is_none() => return Err(Error::new(ErrorKind::PermissionDenied, crate::NO_KEY)),
                    _ => {}
                }
                if open.as_ref().is_none_or(|o| o.0 != f || o.2 > k) {
                    open = Some((f, self.s.open(p, f, key.unwrap_or_default()), 0));
                }
                let (_, src, next) = open.as_mut().unwrap();
                let src = src.as_mut().map_err(|e| Error::new(e.kind(), e.to_string()))?;
                let mut b = vec![0; 1 << 16];
                while *next <= k {
                    let (size, sum) = self.s.subs[f][*next];
                    let mine = *next == k;
                    let (mut left, mut c) = (size, 0);
                    while left > 0 {
                        let n = left.min(b.len() as u64) as usize;
                        let r = fill(src, &mut b[..n]).and_then(|got| if got == n { Ok(()) } else { Err(bad("os dados estão estragados")) });
                        let r = r.and_then(|_| if mine { out(&b[..n]) } else { Ok(()) });
                        if let Err(e) = r {
                            // O bloco parou no meio: quem vier depois abre outro, ou ouve o mesmo.
                            open = None;
                            return Err(e);
                        }
                        if mine {
                            c = crc(c, &b[..n]);
                        }
                        left -= n as u64;
                    }
                    *next += 1;
                    if mine && sum.is_some_and(|s| s != c) {
                        return Err(bad("os dados estão estragados"));
                    }
                }
                Ok(())
            };
            each(i, &mut pour)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{Archive, Why, NO_KEY};
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};
    /// Um 7-Zip de verdade, quando há um por aqui: `SMOOTH_7Z` diz onde.
    fn seven(d: &Path, how: &[&str], name: &str) -> PathBuf {
        let x = std::env::var_os("SMOOTH_7Z").expect("SMOOTH_7Z");
        let out = std::process::Command::new(x).current_dir(d).arg("a").args(how).args([name, "Coisas"]).output().unwrap();
        assert!(out.status.success(), "{how:?} {}", String::from_utf8_lossy(&out.stdout));
        d.join(name)
    }
    fn place(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-sete-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Coisas/vazia")).unwrap();
        std::fs::write(d.join("Coisas/ação.txt"), "olá é").unwrap();
        std::fs::write(d.join("Coisas/vazio.txt"), "").unwrap();
        // Repetido, para os ajustes da LZMA trabalharem, com um pedaço que não encolhe.
        let mut x = 1u32;
        let mut noise = || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        };
        let mut big: Vec<u8> = (0..400_000).map(|i: u32| (i / 700 * (i % 90)) as u8).collect();
        big.extend((0..300_000).map(|_| noise()));
        big.extend("uma frase que volta sempre, com alguma mudança. ".repeat(9_000).bytes().enumerate().map(|(i, b)| if i % 977 == 0 { noise() } else { b }));
        std::fs::write(d.join("Coisas/grande.bin"), &big).unwrap();
        // Um programa, por causa dos saltos.
        std::fs::copy("C:\\Windows\\System32\\cmd.exe", d.join("Coisas/prog.exe")).unwrap();
        std::fs::copy("C:\\Windows\\SysWOW64\\cmd.exe", d.join("Coisas/prog32.exe")).unwrap();
        d
    }
    fn check(z: &Path, d: &Path, how: &str) {
        let key = "ção 1é";
        let mut a = Archive::open_with(z, Some(key)).unwrap_or_else(|e| panic!("{how}: {e}"));
        assert!(a.asks(), "{how}");
        a.key = Some("outra".into());
        assert!(!a.fits(), "{how}");
        a.key = Some(key.into());
        assert!(a.fits(), "{how}");
        let to = d.join("fora");
        a.extract(a.items.iter(), "", &to, &mut |_| true).unwrap_or_else(|e| panic!("{how}: {e}"));
        for n in ["ação.txt", "vazio.txt", "grande.bin", "prog.exe", "prog32.exe"] {
            assert!(std::fs::read(to.join("Coisas").join(n)).unwrap() == std::fs::read(d.join("Coisas").join(n)).unwrap(), "{how}: {n}");
        }
        assert!(to.join("Coisas/vazia").is_dir());
        // Um só, do meio do bloco.
        let one = a.items.iter().find(|i| i.name.ends_with("prog32.exe")).unwrap();
        let mut b = vec![];
        a.read(one, &mut b, &mut |_| true).unwrap();
        assert_eq!(b.len() as u64, one.size, "{how}");
        std::fs::remove_dir_all(to).unwrap();
    }
    #[test]
    #[ignore = "precisa de um 7-Zip, em SMOOTH_7Z"]
    fn abre_os_do_7_zip() {
        let d = place("a");
        let ways: [&[&str]; 15] = [&["-m0=bzip2"], &["-m0=bzip2:d100k", "-mx=1"], &["-m0=deflate"], &["-m0=deflate64"], &[], &["-m0=lzma"], &["-m0=lzma2:d64k"], &["-m0=copy"], &["-ms=off"], &["-m0=lzma:lc=0:lp=2:pb=0"], &["-m0=bcj", "-m1=lzma"], &["-m0=bcj2", "-m1=lzma:d1m", "-m2=lzma:d64k", "-m3=lzma:d64k", "-mb0:1", "-mb0s1:2", "-mb0s2:3"], &["-m0=delta:4", "-m1=lzma2"], &["-mf=off", "-mx=1"], &["-mx=9", "-mmt=4"]];
        for (n, w) in ways.iter().enumerate() {
            for hide in [false, true] {
                let mut how = w.to_vec();
                how.push("-pção 1é");
                if hide {
                    how.push("-mhe=on");
                }
                let z = seven(&d, &how, &format!("{n}{hide}.7z"));
                if hide {
                    let e = Archive::open(&z).err().unwrap();
                    assert_eq!((e.kind(), e.to_string().as_str()), (ErrorKind::PermissionDenied, NO_KEY));
                    assert_eq!(Archive::open_with(&z, Some("outra")).err().unwrap().to_string(), "senha errada");
                } else {
                    let a = Archive::open(&z).unwrap();
                    assert!(a.items.iter().any(|i| i.shut == Some(Why::Locked)));
                    assert_eq!(a.extract(a.items.iter(), "", &d.join("sem"), &mut |_| true).unwrap_err().kind(), ErrorKind::PermissionDenied);
                    std::fs::remove_dir_all(d.join("sem")).unwrap();
                }
                check(&z, &d, &format!("{how:?}"));
                // Depois de aberto uma vez, a lista já é conhecida.
                assert!(Archive::open(&z).is_ok());
            }
        }
        // Um filtro de que não sabemos nada: diz isso, e não que a senha está errada.
        let z = seven(&d, &["-m0=ppc", "-m1=lzma", "-mhc=off", "-pa"], "ppc.7z");
        let mut b = std::fs::read(&z).unwrap();
        let at = b.windows(4).rposition(|w| w == [3, 3, 2, 5]).unwrap();
        b[at + 3] = 0x7f;
        let head = 32 + u64::from_le_bytes(b[12..20].try_into().unwrap()) as usize;
        let sum = crate::crc(0, &b[head..]).to_le_bytes();
        b[28..32].copy_from_slice(&sum);
        let sum = crate::crc(0, &b[12..32]).to_le_bytes();
        b[8..12].copy_from_slice(&sum);
        std::fs::write(&z, b).unwrap();
        assert!(Archive::open(&z).unwrap().items.iter().any(|i| i.shut == Some(Why::Method)));
        std::fs::remove_dir_all(d).unwrap();
    }
    /// Os zip que não usam o deflate comum.
    #[test]
    #[ignore = "precisa de um 7-Zip, em SMOOTH_7Z"]
    fn abre_zip_de_outros_jeitos() {
        let d = place("z");
        // Longe e comprido, para o Deflate64 ir além do que o outro vai.
        let mut wide = std::fs::read(d.join("Coisas/prog.exe")).unwrap()[..60_000].to_vec();
        wide.extend(wide.clone());
        wide.extend([7; 200_000]);
        std::fs::write(d.join("Coisas/longe.bin"), wide).unwrap();
        for m in ["Deflate64", "BZip2", "LZMA", "xz", "PPMd"] {
            for lock in ["", "-mem=AES256", "-mem=ZipCrypto"] {
                let how = format!("-mm={m}");
                let mut how = vec!["-tzip", how.as_str()];
                if !lock.is_empty() {
                    how.extend(["-psol", lock]);
                }
                let z = seven(&d, &how, &format!("{m}{lock}.zip"));
                let mut a = Archive::open(&z).unwrap();
                assert_eq!(a.asks(), !lock.is_empty());
                if !lock.is_empty() {
                    a.key = Some("lua".into());
                    assert!(!a.fits(), "{m} {lock}");
                    a.key = Some("sol".into());
                }
                assert!(a.fits(), "{m} {lock}");
                for i in a.items.iter().filter(|i| !i.dir) {
                    let mut b = vec![];
                    a.read(i, &mut b, &mut |_| true).unwrap_or_else(|e| panic!("{m} {lock} {}: {e}", i.name));
                    assert!(b == std::fs::read(d.join(&i.name)).unwrap(), "{m} {lock} {}", i.name);
                }
                // Um estragado no meio não passa, seja onde for, nem derruba.
                let good = std::fs::read(&z).unwrap();
                let from = good.windows(8).position(|w| w == b"prog.exe").unwrap() + 200;
                for k in 0..if lock.is_empty() { 24 } else { 2 } {
                    let mut b = good.clone();
                    let at = from + k * 4001;
                    b[at] ^= 1 << (k % 8);
                    std::fs::write(&z, b).unwrap();
                    let bad = a.items.iter().any(|i| !i.dir && a.read(i, &mut std::io::sink(), &mut |_| true).is_err());
                    assert!(bad, "{m} {lock} {at}");
                }
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }
    /// Muito texto e pouca memória: aí o PPMd do zip recomeça, ou se poda, muitas vezes.
    #[test]
    #[ignore = "precisa de um 7-Zip, em SMOOTH_7Z"]
    fn abre_ppmd_de_zip() {
        let d = place("k");
        let mut text = vec![];
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
            text.extend(std::fs::read(f.unwrap().path()).unwrap());
        }
        // Números que não se repetem, para gastar a memória.
        let mut n = 1u32;
        for _ in 0..200_000 {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            text.extend(format!("{:x} ", n >> 9).bytes());
        }
        text.extend(text.clone());
        std::fs::write(d.join("Coisas/texto.txt"), text).unwrap();
        for (i, (level, how)) in [("-mx=5", "o=6:mem=1m"), ("-mx=9", "o=8:mem=1m"), ("-mx=9", "o=16:mem=2m"), ("-mx=9", "o=2:mem=1m"), ("-mx=9", "o=12:mem=16m"), ("-mx=3", "o=16:mem=1m")].iter().enumerate() {
            let z = seven(&d, &["-tzip", level, &format!("-mm=PPMd:{how}")], &format!("{i}.zip"));
            let a = Archive::open(&z).unwrap();
            for i in a.items.iter().filter(|i| !i.dir) {
                let mut b = vec![];
                a.read(i, &mut b, &mut |_| true).unwrap_or_else(|e| panic!("{level} {how} {}: {e}", i.name));
                assert!(b == std::fs::read(d.join(&i.name)).unwrap(), "{level} {how} {}", i.name);
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }
    /// Os saltos de cada processador voltam ao que eram, com e sem senha.
    #[test]
    #[ignore = "precisa de um 7-Zip, em SMOOTH_7Z"]
    fn abre_de_outros_processadores() {
        let d = place("j");
        // Instruções inventadas, com muitos saltos de todos eles.
        let (mut b, mut n) = (vec![], 7u64);
        while b.len() < 700_001 {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let v = (n >> 32) as u32;
            let near = v >> 8 & 0x3ff;
            match v % 11 {
                0 => b.extend((0x4800_0001 | near << 2).to_be_bytes()),
                1 => b.extend((0xeb00_0000 | near).to_le_bytes()),
                2 => b.extend((0x4000_0000 | near).to_be_bytes()),
                3 => b.extend((0x7fff_ff00 | near).to_be_bytes()),
                4 => b.extend((0x9400_0000 | near).to_le_bytes()),
                5 => b.extend((0x9000_0000 | v & 0x60ff_ffe0).to_le_bytes()),
                6 => b.extend([v as u8, 0xf0 | (v >> 8 & 7) as u8, (v >> 16) as u8, 0xf8 | (v >> 24 & 7) as u8]),
                7 => b.extend([0xef, (v >> 8) as u8 & 0xf2, (v >> 16) as u8, (v >> 24) as u8]),
                8 => {
                    // Um par que o RISC-V usa, com o mesmo registro nas duas.
                    let r = v >> 8 & 31;
                    b.extend((0x17 | r << 7 | v & 0x000f_f000).to_le_bytes());
                    b.extend((0x3 | r << 15 | v & 0xfff0_0f80).to_le_bytes());
                }
                9 => {
                    // Três instruções do Itanium, das quais algumas são saltos.
                    let one = 5u128 << 37 | (near as u128) << 13;
                    b.resize(b.len().next_multiple_of(16), 0);
                    b.extend(([0x10u128, 0x12, 0x16, 0x1c][near as usize & 3] | one << 5 | one << 46 | one << 87).to_le_bytes());
                }
                _ => b.extend(v.to_le_bytes()),
            }
        }
        std::fs::write(d.join("Coisas/saltos.bin"), &b).unwrap();
        for f in ["PPC", "IA64", "ARM", "ARMT", "SPARC", "ARM64", "RISCV", "SWAP2", "SWAP4", "Delta:4"] {
            for lock in [false, true] {
                let m = format!("-m0={f}");
                let mut how = vec![m.as_str(), "-m1=lzma2"];
                how.extend(lock.then_some("-pção 1é"));
                let z = seven(&d, &how, &format!("{}{lock}.7z", &f[..3]));
                let mut a = Archive::open(&z).unwrap();
                assert_eq!(a.asks(), lock);
                a.key = lock.then(|| "ção 1é".into());
                for i in a.items.iter().filter(|i| !i.dir) {
                    let mut b = vec![];
                    a.read(i, &mut b, &mut |_| true).unwrap_or_else(|e| panic!("{f} {}: {e}", i.name));
                    assert!(b == std::fs::read(d.join(&i.name)).unwrap(), "{f} {}", i.name);
                }
                std::fs::remove_file(z).unwrap();
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }
    /// Com pouca memória o modelo recomeça muitas vezes, e com muita ele cresce até o fim.
    #[test]
    #[ignore = "precisa de um 7-Zip, em SMOOTH_7Z"]
    fn abre_ppmd() {
        let d = place("m");
        // Texto de verdade, que é para o que ele serve, e mais que a memória do menor.
        let mut text = vec![];
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
            text.extend(std::fs::read(f.unwrap().path()).unwrap());
        }
        std::fs::write(d.join("Coisas/texto.txt"), text.repeat(3)).unwrap();
        for (n, w) in ["o=2:mem=64k", "o=6:mem=64k", "o=32:mem=100000b", "o=32:mem=1m", "o=16:mem=3m", "o=6:mem=16m", "o=3:mem=17"].iter().enumerate() {
            for lock in [false, true] {
                let m = format!("-m0=ppmd:{w}");
                let mut how = vec![m.as_str()];
                how.extend(lock.then_some("-pção 1é"));
                let z = seven(&d, &how, &format!("{n}{lock}.7z"));
                if lock {
                    check(&z, &d, w);
                }
                let mut a = Archive::open(&z).unwrap();
                assert_eq!(a.asks(), lock);
                a.key = lock.then(|| "ção 1é".into());
                for i in a.items.iter().filter(|i| !i.dir) {
                    let mut b = vec![];
                    a.read(i, &mut b, &mut |_| true).unwrap_or_else(|e| panic!("{w} {}: {e}", i.name));
                    assert!(b == std::fs::read(d.join(&i.name)).unwrap(), "{w} {}", i.name);
                }
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }
    /// Cortados às cegas: `.7z.001` e `.zip.001`, com e sem senha.
    #[test]
    #[ignore = "precisa de um 7-Zip, em SMOOTH_7Z"]
    fn junta_os_pedacos() {
        let d = place("p");
        let ways: [(&[&str], &str); 5] = [(&[], "a.7z"), (&["-pção 1é"], "b.7z"), (&["-pção 1é", "-mhe=on"], "c.7z"), (&["-tzip"], "d.zip"), (&["-tzip", "-psol", "-mem=AES256"], "e.zip")];
        for (w, name) in ways {
            let mut how = w.to_vec();
            how.push("-v100k");
            seven(&d, &how, name);
            let z = d.join(format!("{name}.002"));
            assert!(crate::known(&z) && !crate::known(&d.join("solto.zip.002")));
            if w.contains(&"-pção 1é") {
                check(&z, &d, name);
            } else {
                let a = Archive::open_with(&z, Some("sol")).unwrap_or_else(|e| panic!("{name}: {e}"));
                assert!(a.fits());
                let to = d.join("fora");
                a.extract(a.items.iter(), "", &to, &mut |_| true).unwrap_or_else(|e| panic!("{name}: {e}"));
                for n in ["ação.txt", "vazio.txt", "grande.bin", "prog.exe", "prog32.exe"] {
                    assert!(std::fs::read(to.join("Coisas").join(n)).unwrap() == std::fs::read(d.join("Coisas").join(n)).unwrap(), "{name}: {n}");
                }
                std::fs::remove_dir_all(to).unwrap();
            }
            // Falta um do meio: os de depois não contam.
            std::fs::remove_file(d.join(format!("{name}.003"))).unwrap();
            assert_eq!(Archive::open_with(&z, Some("sol")).err().unwrap().to_string(), crate::MISSING, "{name}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }
    /// Um arquivo mexido em qualquer lugar dá erro, e nunca derruba nem trava o programa.
    #[test]
    #[ignore = "precisa de um 7-Zip, em SMOOTH_7Z"]
    fn estragado_nao_derruba() {
        let d = place("b");
        std::fs::remove_file(d.join("Coisas/prog.exe")).unwrap();
        std::fs::remove_file(d.join("Coisas/prog32.exe")).unwrap();
        std::fs::write(d.join("Coisas/grande.bin"), "de novo e de novo, ".repeat(900)).unwrap();
        let mut x = 7u32;
        for how in [&["-pa", "-mhc=off"][..], &["-pa"], &["-pa", "-mhe=on"], &["-pa", "-mhc=off", "-m0=lzma"], &["-mhc=off", "-m0=ppmd:mem=64k"], &["-pa", "-mhc=off", "-m0=bzip2"], &["-pa", "-mhc=off", "-m0=deflate64"]] {
            let z = seven(&d, how, "x.7z");
            let good = std::fs::read(&z).unwrap();
            std::fs::remove_file(&z).unwrap();
            for turn in 0..400 {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let mut b = good.clone();
                let i = 32 + (x >> 8) as usize % (b.len() - 32);
                if turn % 9 == 0 { b.truncate(i) } else { b[i] = (x >> 3) as u8 }
                // As somas do índice são refeitas, para o estrago chegar mais fundo.
                let (at, size) = (u64::from_le_bytes(b[12..20].try_into().unwrap()) as usize + 32, u64::from_le_bytes(b[20..28].try_into().unwrap()) as usize);
                if let Some(h) = b.get(at..at + size) {
                    let c = crate::crc(0, h);
                    b[28..32].copy_from_slice(&c.to_le_bytes());
                    let c = crate::crc(0, &b[12..32]);
                    b[8..12].copy_from_slice(&c.to_le_bytes());
                }
                std::fs::write(&z, &b).unwrap();
                if let Ok(Some((book, items))) = super::Book::open(&z, Some("a")) {
                    let mut n = 0u64;
                    let _ = book.walk(&z, Some("a"), &items.iter().collect::<Vec<_>>(), &mut |_, pour| {
                        let _ = pour(&mut |b| {
                            n += b.len() as u64;
                            if n > 50 << 20 { Err(crate::stopped()) } else { Ok(()) }
                        });
                        Ok(())
                    });
                }
            }
            std::fs::remove_file(&z).unwrap();
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
