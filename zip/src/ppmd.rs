//! PPMd, a variante H, como o 7z a usa: só para ler. O modelo é o de Dmitry Shkarin, e a conta toda
//! tem de sair igual à de quem escreveu, até a hora em que a memória acaba e ele começa de novo.
//! Por isso a memória é um vetor só, com os endereços de lá.
use crate::lzma::{Range, Src};
use crate::read::bad;
use std::io::{Error, ErrorKind, Read, Result};

/// O tamanho de uma unidade: um contexto, ou dois símbolos.
pub(crate) const UNIT: u32 = 12;
pub(crate) const KINDS: usize = 38;
pub(crate) const MOST: u32 = 124;
pub(crate) const PERIOD: u32 = 7;
pub(crate) const ESCAPES: [u8; 16] = [25, 14, 9, 7, 5, 5, 4, 4, 4, 3, 3, 3, 2, 2, 2, 2];
pub(crate) const START: [u16; 8] = [0x3cdd, 0x1f3f, 0x59bf, 0x48f3, 0x64a1, 0x5abc, 0x6632, 0x6051];

#[derive(Clone, Copy)]
pub(crate) struct See {
    pub sum: u16,
    pub shift: u8,
    pub count: u8,
}
/// Um símbolo num contexto: quantas vezes veio e para onde leva.
#[derive(Clone, Copy)]
pub(crate) struct State {
    pub sym: u8,
    pub freq: u8,
    pub next: u32,
}
/// Os dois modelos leem e escrevem a memória do mesmo jeito.
macro_rules! memory {
    ($t:ty) => {
        impl $t {
            fn get16(&self, p: u32) -> u32 {
                let p = p as usize;
                u16::from_le_bytes([self.m[p], self.m[p + 1]]) as u32
            }
            fn get32(&self, p: u32) -> u32 {
                u32::from_le_bytes(self.m[p as usize..p as usize + 4].try_into().unwrap())
            }
            fn put16(&mut self, p: u32, v: u32) {
                self.m[p as usize..p as usize + 2].copy_from_slice(&(v as u16).to_le_bytes());
            }
            fn put32(&mut self, p: u32, v: u32) {
                self.m[p as usize..p as usize + 4].copy_from_slice(&v.to_le_bytes());
            }
            fn sym(&self, s: u32) -> u8 {
                self.m[s as usize]
            }
            fn freq(&self, s: u32) -> u32 {
                self.m[s as usize + 1] as u32
            }
            fn next(&self, s: u32) -> u32 {
                self.get32(s + 2)
            }
            fn state(&self, s: u32) -> State {
                State { sym: self.sym(s), freq: self.m[s as usize + 1], next: self.next(s) }
            }
            fn set(&mut self, s: u32, v: State) {
                (self.m[s as usize], self.m[s as usize + 1]) = (v.sym, v.freq);
                self.put32(s + 2, v.next);
            }
            fn swap(&mut self, a: u32, b: u32) {
                let (x, y) = (self.state(a), self.state(b));
                self.set(a, y);
                self.set(b, x);
            }
            fn sum(&self, c: u32) -> u32 {
                self.get16(c + 2)
            }
            fn stats(&self, c: u32) -> u32 {
                self.get32(c + 4)
            }
            fn suffix(&self, c: u32) -> u32 {
                self.get32(c + 8)
            }
        }
    };
}
pub(crate) use memory;
memory!(Model);
/// Um contexto tem, em 12 bytes: quantos símbolos, a soma deles, onde estão e o contexto menor.
/// O de um símbolo só guarda o símbolo no lugar da soma e do endereço.
struct Model {
    m: Vec<u8>,
    order: u32,
    size: u32,
    /// Onde a memória começa. O zero é "nenhum".
    base: u32,
    text: u32,
    units: u32,
    lo: u32,
    hi: u32,
    glue: u32,
    free: [u32; KINDS],
    to_units: [u8; KINDS],
    to_kind: [u8; 128],
    min: u32,
    max: u32,
    found: u32,
    fall: u32,
    esc: u32,
    before: u32,
    run: i32,
    run0: i32,
    high: usize,
    see: [[See; 16]; 25],
    plain: See,
    bins: [[u16; 64]; 128],
    ns_see: [u8; 256],
    ns_bin: [u8; 256],
}
/// Os tamanhos de pedaço que há, e o menor deles que serve para cada conta.
pub(crate) fn sizes() -> ([u8; KINDS], [u8; 128]) {
    let (mut to_units, mut to_kind, mut k) = ([0; KINDS], [0; 128], 0);
    for (i, u) in to_units.iter_mut().enumerate() {
        for _ in 0..if i >= 12 { 4 } else { (i >> 2) + 1 } {
            to_kind[k] = i as u8;
            k += 1;
        }
        *u = k as u8;
    }
    (to_units, to_kind)
}
/// Não coube: o modelo começa de novo.
pub(crate) struct Full;

