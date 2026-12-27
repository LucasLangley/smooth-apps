//! Os saltos de um programa, que quem compactou deixou absolutos porque assim se repetem mais. Cada
//! conta volta um trecho ao que era, dado o endereço dele, e diz quantos bytes ficaram prontos: os
//! últimos podem depender dos que ainda vêm.
pub(crate) type Undo = fn(&mut [u8], u32, &mut u32) -> usize;

/// Pelo número que o 7z e o xz dão a cada processador; o 7z tem ainda um nome mais comprido.
pub(crate) fn of(id: u64) -> Option<Undo> {
    Some(match id {
        4 | 0x303_0103 => x86,
        5 | 0x303_0205 => ppc,
        6 | 0x303_0401 => ia64,
        7 | 0x303_0501 => arm,
        8 | 0x303_0701 => thumb,
        9 | 0x303_0805 => sparc,
        10 => arm64,
        11 => riscv,
        0x20302 => |d, _, _| swap(d, 2),
        0x20304 => |d, _, _| swap(d, 4),
        _ => return None,
    })
}
fn swap(d: &mut [u8], n: usize) -> usize {
    d.chunks_exact_mut(n).for_each(|c| c.reverse());
    d.len() / n * n
}
/// Uma conta por instrução de quatro bytes.
fn fours(d: &mut [u8], ip: u32, f: impl Fn([u8; 4], u32) -> Option<[u8; 4]>) -> usize {
    let mut at = ip;
    for c in d.chunks_exact_mut(4) {
        if let Some(n) = f([c[0], c[1], c[2], c[3]], at) {
            c.copy_from_slice(&n);
        }
        at = at.wrapping_add(4);
    }
    d.len() / 4 * 4
}
fn ppc(d: &mut [u8], ip: u32, _: &mut u32) -> usize {
    fours(d, ip, |b, at| {
        let v = u32::from_be_bytes(b);
        (v & 0xfc00_0003 == 0x4800_0001).then(|| (0x4800_0001 | (v & 0x03ff_fffc).wrapping_sub(at) & 0x03ff_fffc).to_be_bytes())
    })
}
fn arm(d: &mut [u8], ip: u32, _: &mut u32) -> usize {
    fours(d, ip, |b, at| {
        let v = u32::from_le_bytes(b);
        (b[3] == 0xeb).then(|| (0xeb00_0000 | (v << 2).wrapping_sub(at.wrapping_add(8)) >> 2 & 0x00ff_ffff).to_le_bytes())
    })
}
fn sparc(d: &mut [u8], ip: u32, _: &mut u32) -> usize {
    fours(d, ip, |b, at| {
        let v = u32::from_be_bytes(b);
        matches!(v >> 22, 0x100 | 0x1ff).then(|| {
            let to = (v << 2).wrapping_sub(at) >> 2;
            (0x4000_0000 | (0u32.wrapping_sub(to >> 22 & 1) << 22 & 0x3fff_ffff) | to & 0x003f_ffff).to_be_bytes()
        })
    })
}
fn arm64(d: &mut [u8], ip: u32, _: &mut u32) -> usize {
    fours(d, ip, |b, at| {
        let v = u32::from_le_bytes(b);
        if v >> 26 == 0x25 {
            return Some((0x9400_0000 | v.wrapping_sub(at >> 2) & 0x03ff_ffff).to_le_bytes());
        }
        let from = v >> 29 & 3 | v >> 3 & 0x001f_fffc;
        // Longe demais, ele nem mexeu.
        if v & 0x9f00_0000 != 0x9000_0000 || from.wrapping_add(0x0002_0000) & 0x001c_0000 != 0 {
            return None;
        }
        let to = from.wrapping_sub(at >> 12);
        Some((v & 0x9000_001f | (to & 3) << 29 | (to & 0x0003_fffc) << 3 | 0u32.wrapping_sub(to & 0x0002_0000) & 0x00e0_0000).to_le_bytes())
    })
}
fn thumb(d: &mut [u8], ip: u32, _: &mut u32) -> usize {
    let mut i = 0;
    while i + 4 <= d.len() {
        let c = &mut d[i..i + 4];
        if c[1] & 0xf8 == 0xf0 && c[3] & 0xf8 == 0xf8 {
            let v = (c[1] as u32 & 7) << 19 | (c[0] as u32) << 11 | (c[3] as u32 & 7) << 8 | c[2] as u32;
            let to = (v << 1).wrapping_sub(ip.wrapping_add(i as u32 + 4)) >> 1;
            c.copy_from_slice(&[(to >> 11) as u8, 0xf0 | (to >> 19 & 7) as u8, to as u8, 0xf8 | (to >> 8 & 7) as u8]);
            i += 2;
        }
        i += 2;
    }
    i
}
/// Três instruções de 41 bits em cada 16 bytes; os cinco primeiros bits dizem quais podem ser saltos.
fn ia64(d: &mut [u8], ip: u32, _: &mut u32) -> usize {
    const WHICH: [u8; 32] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 4, 6, 6, 0, 0, 7, 7, 4, 4, 0, 0, 4, 4, 0, 0];
    for (i, c) in d.chunks_exact_mut(16).enumerate() {
        let at = ip.wrapping_add(i as u32 * 16);
        let which = WHICH[c[0] as usize & 31];
        let mut all = u128::from_le_bytes((&*c).try_into().unwrap());
        for k in (0..3).filter(|k| which >> k & 1 == 1) {
            let bit = 5 + 41 * k;
            let v = (all >> bit) as u64 & ((1 << 41) - 1);
            if v >> 37 != 5 || v >> 9 & 7 != 0 {
                continue;
            }
            let from = ((v >> 13 & 0xf_ffff) as u32 | (v >> 36 & 1) as u32 * 0x10_0000) << 4;
            let to = (from.wrapping_sub(at) >> 4) as u64;
            let new = v & !(0x8f_ffffu64 << 13) | (to & 0xf_ffff) << 13 | (to & 0x10_0000) << 16;
            all ^= ((v ^ new) as u128) << bit;
        }
        c.copy_from_slice(&all.to_le_bytes());
    }
    d.len() / 16 * 16
}
fn riscv(d: &mut [u8], ip: u32, _: &mut u32) -> usize {
    let word = |d: &[u8], i: usize| u32::from_le_bytes(d[i..i + 4].try_into().unwrap());
    let mut i = 0;
    while i + 8 <= d.len() {
        let (v, at) = (word(d, i), ip.wrapping_add(i as u32));
        if v & 0xff == 0xef && v >> 8 & 0x0d == 0 {
            let (b, c, e) = (v >> 8 & 0xff, v >> 16 & 0xff, v >> 24);
            let to = ((b & 0xf0) << 13 | c << 9 | e << 1).wrapping_sub(at);
            d[i + 1] = (b & 0x0f | to >> 8 & 0xf0) as u8;
            d[i + 2] = (to >> 16 & 0x0f | to >> 7 & 0x10 | to << 4 & 0xe0) as u8;
            d[i + 3] = (to >> 4 & 0x7f | to >> 13 & 0x80) as u8;
            i += 4;
        } else if v & 0x7f == 0x17 {
            let next = word(d, i + 4);
            let (a, b) = if v & 0xe80 != 0 {
                // Um par que só parece um dos que foram mudados.
                if (v << 8 ^ next.wrapping_sub(3)) & 0xf_8003 != 0 {
                    i += 6;
                    continue;
                }
                (0x17 | 2 << 7 | next << 12, (v & 0xffff_f000).wrapping_add(next >> 20))
            } else {
                let from = v >> 27;
                if v.wrapping_sub(0x3117) << 18 >= from & 0x1d {
                    i += 4;
                    continue;
                }
                let to = next.swap_bytes().wrapping_sub(at);
                (0x17 | from << 7 | to.wrapping_add(0x800) & 0xffff_f000, v >> 12 | to << 20)
            };
            d[i..i + 4].copy_from_slice(&a.to_le_bytes());
            d[i + 4..i + 8].copy_from_slice(&b.to_le_bytes());
            i += 8;
        } else {
            i += 2;
        }
    }
    i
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
