//! As zonas desenhadas por cima da tela enquanto se arrasta uma janela. O mouse passa direto.
use smooth_base::halo::Halo;
use smooth_base::style;
use smooth_base::theme::Theme;
use smooth_compose::glass::fade;
use smooth_compose::{Align, Gfx, Layer};
use smooth_shapes::{rect, Rect};
use std::rc::Rc;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;
use windows_numerics::Vector2;

pub struct Veil {
    hwnd: HWND,
    root: ContainerVisual,
    _target: DesktopWindowTarget,
    layer: Layer,
    halo: Halo,
    /// A tela em que está e as zonas dela.
    on: Rect,
}
extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_ERASEBKGND { LRESULT(1) } else { unsafe { DefWindowProcW(h, m, w, l) } }
}
impl Veil {
    pub fn new(gfx: &Rc<Gfx>, t: &Theme, screen: Rect, k: f32, zones: &[Rect]) -> Result<Veil> {
        unsafe {
            let hi: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = w!("SmoothZonesVeil");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, lpszClassName: class, ..Default::default() });
            let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_LAYERED;
            // Um ponto a menos: do tamanho da tela inteira o Windows a tomaria por um jogo.
            let hwnd = CreateWindowExW(ex, class, w!("Zonas"), WS_POPUP, screen.x as i32, screen.y as i32, screen.w as i32, screen.h as i32 - 1, None, None, Some(hi), None)?;
            let target = gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, true)?;
            let root = gfx.compositor.CreateContainerVisual()?;
            root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
            target.SetRoot(&root)?;
            let pal = t.pal;
            let layer = gfx.layer()?;
            layer.paint(screen.w / k, screen.h / k, k, |p| {
                for (i, z) in zones.iter().enumerate() {
                    let r = z.offset(-screen.x, -screen.y).scale(1.0 / k);
                    p.fill(r, 14.0, pal.solid.alpha(0.55));
                    p.stroke(r, 14.0, 1.5, pal.accent.alpha(0.6));
                    let c = r.center(56.0, 56.0);
                    p.fill(c, 28.0, pal.solid.alpha(0.8));
                    p.text(&(i + 1).to_string(), c, style(24.0, 650, pal.text, Align::Center));
                }
            })?;
            let halo = Halo::new(gfx, 14.0 * k, pal.accent.alpha(0.42), pal.accent)?;
            root.Children()?.InsertAtTop(&layer.visual)?;
            root.Children()?.InsertAtTop(&halo.visual)?;
            root.SetOpacity(0.0)?;
            fade(&root, None, 1.0, t.motion.popover(), Duration::ZERO)?;
            let _ = ShowWindow(hwnd, SW_SHOWNA);
            Ok(Veil { hwnd, root, _target: target, layer, halo, on: screen })
        }
    }
    pub fn screen(&self) -> Rect {
        self.on
    }
    pub fn mark(&self, r: Rect, t: &Theme) -> Result<()> {
        self.halo.go(rect(r.x - self.on.x, r.y - self.on.y, r.w, r.h), t.motion.sink(), t.motion.content_in())
    }
}
impl Drop for Veil {
    fn drop(&mut self) {
        let _ = (&self.root, &self.layer);
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