impl Model {
    fn new(order: u32, size: u32) -> Model {
        let base = 4 - (size & 3);
        let (to_units, to_kind) = sizes();
        let (mut ns_see, mut m, mut k) = ([0u8; 256], 3, 1);
        for (i, v) in ns_see.iter_mut().enumerate() {
            if i < 3 {
                *v = i as u8;
                continue;
            }
            *v = m;
            k -= 1;
            if k == 0 {
                m += 1;
                k = m as u32 - 2;
            }
        }
        let mut ns_bin = [6; 256];
        ns_bin[2..11].fill(4);
        (ns_bin[0], ns_bin[1]) = (0, 2);
        let see = See { sum: 0, shift: PERIOD as u8, count: 64 };
        let mut s = Model {
            // Uma unidade a mais, para o fim da lista de pedaços livres.
            m: vec![0; (base + size + UNIT) as usize],
            order, size, base, text: 0, units: 0, lo: 0, hi: 0, glue: 0, free: [0; KINDS], to_units, to_kind, min: 0, max: 0, found: 0, fall: 0, esc: 0, before: 0, run: 0, run0: 0, high: 0,
            see: [[see; 16]; 25], plain: see, bins: [[0; 64]; 128], ns_see, ns_bin,
        };
        s.restart();
        s
    }
    fn restart(&mut self) {
        self.free = [0; KINDS];
        self.text = self.base;
        self.hi = self.text + self.size;
        self.lo = self.hi - self.size / 8 / UNIT * 7 * UNIT;
        (self.units, self.glue) = (self.lo, 0);
        self.fall = self.order;
        self.run0 = -(self.order.min(12) as i32) - 1;
        (self.run, self.before) = (self.run0, 0);
        self.hi -= UNIT;
        (self.min, self.max) = (self.hi, self.hi);
        self.found = self.lo;
        self.lo += 128 * UNIT;
        let c = self.min;
        self.put16(c, 256);
        self.put16(c + 2, 257);
        self.put32(c + 4, self.found);
        self.put32(c + 8, 0);
        for i in 0..256 {
            self.set(self.found + i * 6, State { sym: i as u8, freq: 1, next: 0 });
        }
        for (i, b) in self.bins.iter_mut().enumerate() {
            for (k, v) in b.iter_mut().enumerate() {
                *v = (1 << 14) - START[k & 7] / (i as u16 + 2);
            }
        }
        for (i, s) in self.see.iter_mut().enumerate() {
            s.fill(See { sum: (5 * i as u16 + 10) << (PERIOD - 4), shift: PERIOD as u8 - 4, count: 4 });
        }
    }

    fn many(&self, c: u32) -> u32 {
        self.get16(c)
    }
    /// Onde está o símbolo `y` neste contexto, que o tem com certeza.
    fn seek(&self, c: u32, y: u8) -> u32 {
        let mut s = self.stats(c);
        while self.sym(s) != y {
            s += 6;
        }
        s
    }

