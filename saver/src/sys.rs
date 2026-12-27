//! O que o Windows guarda sobre a proteção de tela. A versão de teste só finge.
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::GetShortPathNameW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const KEY: PCWSTR = w!("Control Panel\\Desktop");
const NAME: PCWSTR = w!("SCRNSAVE.EXE");

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Now {
    None,
    Ours,
    /// A pessoa usa outra; trocar é escolha dela.
    Other,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub now: Now,
    pub minutes: u32,
    pub ask: bool,
}
fn text() -> String {
    let (mut b, mut n) = ([0u16; 520], 1040u32);
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, KEY, NAME, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)) };
    if r.is_err() { String::new() } else { String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]) }
}
/// O Windows monta a linha de comando sem aspas; o nome curto não tem espaço para se confundir.
fn short(p: &Path) -> String {
    let mut b = [0u16; 520];
    let n = unsafe { GetShortPathNameW(&HSTRING::from(p.as_os_str()), Some(&mut b)) } as usize;
    if n == 0 || n > b.len() { p.display().to_string() } else { String::from_utf16_lossy(&b[..n]) }
}
fn same(a: &str, exe: &Path) -> bool {
    a.eq_ignore_ascii_case(&exe.display().to_string()) || a.eq_ignore_ascii_case(&short(exe))
}
fn get(what: SYSTEM_PARAMETERS_INFO_ACTION) -> u32 {
    let mut v = 0u32;
    let _ = unsafe { SystemParametersInfoW(what, 0, Some(&mut v as *mut _ as _), Default::default()) };
    v
}
fn set(what: SYSTEM_PARAMETERS_INFO_ACTION, v: u32) -> bool {
    unsafe { SystemParametersInfoW(what, v, None, SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) }.is_ok()
}
pub fn read() -> State {
    if cfg!(debug_assertions) {
        return State { now: Now::None, minutes: 5, ask: true };
    }
    let on = get(SPI_GETSCREENSAVEACTIVE) != 0;
    let (t, exe) = (text(), std::env::current_exe().unwrap_or_default());
    State { now: if !on || t.is_empty() { Now::None } else if same(&t, &exe) { Now::Ours } else { Now::Other }, minutes: (get(SPI_GETSCREENSAVETIMEOUT) / 60).max(1), ask: get(SPI_GETSCREENSAVESECURE) != 0 }
}
pub fn turn(on: bool) -> bool {
    if cfg!(debug_assertions) {
        return true;
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    unsafe {
        let r = if on {
            let v: Vec<u16> = short(&exe).encode_utf16().chain([0]).collect();
            RegSetKeyValueW(HKEY_CURRENT_USER, KEY, NAME, REG_SZ.0, Some(v.as_ptr() as _), v.len() as u32 * 2)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, NAME)
        };
        (r == ERROR_SUCCESS || !on && r == ERROR_FILE_NOT_FOUND) && set(SPI_SETSCREENSAVEACTIVE, on as u32)
    }
}
pub fn minutes(n: u32) -> bool {
    cfg!(debug_assertions) || set(SPI_SETSCREENSAVETIMEOUT, n * 60)
}
pub fn ask(on: bool) -> bool {
    cfg!(debug_assertions) || set(SPI_SETSCREENSAVESECURE, on as u32)
}
