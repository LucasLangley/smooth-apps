//! O lado do Windows: o layout, a janela da frente e mandar as teclas. Na versão de teste nenhuma
//! tecla é mandada nem lida.
use crate::board::{self, Scan, Shape};
use crate::hold::Stroke;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::{GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SLOCALIZEDLANGUAGENAME};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TEST: bool = cfg!(debug_assertions);

/// Um sinal de uma tecla, e se ele espera a próxima letra, como ´ ~ ^.
#[derive(Clone, Debug, PartialEq)]
pub struct Sign {
    pub text: String,
    pub dead: bool,
}
#[derive(Clone, Copy, Default, PartialEq)]
pub struct State {
    pub shift: bool,
    pub gr: bool,
    pub caps: bool,
}

pub fn vk(s: Scan, l: HKL) -> u16 {
    unsafe { MapVirtualKeyExW(s as u32, MAPVK_VSC_TO_VK_EX, Some(l)) as u16 }
}
pub fn sign(s: Scan, l: HKL, st: State) -> Option<Sign> {
    let k = vk(s, l);
    if k == 0 {
        return None;
    }
    let mut keys = [0u8; 256];
    for (on, k) in [(st.shift, VK_SHIFT), (st.gr, VK_CONTROL), (st.gr, VK_MENU)] {
        keys[k.0 as usize] = if on { 0x80 } else { 0 };
    }
    keys[VK_CAPITAL.0 as usize] = st.caps as u8;
    let mut b = [0u16; 8];
    // O 4 pede que nada mude: sem ele, perguntar por um acento o deixaria esperando a próxima letra.
    let n = unsafe { ToUnicodeEx(k as u32, s as u32 & 0xff, &keys, &mut b, 4, Some(l)) };
    let text = String::from_utf16_lossy(&b[..if n < 0 { 1 } else { n as usize }]);
    (!text.is_empty() && !text.chars().any(|c| c.is_control() || c.is_whitespace())).then_some(Sign { text, dead: n < 0 })
}
pub fn shape(l: HKL) -> Shape {
    if let Some(n) = std::env::var("SMOOTH_KEYS_FORMA").ok().filter(|_| TEST) {
        return match n.as_str() {
            "ansi" => Shape::Ansi,
            "iso" => Shape::Iso,
            _ => Shape::Abnt,
        };
    }
    let one = |s, shift| sign(s, l, State { shift, ..Default::default() }).map(|x| x.text);
    board::shape(|s| Some(one(s, false)? + &one(s, true).unwrap_or_default()))
}
/// Se o Alt direito dá outros sinais neste layout.
pub fn has_gr(l: HKL) -> bool {
    (0x02..0x36).any(|s| sign(s, l, State { gr: true, ..Default::default() }).is_some())
}
/// A língua do layout, na língua da pessoa.
pub fn tongue(l: HKL) -> String {
    let (mut tag, mut b) = ([0u16; 85], [0u16; 120]);
    let n = unsafe {
        LCIDToLocaleName(l.0 as usize as u32 & 0xffff, Some(&mut tag), 0);
        GetLocaleInfoEx(PCWSTR(tag.as_ptr()), LOCALE_SLOCALIZEDLANGUAGENAME, Some(&mut b))
    };
    let s = String::from_utf16_lossy(&b[..(n - 1).max(0) as usize]);
    let mut c = s.chars();
    c.next().into_iter().flat_map(char::to_uppercase).chain(c).collect()
}

