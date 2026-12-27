//! PPMd, a variante I, como o zip a usa: só para ler. Parecida com a H do 7z, mas a memória é
//! guardada de outro jeito e, quando ela acaba, o modelo pode ser podado em vez de recomeçar.
use crate::lzma::{Range, Src};
use crate::ppmd::{memory, sizes, Full, See, State, ESCAPES, KINDS, MOST, PERIOD, START, UNIT};
use crate::read::bad;
use std::io::{Error, ErrorKind, Read, Result};

/// O começo de um pedaço livre.
const FREE: u32 = u32::MAX;

/// Um contexto tem, em 12 bytes: quantos símbolos além do primeiro, as marcas, a soma, onde estão e
/// o contexto menor. O de um símbolo só guarda o símbolo no lugar da soma e do endereço.
struct Model {
    m: Vec<u8>,
    order: u32,
    size: u32,
    base: u32,
    /// Poda, em vez de recomeçar.
    prune: bool,
    text: u32,
    units: u32,
    lo: u32,
    hi: u32,
    glue: u32,
    free: [u32; KINDS],
    /// Quantos pedaços livres há de cada tamanho.
    spare: [u32; KINDS],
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
    see: [[See; 32]; 24],
    plain: See,
    bins: [[u16; 64]; 25],
    ns: [u8; 260],
}
memory!(Model);
type May<T> = std::result::Result<T, Full>;

fn high_bit(y: u8) -> u8 {
    if y >= 0x40 { 8 } else { 0 }
}
impl Model {
    fn new(order: u32, size: u32, prune: bool) -> Model {
        let base = 4 - (size & 3);
        let (to_units, to_kind) = sizes();
        let (mut ns, mut m, mut k) = ([0u8; 260], 5, 1);
        for (i, v) in ns.iter_mut().enumerate() {
            if i < 5 {
                *v = i as u8;
                continue;
            }
            *v = m;
            k -= 1;
            if k == 0 {
                m += 1;
                k = m as u32 - 4;
            }
        }
        let see = See { sum: 0, shift: PERIOD as u8, count: 64 };
        let mut s = Model {
            m: vec![0; (base + size + UNIT) as usize],
            order, size, base, prune, text: 0, units: 0, lo: 0, hi: 0, glue: 0, free: [0; KINDS], spare: [0; KINDS], to_units, to_kind, min: 0, max: 0, found: 0, fall: 0, esc: 0, before: 0, run: 0, run0: 0,
            see: [[see; 32]; 24], plain: see, bins: [[0; 64]; 25], ns,
        };
        s.restart();
        s
    }
    fn restart(&mut self) {
        (self.free, self.spare) = ([0; KINDS], [0; KINDS]);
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
        (self.m[c as usize], self.m[c as usize + 1]) = (255, 0);
        self.put16(c + 2, 257);
        self.put32(c + 4, self.found);
        self.put32(c + 8, 0);
        for i in 0..256 {
            self.set(self.found + i * 6, State { sym: i as u8, freq: 1, next: 0 });
        }
        let mut i = 0;
        for (m, b) in self.bins.iter_mut().enumerate() {
            while self.ns[i] as usize == m {
                i += 1;
            }
            for (k, v) in b.iter_mut().enumerate() {
                *v = (1 << 14) - START[k & 7] / (i as u16 + 1);
            }
        }
        let mut i = 0;
        for (m, s) in self.see.iter_mut().enumerate() {
            while self.ns[i + 3] as usize == m + 3 {
                i += 1;
            }
            s.fill(See { sum: (2 * i as u16 + 5) << (PERIOD - 4), shift: PERIOD as u8 - 4, count: 7 });
        }
    }

    /// Quantos símbolos há além do primeiro.
    fn many(&self, c: u32) -> u32 {
        self.m[c as usize] as u32
    }
    fn flags(&self, c: u32) -> u8 {
        self.m[c as usize + 1]
    }
    fn seek(&self, c: u32, y: u8) -> u32 {
        let mut s = self.stats(c);
        while self.sym(s) != y {
            s += 6;
        }
        s
    }
    fn lead(&mut self, s: u32, to: u32) {
        self.put32(s + 2, to);
    }
    fn more(&mut self, s: u32, n: u32) {
        self.m[s as usize + 1] += n as u8;
    }