    fn kind(&self, units: u32) -> usize {
        self.to_kind[units as usize - 1] as usize
    }
    fn span(&self, kind: usize) -> u32 {
        self.to_units[kind] as u32
    }
    fn give(&mut self, p: u32, kind: usize) {
        self.put32(p, self.free[kind]);
        self.free[kind] = p;
    }
    fn pick(&mut self, kind: usize) -> u32 {
        let p = self.free[kind];
        self.free[kind] = self.get32(p);
        p
    }
    /// Devolve `n` unidades a partir de `p`, em um ou dois pedaços.
    fn scatter(&mut self, p: u32, n: u32) {
        let mut i = self.kind(n);
        if self.span(i) != n {
            i -= 1;
            let k = self.span(i);
            self.give(p + k * UNIT, (n - k - 1) as usize);
        }
        self.give(p, i);
    }
    fn split(&mut self, p: u32, old: usize, new: usize) {
        self.scatter(p + self.span(new) * UNIT, self.span(old) - self.span(new));
    }
    /// Junta os pedaços livres que são vizinhos.
    fn join(&mut self) {
        // Cada pedaço vira: marca, tamanho, próximo e anterior.
        let head = self.base + self.size;
        let mut n = head;
        self.glue = 255;
        for i in 0..KINDS {
            let mut next = std::mem::take(&mut self.free[i]);
            while next != 0 {
                let p = next;
                self.put32(p + 4, n);
                self.put32(n + 8, p);
                n = p;
                next = self.get32(p);
                self.put16(p, 0);
                self.put16(p + 2, self.span(i));
            }
        }
        self.put16(head, 1);
        self.put32(head + 4, n);
        self.put32(n + 8, head);
        if self.lo != self.hi {
            self.put16(self.lo, 1);
        }
        while n != head {
            let mut units = self.get16(n + 2);
            loop {
                let b = n + units * UNIT;
                units += self.get16(b + 2);
                if self.get16(b) != 0 || units >= 0x10000 {
                    break;
                }
                let (next, prev) = (self.get32(b + 4), self.get32(b + 8));
                self.put32(prev + 4, next);
                self.put32(next + 8, prev);
                self.put16(n + 2, units);
            }
            n = self.get32(n + 4);
        }
        n = self.get32(head + 4);
        while n != head {
            let next = self.get32(n + 4);
            let (mut p, mut units) = (n, self.get16(n + 2));
            while units > 128 {
                self.give(p, KINDS - 1);
                (p, units) = (p + 128 * UNIT, units - 128);
            }
            self.scatter(p, units);
            n = next;
        }
    }
    fn rare(&mut self, kind: usize) -> std::result::Result<u32, Full> {
        if self.glue == 0 {
            self.join();
            if self.free[kind] != 0 {
                return Ok(self.pick(kind));
            }
        }
        let mut i = kind;
        loop {
            i += 1;
            if i == KINDS {
                let n = self.span(kind) * UNIT;
                self.glue = self.glue.wrapping_sub(1);
                if self.units - self.text > n {
                    self.units -= n;
                    return Ok(self.units);
                }
                return Err(Full);
            }
            if self.free[i] != 0 {
                let p = self.pick(i);
                self.split(p, i, kind);
                return Ok(p);
            }
        }
    }
    fn alloc(&mut self, kind: usize) -> std::result::Result<u32, Full> {
        if self.free[kind] != 0 {
            return Ok(self.pick(kind));
        }
        let n = self.span(kind) * UNIT;
        if n <= self.hi - self.lo {
            self.lo += n;
            return Ok(self.lo - n);
        }
        self.rare(kind)
    }
    fn context(&mut self) -> std::result::Result<u32, Full> {
        if self.hi != self.lo {
            self.hi -= UNIT;
            Ok(self.hi)
        } else if self.free[0] != 0 {
            Ok(self.pick(0))
        } else {
            self.rare(0)
        }
    }
    fn shrink(&mut self, old: u32, from: u32, to: u32) -> u32 {
        let (a, b) = (self.kind(from), self.kind(to));
        if a == b {
            return old;
        }
        if self.free[b] != 0 {
            let p = self.pick(b);
            self.m.copy_within(old as usize..(old + to * UNIT) as usize, p as usize);
            self.give(old, a);
            return p;
        }
        self.split(old, a, b);
        old
    }

