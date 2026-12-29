//! A janela e as mensagens dela. O procedimento da janela só anota o que aconteceu; quem age é o
//! programa, logo em seguida, para nada ser chamado de volta no meio de outra coisa.
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, Shell_NotifyIconW, HDROP, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_USER, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Pontos em pixels da área da janela.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ev {
    Move(i32, i32),
    Leave,
    Down(i32, i32),
    Double(i32, i32),
    Up(i32, i32),
    /// Botão direito: apertou, soltou. E o do meio.
    Right(i32, i32),
    Menu(i32, i32),
    Middle(i32, i32),
    /// Clicaram na faixa que arrasta a janela.
    Away,
    /// Algo mudou na pasta à vista.
    Changed,
    /// Alguém copiou outra coisa.
    Clip,
    Lost,
    /// Botões laterais do mouse: voltar e avançar.
    Side(bool),
    /// O conteúdo rolou; `Desk::unrolled` diz onde está.
    Scrolled,
    /// Abriu ou fechou um menu ou uma pergunta; `Desk::over` diz onde.
    Covered,
    /// Quanto girou, e onde está o ponteiro.
    Wheel(i32, i32, i32),
    Key(u16),
    Char(char),
    /// Uma letra com Alt; só chega a quem pediu com `alt`.
    Alt(char),
    Size(i32, i32),
    Dpi(u32),
    Active(bool),
    /// Tema, papel de parede ou animações mudaram.
    Settings,
    Display,
    Devices,
    /// A tela foi bloqueada, para quem pediu com `guard`, ou o computador vai dormir.
    Locked,
    /// Um trabalho de outra thread terminou.
    Wake,
    Timer(usize),
    /// O ponteiro está sobre o botão de maximizar, que o Windows trata como parte da moldura.
    MaxHover(bool),
    MaxClick,
    /// Soltaram arquivos na janela, ou outra cópia do programa os mandou: `win::dropped()` diz quais.
    Drop,
    /// Clicaram no desenho perto do relógio do Windows; `true` com o botão direito.
    Tray(bool),
    /// Um atalho pedido com `RegisterHotKey`, de qualquer lugar do Windows.
    Hot(usize),
    /// A barra do Smooth pediu outro volume, com ou sem som. Só chega a quem chamou `win::dial`.
    Dial(f32, bool),
    Closing,
}

pub const WAKE: u32 = WM_APP + 1;
/// O atualizador pede que o programa feche de verdade, e não só esconda a janela.
pub const LEAVE: u32 = WM_APP + 40;
pub const CHANGED: u32 = WM_APP + 2;
const TRAY: u32 = WM_APP + 3;
/// Altura da faixa que arrasta a janela, sem escala.
pub const CAPTION: f32 = 56.0;

thread_local! {
    static LEAVING: Cell<bool> = const { Cell::new(false) };
    static DROPPED: RefCell<Vec<PathBuf>> = const { RefCell::new(vec![]) };
    static QUEUE: RefCell<VecDeque<Ev>> = const { RefCell::new(VecDeque::new()) };
    /// O número da mensagem do volume, e o que responder a quem pergunta.
    static DIAL: Cell<(u32, usize)> = const { Cell::new((0, 0)) };
    /// A janela de outro programa que acompanha esta, e a que distância do canto dela.
    static GUEST: Cell<Option<(HWND, i32, i32)>> = const { Cell::new(None) };
    static WATCHED: Cell<bool> = const { Cell::new(false) };
    static HIGH: Cell<u16> = const { Cell::new(0) };
    static ALT: Cell<bool> = const { Cell::new(false) };
    static CURSOR: Cell<Cursor> = const { Cell::new(Cursor::Arrow) };
    static PUMP: Cell<fn()> = const { Cell::new(|| {}) };
    static MIN: Cell<(f32, f32)> = const { Cell::new((780.0, 480.0)) };
    /// Em tela cheia: onde a janela estava, e o estilo dela.
    /// É o chão da tela, e se agora está por cima, com a área de trabalho à mostra.
    static FLOOR: Cell<bool> = const { Cell::new(false) };
    static RAISED: Cell<bool> = const { Cell::new(false) };
    static FULL: Cell<Option<(WINDOWPLACEMENT, RECT, isize)>> = const { Cell::new(None) };
    /// Lugares clicáveis dentro da faixa de arrastar, e o botão de maximizar.
    static SPOTS: RefCell<Vec<RECT>> = const { RefCell::new(vec![]) };
    static MAX: Cell<RECT> = const { Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }) };
    static MAX_DOWN: Cell<bool> = const { Cell::new(false) };
    static MAX_OVER: Cell<bool> = const { Cell::new(false) };
}

