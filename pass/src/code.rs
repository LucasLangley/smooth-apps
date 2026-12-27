//! Senhas sorteadas, a força delas e o código de seis números que muda a cada meio minuto.
use crate::safe::{random, wipe, Secret};
use windows::Win32::Security::Cryptography::*;

const LOW: &str = "abcdefghijklmnopqrstuvwxyz";
const HIGH: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";
const SIGNS: &str = "!@#$%&*-_=+?.:;/()[]{}";
/// Fáceis de confundir ao ler ou ditar.
const ALIKE: &str = "0Oo1lI5S2Z8B";

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Recipe {
    pub long: usize,
    pub digits: bool,
    pub signs: bool,
    /// Sem letras e números parecidos.
    pub clear: bool,
}
impl Default for Recipe {
    fn default() -> Recipe {
        Recipe { long: 20, digits: true, signs: true, clear: false }
    }
}
/// Um número de 0 a `n`, todos com a mesma chance.
fn pick(n: usize) -> usize {
    let most = 256 - 256 % n;
    loop {
        let mut b = [0u8];
        random(&mut b);
        if (b[0] as usize) < most {
            return b[0] as usize % n;
        }
    }
}
pub fn make(r: Recipe) -> String {
    let mut sets = vec![LOW, HIGH];
    if r.digits {
        sets.push(DIGITS);
    }
    if r.signs {
        sets.push(SIGNS);
    }
    let sets: Vec<Vec<char>> = sets.iter().map(|s| s.chars().filter(|c| !r.clear || !ALIKE.contains(*c)).collect()).collect();
    let all: Vec<char> = sets.concat();
    // Muito site exige um de cada: sorteia de novo até ter, em vez de forçar um lugar.
    loop {
        let s: String = (0..r.long.clamp(6, 128)).map(|_| all[pick(all.len())]).collect();
        if sets.iter().all(|t| s.chars().any(|c| t.contains(&c))) {
            return s;
        }
    }
}

/// As mais usadas, por aqui e lá fora, que qualquer um tenta primeiro.
const COMMON: &str = "123456 password senha qwerty admin brasil mudar abc123 iloveyou teamo flamengo corinthians palmeiras saopaulo gabriel lucas maria deus jesus familia amor welcome letmein monkey dragon master teste";
/// Mais ou menos quantos bits custa adivinhar. Desconfia do que é repetido, em sequência ou comum.
pub fn bits(s: &str) -> f32 {
    let c: Vec<char> = s.chars().collect();
    if c.is_empty() {
        return 0.0;
    }
    let has = |f: fn(&char) -> bool| c.iter().any(f);
    let mut set = 0.0;
    for (on, n) in [(has(|c| c.is_ascii_lowercase()), 26.0), (has(|c| c.is_ascii_uppercase()), 26.0), (has(|c| c.is_ascii_digit()), 10.0), (has(|c| c.is_ascii() && !c.is_ascii_alphanumeric()), 33.0), (has(|c| !c.is_ascii()), 60.0)] {
        if on {
            set += n;
        }
    }
    // Uma letra que só continua a anterior quase não conta.
    let step = |i: usize| i > 0 && [-1, 0, 1].contains(&(c[i] as i32 - c[i - 1] as i32));
    // Quatro letras seguidas ou mais costumam ser uma palavra, e quatro números que parecem ano, um ano.
    let run = |i: usize| {
        let a = (0..i).rev().take_while(|j| c[*j].is_lowercase()).count();
        a + (i..c.len()).take_while(|j| c[*j].is_lowercase()).count()
    };
    let year = |i: usize| (0..4).any(|k| i >= k && c.get(i - k..i - k + 4).is_some_and(|y| y.iter().all(char::is_ascii_digit) && (y[..2] == ['1', '9'] || y[..2] == ['2', '0'])));
    let long: f32 = (0..c.len()).map(|i| if step(i) { 0.25 } else if year(i) { 0.35 } else if c[i].is_lowercase() && run(i) >= 4 { 0.6 } else { 1.0 }).sum();
    let mut plain: String = smooth_base::files::plain(s).chars().map(|c| match c { '@' | '4' => 'a', '3' => 'e', '0' => 'o', '$' => 's', c => c }).collect();
    let mut lost = 0.0;
    for w in COMMON.split(' ') {
        let w: String = w.chars().map(|c| match c { '4' => 'a', '3' => 'e', '0' => 'o', c => c }).collect();
        if plain.contains(&w) {
            lost += w.len() as f32 - 1.5;
            plain = plain.replacen(&w, "\0", 1);
        }
    }
    let mut kinds = c.clone();
    kinds.sort_unstable();
    kinds.dedup();
    let long = (long - lost).max(1.0).min(kinds.len() as f32 * 2.0);
    long * f32::log2(set)
}
/// 0 fraca, 1 razoável, 2 boa, 3 forte.
pub fn grade(bits: f32) -> usize {
    [45.0, 65.0, 85.0].iter().filter(|x| bits >= **x).count()
}

