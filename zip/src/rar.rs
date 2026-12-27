//! Rar com senha, no formato de 2013 para cá (rar5). Aqui só se tira a cifra: a cópia aberta do
//! arquivo é montada na hora, aos pedaços, e quem a lê é o leitor do Windows.
use crate::crc;
use crate::lock::{wrong, Cbc};
use crate::other::{Pour, Reel};
use crate::read::{bad, Item, Why};
use std::ffi::c_void;
use std::fs::File;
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
    /// A soma dos dados, e se ela também depende da senha.
    crc: Option<u32>,
    salted: bool,
}
#[derive(Clone)]
enum Part {
    Head(Vec<u8>),
    /// O cabeçalho de um arquivo compactado e trancado: o tamanho certo dos dados que vêm a
    /// seguir, sem o enchimento da cifra, só se descobre com a senha.
    Late { flags: u64, extra: Vec<u8>, body: Vec<u8> },
    /// Onde está, quanto ocupa e quanto disso interessa.
    Data { at: u64, size: u64, give: u64, lock: Option<(Lock, [u8; 16])> },
}
pub(crate) struct Book {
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
/// O cabeçalho que começa em `at`, e onde ele acaba. Nada no fim do arquivo.
fn take(f: &mut File, at: u64, keys: Option<&Keys>) -> Result<Option<(Vec<u8>, u64)>> {
    f.seek(SeekFrom::Start(at))?;
    let mut raw = vec![];
    let mut more = |raw: &mut Vec<u8>, n: usize| -> Result<usize> {
        let had = raw.len();
        f.take(n as u64).read_to_end(raw)?;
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
    /// Nada se não há senha nele, ou se é de um tipo que não conhecemos: aí o Windows tenta.
    pub fn open(p: &Path, key: Option<&str>) -> Result<Option<(Book, Vec<Item>)>> {
        let mut f = File::open(p)?;
        let all = f.metadata()?.len();
        let mut s = [0; 8];
        if f.read_exact(&mut s).is_err() || s != SIGN {
            return Ok(None);
        }
        let mut b = Book { parts: vec![Part::Head(SIGN.to_vec())], pieces: vec![], names: SIGN.to_vec() };
        let (mut at, mut keys) = (8u64, None);
        loop {
            let (h, end) = match take(&mut f, at, keys.as_ref()) {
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
                    let k = l.keys(key)?;
                    // Sem a prova, só o primeiro cabeçalho diz se a senha é esta.
                    if l.check.is_none() && !matches!(take(&mut f, at, Some(&k)), Ok(Some(_))) {
                        return Err(wrong());
                    }
                    keys = Some(k);
                }
                1 => {
                    // Um dos vários pedaços de um rar dividido.
                    let mut t = Text(body);
                    let how = t.num()?;
                    if how & 1 != 0 {
                        return if keys.is_some() { Err(Error::new(ErrorKind::PermissionDenied, "tem senha")) } else { Ok(None) };
                    }
                    b.parts.push(Part::Head(head(1, flags, &[], 0, body)));
                    let mut o = vec![];
                    // Sem dados, não há como ser sólido.
                    put(&mut o, how & !4);
                    o.extend_from_slice(t.0);
                    b.names.extend(head(1, flags, &[], 0, &o));
                }
                2 => b.file(flags, extra, (end, data.min(all.saturating_sub(end)), data), body)?,
                5 => {
                    b.parts.push(Part::Head(head(5, flags, &[], 0, body)));
                    b.names.extend(head(5, flags, &[], 0, body));
                    break;
                }
                // Recuperação, comentários e o índice de abrir depressa: nada disso faz falta.
                _ => {}
            }
        }
        if keys.is_none() && b.pieces.iter().all(|p| p.lock.is_none()) {
            return Ok(None);
        }
        let mut items = crate::other::list_of(&Reel::over(View::new(File::open(p)?, vec![Part::Head(b.names.clone())], None))?)?;
        for i in &mut items {
            let locked = b.pieces.get(i.at as usize).is_some_and(|p| p.lock.is_some()) || keys.is_some();
            i.shut = (locked && !i.dir).then_some(Why::Locked);
        }
        Ok(Some((b, items)))
    }
    fn file(&mut self, flags: u64, extra: &[u8], (at, there, data): (u64, u64, u64), body: &[u8]) -> Result<()> {
        let mut t = Text(body);
        let (how, size, look) = (t.num()?, t.num()?, t.num()?);
        let time = if how & 2 != 0 { Some(t.four()?) } else { None };
        let sum = if how & 4 != 0 { Some(t.four()?) } else { None };
        let rest = t.0;
        let mut t = Text(rest);
        let pack = t.num()?;
        let method = pack >> 7 & 7;
        let (mut left, mut lock, mut salted) = (vec![], None, false);
        let mut e = Text(extra);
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
                    salted = how & 2 != 0;
                    lock = Some(t.lock(how, true)?);
                }
                kind => left.push((kind, r)),
            }
        }
        let (mut o, mut x) = (vec![], vec![]);
        for (kind, r) in left {
            // A outra soma também foi temperada com a senha: quem lê a acharia errada.
            if kind != 2 || lock.is_none() {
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
        // Sem compactação, o que completa o último bloco da cifra sairia junto.
        let give = if lock.is_some() && method == 0 { size.min(data) } else { data };
        self.parts.push(if lock.is_some() && method > 0 && give > 0 { Part::Late { flags, extra: x, body: o } } else { Part::Head(head(2, flags, &x, give, &o)) });
        if give > 0 {
            self.parts.push(Part::Data { at, size: there, give, lock: lock.clone() });
        }
        self.pieces.push(Piece { lock: lock.map(|l| l.0), crc: sum, salted });
        Ok(())
    }
    fn view(&self, p: &Path, key: Option<&str>) -> Result<Box<View>> {
        Ok(View::new(File::open(p)?, self.parts.clone(), key))
    }
    /// Se a senha errada se denuncia sozinha, sem ser pelos dados saírem estragados.
    pub fn proves(&self) -> bool {
        self.pieces.iter().filter_map(|p| p.lock.as_ref()).all(|l| l.check.is_some())
    }
    /// Como `other::walk`. Um rar feito com BLAKE2 no lugar do CRC sai sem essa última conferência.
    pub fn walk(&self, p: &Path, key: Option<&str>, items: &[&Item], each: &mut dyn FnMut(&Item, Pour) -> Result<()>) -> Result<()> {
        let mut known: Vec<(Lock, Keys)> = vec![];
        crate::other::walk_of(&Reel::over(self.view(p, key)?)?, items, &mut |i, pour| {
            let Some((piece, l)) = self.pieces.get(i.at as usize).and_then(|p| Some((p, p.lock.as_ref()?))) else { return each(i, pour) };
            each(i, &mut |out| {
                let key = key.ok_or_else(|| Error::new(ErrorKind::PermissionDenied, crate::NO_KEY))?;
                if !known.iter().any(|k| k.0 == *l) {
                    known.push((l.clone(), l.keys(key)?));
                }
                let mut sum = 0;
                pour(&mut |b| {
                    sum = crc(sum, b);
                    out(b)
                })?;
                let mut c = sum;
                if piece.salted {
                    let (mut h, k) = ([0; 32], &known.iter().find(|k| k.0 == *l).unwrap().1);
                    unsafe { BCryptHash(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(&k.sum), &sum.to_le_bytes(), &mut h) }.ok().map_err(|_| Error::other("o Windows não conferiu os dados"))?;
                    c = h.chunks_exact(4).fold(0, |c, b| c ^ u32::from_le_bytes(b.try_into().unwrap()));
                }
                if piece.crc.is_some_and(|x| x != c) { Err(bad("os dados estão estragados")) } else { Ok(()) }
            })
        })
    }
}

