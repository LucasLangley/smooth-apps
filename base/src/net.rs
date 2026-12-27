//! Buscar um arquivo na internet, sempre por HTTPS. Usam o atualizador e as capas do tocador.
use crate::tr;
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::{ERROR_FILE_TOO_LARGE, E_FAIL, E_INVALIDARG};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::*;

struct Handle(*mut c_void);
impl Handle {
    fn new(p: *mut c_void) -> Result<Handle> {
        if p.is_null() { Err(Error::from_thread()) } else { Ok(Handle(p)) }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}
/// Uma sessão só para o programa todo: cada uma custa memória, e a mesma aproveita a ligação já feita.
fn session() -> Result<*mut c_void> {
    static ONE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    if let Some(s) = ONE.get() {
        return Ok(*s as _);
    }
    let s = unsafe {
        let s = Handle::new(WinHttpOpen(w!("Smooth Apps"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        WinHttpSetTimeouts(s.0, 8000, 8000, 8000, 20000)?;
        s
    };
    // Se duas linhas chegaram juntas, a que sobrou se fecha sozinha.
    if ONE.set(s.0 as usize).is_ok() {
        std::mem::forget(s);
    }
    ONE.get().map(|s| *s as _).ok_or(E_FAIL.into())
}

/// Até `limit` bytes; mais do que isso é erro. `so_far` ouve quantos já vieram e diz se continua.
pub fn fetch(url: &str, limit: usize, mut so_far: impl FnMut(usize) -> bool) -> Result<Vec<u8>> {
    let Some(rest) = url.strip_prefix("https://") else { return Err(E_INVALIDARG.into()) };
    let rest = rest.split('#').next().unwrap_or(rest);
    let (host, path) = rest.find('/').map_or((rest, "/"), |i| rest.split_at(i));
    // Só endereços comuns: sem porta nem nome de usuário.
    if host.is_empty() || host.contains([':', '@', '?']) {
        return Err(E_INVALIDARG.into());
    }
    unsafe {
        let c = Handle::new(WinHttpConnect(session()?, &HSTRING::from(host), 443, 0))?;
        // O padrão do Windows não deixa um endereço seguro mandar para um que não é.
        let r = Handle::new(WinHttpOpenRequest(c.0, w!("GET"), &HSTRING::from(path), None, None, std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        WinHttpSendRequest(r.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut())?;
        let (mut code, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut code as *mut _ as _), &mut n, std::ptr::null_mut())?;
        if code != 200 {
            return Err(Error::new(HRESULT(0x8019_0000u32 as i32 | code as i32), tr!("o servidor respondeu {}", code)));
        }
        let (mut out, mut b) = (vec![], vec![0u8; 1 << 16]);
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, b.as_mut_ptr() as _, b.len() as u32, &mut n)?;
            if n == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&b[..n as usize]);
            if out.len() > limit {
                return Err(ERROR_FILE_TOO_LARGE.into());
            }
            if !so_far(out.len()) {
                return Err(windows::Win32::Foundation::ERROR_CANCELLED.into());
            }
        }
    }
}
pub fn sha256(b: &[u8]) -> Option<String> {
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, b, &mut out) }.is_ok().then(|| out.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resumo_conhecido() {
        assert_eq!(sha256(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
    #[test]
    fn so_enderecos_seguros() {
        for u in ["http://exemplo.com/a", "https://", "https://a@b.com/", "https://a:8080/x", "file:///c:/a"] {
            assert!(fetch(u, 10, |_| true).is_err(), "{u}");
        }
    }
}
