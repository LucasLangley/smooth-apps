//! Bzip2, só para ler: para o 7z com senha e para os zip que o usam.
use crate::lzma::{Range, Src};
use crate::read::bad;
use std::io::{Error, ErrorKind, Read, Result};

fn broken() -> Error {
    bad("os dados estão estragados")
}
const SUMS: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let (mut c, mut k) = ((i as u32) << 24, 0);
        while k < 8 {
            c = if c >> 31 == 1 { c << 1 ^ 0x04c1_1db7 } else { c << 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};
/// Os códigos de um grupo: o maior de cada comprimento, e a ordem dos símbolos.
struct Codes {
    top: [i32; 21],
    base: [i32; 21],
    order: Vec<u16>,
}
impl Codes {
    fn new(lens: &[u8]) -> Codes {
        let (mut top, mut base, mut order) = ([-1; 21], [0; 21], vec![]);
        let mut code = 0i32;
        for l in 1..=20 {
            base[l] = code - order.len() as i32;
            order.extend(lens.iter().enumerate().filter(|x| *x.1 as usize == l).map(|x| x.0 as u16));
            code = order.len() as i32 + base[l];
            top[l] = code - 1;
            code <<= 1;
        }
        Codes { top, base, order }
    }
}
pub(crate) struct Bzip {
    r: Range,
    hold: u64,
    n: u32,
    /// Quanto cabe num bloco. Zero antes do cabeçalho.
    room: usize,
    /// O bloco: em cada lugar, o byte e onde está o seguinte.
    chain: Vec<u32>,
    at: u32,
    left: usize,
    /// Quantos iguais seguidos já saíram, qual é, e quantos ainda faltam repetir.
    same: u32,
    last: u8,
    more: u32,
    sum: u32,
    want: u32,
    all: u32,
    end: bool,
}
impl Bzip {
    pub fn new(src: Src) -> Bzip {
        Bzip { r: Range::new(Some(src)), hold: 0, n: 0, room: 0, chain: vec![], at: 0, left: 0, same: 0, last: 0, more: 0, sum: 0, want: 0, all: 0, end: false }
    }
    #[inline]
    fn take(&mut self, n: u32) -> u32 {
        while self.n < n {
            self.hold = self.hold << 8 | self.r.byte() as u64;
            self.n += 8;
        }
        self.n -= n;
        (self.hold >> self.n & ((1 << n) - 1)) as u32
    }
    fn check(&mut self) -> Result<()> {
        match self.r.oops.take() {
            Some(e) => Err(e),
            None if self.r.dry => Err(broken()),
            None => Ok(()),
        }
    }
    fn start(&mut self) -> Result<()> {
        let size = (self.take(24), self.take(8));
        self.check()?;
        if size.0 != 0x42_5a68 || !(b'1' as u32..=b'9' as u32).contains(&size.1) {
            return Err(broken());
        }
        self.room = (size.1 - b'0' as u32) as usize * 100_000;
        self.all = 0;
        Ok(())
    }
    /// O próximo bloco, ou nada no fim de tudo.
    fn block(&mut self) -> Result<bool> {
        if self.room == 0 {
            self.start()?;
        }
        loop {
            let (mark, want) = ((self.take(24), self.take(24)), self.take(32));
            self.check()?;
            match mark {
                (0x31_4159, 0x26_5359) => {
                    self.want = want;
                    break;
                }
                (0x17_7245, 0x38_5090) => {
                    if want != self.all {
                        return Err(broken());
                    }
                    // Pode vir outro inteiro logo em seguida, a partir do próximo byte.
                    self.n -= self.n % 8;
                    if self.n == 0 {
                        self.hold = self.r.byte() as u64;
                        self.n = 8;
                        if self.r.dry {
                            return Ok(false);
                        }
                    }
                    self.start()?;
                }
                _ => return Err(broken()),
            }
        }
        if self.take(1) == 1 {
            return Err(Error::new(ErrorKind::Unsupported, "é de um bzip2 antigo demais"));
        }
        let first = self.take(24) as usize;
        let rows = self.take(16);
        let mut used = vec![];
        for i in (0..16).filter(|i| rows >> (15 - i) & 1 == 1) {
            let row = self.take(16);
            used.extend((0..16).filter(|k| row >> (15 - k) & 1 == 1).map(|k| (i * 16 + k) as u8));
        }
        let (groups, picks) = (self.take(3) as usize, self.take(15) as usize);
        if used.is_empty() || !(2..=6).contains(&groups) || picks == 0 {
            return Err(broken());
        }
        let mut front: Vec<u8> = (0..groups as u8).collect();
        let mut which = vec![0u8; picks];
        for w in &mut which {
            let mut k = 0;
            while self.take(1) == 1 {
                k += 1;
                if k >= groups {
                    return Err(broken());
                }
            }
            front[..=k].rotate_right(1);
            *w = front[0];
        }
        let kinds = used.len() + 2;
        let mut codes = vec![];
        for _ in 0..groups {
            let (mut l, mut lens) = (self.take(5), vec![0u8; kinds]);
            for x in &mut lens {
                loop {
                    if !(1..=20).contains(&l) {
                        return Err(broken());
                    }
                    if self.take(1) == 0 {
                        break;
                    }
                    l = if self.take(1) == 0 { l + 1 } else { l - 1 };
                }
                *x = l as u8;
            }
            codes.push(Codes::new(&lens));
        }
        self.check()?;
        // Os símbolos: repetições do primeiro da fila, ou um que passa para a frente.
        let mut count = [0u32; 256];
        self.chain.clear();
        let (mut run, mut step) = (0usize, 1usize);
        'all: for w in which {
            let c = &codes[w as usize];
            for _ in 0..50 {
                let (mut code, mut l) = (self.take(1) as i32, 1);
                while code > c.top[l] {
                    l += 1;
                    if l > 20 {
                        return Err(broken());
                    }
                    code = code << 1 | self.take(1) as i32;
                }
                let s = *c.order.get((code - c.base[l]) as usize).ok_or_else(broken)? as usize;
                if s < 2 {
                    run += step << s;
                    step <<= 1;
                    if run > self.room {
                        return Err(broken());
                    }
                    continue;
                }
                if run > 0 {
                    if self.chain.len() + run > self.room {
                        return Err(broken());
                    }
                    self.chain.resize(self.chain.len() + run, used[0] as u32);
                    count[used[0] as usize] += run as u32;
                    (run, step) = (0, 1);
                }
                if s == kinds - 1 {
                    step = 0;
                    break 'all;
                }
                if self.chain.len() == self.room {
                    return Err(broken());
                }
                used[..s].rotate_right(1);
                self.chain.push(used[0] as u32);
                count[used[0] as usize] += 1;
            }
            self.check()?;
        }
        self.check()?;
        // Sem a marca de fim, o bloco está cortado.
        if step != 0 || first >= self.chain.len() {
            return Err(broken());
        }
        let mut sum = 0;
        for c in &mut count {
            (*c, sum) = (sum, sum + *c);
        }
        for i in 0..self.chain.len() {
            let y = (self.chain[i] & 255) as usize;
            self.chain[count[y] as usize] |= (i as u32) << 8;
            count[y] += 1;
        }
        self.at = self.chain[first] >> 8;
        self.left = self.chain.len();
        (self.same, self.more, self.sum) = (0, 0, u32::MAX);
        Ok(true)
    }
}
impl Read for Bzip {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        let mut n = 0;
        while n < b.len() && !self.end {
            if self.more > 0 {
                self.more -= 1;
            } else if self.left > 0 {
                let x = self.chain[self.at as usize];
                (self.at, self.left) = (x >> 8, self.left - 1);
                // Depois de quatro iguais vem quantos mais.
                if self.same == 4 {
                    (self.same, self.more) = (0, x & 255);
                    continue;
                }
                let y = x as u8;
                self.same = if self.same > 0 && y == self.last { self.same + 1 } else { 1 };
                self.last = y;
            } else {
                if !self.chain.is_empty() {
                    if !self.sum != self.want {
                        return Err(broken());
                    }
                    self.all = self.all.rotate_left(1) ^ self.want;
                }
                self.end = !self.block()?;
                continue;
            }
            b[n] = self.last;
            self.sum = self.sum << 8 ^ SUMS[(self.sum >> 24) as usize ^ self.last as usize];
            n += 1;
        }
        Ok(n)
    }
}
