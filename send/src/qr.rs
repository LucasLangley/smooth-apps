//! O código QR do endereço: letras comuns, correção média, até 106 bytes.

/// Dados por bloco, blocos e correção por bloco, das versões 1 a 6.
const SIZES: [(usize, usize, usize); 6] = [(16, 1, 10), (28, 1, 16), (44, 1, 26), (32, 2, 18), (43, 2, 24), (27, 4, 16)];

pub struct Code {
    pub side: usize,
    dark: Vec<bool>,
    fixed: Vec<bool>,
}
fn times(a: u8, b: u8) -> u8 {
    let (mut a, mut b, mut r) = (a, b, 0);
    while b > 0 {
        if b & 1 == 1 {
            r ^= a;
        }
        a = (a << 1) ^ if a & 128 > 0 { 0x1d } else { 0 };
        b >>= 1;
    }
    r
}
/// Os bytes de correção de um bloco.
fn fix(data: &[u8], n: usize) -> Vec<u8> {
    let mut gen = vec![0u8; n];
    gen[n - 1] = 1;
    let mut root = 1;
    for _ in 0..n {
        for j in 0..n {
            gen[j] = times(gen[j], root) ^ if j + 1 < n { gen[j + 1] } else { 0 };
        }
        root = times(root, 2);
    }
    let mut r = vec![0u8; n];
    for b in data {
        let f = b ^ r.remove(0);
        r.push(0);
        r.iter_mut().zip(&gen).for_each(|(r, g)| *r ^= times(*g, f));
    }
    r
}
impl Code {
    pub fn new(s: &str) -> Option<Code> {
        let v = SIZES.iter().position(|z| z.0 * z.1 >= s.len() + 2)?;
        let (each, blocks, n) = SIZES[v];
        // 4 bits de tipo, 8 de tamanho, os bytes e o enchimento.
        let mut bits: Vec<bool> = vec![];
        let mut put = |v: usize, n: usize| (0..n).rev().for_each(|i| bits.push(v >> i & 1 == 1));
        put(4, 4);
        put(s.len(), 8);
        s.bytes().for_each(|b| put(b as usize, 8));
        put(0, 4);
        let mut data: Vec<u8> = bits.chunks(8).map(|c| c.iter().fold(0, |v, b| v << 1 | *b as u8)).collect();
        for p in [0xec, 0x11].into_iter().cycle().take(each * blocks - data.len()) {
            data.push(p);
        }
        // Os blocos vão intercalados.
        let parts: Vec<&[u8]> = data.chunks(each).collect();
        let ends: Vec<Vec<u8>> = parts.iter().map(|p| fix(p, n)).collect();
        let mut all: Vec<u8> = (0..each).flat_map(|i| parts.iter().map(move |p| p[i])).collect();
        all.extend((0..n).flat_map(|i| ends.iter().map(move |p| p[i])));

        let side = 21 + v * 4;
        let mut c = Code { side, dark: vec![false; side * side], fixed: vec![false; side * side] };
        for i in 0..side {
            c.set(6, i, i % 2 == 0);
            c.set(i, 6, i % 2 == 0);
        }
        for (x, y) in [(3, 3), (side - 4, 3), (3, side - 4)] {
            for dy in -4i32..=4 {
                for dx in -4i32..=4 {
                    let (a, b) = (x as i32 + dx, y as i32 + dy);
                    if (0..side as i32).contains(&a) && (0..side as i32).contains(&b) {
                        let d = dx.abs().max(dy.abs());
                        c.set(a as usize, b as usize, d != 2 && d != 4);
                    }
                }
            }
        }
        if v > 0 {
            let m = side - 7;
            for dy in 0..5usize {
                for dx in 0..5usize {
                    c.set(m + dx - 2, m + dy - 2, dx.abs_diff(2).max(dy.abs_diff(2)) != 1);
                }
            }
        }
        c.format(0);
        let mut i = 0;
        let mut right = side as i32 - 1;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            for up in 0..side {
                for j in 0..2 {
                    let x = (right - j) as usize;
                    let y = if (right + 1) & 2 == 0 { side - 1 - up } else { up };
                    if !c.fixed[y * side + x] && i < all.len() * 8 {
                        c.dark[y * side + x] = all[i / 8] >> (7 - i % 8) & 1 == 1;
                        i += 1;
                    }
                }
            }
            right -= 2;
        }
        let best = (0..8).min_by_key(|m| {
            c.mask(*m);
            c.format(*m);
            let n = c.noise();
            c.mask(*m);
            n
        })?;
        c.mask(best);
        c.format(best);
        Some(c)
    }
    pub fn at(&self, x: usize, y: usize) -> bool {
        self.dark[y * self.side + x]
    }
    fn set(&mut self, x: usize, y: usize, on: bool) {
        self.dark[y * self.side + x] = on;
        self.fixed[y * self.side + x] = true;
    }
    fn format(&mut self, mask: usize) {
        let mut r = mask;
        for _ in 0..10 {
            r = r << 1 ^ (r >> 9) * 0x537;
        }
        let bits = (mask << 10 | r) ^ 0x5412;
        let on = |i: usize| bits >> i & 1 == 1;
        let s = self.side;
        (0..6).for_each(|i| self.set(8, i, on(i)));
        self.set(8, 7, on(6));
        self.set(8, 8, on(7));
        self.set(7, 8, on(8));
        (9..15).for_each(|i| self.set(14 - i, 8, on(i)));
        (0..8).for_each(|i| self.set(s - 1 - i, 8, on(i)));
        (8..15).for_each(|i| self.set(8, s + i - 15, on(i)));
        self.set(8, s - 8, true);
    }
    fn mask(&mut self, m: usize) {
        for y in 0..self.side {
            for x in 0..self.side {
                let on = match m {
                    0 => (x + y) % 2 == 0,
                    1 => y % 2 == 0,
                    2 => x % 3 == 0,
                    3 => (x + y) % 3 == 0,
                    4 => (x / 3 + y / 2) % 2 == 0,
                    5 => x * y % 2 + x * y % 3 == 0,
                    6 => (x * y % 2 + x * y % 3) % 2 == 0,
                    _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
                };
                let i = y * self.side + x;
                self.dark[i] ^= on && !self.fixed[i];
            }
        }
    }
    /// Quanto o desenho atrapalha a câmera: riscos compridos, blocos cheios e falsos cantos.
    fn noise(&self) -> usize {
        let s = self.side;
        let mut n = 0;
        for a in 0..s {
            for flip in [false, true] {
                let line: Vec<bool> = (0..s).map(|b| if flip { self.at(a, b) } else { self.at(b, a) }).collect();
                n += line.chunk_by(|a, b| a == b).filter(|r| r.len() >= 5).map(|r| r.len() - 2).sum::<usize>();
                let eye = [true, false, true, true, true, false, true, false, false, false, false];
                n += 40 * line.windows(11).filter(|w| w.iter().eq(&eye) || w.iter().rev().eq(&eye)).count();
            }
        }
        for y in 1..s {
            for x in 1..s {
                let c = self.at(x, y);
                if [self.at(x - 1, y), self.at(x, y - 1), self.at(x - 1, y - 1)].iter().all(|d| *d == c) {
                    n += 3;
                }
            }
        }
        let dark = self.dark.iter().filter(|d| **d).count();
        n + (dark * 20).abs_diff(s * s * 10) / (s * s) * 10
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corrige_como_a_norma() {
        // O exemplo conhecido de versão 1-M.
        let d = [32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17];
        assert_eq!(fix(&d, 10), [196, 35, 39, 119, 235, 215, 231, 226, 93, 23]);
        assert!(Code::new(&"a".repeat(106)).is_some_and(|c| c.side == 41));
        assert!(Code::new(&"a".repeat(107)).is_none());
    }
    /// Para conferir com outro leitor: escreve os desenhos onde `SMOOTH_QR` disser.
    #[test]
    #[ignore]
    fn escreve() {
        let dir = std::path::PathBuf::from(std::env::var("SMOOTH_QR").unwrap());
        for n in [1, 14, 15, 26, 27, 42, 43, 60, 62, 63, 84, 85, 106] {
            let s: String = "http://192.168.0.10:47810/".chars().chain("a1b2c3d4e5f6".chars().cycle()).take(n).collect();
            let c = Code::new(&s).unwrap();
            let mut o = format!("P1\n{0} {0}\n", c.side);
            (0..c.side).for_each(|y| (0..c.side).for_each(|x| o += if c.at(x, y) { "1 " } else { "0 " }));
            std::fs::write(dir.join(format!("{n}.pbm")), o).unwrap();
            std::fs::write(dir.join(format!("{n}.txt")), s).unwrap();
        }
    }
}
