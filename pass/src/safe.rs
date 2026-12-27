//! O cofre no disco. A senha mestra vira uma chave (PBKDF2 com SHA-512), que só abre uma segunda
//! chave, sorteada; é essa que cifra tudo (AES-256-GCM). As contas são todas do Windows.
//!
//! "SMOOTHP1" | voltas u32 | sal 32 | número 12 | chave cifrada 32+16 | número 12 | conteúdo + 16
//!
//! Cada parte cifrada confere o que vem antes dela, então mudar um byte do arquivo já não abre.
use std::io::Write;
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};

const MAGIC: &[u8; 8] = b"SMOOTHP1";
/// Quanto custa cada tentativa de adivinhar a senha.
pub const TURNS: u32 = 1_000_000;
const SALT: usize = 32;
const NONCE: usize = 12;
const TAG: usize = 16;
/// Até o fim da chave cifrada.
const HEAD: usize = 8 + 4 + SALT + NONCE + 32 + TAG;
/// O conteúdo é completado até um múltiplo disto, para o tamanho do arquivo não contar muito.
const PAD: usize = 1024;
/// Maior que isto não é um cofre nosso.
const MOST: u64 = 64 << 20;

/// Bytes que se apagam da memória ao sair de cena.
#[derive(Default)]
pub struct Secret(pub Vec<u8>);
impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}
/// Zera de um jeito que o compilador não pode pular.
pub fn wipe(v: &mut [u8]) {
    for b in v {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

pub type Key = Box<Zeroed>;
/// Uma chave de 256 bits. Fica sempre no mesmo lugar, para não deixar cópia para trás.
pub struct Zeroed(pub [u8; 32]);
impl Drop for Zeroed {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}
pub fn random(v: &mut [u8]) {
    // Sem sorteio do sistema não há segredo nenhum: melhor parar.
    assert!(unsafe { BCryptGenRandom(None, v, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.is_ok(), "o Windows não sorteou");
}
pub fn new_key() -> Key {
    let mut k = Box::new(Zeroed([0; 32]));
    random(&mut k.0);
    k
}
/// O mesmo texto digitado de jeitos diferentes, com o acento junto ou separado, dá os mesmos bytes.
fn plain(password: &str) -> Secret {
    use windows::Win32::Globalization::{NormalizationC, NormalizeString};
    let mut from: Vec<u16> = password.encode_utf16().collect();
    let mut to = vec![0u16; from.len() * 3 + 16];
    let n = if from.is_empty() { 0 } else { unsafe { NormalizeString(NormalizationC, &from, Some(&mut to)) } };
    let used = if n > 0 { &to[..n as usize] } else { &from[..] };
    let mut s = String::from_utf16_lossy(used).into_bytes();
    let o = Secret(s.clone());
    wipe(&mut s);
    from.fill(0);
    to.fill(0);
    std::hint::black_box((&from, &to));
    o
}
pub fn stretch(password: &str, salt: &[u8], turns: u32) -> Option<Key> {
    let p = plain(password);
    let mut k = Box::new(Zeroed([0; 32]));
    unsafe { BCryptDeriveKeyPBKDF2(BCRYPT_HMAC_SHA512_ALG_HANDLE, Some(&p.0), Some(salt), turns as u64, &mut k.0, 0) }.is_ok().then_some(k)
}

struct Handle(BCRYPT_KEY_HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = BCryptDestroyKey(self.0);
        }
    }
}
fn handle(k: &Zeroed) -> Option<Handle> {
    let mut h = BCRYPT_KEY_HANDLE::default();
    unsafe { BCryptGenerateSymmetricKey(BCRYPT_AES_GCM_ALG_HANDLE, &mut h, None, &k.0, 0) }.is_ok().then_some(Handle(h))
}
fn info(nonce: &[u8; NONCE], also: &[u8], tag: &mut [u8; TAG]) -> BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
    BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
        cbSize: size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
        dwInfoVersion: 1,
        pbNonce: nonce.as_ptr() as _,
        cbNonce: NONCE as u32,
        pbAuthData: also.as_ptr() as _,
        cbAuthData: also.len() as u32,
        pbTag: tag.as_mut_ptr(),
        cbTag: TAG as u32,
        ..Default::default()
    }
}
/// Cifra e põe a conferência no fim. `also` não é cifrado, mas também é conferido.
pub fn seal(k: &Zeroed, nonce: &[u8; NONCE], also: &[u8], text: &[u8]) -> Option<Vec<u8>> {
    let (h, mut tag) = (handle(k)?, [0u8; TAG]);
    let i = info(nonce, also, &mut tag);
    let (mut out, mut n) = (vec![0u8; text.len()], 0u32);
    let r = unsafe { BCryptEncrypt(h.0, Some(text), Some(&i as *const _ as _), None, Some(&mut out), &mut n, BCRYPT_FLAGS(0)) };
    (r.is_ok() && n as usize == text.len()).then(|| {
        out.extend(tag);
        out
    })
}
/// `None` se a chave não é essa ou se algum byte mudou.
pub fn unseal(k: &Zeroed, nonce: &[u8; NONCE], also: &[u8], data: &[u8]) -> Option<Secret> {
    let (text, end) = data.split_at_checked(data.len().checked_sub(TAG)?)?;
    let (h, mut tag) = (handle(k)?, <[u8; TAG]>::try_from(end).ok()?);
    let i = info(nonce, also, &mut tag);
    let (mut out, mut n) = (Secret(vec![0u8; text.len()]), 0u32);
    let r = unsafe { BCryptDecrypt(h.0, Some(text), Some(&i as *const _ as _), None, Some(&mut out.0), &mut n, BCRYPT_FLAGS(0)) };
    (r.is_ok() && n as usize == text.len()).then_some(out)
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Oops {
    /// A senha não é essa. Também é o que se vê se a chave guardada no arquivo foi mexida.
    Wrong,
    /// Não é um cofre, ou está estragado.
    Broken,
    Disk,
}

/// Um cofre aberto: a chave de dentro e o começo do arquivo, que só muda junto com a senha.
pub struct Safe {
    pub key: Key,
    head: Vec<u8>,
}
fn fixed<const N: usize>(v: &[u8]) -> [u8; N] {
    v.try_into().unwrap()
}
impl Safe {
    /// Um cofre novo, com outra chave, trancado por esta senha.
    pub fn new(password: &str) -> Option<Safe> {
        Safe::with(password, TURNS)
    }
    fn with(password: &str, turns: u32) -> Option<Safe> {
        let (mut salt, mut nonce) = ([0; SALT], [0; NONCE]);
        random(&mut salt);
        random(&mut nonce);
        let key = new_key();
        let mut head = [&MAGIC[..], &turns.to_le_bytes(), &salt].concat();
        let lock = seal(&*stretch(password, &salt, turns)?, &nonce, &head, &key.0)?;
        head.extend(nonce);
        head.extend(lock);
        Some(Safe { key, head })
    }
    pub fn looks(data: &[u8]) -> bool {
        data.len() >= HEAD + NONCE + TAG && data.starts_with(MAGIC) && (100_000..=50_000_000).contains(&Safe::turns(data))
    }
    fn turns(data: &[u8]) -> u32 {
        u32::from_le_bytes(fixed(&data[8..12]))
    }
    /// Demora de propósito: chame fora da janela.
    pub fn open(data: &[u8], password: &str) -> Result<(Safe, Secret), Oops> {
        if !Safe::looks(data) {
            return Err(Oops::Broken);
        }
        let salt = 12..12 + SALT;
        let lock = salt.end + NONCE;
        let k = stretch(password, &data[salt.clone()], Safe::turns(data)).ok_or(Oops::Broken)?;
        let raw = unseal(&k, &fixed(&data[salt.end..lock]), &data[..salt.end], &data[lock..HEAD]).ok_or(Oops::Wrong)?;
        Safe::open_with(data, &raw.0)
    }
    /// Com a chave de dentro na mão, como faz o Windows Hello.
    pub fn open_with(data: &[u8], raw: &[u8]) -> Result<(Safe, Secret), Oops> {
        if !Safe::looks(data) || raw.len() != 32 {
            return Err(Oops::Broken);
        }
        let mut key = Box::new(Zeroed([0; 32]));
        key.0.copy_from_slice(raw);
        let mut text = unseal(&key, &fixed(&data[HEAD..HEAD + NONCE]), &data[..HEAD], &data[HEAD + NONCE..]).ok_or(Oops::Broken)?;
        let n = text.0.get(..4).map(|b| u32::from_le_bytes(fixed(b)) as usize).filter(|n| n + 4 <= text.0.len()).ok_or(Oops::Broken)?;
        let body = Secret(text.0[4..4 + n].to_vec());
        wipe(&mut text.0);
        Ok((Safe { key, head: data[..HEAD].to_vec() }, body))
    }
    /// O arquivo inteiro com este conteúdo. O número é sorteado de novo a cada vez.
    pub fn lock(&self, body: &[u8]) -> Option<Vec<u8>> {
        let mut text = Secret(Vec::with_capacity((body.len() + 4).div_ceil(PAD) * PAD));
        text.0.extend((body.len() as u32).to_le_bytes());
        text.0.extend(body);
        text.0.resize((body.len() + 4).div_ceil(PAD) * PAD, 0);
        let mut nonce = [0; NONCE];
        random(&mut nonce);
        let end = seal(&self.key, &nonce, &self.head, &text.0)?;
        Some([&self.head[..], &nonce, &end].concat())
    }
}

/// A cópia de antes da última mudança.
pub fn before(p: &Path) -> PathBuf {
    p.with_extension("antes")
}
pub fn read(p: &Path) -> Result<Vec<u8>, Oops> {
    let ok = std::fs::metadata(p).map_err(|_| Oops::Disk)?;
    if !ok.is_file() || ok.len() > MOST {
        return Err(Oops::Broken);
    }
    std::fs::read(p).map_err(|_| Oops::Disk)
}
fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain([0]).collect()
}
/// Troca o arquivo de uma vez só: quem lê vê o velho ou o novo, nunca a metade.
pub fn write(p: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let new = p.with_extension("novo");
    let mut f = std::fs::File::create(&new)?;
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    if std::fs::read(&new)? != data {
        return Err(std::io::Error::other("o disco não guardou o que foi escrito"));
    }
    let (a, b) = (wide(&new), wide(p));
    unsafe { MoveFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) }.map_err(std::io::Error::from)
}
impl Safe {
    /// Grava, deixando ao lado o cofre como estava antes. Só troca o que se consegue abrir de novo.
    pub fn save(&self, p: &Path, body: &[u8]) -> Result<(), Oops> {
        let data = self.lock(body).ok_or(Oops::Broken)?;
        if Safe::open_with(&data, &self.key.0)?.1 .0 != body {
            return Err(Oops::Broken);
        }
        if let Ok(old) = read(p) {
            if Safe::looks(&old) {
                write(&before(p), &old).map_err(|_| Oops::Disk)?;
            }
        }
        write(p, &data).map_err(|_| Oops::Disk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
    }
    /// Uma chave tirada de texto, para os testes.
    fn key(s: &str) -> Key {
        Box::new(Zeroed(fixed(&hex(s))))
    }
    #[test]
    fn bate_com_os_valores_publicados() {
        // PBKDF2-HMAC-SHA512 conhecidos: "password"/"salt", com 1, 2 e 4096 voltas.
        for (n, want) in [(1, "867f70cf1ade02cff3752599a3a53dc4af34c7a669815ae5d513554e1c8cf252"), (2, "e1d9c16aa681708a45f5c7c4e215ceb66e011a2e9f0040713f18aefdb866d53c"), (4096, "d197b1b33db0143e018b12f3d1d1479e6cdebdcc97c5c0f87f6902e072f457b5")] {
            assert_eq!(stretch("password", b"salt", n).unwrap().0.to_vec(), hex(want));
        }
        // AES-256-GCM: casos 13, 14 e 16 da especificação do GCM.
        let zero = key(&"00".repeat(32));
        assert_eq!(seal(&zero, &[0; 12], &[], &[]).unwrap(), hex("530f8afbc74536b9a963b4f1c4cb738b"));
        assert_eq!(seal(&zero, &[0; 12], &[], &[0; 16]).unwrap(), hex("cea7403d4d606b6e074ec5d3baf39d18d0d1c8a799996bf0265b98b5d48ab919"));
        let k = key("feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308");
        let (text, also) = (hex("d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39"), hex("feedfacedeadbeeffeedfacedeadbeefabaddad2"));
        let nonce = fixed(&hex("cafebabefacedbaddecaf888"));
        let c = seal(&k, &nonce, &also, &text).unwrap();
        assert_eq!(c, hex("522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f66276fc6ece0f4e1768cddf8853bb2d551b"));
        assert_eq!(unseal(&k, &nonce, &also, &c).unwrap().0, text);
    }
    #[test]
    fn so_abre_com_a_senha_e_inteiro() {
        let s = Safe::with("Cavalo de açaí", 100_000).unwrap();
        let body = "segredo é segredo".as_bytes();
        let data = s.lock(body).unwrap();
        assert!(!data.windows(7).any(|w| w == b"segredo"));
        assert_eq!(Safe::open(&data, "Cavalo de açaí").map(|x| x.1 .0.clone()).ok().unwrap(), body);
        // O mesmo texto com os acentos separados das letras.
        assert!(Safe::open(&data, "Cavalo de ac\u{327}ai\u{301}").is_ok());
        for p in ["", "cavalo de açaí", "Cavalo de açaí "] {
            assert_eq!(Safe::open(&data, p).err(), Some(Oops::Wrong), "{p}");
        }
        // Um bit trocado em qualquer lugar, e o cofre não abre. Com a chave na mão, para ser rápido.
        for i in 0..data.len() {
            let mut d = data.clone();
            d[i] ^= 1;
            assert!(Safe::open_with(&d, &s.key.0).is_err(), "byte {i}");
        }
        for n in [0, 7, HEAD, HEAD + NONCE + TAG - 1, data.len() - 1] {
            assert!(Safe::open_with(&data[..n], &s.key.0).is_err());
        }
        // O mesmo conteúdo nunca vira o mesmo arquivo, e o tamanho pouco diz.
        assert_ne!(s.lock(body).unwrap(), data);
        assert_eq!(s.lock(b"").unwrap().len(), data.len());
        assert_eq!(s.lock(&[7; PAD]).unwrap().len(), data.len() + PAD);
        // Senha nova é cofre novo: a chave antiga não serve mais.
        assert!(Safe::open_with(&Safe::with("outra", 100_000).unwrap().lock(body).unwrap(), &s.key.0).is_err());
    }
    #[test]
    fn grava_e_guarda_o_anterior() {
        let d = std::env::temp_dir().join(format!("smooth-pass-{}", std::process::id()));
        let p = d.join("cofre.smooth");
        let s = Safe::with("x", 100_000).unwrap();
        s.save(&p, b"um").unwrap();
        assert!(!before(&p).exists());
        s.save(&p, b"dois").unwrap();
        let get = |p: &Path| Safe::open_with(&read(p).unwrap(), &s.key.0).map(|x| x.1 .0.clone()).ok().unwrap();
        assert_eq!((get(&p), get(&before(&p))), (b"dois".to_vec(), b"um".to_vec()));
        assert!(!p.with_extension("novo").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