    /// Os contextos que faltavam depois do símbolo achado.
    fn grow(&mut self, skip: bool) -> std::result::Result<u32, Full> {
        let (y, up) = (self.sym(self.found), self.next(self.found));
        let (mut ps, mut n) = ([0u32; 64], 0);
        if !skip {
            ps[0] = self.found;
            n = 1;
        }
        let mut c = self.min;
        while self.suffix(c) != 0 {
            c = self.suffix(c);
            let s = if self.many(c) != 1 { self.seek(c, y) } else { c + 2 };
            let next = self.next(s);
            if next != up {
                c = next;
                if n == 0 {
                    return Ok(c);
                }
                break;
            }
            ps[n] = s;
            n += 1;
        }
        let y = self.m[up as usize];
        let freq = if self.many(c) == 1 {
            self.m[c as usize + 3]
        } else {
            let cf = self.freq(self.seek(c, y)) - 1;
            let s0 = self.sum(c) - self.many(c) - cf;
            1 + if 2 * cf <= s0 { (5 * cf > s0) as u32 } else { (2 * cf + 3 * s0 - 1) / (2 * s0) } as u8
        };
        for s in ps[..n].iter().rev() {
            let new = self.context()?;
            self.put16(new, 1);
            self.set(new + 2, State { sym: y, freq, next: up + 1 });
            self.put32(new + 8, c);
            self.put32(s + 2, new);
            c = new;
        }
        Ok(c)
    }
    fn update(&mut self) {
        if self.learn().is_err() {
            self.restart();
        }
    }
    fn learn(&mut self) -> std::result::Result<(), Full> {
        let State { sym, freq, next } = self.state(self.found);
        let (freq, mut next) = (freq as u32, next);
        if freq < MOST / 4 && self.suffix(self.min) != 0 {
            let c = self.suffix(self.min);
            if self.many(c) == 1 {
                if self.freq(c + 2) < 32 {
                    self.m[c as usize + 3] += 1;
                }
            } else {
                let mut s = self.seek(c, sym);
                if s != self.stats(c) && self.freq(s) >= self.freq(s - 6) {
                    self.swap(s, s - 6);
                    s -= 6;
                }
                if self.freq(s) < MOST - 9 {
                    self.m[s as usize + 1] += 2;
                    self.put16(c + 2, self.sum(c) + 2);
                }
            }
        }
        if self.fall == 0 {
            self.min = self.grow(true)?;
            self.max = self.min;
            self.put32(self.found + 2, self.min);
            return Ok(());
        }
        self.m[self.text as usize] = sym;
        self.text += 1;
        let mut to = self.text;
        if self.text >= self.units {
            return Err(Full);
        }
        if next != 0 {
            // Ainda aponta para o texto: o contexto não foi feito.
            if next < self.units {
                next = self.grow(false)?;
            }
            self.fall -= 1;
            if self.fall == 0 {
                to = next;
                self.text -= (self.max != self.min) as u32;
            }
        } else {
            self.put32(self.found + 2, to);
            next = self.min;
        }
        let ns = self.many(self.min);
        // Num contexto de um símbolo só, a "soma" é o próprio símbolo: o original faz assim.
        let s0 = self.sum(self.min).wrapping_sub(ns).wrapping_sub(freq - 1);
        let mut c = self.max;
        while c != self.min {
            let n = self.many(c);
            if n != 1 {
                if n & 1 == 0 {
                    let old = n / 2;
                    let i = self.kind(old);
                    if i != self.kind(old + 1) {
                        let new = self.alloc(i + 1)?;
                        let from = self.stats(c);
                        self.m.copy_within(from as usize..(from + old * UNIT) as usize, new as usize);
                        self.give(from, i);
                        self.put32(c + 4, new);
                    }
                }
                let sum = self.sum(c);
                self.put16(c + 2, sum + (2 * n < ns) as u32 + 2 * (4 * n <= ns && sum <= 8 * n) as u32);
            } else {
                let s = self.alloc(0)?;
                let mut one = self.state(c + 2);
                one.freq = if (one.freq as u32) < MOST / 4 - 1 { one.freq * 2 } else { MOST as u8 - 4 };
                self.set(s, one);
                self.put32(c + 4, s);
                self.put16(c + 2, one.freq as u32 + self.esc + (ns > 3) as u32);
            }
            let sum = self.sum(c);
            let mut cf = 2 * freq * (sum + 6);
            let sf = s0.wrapping_add(sum);
            if cf < sf.wrapping_mul(6) {
                cf = 1 + (cf > sf) as u32 + (cf >= sf.wrapping_mul(4)) as u32;
                self.put16(c + 2, sum + 3);
            } else {
                cf = 4 + (cf >= sf.wrapping_mul(9)) as u32 + (cf >= sf.wrapping_mul(12)) as u32 + (cf >= sf.wrapping_mul(15)) as u32;
                self.put16(c + 2, sum + cf);
            }
            self.set(self.stats(c) + n * 6, State { sym, freq: cf as u8, next: to });
            self.put16(c, n + 1);
            c = self.suffix(c);
        }
        (self.min, self.max) = (next, next);
        Ok(())
    }
    /// Os números ficaram grandes: divide todos por dois, em ordem.
    fn halve(&mut self) {
        let (c, first) = (self.min, self.stats(self.min));
        let lift = |m: &mut Model, mut s: u32, stop: &dyn Fn(&Model, u32, State) -> bool| {
            let t = m.state(s);
            while s != first && !stop(m, s - 6, t) {
                let up = m.state(s - 6);
                m.set(s, up);
                s -= 6;
            }
            m.set(s, t);
        };
        lift(self, self.found, &|_, _, _| false);
        let more = (self.fall != 0) as u32;
        let mut esc = self.sum(c).wrapping_sub(self.freq(first));
        let mut total = (self.freq(first) + 4 + more) >> 1;
        self.m[first as usize + 1] = total as u8;
        let many = self.many(c);
        let mut s = first;
        for _ in 1..many {
            s += 6;
            esc = esc.wrapping_sub(self.freq(s));
            let f = (self.freq(s) + more) >> 1;
            self.m[s as usize + 1] = f as u8;
            total += f;
            if f > self.freq(s - 6) {
                lift(self, s, &|m, up, t| t.freq as u32 <= m.freq(up));
            }
        }
        if self.freq(s) == 0 {
            let mut gone = 0;
            while self.freq(s) == 0 {
                gone += 1;
                s -= 6;
            }
            esc = esc.wrapping_add(gone);
            let left = many - gone;
            self.put16(c, left);
            if left == 1 {
                let mut t = self.state(first);
                loop {
                    t.freq -= t.freq >> 1;
                    esc >>= 1;
                    if esc <= 1 {
                        break;
                    }
                }
                self.give(first, self.kind((many + 1) >> 1));
                self.found = c + 2;
                self.set(c + 2, t);
                return;
            }
            let (a, b) = ((many + 1) >> 1, (left + 1) >> 1);
            if a != b {
                let p = self.shrink(first, a, b);
                self.put32(c + 4, p);
            }
        }
        self.put16(c + 2, total.wrapping_add(esc).wrapping_sub(esc >> 1));
        self.found = self.stats(c);
    }
    fn follow(&mut self) {
        let next = self.next(self.found);
        if self.fall == 0 && next > self.text {
            (self.min, self.max) = (next, next);
        } else {
            self.update();
        }
    }
    /// O símbolo achado veio mais uma vez.
    fn bump(&mut self) {
        self.put16(self.min + 2, self.sum(self.min) + 4);
        self.m[self.found as usize + 1] += 4;
    }