/// Como o ponteiro aparece dentro da janela.
#[derive(Clone, Copy, PartialEq)]
pub enum Cursor {
    Arrow,
    Text,
    /// Levando a foto.
    Carry,
    Hidden,
}

/// O que muda de um programa para outro.
pub struct Kind {
    pub class: PCWSTR,
    pub title: PCWSTR,
    /// Sem escala.
    pub size: (f32, f32),
    pub min: (f32, f32),
    /// Trata o que está na fila; chamada depois de cada mensagem.
    pub pump: fn(),
}

fn push(e: Ev) {
    QUEUE.with_borrow_mut(|q| {
        // Do movimento e do tamanho só interessa o último.
        let same = matches!((q.back(), &e), (Some(Ev::Move(..)), Ev::Move(..)) | (Some(Ev::Size(..)), Ev::Size(..)) | (Some(Ev::Wake), Ev::Wake) | (Some(Ev::Changed), Ev::Changed));
        if same {
            q.pop_back();
        }
        q.push_back(e);
    });
}
pub fn next() -> Option<Ev> {
    QUEUE.with_borrow_mut(|q| q.pop_front())
}
/// Se quem mandou fechar foi o atualizador.
pub fn leaving() -> bool {
    LEAVING.get()
}
/// Diz à moldura onde há botões dentro da faixa de arrastar.
pub fn spots(all: Vec<RECT>, max: RECT) {
    SPOTS.set(all);
    MAX.set(max);
}
pub fn text_cursor(on: bool) {
    CURSOR.set(if on { Cursor::Text } else { Cursor::Arrow });
}
/// Troca o ponteiro já, sem esperar que ele se mova.
pub fn cursor(c: Cursor) {
    if CURSOR.replace(c) != c {
        show_cursor();
    }
}
fn show_cursor() {
    let id = match CURSOR.get() {
        Cursor::Arrow => IDC_ARROW,
        Cursor::Text => IDC_IBEAM,
        Cursor::Carry => IDC_SIZEALL,
        Cursor::Hidden => {
            unsafe { SetCursor(None) };
            return;
        }
    };
    unsafe {
        if let Ok(c) = LoadCursorW(None, id) {
            SetCursor(Some(c));
        }
    }
}

pub fn is_full() -> bool {
    FULL.get().is_some()
}
/// Cobre a tela em que está, ou volta para onde estava.
pub fn full(h: HWND, on: bool) {
    unsafe {
        let corner = |c: DWM_WINDOW_CORNER_PREFERENCE| {
            let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &c as *const _ as _, 4);
        };
        if on && !is_full() {
            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let mut was = RECT::default();
            if GetWindowPlacement(h, &mut p).is_err() || GetWindowRect(h, &mut was).is_err() {
                return;
            }
            // Fora de todas as telas, como nos testes, ela não pula para nenhuma.
            if !GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONULL), &mut i).as_bool() {
                i.rcMonitor = was;
            }
            let s = GetWindowLongPtrW(h, GWL_STYLE);
            FULL.set(Some((p, was, s)));
            corner(DWMWCP_DONOTROUND);
            SetWindowLongPtrW(h, GWL_STYLE, s & !(WS_OVERLAPPEDWINDOW.0 as isize));
            let r = i.rcMonitor;
            let _ = SetWindowPos(h, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
        } else if let (false, Some((p, was, s))) = (on, FULL.take()) {
            corner(DWMWCP_ROUND);
            SetWindowLongPtrW(h, GWL_STYLE, s);
            let keep = if IsZoomed(h).as_bool() {
                let _ = SetWindowPlacement(h, &p);
                SWP_NOMOVE | SWP_NOSIZE
            } else {
                Default::default()
            };
            let _ = SetWindowPos(h, None, was.left, was.top, was.right - was.left, was.bottom - was.top, keep | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
        }
    }
}

