//! O lado do Windows do motor. São duas linhas de trabalho: a do gancho, que só recebe teclas e
//! responde na hora, e a ajudante, que pode esperar: olha se o campo é de senha e escreve os textos.
//! Na versão de teste nenhuma das duas começa, e nenhuma tecla é mandada.
use crate::engine::{Do, Engine, In, Rule, Sign, World, GHOST};
use crate::key::*;
use crate::text::{self, Now, Stroke};
use smooth_base::{lang, ops};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::SeqCst};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TEST: bool = cfg!(debug_assertions);
/// Assina as teclas que nós mandamos, para não as tomar pelas da pessoa.
const MARK: usize = 0x536d_524d;

const PLAN: u32 = WM_APP + 1;
const DONE: u32 = WM_APP + 2;
const LISTEN: u32 = WM_APP + 3;
const RESET: u32 = WM_APP + 4;
const PING: u32 = WM_APP + 5;
const END: u32 = WM_APP + 6;
const DOUBT: u32 = WM_APP + 7;
const EXPAND: u32 = WM_APP + 8;

/// Por quanto tempo as teclas esperam que um texto comece a ser escrito, e que termine.
const PATIENCE: u32 = 700;
const FOREVER: u32 = 8000;

/// O que está apertado por nós: se o gancho travar, outra linha ainda sabe o que soltar.
static SENT: [AtomicBool; 512] = [const { AtomicBool::new(false) }; 512];
/// Muda quando o foco pode ter mudado; `CLEAR` é a última em que se viu que não era senha.
static TURN: AtomicU32 = AtomicU32::new(1);
static CLEAR: AtomicU32 = AtomicU32::new(0);
/// O texto que está esperando. Quem o zerar primeiro decide: a ajudante escreve, ou o gancho desiste.
static JOB: AtomicU32 = AtomicU32::new(0);
static BEAT: AtomicU32 = AtomicU32::new(0);
static HELPER: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Panic,
    Heard(Chord),
    /// O que um atalho ia abrir não abriu.
    Lost(String),
}
/// Outras trocas e textos.
#[derive(Default)]
pub struct Plan {
    pub rules: Vec<Rule>,
    pub short: Vec<String>,
    pub texts: Vec<String>,
}
fn post(thread: u32, m: u32, w: usize, l: isize) -> bool {
    thread != 0 && unsafe { PostThreadMessageW(thread, m, WPARAM(w), LPARAM(l)) }.is_ok()
}

// ---- mandar teclas ---------------------------------------------------------------------------

