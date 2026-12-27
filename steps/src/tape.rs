//! A gravação: a cada clique, uma foto da janela e o nome do que foi clicado.
//! São duas linhas de trabalho. A do gancho recebe o mouse e o teclado e responde na hora; a ajudante fotografa e
//! pergunta ao Windows o nome das coisas. Das teclas só se sabe que alguma foi apertada: quais, não se guarda, a não
//! ser nos atalhos com Ctrl, Alt ou Windows. Na versão de teste nada disto começa.
use crate::grab::{self, Shot};
use smooth_base::pic::{Format, Image};
use smooth_base::tr;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Left,
    Right,
    Double,
    Drag,
    Keys,
    Typed,
}
/// O que se clicou, em grupos que mudam a frase.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    Other,
    Button,
    Menu,
    Option,
    Field,
    Link,
    Tab,
    Item,
}
#[derive(Clone)]
pub struct Raw {
    pub kind: Kind,
    pub role: Role,
    /// O nome do que foi clicado, ou o atalho apertado.
    pub name: String,
    pub window: String,
    /// O que se escreveu foi numa caixa de senha.
    pub secret: bool,
    /// Onde foi o clique, na imagem.
    pub at: Option<(i32, i32)>,
    pub png: Arc<Vec<u8>>,
    pub size: (u32, u32),
    pub thumb: Image,
}
pub enum News {
    Step(Box<Raw>),
    /// O último clique era o começo de outra coisa: um clique duplo, ou um arrasto.
    Fix(Kind),
}
enum Job {
    Click(bool, POINT, Sender<()>),
    Keys(String),
    Typed,
    Fix(Kind),
}

