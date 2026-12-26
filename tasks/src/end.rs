//! O que mexe nos programas: fechar, encerrar, ir para a janela. Só acontece a pedido da pessoa.
use crate::group::vital;
use crate::read::Proc;
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    Ended,
    /// Já tinha saído, e o número dele pode ser de outro.
    Gone,
    Denied,
    Vital,
}

/// Nas versões de teste, só o programa de mentira pode ser tocado.
fn allowed(p: &Proc) -> bool {
    !cfg!(debug_assertions) || p.exe == "alvo.exe"
}

/// Encerra na hora, sem dar chance de salvar.
pub fn end(p: &Proc) -> Done {
    if vital(p) || !allowed(p) {
        return Done::Vital;
    }
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, p.pid) else {
            return if GetLastError() == ERROR_INVALID_PARAMETER { Done::Gone } else { Done::Denied };
        };
        let [mut born, mut a, mut b, mut c] = [FILETIME::default(); 4];
        let mut critical = BOOL(0);
        let r = if GetProcessTimes(h, &mut born, &mut a, &mut b, &mut c).is_err() || (born.dwHighDateTime as i64) << 32 | born.dwLowDateTime as i64 != p.born {
            Done::Gone
        } else if IsProcessCritical(h, &mut critical).is_err() || critical.as_bool() {
            Done::Vital
        } else if TerminateProcess(h, 1).is_ok() {
            Done::Ended
        } else {
            Done::Denied
        };
        let _ = CloseHandle(h);
        r
    }
}
/// Pede que feche, como o botão X: o programa ainda pode perguntar se quer salvar.
pub fn close(p: &Proc) {
    for w in p.windows.iter().filter(|_| allowed(p)) {
        unsafe {
            let _ = PostMessageW(Some(HWND(*w as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}
pub fn front(p: &Proc) {
    let Some(w) = p.windows.first().filter(|_| allowed(p)) else { return };
    let w = HWND(*w as _);
    unsafe {
        if IsIconic(w).as_bool() {
            let _ = ShowWindow(w, SW_RESTORE);
        }
        let _ = SetForegroundWindow(w);
    }
}
/// Abre a pasta do programa: no Smooth Files, se estiver ao lado, ou no Explorador com ele marcado.
pub fn reveal(p: &Path) {
    if cfg!(debug_assertions) {
        return;
    }
    let ours = std::env::current_exe().ok().map(|e| e.with_file_name("Smooth Files.exe")).filter(|e| e.is_file());
    if ours.is_some_and(|f| std::process::Command::new(f).arg(p).spawn().is_ok()) {
        return;
    }
    let arg = HSTRING::from(format!("/select,\"{}\"", p.display()));
    unsafe { ShellExecuteW(None, w!("open"), w!("explorer.exe"), &arg, None, SW_SHOWNORMAL) };
}

pub fn elevated() -> bool {
    unsafe {
        let mut t = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).is_err() {
            return false;
        }
        let mut e = TOKEN_ELEVATION::default();
        let mut n = 0;
        let ok = GetTokenInformation(t, TokenElevation, Some(&mut e as *mut _ as _), size_of::<TOKEN_ELEVATION>() as u32, &mut n).is_ok();
        let _ = CloseHandle(t);
        ok && e.TokenIsElevated != 0
    }
}
/// Abre outra janela como administrador; quem pergunta é o Windows. Diz se a pessoa aceitou.
pub fn elevate(h: HWND) -> bool {
    let Ok(me) = std::env::current_exe() else { return false };
    if cfg!(debug_assertions) {
        return false;
    }
    unsafe { ShellExecuteW(Some(h), w!("runas"), &HSTRING::from(me.as_path()), None, None, SW_SHOWNORMAL).0 as isize > 32 }
}