fn input(k: Key, down: bool) -> INPUT {
    let vk = k & 0xff;
    let mut f = KEYBD_EVENT_FLAGS(0);
    if extended(k) {
        f |= KEYEVENTF_EXTENDEDKEY;
    }
    if !down {
        f |= KEYEVENTF_KEYUP;
    }
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: f, time: 0, dwExtraInfo: MARK } } }
}
fn unit(u: u16, down: bool) -> INPUT {
    let f = if down { KEYEVENTF_UNICODE } else { KEYEVENTF_UNICODE | KEYEVENTF_KEYUP };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: u, dwFlags: f, time: 0, dwExtraInfo: MARK } } }
}
/// O único lugar que manda teclas ao Windows.
fn put(v: &[INPUT]) -> bool {
    !TEST && (v.is_empty() || unsafe { SendInput(v, size_of::<INPUT>() as i32) } as usize == v.len())
}
/// Solta tudo o que nós apertamos.
pub fn release() {
    for (k, on) in SENT.iter().enumerate() {
        if on.swap(false, SeqCst) {
            put(&[input(k as Key, false)]);
        }
    }
}
fn type_out(v: &[Stroke], over: HWND) {
    // Aos poucos: alguns programas perdem teclas quando chegam todas de uma vez.
    for part in v.chunks(40) {
        if unsafe { GetForegroundWindow() } != over {
            return;
        }
        let v: Vec<INPUT> = part
            .iter()
            .flat_map(|s| match s {
                Stroke::Tap(k) => [input(*k, true), input(*k, false)],
                Stroke::Unit(u) => [unit(*u, true), unit(*u, false)],
            })
            .collect();
        put(&v);
        std::thread::sleep(Duration::from_millis(4));
    }
}
fn now() -> Now {
    let t = unsafe { GetLocalTime() };
    Now(t.wDay, t.wMonth, t.wYear, t.wHour, t.wMinute)
}
fn ready(s: &str) -> (String, usize) {
    let mut copied = None;
    if text::wants_copied(s) {
        // Outro programa pode estar com ela por um instante.
        for _ in 0..5 {
            copied = ops::text();
            if copied.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    text::fill(s, now(), copied.as_deref().unwrap_or(""), lang::english())
}
/// Escreve um texto pedido por atalho. As teclas do atalho ainda estão debaixo dos dedos.
pub fn write(s: String) {
    if TEST {
        return;
    }
    std::thread::spawn(move || {
        let over = unsafe { GetForegroundWindow() };
        let (s, back) = ready(&s);
        let held: Vec<Key> = [LWIN, RWIN, LALT, RALT, LCTRL, RCTRL, LSHIFT, RSHIFT].into_iter().filter(|k| down(*k)).collect();
        if !held.is_empty() {
            let blank = [input(crate::engine::BLANK, true), input(crate::engine::BLANK, false)];
            put(&blank.into_iter().chain(held.iter().map(|k| input(*k, false))).collect::<Vec<_>>());
        }
        type_out(&text::strokes(0, &s, back), over);
    });
}

// ---- o que o motor pergunta ------------------------------------------------------------------

thread_local! {
    static SEAT: RefCell<Option<Seat>> = const { RefCell::new(None) };
    static LAYOUT: Cell<HKL> = const { Cell::new(HKL(std::ptr::null_mut())) };
    /// No meio de mandar as nossas.
    static SENDING: Cell<bool> = const { Cell::new(false) };
}
fn down(k: Key) -> bool {
    !TEST && unsafe { GetAsyncKeyState((k & 0xff) as i32) } < 0
}
fn sign(k: Key, shift: bool, gr: bool) -> Sign {
    let mut keys = [0u8; 256];
    for (on, k) in [(shift, VK_SHIFT), (gr, VK_CONTROL), (gr, VK_MENU)] {
        keys[k.0 as usize] = if on { 0x80 } else { 0 };
    }
    let mut b = [0u16; 8];
    let l = LAYOUT.get();
    // O 4 pede que nada mude: sem ele, perguntar por um acento o deixaria esperando a próxima letra.
    let n = unsafe { ToUnicodeEx((k & 0xff) as u32, MapVirtualKeyExW((k & 0xff) as u32, MAPVK_VK_TO_VSC, Some(l)), &keys, &mut b, 4, Some(l)) };
    match n {
        n if n < 0 => Sign::Dead,
        1 => char::from_u32(b[0] as u32).filter(|c| !c.is_control()).map_or(Sign::None, Sign::Char),
        _ => Sign::None,
    }
}
/// O nome do programa dono da janela, em minúsculas. Só pergunta ao núcleo do Windows, sem disco.
pub fn exe(h: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let read = |pid: u32| {
            let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let (mut b, mut n) = ([0u16; 1024], 1024);
            let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
            let _ = CloseHandle(p);
            let from = b[..n as usize].iter().rposition(|c| *c == b'\\' as u16).map_or(0, |i| i + 1);
            ok.then(|| String::from_utf16_lossy(&b[from..n as usize]).to_lowercase())
        };
        let s = read(pid)?;
        if s != "applicationframehost.exe" {
            return Some(s);
        }
        // Os programas da loja moram dentro de uma moldura de outro programa.
        let core = FindWindowExW(Some(h), None, w!("Windows.UI.Core.CoreWindow"), None).ok();
        let mut inner = 0;
        core.map(|c| GetWindowThreadProcessId(c, Some(&mut inner)));
        if inner != 0 && inner != pid { read(inner) } else { Some(s) }
    }
}

// ---- a linha do gancho -----------------------------------------------------------------------

type Tell = Arc<dyn Fn(News) + Send + Sync>;
struct Seat {
    engine: Engine,
    tell: Tell,
    front: isize,
    turn: u32,
    /// Quantos textos já foram pedidos, o que está em curso e desde quando.
    jobs: u32,
    since: u32,
    writes: bool,
    timer: usize,
    /// Alguma soltura não chegou, com a tela trancada: tentar de novo.
    owes: bool,
    /// O campo de senha do nosso cofre é desenhado por ele, e o Windows não sabe que é de senha.
    vault: bool,
    /// Chegou tecla desde a última conferida.
    heard: bool,
    buf: Vec<INPUT>,
}
impl Seat {
    /// O que mudou no computador desde a última tecla.
    fn look(&mut self) {
        let h = unsafe { GetForegroundWindow() };
        if h.0 as isize != self.front {
            self.front = h.0 as isize;
            let name = exe(h).unwrap_or_default();
            self.vault = ["smooth pass", "smooth-pass"].iter().any(|s| name.starts_with(s));
            self.engine.front(&name);
            doubt();
        }
        if self.writes {
            unsafe {
                let l = GetKeyboardLayout(GetWindowThreadProcessId(h, None));
                // Janelas de console não dizem o seu.
                LAYOUT.set(if l.is_invalid() { GetKeyboardLayout(0) } else { l });
            }
            let t = TURN.load(SeqCst);
            if std::mem::replace(&mut self.turn, t) != t {
                self.engine.forget();
            }
            self.engine.blind(self.vault || CLEAR.load(SeqCst) != t);
        }
    }
    /// Um relógio só enquanto alguém espera por ele.
    fn clock(&mut self) {
        let need = self.engine.both() || self.engine.waiting() || self.owes;
        unsafe {
            if need && self.timer == 0 {
                self.timer = SetTimer(None, 0, 100, None);
            } else if !need && self.timer != 0 {
                let _ = KillTimer(None, std::mem::take(&mut self.timer));
            }
        }
    }
}
/// Mexe no motor e cumpre o que ele pediu. Ele já está livre quando as teclas saem, porque mandá-las
/// chama este mesmo gancho.
fn with<R>(f: impl FnOnce(&mut Seat) -> R) -> Option<R> {
    let (r, mut out, mut buf, tell) = SEAT.with(|s| {
        let mut s = s.try_borrow_mut().ok()?;
        let s = s.as_mut()?;
        let r = f(s);
        Some((r, std::mem::take(&mut s.engine.out), std::mem::take(&mut s.buf), s.tell.clone()))
    })?;
    let mut owes = false;
    let mut flush = |buf: &mut Vec<INPUT>| {
        if !buf.is_empty() {
            SENDING.set(true);
            let ok = put(buf);
            SENDING.set(false);
            for i in buf.iter() {
                let k = unsafe { i.Anonymous.ki };
                let up = k.dwFlags.contains(KEYEVENTF_KEYUP);
                // O Enter do teclado numérico difere só por ser estendido.
                let n = k.wVk.0 | if k.wVk == VK_RETURN && k.dwFlags.contains(KEYEVENTF_EXTENDEDKEY) { 0x100 } else { 0 };
                if ok || !up {
                    SENT[n as usize].store(!up, SeqCst);
                }
                owes |= !ok;
            }
            buf.clear();
        }
    };
    for d in out.drain(..) {
        match d {
            Do::Key(k, on) => buf.push(input(k, on)),
            other => {
                flush(&mut buf);
                match other {
                    Do::Text(i, n) => {
                        let job = SEAT.with(|s| s.borrow_mut().as_mut().map_or(0, |s| {
                            s.jobs = s.jobs.wrapping_add(1).max(1);
                            s.since = unsafe { GetTickCount() };
                            s.jobs
                        }));
                        JOB.store(job, SeqCst);
                        post(HELPER.load(SeqCst), EXPAND, job as usize, (i << 8 | n) as isize);
                    }
                    Do::Look => doubt(),
                    Do::Panic => tell(News::Panic),
                    Do::Heard(c) => tell(News::Heard(c)),
                    Do::Key(..) => {}
                }
            }
        }
    }
    flush(&mut buf);
    SEAT.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            if let Some(s) = s.as_mut() {
                if s.engine.out.is_empty() {
                    s.engine.out = out;
                }
                s.buf = buf;
                s.owes |= owes;
                s.clock();
            }
        }
    });
    Some(r)
}
/// O foco pode ter mudado: até a ajudante olhar, nada do que se digita é anotado.
fn doubt() {
    TURN.fetch_add(1, SeqCst);
    post(HELPER.load(SeqCst), DOUBT, 0, 0);
}
unsafe extern "system" fn low(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
            let ghost = k.scanCode as u16 & GHOST != 0 && k.vkCode == VK_LCONTROL.0 as u32;
            // As nossas, e o Ctrl que o Windows inventa junto com um AltGr nosso, passam direto.
            if k.dwExtraInfo != MARK && !(ghost && SENDING.get()) {
                let ext = k.flags.contains(LLKHF_EXTENDED);
                let key = if ext && k.vkCode == VK_RETURN.0 as u32 { PAD_ENTER } else { k.vkCode as Key };
                let e = In { key, scan: k.scanCode as u16 | if ext { 0xe000 } else { 0 }, down: !k.flags.contains(LLKHF_UP), foreign: k.flags.contains(LLKHF_INJECTED) };
                let pass = with(|s| {
                    s.heard = true;
                    s.look();
                    s.engine.key(e, k.time)
                });
                if pass == Some(false) {
                    return LRESULT(1);
                }
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}
fn set() -> Option<HHOOK> {
    if TEST {
        return None;
    }
    unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(low), GetModuleHandleW(None).ok().map(|m| m.into()), 0).ok() }
}
/// Outra tela tomou o teclado, como a que pede permissão de administrador: o que subir lá não chega aqui.
extern "system" fn away(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    with(|s| s.engine.reset());
}
fn hook_thread(tell: Tell, up: mpsc::Sender<u32>) {
    unsafe {
        let mut m = MSG::default();
        // Só depois disto a fila existe e aceita mensagens.
        let _ = PeekMessageW(&mut m, None, WM_USER, WM_USER, PM_NOREMOVE);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        let engine = Engine::new(World { down, sign });
        SEAT.set(Some(Seat { engine, tell, front: 0, turn: 0, jobs: 0, since: 0, writes: false, timer: 0, owes: false, vault: false, heard: false, buf: Vec::with_capacity(64) }));
        let Some(mut hook) = set() else { return };
        let ear = SetWinEventHook(EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_DESKTOPSWITCH, None, Some(away), 0, 0, WINEVENT_OUTOFCONTEXT);
        BEAT.store(GetTickCount(), SeqCst);
        let _ = up.send(GetCurrentThreadId());
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            match m.message {
                PLAN => {
                    let p = *Box::from_raw(m.wParam.0 as *mut Plan);
                    JOB.store(0, SeqCst);
                    with(|s| {
                        s.writes = !p.short.is_empty();
                        s.engine.load(p.rules, &p.short);
                    });
                }
                DONE => {
                    with(|s| {
                        if s.engine.waiting() && s.jobs as usize == m.wParam.0 {
                            s.engine.finish(m.lParam.0 != 0);
                        }
                    });
                }
                LISTEN => {
                    with(|s| s.engine.listen(m.wParam.0 != 0));
                }
                RESET => {
                    with(|s| s.engine.reset());
                }
                PING => {
                    BEAT.store(GetTickCount(), SeqCst);
                    // O Windows tira, sem avisar, o gancho que demorou uma vez. Pôr de novo não custa nada.
                    if !with(|s| std::mem::take(&mut s.heard)).unwrap_or(true) {
                        if let Some(new) = set() {
                            let _ = UnhookWindowsHookEx(std::mem::replace(&mut hook, new));
                        }
                    }
                }
                WM_TIMER => {
                    with(|s| {
                        let t = GetTickCount();
                        s.engine.tick(t);
                        let long = t.wrapping_sub(s.since);
                        if s.engine.waiting() {
                            if long > PATIENCE && JOB.compare_exchange(s.jobs, 0, SeqCst, SeqCst).is_ok() {
                                s.engine.finish(false);
                            } else if long > FOREVER {
                                s.engine.finish(true);
                            }
                        }
                        if std::mem::take(&mut s.owes) {
                            for k in (0..SENT.len()).filter(|k| SENT[*k].load(SeqCst)) {
                                if !s.engine.live(k as Key) {
                                    s.engine.out.push(Do::Key(k as Key, false));
                                }
                            }
                        }
                    });
                }
                END => break,
                _ => {}
            }
        }
        with(|s| s.engine.stop());
        let _ = UnhookWindowsHookEx(hook);
        let _ = UnhookWinEvent(ear);
        SEAT.set(None);
        release();
    }
}

