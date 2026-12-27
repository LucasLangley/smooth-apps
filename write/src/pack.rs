//! O zip de um .docx, inteiro na memória e com limites: um arquivo de fora pode mentir sobre tudo.
use smooth_zip::{deflate::deflate, inflate::inflate};
use std::collections::HashMap;
use std::io::{Error, ErrorKind};

/// O maior pedaço aberto, a soma de todos, e quantos.
const PART: usize = 160 << 20;
const TOTAL: usize = 480 << 20;
const MANY: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bad {
    Broken,
    Big,
    Locked,
}
struct Entry {
    at: usize,
    size: usize,
    how: u16,
    flags: u16,
    crc: u32,
}
pub struct Zip<'a> {
    all: &'a [u8],
    entries: HashMap<String, Entry>,
    left: usize,
}
fn n2(b: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(i..i.checked_add(2)?)?.try_into().ok()?) as usize)
}
fn n4(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i.checked_add(4)?)?.try_into().ok()?) as usize)
}
/// Sem barra no começo e em minúsculas: o Word não liga para a caixa das letras.
fn key(s: &str) -> String {
    s.trim_start_matches('/').replace('\\', "/").to_lowercase()
}
impl<'a> Zip<'a> {
    pub fn open(all: &'a [u8]) -> Option<Zip<'a>> {
        let from = all.len().saturating_sub(66_000);
        let end = (from..all.len().saturating_sub(21)).rev().find(|i| all[*i..].starts_with(b"PK\x05\x06"))?;
        let (n, mut at) = (n2(all, end + 10)?, n4(all, end + 16)?);
        if n > MANY {
            return None;
        }
        let mut entries = HashMap::new();
        for _ in 0..n {
            if !all.get(at..)?.starts_with(b"PK\x01\x02") {
                return None;
            }
            let (a, b, c) = (n2(all, at + 28)?, n2(all, at + 30)?, n2(all, at + 32)?);
            let name = String::from_utf8_lossy(all.get(at + 46..at + 46 + a)?).into_owned();
            let e = Entry { at: n4(all, at + 42)?, size: n4(all, at + 20)?, how: n2(all, at + 10)? as u16, flags: n2(all, at + 8)? as u16, crc: n4(all, at + 16)? as u32 };
            // Com nomes repetidos, cada programa leria um: vale o primeiro.
            entries.entry(key(&name)).or_insert(e);
            at += 46 + a + b + c;
        }
        Some(Zip { all, entries, left: TOTAL })
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(|k| k.as_str())
    }
    pub fn has(&self, name: &str) -> bool {
        self.entries.contains_key(&key(name))
    }
    pub fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, Bad> {
        let Some(e) = self.entries.get(&key(name)) else { return Ok(None) };
        if e.flags & 1 != 0 {
            return Err(Bad::Locked);
        }
        let b = self.all;
        let body = || {
            if !b.get(e.at..)?.starts_with(b"PK\x03\x04") {
                return None;
            }
            let from = e.at + 30 + n2(b, e.at + 26)? + n2(b, e.at + 28)?;
            b.get(from..from.checked_add(e.size)?)
        };
        let body = body().ok_or(Bad::Broken)?;
        let most = PART.min(self.left);
        let out = match e.how {
            0 if body.len() <= most => body.to_vec(),
            0 => return Err(Bad::Big),
            8 => {
                let mut out = Vec::with_capacity((body.len() * 4).min(1 << 20));
                let mut big = false;
                let r = inflate(&mut &body[..], &mut |p| {
                    if out.len() + p.len() > most {
                        big = true;
                        return Err(Error::from(ErrorKind::OutOfMemory));
                    }
                    out.extend_from_slice(p);
                    Ok(())
                });
                if big {
                    return Err(Bad::Big);
                }
                r.map_err(|_| Bad::Broken)?;
                out
            }
            _ => return Err(Bad::Broken),
        };
        if crc(&out) != e.crc {
            return Err(Bad::Broken);
        }
        self.left -= out.len();
        Ok(Some(out))
    }
}
pub fn crc(b: &[u8]) -> u32 {
    const T: [u32; 256] = {
        let mut t = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let (mut c, mut k) = (i as u32, 0);
            while k < 8 {
                c = if c & 1 == 1 { 0xedb8_8320 ^ c >> 1 } else { c >> 1 };
                k += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    !b.iter().fold(!0, |c, x| T[((c ^ *x as u32) & 255) as usize] ^ c >> 8)
}

/// `true` no que já vem compactado, como as imagens. `None` se passa do que um zip comum guarda.
pub fn write(parts: &[(String, Vec<u8>, bool)]) -> Option<Vec<u8>> {
    let (mut o, mut dir) = (vec![], vec![]);
    for (name, data, packed) in parts {
        let z = if *packed { None } else { Some(deflate(data, 0, true)).filter(|z| z.len() < data.len()) };
        let (how, body) = z.as_ref().map_or((0u16, data), |z| (8, z));
        let at = u32::try_from(o.len()).ok()?;
        let mut head = vec![20, 0, 0, 0];
        head.extend(how.to_le_bytes());
        // Sem data: o mesmo documento dá sempre o mesmo arquivo. 1º de janeiro de 1980.
        head.extend([0, 0, 0x21, 0]);
        head.extend(crc(data).to_le_bytes());
        head.extend(u32::try_from(body.len()).ok()?.to_le_bytes());
        head.extend(u32::try_from(data.len()).ok()?.to_le_bytes());
        head.extend((name.len() as u16).to_le_bytes());
        head.extend([0, 0]);
        o.extend(b"PK\x03\x04");
        o.extend(&head);
        o.extend(name.as_bytes());
        o.extend(body);
        dir.extend(b"PK\x01\x02\x14\x00");
        dir.extend(&head);
        dir.extend([0; 10]);
        dir.extend(at.to_le_bytes());
        dir.extend(name.as_bytes());
    }
    let (at, n) = (u32::try_from(o.len()).ok()?, (parts.len() as u16).to_le_bytes());
    o.extend(&dir);
    o.extend(b"PK\x05\x06\0\0\0\0");
    o.extend(n);
    o.extend(n);
    o.extend((dir.len() as u32).to_le_bytes());
    o.extend(at.to_le_bytes());
    o.extend([0, 0]);
    Some(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vai_e_volta() {
        let parts = vec![("a/b.xml".to_string(), b"abcabcabcabcabcabcabcabcabcabcabcabc".to_vec(), false), ("v".into(), vec![], false), ("i.png".into(), vec![9; 500], true)];
        let z = write(&parts).unwrap();
        let mut r = Zip::open(&z).unwrap();
        assert_eq!(r.names().count(), 3);
        for (n, d, _) in &parts {
            assert_eq!(r.read(&n.to_uppercase()).unwrap().as_ref(), Some(d));
        }
        assert_eq!(r.read("nada"), Ok(None));
        // Um byte trocado no conteúdo não passa.
        let mut bad = z.clone();
        bad[30 + 7 + 3] ^= 0x55;
        assert!(Zip::open(&bad).unwrap().read("a/b.xml").is_err());
        for n in 0..z.len() {
            if let Some(mut r) = Zip::open(&z[..n]) {
                let _ = r.read("i.png");
            }
        }
    }
    #[test]
    fn bomba_nao_estoura() {
        // 200 MB de zeros cabem em uns 200 KB: a leitura para no limite.
        let z = write(&[("x".into(), vec![0; PART + 1], false)]).unwrap();
        assert!(z.len() < 1 << 20);
        assert_eq!(Zip::open(&z).unwrap().read("x"), Err(Bad::Big));
    }
}
