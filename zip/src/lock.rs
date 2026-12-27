//! Zips com senha: a cifra antiga, a do PKZIP, e a AES do WinZip e do 7-Zip.
use crate::crc;
use crate::read::bad;
use crate::chain::Chain;
use std::io::{Error, ErrorKind, Read, Result, Take};
use windows::Win32::Globalization::{WideCharToMultiByte, CP_ACP, CP_OEMCP};
use windows::Win32::Security::Cryptography::*;

/// Como um item está trancado.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seal {
    /// O último byte da abertura confere com um destes: qual depende de quem fez o zip.
    Old([u8; 2]),
    /// O tamanho da chave, de 1 a 3, e se o CRC também vale.
    Aes(u8, bool),
}
pub(crate) fn wrong() -> Error {
    Error::new(ErrorKind::PermissionDenied, "senha errada")
}
/// A senha como cada programa pode tê-la escrito em bytes: só muda com acentos.
fn ways(key: &str) -> Vec<Vec<u8>> {
    let mut v = vec![key.as_bytes().to_vec()];
    if !key.is_ascii() {
        let w: Vec<u16> = key.encode_utf16().collect();
        for page in [CP_ACP, CP_OEMCP] {
            let (mut b, mut lost) = (vec![0u8; w.len() * 4], windows::core::BOOL(0));
            let n = unsafe { WideCharToMultiByte(page, 0, &w, Some(&mut b), None, Some(&mut lost)) };
            b.truncate(n.max(0) as usize);
            if n > 0 && !lost.as_bool() && !v.contains(&b) {
                v.push(b);
            }
        }
    }
    v
}
/// AES-256 em CBC, só para abrir: a do 7z e a do rar.
pub(crate) struct Cbc(BCRYPT_KEY_HANDLE, [u8; 16]);
// A chave é só deste leitor, e ele não é usado de dois lugares ao mesmo tempo.
unsafe impl Send for Cbc {}
impl Drop for Cbc {
    fn drop(&mut self) {
        let _ = unsafe { BCryptDestroyKey(self.0) };
    }
}
impl Cbc {
    pub fn new(key: &[u8; 32], iv: [u8; 16]) -> Result<Cbc> {
        let mut h = BCRYPT_KEY_HANDLE::default();
        unsafe { BCryptGenerateSymmetricKey(BCRYPT_AES_CBC_ALG_HANDLE, &mut h, None, key, 0) }.ok().map_err(|_| Error::other("o Windows não abriu a cifra"))?;
        Ok(Cbc(h, iv))
    }
    /// Vai para outro lugar: `iv` é o bloco fechado que vem antes dele.
    pub fn jump(&mut self, iv: [u8; 16]) {
        self.1 = iv;
    }
    /// Continua de onde parou. `v` tem blocos inteiros.
    pub fn open(&mut self, v: &[u8]) -> Result<Vec<u8>> {
        let (mut o, mut n) = (vec![0; v.len()], 0);
        if !v.is_empty() {
            unsafe { BCryptDecrypt(self.0, Some(v), None, Some(&mut self.1), Some(&mut o), &mut n, BCRYPT_FLAGS(0)) }.ok().map_err(|_| Error::other("o Windows não abriu a cifra"))?;
        }
        Ok(o)
    }
}
/// Um byte do CRC, sem as inversões do começo e do fim.
fn step(c: u32, b: u8) -> u32 {
    !crc(!c, &[b])
}
struct Old([u32; 3]);
impl Old {
    fn new(key: &[u8]) -> Old {
        let mut o = Old([0x1234_5678, 0x2345_6789, 0x3456_7890]);
        key.iter().for_each(|b| o.feed(*b));
        o
    }
    fn feed(&mut self, b: u8) {
        let k = &mut self.0;
        k[0] = step(k[0], b);
        k[1] = k[1].wrapping_add(k[0] & 255).wrapping_mul(134_775_813).wrapping_add(1);
        k[2] = step(k[2], (k[1] >> 24) as u8);
    }
    fn open(&mut self, v: &mut [u8]) {
        for b in v {
            let t = self.0[2] as u16 | 2;
            *b ^= (t.wrapping_mul(t ^ 1) >> 8) as u8;
            self.feed(*b);
        }
    }
}
struct Aes {
    key: BCRYPT_KEY_HANDLE,
    hash: BCRYPT_HASH_HANDLE,
    /// Quantos blocos já foram, e o que sobrou do último.
    n: u128,
    pad: Vec<u8>,
}
impl Drop for Aes {
    fn drop(&mut self) {
        unsafe {
            let _ = BCryptDestroyKey(self.key);
            let _ = BCryptDestroyHash(self.hash);
        }
    }
}
impl Aes {
    /// Nada se a senha não confere.
    fn new(key: &[u8], salt: &[u8], check: [u8; 2]) -> Result<Option<Aes>> {
        let n = salt.len() * 2;
        let mut k = [0u8; 66];
        let k = &mut k[..n * 2 + 2];
        let no = || Error::other("o Windows não fez a conta da senha");
        unsafe {
            BCryptDeriveKeyPBKDF2(BCRYPT_HMAC_SHA1_ALG_HANDLE, Some(key), Some(salt), 1000, k, 0).ok().map_err(|_| no())?;
            if k[n * 2..] != check {
                return Ok(None);
            }
            let mut a = Aes { key: Default::default(), hash: Default::default(), n: 0, pad: vec![] };
            BCryptGenerateSymmetricKey(BCRYPT_AES_ECB_ALG_HANDLE, &mut a.key, None, &k[..n], 0).ok().map_err(|_| no())?;
            BCryptCreateHash(BCRYPT_HMAC_SHA1_ALG_HANDLE, &mut a.hash, None, Some(&k[n..n * 2]), 0).ok().map_err(|_| no())?;
            Ok(Some(a))
        }
    }
    fn open(&mut self, v: &mut [u8]) -> Result<()> {
        let no = || Error::other("o Windows não abriu a cifra");
        unsafe { BCryptHashData(self.hash, v, 0) }.ok().map_err(|_| no())?;
        if self.pad.len() < v.len() {
            let more = (v.len() - self.pad.len()).div_ceil(16);
            let mut b = Vec::with_capacity(more * 16);
            for _ in 0..more {
                self.n += 1;
                b.extend(self.n.to_le_bytes());
            }
            let (mut o, mut n) = (vec![0u8; b.len()], 0);
            unsafe { BCryptEncrypt(self.key, Some(&b), None, None, Some(&mut o), &mut n, BCRYPT_FLAGS(0)) }.ok().map_err(|_| no())?;
            self.pad.extend(o);
        }
        let n = v.len();
        v.iter_mut().zip(self.pad.drain(..n)).for_each(|(a, b)| *a ^= b);
        Ok(())
    }
    fn tag(&self) -> Result<[u8; 20]> {
        let mut o = [0; 20];
        unsafe { BCryptFinishHash(self.hash, &mut o, 0) }.ok().map_err(|_| Error::other("o Windows não conferiu os dados"))?;
        Ok(o)
    }
}
enum How {
    Plain,
    Old(Old),
    Aes(Box<Aes>),
}
/// Os dados de um item como eram antes da senha.
pub(crate) struct Clear {
    r: Take<Chain>,
    how: How,
}
// As chaves do Windows são só dele, e ninguém o usa de dois lugares ao mesmo tempo.
unsafe impl Send for Clear {}
impl Clear {
    /// `r` começa nos dados do item e tem o tamanho deles.
    pub fn new(mut r: Take<Chain>, seal: Option<Seal>, key: &str) -> Result<Clear> {
        let how = match seal {
            None => How::Plain,
            Some(Seal::Old(ends)) => {
                let mut head = [0u8; 12];
                r.read_exact(&mut head)?;
                let fit = ways(key).into_iter().find_map(|k| {
                    let (mut o, mut h) = (Old::new(&k), head);
                    o.open(&mut h);
                    ends.contains(&h[11]).then_some(o)
                });
                How::Old(fit.ok_or_else(wrong)?)
            }
            Some(Seal::Aes(size, _)) => {
                let mut head = vec![0u8; 4 * (size as usize + 1) + 2];
                r.read_exact(&mut head)?;
                let (salt, check) = head.split_at(head.len() - 2);
                // Os dez últimos são a conferência.
                let left = r.limit().checked_sub(10).ok_or_else(|| bad("o zip está estragado"))?;
                r.set_limit(left);
                let mut fit = None;
                for k in ways(key) {
                    fit = Aes::new(&k, salt, [check[0], check[1]])?;
                    if fit.is_some() {
                        break;
                    }
                }
                How::Aes(Box::new(fit.ok_or_else(wrong)?))
            }
        };
        Ok(Clear { r, how })
    }
    /// Depois de tudo lido: se ninguém mexeu nos dados.
    pub fn close(mut self) -> Result<()> {
        if !matches!(self.how, How::Aes(_)) {
            return Ok(());
        }
        std::io::copy(&mut self, &mut std::io::sink())?;
        let How::Aes(a) = &self.how else { return Ok(()) };
        let mut tag = [0; 10];
        self.r.set_limit(10);
        self.r.read_exact(&mut tag)?;
        if a.tag()?[..10] == tag { Ok(()) } else { Err(bad("os dados estão estragados")) }
    }
}
impl Read for Clear {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        let n = self.r.read(b)?;
        match &mut self.how {
            How::Plain => {}
            How::Old(o) => o.open(&mut b[..n]),
            How::Aes(a) => a.open(&mut b[..n])?,
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use crate::{Archive, Why};
    use std::io::ErrorKind;
    #[test]
    fn abre_com_a_senha() {
        let d = std::env::temp_dir().join(format!("smooth-senha-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Notas")).unwrap();
        // Grande o bastante para vir em vários pedaços, um que encolhe e um que não.
        let big: Vec<u8> = (0..400_000u32).map(|i| (i % 251) as u8).collect();
        let odd: Vec<u8> = (0..70_001u32).map(|i| (i.wrapping_mul(i).wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        std::fs::write(d.join("Notas/grande.bin"), &big).unwrap();
        std::fs::write(d.join("Notas/solto.bin"), &odd).unwrap();
        std::fs::write(d.join("Notas/vazio.txt"), "").unwrap();
        for how in ["traditional", "aes128", "aes256"] {
            for pack in ["deflate", "store"] {
                let z = d.join(format!("{how}-{pack}.zip"));
                let opt = format!("zip:encryption={how},zip:compression={pack}");
                assert!(std::process::Command::new("C:\\Windows\\System32\\tar.exe").current_dir(&d).args(["--format=zip", "--options", &opt, "--passphrase", "segredo 9", "-cf"]).arg(&z).arg("Notas").status().unwrap().success());
                let mut a = Archive::open(&z).unwrap();
                let one = a.items.iter().find(|i| i.name.ends_with("grande.bin")).unwrap().clone();
                assert_eq!(one.shut, Some(Why::Locked), "{how} {pack}");
                let get = |a: &Archive| {
                    let mut b = vec![];
                    a.read(&one, &mut b, &mut |_| true).map(|_| b)
                };
                assert!(a.asks());
                assert_eq!(get(&a).unwrap_err().kind(), ErrorKind::PermissionDenied);
                a.key = Some("outra".into());
                assert!(!a.fits());
                // Na cifra antiga, umas poucas senhas erradas passam pela abertura e dão em lixo.
                let e = get(&a).unwrap_err().kind();
                assert!(e == ErrorKind::PermissionDenied || how == "traditional" && e == ErrorKind::InvalidData, "{how} {pack}: {e:?}");
                a.key = Some("segredo 9".into());
                assert!(a.fits());
                let to = d.join(format!("fora-{how}-{pack}"));
                a.extract(a.items.iter(), "", &to, &mut |_| true).unwrap();
                assert!(std::fs::read(to.join("Notas/grande.bin")).unwrap() == big, "{how} {pack}");
                assert!(std::fs::read(to.join("Notas/solto.bin")).unwrap() == odd, "{how} {pack}");
                assert_eq!(std::fs::read(to.join("Notas/vazio.txt")).unwrap(), b"");
                // Um byte trocado no meio dos dados não passa, e não fica metade.
                if how != "traditional" {
                    let mut b = std::fs::read(&z).unwrap();
                    let at = one.at as usize + 200;
                    b[at] ^= 1;
                    let z = d.join(format!("ruim-{how}-{pack}.zip"));
                    std::fs::write(&z, b).unwrap();
                    let mut a = Archive::open(&z).unwrap();
                    a.key = Some("segredo 9".into());
                    let to = d.join(format!("ruim-{how}-{pack}"));
                    assert!(a.extract(a.items.iter(), "", &to, &mut |_| true).is_err());
                    assert!(!to.join("Notas/grande.bin").exists());
                }
            }
        }
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn senha_com_acento_tenta_os_jeitos() {
        assert_eq!(super::ways("abc"), [b"abc".to_vec()]);
        assert_eq!(super::ways("ação")[0], "ação".as_bytes());
        assert!(super::ways("ação").len() >= 2);
    }
}