// ---- a ajudante ------------------------------------------------------------------------------

const LOOK: usize = 1;
static HOME: AtomicIsize = AtomicIsize::new(0);
/// Espera o foco assentar antes de olhar.
fn soon(ms: u32) {
    let h = HOME.load(SeqCst);
    if h != 0 {
        unsafe { SetTimer(Some(HWND(h as _)), LOOK, ms, None) };
    }
}
extern "system" fn moved(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    TURN.fetch_add(1, SeqCst);
    soon(40);
}
/// Se quem escreve está num campo de senha. `None`: o Windows não soube dizer.
fn secret(uia: &IUIAutomation) -> Option<bool> {
    unsafe {
        let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        if GetGUIThreadInfo(0, &mut g).is_ok() && !g.hwndFocus.is_invalid() {
            let mut b = [0u16; 128];
            let n = GetClassNameW(g.hwndFocus, &mut b).max(0) as usize;
            // Só num campo de texto este número quer dizer senha.
            let edit = String::from_utf16_lossy(&b[..n]).to_lowercase().contains("edit");
            if edit && GetWindowLongW(g.hwndFocus, GWL_STYLE) & ES_PASSWORD != 0 {
                return Some(true);
            }
        }
        Some(uia.GetFocusedElement().ok()?.CurrentIsPassword().ok()?.as_bool())
    }
}
fn eyes() -> Result<IUIAutomation> {
    unsafe {
        let u: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        // Um programa travado não pode segurar as teclas de ninguém.
        let v: IUIAutomation2 = u.cast()?;
        v.SetConnectionTimeout(250)?;
        v.SetTransactionTimeout(250)?;
        Ok(u)
    }
}
fn clicked(l: LPARAM) -> bool {
    let (mut r, mut n) = (RAWINPUT::default(), size_of::<RAWINPUT>() as u32);
    unsafe {
        let got = GetRawInputData(HRAWINPUT(l.0 as _), RID_INPUT, Some(&mut r as *mut _ as _), &mut n, size_of::<RAWINPUTHEADER>() as u32);
        got != u32::MAX && r.header.dwType == RIM_TYPEMOUSE.0 && r.data.mouse.Anonymous.Anonymous.usButtonFlags != 0
    }
}
fn helper_thread(texts: Vec<String>, hook: u32, up: mpsc::Sender<u32>) {
    if TEST {
        return;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let mut m = MSG::default();
        let _ = PeekMessageW(&mut m, None, WM_USER, WM_USER, PM_NOREMOVE);
        let home = CreateWindowExW(Default::default(), w!("STATIC"), None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap_or_default();
        HOME.store(home.0 as isize, SeqCst);
        let ears = [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_FOCUS].map(|e| SetWinEventHook(e, e, None, Some(moved), 0, 0, WINEVENT_OUTOFCONTEXT));
        // Os cliques, sem atrasar o mouse: só chega o aviso, depois.
        let mouse = |flags, to| RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: flags, hwndTarget: to };
        let clicks = RegisterRawInputDevices(&[mouse(RIDEV_INPUTSINK, home)], size_of::<RAWINPUTDEVICE>() as u32).is_ok();
        // Sem saber dos cliques ou dos campos de senha, nenhum texto é trocado.
        let uia = eyes().ok().filter(|_| clicks);
        let _ = up.send(GetCurrentThreadId());
        let mut tries = 0;
        soon(40);
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            match m.message {
                DOUBT => soon(40),
                WM_INPUT if clicked(m.lParam) => {
                    TURN.fetch_add(1, SeqCst);
                    soon(60);
                }
                WM_TIMER if m.wParam.0 == LOOK => {
                    let _ = KillTimer(Some(home), LOOK);
                    let t = TURN.load(SeqCst);
                    match uia.as_ref().and_then(secret) {
                        Some(false) => {
                            CLEAR.store(t, SeqCst);
                            tries = 0;
                        }
                        Some(true) => tries = 0,
                        None if tries < 4 => {
                            tries += 1;
                            soon(400);
                        }
                        None => tries = 0,
                    }
                    continue;
                }
                EXPAND => {
                    let (job, i, n) = (m.wParam.0 as u32, m.lParam.0 as usize >> 8, m.lParam.0 as usize & 0xff);
                    let over = GetForegroundWindow();
                    // Na hora de escrever, olha outra vez: na dúvida, não escreve.
                    let sure = uia.as_ref().and_then(secret) == Some(false);
                    let (s, back) = texts.get(i).filter(|_| sure).map(|s| ready(s)).unwrap_or_default();
                    if JOB.compare_exchange(job, 0, SeqCst, SeqCst).is_err() {
                        continue;
                    }
                    if sure {
                        type_out(&text::strokes(n, &s, back), over);
                    }
                    post(hook, DONE, job as usize, sure as isize);
                    continue;
                }
                END => break,
                _ => {}
            }
            DispatchMessageW(&m);
        }
        HELPER.store(0, SeqCst);
        HOME.store(0, SeqCst);
        CLEAR.store(0, SeqCst);
        let _ = RegisterRawInputDevices(&[mouse(RIDEV_REMOVE, HWND::default())], size_of::<RAWINPUTDEVICE>() as u32);
        for e in ears {
            let _ = UnhookWinEvent(e);
        }
        let _ = DestroyWindow(home);
        drop(uia);
        CoUninitialize();
    }
}

