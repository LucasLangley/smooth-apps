//! Ser administrador: saber se já é, e abrir outra janela que seja.
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub fn elevated() -> bool {
    unsafe {
        let mut t = HANDLE::default();
        if cfg!(debug_assertions) || OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).is_err() {
            return false;
        }
        let mut e = TOKEN_ELEVATION::default();
        let mut n = 0;
        let ok = GetTokenInformation(t, TokenElevation, Some(&mut e as *mut _ as _), size_of::<TOKEN_ELEVATION>() as u32, &mut n).is_ok();
        let _ = CloseHandle(t);
        ok && e.TokenIsElevated != 0
    }
}
/// Um argumento que chega inteiro do outro lado, com espaços, aspas e barras no fim.
fn quote(s: &str) -> String {
    let (mut o, mut bars) = (String::from("\""), 0);
    for c in s.chars() {
        match c {
            '\\' => bars += 1,
            '"' => {
                o.push_str(&"\\".repeat(bars + 1));
                bars = 0;
            }
            _ => bars = 0,
        }
        o.push(c);
    }
    o + &"\\".repeat(bars) + "\""
}
/// Abre outra janela como administrador, no mesmo lugar; quem pergunta é o Windows. Diz se a pessoa aceitou.
pub fn elevate(h: HWND, args: &[&str]) -> bool {
    let Ok(me) = std::env::current_exe() else { return false };
    if cfg!(debug_assertions) {
        return false;
    }
    unsafe { ShellExecuteW(Some(h), w!("runas"), &HSTRING::from(me.as_path()), &HSTRING::from(args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ")), None, SW_SHOWNORMAL).0 as isize > 32 }
}
/// Abre uma página do próprio Windows.
pub fn open(what: PCWSTR) {
    if !cfg!(debug_assertions) {
        unsafe { ShellExecuteW(None, w!("open"), what, None, None, SW_SHOWNORMAL) };
    }
}
