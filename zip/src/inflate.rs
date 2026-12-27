//! Descompacta "deflate" (RFC 1951) aos poucos, com uma janela de 64 KB.
use std::io::{Error, ErrorKind, Read, Result};

fn bad() -> Error {
    Error::new(ErrorKind::InvalidData, "os dados estão estragados")
}

struct Bits<'a, R: Read> {
    r: &'a mut R,
    buf: Box<[u8; 1 << 15]>,
    at: usize,
    end: usize,
    hold: u64,
    n: u32,
}
impl<R: Read> Bits<'_, R> {
    fn fill(&mut self) -> Result<()> {
        while self.n <= 56 {
            if self.at == self.end {
                (self.at, self.end) = (0, self.r.read(&mut self.buf[..])?);
                if self.end == 0 {
                    return Ok(());
                }
            }
            self.hold |= (self.buf[self.at] as u64) << self.n;
            self.at += 1;
            self.n += 8;
        }
        Ok(())
    }
    fn take(&mut self, n: u32) -> Result<u32> {
        if self.n < n {
            self.fill()?;
            if self.n < n {
                return Err(bad());
            }
        }
        let v = (self.hold & ((1u64 << n) - 1)) as u32;
        self.hold >>= n;
        self.n -= n;
        Ok(v)
    }
}

const FAST: u32 = 10;
/// Uma tabela de códigos: os curtos saem numa olhada, os longos comprimento a comprimento.
struct Codes {
    fast: Vec<u16>,
    count: [u16; 16],
    symbols: Vec<u16>,
}
impl Codes {
    fn new(lens: &[u8]) -> Result<Codes> {
        let mut count = [0u16; 16];
        for l in lens {
            count[*l as usize] += 1;
        }
        count[0] = 0;
        let mut left = 1i32;
        for c in &count[1..] {
            left = left * 2 - *c as i32;
            if left < 0 {
                return Err(bad());
            }
        }
        let mut at = [0u16; 16];
        let mut code = [0u32; 16];
        for i in 1..16 {
            at[i] = at[i - 1] + count[i - 1];
            code[i] = (code[i - 1] + count[i - 1] as u32) << 1;
        }
        let mut symbols = vec![0u16; lens.len()];
        let mut fast = vec![0u16; 1 << FAST];
        for (s, l) in lens.iter().enumerate().filter(|x| *x.1 > 0) {
            let l = *l as usize;
            symbols[at[l] as usize] = s as u16;
            at[l] += 1;
            let c = code[l];
            code[l] += 1;
            if l as u32 <= FAST {
                let mut i = (c.reverse_bits() >> (32 - l)) as usize;
                while i < 1 << FAST {
                    fast[i] = (s as u16) << 4 | l as u16;
                    i += 1 << l;
                }
            }
        }
        Ok(Codes { fast, count, symbols })
    }
    #[inline]
    fn next<R: Read>(&self, b: &mut Bits<R>) -> Result<u16> {
        if b.n < 15 {
            b.fill()?;
        }
        let f = self.fast[(b.hold & ((1 << FAST) - 1)) as usize];
        if f != 0 {
            let l = (f & 15) as u32;
            if l > b.n {
                return Err(bad());
            }
            b.hold >>= l;
            b.n -= l;
            return Ok(f >> 4);
        }
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for l in 1..16 {
            code |= b.take(1)? as i32;
            let n = self.count[l] as i32;
            if code - n < first {
                return Ok(self.symbols[(index + code - first) as usize]);
            }
            index += n;
            first = (first + n) << 1;
            code <<= 1;
        }
        Err(bad())
    }
}

pub const LEN: [(u16, u8); 29] = [
    (3, 0), (4, 0), (5, 0), (6, 0), (7, 0), (8, 0), (9, 0), (10, 0), (11, 1), (13, 1), (15, 1), (17, 1), (19, 2), (23, 2), (27, 2), (31, 2), (35, 3), (43, 3), (51, 3), (59, 3), (67, 4), (83, 4), (99, 4), (115, 4), (131, 5), (163, 5), (195, 5), (227, 5), (258, 0),
];
pub const DIST: [(u16, u8); 30] = [
    (1, 0), (2, 0), (3, 0), (4, 0), (5, 1), (7, 1), (9, 2), (13, 2), (17, 3), (25, 3), (33, 4), (49, 4), (65, 5), (97, 5), (129, 6), (193, 6), (257, 7), (385, 7), (513, 8), (769, 8), (1025, 9), (1537, 9), (2049, 10), (3073, 10), (4097, 11), (6145, 11), (8193, 12), (12289, 12), (16385, 13), (24577, 13),
];
pub const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

struct Out<'a, W: FnMut(&[u8]) -> Result<()>> {
    w: &'a mut W,
    win: Vec<u8>,
    at: usize,
    /// O que já saiu da janela para fora.
    sent: usize,
    /// Já deu a volta: a janela toda vale.
    full: bool,
}
const WIN: usize = 1 << 16;
impl<W: FnMut(&[u8]) -> Result<()>> Out<'_, W> {
    fn flush(&mut self) -> Result<()> {
        (self.w)(&self.win[self.sent..self.at])?;
        self.sent = self.at;
        Ok(())
    }
    #[inline]
    fn put(&mut self, b: u8) -> Result<()> {
        self.win[self.at] = b;
        self.at += 1;
        if self.at == WIN {
            self.flush()?;
            (self.at, self.sent, self.full) = (0, 0, true);
        }
        Ok(())
    }
    #[inline]
    fn copy(&mut self, len: usize, dist: usize) -> Result<()> {
        if !self.full && dist > self.at {
            return Err(bad());
        }
        let from = (self.at + WIN - dist) % WIN;
        // Sem dar a volta e sem se sobrepor, sai de uma vez.
        if self.at + len < WIN && from + len <= WIN && dist >= len {
            self.win.copy_within(from..from + len, self.at);
            self.at += len;
            return Ok(());
        }
        for i in 0..len {
            let b = self.win[(from + i) % WIN];
            self.put(b)?;
        }
        Ok(())
    }
}

