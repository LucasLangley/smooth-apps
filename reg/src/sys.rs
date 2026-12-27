//! O que se pede ao Windows fora do Registro: ser administrador, a hora, o que veio na linha de comando.
use crate::store::Key;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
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
pub fn elevate(h: HWND, arg: &str) -> bool {
    let Ok(me) = std::env::current_exe() else { return false };
    if cfg!(debug_assertions) {
        return false;
    }
    unsafe { ShellExecuteW(Some(h), w!("runas"), &HSTRING::from(me.as_path()), &HSTRING::from(quote(arg)), None, SW_SHOWNORMAL).0 as isize > 32 }
}

#[derive(Debug, PartialEq)]
pub enum Start {
    Key(Key),
    File(PathBuf),
    Nothing,
}
/// O que veio na linha de comando. Um caminho sem aspas chega em pedaços.
pub fn start(args: &[String]) -> Start {
    let s = args.join(" ");
    if s.trim().is_empty() {
        return Start::Nothing;
    }
    match Key::parse(&s) {
        Some(k) => Start::Key(k),
        None => Start::File(PathBuf::from(s.trim())),
    }
}
/// Um nome de arquivo novo, com a hora e a chave.
pub fn copy_name(dir: &Path, key: &Key) -> PathBuf {
    let t = unsafe { GetLocalTime() };
    let name: String = key.name().chars().filter(|c| smooth_base::ops::allowed(*c)).take(60).collect();
    let stem = format!("{:04}-{:02}-{:02} {:02}-{:02}-{:02} {}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, name.trim_end_matches(['.', ' ']));
    smooth_base::ops::free(dir, &stem, ".reg")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn argumentos() {
        assert_eq!(quote("HKEY_CURRENT_USER\\Meu Programa"), "\"HKEY_CURRENT_USER\\Meu Programa\"");
        assert_eq!(quote("a\\"), "\"a\\\\\"");
        assert_eq!(quote("a \"b\\\" c"), "\"a \\\"b\\\\\\\" c\"");
        let s = |v: &[&str]| start(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(s(&[]), Start::Nothing);
        assert_eq!(s(&["HKCU\\Control", "Panel"]), Start::Key(Key::parse("HKCU\\Control Panel").unwrap()));
        assert_eq!(s(&["C:\\Meus arquivos\\a.reg"]), Start::File("C:\\Meus arquivos\\a.reg".into()));
    }
}