/// O segredo do código de duas etapas, como o site mostra: o texto puro ou o endereço `otpauth://`.
pub struct Otp {
    key: Secret,
    digits: u32,
    pub every: u64,
    hash: BCRYPT_ALG_HANDLE,
    size: usize,
}
fn base32(s: &str) -> Option<Vec<u8>> {
    let (mut o, mut acc, mut n) = (vec![], 0u32, 0);
    for c in s.chars().filter(|c| !c.is_whitespace() && *c != '-' && *c != '=') {
        let v = match c.to_ascii_uppercase() {
            c @ 'A'..='Z' => c as u32 - 65,
            c @ '2'..='7' => c as u32 - 24,
            _ => return None,
        };
        acc = acc << 5 | v;
        n += 5;
        if n >= 8 {
            n -= 8;
            o.push((acc >> n) as u8);
            acc &= (1 << n) - 1;
        }
    }
    (!o.is_empty()).then_some(o)
}
impl Otp {
    pub fn read(s: &str) -> Option<Otp> {
        let s = s.trim();
        let mut o = Otp { key: Secret(vec![]), digits: 6, every: 30, hash: BCRYPT_HMAC_SHA1_ALG_HANDLE, size: 20 };
        if !s.to_ascii_lowercase().starts_with("otpauth://") {
            o.key = Secret(base32(s)?);
            return Some(o);
        }
        if !s.to_ascii_lowercase().starts_with("otpauth://totp") {
            return None;
        }
        for (k, v) in s.split_once('?')?.1.split('&').filter_map(|p| p.split_once('=')) {
            match k.to_ascii_lowercase().as_str() {
                "secret" => o.key = Secret(base32(&v.replace("%3D", "").replace("%3d", ""))?),
                "digits" => o.digits = v.parse().ok().filter(|n| (6..=8).contains(n))?,
                "period" => o.every = v.parse().ok().filter(|n| (5..=300).contains(n))?,
                "algorithm" => {
                    (o.hash, o.size) = match v.to_ascii_uppercase().as_str() {
                        "SHA1" => (BCRYPT_HMAC_SHA1_ALG_HANDLE, 20),
                        "SHA256" => (BCRYPT_HMAC_SHA256_ALG_HANDLE, 32),
                        "SHA512" => (BCRYPT_HMAC_SHA512_ALG_HANDLE, 64),
                        _ => return None,
                    }
                }
                _ => {}
            }
        }
        (!o.key.0.is_empty()).then_some(o)
    }
    pub fn at(&self, now: u64) -> String {
        let mut h = vec![0u8; self.size];
        if unsafe { BCryptHash(self.hash, Some(&self.key.0), &(now / self.every).to_be_bytes(), &mut h) }.is_err() {
            return String::new();
        }
        let i = (h[self.size - 1] & 15) as usize;
        let n = u32::from_be_bytes(h[i..i + 4].try_into().unwrap()) & 0x7fff_ffff;
        wipe(&mut h);
        format!("{:0w$}", n % 10u32.pow(self.digits), w = self.digits as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn codigos_da_especificacao() {
        // RFC 6238, apêndice B.
        let k = |s: &str, a: &str| Otp::read(&format!("otpauth://totp/x?secret={s}&algorithm={a}&digits=8")).unwrap();
        let one = k("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", "SHA1");
        for (t, c) in [(59, "94287082"), (1111111109, "07081804"), (1111111111, "14050471"), (1234567890, "89005924"), (2000000000, "69279037"), (20000000000, "65353130")] {
            assert_eq!(one.at(t), c);
        }
        assert_eq!(k("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA====", "SHA256").at(59), "46119246");
        assert_eq!(k("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNA=", "SHA512").at(59), "90693936");
        // Como os sites mostram: em blocos, minúsculo.
        assert_eq!(Otp::read("gezd gnbv gy3t qojq gezd gnbv gy3t qojq").unwrap().at(59), "287082");
        for bad in ["", "não é", "otpauth://hotp/x?secret=GEZDGNBV", "otpauth://totp/x?digits=6", "otpauth://totp/x?secret=GEZDGNBV&digits=99", "otpauth://totp/x"] {
            assert!(Otp::read(bad).is_none(), "{bad}");
        }
    }
    #[test]
    fn sorteio() {
        for long in [6, 20, 64] {
            for n in 0..8 {
                let r = Recipe { long, digits: n & 1 > 0, signs: n & 2 > 0, clear: n & 4 > 0 };
                let s = make(r);
                assert_eq!(s.chars().count(), long);
                assert_eq!(s.contains(|c: char| c.is_ascii_digit()), r.digits);
                assert_eq!(s.contains(|c| SIGNS.contains(c)), r.signs);
                assert!(!r.clear || !s.contains(|c| ALIKE.contains(c)));
            }
        }
        // Todos saem, e nenhum sai muito mais que os outros.
        let mut n = [0; 10];
        for _ in 0..20_000 {
            n[pick(10)] += 1;
        }
        assert!(n.iter().all(|n| (1700..2300).contains(n)), "{n:?}");
        assert_ne!(make(Recipe::default()), make(Recipe::default()));
    }
    #[test]
    fn forca() {
        let g = |s: &str| grade(bits(s));
        for bad in ["", "123456", "senha123", "Senha@2024", "aaaaaaaaaaaaaaaaaaaa", "abcdefghijklmnop", "12345678901234567890", "Flamengo1", "P@ssw0rd!", "girassol2024", "Mariana1998"] {
            assert_eq!(g(bad), 0, "{bad} {}", bits(bad));
        }
        assert!(g("cavalo correto bateria grampo") >= 2 && g("azul tijolo janela") >= 1);
        assert_eq!(g(&make(Recipe::default())), 3);
        assert!(g(&make(Recipe { long: 12, ..Default::default() })) >= 1);
    }
}