/// Lê de `r` até o fim do fluxo e entrega os pedaços a `w`.
pub fn inflate(r: &mut impl Read, w: &mut impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    undo(r, w, false)
}
/// O mesmo, aos pedidos: quem trabalha é outra linha, que para quando ninguém mais quer.
pub(crate) struct Piped {
    from: Option<std::sync::mpsc::Receiver<Result<Vec<u8>>>>,
    work: Option<std::thread::JoinHandle<()>>,
    now: Vec<u8>,
    at: usize,
}
impl Piped {
    pub fn new(mut src: crate::lzma::Src, wide: bool) -> Piped {
        let (tx, from) = std::sync::mpsc::sync_channel(2);
        let work = std::thread::spawn(move || {
            let r = undo(&mut src, &mut |b| tx.send(Ok(b.to_vec())).map_err(|_| crate::stopped()), wide);
            if let Err(e) = r {
                let _ = tx.send(Err(e));
            }
        });
        Piped { from: Some(from), work: Some(work), now: vec![], at: 0 }
    }
}
impl Drop for Piped {
    /// Espera a outra linha: quando a leitura acaba, o arquivo já está fechado.
    fn drop(&mut self) {
        self.from = None;
        self.work.take().map(|w| w.join());
    }
}
impl Read for Piped {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        while self.at == self.now.len() {
            match self.from.as_ref().map(|f| f.recv()) {
                Some(Ok(v)) => (self.now, self.at) = (v?, 0),
                _ => return Ok(0),
            }
        }
        let n = b.len().min(self.now.len() - self.at);
        b[..n].copy_from_slice(&self.now[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}
/// `wide` é o Deflate64, o que o Explorador usa num zip de mais de 2 GB: vai mais longe, e uma
/// repetição pode ter até 64 KB.
pub(crate) fn undo(r: &mut impl Read, w: &mut impl FnMut(&[u8]) -> Result<()>, wide: bool) -> Result<()> {
    let far = if wide { 32 } else { 30 };
    let mut b = Bits { r, buf: Box::new([0; 1 << 15]), at: 0, end: 0, hold: 0, n: 0 };
    let mut o = Out { w, win: vec![0; WIN], at: 0, sent: 0, full: false };
    let fixed = || -> Result<(Codes, Codes)> {
        let mut l = [8u8; 288];
        l[144..256].fill(9);
        l[256..280].fill(7);
        Ok((Codes::new(&l)?, Codes::new(&[5; 32][..far])?))
    };
    loop {
        let last = b.take(1)? == 1;
        let (lit, dist) = match b.take(2)? {
            0 => {
                let odd = b.n % 8;
                b.take(odd)?;
                let (n, m) = (b.take(16)?, b.take(16)?);
                if n != m ^ 0xffff {
                    return Err(bad());
                }
                for _ in 0..n {
                    let c = b.take(8)? as u8;
                    o.put(c)?;
                }
                if last {
                    break;
                }
                continue;
            }
            1 => fixed()?,
            2 => {
                let (nl, nd, nc) = (b.take(5)? as usize + 257, b.take(5)? as usize + 1, b.take(4)? as usize + 4);
                if nl > 286 || nd > far {
                    return Err(bad());
                }
                let mut l = [0u8; 19];
                for i in &ORDER[..nc] {
                    l[*i] = b.take(3)? as u8;
                }
                let c = Codes::new(&l)?;
                let mut l = vec![0u8; nl + nd];
                let mut i = 0;
                while i < nl + nd {
                    let s = c.next(&mut b)?;
                    let (v, n) = match s {
                        0..=15 => (s as u8, 1),
                        16 if i > 0 => (l[i - 1], 3 + b.take(2)? as usize),
                        17 => (0, 3 + b.take(3)? as usize),
                        18 => (0, 11 + b.take(7)? as usize),
                        _ => return Err(bad()),
                    };
                    if i + n > l.len() {
                        return Err(bad());
                    }
                    l[i..i + n].fill(v);
                    i += n;
                }
                if l[256] == 0 {
                    return Err(bad());
                }
                (Codes::new(&l[..nl])?, Codes::new(&l[nl..])?)
            }
            _ => return Err(bad()),
        };
        loop {
            let s = lit.next(&mut b)? as usize;
            match s {
                0..=255 => o.put(s as u8)?,
                256 => break,
                _ => {
                    let (base, more) = if wide && s == 285 { (3, 16) } else { *LEN.get(s - 257).ok_or_else(bad)? };
                    let len = base as usize + b.take(more as u32)? as usize;
                    let (base, more) = match dist.next(&mut b)? {
                        30 if wide => (32769, 14),
                        31 if wide => (49153, 14),
                        n => *DIST.get(n as usize).ok_or_else(bad)?,
                    };
                    let d = base as usize + b.take(more as u32)? as usize;
                    o.copy(len, d)?;
                }
            }
        }
        if last {
            break;
        }
    }
    o.flush()
}
