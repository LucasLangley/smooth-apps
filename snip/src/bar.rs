//! A pílula que fica na tela durante a gravação: o tempo, a pausa e o fim. Ela e o contorno da
//! área não aparecem no vídeo.
use smooth_base::tr;
use crate::over::Look;
use crate::rec::{Film, Recorder, Want};
use smooth_base::style;
use smooth_compose::glass::{fade, ui_color};
use smooth_compose::{Align, Gfx, Layer};
use smooth_shapes::color::{rgb, Color};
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
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

const SIZE: (f32, f32) = (268.0, 52.0);
const RED: u32 = 0xe5484d;
/// O tempo de tirar a mão do mouse antes de começar.
const COUNT: Duration = Duration::from_secs(3);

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
    Cancel,
    Now,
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
            WM_TIMER => push(Ev::Tick),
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
/// Uma janela sem moldura, por cima de tudo, que não rouba o teclado nem sai em vídeo.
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
unsafe fn pane(gfx: &Gfx, r: RECT, more: WINDOW_EX_STYLE) -> Result<Pane> {
    let hi: HINSTANCE = GetModuleHandleW(None)?.into();
    let class = w!("SmoothSnipBar");
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, lpszClassName: class, ..Default::default() });
    let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP | more;
    let hwnd = CreateWindowExW(ex, class, w!("Gravação"), WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, Some(hi), None)?;
    if !cfg!(debug_assertions) {
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
    }
    let target = gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)?;
    let root = gfx.compositor.CreateContainerVisual()?;
    root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
    target.SetRoot(&root)?;
    Ok(Pane { hwnd, root, _target: target })
}
/// O contorno em volta da área, por fora dela, que não atrapalha o mouse.
unsafe fn edge(gfx: &Gfx, a: RECT) -> Result<Pane> {
    const T: i32 = 3;
    let r = RECT { left: a.left - T, top: a.top - T, right: a.right + T, bottom: a.bottom + T };
    let p = pane(gfx, r, WS_EX_TRANSPARENT | WS_EX_LAYERED)?;
    let (w, h, t) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32, T as f32);
    let b = gfx.compositor.CreateColorBrushWithColor(ui_color(rgb(RED)))?;
    for (x, y, w, h) in [(0.0, 0.0, w, t), (0.0, h - t, w, t), (0.0, t, t, h - t * 2.0), (w - t, t, t, h - t * 2.0)] {
        let s = gfx.compositor.CreateSpriteVisual()?;
        s.SetSize(Vector2 { X: w, Y: h })?;
        s.SetOffset(Vector3 { X: x, Y: y, Z: 0.0 })?;
        s.SetBrush(&b)?;
        p.root.Children()?.InsertAtTop(&s)?;
    }
    let _ = ShowWindow(p.hwnd, SW_SHOWNA);
    Ok(p)
}
fn clock(t: Duration) -> String {
    let s = t.as_secs();
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}

enum State {
    Count(Instant),
    /// Se está em pausa.
    Rec(Recorder, bool),
    Saving(Recorder),
}
struct Bar {
    layer: Layer,
    look: Look,
    hits: Vec<(Rect, Do)>,
    over: Option<Do>,
}
impl Bar {
    fn paint(&mut self, s: &State) -> Result<()> {
        let pal = self.look.pal;
        let (w, h) = SIZE;
        let over = self.over;
        let mut hits = vec![];
        self.layer.paint(w, h, self.look.k, |p| {
            p.fill(p.area(), 18.0, pal.solid.alpha(0.97));
            p.stroke(p.area(), 18.0, 1.0, pal.line);
            let mut button = |r: Rect, a: Do, back: Option<Color>| {
                if let Some(c) = back {
                    p.fill(r, 11.0, c);
                }
                if over == Some(a) {
                    p.fill(r, 11.0, pal.glow);
                }
                hits.push((r, a));
            };
            match s {
                State::Count(t) => {
                    let left = COUNT.saturating_sub(t.elapsed()).as_secs_f32().ceil().max(1.0) as u32;
                    let (a, b) = (rect(w - 192.0, 9.0, 94.0, 34.0), rect(w - 94.0, 9.0, 85.0, 34.0));
                    button(a, Do::Now, Some(rgb(0xd93d42)));
                    button(b, Do::Cancel, Some(pal.track));
                    p.text(&left.to_string(), rect(0.0, 0.0, w - 192.0, h), style(24.0, 650, pal.text, Align::Center));
                    p.text(tr!("Gravar já"), a, style(13.0, 600, Color::WHITE, Align::Center));
                    p.text(tr!("Cancelar"), b, style(13.0, 600, pal.text, Align::Center));
                }
                State::Rec(r, paused) => {
                    let t = r.time();
                    // A bolinha pisca devagar enquanto grava.
                    let lit = if *paused { 0.0 } else { 0.55 + 0.45 * (t.as_secs_f32() * std::f32::consts::PI).cos() };
                    p.circle(24.0, h / 2.0, 6.0, if *paused { pal.faint } else { rgb(RED).alpha(0.35 + 0.65 * lit) });
                    p.text(&clock(t), rect(42.0, 0.0, 70.0, h), style(17.0, 600, pal.text, Align::Left));
                    let (a, b) = (rect(w - 140.0, 9.0, 40.0, 34.0), rect(w - 94.0, 9.0, 85.0, 34.0));
                    button(a, Do::Pause, Some(pal.track));
                    button(b, Do::Stop, Some(rgb(0xd93d42)));
                    p.icon(if *paused { '\u{E768}' } else { '\u{E769}' }, a, 14.0, pal.text);
                    p.fill(rect(b.x + 16.0, b.cy() - 5.0, 10.0, 10.0), 2.5, Color::WHITE);
                    p.text(tr!("Parar"), rect(b.x + 33.0, b.y, 50.0, b.h), style(13.0, 600, Color::WHITE, Align::Left));
                }
                State::Saving(..) => p.text(tr!("Guardando o vídeo…"), p.area(), style(13.0, 550, pal.text, Align::Center)),
            }
        })?;
        self.hits = hits;
        Ok(())
    }
}

