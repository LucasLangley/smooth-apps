//! Zstandard (RFC 8878), só para ler. Dicionários à parte ficam de fora: num zip não há onde os pôr.
use crate::lzma::{fill, Src};
use crate::read::bad;
use std::io::{Error, ErrorKind, Read, Result};

fn broken() -> Error {
    bad("os dados estão estragados")
}
fn high(n: u32) -> u32 {
    31 - n.leading_zeros()
}
fn little(b: &[u8]) -> u64 {
    b.iter().rev().fold(0, |v, b| v << 8 | *b as u64)
}
/// Bits do fim para o começo. Antes do começo só há zeros, e `left` fica negativo.
struct Back<'a> {
    b: &'a [u8],
    left: i64,
}
impl<'a> Back<'a> {
    fn new(b: &'a [u8]) -> Result<Back<'a>> {
        // O bit mais alto do último byte só marca onde começa.
        let last = *b.last().filter(|b| **b != 0).ok_or_else(broken)?;
        Ok(Back { b, left: b.len() as i64 * 8 - 8 + high(last as u32) as i64 })
    }
    #[inline]
    fn peek(&self, n: u32) -> u32 {
        let at = self.left - n as i64;
        if at < 0 {
            return if self.left <= 0 { 0 } else { self.word(0) << -at & ((1u64 << n) - 1) } as u32;
        }
        (self.word(at as usize) & ((1u64 << n) - 1)) as u32
    }
    #[inline]
    fn word(&self, at: usize) -> u64 {
        let i = at / 8;
        let v = match self.b.get(i..i + 8) {
            Some(w) => u64::from_le_bytes(w.try_into().unwrap()),
            None => little(&self.b[i..]),
        };
        v >> (at % 8)
    }
    #[inline]
    fn take(&mut self, n: u32) -> u32 {
        let v = self.peek(n);
        self.left -= n as i64;
        v
    }
}

/// Uma tabela de estados: o símbolo, quantos bits ler e a partir de onde.
#[derive(Clone, Default)]
struct States {
    power: u32,
    t: Vec<(u8, u8, u16)>,
}
impl States {
    /// `odds`: quantas casas cada símbolo tem. -1 é menos de uma.
    fn new(power: u32, odds: &[i16]) -> States {
        let size = 1usize << power;
        let mut t = vec![(0, 0, 0); size];
        let mut next: Vec<u32> = odds.iter().map(|n| n.unsigned_abs() as u32).collect();
        let mut top = size;
        for (s, _) in odds.iter().enumerate().filter(|x| *x.1 == -1) {
            top -= 1;
            t[top].0 = s as u8;
        }
        let mut at = 0;
        for (s, n) in odds.iter().enumerate() {
            for _ in 0..(*n).max(0) {
                t[at].0 = s as u8;
                loop {
                    at = (at + (size >> 1) + (size >> 3) + 3) & (size - 1);
                    if at < top {
                        break;
                    }
                }
            }
        }
        for x in &mut t {
            let n = &mut next[x.0 as usize];
            let bits = power - high(*n);
            (x.1, x.2) = (bits as u8, ((*n << bits) - size as u32) as u16);
            *n += 1;
        }
        States { power, t }
    }
    fn one(s: u8) -> States {
        States { power: 0, t: vec![(s, 0, 0)] }
    }
    /// Lê a tabela do começo de `b`, e devolve quantos bytes ela tomou.
    fn read(b: &[u8], most: u32, kinds: usize) -> Result<(States, usize)> {
        let mut at = 0usize;
        let peek = |at: usize, n: u32| (little(b.get(at / 8..).map_or(&[], |b| &b[..b.len().min(8)])) >> (at % 8)) as u32 & ((1 << n) - 1);
        let power = peek(0, 4) + 5;
        at += 4;
        if power > most {
            return Err(broken());
        }
        let (mut left, mut odds) = (1i32 << power, vec![]);
        while left > 0 {
            if odds.len() >= kinds || at > b.len() * 8 {
                return Err(broken());
            }
            // Os valores baixos gastam um bit a menos.
            let bits = high(left as u32 + 1) + 1;
            let (v, half) = (peek(at, bits), (1u32 << (bits - 1)) - 1);
            let short = (1u32 << bits) - 2 - left as u32;
            let v = if v & half < short {
                at += bits as usize - 1;
                v & half
            } else {
                at += bits as usize;
                if v > half { v - short } else { v }
            };
            let n = v as i32 - 1;
            left -= n.abs();
            odds.push(n as i16);
            while n == 0 {
                let more = peek(at, 2);
                at += 2;
                odds.resize(odds.len() + more as usize, 0);
                if more < 3 || odds.len() > kinds {
                    break;
                }
            }
        }
        let used = at.div_ceil(8);
        if left < 0 || odds.len() > kinds || used > b.len() {
            return Err(broken());
        }
        Ok((States::new(power, &odds), used))
    }
    #[inline]
    fn step(&self, s: &mut usize, b: &mut Back) {
        let (_, bits, base) = self.t[*s];
        *s = base as usize + b.take(bits as u32) as usize;
    }
}

/// Os códigos dos literais: o símbolo e quantos bits ele gasta.
#[derive(Default)]
struct Codes {
    power: u32,
    t: Vec<(u8, u8)>,
}
impl Codes {
    fn read(b: &[u8]) -> Result<(Codes, usize)> {
        let head = *b.first().ok_or_else(broken)? as usize;
        let mut w: Vec<u8> = vec![];
        let used = if head >= 128 {
            let n = head - 127;
            let b = b.get(1..1 + n.div_ceil(2)).ok_or_else(broken)?;
            w.extend(b.iter().flat_map(|b| [b >> 4, b & 15]).take(n));
            1 + b.len()
        } else {
            let b = b.get(1..1 + head).ok_or_else(broken)?;
            let (t, n) = States::read(b, 6, 13)?;
            let mut r = Back::new(&b[n..])?;
            // Dois estados se revezam, até os bits acabarem.
            let mut s = [r.take(t.power) as usize, r.take(t.power) as usize];
            let mut k = 0;
            loop {
                w.push(t.t[s[k]].0);
                t.step(&mut s[k], &mut r);
                k ^= 1;
                if r.left < 0 {
                    w.push(t.t[s[k]].0);
                    break;
                }
                if w.len() > 255 {
                    return Err(broken());
                }
            }
            1 + head
        };
        // O peso do último é o que falta para fechar a conta.
        let sum: u32 = w.iter().map(|w| 1u32 << w >> 1).sum();
        if sum == 0 || w.len() > 255 {
            return Err(broken());
        }
        let power = high(sum) + 1;
        let rest = (1u32 << power) - sum;
        if power > 11 || !rest.is_power_of_two() {
            return Err(broken());
        }
        w.push(high(rest) as u8 + 1);
        let mut t = vec![];
        for k in 1..=power as u8 {
            for (s, _) in w.iter().enumerate().filter(|x| *x.1 == k) {
                t.resize(t.len() + (1 << (k - 1)), (s as u8, power as u8 + 1 - k));
            }
        }
        if t.len() != 1 << power {
            return Err(broken());
        }
        Ok((Codes { power, t }, used))
    }
    fn undo(&self, b: &[u8], n: usize, out: &mut Vec<u8>) -> Result<()> {
        let mut r = Back::new(b)?;
        for _ in 0..n {
            let (s, bits) = self.t[r.peek(self.power) as usize];
            r.left -= bits as i64;
            out.push(s);
        }
        if r.left == 0 { Ok(()) } else { Err(broken()) }
    }
}

/// De onde parte cada código de comprimento, e quantos bits a mais ele lê.
const LIT: [(u32, u8); 20] = [(16, 1), (18, 1), (20, 1), (22, 1), (24, 2), (28, 2), (32, 3), (40, 3), (48, 4), (64, 6), (128, 7), (256, 8), (512, 9), (1024, 10), (2048, 11), (4096, 12), (8192, 13), (16384, 14), (32768, 15), (65536, 16)];
const COPY: [(u32, u8); 21] = [(35, 1), (37, 1), (39, 1), (41, 1), (43, 2), (47, 2), (51, 3), (59, 3), (67, 4), (83, 4), (99, 5), (131, 7), (259, 8), (515, 9), (1027, 10), (2051, 11), (4099, 12), (8195, 13), (16387, 14), (32771, 15), (65539, 16)];
/// As tabelas de quando o bloco não traz a sua: literais, distância e cópia.
const USUAL: [(u32, &[i16]); 3] = [
    (6, &[4, 3, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 2, 1, 1, 1, 1, 1, -1, -1, -1, -1]),
    (5, &[1, 1, 1, 1, 1, 1, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1]),
    (6, &[1, 4, 3, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1, -1, -1]),
];
/// Quanto as tabelas de um bloco podem ter: a potência e os símbolos.
const LIMITS: [(u32, usize); 3] = [(9, 36), (8, 32), (9, 53)];
const BLOCK: usize = 128 << 10;

pub(crate) struct Zstd {
    src: Src,
    /// O que já saiu e ainda pode ser copiado, e o que ainda não foi entregue.
    out: Vec<u8>,
    at: usize,
    window: usize,
    /// Onde este quadro começa em `out`: não se copia de antes dele.
    start: usize,
    inside: bool,
    sum: bool,
    past: [usize; 3],
    codes: Codes,
    tables: [States; 3],
    lit: Vec<u8>,
}
impl Zstd {
    pub fn new(src: Src) -> Zstd {
        Zstd { src, out: vec![], at: 0, window: 0, start: 0, inside: false, sum: false, past: [1, 4, 8], codes: Codes::default(), tables: Default::default(), lit: vec![] }
    }
    fn take(&mut self, n: usize) -> Result<Vec<u8>> {
        let mut b = vec![0; n];
        if fill(&mut self.src, &mut b)? < n { Err(broken()) } else { Ok(b) }
    }
    /// O cabeçalho de um quadro. Falso se não há mais nenhum.
    fn frame(&mut self) -> Result<bool> {
        let mut magic = [0; 4];
        loop {
            match fill(&mut self.src, &mut magic)? {
                0 => return Ok(false),
                4 => {}
                _ => return Err(broken()),
            }
            let m = u32::from_le_bytes(magic);
            if m == 0xfd2f_b528 {
                break;
            }
            // Um quadro para ser pulado.
            if m & !15 != 0x184d_2a50 {
                return Err(broken());
            }
            let n = little(&self.take(4)?);
            if std::io::copy(&mut (&mut self.src).take(n), &mut std::io::sink())? < n {
                return Err(broken());
            }
        }
        let how = self.take(1)?[0];
        let single = how & 0x20 != 0;
        if how & 8 != 0 {
            return Err(broken());
        }
        let mut window = 0;
        if !single {
            let w = self.take(1)?[0] as u64;
            window = (8 + (w & 7)) << (w >> 3) << 7;
        }
        if little(&self.take([0, 1, 2, 4][how as usize & 3])?) != 0 {
            return Err(Error::new(ErrorKind::Unsupported, "precisa de um dicionário que não veio junto"));
        }
        let size = little(&self.take([single as usize, 2, 4, 8][how as usize >> 6])?);
        if single {
            window = size + if how >> 6 == 1 { 256 } else { 0 };
        }
        if window > 1 << 31 {
            return Err(Error::new(ErrorKind::Unsupported, "pede memória demais"));
        }
        self.window = window as usize;
        (self.inside, self.sum) = (true, how & 4 != 0);
        (self.start, self.past) = (self.out.len(), [1, 4, 8]);
        (self.codes, self.tables) = Default::default();
        Ok(true)
    }
    fn block(&mut self) -> Result<()> {
        // Só o que a janela alcança continua guardado.
        let keep = self.window.max(BLOCK);
        if self.out.len() > 2 * keep {
            let cut = self.out.len() - keep;
            self.out.drain(..cut);
            (self.at, self.start) = (self.at - cut, self.start.saturating_sub(cut));
        }
        let h = little(&self.take(3)?) as usize;
        let size = h >> 3;
        if size > BLOCK {
            return Err(broken());
        }
        match h >> 1 & 3 {
            0 => {
                let b = self.take(size)?;
                self.out.extend(b);
            }
            1 => {
                let b = self.take(1)?[0];
                self.out.resize(self.out.len() + size, b);
            }
            2 => {
                let b = self.take(size)?;
                let n = self.literals(&b)?;
                self.sequences(&b[n..])?;
            }
            _ => return Err(broken()),
        }
        if h & 1 == 1 {
            self.inside = false;
            if self.sum {
                // A soma do quadro; quem chama já confere a do arquivo.
                self.take(4)?;
            }
        }
        Ok(())
    }
    fn literals(&mut self, b: &[u8]) -> Result<usize> {
        let head = little(&b[..b.len().min(5)]);
        let (kind, form) = (head & 3, head as usize >> 2 & 3);
        self.lit.clear();
        if kind < 2 {
            let (len, size) = match form {
                1 => (2, head >> 4 & 0xfff),
                3 => (3, head >> 4 & 0xf_ffff),
                _ => (1, head >> 3 & 31),
            };
            let size = size as usize;
            if size > BLOCK {
                return Err(broken());
            }
            if kind == 1 {
                self.lit.resize(size, *b.get(len).ok_or_else(broken)?);
                return Ok(len + 1);
            }
            self.lit.extend(b.get(len..len + size).ok_or_else(broken)?);
            return Ok(len + size);
        }
        let (len, bits) = [(3, 10), (3, 10), (4, 14), (5, 18)][form];
        let mask = (1u64 << bits) - 1;
        let (size, packed) = ((head >> 4 & mask) as usize, (head >> (4 + bits) & mask) as usize);
        let mut d = b.get(len..len + packed).ok_or_else(broken)?;
        if size > BLOCK {
            return Err(broken());
        }
        if kind == 2 {
            let (c, n) = Codes::read(d)?;
            self.codes = c;
            d = &d[n..];
        } else if self.codes.t.is_empty() {
            return Err(broken());
        }
        if form == 0 {
            self.codes.undo(d, size, &mut self.lit)?;
        } else {
            // Quatro fluxos; o tamanho do último é o que sobra.
            let jumps = d.get(..6).ok_or_else(broken)?;
            let each = size.div_ceil(4);
            let mut d = &d[6..];
            for i in 0..4 {
                let n = if i < 3 { little(&jumps[2 * i..2 * i + 2]) as usize } else { d.len() };
                let want = if i < 3 { each } else { size.checked_sub(3 * each).ok_or_else(broken)? };
                self.codes.undo(d.get(..n).ok_or_else(broken)?, want, &mut self.lit)?;
                d = &d[n..];
            }
        }
        Ok(len + packed)
    }
    fn sequences(&mut self, b: &[u8]) -> Result<()> {
        let at = |i: usize| b.get(i).map(|b| *b as usize).ok_or_else(broken);
        let (n, mut p) = match at(0)? {
            0 => (0, 1),
            x if x < 128 => (x, 1),
            255 => (at(1)? + (at(2)? << 8) + 0x7f00, 3),
            x => ((x - 128 << 8) + at(1)?, 2),
        };
        if n == 0 {
            if p != b.len() {
                return Err(broken());
            }
            self.out.extend(&self.lit);
            return Ok(());
        }
        let modes = at(p)?;
        p += 1;
        for (i, t) in self.tables.iter_mut().enumerate() {
            let (most, kinds) = LIMITS[i];
            match modes >> (6 - 2 * i) & 3 {
                0 => *t = States::new(USUAL[i].0, USUAL[i].1),
                1 => {
                    let s = at(p)?;
                    if s >= kinds {
                        return Err(broken());
                    }
                    *t = States::one(s as u8);
                    p += 1;
                }
                2 => {
                    let (new, used) = States::read(b.get(p..).ok_or_else(broken)?, most, kinds)?;
                    *t = new;
                    p += used;
                }
                _ if t.t.is_empty() => return Err(broken()),
                _ => {}
            }
        }
        let mut r = Back::new(b.get(p..).ok_or_else(broken)?)?;
        let [ll, of, ml] = &self.tables;
        let mut s = [ll, of, ml].map(|t| r.take(t.power) as usize);
        let (mut lit, before) = (&self.lit[..], self.out.len());
        for i in 0..n {
            let (l, o, m) = (ll.t[s[0]].0 as usize, of.t[s[1]].0 as u32, ml.t[s[2]].0 as usize);
            let far = (1usize << o) + r.take(o) as usize;
            let mut more = |x: (u32, u8)| x.0 as usize + r.take(x.1 as u32) as usize;
            let copy = if m < 32 { m + 3 } else { more(COPY[m - 32]) };
            let fresh = if l < 16 { l } else { more(LIT[l - 16]) };
            if i + 1 < n {
                ll.step(&mut s[0], &mut r);
                ml.step(&mut s[2], &mut r);
                of.step(&mut s[1], &mut r);
            }
            // Uma das três últimas distâncias, ou uma nova.
            let far = if far > 3 {
                self.past = [far - 3, self.past[0], self.past[1]];
                far - 3
            } else {
                let k = far - 1 + (fresh == 0) as usize;
                let v = if k == 3 { self.past[0] - 1 } else { self.past[k] };
                self.past[..=k.min(2)].rotate_right(1);
                self.past[0] = v;
                v
            };
            if fresh > lit.len() || r.left < 0 {
                return Err(broken());
            }
            self.out.extend(&lit[..fresh]);
            lit = &lit[fresh..];
            let end = self.out.len();
            if far == 0 || far > end - self.start || end + copy - before > BLOCK {
                return Err(broken());
            }
            let from = end - far;
            if far >= copy {
                self.out.extend_from_within(from..from + copy);
            } else {
                for i in from..from + copy {
                    self.out.push(self.out[i]);
                }
            }
        }
        if r.left != 0 || self.out.len() + lit.len() - before > BLOCK {
            return Err(broken());
        }
        self.out.extend(lit);
        Ok(())
    }
}
impl Read for Zstd {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        while self.at == self.out.len() {
            if self.inside {
                self.block()?;
            } else if !self.frame()? {
                return Ok(0);
            }
        }
        let n = b.len().min(self.out.len() - self.at);
        b[..n].copy_from_slice(&self.out[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::Zstd;
    use std::io::Read;
    use std::process::Command;
    const TAR: &str = "C:\\Windows\\System32\\tar.exe";

    fn undo(b: Vec<u8>) -> std::io::Result<Vec<u8>> {
        let mut o = vec![];
        Zstd::new(Box::new(std::io::Cursor::new(b))).read_to_end(&mut o)?;
        Ok(o)
    }
    /// O tar do Windows compacta com a biblioteca de quem inventou o formato.
    #[test]
    fn abre_os_do_tar() {
        let d = std::env::temp_dir().join(format!("smooth-zstd-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Coisas")).unwrap();
        let mut text = vec![];
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
            text.extend(std::fs::read(f.unwrap().path()).unwrap());
        }
        text.extend(text.clone());
        let noise: Vec<u8> = (0..300_001u32).map(|i| (i.wrapping_mul(i).wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        let prog = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        std::fs::write(d.join("Coisas/texto.txt"), &text).unwrap();
        std::fs::write(d.join("Coisas/sorte.bin"), noise).unwrap();
        std::fs::write(d.join("Coisas/igual.bin"), vec![9; 500_000]).unwrap();
        std::fs::write(d.join("Coisas/pouco.txt"), "oi").unwrap();
        std::fs::write(d.join("Coisas/prog.exe"), &prog[..prog.len().min(3_000_000)]).unwrap();
        let tar = |a: &[&str]| assert!(Command::new(TAR).current_dir(&d).args(a).arg("Coisas").status().unwrap().success(), "{a:?}");
        tar(&["-cf", "a.tar"]);
        let whole = std::fs::read(d.join("a.tar")).unwrap();
        for level in ["1", "3", "7", "12", "19", "22"] {
            tar(&["--zstd", "--options", &format!("zstd:compression-level={level}"), "-cf", "a.zst"]);
            let b = std::fs::read(d.join("a.zst")).unwrap();
            assert!(undo(b.clone()).unwrap() == whole, "{level}");
            // Cortado, ou com lixo no meio, dá erro ou outra coisa, mas não derruba.
            assert!(undo(b[..b.len() / 2].to_vec()).is_err());
            for i in 0..40 {
                let mut b = b[..b.len().min(200_000)].to_vec();
                let at = (i * 7919 + 13) % b.len();
                b[at] ^= 1 << (i % 8);
                let _ = undo(b);
            }
        }
        // Dentro de um zip, com a soma conferida.
        tar(&["--format=zip", "--options", "zip:compression=zstd", "-cf", "a.zip"]);
        let a = crate::Archive::open(&d.join("a.zip")).unwrap();
        assert!(a.items.iter().any(|i| i.method == 93));
        for i in a.items.iter().filter(|i| !i.dir) {
            let mut b = vec![];
            a.read(i, &mut b, &mut |_| true).unwrap();
            assert!(b == std::fs::read(d.join(&i.name)).unwrap(), "{}", i.name);
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