    /// O próximo byte, ou nada se os dados não fazem sentido.
    fn read(&mut self, r: &mut Range) -> Option<u8> {
        let mut seen = [false; 256];
        let c = self.min;
        let many = self.many(c);
        if many != 1 {
            let mut s = self.stats(c);
            let all = self.sum(c);
            let at = r.part(all)?;
            let mut high = self.freq(s);
            if at < high {
                r.keep(0, high);
                self.found = s;
                let y = self.sym(s);
                self.before = (2 * self.freq(s) > all) as u32;
                self.run += self.before as i32;
                self.bump();
                if self.freq(s) > MOST {
                    self.halve();
                }
                self.follow();
                return Some(y);
            }
            self.before = 0;
            for _ in 1..many {
                s += 6;
                let f = self.freq(s);
                high += f;
                if high > at {
                    r.keep(high - f, f);
                    self.found = s;
                    let y = self.sym(s);
                    self.bump();
                    if self.freq(s) > self.freq(s - 6) {
                        self.swap(s, s - 6);
                        self.found = s - 6;
                        if self.freq(s - 6) > MOST {
                            self.halve();
                        }
                    }
                    self.follow();
                    return Some(y);
                }
            }
            if at >= all {
                return None;
            }
            self.high = high_bit(self.sym(self.found));
            r.keep(high, all - high);
            let first = self.stats(c);
            for i in 0..many {
                seen[self.sym(first + i * 6) as usize] = true;
            }
        } else {
            let one = c + 2;
            self.high = high_bit(self.sym(self.found));
            let col = self.before as usize + self.ns_bin[self.many(self.suffix(c)) as usize - 1] as usize + self.high + 2 * high_bit(self.sym(one)) + (self.run >> 26 & 0x20) as usize;
            let row = self.freq(one) as usize - 1;
            let p = self.bins[row][col] as u32;
            let mean = (p + (1 << (PERIOD - 2))) >> PERIOD;
            if r.coin(p) {
                let p = p - mean;
                self.bins[row][col] = p as u16;
                self.esc = ESCAPES[p as usize >> 10] as u32;
                seen[self.sym(one) as usize] = true;
                self.before = 0;
            } else {
                self.bins[row][col] = (p + (1 << 7) - mean) as u16;
                self.found = one;
                let y = self.sym(one);
                if self.freq(one) < 128 {
                    self.m[one as usize + 1] += 1;
                }
                self.before = 1;
                self.run += 1;
                self.follow();
                return Some(y);
            }
        }
        // Não estava ali: procura nos contextos cada vez menores.
        loop {
            let hidden = self.many(self.min);
            loop {
                self.fall += 1;
                self.min = self.suffix(self.min);
                if self.min == 0 {
                    return None;
                }
                if self.many(self.min) != hidden {
                    break;
                }
            }
            let c = self.min;
            let many = self.many(c);
            let first = self.stats(c);
            let new = (0..many).map(|i| first + i * 6);
            let high: u32 = new.clone().filter(|s| !seen[self.sym(*s) as usize]).map(|s| self.freq(s)).sum();
            let left = many - hidden;
            let mut slot = None;
            let mut esc = 1;
            if many != 256 {
                let row = self.ns_see[left as usize - 1] as usize;
                let col = (left < self.many(self.suffix(c)).wrapping_sub(many)) as usize + 2 * (self.sum(c) < 11 * many) as usize + 4 * (hidden > left) as usize + self.high;
                slot = Some((row, col));
                let see = &mut self.see[row][col];
                let v = see.sum >> see.shift;
                see.sum = see.sum.wrapping_sub(v);
                esc = v.max(1) as u32;
            }
            let all = esc + high;
            let at = r.part(all)?;
            if at < high {
                let mut sum = 0;
                let s = new.filter(|s| !seen[self.sym(*s) as usize]).find(|s| {
                    sum += self.freq(*s);
                    sum > at
                })?;
                let f = self.freq(s);
                r.keep(sum - f, f);
                let see = slot.map_or(&mut self.plain, |(a, b)| &mut self.see[a][b]);
                if (see.shift as u32) < PERIOD {
                    see.count = see.count.wrapping_sub(1);
                    if see.count == 0 {
                        see.sum <<= 1;
                        see.count = (3u32 << see.shift) as u8;
                        see.shift += 1;
                    }
                }
                self.found = s;
                let y = self.sym(s);
                self.bump();
                if self.freq(s) > MOST {
                    self.halve();
                }
                self.run = self.run0;
                self.update();
                return Some(y);
            }
            if at >= all {
                return None;
            }
            r.keep(high, all - high);
            let see = slot.map_or(&mut self.plain, |(a, b)| &mut self.see[a][b]);
            see.sum = see.sum.wrapping_add(all as u16);
            for i in 0..many {
                seen[self.sym(first + i * 6) as usize] = true;
            }
        }
    }
}
fn high_bit(y: u8) -> usize {
    if y >= 0x40 { 8 } else { 0 }
}

