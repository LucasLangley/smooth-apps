//! As janelas dos outros programas: onde estão, como pô-las num lugar e quando alguém as arrasta.
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub name: String,
    /// Sem a barra do Windows, em pixels.
    pub work: Rect,
    pub k: f32,
    pub main: bool,
}
pub fn of(r: RECT) -> Rect {
    rect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}
pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn one(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        let mut i = MONITORINFOEXW::default();
        i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let (mut x, mut y) = (96, 96);
        if GetMonitorInfoW(m, &mut i as *mut _ as _).as_bool() {
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            let n = i.szDevice.iter().position(|c| *c == 0).unwrap_or(0);
            // 1: a tela principal.
            let s = Screen { name: String::from_utf16_lossy(&i.szDevice[..n]), work: of(i.monitorInfo.rcWork), k: x as f32 / 96.0, main: i.monitorInfo.dwFlags & 1 != 0 };
            (*(l.0 as *mut Vec<Screen>)).push(s);
        }
        TRUE
    }
    let mut v: Vec<Screen> = vec![];
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(one), LPARAM(&mut v as *mut _ as _)) };
    v.sort_by_key(|s| (!s.main, s.work.x as i32, s.work.y as i32));
    v
}
fn class(h: HWND) -> String {
    let mut b = [0u16; 256];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
/// Uma janela que a pessoa arruma: nada da área de trabalho, da barra, nem painéis.
pub fn plain(h: HWND) -> bool {
    unsafe {
        let mut hid = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut hid as *mut _ as _, 4);
        let (s, x) = (GetWindowLongW(h, GWL_STYLE) as u32, GetWindowLongW(h, GWL_EXSTYLE) as u32);
        IsWindowVisible(h).as_bool() && hid == 0 && x & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 == 0 && s & WS_CHILD.0 == 0 && s & (WS_THICKFRAME | WS_CAPTION).0 != 0 && GetWindow(h, GW_OWNER).unwrap_or_default().is_invalid() && !["Progman", "WorkerW", "Shell_TrayWnd"].contains(&class(h).as_str())
    }
}
/// O que se vê da janela, sem a borda invisível.
pub fn seen(h: HWND) -> Option<Rect> {
    let mut r = RECT::default();
    unsafe { DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32) }.ok()?;
    Some(of(r))
}
pub fn front() -> Option<HWND> {
    let h = unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT) };
    (!h.is_invalid() && plain(h)).then_some(h)
}
/// Põe a parte visível da janela exatamente em `to`.
pub fn place(h: HWND, to: Rect) {
    unsafe {
        if IsZoomed(h).as_bool() || IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        let fixed = GetWindowLongW(h, GWL_STYLE) as u32 & WS_THICKFRAME.0 == 0;
        // Ao passar para uma tela de outra escala a janela muda a própria borda: a segunda vez acerta.
        for _ in 0..2 {
            let mut out = RECT::default();
            let (Some(v), Ok(())) = (seen(h), GetWindowRect(h, &mut out)) else { return };
            let o = of(out);
            let (l, t, r, b) = (v.x - o.x, v.y - o.y, o.right() - v.right(), o.bottom() - v.bottom());
            // Quem não muda de tamanho fica no meio.
            let z = if fixed { to.center(v.w, v.h) } else { to };
            let _ = SetWindowPos(h, None, (z.x - l).round() as i32, (z.y - t).round() as i32, (z.w + l + r).round() as i32, (z.h + t + b).round() as i32, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
            if seen(h).is_some_and(|v| (v.x - z.x).abs() + (v.right() - z.right()).abs() < 2.0) {
                break;
            }
        }
    }
}
pub fn down(k: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(k.0 as i32) < 0 }
}
pub fn mouse() -> (f32, f32) {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x as f32, p.y as f32)
}

// ---- quando alguém arrasta uma janela --------------------------------------------------------

