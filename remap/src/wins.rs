//! As janelas dos outros programas: prender uma à frente, com um contorno, e soltar. Na versão de
//! teste nenhuma é lida nem mudada.
use crate::hook::{exe, TEST};
use smooth_shapes::color::Color;
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// As que prendemos. Fora do programa, para dar para soltar até quando ele quebra.
static ALL: Mutex<Vec<isize>> = Mutex::new(vec![]);

#[derive(Debug, PartialEq)]
pub enum Did {
    Pinned(String),
    Freed(String),
    /// Já ficava à frente sem a nossa ajuda.
    Already(String),
    /// Aberta como administrador, ou não é uma janela que se arruma.
    Refused,
}
fn all() -> std::sync::MutexGuard<'static, Vec<isize>> {
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}
fn words(n: i32, b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
fn title(h: HWND) -> String {
    let mut b = [0u16; 200];
    words(unsafe { GetWindowTextW(h, &mut b) }, &b)
}
/// Uma janela de programa: nada da área de trabalho nem da barra.
fn plain(h: HWND) -> bool {
    unsafe {
        let mut hid = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut hid as *mut _ as _, 4);
        let mut b = [0u16; 128];
        let class = words(GetClassNameW(h, &mut b), &b);
        IsWindowVisible(h).as_bool() && hid == 0 && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0 && !["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"].contains(&class.as_str())
    }
}
fn top(h: HWND, on: bool) -> bool {
    !TEST && unsafe { SetWindowPos(h, Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER) }.is_ok()
}
fn is_top(h: HWND) -> bool {
    unsafe { GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
}
/// O contorno é a borda que o próprio Windows desenha: anda e muda de tamanho junto com a janela.
fn outline(h: HWND, c: Option<Color>) {
    if TEST {
        return;
    }
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u32;
    let v = c.map_or(DWMWA_COLOR_DEFAULT, |c| q(c.b) << 16 | q(c.g) << 8 | q(c.r));
    let _ = unsafe { DwmSetWindowAttribute(h, DWMWA_BORDER_COLOR, &v as *const _ as _, 4) };
}
/// Prende a janela da frente, ou solta se já estava presa.
pub fn toggle(c: Color) -> Did {
    if TEST {
        return Did::Refused;
    }
    let h = unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT) };
    if h.is_invalid() || !plain(h) {
        return Did::Refused;
    }
    let (name, id) = (title(h), h.0 as isize);
    if all().contains(&id) {
        free(id);
        return Did::Freed(name);
    }
    if is_top(h) {
        return Did::Already(name);
    }
    if !top(h, true) || !is_top(h) {
        return Did::Refused;
    }
    outline(h, Some(c));
    all().push(id);
    Did::Pinned(name)
}
pub fn free(id: isize) {
    all().retain(|x| *x != id);
    let h = HWND(id as _);
    if !TEST && unsafe { IsWindow(Some(h)) }.as_bool() {
        top(h, false);
        outline(h, None);
    }
}
pub fn free_all() {
    let v = std::mem::take(&mut *all());
    v.into_iter().for_each(free);
}
/// As presas agora, com o título de cada uma. As que fecharam saem da lista.
pub fn pinned() -> Vec<(isize, String)> {
    if TEST {
        return if std::env::args().any(|a| a == "--presas") { vec![(1, "Receitas da semana".into()), (2, "Calculadora".into())] } else { vec![] };
    }
    let mut v = all();
    v.retain(|h| unsafe { IsWindow(Some(HWND(*h as _))) }.as_bool());
    v.iter().map(|h| (*h, title(HWND(*h as _)))).collect()
}
/// Os programas com janela aberta, para escolher em vez de escrever.
pub fn programs() -> Vec<String> {
    if TEST {
        return ["editor.exe", "jogo.exe", "navegador.exe"].map(String::from).to_vec();
    }
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        if plain(h) && unsafe { GetWindowTextLengthW(h) } > 0 {
            unsafe { (*(l.0 as *mut Vec<HWND>)).push(h) };
        }
        TRUE
    }
    let mut v: Vec<HWND> = vec![];
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut v as *mut _ as isize)) };
    let mut v: Vec<String> = v.into_iter().filter_map(exe).filter(|s| s != "applicationframehost.exe").collect();
    v.sort();
    v.dedup();
    v
}