/// `area` é a parte da tela que está sendo gravada, para o contorno e para pôr a pílula na mesma
/// tela. `Ok(None)`: a pessoa desistiu antes de começar.
pub fn run(gfx: &Rc<Gfx>, look: Look, want: Want, area: RECT, outline: bool) -> std::result::Result<Option<Film>, String> {
    unsafe { go(gfx, look, want, area, outline) }.unwrap_or_else(|e| Err(tr!("Não foi possível gravar: {}", e.message())))
}
unsafe fn go(gfx: &Rc<Gfx>, look: Look, want: Want, area: RECT, outline: bool) -> Result<std::result::Result<Option<Film>, String>> {
    QUEUE.take();
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(MonitorFromRect(&area, MONITOR_DEFAULTTONEAREST), &mut i);
    let (k, m) = (look.k, i.rcWork);
    let (w, h) = ((SIZE.0 * k).round() as i32, (SIZE.1 * k).round() as i32);
    let gap = (18.0 * k) as i32;
    // Embaixo da área quando sobra lugar; senão, embaixo da tela.
    let y = if area.bottom + gap + h < m.bottom { area.bottom + gap } else { m.bottom - h - gap };
    let x = ((area.left + area.right - w) / 2).clamp(m.left + 8, (m.right - w - 8).max(m.left + 8));
    let (x, y) = if cfg!(debug_assertions) { (-6000, 100) } else { (x, y) };
    let p = pane(gfx, RECT { left: x, top: y, right: x + w, bottom: y + h }, WINDOW_EX_STYLE(0))?;
    let _edge = if outline { Some(edge(gfx, area)?) } else { None };
    let layer = gfx.layer()?;
    p.root.Children()?.InsertAtTop(&layer.visual)?;
    let time = look.motion.popover();
    let mut b = Bar { layer, look, hits: vec![], over: None };
    let mut s = State::Count(Instant::now());
    b.paint(&s)?;
    fade(&b.layer.visual, Some(0.0), 1.0, time, Duration::ZERO)?;
    let _ = ShowWindow(p.hwnd, SW_SHOWNA);
    SetTimer(Some(p.hwnd), 1, 50, None);
    let mut want = Some(want);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
        for e in QUEUE.take() {
            let at = |x: i32, y: i32| b.hits.iter().find(|q| q.0.contains(x as f32 / k, y as f32 / k)).map(|q| q.1);
            let mut act = None;
            match e {
                Ev::Move(x, y) => {
                    let o = at(x, y);
                    if o != b.over {
                        b.over = o;
                        b.paint(&s)?;
                    }
                }
                Ev::Leave => {
                    b.over = None;
                    b.paint(&s)?;
                }
                // Segurar fora dos botões arrasta a pílula.
                Ev::Down(x, y) if at(x, y).is_none() => {
                    let _ = ReleaseCapture();
                    SendMessageW(p.hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
                }
                Ev::Down(..) => {}
                Ev::Up(x, y) => act = at(x, y),
                Ev::Close => act = Some(if matches!(s, State::Count(_)) { Do::Cancel } else { Do::Stop }),
                Ev::Tick => {
                    if matches!(&s, State::Count(t) if t.elapsed() >= COUNT) {
                        act = Some(Do::Now);
                    }
                    b.paint(&s)?;
                }
            }
            s = match (s, act) {
                (State::Count(_), Some(Do::Cancel)) => return Ok(Ok(None)),
                (State::Count(t), Some(Do::Now)) => match want.take() {
                    Some(w) => State::Rec(Recorder::start(w), false),
                    None => State::Count(t),
                },
                (State::Rec(r, on), Some(Do::Pause)) => {
                    r.pause(!on);
                    State::Rec(r, !on)
                }
                (State::Rec(r, _), Some(Do::Stop)) => {
                    r.stop();
                    State::Saving(r)
                }
                (State::Rec(r, _), _) if r.over() => return Ok(r.end().map(Some)),
                (State::Saving(r), _) if r.over() => return Ok(r.end().map(Some)),
                (s, _) => s,
            };
            if act.is_some() {
                b.over = None;
                b.paint(&s)?;
            }
        }
    }
    // Pediram para o programa terminar: o que foi gravado fica.
    PostQuitMessage(0);
    Ok(match s {
        State::Count(_) => Ok(None),
        State::Rec(r, _) | State::Saving(r) => r.end().map(Some),
    })
}
