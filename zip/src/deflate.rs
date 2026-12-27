//! Compacta em "deflate" (RFC 1951). Cada pedaço sai sozinho, e por isso vários saem ao mesmo tempo.
use crate::inflate::{DIST, LEN, ORDER};

const BACK: usize = 32768;
const HASH: usize = 1 << 15;
/// Quantas repetições antigas experimentar, e a partir de que tamanho já está bom.
const TRIES: usize = 48;
const NICE: usize = 130;

struct Bits {
    out: Vec<u8>,
    hold: u64,
    n: u32,
}
impl Bits {
    #[inline]
    fn put(&mut self, v: u32, n: u32) {
        self.hold |= (v as u64) << self.n;
        self.n += n;
        while self.n >= 8 {
            self.out.push(self.hold as u8);
            self.hold >>= 8;
            self.n -= 8;
        }
    }
    fn align(&mut self) {
        if self.n > 0 {
            self.out.push(self.hold as u8);
            (self.hold, self.n) = (0, 0);
        }
    }
}

/// O comprimento do código de cada símbolo, sem passar de `most`.
fn lengths(freq: &[u32], most: usize) -> Vec<u8> {
    let mut v: Vec<(u32, usize)> = freq.iter().enumerate().filter(|f| *f.1 > 0).map(|(i, f)| (*f, i)).collect();
    let mut out = vec![0u8; freq.len()];
    if v.len() < 2 {
        // Um código só ainda precisa de um bit.
        if let Some(x) = v.first() {
            out[x.1] = 1;
        }
        return out;
    }
    v.sort();
    // Duas filas em ordem: as folhas e os nós já juntados.
    let n = v.len();
    let mut up = vec![0usize; 2 * n - 1];
    let mut sum: Vec<u64> = v.iter().map(|x| x.0 as u64).collect();
    let (mut leaf, mut node) = (0, n);
    while sum.len() < 2 * n - 1 {
        let mut pop = |sum: &[u64]| {
            if leaf < n && (node >= sum.len() || sum[leaf] <= sum[node]) {
                leaf += 1;
                leaf - 1
            } else {
                node += 1;
                node - 1
            }
        };
        let (a, b) = (pop(&sum), pop(&sum));
        let id = sum.len();
        (up[a], up[b]) = (id, id);
        sum.push(sum[a] + sum[b]);
    }
    let mut deep = vec![0usize; 2 * n - 1];
    let mut count = vec![0usize; 64.max(n + 1)];
    for i in (0..2 * n - 2).rev() {
        deep[i] = deep[up[i]] + 1;
        if i < n {
            count[deep[i]] += 1;
        }
    }
    // Os compridos demais encurtam, e outros cedem o lugar.
    let over: usize = count[most + 1..].iter().sum();
    count[most] += over;
    count.truncate(most + 1);
    let mut total: usize = (1..=most).map(|i| count[i] << (most - i)).sum();
    while total > 1 << most {
        count[most] -= 1;
        if let Some(i) = (1..most).rev().find(|i| count[*i] > 0) {
            count[i] -= 1;
            count[i + 1] += 2;
        }
        total -= 1;
    }
    let mut at = 0;
    for l in (1..=most).rev() {
        for _ in 0..count[l] {
            out[v[at].1] = l as u8;
            at += 1;
        }
    }
    out
}
fn codes(lens: &[u8]) -> Vec<u32> {
    let mut count = [0u32; 16];
    lens.iter().for_each(|l| count[*l as usize] += 1);
    count[0] = 0;
    let mut next = [0u32; 16];
    for i in 1..16 {
        next[i] = (next[i - 1] + count[i - 1]) << 1;
    }
    lens.iter()
        .map(|l| {
            if *l == 0 {
                return 0;
            }
            let c = next[*l as usize];
            next[*l as usize] += 1;
            c.reverse_bits() >> (32 - *l as u32)
        })
        .collect()
}
fn slot(table: &[(u16, u8)], v: usize) -> usize {
    table.partition_point(|x| x.0 as usize <= v) - 1
}

/// Uma letra, ou uma repetição: comprimento e distância.
#[derive(Clone, Copy)]
struct Token(u16, u16);