thread_local! {
    static HOME: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static HEARD: RefCell<Vec<(bool, isize)>> = const { RefCell::new(vec![]) };
}
extern "system" fn heard(_: HWINEVENTHOOK, e: u32, h: HWND, obj: i32, _: i32, _: u32, _: u32) {
    if obj == 0 && !h.is_invalid() {
        HEARD.with_borrow_mut(|v| v.push((e == EVENT_SYSTEM_MOVESIZESTART, h.0 as isize)));
        let _ = unsafe { PostMessageW(Some(HOME.get()), smooth_base::win::WAKE, WPARAM(0), LPARAM(0)) };
    }
}
/// Avisa quando se começa e se termina de arrastar qualquer janela. Só ouve: nada entra nos
/// outros programas.
pub struct Ears(HWINEVENTHOOK);
impl Ears {
    pub fn new(home: HWND) -> Ears {
        HOME.set(home);
        Ears(unsafe { SetWinEventHook(EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND, None, Some(heard), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) })
    }
}
impl Drop for Ears {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}
pub fn moves() -> Vec<(bool, isize)> {
    HEARD.take()
}

// ---- arrumações guardadas ---------------------------------------------------------------------

/// Uma janela numa arrumação. Do título guarda-se só um número: ele pode ter algo particular.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub exe: String,
    class: String,
    title: u64,
    screen: String,
    /// Em partes da tela, de 0 a 1.
    r: Rect,
    max: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub name: String,
    pub all: Vec<Spot>,
}
fn number(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}
/// Sem os sinais que separam as coisas no arquivo.
pub fn clean(s: &str) -> String {
    s.chars().map(|c| if ",;|\t\r\n=".contains(c) { '_' } else { c }).collect()
}
fn exe(h: HWND) -> String {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut b = [0u16; 1024];
        let mut n = 1024;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        let s = if ok { String::from_utf16_lossy(&b[..n as usize]) } else { String::new() };
        clean(s.rsplit('\\').next().unwrap_or("").trim_end_matches(".exe"))
    }
}
fn title(h: HWND) -> String {
    let mut b = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
fn open(own: HWND) -> Vec<HWND> {
    unsafe extern "system" fn one(h: HWND, l: LPARAM) -> BOOL {
        (*(l.0 as *mut Vec<HWND>)).push(h);
        TRUE
    }
    let mut v = vec![];
    let _ = unsafe { EnumWindows(Some(one), LPARAM(&mut v as *mut _ as _)) };
    v.retain(|h| *h != own && plain(*h) && !title(*h).is_empty());
    v
}
fn home<'a>(all: &'a [Screen], r: Rect) -> Option<&'a Screen> {
    let share = |s: &Screen| (r.right().min(s.work.right()) - r.x.max(s.work.x)).max(0.0) * (r.bottom().min(s.work.bottom()) - r.y.max(s.work.y)).max(0.0);
    all.iter().max_by(|a, b| share(a).total_cmp(&share(b)))
}
fn spot(h: HWND, all: &[Screen]) -> Option<Spot> {
    let r = seen(h)?;
    let s = home(all, r)?;
    let w = s.work;
    let max = unsafe { IsZoomed(h).as_bool() };
    Some(Spot { exe: exe(h), class: clean(&class(h)), title: number(&title(h)), screen: clean(&s.name), r: rect((r.x - w.x) / w.w, (r.y - w.y) / w.h, r.w / w.w, r.h / w.h), max })
}
/// Onde estão as janelas agora. As minimizadas não contam.
pub fn now(own: HWND, name: String) -> Room {
    let s = screens();
    Room { name, all: open(own).into_iter().filter(|h| !unsafe { IsIconic(*h).as_bool() }).filter_map(|h| spot(h, &s)).filter(|s| !s.exe.is_empty()).collect() }
}
/// Qual janela aberta vai para cada lugar: primeiro a de mesmo título, depois a do mesmo programa.
fn pair(want: &[Spot], have: &[Spot]) -> Vec<Option<usize>> {
    let mut used = vec![false; have.len()];
    let mut out = vec![None; want.len()];
    for same in [true, false] {
        for (i, w) in want.iter().enumerate() {
            if out[i].is_none() {
                out[i] = (0..have.len()).find(|j| !used[*j] && have[*j].exe == w.exe && have[*j].class == w.class && (!same || have[*j].title == w.title));
                if let Some(j) = out[i] {
                    used[j] = true;
                }
            }
        }
    }
    out
}
/// Põe tudo de volta. Devolve quantas janelas estavam abertas.
pub fn restore(own: HWND, room: &Room) -> usize {
    let s = screens();
    let (hs, have): (Vec<HWND>, Vec<Spot>) = open(own).into_iter().filter_map(|h| Some((h, spot(h, &s)?))).unzip();
    let v = pair(&room.all, &have);
    for (w, j) in room.all.iter().zip(&v) {
        let Some(h) = j.map(|j| hs[j]) else { continue };
        let Some(m) = s.iter().find(|s| clean(&s.name) == w.screen).or(s.first()) else { continue };
        let a = m.work;
        place(h, rect(a.x + w.r.x * a.w, a.y + w.r.y * a.h, w.r.w * a.w, w.r.h * a.h));
        if w.max {
            let _ = unsafe { ShowWindowAsync(h, SW_MAXIMIZE) };
        }
    }
    v.iter().flatten().count()
}
impl Room {
    pub fn text(&self) -> String {
        let one = |s: &Spot| format!("{},{},{},{},{:.5},{:.5},{:.5},{:.5},{}", s.exe, s.class, s.title, s.screen, s.r.x, s.r.y, s.r.w, s.r.h, s.max as u8);
        format!("{}|{}", self.name, self.all.iter().map(one).collect::<Vec<_>>().join(";"))
    }
    pub fn read(s: &str) -> Option<Room> {
        let (name, rest) = s.split_once('|')?;
        let one = |s: &str| {
            let v: Vec<&str> = s.split(',').collect();
            let n = |i: usize| v.get(i)?.parse::<f32>().ok().filter(|n| (-20.0..20.0).contains(n));
            Some(Spot { exe: v.first()?.to_string(), class: v.get(1)?.to_string(), title: v.get(2)?.parse().ok()?, screen: v.get(3)?.to_string(), r: rect(n(4)?, n(5)?, n(6)?, n(7)?), max: v.get(8)? == &"1" })
        };
        Some(Room { name: name.into(), all: rest.split(';').filter_map(one).collect() })
    }
    /// Os programas, sem repetir.
    pub fn programs(&self) -> Vec<(String, usize)> {
        let mut v: Vec<(String, usize)> = vec![];
        for s in &self.all {
            match v.iter_mut().find(|x| x.0 == s.exe) {
                Some(x) => x.1 += 1,
                None => v.push((s.exe.clone(), 1)),
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(exe: &str, title: &str, x: f32) -> Spot {
        Spot { exe: exe.into(), class: "C".into(), title: number(title), screen: "1".into(), r: rect(x, 0.0, 0.5, 1.0), max: false }
    }
    #[test]
    fn guarda_e_combina() {
        let r = Room { name: "Trabalho".into(), all: vec![s("a", "um", 0.0), s("a", "dois", 0.5), s("b", "x", 0.25)] };
        assert_eq!(Room::read(&r.text()), Some(r.clone()));
        assert_eq!(r.programs(), [("a".into(), 2), ("b".into(), 1)]);
        assert_eq!(pair(&r.all, &[s("a", "dois", 0.0), s("a", "outro", 0.0)]), [Some(1), Some(0), None]);
        assert_eq!(Room::read("sem barra"), None);
        assert_eq!(clean("a,b|c"), "a_b_c");
    }
    #[test]
    fn poe_uma_janela_no_lugar() {
        unsafe {
            extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
                unsafe { DefWindowProcW(h, m, w, l) }
            }
            let c = w!("SmoothZonesTeste");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: c, ..Default::default() });
            // Longe da tela, para ninguém ver.
            for (style, fixed) in [(WS_OVERLAPPEDWINDOW, false), (WS_CAPTION | WS_SYSMENU, true)] {
                let h = CreateWindowExW(WINDOW_EX_STYLE(0), c, w!("teste"), style, -9000, 100, 640, 480, None, None, None, None).unwrap();
                let _ = ShowWindow(h, SW_SHOWNA);
                assert!(plain(h));
                let to = rect(-8000.0, 200.0, 800.0, 500.0);
                let was = seen(h).unwrap();
                place(h, to);
                let r = seen(h).unwrap();
                if fixed {
                    assert_eq!((r.w, r.h), (was.w, was.h));
                    assert!((r.cx() - to.cx()).abs() <= 1.0 && (r.cy() - to.cy()).abs() <= 1.0, "{r:?}");
                } else {
                    assert_eq!(r, to);
                }
                let _ = DestroyWindow(h);
            }
        }
    }
}
