//! Abrir junto com o Windows: só quando a pessoa liga, e só para ela.
use windows::core::*;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// O que o Windows passa ao abrir sozinho: a janela fica escondida.
pub const QUIET: &str = "--fundo";

pub fn on(name: &str) -> bool {
    let mut n = 0u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, &HSTRING::from(name), RRF_RT_REG_SZ, None, None, Some(&mut n)) == ERROR_SUCCESS }
}
/// Nos testes não muda nada.
pub fn set(name: &str, yes: bool) -> bool {
    if cfg!(debug_assertions) {
        return true;
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    let v: Vec<u16> = format!("\"{}\" {QUIET}", exe.display()).encode_utf16().chain([0]).collect();
    let name = HSTRING::from(name);
    let r = unsafe { if yes { RegSetKeyValueW(HKEY_CURRENT_USER, RUN, &name, REG_SZ.0, Some(v.as_ptr() as _), v.len() as u32 * 2) } else { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, &name) } };
    r == ERROR_SUCCESS
}
