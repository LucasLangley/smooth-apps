//! Arquivos .zip: ver o que há dentro, tirar para fora e fazer novos. E 7z, rar e tar, só para ler.
mod blake;
mod bzip;
mod chain;
mod jumps;
pub mod deflate;
pub mod inflate;
mod lock;
mod lzma;
mod other;
mod ppmd;
mod ppmd8;
mod xz;
mod zstd;
mod rar;
mod read;
mod seven;
mod write;
pub use chain::{stem, MISSING};
pub use read::{known, safe, Archive, Item, Why};
pub use write::pack;

/// O recado de quem esconde até os nomes e ainda não recebeu a senha.
pub const NO_KEY: &str = "pede senha";

/// Cancelado por quem pediu.
pub fn stopped() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelado")
}

const TABLE: [[u32; 256]; 8] = {
    let mut t = [[0u32; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let (mut c, mut k) = (i as u32, 0);
        while k < 8 {
            c = if c & 1 == 1 { 0xedb8_8320 ^ c >> 1 } else { c >> 1 };
            k += 1;
        }
        t[0][i] = c;
        i += 1;
    }
    let mut i = 0;
    while i < 256 {
        let mut k = 1;
        while k < 8 {
            t[k][i] = t[k - 1][i] >> 8 ^ t[0][(t[k - 1][i] & 255) as usize];
            k += 1;
        }
        i += 1;
    }
    t
};
/// Continua a conta a partir de `c`; começa em 0.
pub fn crc(c: u32, v: &[u8]) -> u32 {
    let mut c = !c;
    let mut parts = v.chunks_exact(8);
    for p in &mut parts {
        let a = c ^ u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
        c = TABLE[7][(a & 255) as usize] ^ TABLE[6][(a >> 8 & 255) as usize] ^ TABLE[5][(a >> 16 & 255) as usize] ^ TABLE[4][(a >> 24) as usize] ^ TABLE[3][p[4] as usize] ^ TABLE[2][p[5] as usize] ^ TABLE[1][p[6] as usize] ^ TABLE[0][p[7] as usize];
    }
    for b in parts.remainder() {
        c = TABLE[0][((c ^ *b as u32) & 255) as usize] ^ c >> 8;
    }
    !c
}