/// A frase que descreve o passo. `before` é a janela do passo anterior: só se diz a janela quando ela muda.
pub fn say(r: &Raw, before: &str) -> String {
    let n = r.name.as_str();
    let s = match (r.kind, r.role) {
        (Kind::Keys, _) => tr!("Aperte {}", n),
        (Kind::Typed, _) if r.secret => tr!("Digite a senha").into(),
        (Kind::Typed, _) => tr!("Digite o que for preciso").into(),
        (Kind::Right, _) if n.is_empty() => tr!("Clique com o botão direito onde está marcado").into(),
        (Kind::Right, _) => tr!("Clique com o botão direito em “{}”", n),
        (Kind::Double, _) if n.is_empty() => tr!("Clique duas vezes onde está marcado").into(),
        (Kind::Double, _) => tr!("Clique duas vezes em “{}”", n),
        (Kind::Drag, _) if n.is_empty() => tr!("Arraste a partir do ponto marcado").into(),
        (Kind::Drag, _) => tr!("Arraste “{}” para o lugar novo", n),
        _ if n.is_empty() => tr!("Clique onde está marcado").into(),
        (_, Role::Button) => tr!("Clique no botão “{}”", n),
        (_, Role::Menu) => tr!("Escolha “{}” no menu", n),
        (_, Role::Option) => tr!("Clique na opção “{}”", n),
        (_, Role::Field) => tr!("Clique no campo “{}”", n),
        (_, Role::Link) => tr!("Clique no link “{}”", n),
        (_, Role::Tab) => tr!("Abra a aba “{}”", n),
        _ => tr!("Clique em “{}”", n),
    };
    if r.window.is_empty() || r.window == n || r.window == before { s } else { tr!("{}, na janela “{}”", s, r.window) }
}
/// Uma linha só, sem símbolos invisíveis, e não muito longa.
fn tidy(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).filter(|c| !matches!(*c as u32, 0x200b..=0x200f | 0x202a..=0x202e | 0x2066..=0x2069 | 0xfeff | 0xe000..=0xf8ff)).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > 80 { s.chars().take(79).collect::<String>().trim_end().to_string() + "…" } else { s }
}
/// Que parte da tela mostrar: a janela clicada, ou o pedaço dela que é um menu com a janela dona dele.
/// Uma coisa pequena sozinha, como a barra de tarefas, sai com a tela toda.
fn frame(under: Option<RECT>, front: Option<RECT>, screen: RECT) -> RECT {
    let within = |r: RECT| RECT { left: r.left.max(screen.left), top: r.top.max(screen.top), right: r.right.min(screen.right), bottom: r.bottom.min(screen.bottom) };
    let r = match (under, front) {
        (Some(a), Some(b)) => RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) },
        (Some(a), None) | (None, Some(a)) => a,
        _ => screen,
    };
    let r = within(r);
    if r.right - r.left < 220 || r.bottom - r.top < 120 { screen } else { r }
}
fn has(r: &RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}
fn title(h: HWND) -> String {
    let mut b = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, &mut b) }.max(0) as usize;
    tidy(&String::from_utf16_lossy(&b[..n]))
}
fn owner(h: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    p
}
fn role(n: i32) -> Role {
    match n {
        50000 | 50031 => Role::Button,
        50011 => Role::Menu,
        50002 | 50013 => Role::Option,
        50003 | 50004 | 50016 => Role::Field,
        50005 => Role::Link,
        50019 => Role::Tab,
        50007 | 50024 | 50029 => Role::Item,
        _ => Role::Other,
    }
}
fn eyes() -> Result<IUIAutomation> {
    unsafe {
        let u: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        // Um programa travado não pode segurar o mouse de ninguém.
        let v: IUIAutomation2 = u.cast()?;
        v.SetConnectionTimeout(120)?;
        v.SetTransactionTimeout(120)?;
        Ok(u)
    }
}
/// O nome do que está neste ponto. O Windows devolve a peça mais de dentro, que às vezes é só o texto de um botão:
/// sobe até achar algo em que se clica.
fn what(u: &IUIAutomation, p: POINT) -> (String, Role) {
    unsafe {
        let Ok(mut e) = u.ElementFromPoint(p) else { return Default::default() };
        let look = |e: &IUIAutomationElement| (tidy(&e.CurrentName().unwrap_or_default().to_string()), role(e.CurrentControlType().unwrap_or_default().0));
        let first = look(&e);
        let kind = e.CurrentControlType().unwrap_or_default().0;
        let mut now = first.clone();
        let walk = u.ControlViewWalker();
        for _ in 0..3 {
            if now.1 != Role::Other {
                // O campo sem nome fica sem nome: o que está escrito nele não é assunto nosso.
                return now;
            }
            let Some(up) = walk.as_ref().ok().and_then(|w| w.GetParentElement(&e).ok()) else { break };
            now = look(&up);
            e = up;
        }
        // Uma janela, um painel ou um documento inteiro não ajudam a achar o lugar do clique.
        if matches!(kind, 50006 | 50020 | 50037) { first } else { (String::new(), Role::Other) }
    }
}
impl Default for Role {
    fn default() -> Role {
        Role::Other
    }
}
/// Se o que se escreve vai para uma caixa de senha.
fn secret(u: &IUIAutomation) -> bool {
    unsafe { u.GetFocusedElement().and_then(|e| e.CurrentIsPassword()) }.is_ok_and(|b| b.as_bool())
}
pub fn small(i: &Image) -> Image {
    let k = (176.0 / i.w as f32).min(112.0 / i.h as f32).min(1.0);
    i.resize(((i.w as f32 * k) as u32).max(1), ((i.h as f32 * k) as u32).max(1)).unwrap_or_else(|_| Image::new(1, 1, [0, 0, 0, 255]))
}
/// A parte da foto que interessa, e onde o clique caiu nela.
fn cut(s: &Shot, at: Option<POINT>, front: HWND, one: Option<HWND>) -> Option<(Image, Option<(i32, i32)>)> {
    // Daqui em diante, tudo contado do canto da foto.
    let p = at.map(|p| POINT { x: p.x - s.x, y: p.y - s.y });
    let find = |h: HWND| s.windows.iter().find(|w| w.1 == h.0 as isize).map(|w| w.0);
    let f = find(front);
    let (under, with) = match one {
        Some(h) if h != front => (find(h), if owner(h) == owner(front) { f } else { None }),
        _ => (f, None),
    };
    let mid = p.or(under.map(|r| POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 })).unwrap_or_default();
    let screen = s.screens.iter().find(|r| has(r, mid)).or(s.screens.first()).copied()?;
    let mut r = frame(under, with, screen);
    if p.is_some_and(|p| !has(&r, p)) {
        r = screen;
    }
    Some((s.img.crop(r.left, r.top, r.right - r.left, r.bottom - r.top)?, p.map(|p| (p.x - r.left, p.y - r.top))))
}
#[derive(Default)]
struct Seen {
    kind: Option<Kind>,
    role: Role,
    name: String,
    window: String,
    secret: bool,
}
fn step(v: Seen, (img, at): (Image, Option<(i32, i32)>)) -> Option<Box<Raw>> {
    let png = img.encode(Format::Png).ok()?;
    Some(Box::new(Raw { kind: v.kind?, role: v.role, name: v.name, window: v.window, secret: v.secret, at, size: (img.w, img.h), thumb: small(&img), png: Arc::new(png) }))
}