fn block(b: &mut Bits, v: &[Token], raw: &[u8], last: bool, len_slot: &[u8; 259], dist_slot: &[u8]) {
    let ds = |d: u16| dist_slot[d as usize] as usize;
    let (mut lf, mut df) = ([0u32; 286], [0u32; 30]);
    lf[256] = 1;
    for t in v {
        if t.1 == 0 {
            lf[t.0 as usize] += 1;
        } else {
            lf[257 + len_slot[t.0 as usize] as usize] += 1;
            df[ds(t.1)] += 1;
        }
    }
    let (ll, mut dl) = (lengths(&lf, 15), lengths(&df, 15));
    if dl.iter().all(|l| *l == 0) {
        dl[0] = 1;
    }
    let nl = ll.iter().rposition(|l| *l > 0).unwrap().max(256) + 1;
    let nd = dl.iter().rposition(|l| *l > 0).unwrap() + 1;
    // Os comprimentos também saem compactados: repetições viram um símbolo só.
    let all: Vec<u8> = ll[..nl].iter().chain(&dl[..nd]).copied().collect();
    let mut runs: Vec<(u8, u8, u8)> = vec![];
    let mut i = 0;
    while i < all.len() {
        let n = all[i..].iter().take_while(|x| **x == all[i]).count();
        let mut left = n;
        if all[i] == 0 {
            while left >= 3 {
                let k = left.min(138);
                runs.push(if k > 10 { (18, (k - 11) as u8, 7) } else { (17, (k - 3) as u8, 3) });
                left -= k;
            }
        } else {
            runs.push((all[i], 0, 0));
            left -= 1;
            while left >= 3 {
                let k = left.min(6);
                runs.push((16, (k - 3) as u8, 2));
                left -= k;
            }
        }
        runs.extend(std::iter::repeat_n((all[i], 0, 0), left));
        i += n;
    }
    let mut cf = [0u32; 19];
    runs.iter().for_each(|r| cf[r.0 as usize] += 1);
    let cl = lengths(&cf, 7);
    let nc = ORDER.iter().rposition(|i| cl[*i] > 0).unwrap().max(3) + 1;
    let cost: u64 = 17 + nc as u64 * 3
        + runs.iter().map(|r| cl[r.0 as usize] as u64 + r.2 as u64).sum::<u64>()
        + lf.iter().enumerate().map(|(i, f)| *f as u64 * (ll[i] as u64 + if i > 256 { LEN[i - 257].1 as u64 } else { 0 })).sum::<u64>()
        + df.iter().enumerate().map(|(i, f)| *f as u64 * (dl[i] as u64 + DIST[i].1 as u64)).sum::<u64>();
    if cost / 8 + 4 >= raw.len() as u64 + 5 * (raw.len() as u64 / 65535 + 1) {
        return stored(b, raw, last);
    }
    b.put(last as u32, 1);
    b.put(2, 2);
    b.put(nl as u32 - 257, 5);
    b.put(nd as u32 - 1, 5);
    b.put(nc as u32 - 4, 4);
    ORDER[..nc].iter().for_each(|i| b.put(cl[*i] as u32, 3));
    let cc = codes(&cl);
    for r in &runs {
        b.put(cc[r.0 as usize], cl[r.0 as usize] as u32);
        b.put(r.1 as u32, r.2 as u32);
    }
    let (lc, dc) = (codes(&ll), codes(&dl));
    for t in v {
        if t.1 == 0 {
            b.put(lc[t.0 as usize], ll[t.0 as usize] as u32);
            continue;
        }
        let s = len_slot[t.0 as usize] as usize;
        b.put(lc[257 + s], ll[257 + s] as u32);
        b.put((t.0 - LEN[s].0) as u32, LEN[s].1 as u32);
        let s = ds(t.1);
        b.put(dc[s], dl[s] as u32);
        b.put((t.1 - DIST[s].0) as u32, DIST[s].1 as u32);
    }
    b.put(lc[256], ll[256] as u32);
}
fn stored(b: &mut Bits, raw: &[u8], last: bool) {
    let mut parts = raw.chunks(65535).peekable();
    if raw.is_empty() {
        b.put(last as u32, 3);
        b.align();
        b.out.extend([0, 0, 255, 255]);
    }
    while let Some(p) = parts.next() {
        b.put((last && parts.peek().is_none()) as u32, 3);
        b.align();
        let n = p.len() as u16;
        b.out.extend(n.to_le_bytes());
        b.out.extend((!n).to_le_bytes());
        b.out.extend(p);
    }
}