    fn kind(&self, units: u32) -> usize {
        self.to_kind[units as usize - 1] as usize
    }
    fn span(&self, kind: usize) -> u32 {
        self.to_units[kind] as u32
    }
    /// Um pedaço livre tem: a marca, o próximo e o tamanho.
    fn give(&mut self, p: u32, kind: usize) {
        self.put32(p, FREE);
        self.put32(p + 4, self.free[kind]);
        self.put32(p + 8, self.span(kind));
        self.free[kind] = p;
        self.spare[kind] = self.spare[kind].wrapping_add(1);
    }
    fn pick(&mut self, kind: usize) -> u32 {
        let p = self.free[kind];
        self.free[kind] = self.get32(p + 4);
        self.spare[kind] = self.spare[kind].wrapping_sub(1);
        p
    }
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
    fn join(&mut self) {
        self.glue = 1 << 13;
        self.spare = [0; KINDS];
        if self.lo != self.hi {
            self.put32(self.lo, 0);
        }
        let mut all = vec![];
        for i in 0..KINDS {
            let mut p = std::mem::take(&mut self.free[i]);
            while p != 0 {
                let mut n = self.get32(p + 8);
                if n != 0 {
                    all.push(p);
                    loop {
                        let b = p + n * UNIT;
                        if self.get32(b) != FREE {
                            break;
                        }
                        n += self.get32(b + 8);
                        self.put32(b + 8, 0);
                    }
                    self.put32(p + 8, n);
                }
                p = self.get32(p + 4);
            }
        }
        for mut p in all {
            // Pode ter sido engolido por outro depois.
            let mut n = self.get32(p + 8);
            if n == 0 {
                continue;
            }
            while n > 128 {
                self.give(p, KINDS - 1);
                (p, n) = (p + 128 * UNIT, n - 128);
            }
            self.scatter(p, n);
        }
    }
    fn rare(&mut self, kind: usize) -> May<u32> {
        if self.glue == 0 {
            self.join();
            if self.free[kind] != 0 {
                return Ok(self.pick(kind));
            }
        }
        for i in kind + 1..KINDS {
            if self.free[i] != 0 {
                let p = self.pick(i);
                self.split(p, i, kind);
                return Ok(p);
            }
        }
        let n = self.span(kind) * UNIT;
        self.glue = self.glue.wrapping_sub(1);
        if self.units - self.text > n {
            self.units -= n;
            return Ok(self.units);
        }
        Err(Full)
    }
    fn alloc(&mut self, kind: usize) -> May<u32> {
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
    fn context(&mut self) -> May<u32> {
        if self.hi != self.lo {
            self.hi -= UNIT;
            Ok(self.hi)
        } else if self.free[0] != 0 {
            Ok(self.pick(0))
        } else {
            self.rare(0)
        }
    }
    fn copy(&mut self, from: u32, to: u32, units: u32) {
        self.m.copy_within(from as usize..(from + units * UNIT) as usize, to as usize);
    }
    fn shrink(&mut self, old: u32, from: u32, to: u32) -> u32 {
        let (a, b) = (self.kind(from), self.kind(to));
        if a == b {
            return old;
        }
        if self.free[b] != 0 {
            let p = self.pick(b);
            self.copy(old, p, to);
            self.give(old, a);
            return p;
        }
        self.split(old, a, b);
        old
    }
    fn drop_one(&mut self, p: u32) {
        if p == self.units {
            self.units += UNIT;
        } else {
            self.give(p, 0);
        }
    }
    /// Tira um pedaço de perto do texto, se houver lugar mais longe.
    fn lift(&mut self, old: u32, units: u32) -> u32 {
        let k = self.kind(units);
        if old > self.units + 16 * 1024 || old > self.free[k] {
            return old;
        }
        let p = self.pick(k);
        self.copy(old, p, units);
        if old == self.units {
            self.units += self.span(k) * UNIT;
        } else {
            self.give(old, k);
        }
        p
    }
    /// Dá ao texto os pedaços livres que estão logo depois dele.
    fn widen(&mut self) {
        let mut count = [0u32; KINDS];
        if self.lo != self.hi {
            self.put32(self.lo, 0);
        }
        let mut p = self.units;
        while self.get32(p) == FREE {
            self.put32(p, 0);
            let n = self.get32(p + 8);
            count[self.kind(n)] += 1;
            p += n * UNIT;
        }
        self.units = p;
        for (i, left) in count.iter_mut().enumerate() {
            // Refaz a lista sem eles.
            let (mut p, mut prev) = (self.free[i], 0);
            while *left > 0 && p != 0 {
                let next = self.get32(p + 4);
                if self.get32(p) == 0 {
                    if prev == 0 { self.free[i] = next } else { self.put32(prev + 4, next) }
                    self.spare[i] = self.spare[i].wrapping_sub(1);
                    *left -= 1;
                } else {
                    prev = p;
                }
                p = next;
            }
        }
    }
    fn used(&self) -> u32 {
        let v: u32 = (0..KINDS).map(|i| self.spare[i] * self.span(i)).sum();
        self.size - (self.hi - self.lo) - (self.units - self.text) - v * UNIT
    }

    /// Um contexto que perdeu símbolos: ajusta o lugar deles e as somas.
    fn refresh(&mut self, c: u32, old: u32, scale: u32) {
        let many = self.many(c);
        let mut s = self.shrink(self.stats(c), old, (many + 2) >> 1);
        self.put32(c + 4, s);
        let mut flags = self.flags(c) & (0x10 + 4 * scale as u8);
        let (mut esc, mut sum) = (self.sum(c), 0);
        for _ in 0..=many {
            let f = self.freq(s);
            esc = esc.wrapping_sub(f);
            let f = (f + scale) >> scale;
            self.m[s as usize + 1] = f as u8;
            sum += f;
            flags |= high_bit(self.sym(s));
            s += 6;
        }
        self.put16(c + 2, sum.wrapping_add(esc.wrapping_add(scale) >> scale));
        self.m[c as usize + 1] = flags;
    }
    /// Sobrou um símbolo só: ele passa a morar no próprio contexto.
    fn alone(&mut self, c: u32) -> u32 {
        let s = self.stats(c);
        let mut one = self.state(s);
        self.m[c as usize + 1] = self.flags(c) & 0x10 | high_bit(one.sym);
        one.freq = ((one.freq as u32 + 11) >> 3) as u8;
        self.set(c + 2, one);
        s
    }
    /// Poda os galhos que ainda não viraram contexto. Devolve o contexto, ou zero se ele sumiu.
    fn cut(&mut self, c: u32, order: u32) -> u32 {
        let many = self.many(c);
        if many == 0 {
            let s = c + 2;
            let next = self.next(s);
            if next >= self.units {
                let to = if order < self.order { self.cut(next, order + 1) } else { 0 };
                self.lead(s, to);
                if to != 0 || order <= 9 {
                    return c;
                }
            }
            self.drop_one(c);
            return 0;
        }
        let units = (many + 2) >> 1;
        let stats = self.lift(self.stats(c), units);
        self.put32(c + 4, stats);
        let mut left = many as i32;
        for i in (0..=many).rev() {
            let s = stats + i * 6;
            let next = self.next(s);
            if next < self.units {
                self.lead(s, 0);
                self.swap(s, stats + left as u32 * 6);
                left -= 1;
            } else {
                let to = if order < self.order { self.cut(next, order + 1) } else { 0 };
                self.lead(s, to);
            }
        }
        if left != many as i32 && order != 0 {
            self.m[c as usize] = left as u8;
            if left < 0 {
                self.give(stats, self.kind(units));
                self.drop_one(c);
                return 0;
            }
            if left == 0 {
                self.alone(c);
                self.give(stats, self.kind(units));
            } else {
                self.refresh(c, units, (self.sum(c) > 16 * left as u32) as u32);
            }
        }
        c
    }
    /// A memória acabou no meio de uma volta: desfaz o que foi feito até `upto`, e abre espaço.
    fn restore(&mut self, upto: u32) {
        self.text = self.base;
        let mut c = self.max;
        while c != upto {
            self.m[c as usize] -= 1;
            let many = self.many(c);
            if many == 0 {
                let s = self.alone(c);
                self.drop_one(s);
            } else {
                self.refresh(c, (many + 3) >> 1, 0);
            }
            c = self.suffix(c);
        }
        while c != self.min {
            let many = self.many(c);
            if many == 0 {
                let f = self.freq(c + 2);
                self.m[c as usize + 3] = (f - (f >> 1)) as u8;
            } else {
                self.put16(c + 2, self.sum(c) + 4);
                if self.sum(c) > 128 + 4 * many {
                    self.refresh(c, (many + 2) >> 1, 1);
                }
            }
            c = self.suffix(c);
        }
        if !self.prune || self.used() < self.size >> 1 {
            return self.restart();
        }
        while self.suffix(self.max) != 0 {
            self.max = self.suffix(self.max);
        }
        loop {
            self.cut(self.max, 0);
            self.widen();
            if self.used() <= 3 * (self.size >> 2) {
                break;
            }
        }
        (self.glue, self.fall) = (0, self.order);
    }

    /// Os contextos que faltavam depois do símbolo achado. `first` já é o dele no contexto menor.
    fn grow(&mut self, skip: bool, mut first: Option<u32>, mut c: u32) -> May<u32> {
        let (y, up) = (self.sym(self.found), self.next(self.found));
        let mut ps = vec![];
        if !skip {
            ps.push(self.found);
        }
        while self.suffix(c) != 0 {
            c = self.suffix(c);
            let s = if let Some(s) = first.take() {
                s
            } else if self.many(c) != 0 {
                let s = self.seek(c, y);
                if self.freq(s) < MOST - 9 {
                    self.more(s, 1);
                    self.put16(c + 2, self.sum(c) + 1);
                }
                s
            } else {
                let s = c + 2;
                if self.many(self.suffix(c)) == 0 && self.freq(s) < 24 {
                    self.more(s, 1);
                }
                s
            };
            let next = self.next(s);
            if next != up {
                c = next;
                if ps.is_empty() {
                    return Ok(c);
                }
                break;
            }
            ps.push(s);
        }
        let new = self.m[up as usize];
        let flags = 2 * high_bit(y) | high_bit(new);
        let freq = if self.many(c) == 0 {
            self.m[c as usize + 3]
        } else {
            let cf = self.freq(self.seek(c, new)) - 1;
            let s0 = self.sum(c) - self.many(c) - cf;
            1 + if 2 * cf <= s0 { (5 * cf > s0) as u32 } else { (cf + 2 * s0 - 3) / s0 } as u8
        };
        for s in ps.into_iter().rev() {
            let n = self.context()?;
            (self.m[n as usize], self.m[n as usize + 1]) = (0, flags);
            self.set(n + 2, State { sym: new, freq, next: up + 1 });
            self.put32(n + 8, c);
            self.lead(s, n);
            c = n;
        }
        Ok(c)
    }
    /// O símbolo ainda não levava a lugar nenhum: desce até um contexto em que leve.
    fn reduce(&mut self, mut first: Option<u32>, mut c: u32) -> May<u32> {
        let (top, up, y) = (c, self.text, self.sym(self.found));
        self.lead(self.found, up);
        self.fall += 1;
        let s = loop {
            if self.suffix(c) == 0 {
                return Ok(c);
            }
            c = self.suffix(c);
            let s = if let Some(s) = first.take() {
                s
            } else if self.many(c) != 0 {
                let s = self.seek(c, y);
                if self.freq(s) < MOST - 9 {
                    self.more(s, 2);
                    self.put16(c + 2, self.sum(c) + 2);
                }
                s
            } else {
                if self.freq(c + 2) < 32 {
                    self.more(c + 2, 1);
                }
                c + 2
            };
            if self.next(s) != 0 {
                break s;
            }
            self.lead(s, up);
            self.fall += 1;
        };
        if self.next(s) <= up {
            let old = std::mem::replace(&mut self.found, s);
            let new = self.grow(false, None, c);
            self.lead(s, new.unwrap_or(0));
            self.found = old;
        }
        if self.fall == 1 && top == self.max {
            self.lead(self.found, self.next(s));
            self.text -= 1;
        }
        match self.next(s) {
            0 => Err(Full),
            n => Ok(n),
        }
    }
    fn update(&mut self) {
        let mut at = self.max;
        if self.learn(&mut at).is_err() {
            self.restore(at);
        }
        self.min = self.max;
    }
    /// `at` é até que contexto já se chegou.
    fn learn(&mut self, at: &mut u32) -> May<()> {
        let State { sym, freq, mut next } = self.state(self.found);
        let freq = freq as u32;
        let mut below = None;
        if freq < MOST / 4 && self.suffix(self.min) != 0 {
            let c = self.suffix(self.min);
            let mut s = c + 2;
            if self.many(c) == 0 {
                if self.freq(s) < 32 {
                    self.more(s, 1);
                }
            } else {
                s = self.seek(c, sym);
                if s != self.stats(c) && self.freq(s) >= self.freq(s - 6) {
                    self.swap(s, s - 6);
                    s -= 6;
                }
                if self.freq(s) < MOST - 9 {
                    self.more(s, 2);
                    self.put16(c + 2, self.sum(c) + 2);
                }
            }
            below = Some(s);
        }
        if self.fall == 0 && next != 0 {
            match self.grow(true, below, self.min) {
                Ok(c) => {
                    self.lead(self.found, c);
                    self.max = c;
                }
                Err(e) => {
                    self.lead(self.found, 0);
                    return Err(e);
                }
            }
            return Ok(());
        }
        self.m[self.text as usize] = sym;
        self.text += 1;
        let mut to = self.text;
        if self.text >= self.units {
            return Err(Full);
        }
        if next == 0 {
            next = self.reduce(below, self.min)?;
        } else if next < self.units {
            next = self.grow(false, below, self.min)?;
        }
        self.fall -= 1;
        if self.fall == 0 {
            to = next;
            self.text -= (self.max != self.min) as u32;
        }
        let ns = self.many(self.min);
        // Num contexto de um símbolo só, a "soma" é o próprio símbolo: o original faz assim.
        let s0 = self.sum(self.min).wrapping_sub(ns).wrapping_sub(freq);
        while *at != self.min {
            let c = *at;
            let n = self.many(c);
            if n != 0 {
                if n & 1 == 1 {
                    let old = (n + 1) >> 1;
                    let i = self.kind(old);
                    if i != self.kind(old + 1) {
                        let new = self.alloc(i + 1)?;
                        let from = self.stats(c);
                        self.copy(from, new, old);
                        self.give(from, i);
                        self.put32(c + 4, new);
                    }
                }
                self.put16(c + 2, self.sum(c) + (3 * n + 1 < ns) as u32);
            } else {
                let s = self.alloc(0)?;
                let mut one = self.state(c + 2);
                one.freq = if (one.freq as u32) < MOST / 4 - 1 { one.freq * 2 } else { MOST as u8 - 4 };
                self.set(s, one);
                self.put32(c + 4, s);
                self.put16(c + 2, one.freq as u32 + self.esc + (ns > 2) as u32);
            }
            let sum = self.sum(c);
            let mut cf = 2 * freq * (sum + 6);
            let sf = s0.wrapping_add(sum);
            if cf < sf.wrapping_mul(6) {
                cf = 1 + (cf > sf) as u32 + (cf >= sf.wrapping_mul(4)) as u32;
                self.put16(c + 2, sum + 4);
            } else {
                cf = 4 + (cf > sf.wrapping_mul(9)) as u32 + (cf > sf.wrapping_mul(12)) as u32 + (cf > sf.wrapping_mul(15)) as u32;
                self.put16(c + 2, sum + cf);
            }
            self.set(self.stats(c) + (n + 1) * 6, State { sym, freq: cf as u8, next: to });
            self.m[c as usize + 1] |= high_bit(sym);
            self.m[c as usize] = n as u8 + 1;
            *at = self.suffix(c);
        }
        self.max = next;
        Ok(())
    }
    /// Os números ficaram grandes: divide todos por dois, em ordem.
    fn halve(&mut self) {
        let (c, first) = (self.min, self.stats(self.min));
        while self.found != first {
            self.swap(self.found, self.found - 6);
            self.found -= 6;
        }
        let more = (self.fall != 0) as u32;
        let mut esc = self.sum(c).wrapping_sub(self.freq(first));
        let mut total = (self.freq(first) + 4 + more) >> 1;
        self.m[first as usize + 1] = total as u8;
        let many = self.many(c);
        let mut s = first;
        for _ in 0..many {
            s += 6;
            esc = esc.wrapping_sub(self.freq(s));
            let f = (self.freq(s) + more) >> 1;
            self.m[s as usize + 1] = f as u8;
            total += f;
            let mut k = s;
            while k != first && f > self.freq(k - 6) {
                self.swap(k, k - 6);
                k -= 6;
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
            self.m[c as usize] = left as u8;
            let units = (many + 2) >> 1;
            if left == 0 {
                let mut one = self.state(first);
                one.freq = ((2 * one.freq as u32 + esc - 1) / esc).min(MOST / 3) as u8;
                self.give(first, self.kind(units));
                self.m[c as usize + 1] = self.flags(c) & 0x10 | high_bit(one.sym);
                self.found = c + 2;
                self.set(c + 2, one);
                return;
            }
            let fit = (left + 2) >> 1;
            if units != fit {
                let p = self.shrink(first, units, fit);
                self.put32(c + 4, p);
            }
            let p = self.stats(c);
            let high = (0..=left).fold(0, |f, i| f | high_bit(self.sym(p + i * 6)));
            self.m[c as usize + 1] = self.flags(c) & !8 | high;
        }
        self.put16(c + 2, total.wrapping_add(esc).wrapping_sub(esc >> 1));
        self.m[c as usize + 1] |= 4;
        self.found = self.stats(c);
    }
    fn follow(&mut self) {
        let next = self.next(self.found);
        if self.fall == 0 && next >= self.units {
            (self.min, self.max) = (next, next);
        } else {
            self.update();
        }
    }
    fn bump(&mut self) {
        self.put16(self.min + 2, self.sum(self.min) + 4);
        self.more(self.found, 4);
    }

    /// O próximo byte, ou nada se os dados não fazem sentido.
    fn read(&mut self, r: &mut Coder) -> Option<u8> {
        let mut seen = [false; 256];
        let c = self.min;
        let many = self.many(c);
        if many != 0 {
            let mut s = self.stats(c);
            let all = self.sum(c);
            let at = r.part(all)?;
            let mut high = self.freq(s);
            if at < high {
                r.keep(0, high);
                self.found = s;
                let y = self.sym(s);
                self.before = (2 * self.freq(s) >= all) as u32;
                self.run += self.before as i32;
                self.bump();
                if self.freq(s) > MOST {
                    self.halve();
                }
                self.follow();
                return Some(y);
            }
            self.before = 0;
            for _ in 0..many {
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
            r.keep(high, all - high);
            let first = self.stats(c);
            for i in 0..=many {
                seen[self.sym(first + i * 6) as usize] = true;
            }
        } else {
            let one = c + 2;
            let row = self.ns[self.freq(one) as usize - 1] as usize;
            let up = match self.many(self.suffix(c)) {
                0 => 0,
                1 => 2,
                2..=10 => 4,
                _ => 6,
            };
            let col = up + self.before as usize + self.flags(c) as usize + (self.run >> 26 & 0x20) as usize;
            let p = self.bins[row][col] as u32;
            let mean = (p + (1 << (PERIOD - 2))) >> PERIOD;
            if r.part(1 << 14)? < p {
                r.keep(0, p);
                self.bins[row][col] = (p + (1 << 7) - mean) as u16;
                self.found = one;
                let y = self.sym(one);
                if self.freq(one) < 196 {
                    self.more(one, 1);
                }
                self.before = 1;
                self.run += 1;
                self.follow();
                return Some(y);
            }
            r.keep(p, (1 << 14) - p);
            let p = p - mean;
            self.bins[row][col] = p as u16;
            self.esc = ESCAPES[p as usize >> 10] as u32;
            seen[self.sym(one) as usize] = true;
            self.before = 0;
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
            let new = (0..=many).map(|i| first + i * 6);
            let high: u32 = new.clone().filter(|s| !seen[self.sym(*s) as usize]).map(|s| self.freq(s)).sum();
            let mut slot = None;
            let mut esc = 1;
            if many != 255 {
                let row = self.ns[many as usize + 2] as usize - 3;
                let col = (self.sum(c) > 11 * (many + 1)) as usize + 2 * (2 * many < self.many(self.suffix(c)) + hidden) as usize + self.flags(c) as usize;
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
            for i in 0..=many {
                seen[self.sym(first + i * 6) as usize] = true;
            }
        }
    }
}

/// O leitor de números daqui também guarda o começo da faixa, e às vezes a encurta.
struct Coder {
    r: Range,
    low: u32,
}
impl Coder {
    fn part(&mut self, all: u32) -> Option<u32> {
        self.r.range /= all;
        (self.r.range > 0).then(|| self.r.code / self.r.range)
    }
    fn keep(&mut self, from: u32, size: u32) {
        let from = from.wrapping_mul(self.r.range);
        self.low = self.low.wrapping_add(from);
        self.r.code = self.r.code.wrapping_sub(from);
        self.r.range = self.r.range.wrapping_mul(size);
        loop {
            if self.low ^ self.low.wrapping_add(self.r.range) >= 1 << 24 {
                if self.r.range >= 1 << 15 {
                    return;
                }
                self.r.range = self.low.wrapping_neg() & ((1 << 15) - 1);
            }
            self.r.code = self.r.code << 8 | self.r.byte() as u32;
            self.r.range <<= 8;
            self.low <<= 8;
        }
    }
}
pub(crate) struct Ppmd8 {
    r: Coder,
    m: Model,
    left: u64,
}
impl Ppmd8 {
    pub fn new(mut src: Src, all: u64) -> Result<Ppmd8> {
        let mut h = [0; 2];
        src.read_exact(&mut h)?;
        // A ordem, os megabytes e o que fazer quando eles acabam.
        let h = u16::from_le_bytes(h) as u32;
        let (order, size, how) = ((h & 15) + 1, ((h >> 4 & 255) + 1) << 20, h >> 12);
        if order < 2 || how > 2 {
            return Err(bad("os dados estão estragados"));
        }
        if how == 2 {
            return Err(Error::new(ErrorKind::Unsupported, "usa uma compactação que este programa não conhece"));
        }
        let mut r = Range::new(Some(src));
        r.range = u32::MAX;
        for _ in 0..4 {
            r.code = r.code << 8 | r.byte() as u32;
        }
        Ok(Ppmd8 { r: Coder { r, low: 0 }, m: Model::new(order, size, how == 1), left: all })
    }
}
impl Read for Ppmd8 {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        let n = (b.len() as u64).min(self.left) as usize;
        for x in &mut b[..n] {
            let y = self.m.read(&mut self.r);
            if let Some(e) = self.r.r.oops.take() {
                return Err(e);
            }
            *x = y.filter(|_| !self.r.r.dry).ok_or_else(|| bad("os dados estão estragados"))?;
        }
        self.left -= n as u64;
        Ok(n)
    }
}