/// A janela da frente, se não é a nossa.
pub fn front(me: HWND) -> Option<HWND> {
    Some(unsafe { GetForegroundWindow() }).filter(|h| !h.is_invalid() && *h != me)
}
/// O layout em que se escreve na janela da frente.
pub fn layout(of: Option<HWND>) -> Option<HKL> {
    let t = of.filter(|_| !TEST).map_or(0, |h| unsafe { GetWindowThreadProcessId(h, None) });
    // Janelas de console não dizem o seu.
    Some(unsafe { GetKeyboardLayout(t) }).filter(|l| !l.is_invalid())
}
/// Só para acender a tecla na tela: nada é guardado.
pub fn held(k: u16) -> bool {
    !TEST && unsafe { GetAsyncKeyState(k as i32) } < 0
}
pub fn caps() -> bool {
    !TEST && unsafe { GetKeyState(VK_CAPITAL.0 as i32) } & 1 != 0
}
fn input(k: &Stroke) -> INPUT {
    let mut f = KEYEVENTF_SCANCODE;
    if k.scan & 0xff00 == 0xe000 {
        f |= KEYEVENTF_EXTENDEDKEY;
    }
    if k.up {
        f |= KEYEVENTF_KEYUP;
    }
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wScan: k.scan & 0xff, dwFlags: f, ..Default::default() } } }
}
/// Manda para a janela da frente. Se ela for a nossa, o foco volta antes para `last`.
pub fn send(me: HWND, last: HWND, v: &[Stroke]) {
    if TEST || v.is_empty() {
        return;
    }
    unsafe {
        if front(me).is_none() && back(last) {
            for _ in 0..40 {
                if GetForegroundWindow() == last {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        let v: Vec<INPUT> = v.iter().map(input).collect();
        SendInput(&v, size_of::<INPUT>() as i32);
    }
}
pub fn back(last: HWND) -> bool {
    !TEST && unsafe { IsWindow(Some(last)).as_bool() && SetForegroundWindow(last).as_bool() }
}

static BASE: AtomicIsize = AtomicIsize::new(0);
const TABLET_ASKS: u32 = 0x02cc;
/// Fica na frente do procedimento da janela comum, só para o que muda num teclado.
unsafe extern "system" fn calm(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            // Com o dedo, segurar é repetir a tecla, e não o botão direito.
            TABLET_ASKS => return LRESULT(1),
            // Uma janela que nunca ganha o foco só andaria ao soltar o mouse.
            WM_MOVING | WM_SIZING => {
                let r = &*(l.0 as *const RECT);
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_NOZORDER);
            }
            _ => {}
        }
        let base: WNDPROC = std::mem::transmute(BASE.load(Ordering::Relaxed));
        CallWindowProcW(base, h, m, w, l)
    }
}
/// Faz da janela um teclado: sempre na frente, e clicar nela não tira o foco de onde se escreve.
pub fn quiet(h: HWND) {
    unsafe {
        let own = WS_EX_NOACTIVATE | WS_EX_APPWINDOW;
        SetWindowLongPtrW(h, GWL_EXSTYLE, GetWindowLongPtrW(h, GWL_EXSTYLE) | own.0 as isize);
        BASE.store(SetWindowLongPtrW(h, GWLP_WNDPROC, calm as *const () as isize), Ordering::Relaxed);
    }
}
/// Aparece sem tomar o foco: onde estava da última vez, ou embaixo, no meio.
pub fn appear(h: HWND, at: Option<(i32, i32)>) {
    unsafe {
        // A cópia de teste não passa para a frente das janelas da pessoa.
        if !TEST {
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            let (w, tall) = (r.right - r.left, r.bottom - r.top);
            let seen = |p: &(i32, i32)| smooth_base::win::screens().iter().any(|(s, _)| p.0 + w / 2 > s.left && p.0 + w / 2 < s.right && p.1 >= s.top && p.1 + tall / 2 < s.bottom);
            let (x, y) = at.filter(seen).unwrap_or_else(|| {
                let (a, k) = smooth_base::win::work_area();
                (a.left + (a.right - a.left - w) / 2, a.bottom - tall - (12.0 * k) as i32)
            });
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
        }
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    }
}
/// O canto da janela, para a próxima vez.
pub fn corner(h: HWND) -> Option<(i32, i32)> {
    let mut r = RECT::default();
    let plain = !TEST && unsafe { !IsIconic(h).as_bool() && !IsZoomed(h).as_bool() && GetWindowRect(h, &mut r).is_ok() };
    plain.then_some((r.left, r.top))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tecla_vira_entrada() {
        let of = |scan, up| unsafe {
            let i = input(&Stroke { scan, up }).Anonymous.ki;
            (i.wVk.0, i.wScan, i.dwFlags)
        };
        assert_eq!(of(0x1e, false), (0, 0x1e, KEYEVENTF_SCANCODE));
        assert_eq!(of(0xe04b, true), (0, 0x4b, KEYEVENTF_SCANCODE | KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP));
    }
    /// Com o layout que este processo tiver: as contas não dependem de qual é.
    #[test]
    fn sinais_do_layout() {
        let l = layout(None).unwrap();
        let get = |s, st| sign(s, l, st);
        let up = State { shift: true, ..Default::default() };
        let letters = (0x10..0x33).filter(|s| get(*s, State::default()).is_some_and(|x| x.text.chars().all(char::is_alphabetic))).count();
        assert!(letters >= 20, "{letters}");
        assert_ne!(get(0x10, State::default()), get(0x10, up));
        // Perguntar duas vezes por um acento dá a mesma resposta.
        for s in 0x10..0x36 {
            assert_eq!(get(s, State::default()), get(s, State::default()));
        }
        assert_eq!(get(board::ENTER, State::default()), None);
        assert!(!tongue(l).is_empty());
    }
}