/// O rar como seria sem a senha, do começo ao fim.
pub(crate) struct View {
    f: File,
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
    fn new(f: File, parts: Vec<Part>, key: Option<&str>) -> Box<View> {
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
    fn exact(&mut self, at: u64, size: u64, mut c: Cbc, iv: [u8; 16]) -> Option<u64> {
        let mut pos = 0u64;
        loop {
            let from = pos / 16 * 16;
            let mut raw = [0u8; 48];
            // Um bloco antes, que é de onde a cifra continua.
            let back = if from == 0 { 0 } else { 16 };
            let n = (size - from).min(32) as usize;
            self.f.seek(SeekFrom::Start(at + from - back)).ok()?;
            self.f.read_exact(&mut raw[16 - back as usize..16 + n]).ok()?;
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
        let (at, size, give, lock) = match part {
            Part::Head(h) => {
                self.buf.clone_from(h);
                self.at += 1;
                return Ok(());
            }
            Part::Late { flags, extra, body } => {
                let (flags, extra, body) = (*flags, extra.clone(), body.clone());
                let Some(Part::Data { at, size, give, lock: Some((l, iv)) }) = self.parts.get(self.at + 1).cloned() else { return Err(broken()) };
                let real = match self.unlock(&l, iv)? {
                    Some(c) => self.exact(at, size, c, iv).unwrap_or(give),
                    None => give,
                };
                if let Some(Part::Data { give, .. }) = self.parts.get_mut(self.at + 1) {
                    *give = real;
                }
                self.buf = head(2, flags, &extra, real, &body);
                self.at += 1;
                return Ok(());
            }
            Part::Data { at, size, give, lock } => (*at, *size, *give, lock.clone()),
        };
        if self.gone == 0 {
            (self.now, self.blank) = (None, false);
            self.f.seek(SeekFrom::Start(at))?;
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
            self.f.read_exact(&mut self.buf)?;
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
        // Sem senha, quem lê é o Windows; e um pedaço de vários ainda não.
        assert!(super::Book::open(&make(&d, &[], "livre.rar"), None).unwrap().is_none());
        make(&d, &["-pa", "-v300k", "-m0"], "varios.rar");
        assert!(super::Book::open(&d.join("varios.part1.rar"), Some("a")).unwrap().is_none());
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
    /// Um arquivo mexido em qualquer lugar dá erro, e nunca derruba nem trava o programa.
    #[test]
    #[ignore = "precisa do WinRAR"]
    fn estragado_nao_derruba() {
        let d = place("b");
        std::fs::write(d.join("Coisas/grande.bin"), "de novo e de novo, ".repeat(900)).unwrap();
        std::fs::remove_file(d.join("Coisas/prog.exe")).unwrap();
        let (mut x, mut silent) = (7u32, 0);
        for (k, how) in ["-pa", "-hpa"].iter().enumerate() {
            let good = std::fs::read(make(&d, &[how], &format!("{k}.rar"))).unwrap();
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
        assert_eq!(silent, 0);
        std::fs::remove_dir_all(d).unwrap();
    }
}
