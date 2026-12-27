//! Lê o que está na tela, e onde está cada janela.
use smooth_base::pic::Image;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Shot {
    /// Onde a imagem começa, na mesa toda.
    pub x: i32,
    pub y: i32,
    pub img: Image,
    /// Da que está na frente para a de trás, contadas do canto da imagem.
    pub windows: Vec<(RECT, isize)>,
    pub screens: Vec<RECT>,
}
pub fn pixels(x: i32, y: i32, w: i32, h: i32) -> Result<Image> {
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let head = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let made = CreateDIBSection(Some(dc), &head, DIB_RGB_COLORS, &mut bits, None, 0);
        let r = made.and_then(|b| {
            let old = SelectObject(dc, b.into());
            let ok = BitBlt(dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY | CAPTUREBLT);
            let _ = GdiFlush();
            let mut px = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
            px.chunks_exact_mut(4).for_each(|c| c[3] = 255);
            SelectObject(dc, old);
            let _ = DeleteObject(b.into());
            ok.map(|_| Image { w: w as u32, h: h as u32, px })
        });
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        r
    }
}
unsafe extern "system" fn window(h: HWND, l: LPARAM) -> BOOL {
    let v = &mut *(l.0 as *mut Vec<(RECT, isize)>);
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
    let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
    if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || cloaked != 0 || ex & WS_EX_TRANSPARENT.0 != 0 {
        return TRUE;
    }
    let mut r = RECT::default();
    if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32).is_ok() && r.right - r.left > 24 && r.bottom - r.top > 24 {
        v.push((r, h.0 as isize));
    }
    TRUE
}
unsafe extern "system" fn monitor(_: HMONITOR, _: HDC, r: *mut RECT, l: LPARAM) -> BOOL {
    (*(l.0 as *mut Vec<RECT>)).push(*r);
    TRUE
}
pub fn screen() -> Result<Shot> {
    unsafe {
        let m = |i| GetSystemMetrics(i);
        let (x, y, w, h) = (m(SM_XVIRTUALSCREEN), m(SM_YVIRTUALSCREEN), m(SM_CXVIRTUALSCREEN), m(SM_CYVIRTUALSCREEN));
        let img = pixels(x, y, w, h)?;
        let (mut windows, mut screens): (Vec<(RECT, isize)>, Vec<RECT>) = (vec![], vec![]);
        let _ = EnumWindows(Some(window), LPARAM(&mut windows as *mut _ as _));
        let _ = EnumDisplayMonitors(None, None, Some(monitor), LPARAM(&mut screens as *mut _ as _));
        let here = |r: RECT| RECT { left: (r.left - x).max(0), top: (r.top - y).max(0), right: (r.right - x).min(w), bottom: (r.bottom - y).min(h) };
        let some = |r: &RECT| r.right > r.left && r.bottom > r.top;
        let windows = windows.into_iter().map(|w| (here(w.0), w.1)).filter(|w| some(&w.0)).collect();
        let screens = screens.into_iter().map(here).filter(some).collect();
        Ok(Shot { x, y, img, windows, screens })
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn le_a_tela_inteira() {
        // Só o tamanho e se veio algo: a imagem não sai daqui.
        let s = super::screen().unwrap();
        assert!(s.img.w >= 640 && s.img.h >= 480 && !s.screens.is_empty());
        assert!(s.img.px.chunks_exact(4).any(|c| c[..3] != [0, 0, 0]));
        assert!(s.windows.iter().map(|w| &w.0).chain(&s.screens).all(|r| r.left >= 0 && r.right <= s.img.w as i32 && r.bottom <= s.img.h as i32));
    }
}