/// Compacta `all[from..]`, podendo repetir o que está até 32 KB antes de `from`. Os pedaços
/// juntos, na ordem, formam um fluxo só; `last` fecha.
pub fn deflate(all: &[u8], from: usize, last: bool) -> Vec<u8> {
    let mut b = Bits { out: Vec::with_capacity((all.len() - from) / 2 + 64), hold: 0, n: 0 };
    let mut len_slot = [0u8; 259];
    for (i, s) in len_slot.iter_mut().enumerate().skip(3) {
        *s = slot(&LEN, i) as u8;
    }
    let dist_slot: Vec<u8> = (0..=BACK).map(|d| if d == 0 { 0 } else { slot(&DIST, d) as u8 }).collect();
    let mut head = vec![u32::MAX; HASH];
    let mut prev = vec![u32::MAX; BACK];
    let key = |i: usize| ((all[i] as usize) << 10 ^ (all[i + 1] as usize) << 5 ^ all[i + 2] as usize).wrapping_mul(0x9e37_79b1) >> 7 & (HASH - 1);
    let end = all.len();
    let add = |i: usize, head: &mut [u32], prev: &mut [u32]| {
        if i + 2 < end {
            let k = key(i);
            prev[i % BACK] = head[k];
            head[k] = i as u32;
        }
    };
    let first = from.saturating_sub(BACK);
    (first..from).for_each(|i| add(i, &mut head, &mut prev));
    let seek = |i: usize, best: usize, head: &[u32], prev: &[u32]| -> (usize, usize) {
        if i + 3 > end {
            return (0, 0);
        }
        let most = (end - i).min(258);
        let (mut len, mut dist) = (best.max(2), 0);
        let mut at = head[key(i)];
        for _ in 0..TRIES {
            let j = at as usize;
            if at == u32::MAX || j >= i || i - j > BACK || len >= most {
                break;
            }
            if all[j + len] == all[i + len] && all[j..j + 3] == all[i..i + 3] {
                let n = (0..most).take_while(|x| all[j + x] == all[i + x]).count();
                if n > len {
                    (len, dist) = (n, i - j);
                    if n >= NICE {
                        break;
                    }
                }
            }
            at = prev[j % BACK];
        }
        if dist == 0 || len == 3 && dist > 8192 { (0, 0) } else { (len, dist) }
    };
    let mut v: Vec<Token> = Vec::with_capacity(1 << 15);
    let (mut i, mut start) = (from, from);
    let mut held = (0, 0);
    while i < end {
        let (len, dist) = if held.0 > 0 { std::mem::take(&mut held) } else { seek(i, 0, &head, &prev) };
        add(i, &mut head, &mut prev);
        if len == 0 {
            v.push(Token(all[i] as u16, 0));
            i += 1;
        } else {
            // Às vezes a repetição que começa uma letra depois é maior.
            let next = if len < 32 { seek(i + 1, len, &head, &prev) } else { (0, 0) };
            if next.0 > len {
                v.push(Token(all[i] as u16, 0));
                held = next;
                i += 1;
            } else {
                v.push(Token(len as u16, dist as u16));
                (i + 1..i + len).for_each(|x| add(x, &mut head, &mut prev));
                i += len;
            }
        }
        if v.len() >= 1 << 15 && held.0 == 0 {
            block(&mut b, &v, &all[start..i], last && i == end, &len_slot, &dist_slot);
            v.clear();
            start = i;
        }
    }
    if start < end || last && from == end {
        block(&mut b, &v, &all[start..end], last, &len_slot, &dist_slot);
    }
    if last {
        b.align();
    } else {
        // Um bloco vazio acerta o fim no começo de um byte, e o próximo pedaço cola nele.
        stored(&mut b, &[], false);
    }
    b.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inflate::inflate;

    fn back(z: &[u8]) -> Vec<u8> {
        let mut out = vec![];
        inflate(&mut &z[..], &mut |p| {
            out.extend(p);
            Ok(())
        })
        .unwrap();
        out
    }
    fn noise(n: usize, seed: u32) -> Vec<u8> {
        let mut x = seed;
        (0..n).map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        }).collect()
    }
    #[test]
    fn vai_e_volta() {
        let text: Vec<u8> = (0..40_000).flat_map(|i| format!("linha {} de {}; ", i % 700, i * 7).into_bytes()).collect();
        let mut mixed = noise(70_000, 9);
        mixed.extend(vec![7; 100_000]);
        mixed.extend(&text[..90_000]);
        for v in [vec![], vec![1], b"abcabcabcabcabcabc".to_vec(), vec![0; 300_000], text.clone(), noise(200_000, 3), mixed] {
            let z = deflate(&v, 0, true);
            assert!(back(&z) == v, "{} bytes", v.len());
            assert!(z.len() <= v.len() + v.len() / 1000 + 20, "{} de {}", z.len(), v.len());
        }
        assert!(deflate(&text, 0, true).len() * 4 < text.len());
        // Em pedaços, colados.
        let mut z = vec![];
        for (n, s) in (0..text.len()).step_by(100_000).enumerate() {
            let to = (s + 100_000).min(text.len());
            let from = s.saturating_sub(BACK);
            z.extend(deflate(&text[from..to], s - from, to == text.len()));
            assert!(n < 100);
        }
        assert!(back(&z) == text);
    }
    #[test]
    fn frequencias_dificeis() {
        // Fibonacci faz os códigos mais compridos que existem.
        let (mut a, mut b) = (1u32, 1u32);
        let f: Vec<u32> = (0..40).map(|_| {
            (a, b) = (b, a + b);
            a
        }).collect();
        for most in [7, 15] {
            let l = lengths(&f, most);
            let sum: f64 = l.iter().map(|l| 0.5f64.powi(*l as i32)).sum();
            assert!(l.iter().all(|l| *l > 0 && *l as usize <= most) && (sum - 1.0).abs() < 1e-9, "{most} {sum}");
        }
    }
    #[test]
    fn lixo_nao_derruba() {
        for s in 1..400 {
            let v = noise(300, s);
            let _ = inflate(&mut &v[..], &mut |_| Ok(()));
        }
        let z = deflate(&noise(5000, 4), 0, true);
        assert!(inflate(&mut &z[..z.len() / 2], &mut |_| Ok(())).is_err());
    }
}
