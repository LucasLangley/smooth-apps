//! Abrir com o Windows Hello. O Windows cria um par de chaves preso a este computador e a esta
//! pessoa; a assinatura que ele dá para um número sorteado, sempre a mesma, vira a chave que abre a
//! do cofre. O arquivo ao lado do cofre só guarda a chave cifrada: levado embora, não serve de nada.
//!
//! "SMOOTHH1" | número a assinar 32 | número 12 | chave cifrada 32+16
use crate::safe::{self, random, seal, unseal, Key, Secret, Zeroed};
use std::path::{Path, PathBuf};
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_HMAC_SHA256_ALG_HANDLE};

const MAGIC: &[u8; 8] = b"SMOOTHH1";
const LONG: usize = 8 + 32 + 12 + 48;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum No {
    /// Fechou o pedido, ou preferiu a senha.
    Left,
    /// Este computador não tem, ou não está configurado.
    Missing,
    /// Respondeu, mas a chave não abre mais: o Windows Hello foi refeito.
    Stale,
}

pub fn file(vault: &Path) -> PathBuf {
    vault.with_extension("hello")
}
/// Traz para a frente o pedido do Windows, que às vezes abre atrás. Só procura por alguns segundos.
#[cfg(not(debug_assertions))]
fn lift() {
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow};
    std::thread::spawn(|| {
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if let Ok(h) = unsafe { FindWindowW(w!("Credential Dialog Xaml Host"), None) } {
                unsafe {
                    let _ = SetForegroundWindow(h);
                }
                return;
            }
        }
    });
}
#[cfg(not(debug_assertions))]
pub fn ready() -> bool {
    windows::Security::Credentials::KeyCredentialManager::IsSupportedAsync().and_then(|a| a.join()).unwrap_or(false)
}
#[cfg(not(debug_assertions))]
fn sign(what: &[u8], fresh: bool) -> Result<Secret, No> {
    use windows::core::Interface;
    use windows::Security::Credentials::*;
    use windows::Storage::Streams::{Buffer, IBuffer};
    use windows::Win32::System::WinRT::IBufferByteAccess;
    let why = |s: KeyCredentialStatus| match s {
        KeyCredentialStatus::Success => None,
        KeyCredentialStatus::UserCanceled | KeyCredentialStatus::UserPrefersPassword => Some(No::Left),
        KeyCredentialStatus::NotFound => Some(No::Stale),
        _ => Some(No::Missing),
    };
    let bytes = |b: &IBuffer| -> windows::core::Result<&mut [u8]> { unsafe { Ok(std::slice::from_raw_parts_mut(b.cast::<IBufferByteAccess>()?.Buffer()?, b.Length()? as usize)) } };
    let go = || -> windows::core::Result<Result<Secret, No>> {
        lift();
        let name = windows::core::h!("Smooth Pass");
        let r = if fresh { KeyCredentialManager::RequestCreateAsync(name, KeyCredentialCreationOption::ReplaceExisting)?.join()? } else { KeyCredentialManager::OpenAsync(name)?.join()? };
        if let Some(n) = why(r.Status()?) {
            return Ok(Err(n));
        }
        let b: IBuffer = Buffer::Create(what.len() as u32)?.cast()?;
        b.SetLength(what.len() as u32)?;
        bytes(&b)?.copy_from_slice(what);
        lift();
        let r = r.Credential()?.RequestSignAsync(&b)?.join()?;
        if let Some(n) = why(r.Status()?) {
            return Ok(Err(n));
        }
        let b = r.Result()?;
        let s = bytes(&b)?;
        let o = Secret(s.to_vec());
        safe::wipe(s);
        Ok(if o.0.len() < 64 { Err(No::Missing) } else { Ok(o) })
    };
    go().unwrap_or(Err(No::Missing))
}
// Nas versões de teste ninguém é chamado a pôr o dedo: a assinatura é inventada.
#[cfg(debug_assertions)]
pub fn ready() -> bool {
    std::env::var("SMOOTH_PASS_HELLO").as_deref() != Ok("nao")
}
#[cfg(debug_assertions)]
fn sign(what: &[u8], _fresh: bool) -> Result<Secret, No> {
    std::thread::sleep(std::time::Duration::from_millis(200));
    match std::env::var("SMOOTH_PASS_HELLO").as_deref() {
        Ok("fecha") => Err(No::Left),
        Ok("outro") => Ok(Secret(vec![9; 256])),
        _ => Ok(Secret(what.iter().cycle().take(256).copied().collect())),
    }
}
fn key(signed: &Secret) -> Option<Key> {
    let mut k = Box::new(Zeroed([0; 32]));
    unsafe { BCryptHash(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(b"Smooth Pass Hello"), &signed.0, &mut k.0) }.is_ok().then_some(k)
}
/// Guarda a chave do cofre de um jeito que só o Windows Hello abre.
pub fn enroll(vault: &Path, inner: &Zeroed) -> Result<(), No> {
    let mut o = MAGIC.to_vec();
    let (mut what, mut nonce) = ([0u8; 32], [0u8; 12]);
    random(&mut what);
    random(&mut nonce);
    o.extend(what);
    let k = key(&sign(&what, true)?).ok_or(No::Missing)?;
    let lock = seal(&k, &nonce, &o, &inner.0).ok_or(No::Missing)?;
    o.extend(nonce);
    o.extend(lock);
    safe::write(&file(vault), &o).map_err(|_| No::Missing)
}
/// A chave do cofre, se a pessoa se identificar.
pub fn ask(vault: &Path) -> Result<Secret, No> {
    let d = safe::read(&file(vault)).map_err(|_| No::Missing)?;
    if d.len() != LONG || !d.starts_with(MAGIC) {
        return Err(No::Stale);
    }
    let k = key(&sign(&d[8..40], false)?).ok_or(No::Missing)?;
    unseal(&k, d[40..52].try_into().unwrap(), &d[..40], &d[52..]).ok_or(No::Stale)
}
pub fn forget(vault: &Path) {
    let _ = std::fs::remove_file(file(vault));
    #[cfg(not(debug_assertions))]
    std::thread::spawn(|| windows::Security::Credentials::KeyCredentialManager::DeleteAsync(windows::core::h!("Smooth Pass")).and_then(|a| a.join()));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guarda_e_devolve() {
        let d = std::env::temp_dir().join(format!("smooth-hello-{}", std::process::id()));
        let v = d.join("cofre.smooth");
        let k = safe::new_key();
        assert_eq!(ask(&v).err(), Some(No::Missing));
        enroll(&v, &k).unwrap();
        assert_eq!(ask(&v).unwrap().0, k.0);
        let mut b = std::fs::read(file(&v)).unwrap();
        assert!(!b.windows(8).any(|w| w == &k.0[..8]));
        for i in [0, 9, 45, 60, LONG - 1] {
            b[i] ^= 1;
            std::fs::write(file(&v), &b).unwrap();
            assert_eq!(ask(&v).err(), Some(No::Stale), "byte {i}");
            b[i] ^= 1;
        }
        forget(&v);
        assert!(!file(&v).exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