fn dpi(h: HWND) -> f32 {
    unsafe { GetDpiForWindow(h).max(96) as f32 / 96.0 }
}
pub fn scale(h: HWND) -> f32 {
    dpi(h)
}
fn inside(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

unsafe fn hit(h: HWND, l: LPARAM) -> u32 {
    unsafe {
        let mut p = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
        let _ = ScreenToClient(h, &mut p);
        let mut c = RECT::default();
        let _ = GetClientRect(h, &mut c);
        if is_full() || FLOOR.get() {
            return HTCLIENT;
        }
        if inside(&MAX.get(), p.x, p.y) {
            return HTMAXBUTTON;
        }
        let k = dpi(h);
        if !IsZoomed(h).as_bool() {
            let e = (6.0 * k) as i32;
            let (left, right) = (p.x < e, p.x >= c.right - e);
            let (top, bottom) = (p.y < e, p.y >= c.bottom - e);
            match (left, right, top, bottom) {
                (true, _, true, _) => return HTTOPLEFT,
                (_, true, true, _) => return HTTOPRIGHT,
                (true, _, _, true) => return HTBOTTOMLEFT,
                (_, true, _, true) => return HTBOTTOMRIGHT,
                (true, ..) => return HTLEFT,
                (_, true, ..) => return HTRIGHT,
                (_, _, true, _) => return HTTOP,
                (_, _, _, true) => return HTBOTTOM,
                _ => {}
            }
        }
        let free = !SPOTS.with_borrow(|s| s.iter().any(|r| inside(r, p.x, p.y)));
        if p.y < (CAPTION * k) as i32 && free {
            HTCAPTION
        } else {
            HTCLIENT
        }
    }
}

fn max_over(on: bool) {
    if MAX_OVER.replace(on) != on {
        push(Ev::MaxHover(on));
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let r = message(h, m, w, l);
        // Enquanto a janela é arrastada o Windows tem um laço só dele; por isso agir já aqui.
        PUMP.get()();
        r
    }
}

unsafe fn message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let (x, y) = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
        match m {
            WM_NCCALCSIZE if w.0 != 0 => {
                if IsZoomed(h).as_bool() && !is_full() {
                    // Maximizada, a janela passa da tela pela espessura da moldura.
                    let d = GetDpiForWindow(h);
                    let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, d);
                    let (bx, by) = (GetSystemMetricsForDpi(SM_CXSIZEFRAME, d) + pad, GetSystemMetricsForDpi(SM_CYSIZEFRAME, d) + pad);
                    let p = &mut *(l.0 as *mut NCCALCSIZE_PARAMS);
                    p.rgrc[0].left += bx;
                    p.rgrc[0].right -= bx;
                    p.rgrc[0].top += by;
                    p.rgrc[0].bottom -= by;
                }
            }
            WM_NCHITTEST => return LRESULT(hit(h, l) as isize),
            WM_NCMOUSEMOVE => {
                max_over(w.0 as u32 == HTMAXBUTTON);
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
                return DefWindowProcW(h, m, w, l);
            }
            WM_NCMOUSELEAVE => {
                max_over(false);
                MAX_DOWN.set(false);
                return DefWindowProcW(h, m, w, l);
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if w.0 as u32 == HTMAXBUTTON => MAX_DOWN.set(true),
            WM_NCLBUTTONUP if w.0 as u32 == HTMAXBUTTON => {
                if MAX_DOWN.replace(false) {
                    push(Ev::MaxClick);
                }
            }
            WM_MOUSEMOVE => {
                max_over(false);
                if !WATCHED.replace(true) {
                    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut t);
                }
                push(Ev::Move(x, y));
            }
            WM_MOUSELEAVE => {
                WATCHED.set(false);
                // Nos testes o ponteiro de verdade nunca está na janela; na versão final isto não existe.
                if !cfg!(debug_assertions) {
                    push(Ev::Leave);
                }
            }
            WM_LBUTTONDOWN => {
                SetCapture(h);
                push(Ev::Down(x, y));
            }
            WM_LBUTTONDBLCLK => {
                SetCapture(h);
                push(Ev::Double(x, y));
            }
            WM_LBUTTONUP => {
                push(Ev::Up(x, y));
                let _ = ReleaseCapture();
            }
            WM_RBUTTONDOWN => push(Ev::Right(x, y)),
            WM_RBUTTONUP => push(Ev::Menu(x, y)),
            WM_MBUTTONUP => push(Ev::Middle(x, y)),
            WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN => {
                push(Ev::Away);
                PUMP.get()();
                return DefWindowProcW(h, m, w, l);
            }
            WM_CLIPBOARDUPDATE => push(Ev::Clip),
            CHANGED => push(Ev::Changed),
            WM_CAPTURECHANGED => push(Ev::Lost),
            WM_XBUTTONDOWN => {
                push(Ev::Side((w.0 >> 16) as u16 == 1));
                return LRESULT(1);
            }
            WM_MOUSEWHEEL => {
                let mut p = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
                let _ = ScreenToClient(h, &mut p);
                push(Ev::Wheel((w.0 >> 16) as i16 as i32, p.x, p.y));
            }
            WM_KEYDOWN => push(Ev::Key(w.0 as u16)),
            WM_SYSKEYDOWN => {
                // Alt com as setas ou Enter é nosso, e Shift+F10; o resto (Alt+F4, Alt+Espaço) é do Windows.
                if [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_RETURN].iter().any(|k| k.0 as usize == w.0) || w.0 == VK_F10.0 as usize && (held(VK_SHIFT) || ALT.get()) {
                    push(Ev::Key(w.0 as u16));
                } else {
                    return DefWindowProcW(h, m, w, l);
                }
            }
            // Alt+Enter faria um bipe.
            WM_SYSCHAR if w.0 == 13 => {}
            // Alt+Espaço continua a abrir o menu da janela.
            WM_SYSCHAR if ALT.get() && w.0 != 32 => {
                if let Some(c) = char::from_u32(w.0 as u32) {
                    push(Ev::Alt(c));
                }
            }
            WM_CHAR => {
                let u = w.0 as u16;
                if (0xD800..0xDC00).contains(&u) {
                    HIGH.set(u);
                } else {
                    let two = [HIGH.take(), u];
                    let s = if (0xDC00..0xE000).contains(&u) { &two[..] } else { &two[1..] };
                    if let Some(Ok(c)) = char::decode_utf16(s.iter().copied()).next() {
                        push(Ev::Char(c));
                    }
                }
            }
            WM_SETCURSOR if (l.0 & 0xffff) as u32 == HTCLIENT => {
                show_cursor();
                return LRESULT(1);
            }
            WM_MOVE => {
                if let Some((g, dx, dy)) = GUEST.get().filter(|_| !IsIconic(h).as_bool()) {
                    let mut p = POINT::default();
                    let _ = ClientToScreen(h, &mut p);
                    let _ = SetWindowPos(g, None, p.x + dx, p.y + dy, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
                }
                return DefWindowProcW(h, m, w, l);
            }
            WM_SIZE => {
                if w.0 as u32 != SIZE_MINIMIZED {
                    push(Ev::Size(x & 0xffff, y & 0xffff));
                }
            }
            WM_WINDOWPOSCHANGING if FLOOR.get() && !cfg!(debug_assertions) => {
                // Clicar nela não a põe por cima dos programas.
                let p = &mut *(l.0 as *mut WINDOWPOS);
                if !p.flags.contains(SWP_NOZORDER) && !RAISED.get() {
                    p.hwndInsertAfter = HWND_BOTTOM;
                }
            }
            WM_GETMINMAXINFO => {
                let k = dpi(h);
                let i = &mut *(l.0 as *mut MINMAXINFO);
                let (w, h) = MIN.get();
                i.ptMinTrackSize = POINT { x: (w * k) as i32, y: (h * k) as i32 };
            }
            WM_DPICHANGED => {
                let r = &*(l.0 as *const RECT);
                push(Ev::Dpi(w.0 as u32 & 0xffff));
                // O chão já sabe o lugar dele.
                if FLOOR.get() {
                    return LRESULT(0);
                }
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_ACTIVATE => {
                push(Ev::Active(w.0 & 0xffff != 0));
                return DefWindowProcW(h, m, w, l);
            }
            WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => push(Ev::Settings),
            WM_DISPLAYCHANGE => push(Ev::Display),
            WM_DEVICECHANGE => push(Ev::Devices),
            WM_WTSSESSION_CHANGE if w.0 as u32 == WTS_SESSION_LOCK => push(Ev::Locked),
            WM_POWERBROADCAST if w.0 as u32 == PBT_APMSUSPEND => push(Ev::Locked),
            WM_TIMER => push(Ev::Timer(w.0)),
            WAKE => push(Ev::Wake),
            TRAY if [WM_LBUTTONUP, WM_RBUTTONUP, NIN_BALLOONUSERCLICK].contains(&(l.0 as u32)) => push(Ev::Tray(l.0 as u32 == WM_RBUTTONUP)),
            WM_ERASEBKGND => return LRESULT(1),
            WM_DROPFILES => {
                let d = HDROP(w.0 as _);
                for i in 0..DragQueryFileW(d, u32::MAX, None) {
                    let mut b = vec![0u16; DragQueryFileW(d, i, None) as usize + 1];
                    let n = DragQueryFileW(d, i, Some(&mut b)) as usize;
                    DROPPED.with_borrow_mut(|v| v.push(HSTRING::from_wide(&b[..n]).to_os_string().into()));
                }
                DragFinish(d);
                push(Ev::Drop);
            }
            WM_COPYDATA => {
                let c = &*(l.0 as *const COPYDATASTRUCT);
                if c.dwData == HAND {
                    let b = std::slice::from_raw_parts(c.lpData as *const u16, if c.lpData.is_null() { 0 } else { c.cbData as usize / 2 });
                    if !b.is_empty() {
                        DROPPED.with_borrow_mut(|v| v.push(HSTRING::from_wide(b).to_os_string().into()));
                    }
                    push(Ev::Drop);
                    return LRESULT(1);
                }
            }
            WM_HOTKEY => push(Ev::Hot(w.0)),
            m if m == DIAL.get().0 && m != 0 => {
                if let Some((v, mute)) = undialled(w.0) {
                    push(Ev::Dial(v, mute));
                }
                return LRESULT(DIAL.get().1 as isize);
            }
            WM_CLOSE => push(Ev::Closing),
            LEAVE => {
                LEAVING.set(true);
                push(Ev::Closing);
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}

/// Diz à barra do Smooth o volume deste programa, e passa a aceitar o que ela pedir (`Ev::Dial`). O volume vai em centésimos
/// mais um, para que zero seja só uma pergunta, e com mil a mais quando está sem som.
/// A janela de outro programa passa a andar junto com esta, a partir de onde está agora.
pub fn guest(h: HWND, g: Option<HWND>) {
    let mut p = POINT::default();
    let mut r = RECT::default();
    unsafe {
        let _ = ClientToScreen(h, &mut p);
    }
    GUEST.set(g.filter(|g| unsafe { GetWindowRect(*g, &mut r) }.is_ok()).map(|g| (g, r.left - p.x, r.top - p.y)));
}
pub fn dial(volume: f32, mute: bool) {
    let id = match DIAL.get().0 {
        0 => unsafe { RegisterWindowMessageW(w!("SmoothMusicVolume")) },
        id => id,
    };
    DIAL.set((id, dialled(volume, mute)));
}
fn dialled(volume: f32, mute: bool) -> usize {
    (volume.clamp(0.0, 1.0) * 100.0).round() as usize + 1 + if mute { 1000 } else { 0 }
}
fn undialled(n: usize) -> Option<(f32, bool)> {
    (n > 0).then(|| ((n % 1000).saturating_sub(1).min(100) as f32 / 100.0, n > 1000))
}

const HAND: usize = 0x536d;
pub fn dropped() -> Vec<PathBuf> {
    DROPPED.take()
}
/// Alt com uma letra chega como `Ev::Alt`, em vez de procurar um menu que não há.
pub fn alt(on: bool) {
    ALT.set(on);
}
/// Aceita arquivos soltos em cima da janela.
/// Pede `Ev::Locked` quando a tela for bloqueada.
pub fn guard(h: HWND) {
    unsafe {
        let _ = windows::Win32::System::RemoteDesktop::WTSRegisterSessionNotification(h, 0);
    }
}
/// Tira a janela de prints, gravações e telas compartilhadas; quem está na frente do monitor não nota.
pub fn private(h: HWND, on: bool) {
    unsafe {
        let _ = SetWindowDisplayAffinity(h, if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE });
    }
}
pub fn accept(h: HWND) {
    unsafe { DragAcceptFiles(h, true) }
}
/// Se o programa já está aberto, manda o arquivo para ele e o traz para a frente.
pub fn hand_over(class: &str, file: Option<&Path>) -> bool {
    hand_text(class, file.map(|f| std::path::absolute(f).unwrap_or(f.into()).into_os_string()).unwrap_or_default())
}
/// O mesmo com um texto qualquer, que chega sem mudar nada.
pub fn hand_text(class: &str, text: std::ffi::OsString) -> bool {
    // Nos testes, a cópia de teste não pode falar com a da pessoa.
    if cfg!(debug_assertions) {
        return false;
    }
    let Ok(h) = (unsafe { FindWindowW(&HSTRING::from(class), None) }) else { return false };
    tell(h, &text) && {
        show(h);
        true
    }
}
/// Manda um texto a uma janela nossa, que o recebe como se o tivessem soltado nela.
pub fn tell(h: HWND, text: &std::ffi::OsStr) -> bool {
    unsafe {
        let s: Vec<u16> = HSTRING::from(text).to_vec();
        let c = COPYDATASTRUCT { dwData: HAND, cbData: s.len() as u32 * 2, lpData: s.as_ptr() as _ };
        let mut r = 0;
        SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&c as *const _ as _), SMTO_ABORTIFHUNG, 3000, Some(&mut r)).0 != 0 && r == 1
    }
}
/// Traz a janela para a frente, esteja escondida ou minimizada.
pub fn show(h: HWND) {
    unsafe {
        // Uma cópia de teste não tira a pessoa do que ela está fazendo.
        if cfg!(debug_assertions) {
            let _ = ShowWindow(h, SW_SHOWNA);
            return;
        }
        let _ = ShowWindow(h, if IsIconic(h).as_bool() { SW_RESTORE } else { SW_SHOW });
        let _ = SetForegroundWindow(h);
    }
}
pub fn hide(h: HWND) {
    unsafe {
        let _ = ShowWindow(h, SW_HIDE);
    }
}
/// Some e volta sem animação, e não sai em capturas de tela.
pub fn unseen(h: HWND, on: bool) {
    unsafe {
        let quick = BOOL::from(on);
        let _ = DwmSetWindowAttribute(h, DWMWA_TRANSITIONS_FORCEDISABLED, &quick as *const _ as _, 4);
        let _ = SetWindowDisplayAffinity(h, if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE });
    }
}
/// Dá para ver a janela: nem escondida nem minimizada.
pub fn seen(h: HWND) -> bool {
    unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() }
}
/// Põe, atualiza ou tira o desenho perto do relógio do Windows.
pub fn tray(h: HWND, tip: Option<&str>) {
    if cfg!(debug_assertions) {
        return;
    }
    unsafe {
        let mut n = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP, uCallbackMessage: TRAY, ..Default::default() };
        let Some(tip) = tip else {
            let _ = Shell_NotifyIconW(NIM_DELETE, &n);
            return;
        };
        for (i, u) in tip.encode_utf16().take(127).enumerate() {
            n.szTip[i] = u;
        }
        n.hIcon = GetModuleHandleW(None).ok().and_then(|m| LoadIconW(Some(m.into()), PCWSTR(1 as _)).ok()).unwrap_or_default();
        if !Shell_NotifyIconW(NIM_MODIFY, &n).as_bool() {
            let _ = Shell_NotifyIconW(NIM_ADD, &n);
        }
    }
}
/// Uma notificação do Windows. O desenho perto do relógio precisa já estar lá, e clicar nela chega
/// como um clique nele.
pub fn note(h: HWND, title: &str, text: &str) {
    if cfg!(debug_assertions) {
        return;
    }
    let mut n = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, uFlags: NIF_INFO, dwInfoFlags: NIIF_USER, ..Default::default() };
    for (i, u) in title.encode_utf16().take(63).enumerate() {
        n.szInfoTitle[i] = u;
    }
    for (i, u) in text.encode_utf16().take(255).enumerate() {
        n.szInfo[i] = u;
    }
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &n) };
}
/// O menu do desenho perto do relógio. Tem um laço só dele: chamar por `Desk::modal`.
pub fn tray_menu(h: HWND, all: &[&str]) -> Option<usize> {
    unsafe {
        let m = CreatePopupMenu().ok()?;
        for (i, s) in all.iter().enumerate() {
            let _ = AppendMenuW(m, MF_STRING, i + 1, &HSTRING::from(*s));
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(h);
        let r = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, h, None);
        let _ = DestroyMenu(m);
        (r.0 as usize).checked_sub(1)
    }
}