/// A ajudante. Quem escreve termina de escrever antes de a foto ser tirada: ou parou um pouco, ou clicou em outra coisa.
fn help(jobs: Receiver<Job>, tx: Sender<News>, ring: impl Fn()) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let eye = eyes().ok();
    let mut typing = false;
    let send = |s: Option<Box<Raw>>| {
        if let Some(s) = s {
            let _ = tx.send(News::Step(s));
            ring();
        }
    };
    let typed = |shot: &Shot| {
        let h = unsafe { GetForegroundWindow() };
        let v = Seen { kind: Some(Kind::Typed), window: title(h), secret: eye.as_ref().is_some_and(secret), ..Default::default() };
        cut(shot, None, h, None).and_then(|c| step(v, c))
    };
    loop {
        let job = if typing { jobs.recv_timeout(Duration::from_millis(1300)) } else { jobs.recv().map_err(|_| RecvTimeoutError::Disconnected) };
        match job {
            Ok(Job::Typed) => typing = true,
            Ok(Job::Fix(k)) => {
                let _ = tx.send(News::Fix(k));
                ring();
            }
            Ok(Job::Click(right, p, go)) => {
                let shot = grab::screen();
                let (front, one) = unsafe { (GetForegroundWindow(), GetAncestor(WindowFromPoint(p), GA_ROOT)) };
                // O que se escreveu antes do clique aparece nesta mesma foto.
                let before = if std::mem::take(&mut typing) { shot.as_ref().ok().and_then(&typed) } else { None };
                let (name, role) = eye.as_ref().map(|u| what(u, p)).unwrap_or_default();
                let mut window = title(one);
                if window.is_empty() && owner(one) == owner(front) {
                    window = title(front);
                }
                // Só agora o clique segue para o programa: a foto é de antes de ele acontecer.
                let _ = go.send(());
                send(before);
                let v = Seen { kind: Some(if right { Kind::Right } else { Kind::Left }), role, name, window, secret: false };
                send(shot.ok().and_then(|s| cut(&s, Some(p), front, Some(one))).and_then(|c| step(v, c)));
            }
            Ok(Job::Keys(name)) => {
                let shot = grab::screen();
                let h = unsafe { GetForegroundWindow() };
                if std::mem::take(&mut typing) {
                    send(shot.as_ref().ok().and_then(&typed));
                }
                let v = Seen { kind: Some(Kind::Keys), name, window: title(h), ..Default::default() };
                send(shot.ok().and_then(|s| cut(&s, None, h, None)).and_then(|c| step(v, c)));
            }
            Err(e) => {
                if std::mem::take(&mut typing) {
                    send(grab::screen().ok().and_then(|s| typed(&s)));
                }
                if e == RecvTimeoutError::Disconnected {
                    break;
                }
            }
        }
    }
    drop(eye);
    unsafe { CoUninitialize() };
}

struct Hook {
    jobs: Sender<Job>,
    hush: Arc<AtomicBool>,
    /// O último aperto do botão esquerdo: quando, e onde.
    last: Option<(u32, POINT)>,
    down: Option<POINT>,
    /// A tecla do último atalho, até ela subir: segurá-la não é apertar de novo.
    key: u32,
}
thread_local! {
    static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
}
/// Quanto o clique pode esperar pela foto. O Windows desiste do gancho perto dos 300.
const WAIT: Duration = Duration::from_millis(200);

