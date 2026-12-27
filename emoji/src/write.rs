//! Achar onde se estava escrevendo, e escrever lá.
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A janela da frente, e onde pôr o painel: junto do cursor de texto quando o programa diz onde
/// ele está; senão, embaixo, no meio.
pub fn place(me: HWND, size: (f32, f32)) -> (HWND, (i32, i32)) {
    let (area, k) = smooth_base::win::work_area();
    let (w, h) = ((size.0 * k) as i32, (size.1 * k) as i32);
    let rest = (area.left + (area.right - area.left - w) / 2, area.bottom - h - (90.0 * k) as i32);
    unsafe {
        let to = GetForegroundWindow();
        if to.is_invalid() || to == me {
            return (HWND::default(), rest);
        }
        let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let known = GetGUIThreadInfo(GetWindowThreadProcessId(to, None), &mut g).is_ok() && !g.hwndCaret.is_invalid() && g.rcCaret != RECT::default();
        if !known {
            return (to, rest);
        }
        let (mut a, mut b) = (POINT { x: g.rcCaret.left, y: g.rcCaret.top }, POINT { x: g.rcCaret.left, y: g.rcCaret.bottom });
        let _ = ClientToScreen(g.hwndCaret, &mut a);
        let _ = ClientToScreen(g.hwndCaret, &mut b);
        let below = b.y + (10.0 * k) as i32;
        (to, (a.x - w / 4, if below + h < area.bottom { below } else { a.y - h - (10.0 * k) as i32 }))
    }
}

/// Um programa aberto por um atalho nem sempre recebe o teclado. O Windows só o entrega a quem
/// mexeu nele por último, então se solta uma tecla que não existe antes de pedir.
pub fn front(me: HWND) {
    if cfg!(debug_assertions) {
        return;
    }
    unsafe {
        if GetForegroundWindow() != me {
            let i = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: KEYEVENTF_KEYUP, ..Default::default() } } };
            SendInput(&[i], size_of::<INPUT>() as i32);
            let _ = SetForegroundWindow(me);
        }
    }
}

pub fn keys(s: &str) -> Vec<INPUT> {
    let one = |u: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wScan: u, dwFlags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { Default::default() }, ..Default::default() } },
    };
    // As duas metades de um emoji vão uma depois da outra, antes de soltar.
    let mut b = [0u16; 2];
    s.chars().flat_map(|c| { let u = c.encode_utf16(&mut b).to_vec(); u.iter().map(|x| one(*x, false)).chain(u.iter().map(|x| one(*x, true))).collect::<Vec<_>>() }).collect()
}
/// Volta para a janela de antes e escreve nela. `false` se não deu.
pub fn into(to: HWND, s: &str) -> bool {
    // As versões de teste não escrevem nas janelas da pessoa.
    if cfg!(debug_assertions) || to.is_invalid() {
        return false;
    }
    unsafe {
        if !IsWindow(Some(to)).as_bool() || !SetForegroundWindow(to).as_bool() {
            return false;
        }
        for _ in 0..60 {
            if GetForegroundWindow() == to {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if GetForegroundWindow() != to {
            return false;
        }
        // O campo ainda está retomando o foco.
        std::thread::sleep(std::time::Duration::from_millis(30));
        // Shift apertado mudaria o que alguns programas entendem.
        let shift = GetAsyncKeyState(VK_SHIFT.0 as i32) < 0;
        let lift = |up: bool| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_SHIFT, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, ..Default::default() } } };
        let mut v = keys(s);
        if shift {
            v.insert(0, lift(true));
            v.push(lift(false));
        }
        SendInput(&v, size_of::<INPUT>() as i32) == v.len() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aperta_e_solta() {
        let v = keys("👍🏽");
        assert_eq!(v.len(), 8);
        let u: Vec<(u16, bool)> = v.iter().map(|i| unsafe { (i.Anonymous.ki.wScan, i.Anonymous.ki.dwFlags.contains(KEYEVENTF_KEYUP)) }).collect();
        assert_eq!(u[..4], [(0xd83d, false), (0xdc4d, false), (0xd83d, true), (0xdc4d, true)]);
    }
}