/// Faz da janela um painel: por cima das outras, fora da barra de tarefas, sem mudar de tamanho.
/// `at` é o canto de cima, em pixels da tela; ele é puxado para caber na tela em que cai.
pub fn panel(h: HWND, at: (i32, i32), size: (f32, f32)) {
    unsafe {
        SetWindowLongPtrW(h, GWL_STYLE, GetWindowLongPtrW(h, GWL_STYLE) & !((WS_THICKFRAME | WS_MAXIMIZEBOX | WS_MINIMIZEBOX).0 as isize));
        SetWindowLongPtrW(h, GWL_EXSTYLE, GetWindowLongPtrW(h, GWL_EXSTYLE) | (WS_EX_TOOLWINDOW | WS_EX_TOPMOST).0 as isize);
        let mon = MonitorFromPoint(POINT { x: at.0, y: at.1 }, MONITOR_DEFAULTTONEAREST);
        let (a, k) = area_of(mon);
        let (w, hh) = ((size.0 * k) as i32, (size.1 * k) as i32);
        let x = at.0.clamp(a.left + 8, (a.right - w - 8).max(a.left + 8));
        let y = at.1.clamp(a.top + 8, (a.bottom - hh - 8).max(a.top + 8));
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, w, hh, SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
}
fn area_of(mon: HMONITOR) -> (RECT, f32) {
    unsafe {
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut i);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        (i.rcWork, dx as f32 / 96.0)
    }
}
/// A área livre da tela onde está o ponteiro, e a escala dela.
pub fn work_area() -> (RECT, f32) {
    unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        area_of(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST))
    }
}

