//! Conferir um arquivo: os códigos que só ele tem e quem o assinou.
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::Security::WinTrust::*;

pub const NAMES: [&str; 3] = ["SHA-256", "SHA-1", "MD5"];

/// Os três de uma vez, lendo o arquivo uma vez só. `at` recebe quantos milésimos já foram.
pub fn sums(p: &Path, at: &AtomicU32, stop: &AtomicBool) -> std::io::Result<Option<[String; 3]>> {
    let mut f = std::fs::File::open(p)?;
    let all = f.metadata()?.len().max(1);
    let bad = |_| std::io::Error::other("bcrypt");
    unsafe {
        let mut h = [BCRYPT_HASH_HANDLE::default(); 3];
        for (h, a) in h.iter_mut().zip([BCRYPT_SHA256_ALG_HANDLE, BCRYPT_SHA1_ALG_HANDLE, BCRYPT_MD5_ALG_HANDLE]) {
            BCryptCreateHash(a, h, None, None, 0).ok().map_err(bad)?;
        }
        let mut b = vec![0u8; 1 << 20];
        let mut done = 0u64;
        let mut r = Ok(true);
        loop {
            if stop.load(Relaxed) {
                r = Ok(false);
                break;
            }
            match f.read(&mut b) {
                Ok(0) => break,
                Ok(n) => {
                    // Cada código é uma conta independente das outras.
                    std::thread::scope(|s| {
                        for x in &h {
                            let (x, b) = (x.0 as usize, &b[..n]);
                            s.spawn(move || BCryptHashData(BCRYPT_HASH_HANDLE(x as _), b, 0));
                        }
                    });
                    done += n as u64;
                    at.store((done * 1000 / all) as u32, Relaxed);
                }
                Err(e) => {
                    r = Err(e);
                    break;
                }
            }
        }
        let mut out = [32, 20, 16].map(|n| vec![0u8; n]);
        for (h, o) in h.iter().zip(&mut out) {
            let _ = BCryptFinishHash(*h, o, 0);
            let _ = BCryptDestroyHash(*h);
        }
        Ok(r?.then(|| out.map(|o| o.iter().map(|b| format!("{b:02x}")).collect())))
    }
}
/// Compara com o que a pessoa colou, que pode vir com espaços, maiúsculas ou o nome do arquivo.
pub fn matches(sums: &[String; 3], pasted: &str) -> Option<Option<usize>> {
    let all = pasted.to_lowercase();
    let mut any = false;
    for w in all.split(|c: char| !c.is_ascii_hexdigit()).filter(|w| [64, 40, 32].contains(&w.len())) {
        any = true;
        if let Some(i) = sums.iter().position(|s| s == w) {
            return Some(Some(i));
        }
    }
    // Há quem escreva o código em pares: "AB CD EF".
    let joined: String = all.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if let Some(i) = sums.iter().position(|s| *s == joined) {
        return Some(Some(i));
    }
    (any || [64, 40, 32].contains(&joined.len())).then_some(None)
}
#[derive(Clone, Debug, PartialEq)]
pub enum Seal {
    None,
    Good(String),
    /// Foi assinado, mas mudou depois ou o Windows não confia em quem assinou.
    Bad(String),
}
pub fn seal(p: &Path) -> Seal {
    unsafe {
        let file = HSTRING::from(p.as_os_str());
        let mut i = WINTRUST_FILE_INFO { cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32, pcwszFilePath: PCWSTR(file.as_ptr()), ..Default::default() };
        // Sem perguntar nada na internet: só o que este computador já sabe.
        let mut d = WINTRUST_DATA { cbStruct: size_of::<WINTRUST_DATA>() as u32, dwUIChoice: WTD_UI_NONE, fdwRevocationChecks: WTD_REVOKE_NONE, dwUnionChoice: WTD_CHOICE_FILE, Anonymous: WINTRUST_DATA_0 { pFile: &mut i }, dwStateAction: WTD_STATEACTION_VERIFY, dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL, ..Default::default() };
        let mut id = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let r = WinVerifyTrust(HWND(INVALID_HANDLE_VALUE.0), &mut id, &mut d as *mut _ as _);
        let mut who = String::new();
        let data = WTHelperProvDataFromStateData(d.hWVTStateData);
        if !data.is_null() {
            let s = WTHelperGetProvSignerFromChain(data, 0, false, 0);
            if !s.is_null() && (*s).csCertChain > 0 {
                let c = (*(*s).pasCertChain).pCert;
                let n = CertGetNameStringW(c, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, None);
                let mut b = vec![0u16; n as usize];
                CertGetNameStringW(c, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut b));
                who = String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]);
            }
        }
        d.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(HWND(INVALID_HANDLE_VALUE.0), &mut id, &mut d as *mut _ as _);
        match HRESULT(r) {
            HRESULT(0) => Seal::Good(who),
            // Os do Windows são assinados num catálogo à parte, e aqui parecem sem assinatura.
            TRUST_E_NOSIGNATURE | TRUST_E_SUBJECT_FORM_UNKNOWN | TRUST_E_PROVIDER_UNKNOWN => Seal::None,
            _ => Seal::Bad(who),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn codigos_conhecidos() {
        let p = std::env::temp_dir().join(format!("smooth-info-hash-{}", std::process::id()));
        std::fs::write(&p, "abc").unwrap();
        let (at, stop) = (AtomicU32::new(0), AtomicBool::new(false));
        let s = sums(&p, &at, &stop).unwrap().unwrap();
        assert_eq!(s, ["ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", "a9993e364706816aba3e25717850c26c9cd0d89d", "900150983cd24fb0d6963f7d28e17f72"]);
        assert_eq!(at.load(Relaxed), 1000);
        assert_eq!(matches(&s, "A9993E364706816ABA3E25717850C26C9CD0D89D  abc.txt"), Some(Some(1)));
        assert_eq!(matches(&s, "90 01 50 98 3c d2 4f b0 d6 96 3f 7d 28 e1 7f 72"), Some(Some(2)));
        assert_eq!(matches(&s, &"0".repeat(64)), Some(None));
        assert_eq!((matches(&s, "oi"), matches(&s, "")), (None, None));
        assert_eq!(seal(&p), Seal::None);
        stop.store(true, Relaxed);
        assert_eq!(sums(&p, &at, &stop).unwrap(), None);
        std::fs::remove_file(p).unwrap();
        assert!(sums(Path::new("C:\\nao existe"), &at, &AtomicBool::new(false)).is_err());
    }
}