fn near(a: POINT, b: POINT, x: i32, y: i32) -> bool {
    (a.x - b.x).abs() <= x && (a.y - b.y).abs() <= y
}
extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let m = unsafe { &*(l.0 as *const MSLLHOOKSTRUCT) };
        HOOK.with(|h| {
            let Ok(mut h) = h.try_borrow_mut() else { return };
            let Some(h) = h.as_mut().filter(|h| !h.hush.load(SeqCst)) else { return };
            match w.0 as u32 {
                WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                    let right = w.0 as u32 == WM_RBUTTONDOWN;
                    // Os nossos botões não fazem parte da tarefa.
                    if owner(unsafe { WindowFromPoint(m.pt) }) == unsafe { GetCurrentProcessId() } {
                        (h.last, h.down) = (None, None);
                        return;
                    }
                    let (time, x, y) = unsafe { (GetDoubleClickTime(), GetSystemMetrics(SM_CXDOUBLECLK), GetSystemMetrics(SM_CYDOUBLECLK)) };
                    if !right && h.last.take().is_some_and(|(t, p)| m.time.wrapping_sub(t) <= time && near(p, m.pt, x, y)) {
                        h.down = None;
                        let _ = h.jobs.send(Job::Fix(Kind::Double));
                        return;
                    }
                    (h.last, h.down) = if right { (None, None) } else { (Some((m.time, m.pt)), Some(m.pt)) };
                    let (go, done) = channel();
                    if h.jobs.send(Job::Click(right, m.pt, go)).is_ok() {
                        let _ = done.recv_timeout(WAIT);
                    }
                }
                WM_LBUTTONUP => {
                    if h.down.take().is_some_and(|p| !near(p, m.pt, 14, 14)) {
                        h.last = None;
                        let _ = h.jobs.send(Job::Fix(Kind::Drag));
                    }
                }
                _ => {}
            }
        });
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}
/// O nome da tecla na língua do teclado.
fn label(vk: u32, scan: u32, ext: bool) -> String {
    let mut b = [0u16; 64];
    let n = unsafe { GetKeyNameTextW((scan << 16 | (ext as u32) << 24) as i32, &mut b) }.max(0) as usize;
    let s = String::from_utf16_lossy(&b[..n]);
    match vk {
        0x0d => "Enter".into(),
        0x1b => "Esc".into(),
        _ if s.is_empty() => format!("{vk}"),
        _ if s.chars().count() == 1 => s.to_uppercase(),
        _ => s,
    }
}
/// O que esta tecla quer dizer: um atalho para mostrar, texto comum (`None` dentro), ou nada.
fn meant(vk: u32, ctrl: bool, alt: bool, win: bool, shift: bool, name: impl Fn() -> String) -> Option<Option<String>> {
    // Sozinhas, estas só preparam a próxima.
    if matches!(vk, 0x10..=0x12 | 0x14 | 0x5b | 0x5c | 0x90 | 0x91 | 0xa0..=0xa5) {
        return None;
    }
    // Ctrl com Alt é o AltGr, que escreve: "@", "€", "/".
    let shortcut = win || ctrl != alt;
    // As de função, o Enter e o Esc fazem alguma coisa mesmo sozinhas.
    if !shortcut && !(matches!(vk, 0x0d | 0x1b | 0x70..=0x87) && !(ctrl && alt)) {
        return Some(None);
    }
    let parts = [(ctrl, "Ctrl"), (win, "Windows"), (alt, "Alt"), (shift, "Shift")];
    Some(Some(parts.iter().filter(|p| p.0).map(|p| p.1.to_string()).chain([name()]).collect::<Vec<_>>().join(" + ")))
}
extern "system" fn keys(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        HOOK.with(|h| {
            let Ok(mut h) = h.try_borrow_mut() else { return };
            let Some(h) = h.as_mut().filter(|h| !h.hush.load(SeqCst)) else { return };
            if matches!(w.0 as u32, WM_KEYUP | WM_SYSKEYUP) {
                if h.key == k.vkCode {
                    h.key = 0;
                }
                return;
            }
            let on = |v: VIRTUAL_KEY| unsafe { GetAsyncKeyState(v.0 as i32) } < 0;
            let win = on(VK_LWIN) || on(VK_RWIN);
            match meant(k.vkCode, on(VK_CONTROL), on(VK_MENU), win, on(VK_SHIFT), || label(k.vkCode, k.scanCode, k.flags.contains(LLKHF_EXTENDED))) {
                Some(Some(_)) if h.key == k.vkCode => {}
                Some(Some(s)) => {
                    (h.key, h.last) = (k.vkCode, None);
                    let _ = h.jobs.send(Job::Keys(s));
                }
                Some(None) => {
                    let _ = h.jobs.send(Job::Typed);
                }
                None => {}
            }
        });
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

/// Uma gravação em andamento.
pub struct Tape {
    pub news: Receiver<News>,
    hush: Arc<AtomicBool>,
    thread: u32,
    all: Vec<JoinHandle<()>>,
}
impl Tape {
    pub fn start(ring: impl Fn() + Send + 'static) -> Result<Tape> {
        let (tx, news) = channel();
        let (jobs, todo) = channel();
        let (said, heard) = channel();
        let hush = Arc::new(AtomicBool::new(false));
        let quiet = hush.clone();
        let a = std::thread::spawn(move || unsafe {
            // Atrasado, o gancho atrasa o mouse de todos.
            let _ = windows::Win32::System::Threading::SetThreadPriority(windows::Win32::System::Threading::GetCurrentThread(), windows::Win32::System::Threading::THREAD_PRIORITY_HIGHEST);
            HOOK.set(Some(Hook { jobs, hush: quiet, last: None, down: None, key: 0 }));
            let me: Option<HINSTANCE> = GetModuleHandleW(None).ok().map(|h| h.into());
            let made = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), me, 0).and_then(|a| Ok((a, SetWindowsHookExW(WH_KEYBOARD_LL, Some(keys), me, 0)?)));
            let mut m = MSG::default();
            let _ = PeekMessageW(&mut m, None, WM_USER, WM_USER, PM_NOREMOVE);
            match made {
                Ok((a, b)) => {
                    let _ = said.send(Ok(GetCurrentThreadId()));
                    while GetMessageW(&mut m, None, 0, 0).0 > 0 {}
                    let _ = UnhookWindowsHookEx(a);
                    let _ = UnhookWindowsHookEx(b);
                }
                Err(e) => {
                    let _ = said.send(Err(e));
                }
            }
            // Sem quem mande trabalho, a ajudante termina o que tem e sai.
            HOOK.set(None);
        });
        let b = std::thread::spawn(move || help(todo, tx, ring));
        match heard.recv().unwrap_or(Err(E_FAIL.into())) {
            Ok(thread) => Ok(Tape { news, hush, thread, all: vec![a, b] }),
            Err(e) => Err(e),
        }
    }
    /// Passos prontos, que chegam aos poucos.
    pub fn fake(v: Vec<News>, ring: impl Fn() + Send + 'static) -> Tape {
        let (tx, news) = channel();
        let hush = Arc::new(AtomicBool::new(false));
        let quiet = hush.clone();
        let a = std::thread::spawn(move || {
            for n in v {
                std::thread::sleep(Duration::from_millis(150));
                while quiet.load(SeqCst) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                if tx.send(n).is_err() {
                    return;
                }
                ring();
            }
        });
        Tape { news, hush, thread: 0, all: vec![a] }
    }
    pub fn pause(&self, on: bool) {
        self.hush.store(on, SeqCst);
    }
    /// Tira os ganchos e espera o que faltava.
    pub fn stop(&mut self) {
        self.hush.store(false, SeqCst);
        if self.thread != 0 {
            unsafe {
                let _ = PostThreadMessageW(std::mem::take(&mut self.thread), WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        for t in self.all.drain(..) {
            let _ = t.join();
        }
    }
}
impl Drop for Tape {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn raw(kind: Kind, role: Role, name: &str, window: &str) -> Raw {
        Raw { kind, role, name: name.into(), window: window.into(), secret: false, at: None, png: Arc::default(), size: (1, 1), thumb: Image::new(1, 1, [0; 4]) }
    }
    #[test]
    fn frases() {
        assert_eq!(say(&raw(Kind::Left, Role::Button, "Salvar", "Bloco"), ""), tr!("{}, na janela “{}”", tr!("Clique no botão “{}”", "Salvar"), "Bloco"));
        // Na mesma janela de antes, não se repete o nome dela.
        assert_eq!(say(&raw(Kind::Left, Role::Button, "Salvar", "Bloco"), "Bloco"), tr!("Clique no botão “{}”", "Salvar"));
        assert_eq!(say(&raw(Kind::Double, Role::Item, "Fotos", ""), ""), tr!("Clique duas vezes em “{}”", "Fotos"));
        // Uma janela clicada nela mesma não se repete.
        assert_eq!(say(&raw(Kind::Right, Role::Other, "Bloco", "Bloco"), ""), tr!("Clique com o botão direito em “{}”", "Bloco"));
        assert_eq!(say(&Raw { secret: true, ..raw(Kind::Typed, Role::Other, "", "") }, ""), tr!("Digite a senha"));
        assert_eq!(tidy("  a\r\n\u{200e}b\t c "), "a b c");
        assert_eq!(tidy(&"é".repeat(200)).chars().count(), 80);
    }
    #[test]
    fn que_parte_da_tela() {
        let r = |a, b, c, d| RECT { left: a, top: b, right: c, bottom: d };
        let s = r(0, 0, 1920, 1080);
        assert_eq!(frame(Some(r(100, 100, 900, 700)), None, s), r(100, 100, 900, 700));
        // O menu sai com a janela de onde ele veio, sem passar da tela.
        assert_eq!(frame(Some(r(850, 600, 1050, 900)), Some(r(-8, 100, 900, 700)), s), r(0, 100, 1050, 900));
        assert_eq!(frame(Some(r(0, 1032, 1920, 1080)), None, s), s);
        assert_eq!(frame(None, None, s), s);
    }
    #[test]
    fn a_foto_e_o_ponto() {
        let s = Shot { x: -100, y: 0, img: Image::new(400, 300, [1, 2, 3, 255]), windows: vec![(RECT { left: 50, top: 20, right: 350, bottom: 260 }, 7)], screens: vec![RECT { left: 0, top: 0, right: 400, bottom: 300 }] };
        let h = HWND(7 as _);
        let (i, p) = cut(&s, Some(POINT { x: 0, y: 30 }), h, Some(h)).unwrap();
        assert_eq!((i.w, i.h, p), (300, 240, Some((50, 10))));
        // Fora da janela, a tela toda.
        let (i, p) = cut(&s, Some(POINT { x: -90, y: 5 }), h, Some(h)).unwrap();
        assert_eq!((i.w, p), (400, Some((10, 5))));
        assert_eq!(cut(&s, None, h, None).unwrap().1, None);
    }
    #[test]
    fn so_os_atalhos_tem_nome() {
        let m = |vk, ctrl, alt, win| meant(vk, ctrl, alt, win, false, || "X".into());
        assert_eq!(m(0x41, false, false, false), Some(None));
        assert_eq!(m(0x43, true, false, false), Some(Some("Ctrl + X".into())));
        // AltGr escreve um símbolo: não é atalho.
        assert_eq!(m(0x51, true, true, false), Some(None));
        assert_eq!(m(0x45, false, false, true), Some(Some("Windows + X".into())));
        assert_eq!(m(0x0d, false, false, false), Some(Some("X".into())));
        assert_eq!(m(0xa2, true, false, false), None);
        assert_eq!(meant(0x53, true, false, false, true, || "S".into()), Some(Some("Ctrl + Shift + S".into())));
    }
    #[test]
    fn o_gancho_entende_os_gestos() {
        let (jobs, todo) = channel();
        let seen = std::thread::spawn(move || {
            todo.iter().map(|j| match j {
                Job::Click(r, p, go) => {
                    let _ = go.send(());
                    format!("clique {r} {}", p.x)
                }
                Job::Keys(s) => s,
                Job::Typed => "letra".into(),
                Job::Fix(k) => format!("{k:?}"),
            }).collect::<Vec<String>>()
        });
        let hush = Arc::new(AtomicBool::new(false));
        HOOK.set(Some(Hook { jobs, hush: hush.clone(), last: None, down: None, key: 0 }));
        // Bem fora da tela, onde não há janela nenhuma.
        let go = |m: u32, x: i32, time: u32| {
            let e = MSLLHOOKSTRUCT { pt: POINT { x, y: -30000 }, time, ..Default::default() };
            mouse(HC_ACTION as i32, WPARAM(m as usize), LPARAM(&e as *const _ as isize));
        };
        for t in [1000, 1100] {
            go(WM_LBUTTONDOWN, -30000, t);
            go(WM_LBUTTONUP, -30000, t + 50);
        }
        // O terceiro clique seguido é um clique novo.
        go(WM_LBUTTONDOWN, -30000, 1200);
        go(WM_LBUTTONUP, -29900, 1300);
        go(WM_RBUTTONDOWN, -29000, 9000);
        hush.store(true, SeqCst);
        go(WM_LBUTTONDOWN, -28000, 20000);
        HOOK.set(None);
        assert_eq!(seen.join().unwrap(), ["clique false -30000", "Double", "clique false -30000", "Drag", "clique true -29000"]);
    }
    extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    /// Mostra uma janela pequena por um instante e fotografa só ela. Não mexe no mouse.
    #[test]
    #[ignore]
    fn grava_uma_janela_de_verdade() {
        let (tx, rx) = channel();
        let t = std::thread::spawn(move || unsafe {
            let me: HINSTANCE = GetModuleHandleW(None).unwrap().into();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: me, lpszClassName: w!("SmoothStepsTeste"), ..Default::default() });
            let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_NOACTIVATE, w!("SmoothStepsTeste"), w!("Janela do teste"), WS_POPUP, 40, 40, 400, 240, None, None, Some(me), None).unwrap();
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("BUTTON"), w!("Botão de teste"), WS_CHILD | WS_VISIBLE, 100, 80, 160, 50, Some(h), None, Some(me), None).unwrap();
            let _ = ShowWindow(h, SW_SHOWNA);
            tx.send((GetCurrentThreadId(), h.0 as isize)).unwrap();
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                DispatchMessageW(&m);
            }
            let _ = DestroyWindow(h);
        });
        let (id, _) = rx.recv().unwrap();
        std::thread::sleep(Duration::from_millis(400));
        let (jobs, todo) = channel();
        let (out, news) = channel();
        let help = std::thread::spawn(move || help(todo, out, || {}));
        let mut took = vec![];
        for _ in 0..3 {
            let (go, done) = channel();
            let t = std::time::Instant::now();
            jobs.send(Job::Click(false, POINT { x: 200, y: 145 }, go)).unwrap();
            done.recv().unwrap();
            took.push(t.elapsed().as_millis());
        }
        drop(jobs);
        help.join().unwrap();
        unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)).unwrap() };
        t.join().unwrap();
        println!("o clique esperou {took:?} ms");
        let v: Vec<Raw> = news.iter().filter_map(|n| if let News::Step(s) = n { Some(*s) } else { None }).collect();
        assert_eq!(v.len(), 3);
        for r in v {
            assert_eq!((r.name.as_str(), r.role, r.window.as_str()), ("Botão de teste", Role::Button, "Janela do teste"));
            assert_eq!((r.size, r.at), ((400, 240), Some((160, 105))));
        }
    }
    /// Os ganchos entram e saem na hora, sem deixar nada para trás.
    #[test]
    #[ignore]
    fn liga_e_desliga() {
        let t = std::time::Instant::now();
        let mut a = Tape::start(|| {}).unwrap();
        a.pause(true);
        a.stop();
        assert!(a.all.is_empty() && t.elapsed() < Duration::from_secs(2));
    }
}