/// Cria a janela, ainda escondida.
pub fn create(kind: Kind) -> Result<HWND> {
    PUMP.set(kind.pump);
    MIN.set(kind.min);
    let size = kind.size;
    unsafe {
        let hi = GetModuleHandleW(None)?;
        let icon = LoadIconW(Some(hi.into()), PCWSTR(1 as _)).or_else(|_| LoadIconW(None, IDI_APPLICATION))?;
        let wc = WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(proc), hInstance: hi.into(), lpszClassName: kind.class, hCursor: LoadCursorW(None, IDC_ARROW)?, hIcon: icon, ..Default::default() };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::from_thread());
        }
        // Na tela onde está o ponteiro, no meio da área livre.
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let mon = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut i);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let k = dx as f32 / 96.0;
        let a = i.rcWork;
        let w = ((size.0 * k) as i32).min((a.right - a.left) * 94 / 100);
        let hh = ((size.1 * k) as i32).min((a.bottom - a.top) * 94 / 100);
        let (x, y) = (a.left + (a.right - a.left - w) / 2, a.top + (a.bottom - a.top - hh) / 2);
        let h = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, kind.class, kind.title, WS_OVERLAPPEDWINDOW, x, y, w, hh, None, None, Some(hi.into()), None)?;
        let on = BOOL(1);
        let _ = DwmSetWindowAttribute(h, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND as *const _ as _, 4);
        // Faz o Windows recalcular a moldura já sem a barra de título dele.
        SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE)?;
        Ok(h)
    }
}
/// A área livre e a escala de cada tela: a principal primeiro, as outras da esquerda para a direita.
pub fn screens() -> Vec<(RECT, f32)> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        (*(l.0 as *mut Vec<HMONITOR>)).push(m);
        BOOL(1)
    }
    unsafe {
        let main = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut all: Vec<HMONITOR> = vec![];
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut all as *mut _ as isize));
        if !all.contains(&main) {
            all.push(main);
        }
        let mut v: Vec<_> = all.into_iter().map(|m| (m != main, area_of(m))).collect();
        v.sort_by_key(|(other, (r, _))| (*other, r.left, r.top));
        v.into_iter().map(|x| x.1).collect()
    }
}
/// Faz da janela o chão das telas: sem moldura, embaixo de todas as outras, em `r`.
pub fn floor(h: HWND, r: RECT) {
    unsafe {
        FLOOR.set(true);
        SetWindowLongPtrW(h, GWL_STYLE, GetWindowLongPtrW(h, GWL_STYLE) & !(WS_OVERLAPPEDWINDOW.0 as isize) | WS_THICKFRAME.0 as isize);
        SetWindowLongPtrW(h, GWL_EXSTYLE, GetWindowLongPtrW(h, GWL_EXSTYLE) | WS_EX_TOOLWINDOW.0 as isize);
        let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_DONOTROUND as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(h, DWMWA_BORDER_COLOR, &DWMWA_COLOR_NONE as *const _ as _, 4);
        // Cobrir as telas não a torna um programa em tela cheia: o Windows olha isto, e o Smooth, a
        // borda de redimensionar, que ninguém vê nem alcança.
        let _ = DwmSetWindowAttribute(h, DWMWA_NCRENDERING_POLICY, &DWMNCRP_DISABLED as *const _ as _, 4);
        let _ = SetPropW(h, w!("NonRudeHWND"), Some(HANDLE(1 as _)));
        let keep = if cfg!(debug_assertions) { SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE } else { Default::default() };
        let _ = SetWindowPos(h, Some(HWND_BOTTOM), r.left, r.top, r.right - r.left, r.bottom - r.top, keep | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
}
/// "Mostrar a área de trabalho" traz a do Windows para cima de tudo; o chão vai junto, logo acima
/// de `desk`. Com `None`, volta para o fundo.
pub fn raise(h: HWND, desk: Option<HWND>) {
    if RAISED.replace(desk.is_some()) || desk.is_some() {
        unsafe {
            let at = match desk {
                Some(d) => match GetWindow(d, GW_HWNDPREV) {
                    Ok(p) if p == h => return,
                    Ok(p) => p,
                    Err(_) => HWND_TOP,
                },
                None => HWND_BOTTOM,
            };
            let _ = SetWindowPos(h, Some(at), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}
pub fn frame(h: HWND, dark: bool, rim: u32) {
    unsafe {
        let d = BOOL(dark as i32);
        let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(h, DWMWA_BORDER_COLOR, &rim as *const _ as _, 4);
    }
}
pub fn held(k: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(k.0 as i32) < 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn o_volume_chega_igual() {
        for (v, mute) in [(0.0, false), (0.37, true), (1.0, false), (1.0, true), (0.0, true)] {
            assert_eq!(undialled(dialled(v, mute)), Some((v, mute)));
        }
        assert_eq!(undialled(0), None, "é só uma pergunta");
    }
}
