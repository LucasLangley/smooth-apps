//! A pílula que fica na tela enquanto se grava: quantos passos já há, a pausa e o fim. Ela não aparece nas imagens.
use crate::tape::{News, Raw, Tape};
use smooth_base::{style, tr};
use smooth_compose::glass::fade;
use smooth_compose::{Align, Gfx, Layer};
use smooth_motion::Motion;
use smooth_shapes::color::{rgb, Color, Palette};
use smooth_shapes::{rect, Rect};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::ContainerVisual;
use windows_numerics::Vector2;

const SIZE: (f32, f32) = (286.0, 52.0);
/// Uma gravação esquecida ligada não pode encher a memória.
pub const MANY: usize = 300;
pub const RED: u32 = 0xe5484d;
const NEWS: u32 = WM_APP + 1;

#[derive(Clone, Copy)]
pub struct Look {
    pub pal: Palette,
    pub motion: Motion,
    pub k: f32,
}
#[derive(Clone, Copy, PartialEq)]
enum Ev {
    Move(i32, i32),
    Down(i32, i32),
    Up(i32, i32),
    Leave,
    Tick,
    Close,
}
#[derive(Clone, Copy, PartialEq)]
enum Do {
    Pause,
    Stop,
}
thread_local! {
    static QUEUE: RefCell<Vec<Ev>> = const { RefCell::new(vec![]) };
}
extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let (x, y) = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
    let push = |e| QUEUE.with_borrow_mut(|q| q.push(e));
    unsafe {
        match m {
            WM_MOUSEMOVE => {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
                push(Ev::Move(x, y));
            }
            WM_MOUSELEAVE => push(Ev::Leave),
            WM_LBUTTONDOWN => push(Ev::Down(x, y)),
            WM_LBUTTONUP => push(Ev::Up(x, y)),
            WM_TIMER | NEWS => push(Ev::Tick),
            WM_CLOSE => push(Ev::Close),
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_SETCURSOR => {
                if let Ok(c) = LoadCursorW(None, IDC_ARROW) {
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
struct Pane {
    hwnd: HWND,
    root: ContainerVisual,
    _target: DesktopWindowTarget,
}
impl Drop for Pane {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
/// Uma janela sem moldura, por cima de tudo, que não rouba o teclado nem sai nas fotos.
unsafe fn pane(gfx: &Gfx, r: RECT) -> Result<Pane> {
    let hi: HINSTANCE = GetModuleHandleW(None)?.into();
    let class = w!("SmoothStepsPill");
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, lpszClassName: class, ..Default::default() });
    let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
    let hwnd = CreateWindowExW(ex, class, &HSTRING::from(tr!("Gravando passos")), WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, Some(hi), None)?;
    if !cfg!(debug_assertions) {
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
    }
    let target = gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)?;
    let root = gfx.compositor.CreateContainerVisual()?;
    root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
    target.SetRoot(&root)?;
    Ok(Pane { hwnd, root, _target: target })
}
struct Bar {
    layer: Layer,
    look: Look,
    hits: Vec<(Rect, Do)>,
    over: Option<Do>,
    paused: bool,
    since: Instant,
}
impl Bar {
    fn paint(&mut self, n: usize) -> Result<()> {
        let pal = self.look.pal;
        let (w, h) = SIZE;
        let (over, paused, t) = (self.over, self.paused, self.since.elapsed().as_secs_f32());
        let (a, b) = (rect(w - 140.0, 9.0, 40.0, 34.0), rect(w - 94.0, 9.0, 85.0, 34.0));
        self.layer.paint(w, h, self.look.k, |p| {
            p.fill(p.area(), 18.0, pal.solid.alpha(0.97));
            p.stroke(p.area(), 18.0, 1.0, pal.line);
            for (r, d, c) in [(a, Do::Pause, pal.track), (b, Do::Stop, rgb(0xd93d42))] {
                p.fill(r, 11.0, c);
                if over == Some(d) {
                    p.fill(r, 11.0, pal.glow);
                }
            }
            // A bolinha pisca devagar enquanto grava.
            let lit = 0.35 + 0.65 * (0.55 + 0.45 * (t * std::f32::consts::PI).cos());
            p.circle(24.0, h / 2.0, 6.0, if paused { pal.faint } else { rgb(RED).alpha(lit) });
            let s = if paused { tr!("Em pausa").to_string() } else if n == 1 { tr!("1 passo").to_string() } else { tr!("{} passos", n) };
            p.text(&s, rect(42.0, 0.0, w - 188.0, h), style(15.0, 600, pal.text, Align::Left));
            p.icon(if paused { '\u{E768}' } else { '\u{E769}' }, a, 14.0, pal.text);
            p.fill(rect(b.x + 16.0, b.cy() - 5.0, 10.0, 10.0), 2.5, Color::WHITE);
            p.text(tr!("Parar"), rect(b.x + 33.0, b.y, 50.0, b.h), style(13.0, 600, Color::WHITE, Align::Left));
        })?;
        self.hits = vec![(a, Do::Pause), (b, Do::Stop)];
        Ok(())
    }
}

/// Grava até mandarem parar. `home` é a janela do programa: a pílula fica na mesma tela. `fake`: em vez de gravar,
/// devolve estes.
pub fn run(gfx: &Rc<Gfx>, look: Look, home: HWND, fake: Option<Vec<News>>) -> std::result::Result<Vec<Raw>, String> {
    unsafe { go(gfx, look, home, fake) }.map_err(|e| tr!("Não foi possível gravar: {}", e.message()))
}
fn take(all: &mut Vec<Raw>, n: News) {
    match n {
        News::Step(s) => all.push(*s),
        News::Fix(k) => {
            if let Some(s) = all.last_mut() {
                s.kind = k;
            }
        }
    }
}
unsafe fn go(gfx: &Rc<Gfx>, look: Look, home: HWND, fake: Option<Vec<News>>) -> Result<Vec<Raw>> {
    QUEUE.take();
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(MonitorFromWindow(home, MONITOR_DEFAULTTONEAREST), &mut i);
    let (k, m) = (look.k, i.rcWork);
    let (w, h) = ((SIZE.0 * k).round() as i32, (SIZE.1 * k).round() as i32);
    let (x, y) = if cfg!(debug_assertions) { (-6000, 100) } else { ((m.left + m.right - w) / 2, m.bottom - h - (18.0 * k) as i32) };
    let p = pane(gfx, RECT { left: x, top: y, right: x + w, bottom: y + h })?;
    let layer = gfx.layer()?;
    p.root.Children()?.InsertAtTop(&layer.visual)?;
    let mut b = Bar { layer, look, hits: vec![], over: None, paused: false, since: Instant::now() };
    let mut all: Vec<Raw> = vec![];
    b.paint(0)?;
    fade(&b.layer.visual, Some(0.0), 1.0, look.motion.popover(), Duration::ZERO)?;
    let _ = ShowWindow(p.hwnd, SW_SHOWNA);
    SetTimer(Some(p.hwnd), 1, 60, None);
    let at = p.hwnd.0 as isize;
    let ring = move || {
        let _ = PostMessageW(Some(HWND(at as _)), NEWS, WPARAM(0), LPARAM(0));
    };
    let mut tape = match fake {
        Some(v) => Tape::fake(v, ring),
        None => Tape::start(ring)?,
    };
    let mut msg = MSG::default();
    let mut quit = true;
    'all: while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
        for e in QUEUE.take() {
            let hit = |x: i32, y: i32| b.hits.iter().find(|q| q.0.contains(x as f32 / k, y as f32 / k)).map(|q| q.1);
            match e {
                Ev::Move(x, y) => b.over = hit(x, y),
                Ev::Leave => b.over = None,
                // Segurar fora dos botões arrasta a pílula.
                Ev::Down(x, y) if hit(x, y).is_none() => {
                    let _ = ReleaseCapture();
                    SendMessageW(p.hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
                }
                Ev::Down(..) => {}
                Ev::Up(x, y) => match hit(x, y) {
                    Some(Do::Pause) => {
                        b.paused = !b.paused;
                        tape.pause(b.paused);
                    }
                    Some(Do::Stop) => {
                        quit = false;
                        break 'all;
                    }
                    None => {}
                },
                Ev::Close => {
                    quit = false;
                    break 'all;
                }
                Ev::Tick => tape.news.try_iter().for_each(|n| take(&mut all, n)),
            }
            b.paint(all.len())?;
        }
        if all.len() >= MANY {
            quit = false;
            break;
        }
    }
    let _ = ShowWindow(p.hwnd, SW_HIDE);
    tape.stop();
    tape.news.try_iter().for_each(|n| take(&mut all, n));
    if quit {
        // Pediram para o programa terminar: o que foi gravado fica.
        PostQuitMessage(0);
    }
    Ok(all)
}