// ---- quem manda nas duas ---------------------------------------------------------------------

/// O gancho, enquanto existir. Ao sumir, solta tudo.
pub struct Machine {
    id: u32,
    hook: Option<JoinHandle<()>>,
    helper: Option<(u32, JoinHandle<()>)>,
}
fn end(id: u32, t: JoinHandle<()>) {
    post(id, END, 0, 0);
    // Uma linha travada não pode travar também a janela.
    for _ in 0..60 {
        if t.is_finished() {
            let _ = t.join();
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
impl Machine {
    pub fn start(tell: impl Fn(News) + Send + Sync + 'static) -> Option<Machine> {
        if TEST {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        let j = std::thread::spawn(move || hook_thread(Arc::new(tell), tx));
        let id = rx.recv_timeout(Duration::from_secs(3)).ok()?;
        Some(Machine { id, hook: Some(j), helper: None })
    }
    pub fn plan(&mut self, p: Plan) {
        if let Some((id, h)) = self.helper.take() {
            HELPER.store(0, SeqCst);
            end(id, h);
        }
        if !p.texts.is_empty() {
            let ((tx, rx), texts, hook) = (mpsc::channel(), p.texts.clone(), self.id);
            let j = std::thread::spawn(move || helper_thread(texts, hook, tx));
            if let Ok(id) = rx.recv_timeout(Duration::from_secs(3)) {
                HELPER.store(id, SeqCst);
                self.helper = Some((id, j));
            }
        }
        let p = Box::into_raw(Box::new(p));
        if !post(self.id, PLAN, p as usize, 0) {
            drop(unsafe { Box::from_raw(p) });
        }
    }
    pub fn listen(&self, on: bool) {
        post(self.id, LISTEN, on as usize, 0);
    }
    pub fn reset(&self) {
        post(self.id, RESET, 0, 0);
    }
    /// Pergunta se está tudo bem. `false`: a pergunta de muito antes ainda não foi respondida.
    pub fn alive(&self) -> bool {
        let late = unsafe { GetTickCount() }.wrapping_sub(BEAT.load(SeqCst));
        post(self.id, PING, 0, 0) && late < 25_000
    }
}
impl Drop for Machine {
    fn drop(&mut self) {
        // Primeiro o gancho: as teclas voltam ao normal antes de tudo.
        if let Some(h) = self.hook.take() {
            end(self.id, h);
        }
        if let Some((id, h)) = self.helper.take() {
            end(id, h);
        }
        release();
    }
}
/// Se o programa quebrar, nenhuma tecla fica para trás.
pub fn guard() {
    if TEST {
        return;
    }
    let old = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| {
        release();
        crate::wins::free_all();
        old(i);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn teclas_viram_entradas() {
        let of = |i: INPUT| unsafe { (i.Anonymous.ki.wVk.0, i.Anonymous.ki.dwFlags, i.Anonymous.ki.dwExtraInfo) };
        assert_eq!(of(input(0x41, true)), (0x41, KEYBD_EVENT_FLAGS(0), MARK));
        assert_eq!(of(input(PAD_ENTER, false)), (0x0d, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, MARK));
        assert_eq!(of(input(ENTER, true)).1, KEYBD_EVENT_FLAGS(0));
        assert_eq!(of(input(LEFT, true)).1, KEYEVENTF_EXTENDEDKEY);
        assert_eq!(of(unit(0xe9, true)), (0, KEYEVENTF_UNICODE, MARK));
    }
    /// A versão de teste não encosta no teclado da pessoa.
    #[test]
    fn de_mentira_nos_testes() {
        assert!(TEST && Machine::start(|_| {}).is_none() && set().is_none());
        assert!(!put(&[input(0x41, true)]) && !down(0x41));
        release();
        assert!(SENT.iter().all(|s| !s.load(SeqCst)));
    }
    #[test]
    fn letras_do_layout() {
        LAYOUT.set(unsafe { GetKeyboardLayout(0) });
        let n = (0x41..=0x5a).filter(|k| matches!(sign(*k, false, false), Sign::Char(c) if c.is_alphabetic())).count();
        assert!(n >= 20, "{n}");
        assert_eq!((sign(SPACE, false, false), sign(ENTER, false, false), sign(LEFT, false, false)), (Sign::Char(' '), Sign::None, Sign::None));
        // Perguntar por um acento não o deixa esperando.
        for k in 0xba..=0xe2 {
            assert_eq!(sign(k, false, false), sign(k, false, false));
        }
    }
}
