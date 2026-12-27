//! BLAKE2sp, a soma que o WinRAR usa no lugar do CRC quando se pede: oito BLAKE2s lado a lado, que
//! recebem 64 bytes de cada vez, e mais uma em cima dos oito resultados.
const IV: [u32; 8] = [0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a, 0x510e_527f, 0x9b05_688c, 0x1f83_d9ab, 0x5be0_cd19];
const ORDER: [[u8; 16]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
];

struct One {
    h: [u32; 8],
    n: u64,
    /// O último bloco espera até se saber que é o último.
    buf: [u8; 64],
    full: usize,
    last: bool,
}
impl One {
    /// `at` é o lugar entre os oito, e `top` a que fica em cima deles.
    fn new(at: u32, top: bool) -> One {
        let mut h = IV;
        h[0] ^= 32 | 8 << 16 | 2 << 24;
        h[2] ^= at;
        h[3] ^= (top as u32) << 16 | 32 << 24;
        One { h, n: 0, buf: [0; 64], full: 0, last: top || at == 7 }
    }
    fn add(&mut self, mut b: &[u8]) {
        while !b.is_empty() {
            if self.full == 64 {
                self.n += 64;
                self.mix(false);
                self.full = 0;
            }
            let k = b.len().min(64 - self.full);
            self.buf[self.full..self.full + k].copy_from_slice(&b[..k]);
            (self.full, b) = (self.full + k, &b[k..]);
        }
    }
    fn end(mut self) -> [u8; 32] {
        self.n += self.full as u64;
        self.buf[self.full..].fill(0);
        self.mix(true);
        let mut o = [0; 32];
        o.chunks_exact_mut(4).zip(self.h).for_each(|(o, h)| o.copy_from_slice(&h.to_le_bytes()));
        o
    }
    fn mix(&mut self, end: bool) {
        let mut m = [0u32; 16];
        m.iter_mut().zip(self.buf.chunks_exact(4)).for_each(|(m, b)| *m = u32::from_le_bytes(b.try_into().unwrap()));
        let mut v = [0u32; 16];
        v[..8].copy_from_slice(&self.h);
        v[8..].copy_from_slice(&IV);
        v[12] ^= self.n as u32;
        v[13] ^= (self.n >> 32) as u32;
        if end {
            v[14] = !v[14];
            if self.last {
                v[15] = !v[15];
            }
        }
        for o in &ORDER {
            for (i, [a, b, c, d]) in [[0, 4, 8, 12], [1, 5, 9, 13], [2, 6, 10, 14], [3, 7, 11, 15], [0, 5, 10, 15], [1, 6, 11, 12], [2, 7, 8, 13], [3, 4, 9, 14]].into_iter().enumerate() {
                for (k, far, near) in [(0, 16, 12), (1, 8, 7)] {
                    v[a] = v[a].wrapping_add(v[b]).wrapping_add(m[o[2 * i + k] as usize]);
                    v[d] = (v[d] ^ v[a]).rotate_right(far);
                    v[c] = v[c].wrapping_add(v[d]);
                    v[b] = (v[b] ^ v[c]).rotate_right(near);
                }
            }
        }
        for i in 0..8 {
            self.h[i] ^= v[i] ^ v[i + 8];
        }
    }
}
pub(crate) struct Blake {
    eight: [One; 8],
    /// Quantos bytes já vieram, para saber de quem é a vez.
    n: usize,
}
impl Blake {
    pub fn new() -> Blake {
        Blake { eight: std::array::from_fn(|i| One::new(i as u32, false)), n: 0 }
    }
    pub fn add(&mut self, mut b: &[u8]) {
        while !b.is_empty() {
            let k = b.len().min(64 - self.n % 64);
            self.eight[self.n / 64].add(&b[..k]);
            (self.n, b) = ((self.n + k) % 512, &b[k..]);
        }
    }
    pub fn end(self) -> [u8; 32] {
        let mut top = One::new(0, true);
        for o in self.eight {
            top.add(&o.end());
        }
        top.end()
    }
}
