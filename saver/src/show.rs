//! A proteção de tela em si: cobre os monitores até alguém mexer em algo. O Windows a chama com
//! `/s`, e com `/p janela` para a amostra pequena da tela de ajustes dele.
use crate::scene::{Scene, Stage};
use smooth_compose::Gfx;
use std::cell::Cell;
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    /// Onde o ponteiro estava quando apareceu: um tremor da mesa não acorda o computador.
    static FROM: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
    static SMALL: Cell<bool> = const { Cell::new(false) };
}
const FAR: i32 = 12;
const SC_SCREENSAVE: u32 = 0xf140;
extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let small = SMALL.get();
        match m {
            WM_MOUSEMOVE if !small => {
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                match FROM.get() {
                    None => FROM.set(Some((p.x, p.y))),
                    Some((x, y)) if (p.x - x).abs() > FAR || (p.y - y).abs() > FAR => PostQuitMessage(0),
                    _ => {}
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_MOUSEWHEEL | WM_POINTERDOWN if !small => PostQuitMessage(0),
            // Outra janela tomou a frente: um aviso importante, ou a pessoa voltou.
            WM_ACTIVATEAPP if !small && w.0 == 0 && !cfg!(debug_assertions) => PostQuitMessage(0),
            WM_DESTROY | WM_CLOSE | WM_DISPLAYCHANGE => PostQuitMessage(0),
            WM_SETCURSOR if !small => {
                SetCursor(None);
                return LRESULT(1);
            }
            // Já está rodando: o Windows não precisa chamar outra.
            WM_SYSCOMMAND if w.0 as u32 & 0xfff0 == SC_SCREENSAVE => {}
            WM_ERASEBKGND => return LRESULT(1),
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}
/// `inside`: a janela da amostra pequena do Windows.
pub fn run(scene: Scene, folder: &Path, inside: Option<isize>) -> Result<()> {
    unsafe {
        SMALL.set(inside.is_some());
        let o = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _queue = CreateDispatcherQueueController(o)?;
        let gfx = Gfx::new()?;
        let theme = smooth_base::theme::read();
        gfx.shared.set_locale(smooth_base::lang::locale());
        gfx.shared.set_family(&theme.font);
        let hi: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = w!("SmoothSaverShow");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, lpszClassName: class, ..Default::default() });
        let mut all = vec![];
        let mut put = |r: RECT, style: WINDOW_STYLE, over: Option<HWND>| -> Result<()> {
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let ex = WS_EX_NOREDIRECTIONBITMAP | if style.contains(WS_CHILD) || cfg!(debug_assertions) { WINDOW_EX_STYLE(0) } else { WS_EX_TOPMOST | WS_EX_TOOLWINDOW };
            let hwnd = CreateWindowExW(ex, class, w!("Smooth Saver"), style, r.left, r.top, w, h, over, None, Some(hi), None)?;
            let target = gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)?;
            let stage = Stage::new(&gfx, scene, (w as f32, h as f32), folder)?;
            target.SetRoot(&stage.root)?;
            all.push((hwnd, target, stage));
            Ok(())
        };
        if let Some(p) = inside {
            let p = HWND(p as _);
            if !IsWindow(Some(p)).as_bool() {
                return Ok(());
            }
            let mut r = RECT::default();
            GetClientRect(p, &mut r)?;
            put(r, WS_CHILD | WS_VISIBLE, Some(p))?;
        } else if cfg!(debug_assertions) {
            put(RECT { left: -6000, top: 0, right: -6000 + 1280, bottom: 720 }, WS_POPUP, None)?;
        } else {
            for r in monitors() {
                put(r, WS_POPUP, None)?;
            }
        }
        for (i, (h, ..)) in all.iter().enumerate() {
            let front = i == 0 && !cfg!(debug_assertions);
            let _ = ShowWindow(*h, if front { SW_SHOW } else { SW_SHOWNA });
            if front {
                let _ = SetForegroundWindow(*h);
            }
        }
        let first = all.first().map(|a| a.0);
        SetTimer(first, 1, 250, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            if m.message == WM_TIMER && m.wParam.0 == 1 {
                all.iter_mut().try_for_each(|a| a.2.tick())?;
                continue;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        for a in &all {
            let _ = DestroyWindow(a.0);
        }
        Ok(())
    }
}
/// Cada monitor inteiro, com a barra de tarefas e tudo.
unsafe fn monitors() -> Vec<RECT> {
    use windows::Win32::Graphics::Gdi::*;
    unsafe extern "system" fn each(_: HMONITOR, _: HDC, r: *mut RECT, l: LPARAM) -> BOOL {
        (*(l.0 as *mut Vec<RECT>)).push(*r);
        BOOL(1)
    }
    let mut v: Vec<RECT> = vec![];
    let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut v as *mut _ as isize));
    v
}
