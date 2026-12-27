//! Xz, como ele vem dentro de um zip: blocos de LZMA2, cada um com os seus filtros.
use crate::lzma::{fill, Bcj, Delta, Lzma2, Src};
use crate::crc;
use crate::read::bad;
use std::io::{Error, ErrorKind, Read, Result};
use std::sync::{Arc, Mutex};

fn broken() -> Error {
    bad("os dados estão estragados")
}
/// A fonte fica com o bloco enquanto ele é lido, e conta o que ele leu.
#[derive(Clone)]
struct Shared(Arc<Mutex<(Src, u64)>>);
impl Read for Shared {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        let mut s = self.0.lock().map_err(|_| broken())?;
        let n = s.0.read(b)?;
        s.1 += n as u64;
        Ok(n)
    }
}
pub(crate) struct Xz {
    src: Shared,
    now: Option<Src>,
    all: u64,
    /// Quanto mede a conferência de cada bloco.
    check: usize,
    begun: bool,
    end: bool,
}
impl Xz {
    pub fn new(src: Src, all: u64) -> Xz {
        Xz { src: Shared(Arc::new(Mutex::new((src, 0)))), now: None, all, check: 0, begun: false, end: false }
    }
    fn take(&mut self, n: usize) -> Result<Vec<u8>> {
        let mut b = vec![0; n];
        if fill(&mut self.src, &mut b)? < n { Err(broken()) } else { Ok(b) }
    }
    fn block(&mut self) -> Result<()> {
        if !self.begun {
            let h = self.take(12)?;
            if h[..7] != *b"\xfd7zXZ\0\0" || h[7] > 15 || crc(0, &h[6..8]).to_le_bytes() != h[8..] {
                return Err(broken());
            }
            self.check = [0, 4, 4, 4, 8, 8, 8, 16, 16, 16, 32, 32, 32, 64, 64, 64][h[7] as usize];
            self.begun = true;
        }
        let size = self.take(1)?[0];
        if size == 0 {
            // Daqui em diante só vem o índice, que não faz falta.
            self.end = true;
            return Ok(());
        }
        let mut h = vec![size];
        h.extend(self.take(size as usize * 4 + 3)?);
        let (h, sum) = h.split_at(h.len() - 4);
        if crc(0, h).to_le_bytes() != sum {
            return Err(broken());
        }
        let (how, mut b) = (h[1], &h[2..]);
        if how & 0x3c != 0 {
            return Err(broken());
        }
        for bit in [0x40, 0x80] {
            if how & bit != 0 {
                num(&mut b)?;
            }
        }
        let mut filters = vec![];
        for _ in 0..=how & 3 {
            let (id, n) = (num(&mut b)?, num(&mut b)? as usize);
            let props = b.get(..n).ok_or_else(broken)?;
            b = &b[n..];
            filters.push((id, props));
        }
        self.src.0.lock().map_err(|_| broken())?.1 = 0;
        let mut r: Src = Box::new(self.src.clone());
        for (i, (id, props)) in filters.into_iter().rev().enumerate() {
            r = match id {
                0x21 if i == 0 => Box::new(Lzma2::new(r, props, self.all)?),
                _ if i == 0 => return Err(broken()),
                3 => Box::new(Delta::new(r, props)?),
                id => Box::new(Bcj::new(r, id, props)?.ok_or_else(|| Error::new(ErrorKind::Unsupported, "usa uma compactação que este programa não conhece"))?),
            };
        }
        self.now = Some(r);
        Ok(())
    }
}
/// Sete bits por byte, do menor para o maior.
fn num(b: &mut &[u8]) -> Result<u64> {
    let mut v = 0;
    for i in 0..9 {
        let (x, rest) = b.split_first().ok_or_else(broken)?;
        *b = rest;
        v |= (*x as u64 & 127) << (7 * i);
        if x & 128 == 0 {
            return Ok(v);
        }
    }
    Err(broken())
}
impl Read for Xz {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        while !self.end && !b.is_empty() {
            let Some(r) = &mut self.now else {
                self.block()?;
                continue;
            };
            let n = r.read(b)?;
            if n > 0 {
                return Ok(n);
            }
            self.now = None;
            let used = self.src.0.lock().map_err(|_| broken())?.1;
            // Completa quatro bytes, e pula a conferência: quem chama já confere a do arquivo.
            let pad = (used.wrapping_neg() & 3) as usize;
            let v = self.take(pad + self.check)?;
            if v[..pad].iter().any(|b| *b != 0) {
                return Err(broken());
            }
        }
        Ok(0)
    }
}
