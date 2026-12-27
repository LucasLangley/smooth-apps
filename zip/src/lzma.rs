//! LZMA e LZMA2, só para ler. Escrito a partir da especificação pública do LZMA SDK.
use crate::read::bad;
use std::io::{Read, Result};

pub(crate) type Src = Box<dyn Read + Send>;
fn broken() -> std::io::Error {
    bad("os dados estão estragados")
}
/// Lê até encher ou acabar.
pub(crate) fn fill(r: &mut dyn Read, b: &mut [u8]) -> Result<usize> {
    let mut n = 0;
    while n < b.len() {
        match r.read(&mut b[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// O decodificador de intervalos: de onde saem os bits.
pub(crate) struct Range {
    buf: Vec<u8>,
    at: usize,
    src: Option<Src>,
    pub range: u32,
    pub code: u32,
    /// Pediu mais do que havia.
    pub dry: bool,
    pub oops: Option<std::io::Error>,
}
impl Range {
    pub fn new(src: Option<Src>) -> Range {
        Range { buf: vec![], at: 0, src, range: 0, code: 0, dry: false, oops: None }
    }
    pub fn byte(&mut self) -> u8 {
        if self.at == self.buf.len() {
            if let Some(s) = &mut self.src {
                self.buf.resize(1 << 16, 0);
                let n = fill(s, &mut self.buf).unwrap_or_else(|e| {
                    self.oops = Some(e);
                    0
                });
                self.buf.truncate(n);
                self.at = 0;
            }
            if self.at == self.buf.len() {
                self.dry = true;
                return 0;
            }
        }
        self.at += 1;
        self.buf[self.at - 1]
    }
    pub fn start(&mut self) -> Result<()> {
        let first = self.byte();
        self.range = u32::MAX;
        self.code = (0..4).fold(0, |c, _| c << 8 | self.byte() as u32);
        self.check()?;
        if first != 0 || self.code == u32::MAX { Err(broken()) } else { Ok(()) }
    }
    fn check(&mut self) -> Result<()> {
        match self.oops.take() {
            Some(e) => Err(e),
            None if self.dry => Err(broken()),
            None => Ok(()),
        }
    }
    #[inline(always)]
    fn even(&mut self) {
        if self.range < 1 << 24 {
            self.range <<= 8;
            self.code = self.code << 8 | self.byte() as u32;
        }
    }
    #[inline(always)]
    fn bit(&mut self, p: &mut u16) -> usize {
        let bound = (self.range >> 11) * *p as u32;
        let b = if self.code < bound {
            self.range = bound;
            *p += (2048 - *p) >> 5;
            0
        } else {
            self.range -= bound;
            self.code -= bound;
            *p -= *p >> 5;
            1
        };
        self.even();
        b
    }
    /// Um número de `bits` bits, do mais alto ao mais baixo.
    fn tree(&mut self, p: &mut [u16], bits: u32) -> usize {
        let mut m = 1;
        for _ in 0..bits {
            m = m << 1 | self.bit(&mut p[m]);
        }
        m - (1 << bits)
    }
    /// Do mais baixo ao mais alto.
    fn back(&mut self, p: &mut [u16], bits: u32) -> u32 {
        let (mut m, mut v) = (1, 0);
        for i in 0..bits {
            let b = self.bit(&mut p[m]);
            m = m << 1 | b;
            v |= (b as u32) << i;
        }
        v
    }
    fn plain(&mut self, bits: u32) -> u32 {
        let mut v = 0;
        for _ in 0..bits {
            self.range >>= 1;
            let b = self.code >= self.range;
            if b {
                self.code -= self.range;
            }
            v = v << 1 | b as u32;
            self.even();
        }
        v
    }
}

const HALF: u16 = 1024;
struct Len {
    which: [u16; 2],
    low: [[u16; 8]; 16],
    mid: [[u16; 8]; 16],
    high: [u16; 256],
}
impl Len {
    const NEW: Len = Len { which: [HALF; 2], low: [[HALF; 8]; 16], mid: [[HALF; 8]; 16], high: [HALF; 256] };
    fn read(&mut self, r: &mut Range, spot: usize) -> usize {
        if r.bit(&mut self.which[0]) == 0 {
            r.tree(&mut self.low[spot], 3)
        } else if r.bit(&mut self.which[1]) == 0 {
            8 + r.tree(&mut self.mid[spot], 3)
        } else {
            16 + r.tree(&mut self.high, 8)
        }
    }
}
struct Odds {
    lit: Vec<u16>,
    is_match: [[u16; 16]; 12],
    is_rep: [u16; 12],
    rep: [[u16; 12]; 3],
    long: [[u16; 16]; 12],
    slot: [[u16; 64]; 4],
    /// De 4 a 13, as pontas das distâncias; cada uma com a sua árvore.
    ends: [[u16; 32]; 10],
    align: [u16; 16],
    len: Len,
    again: Len,
}
impl Odds {
    fn new(lit: usize) -> Odds {
        Odds { lit: vec![HALF; 0x300 << lit], is_match: [[HALF; 16]; 12], is_rep: [HALF; 12], rep: [[HALF; 12]; 3], long: [[HALF; 16]; 12], slot: [[HALF; 64]; 4], ends: [[HALF; 32]; 10], align: [HALF; 16], len: Len::NEW, again: Len::NEW }
    }
}

/// O que já saiu, até onde uma repetição alcança.
struct Window {
    v: Vec<u8>,
    at: usize,
    full: usize,
    total: u64,
}
impl Window {
    /// `all`: quanto vai sair. Um dicionário maior do que isso não serve para nada.
    fn new(dict: u64, all: u64) -> Result<Window> {
        let n = dict.min(all).max(4096);
        // Acima disto, quem pede é um arquivo estragado, ou um computador bem maior.
        let n = usize::try_from(n).ok().filter(|n| *n <= 3 << 29).ok_or(std::io::ErrorKind::OutOfMemory)?;
        let mut v = Vec::new();
        v.try_reserve_exact(n).map_err(|_| std::io::ErrorKind::OutOfMemory)?;
        v.resize(n, 0);
        Ok(Window { v, at: 0, full: 0, total: 0 })
    }
    #[inline(always)]
    fn put(&mut self, b: u8) -> u8 {
        self.v[self.at] = b;
        self.at += 1;
        if self.at == self.v.len() {
            self.at = 0;
        }
        self.full += (self.full < self.v.len()) as usize;
        self.total += 1;
        b
    }
    /// O byte de `d + 1` atrás.
    #[inline(always)]
    fn back(&self, d: usize) -> u8 {
        let i = if self.at > d { self.at - d - 1 } else { self.at + self.v.len() - d - 1 };
        self.v[i]
    }
}

struct Core {
    r: Range,
    w: Window,
    o: Box<Odds>,
    lc: u32,
    lp: u32,
    pb: u32,
    state: usize,
    reps: [usize; 4],
    /// O que falta de uma repetição que não coube.
    left: usize,
    /// Veio a marca de fim.
    end: bool,
}
impl Core {
    fn tune(&mut self, b: u8, lzma2: bool) -> Result<()> {
        let b = b as u32;
        let (lc, lp, pb) = (b % 9, b / 9 % 5, b / 45);
        if pb > 4 || lzma2 && lc + lp > 4 {
            return Err(broken());
        }
        (self.lc, self.lp, self.pb) = (lc, lp, pb);
        Ok(())
    }
    fn fresh(&mut self) {
        *self.o = Odds::new((self.lc + self.lp) as usize);
        (self.state, self.reps, self.left) = (0, [0; 4], 0);
    }
    /// Enche `out`, ou para na marca de fim. Devolve quanto saiu.
    fn run(&mut self, out: &mut [u8]) -> Result<usize> {
        let Core { r, w, o, .. } = self;
        let (low_pos, low_lit) = ((1u64 << self.pb) - 1, (1u64 << self.lp) - 1);
        let mut n = 0;
        loop {
            while self.left > 0 && n < out.len() {
                out[n] = w.put(w.back(self.reps[0]));
                n += 1;
                self.left -= 1;
            }
            if n == out.len() || self.end {
                break;
            }
            let (spot, s) = ((w.total & low_pos) as usize, self.state);
            if r.bit(&mut o.is_match[s][spot]) == 0 {
                let before = if w.full == 0 { 0 } else { w.back(0) };
                let i = (((w.total & low_lit) as usize) << self.lc) + (before as usize >> (8 - self.lc));
                let p = &mut o.lit[0x300 * i..0x300 * (i + 1)];
                let mut m = 1;
                if s >= 7 {
                    if self.reps[0] >= w.full {
                        return Err(broken());
                    }
                    let mut like = w.back(self.reps[0]) as usize;
                    while m < 0x100 {
                        let a = like >> 7 & 1;
                        like <<= 1;
                        let b = r.bit(&mut p[((1 + a) << 8) + m]);
                        m = m << 1 | b;
                        if a != b {
                            break;
                        }
                    }
                }
                while m < 0x100 {
                    m = m << 1 | r.bit(&mut p[m]);
                }
                out[n] = w.put(m as u8);
                n += 1;
                self.state = if s < 4 { 0 } else if s < 10 { s - 3 } else { s - 6 };
            } else {
                let len;
                if r.bit(&mut o.is_rep[s]) == 0 {
                    len = o.len.read(r, spot);
                    self.state = if s < 7 { 7 } else { 10 };
                    let slot = r.tree(&mut o.slot[len.min(3)], 6) as u32;
                    let far = if slot < 4 {
                        slot
                    } else {
                        let bits = (slot >> 1) - 1;
                        let base = (2 | slot & 1) << bits;
                        if slot < 14 { base + r.back(&mut o.ends[slot as usize - 4], bits) } else { base.wrapping_add(r.plain(bits - 4) << 4).wrapping_add(r.back(&mut o.align, 4)) }
                    };
                    if far == u32::MAX {
                        self.end = true;
                        continue;
                    }
                    self.reps = [far as usize, self.reps[0], self.reps[1], self.reps[2]];
                } else {
                    if r.bit(&mut o.rep[0][s]) == 0 {
                        if r.bit(&mut o.long[s][spot]) == 0 {
                            if self.reps[0] >= w.full {
                                return Err(broken());
                            }
                            self.state = if s < 7 { 9 } else { 11 };
                            self.left = 1;
                            continue;
                        }
                    } else {
                        let k = if r.bit(&mut o.rep[1][s]) == 0 { 1 } else { 2 + r.bit(&mut o.rep[2][s]) };
                        self.reps[..=k].rotate_right(1);
                    }
                    len = o.again.read(r, spot);
                    self.state = if s < 7 { 8 } else { 11 };
                }
                if self.reps[0] >= w.full {
                    return Err(broken());
                }
                self.left = len + 2;
            }
            if r.dry {
                break;
            }
        }
        r.check()?;
        Ok(n)
    }
}

pub(crate) struct Lzma(Core);
impl Lzma {
    /// `all`: quanto vai sair; quem chama não pede mais do que isso.
    pub fn new(src: Src, props: &[u8], all: u64) -> Result<Lzma> {
        let p: &[u8; 5] = props.get(..5).and_then(|p| p.try_into().ok()).ok_or_else(broken)?;
        let dict = u32::from_le_bytes(p[1..].try_into().unwrap());
        let mut c = Core { r: Range::new(Some(src)), w: Window::new(dict as u64, all)?, o: Box::new(Odds::new(0)), lc: 0, lp: 0, pb: 0, state: 0, reps: [0; 4], left: 0, end: false };
        c.tune(p[0], false)?;
        c.fresh();
        c.r.start()?;
        Ok(Lzma(c))
    }
}
impl Read for Lzma {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        self.0.run(b)
    }
}

pub(crate) struct Lzma2 {
    c: Core,
    src: Src,
    /// O que falta deste pedaço, e se ele vem sem compactar.
    chunk: usize,
    raw: bool,
    done: bool,
    /// Os pedaços do começo têm de trazer o dicionário e os ajustes.
    need_dict: bool,
    need_tune: bool,
    need_odds: bool,
}
impl Lzma2 {
    pub fn new(src: Src, props: &[u8], all: u64) -> Result<Lzma2> {
        let b = *props.first().filter(|b| **b <= 40).ok_or_else(broken)? as u32;
        let dict = if b == 40 { u32::MAX as u64 } else { (2 | b as u64 & 1) << (b / 2 + 11) };
        let c = Core { r: Range::new(None), w: Window::new(dict, all)?, o: Box::new(Odds::new(0)), lc: 0, lp: 0, pb: 0, state: 0, reps: [0; 4], left: 0, end: false };
        Ok(Lzma2 { c, src, chunk: 0, raw: false, done: false, need_dict: true, need_tune: true, need_odds: true })
    }
    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut b = [0; N];
        if fill(&mut self.src, &mut b)? < N { Err(broken()) } else { Ok(b) }
    }
    fn next(&mut self) -> Result<()> {
        // Uma repetição não passa de um pedaço para o outro.
        if self.c.left > 0 {
            return Err(broken());
        }
        let [head] = self.take()?;
        if head == 0 {
            self.done = true;
            return Ok(());
        }
        if head == 1 || head >= 0xe0 {
            (self.c.w.full, self.c.w.total, self.c.w.at) = (0, 0, 0);
            self.need_dict = false;
        } else if self.need_dict {
            return Err(broken());
        }
        self.raw = head < 0x80;
        if self.raw {
            if head > 2 {
                return Err(broken());
            }
            self.chunk = u16::from_be_bytes(self.take()?) as usize + 1;
            // Depois de um pedaço cru, o estado tem de recomeçar.
            self.need_odds |= head == 1;
            return Ok(());
        }
        let [a, b, c, d] = self.take()?;
        self.chunk = ((head as usize & 31) << 16 | (a as usize) << 8 | b as usize) + 1;
        let packed = ((c as usize) << 8 | d as usize) + 1;
        let reset = head >> 5 & 3;
        if reset >= 2 {
            let [p] = self.take()?;
            self.c.tune(p, true)?;
            self.need_tune = false;
        }
        if self.need_tune || reset == 0 && self.need_odds {
            return Err(broken());
        }
        if reset > 0 {
            self.c.fresh();
            self.need_odds = false;
        }
        let r = &mut self.c.r;
        r.buf.resize(packed, 0);
        r.at = 0;
        if fill(&mut self.src, &mut r.buf)? < packed {
            return Err(broken());
        }
        r.start()
    }
}
impl Read for Lzma2 {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        while self.chunk == 0 && !self.done {
            self.next()?;
        }
        if self.done || b.is_empty() {
            return Ok(0);
        }
        let n = b.len().min(self.chunk);
        let b = &mut b[..n];
        if self.raw {
            if fill(&mut self.src, b)? < n {
                return Err(broken());
            }
            for x in b.iter() {
                self.c.w.put(*x);
            }
        } else if self.c.run(b)? < n {
            return Err(broken());
        }
        self.chunk -= n;
        Ok(n)
    }
}

/// Endereços de saltos que ficaram absolutos para compactar melhor voltam a ser relativos.
pub(crate) struct Bcj {
    src: Src,
    buf: Vec<u8>,
    at: usize,
    /// Até onde já está pronto.
    good: usize,
    ip: u32,
    state: u32,
    end: bool,
}
impl Bcj {
    pub fn new(src: Src) -> Bcj {
        Bcj { src, buf: vec![], at: 0, good: 0, ip: 0, state: 0, end: false }
    }
}
fn edge(b: u8) -> bool {
    b == 0 || b == 0xff
}
/// Devolve quantos bytes ficaram prontos: os últimos dependem dos que ainda vêm.
fn x86(d: &mut [u8], ip: u32, state: &mut u32) -> usize {
    const FINE: [bool; 8] = [true, true, true, false, true, false, false, false];
    const WHERE: [usize; 8] = [0, 1, 2, 2, 3, 3, 3, 3];
    if d.len() < 5 {
        return 0;
    }
    let (ip, limit) = (ip.wrapping_add(5), d.len() - 4);
    let (mut at, mut last, mut mask) = (0usize, usize::MAX, *state & 7);
    loop {
        while at < limit && d[at] & 0xfe != 0xe8 {
            at += 1;
        }
        if at >= limit {
            break;
        }
        let gap = at.wrapping_sub(last);
        last = at;
        if gap > 3 {
            mask = 0;
        } else {
            mask = mask << (gap - 1) & 7;
            if mask != 0 && (!FINE[mask as usize] || edge(d[at + 4 - WHERE[mask as usize]])) {
                mask = mask << 1 & 7 | 1;
                at += 1;
                continue;
            }
        }
        if !edge(d[at + 4]) {
            mask = mask << 1 & 7 | 1;
            at += 1;
            continue;
        }
        let mut src = u32::from_le_bytes(d[at + 1..at + 5].try_into().unwrap());
        let to = loop {
            let to = src.wrapping_sub(ip.wrapping_add(at as u32));
            if mask == 0 {
                break to;
            }
            let i = WHERE[mask as usize] as u32 * 8;
            if !edge((to >> (24 - i)) as u8) {
                break to;
            }
            src = to ^ ((1u64 << (32 - i)) - 1) as u32;
        };
        d[at + 1..at + 4].copy_from_slice(&to.to_le_bytes()[..3]);
        d[at + 4] = if to >> 24 & 1 == 1 { 0xff } else { 0 };
        at += 5;
    }
    let gap = at.wrapping_sub(last);
    *state = if gap > 3 { 0 } else { mask << (gap - 1) & 7 };
    at
}
impl Read for Bcj {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        if self.at == self.good && !self.end {
            self.buf.drain(..self.good);
            let had = self.buf.len();
            self.buf.resize(1 << 16, 0);
            let n = fill(&mut self.src, &mut self.buf[had..])?;
            self.buf.truncate(had + n);
            self.end = self.buf.len() < 1 << 16;
            self.good = x86(&mut self.buf, self.ip, &mut self.state);
            self.ip = self.ip.wrapping_add(self.good as u32);
            if self.end {
                self.good = self.buf.len();
            }
            self.at = 0;
        }
        let n = b.len().min(self.good - self.at);
        b[..n].copy_from_slice(&self.buf[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// O mesmo, com os saltos guardados à parte: quatro fontes viram uma.
pub(crate) struct Bcj2 {
    main: std::io::BufReader<Src>,
    call: std::io::BufReader<Src>,
    jump: std::io::BufReader<Src>,
    r: Range,
    odds: [u16; 258],
    before: u8,
    ip: u32,
    /// O endereço que ainda não saiu todo.
    rest: ([u8; 4], usize),
}
impl Bcj2 {
    pub fn new(main: Src, call: Src, jump: Src, bits: Src) -> Result<Bcj2> {
        let mut r = Range::new(Some(bits));
        r.start()?;
        let b = |s| std::io::BufReader::with_capacity(1 << 16, s);
        Ok(Bcj2 { main: b(main), call: b(call), jump: b(jump), r, odds: [HALF; 258], before: 0, ip: 0, rest: ([0; 4], 4) })
    }
}
impl Read for Bcj2 {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        use std::io::BufRead;
        let mut n = 0;
        while n < b.len() {
            if self.rest.1 < 4 {
                b[n] = self.rest.0[self.rest.1];
                self.rest.1 += 1;
                n += 1;
                continue;
            }
            let v = self.main.fill_buf()?;
            let Some(&x) = v.first() else { break };
            self.main.consume(1);
            b[n] = x;
            n += 1;
            self.ip = self.ip.wrapping_add(1);
            let before = std::mem::replace(&mut self.before, x);
            if x & 0xfe != 0xe8 && !(before == 0x0f && x & 0xf0 == 0x80) {
                continue;
            }
            // No fim de tudo, o último pode não ter resposta: quem lê sabe quanto pedir.
            let i = match x {
                0xe8 => before as usize,
                0xe9 => 256,
                _ => 257,
            };
            if self.r.bit(&mut self.odds[i]) == 1 {
                let mut a = [0; 4];
                let from = if x == 0xe8 { &mut self.call } else { &mut self.jump };
                if fill(from, &mut a)? < 4 {
                    return Err(broken());
                }
                self.ip = self.ip.wrapping_add(4);
                let to = u32::from_be_bytes(a).wrapping_sub(self.ip);
                self.rest = (to.to_le_bytes(), 0);
                self.before = (to >> 24) as u8;
            }
        }
        Ok(n)
    }
}

/// Cada byte veio como a diferença para o de `n` atrás.
pub(crate) struct Delta {
    src: Src,
    past: Vec<u8>,
    at: usize,
}
impl Delta {
    pub fn new(src: Src, props: &[u8]) -> Result<Delta> {
        Ok(Delta { src, past: vec![0; *props.first().ok_or_else(broken)? as usize + 1], at: 0 })
    }
}
impl Read for Delta {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        let n = self.src.read(b)?;
        for x in &mut b[..n] {
            *x = x.wrapping_add(self.past[self.at]);
            self.past[self.at] = *x;
            self.at = (self.at + 1) % self.past.len();
        }
        Ok(n)
    }
}