impl Range {
    /// Em que parte de `all` o próximo número cai.
    fn part(&mut self, all: u32) -> Option<u32> {
        self.range /= all;
        (self.range > 0).then(|| self.code / self.range)
    }
    fn keep(&mut self, from: u32, size: u32) {
        self.code = self.code.wrapping_sub(from * self.range);
        self.range *= size;
        self.refill();
    }
    fn coin(&mut self, zero: u32) -> bool {
        let edge = (self.range >> 14) * zero;
        let one = self.code >= edge;
        if one {
            self.code -= edge;
            self.range -= edge;
        } else {
            self.range = edge;
        }
        self.refill();
        one
    }
    fn refill(&mut self) {
        while self.range < 1 << 24 {
            self.code = self.code << 8 | self.byte() as u32;
            self.range = (self.range << 8).max(1);
        }
    }
}
pub(crate) struct Ppmd {
    r: Range,
    m: Model,
    left: u64,
}
impl Ppmd {
    pub fn new(src: Src, props: &[u8], all: u64) -> Result<Ppmd> {
        let (order, size) = match props {
            [o, a, b, c, d] => (*o as u32, u32::from_le_bytes([*a, *b, *c, *d])),
            _ => return Err(bad("os dados estão estragados")),
        };
        if !(2..=64).contains(&order) || size < 1 << 11 {
            return Err(bad("os dados estão estragados"));
        }
        // O 7-Zip deixa pedir quase 4 GB; ninguém pede.
        if size > 1 << 30 {
            return Err(Error::new(ErrorKind::Unsupported, "pede memória demais"));
        }
        let mut r = Range::new(Some(src));
        r.start()?;
        Ok(Ppmd { r, m: Model::new(order, size), left: all })
    }
}
impl Read for Ppmd {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        let n = (b.len() as u64).min(self.left) as usize;
        for x in &mut b[..n] {
            let y = self.m.read(&mut self.r);
            if let Some(e) = self.r.oops.take() {
                return Err(e);
            }
            *x = y.filter(|_| !self.r.dry).ok_or_else(|| bad("os dados estão estragados"))?;
        }
        self.left -= n as u64;
        Ok(n)
    }
}
