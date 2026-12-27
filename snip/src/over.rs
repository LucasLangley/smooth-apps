//! O véu por cima de tudo: arrastar marca uma área, clicar pega a janela que está embaixo.
use smooth_base::tr;
use crate::grab::Shot;
use smooth_base::halo::Halo;
use smooth_base::style;
use smooth_compose::glass::{fade, go, ui_color};
use smooth_compose::{Align, Gfx, Layer};
use smooth_motion::{Motion, Spring};
use smooth_shapes::color::{rgb, Color, Palette};
use smooth_shapes::{rect, Rect};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

#[derive(Clone, Copy, Debug)]
enum Ev {
    Move(i32, i32),
    Down(i32, i32),
    Up(i32, i32),
    Key(u16),
    Cancel,
}
thread_local! {
    static QUEUE: RefCell<Vec<Ev>> = const { RefCell::new(vec![]) };
}
extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let (x, y) = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
    let push = |e| QUEUE.with_borrow_mut(|q| q.push(e));
    unsafe {
        match m {
            WM_MOUSEMOVE => push(Ev::Move(x, y)),
            WM_LBUTTONDOWN => {
                SetCapture(h);
                push(Ev::Down(x, y));
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                push(Ev::Up(x, y));
            }
            WM_RBUTTONUP | WM_CLOSE => push(Ev::Cancel),
            WM_KEYDOWN => push(Ev::Key(w.0 as u16)),
            // As teclas do véu chegam por aqui, mesmo que o teclado esteja com outro programa.
            WM_HOTKEY => push(Ev::Key((l.0 >> 16) as u16)),
            WM_SETCURSOR => {
                if let Ok(c) = LoadCursorW(None, IDC_CROSS) {
                    SetCursor(Some(c));
                }
                return LRESULT(1);
            }
            WM_ERASEBKGND => return LRESULT(1),
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}
pub enum Picked {
    Area(RECT),
    /// Uma janela inteira, e o código dela.
    Window(RECT, isize),
    /// A cor de um ponto, como "#1E90FF".
    Color(String),
}
#[derive(Clone, Copy)]
pub struct Look {
    pub pal: Palette,
    pub motion: Motion,
    pub k: f32,
}
struct Veil {
    dim: SpriteVisual,
    clip: RectangleClip,
    line: Halo,
    size: Layer,
    lens: Layer,
    hint: Layer,
    look: Look,
}
fn f(r: RECT) -> Rect {
    rect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}
impl Veil {
    fn frame(&self, r: Rect, on: Option<Spring>, all: Rect) -> Result<()> {
        for (n, v) in [(h!("Left"), r.x), (h!("Top"), r.y), (h!("Right"), r.right()), (h!("Bottom"), r.bottom())] {
            go(&self.clip, n, None, v, on, Duration::ZERO)?;
        }
        self.line.go(r.inset(-2.0, -2.0), on, Duration::from_millis(90))?;
        let k = self.look.k;
        let s = format!("{} × {}", r.w as i32, r.h as i32);
        let pal = self.look.pal;
        let w = 24.0 + s.chars().count() as f32 * 7.2;
        self.size.paint(w, 26.0, k, |p| {
            p.fill(p.area(), 9.0, pal.accent);
            p.text(&s, p.area(), style(12.0, 600, pal.on_accent, Align::Center));
        })?;
        // Embaixo da área; se não couber, dentro dela.
        let x = (r.cx() - w * k / 2.0).clamp(all.x + 6.0, (all.right() - w * k - 6.0).max(all.x));
        let y = if r.bottom() + 40.0 * k < all.bottom() { r.bottom() + 10.0 * k } else { r.bottom() - 38.0 * k };
        self.size.visual.SetOpacity(1.0)?;
        smooth_compose::parts::glide(&self.size.visual, x.round(), y.round(), on)
    }
    /// O aviso fica no alto da tela em que está o ponteiro, ou embaixo quando a lente passaria por cima.
    fn dodge(&self, at: (i32, i32), wide: f32, all: Rect) -> (f32, f32) {
        let k = self.look.k;
        let (x, y) = (at.0 as f32, at.1 as f32);
        let near = y - all.y < 240.0 * k && (x - all.cx()).abs() < (wide / 2.0 + 180.0) * k;
        ((all.cx() - wide * k / 2.0).round(), if near { all.bottom() - 82.0 * k } else { all.y + 22.0 * k }.round())
    }
    /// A lente: os pontos em volta do ponteiro, bem ampliados, e a cor do que está no meio.
    fn look(&self, s: &Shot, x: i32, y: i32, all: Rect) -> Result<()> {
        const N: i32 = 15;
        const Z: f32 = 9.0;
        let (k, pal) = (self.look.k, self.look.pal);
        let side = N as f32 * Z;
        let at = |x: i32, y: i32| {
            let i = ((y as u32 * s.img.w + x as u32) * 4) as usize;
            (x >= 0 && y >= 0 && x < s.img.w as i32 && y < s.img.h as i32).then(|| rgb((s.img.px[i + 2] as u32) << 16 | (s.img.px[i + 1] as u32) << 8 | s.img.px[i] as u32))
        };
        self.lens.paint(side, side + 30.0, k, |p| {
            p.fill(p.area(), 14.0, pal.solid.alpha(1.0));
            p.clip(rect(4.0, 4.0, side - 8.0, side - 8.0));
            for j in 0..N {
                for i in 0..N {
                    if let Some(c) = at(x + i - N / 2, y + j - N / 2) {
                        p.fill(rect(i as f32 * Z, j as f32 * Z, Z + 0.4, Z + 0.4), 0.0, c);
                    }
                }
            }
            p.unclip();
            let c = rect((N / 2) as f32 * Z, (N / 2) as f32 * Z, Z, Z);
            p.stroke(c.inset(-2.0, -2.0), 3.0, 1.0, Color::BLACK.alpha(0.7));
            p.stroke(c.inset(-1.0, -1.0), 2.0, 1.4, Color::WHITE);
            p.text(&hex(s, x, y), rect(0.0, side - 4.0, side, 34.0), style(12.5, 600, pal.text, Align::Center));
            p.stroke(p.area(), 14.0, 1.0, pal.line);
        })?;
        let (w, h) = (side * k, (side + 30.0) * k);
        let gap = 22.0 * k;
        let to = |v: f32, w: f32, end: f32| if v + gap + w < end { v + gap } else { v - gap - w };
        self.lens.visual.SetOffset(Vector3 { X: to(x as f32, w, all.right()).round(), Y: to(y as f32, h, all.bottom()).round(), Z: 0.0 })?;
        self.lens.visual.SetOpacity(1.0)
    }
}
fn hex(s: &Shot, x: i32, y: i32) -> String {
    let (x, y) = (x.clamp(0, s.img.w as i32 - 1) as u32, y.clamp(0, s.img.h as i32 - 1) as u32);
    let c = &s.img.px[((y * s.img.w + x) * 4) as usize..];
    format!("#{:02X}{:02X}{:02X}", c[2], c[1], c[0])
}

#[derive(Clone, Copy, PartialEq)]
#[allow(dead_code)] // O Conta-gotas usa este arquivo só para as cores.
pub enum How {
    Shot,
    Film,
    /// Só a cor de um ponto.
    Color,
}
pub fn pick(gfx: &Rc<Gfx>, s: &Shot, look: Look, how: How) -> Option<Picked> {
    run(gfx, s, look, how).ok().flatten()
}
fn run(gfx: &Rc<Gfx>, s: &Shot, look: Look, how: How) -> Result<Option<Picked>> {
    unsafe {
        let hi: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = w!("SmoothSnipVeil");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, lpszClassName: class, ..Default::default() });
        QUEUE.take();
        let (w, h) = (s.img.w as i32, s.img.h as i32);
        let top = if cfg!(debug_assertions) { WINDOW_EX_STYLE(0) } else { WS_EX_TOPMOST };
        let hwnd = CreateWindowExW(top | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP, class, w!("Captura de tela"), WS_POPUP, s.x, s.y, w, h, None, None, Some(hi), None)?;
        let r = veil(gfx, s, look, how, hwnd);
        let _ = DestroyWindow(hwnd);
        r
    }
}
unsafe fn veil(gfx: &Rc<Gfx>, s: &Shot, look: Look, how: How, hwnd: HWND) -> Result<Option<Picked>> {
    let c = &gfx.compositor;
    let target = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)?;
    let root = c.CreateContainerVisual()?;
    root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
    target.SetRoot(&root)?;
    let kids = root.Children()?;
    let (w, h) = (s.img.w as f32, s.img.h as f32);
    let below = gfx.layer()?;
    let b = s.img.bitmap();
    below.paint(w, h, 1.0, |p| p.image_fit(&b, p.area(), 1.0))?;
    let dim = c.CreateSpriteVisual()?;
    dim.SetSize(Vector2 { X: w, Y: h })?;
    dim.SetBrush(&c.CreateColorBrushWithColor(ui_color(rgb(0x05070c)))?)?;
    dim.SetOpacity(0.0)?;
    // A mesma imagem outra vez, por cima do escuro, só dentro do recorte.
    let above = c.CreateSpriteVisual()?;
    above.SetSize(Vector2 { X: w, Y: h })?;
    above.SetBrush(below.brush())?;
    let clip = c.CreateRectangleClip()?;
    above.SetClip(&clip)?;
    let (pal, k) = (look.pal, look.k);
    let v = Veil { dim, clip, line: Halo::new(gfx, 4.0, Color::WHITE.alpha(0.0), pal.accent)?, size: gfx.layer()?, lens: gfx.layer()?, hint: gfx.layer()?, look };
    for x in [&below.visual, &v.dim, &above, &v.line.visual, &v.size.visual, &v.hint.visual, &v.lens.visual] {
        kids.InsertAtTop(x)?;
    }
    v.lens.visual.SetOpacity(0.0)?;
    v.size.visual.SetOpacity(0.0)?;
    let (film, drop) = (how == How::Film, how == How::Color);
    let text = if drop {
        tr!("Clique para pegar a cor   ·   Setas: andar um ponto   ·   Esc: sair")
    } else if film {
        tr!("O que gravar? Arraste uma área ou clique numa janela   ·   Enter: tela inteira   ·   Esc: sair")
    } else {
        tr!("Arraste uma área ou clique numa janela   ·   Enter: tela inteira   ·   C: copiar a cor   ·   Esc: sair")
    };
    let wide = gfx.shared.measure(text, 12.5, 500, None).0 + 36.0;
    v.hint.paint(wide, 36.0, k, |p| {
        p.fill(p.area(), 13.0, pal.solid.alpha(0.95));
        p.stroke(p.area(), 13.0, 1.0, pal.line);
        p.text(text, p.area(), style(12.5, 500, pal.text, Align::Center));
    })?;
    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    let mut at = if cfg!(debug_assertions) { (w as i32 / 2, h as i32 / 2) } else { (p.x - s.x, p.y - s.y) };
    let inside = |r: &RECT, p: (i32, i32)| p.0 >= r.left && p.0 < r.right && p.1 >= r.top && p.1 < r.bottom;
    let all = RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 };
    let screen = |p: (i32, i32)| s.screens.iter().find(|r| inside(r, p)).copied().unwrap_or(all);
    let under = |p: (i32, i32)| {
        s.windows.iter().find(|w| inside(&w.0, p)).copied().unwrap_or((screen(p), 0))
    };
    let m = f(screen(at));
    let mut told = v.dodge(at, wide, m);
    v.hint.visual.SetOffset(Vector3 { X: told.0, Y: told.1, Z: 0.0 })?;
    let mut hover = f(under(at).0);
    if !drop {
        v.frame(hover, None, m)?;
    }
    if cfg!(debug_assertions) {
        let _ = ShowWindow(hwnd, SW_SHOWNA);
    } else {
        // Chamado por um atalho, este programa não tem direito ao teclado; o Windows o dá a quem mandou
        // o último movimento. As teclas são pedidas também à parte, para não depender disso.
        let nothing = [INPUT { r#type: INPUT_MOUSE, ..Default::default() }];
        SendInput(&nothing, size_of::<INPUT>() as i32);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        for (i, key) in [VK_ESCAPE, VK_RETURN, VK_SPACE, VK_C, VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN].into_iter().enumerate().filter(|x| (x.1 != VK_C || !film) && (x.0 < 4 || drop)) {
            let _ = RegisterHotKey(Some(hwnd), i as i32 + 1, if i < 4 { MOD_NOREPEAT } else { HOT_KEY_MODIFIERS(0) }, key.0 as u32);
        }
    }
    if !drop {
        fade(&v.dim, Some(0.0), 0.5, v.look.motion.popover(), Duration::ZERO)?;
    } else {
        v.look(s, at.0, at.1, m)?;
    }
    let mut from: Option<(i32, i32)> = None;
    let mut drawn: Option<RECT> = None;
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
        let mut all = QUEUE.take();
        // Do movimento só interessa o último.
        let last = all.iter().rposition(|e| matches!(e, Ev::Move(..)));
        let mut i = 0;
        all.retain(|e| { i += 1; !matches!(e, Ev::Move(..)) || Some(i - 1) == last });
        for e in all {
            match e {
                Ev::Move(x, y) => {
                    at = (x.clamp(0, w as i32 - 1), y.clamp(0, h as i32 - 1));
                    let m = f(screen(at));
                    let to = v.dodge(at, wide, m);
                    if to != told {
                        // Para outra tela não atravessa: já aparece lá.
                        let on = if to.0 == told.0 { v.look.motion.follow() } else { None };
                        told = to;
                        smooth_compose::parts::glide(&v.hint.visual, to.0, to.1, on)?;
                    }
                    if drop {
                    } else if let Some(a) = from.filter(|a| drawn.is_some() || (a.0 - at.0).abs() + (a.1 - at.1).abs() > 5) {
                        let r = RECT { left: a.0.min(at.0), top: a.1.min(at.1), right: a.0.max(at.0) + 1, bottom: a.1.max(at.1) + 1 };
                        v.frame(f(r), None, m)?;
                        if drawn.replace(r).is_none() {
                            fade(&v.hint.visual, None, 0.0, v.look.motion.content_out(), Duration::ZERO)?;
                        }
                    } else if from.is_none() {
                        let r = f(under(at).0);
                        if r != hover {
                            hover = r;
                            v.frame(r, v.look.motion.follow(), m)?;
                        }
                    }
                    if !film {
                        v.look(s, at.0, at.1, m)?;
                    }
                }
                Ev::Down(x, y) => from = Some((x, y)),
                Ev::Up(x, y) => {
                    if from.take().is_none() {
                        continue;
                    }
                    if drop {
                        return Ok(Some(Picked::Color(hex(s, x, y))));
                    }
                    return Ok(match drawn {
                        Some(r) if r.right - r.left > 3 && r.bottom - r.top > 3 => Some(Picked::Area(r)),
                        Some(_) => None,
                        None => match under((x, y)) {
                            (r, 0) => Some(Picked::Area(r)),
                            (r, h) => Some(Picked::Window(r, h)),
                        },
                    });
                }
                Ev::Key(n) => match VIRTUAL_KEY(n) {
                    VK_ESCAPE => return Ok(None),
                    VK_RETURN | VK_SPACE if drop => return Ok(Some(Picked::Color(hex(s, at.0, at.1)))),
                    // Um ponto de cada vez, para a mão que não é tão firme.
                    a @ (VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) if drop => {
                        let to = |v: i32, less, more, end: i32| (v + (a == more) as i32 - (a == less) as i32).clamp(0, end - 1);
                        at = (to(at.0, VK_LEFT, VK_RIGHT, w as i32), to(at.1, VK_UP, VK_DOWN, h as i32));
                        if cfg!(debug_assertions) {
                            v.look(s, at.0, at.1, f(screen(at)))?;
                        } else {
                            let _ = SetCursorPos(s.x + at.0, s.y + at.1);
                        }
                    }
                    VK_RETURN | VK_SPACE => return Ok(Some(Picked::Area(screen(at)))),
                    VK_C if !film => return Ok(Some(Picked::Color(hex(s, at.0, at.1)))),
                    _ => {}
                },
                Ev::Cancel => return Ok(None),
            }
        }
    }
    // Pediram para o programa terminar no meio da escolha.
    PostQuitMessage(0);
    Ok(None)
}
