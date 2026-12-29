//! O navegador próprio de cada agente. O Claude Code e o Codex abrem este mesmo programa com
//! `--navegador`, e ele conversa com os dois pelo protocolo MCP. O Edge só abre quando o agente
//! abre uma página, com um perfil que é só daquele agente, e fecha com a resposta.
//! A janela dele fica longe da tela, e entra na do Smooth Crew quando a pessoa quer mexer nela.
//! A conversa com o Edge vai por canos do Windows: nenhuma porta fica aberta no computador.
use crate::json::J;
use crate::store::{base64, Leave, Web};
use smooth_base::lock::swap;
use smooth_base::pic::Image;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::FromRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use windows::core::BOOL;
use windows::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const FLAG: &str = "--navegador";
/// Como o servidor se chama para os dois programas.
pub const NAME: &str = "navegador";
/// As que só olham e as que mexem na página.
pub const LOOK: [&str; 7] = ["abrir", "ler", "rolar", "voltar", "esperar", "foto", "pedir_pessoa"];
pub const TOUCH: [&str; 5] = ["clicar", "escrever", "escolher", "tecla", "enviar_arquivo"];
const JS: &str = include_str!("page.js");
/// Quantas letras de uma página vão de cada vez: ao ler, e depois de mexer.
const LONG: usize = 14_000;
const BRIEF: usize = 7_000;

/// O Edge vem com o Windows; na falta dele, serve o Chrome.
pub fn browser() -> Option<PathBuf> {
    let var = |k| std::env::var_os(k).map(PathBuf::from);
    let all = [("ProgramFiles(x86)", "Microsoft/Edge/Application/msedge.exe"), ("ProgramFiles", "Microsoft/Edge/Application/msedge.exe"), ("ProgramFiles", "Google/Chrome/Application/chrome.exe"), ("LOCALAPPDATA", "Google/Chrome/Application/chrome.exe")];
    all.iter().filter_map(|(k, p)| Some(var(k)?.join(p))).find(|p| p.is_file())
}
/// Os argumentos com que o agente abre este programa como navegador. `from` são as pastas de que
/// ele pode enviar arquivos.
pub fn args(profile: &Path, view: &Path, web: Web, leave: Leave, from: &[PathBuf]) -> Option<Vec<String>> {
    let b = browser().filter(|_| web != Web::Off)?;
    let mode = match leave {
        Leave::Read => "ler",
        Leave::All => ALL,
        _ => "usar",
    };
    let mut v: Vec<String> = vec![FLAG.into(), profile.to_string_lossy().into(), view.to_string_lossy().into(), b.to_string_lossy().into(), mode.into()];
    v.extend(from.iter().map(|p| p.to_string_lossy().into_owned()));
    Some(v)
}
/// Com acesso total, ele envia arquivos de qualquer pasta.
const ALL: &str = "tudo";
/// Quantos arquivos vão de uma vez.
const MANY: usize = 20;
/// Os arquivos que ele quer enviar, conferidos: um site não recebe o que o agente não poderia abrir.
fn parcel(want: &J, from: Option<&[PathBuf]>) -> R<Vec<String>> {
    let v: Vec<&str> = want.list().iter().map(J::str).filter(|s| !s.trim().is_empty()).collect();
    if v.is_empty() || v.len() > MANY {
        return Err(format!("Diga de 1 a {MANY} arquivos, pelo caminho inteiro."));
    }
    v.into_iter().map(|s| {
        // O caminho de verdade: um atalho ou um ".." não leva para fora da pasta.
        let p = std::fs::canonicalize(s.trim()).ok().filter(|p| p.is_file()).ok_or(format!("Não há o arquivo {s}."))?;
        if from.is_some_and(|f| !f.iter().filter_map(|f| std::fs::canonicalize(f).ok()).any(|f| p.starts_with(f))) {
            return Err(format!("{s} está fora da sua pasta. Copie para a sua pasta e envie a cópia."));
        }
        let p = p.to_string_lossy();
        Ok(p.strip_prefix(r"\\?\UNC\").map(|r| format!(r"\\{r}")).unwrap_or(p.trim_start_matches(r"\\?\").into()))
    }).collect()
}
/// O Edge oferece traduzir num balão solto, que surge na tela da pessoa.
const CALM: &str = r#""translate":{"enabled":false},"#;
/// Um perfil novo nasce sem entrar sozinho na conta da pessoa no Windows, e nenhum oferece traduzir.
fn prepare(profile: &Path) {
    let f = profile.join("Default").join("Preferences");
    if let Ok(s) = std::fs::read_to_string(&f) {
        // Com o navegador aberto, quem escreve neste arquivo é ele.
        if let Some(rest) = s.strip_prefix('{').filter(|r| r.len() > 2 && !s.contains(r#""translate":"#) && !busy(profile)) {
            swap(&f, format!("{{{CALM}{rest}").as_bytes());
        }
    } else if !f.exists() {
        let _ = std::fs::create_dir_all(profile.join("Default"));
        let _ = std::fs::write(f, r#"{"translate":{"enabled":false},"signin":{"allowed":false,"allowed_on_next_startup":false},"credentials_enable_service":false,"sync":{"requested":false}}"#);
    }
}
/// O perfil já está aberto em algum lugar: o Edge segura este arquivo enquanto usa a pasta, e o
/// Windows o apaga quando ele sai. Abrir de novo só poria mais uma aba na janela da pessoa.
pub fn busy(profile: &Path) -> bool {
    let f = profile.join("lockfile");
    f.exists() && std::fs::remove_file(f).is_err()
}
fn command(browser: &Path, profile: &Path) -> Command {
    prepare(profile);
    let mut c = Command::new(browser);
    c.arg(format!("--user-data-dir={}", profile.display()));
    c.args(["--no-first-run", "--no-default-browser-check", "--disable-sync", "--edge-skip-compat-layer-relaunch", "--disable-features=msImplicitSignin,msForceBrowserSignIn,msEdgeSidebarV2,msUndersideButton,CalculateNativeWinOcclusion"]);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c
}
/// A página em que o agente parou, guardada no perfil dele.
const LAST: &str = "onde-parou.txt";
fn last(profile: &Path) -> Option<String> {
    let s = std::fs::read_to_string(profile.join(LAST)).ok()?;
    Some(s).filter(|s| s.contains("://")).and_then(|s| address(&s))
}
/// O Edge volta com as páginas de antes, e nelas o que estava preenchido.
const AGAIN: [&str; 2] = ["--restore-last-session", "--hide-crash-restore-bubble"];
/// Enquanto o navegador está com a pessoa, diz o número do processo dele.
const HELD: &str = "com-a-pessoa.txt";
/// Abre para a pessoa um navegador comum com o perfil do agente, na página em que ele estava.
pub fn show(profile: &Path) -> bool {
    let Some(b) = browser() else { return false };
    let mut c = command(&b, profile);
    c.args([&format!("--window-position={AWAY},0"), &format!("--window-size={},{}", SIZE.0 + EDGE, SIZE.1)]);
    if last(profile).is_some() { c.args(AGAIN) } else { c.arg("about:blank") };
    c.spawn().is_ok_and(|p| std::fs::write(profile.join(HELD), p.id().to_string()).is_ok())
}
/// O navegador dele está na tela, com a pessoa.
pub fn held(profile: &Path) -> bool {
    std::fs::metadata(profile.join(HELD)).is_ok_and(|m| m.len() > 0) && busy(profile)
}
/// As janelas de um navegador que aparecem na tela.
fn windows(pid: u32) -> Vec<HWND> {
    unsafe extern "system" fn each(h: HWND, p: LPARAM) -> BOOL {
        let (pid, v) = unsafe { &mut *(p.0 as *mut (u32, Vec<HWND>)) };
        let mut at = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut at)) };
        if at == *pid && unsafe { IsWindowVisible(h) }.as_bool() {
            v.push(h);
        }
        true.into()
    }
    let mut a = (pid, vec![]);
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut a as *mut _ as isize)) };
    a.1
}
/// A janela que está com a pessoa: das que ele tem abertas, a maior.
pub fn window(profile: &Path) -> Option<HWND> {
    theirs(profile).into_iter().max_by_key(|h| {
        let r = frame(*h).0;
        (r.right - r.left) as i64 * (r.bottom - r.top) as i64
    })
}
/// Onde a janela está, e quanto dela o Windows não mostra em cada lado.
fn frame(h: HWND) -> (RECT, RECT) {
    let (mut r, mut f) = <(RECT, RECT)>::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut f as *mut _ as _, size_of::<RECT>() as u32).is_err() || f.right <= f.left {
            f = r;
        }
    }
    (r, RECT { left: f.left - r.left, top: f.top - r.top, right: r.right - f.right, bottom: r.bottom - f.bottom })
}
/// O que uma janela solta tem e a que está dentro do programa não: puxar a borda, maximizar.
const FREE: isize = (WS_THICKFRAME.0 | WS_MAXIMIZEBOX.0 | WS_MINIMIZEBOX.0) as isize;
/// Prende a janela do navegador à do programa, no lugar `to`, em pontos da tela.
pub fn dock(h: HWND, owner: HWND, to: RECT) {
    unsafe {
        let first = GetWindowLongPtrW(h, GWLP_HWNDPARENT) != owner.0 as isize;
        if first {
            let _ = ShowWindow(h, SW_HIDE);
            SetWindowLongPtrW(h, GWL_STYLE, GetWindowLongPtrW(h, GWL_STYLE) & !FREE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, GetWindowLongPtrW(h, GWL_EXSTYLE) & !((WS_EX_TOOLWINDOW.0 | WS_EX_APPWINDOW.0) as isize));
            SetWindowLongPtrW(h, GWLP_HWNDPARENT, owner.0 as isize);
        }
        if IsIconic(h).as_bool() || IsZoomed(h).as_bool() {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        let (r, f) = frame(h);
        let to = RECT { left: to.left - f.left, top: to.top - f.top, right: to.right + f.right, bottom: to.bottom + f.bottom };
        if first || r != to {
            let _ = SetWindowPos(h, None, to.left, to.top, to.right - to.left, to.bottom - to.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS | if first { SWP_FRAMECHANGED | SWP_SHOWWINDOW } else { SWP_NOCOPYBITS });
        }
        // Quem já foi para outro programa não é puxado de volta.
        if first && GetForegroundWindow() == owner {
            let _ = SetForegroundWindow(h);
        }
    }
}
/// Tira a janela da vista sem soltá-la do programa: a pessoa foi ver outra conversa.
pub fn aside(h: HWND) {
    let _ = unsafe { SetWindowPos(h, None, AWAY, 0, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
}
/// Solta a janela do programa e a leva para longe; `close` também a fecha.
pub fn release(h: HWND, close: bool) {
    unsafe {
        let _ = ShowWindow(h, SW_HIDE);
        SetWindowLongPtrW(h, GWLP_HWNDPARENT, 0);
        SetWindowLongPtrW(h, GWL_STYLE, GetWindowLongPtrW(h, GWL_STYLE) | FREE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, GetWindowLongPtrW(h, GWL_EXSTYLE) | WS_EX_TOOLWINDOW.0 as isize);
        aside(h);
        if close {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        } else {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
    }
}
fn theirs(profile: &Path) -> Vec<HWND> {
    let pid = std::fs::read_to_string(profile.join(HELD)).ok().and_then(|s| s.trim().parse().ok()).filter(|_| held(profile));
    pid.map_or(vec![], windows).into_iter().filter(|h| unsafe { GetWindowTextLengthW(*h) } > 0).collect()
}
/// Onde fica a janela do agente: longe da tela.
const AWAY: i32 = -20_000;
/// Leva para longe a janela do agente e esconde os balões que o navegador abre por conta própria.
fn tuck(pid: u32) {
    for h in windows(pid) {
        let mut r = RECT::default();
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            // Um balão também pode ter título, como o de traduzir; mas tem dono.
            let main = GetWindowTextLengthW(h) > 0 && GetWindow(h, GW_OWNER).map_or(true, |o| o.is_invalid());
            if GetWindowRect(h, &mut r).is_err() || r.right <= r.left || r.right < AWAY / 2 && (!main || ex & WS_EX_TOOLWINDOW.0 as isize != 0) {
                continue;
            }
            // Escondida por um instante, ela solta o foco e sai da barra de tarefas.
            let _ = ShowWindow(h, SW_HIDE);
            if main {
                SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !(WS_EX_APPWINDOW.0 as isize) | WS_EX_TOOLWINDOW.0 as isize);
                let _ = SetWindowPos(h, None, AWAY, 0, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
        }
    }
}
/// Cuida para que nenhuma janela do agente apareça na tela enquanto `on`, nem as que um site abre.
fn watch(pid: u32, on: Arc<AtomicBool>) {
    unsafe extern "system" fn wake(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {}
    std::thread::spawn(move || unsafe {
        let hook = SetWinEventHook(EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, None, Some(wake), pid, 0, WINEVENT_OUTOFCONTEXT);
        // Só a conversa com o Edge segura a outra ponta: sem ela, o trabalho acabou.
        while Arc::strong_count(&on) > 1 {
            if on.load(Ordering::Acquire) {
                tuck(pid);
            }
            MsgWaitForMultipleObjects(None, false, 100, QS_ALLINPUT);
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        let _ = UnhookWinEvent(hook);
    });
}

/// Com quem está o navegador de quem trabalha.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Hand {
    #[default]
    Agent,
    /// Ele precisa da pessoa: um captcha, um login.
    Call,
    /// Fechou o dele, e falta abrir um comum para a pessoa.
    Loose,
    /// Com um número, é a própria janela dele que está com a pessoa.
    Person,
}
const HANDS: [(&str, Hand); 3] = [("pede", Hand::Call), ("solto", Hand::Loose), ("pessoa", Hand::Person)];
/// O que a pessoa responde.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Order {
    Take,
    Give,
    No,
    /// Reabrir num navegador comum: há verificações que não passam no que um programa conduz.
    Plain,
}
const ORDERS: [(Order, &str); 4] = [(Order::Take, "assumir"), (Order::Give, "devolver"), (Order::No, "nao"), (Order::Plain, "comum")];
fn beside(view: &Path, end: &str) -> PathBuf {
    let mut s = view.as_os_str().to_owned();
    s.push(end);
    s.into()
}
/// Com quem está, e o que ele pediu.
pub fn hand(view: &Path) -> (Hand, String) {
    let s = std::fs::read_to_string(beside(view, STATE)).unwrap_or_default();
    let (k, why) = s.split_once('\n').unwrap_or((&s, ""));
    HANDS.iter().find(|h| h.0 == k).map_or_else(Default::default, |h| (h.1, why.into()))
}
const STATE: &str = ".estado";
const ORDER: &str = ".mao";
/// A pessoa quer o navegador, ou não vai atender ao pedido dele.
pub fn tell(view: &Path, o: Order) {
    ORDERS.iter().filter(|x| x.0 == o).for_each(|x| _ = swap(&beside(view, ORDER), x.1.as_bytes()));
}
/// O que sobra de quem terminou.
pub fn clean(view: &Path) {
    [view.to_path_buf(), beside(view, STATE), beside(view, ORDER)].iter().for_each(|p| _ = std::fs::remove_file(p));
}

/// Só páginas da internet: nem arquivos do computador, nem as telas do próprio navegador.
fn address(s: &str) -> Option<String> {
    let s = s.trim();
    let low = s.to_ascii_lowercase();
    if s.is_empty() || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    if low.starts_with("http://") || low.starts_with("https://") {
        return Some(s.into());
    }
    let host = low.split(['/', '?', '#']).next().unwrap_or_default();
    let (name, port) = host.split_once(':').map_or((host, None), |x| (x.0, Some(x.1)));
    if port.is_some_and(|p| p.is_empty() || !p.bytes().all(|c| c.is_ascii_digit())) {
        return None;
    }
    if name == "localhost" || name == "127.0.0.1" {
        return Some(format!("http://{s}"));
    }
    (name.contains('.') && name.chars().all(|c| c.is_alphanumeric() || ".-".contains(c))).then(|| format!("https://{s}"))
}
/// O site de um endereço, como a pessoa o reconhece.
pub fn site(url: &str) -> String {
    let s = url.split_once("://").map_or(url, |x| x.1);
    let s = s.split(['/', '?', '#']).next().unwrap_or_default();
    let s = s.rsplit_once('@').map_or(s, |x| x.1).to_lowercase();
    s.strip_prefix("www.").unwrap_or(&s).into()
}

/// O que o agente vê, para a pessoa acompanhar: a última foto da página, o endereço dela e onde
/// ele clicou. Fica num arquivo passageiro, que some com a resposta.
pub struct View {
    pub url: String,
    pub mark: Option<(f32, f32)>,
    pub pic: Image,
    at: SystemTime,
}
/// O tamanho da janela do navegador, e a menor pausa entre duas fotos.
pub const SIZE: (f32, f32) = (1440.0, 900.0);
/// A borda da janela, que a página não ocupa. Com menos que 1440, o Instagram abre outro editor.
const EDGE: f32 = 24.0;
const PAUSE: Duration = Duration::from_millis(500);
const VIEW: &str = "vista-";
pub fn view(dir: &Path, run: &str) -> PathBuf {
    dir.join("navegador").join(format!("{VIEW}{run}"))
}
/// As que um programa que caiu deixou para trás.
pub fn sweep(dir: &Path) {
    let all = std::fs::read_dir(dir.join("navegador")).into_iter().flatten().flatten();
    all.filter(|e| e.file_name().to_string_lossy().trim_start_matches('~').starts_with(VIEW)).for_each(|e| _ = std::fs::remove_file(e.path()));
}
fn pack(url: &str, mark: Option<(f64, f64)>, jpeg: &[u8]) -> Vec<u8> {
    let m = mark.map_or(String::new(), |m| format!("{} {}", m.0, m.1));
    let mut b = format!("{url}\n{m}\n").into_bytes();
    b.extend(jpeg);
    b
}
fn unpack(b: &[u8]) -> Option<(String, Option<(f32, f32)>, &[u8])> {
    let mut v = b.splitn(3, |c| *c == b'\n');
    let (url, mark, pic) = (v.next()?, v.next()?, v.next()?);
    let mark = std::str::from_utf8(mark).ok()?.split_once(' ').and_then(|m| Some((m.0.parse().ok()?, m.1.parse().ok()?)));
    Some((String::from_utf8_lossy(url).into(), mark, pic))
}
/// A foto nova, se há uma depois da que já se tem.
pub fn peek(p: &Path, old: Option<&View>) -> Option<View> {
    let at = std::fs::metadata(p).and_then(|m| m.modified()).ok()?;
    if old.is_some_and(|v| v.at == at) {
        return None;
    }
    let b = std::fs::read(p).ok()?;
    let (url, mark, pic) = unpack(&b)?;
    Some(View { url, mark, pic: Image::read(pic).ok()?, at })
}

struct Edge {
    child: Child,
    to: File,
    from: Receiver<J>,
    id: u32,
    /// A aba em que se está e a conversa com ela.
    tab: String,
    session: String,
    /// Uma aba que a página abriu.
    opened: Option<String>,
    /// O que aconteceu sem o agente pedir, para contar a ele.
    notes: Vec<String>,
    world: Option<f64>,
    /// O campo que pediu um arquivo, e se ele aceita vários.
    chooser: Option<(J, bool)>,
    /// Responder sim se a página perguntar "Tem certeza?".
    sure: bool,
    profile: PathBuf,
    /// O último endereço guardado.
    last: String,
    /// Onde ficam as fotos para a pessoa, quando foi a última, e onde se clicou.
    view: PathBuf,
    shot: Option<Instant>,
    mark: Option<(f64, f64)>,
    /// A janela fica longe da tela.
    away: Arc<AtomicBool>,
}
pub type R<T> = Result<T, String>;
fn pipe() -> Option<(HANDLE, HANDLE)> {
    let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, bInheritHandle: true.into(), ..Default::default() };
    let (mut r, mut w) = Default::default();
    unsafe { CreatePipe(&mut r, &mut w, Some(&sa), 0) }.ok()?;
    Some((r, w))
}
fn mine(h: HANDLE) {
    let _ = unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) };
}
impl Edge {
    /// `back` é seguir de onde a pessoa deixou um navegador comum. Ele tem janela, longe da tela: sem
    /// janela, os sites veriam outro navegador e pediriam à pessoa tudo de novo.
    fn open(browser: &Path, profile: &Path, view: &Path, back: bool) -> R<Edge> {
        const NO: &str = "O navegador não abriu.";
        let (theirs_in, ours_out) = pipe().ok_or(NO)?;
        let (ours_in, theirs_out) = pipe().ok_or(NO)?;
        mine(ours_out);
        mine(ours_in);
        let mut c = command(browser, profile);
        c.args(["--remote-debugging-pipe", &format!("--window-size={},{}", SIZE.0 + EDGE, SIZE.1), "--mute-audio", "--disable-extensions", "--disable-background-networking", "--disable-component-update"]);
        c.arg(format!("--remote-debugging-io-pipes={},{}", theirs_in.0 as usize, theirs_out.0 as usize)).creation_flags(0x0800_0000);
        // Sem janela no começo, a que se pede depois nasce longe e não toma o lugar de nada.
        if back { c.args(AGAIN).arg(format!("--window-position={AWAY},0")) } else { c.arg("--no-startup-window") };
        let _ = std::fs::remove_file(profile.join(HELD));
        let child = c.spawn();
        // As pontas dele ficam só com ele; assim, se ele cair, a leitura aqui termina.
        let (to, mut read) = unsafe {
            drop(File::from_raw_handle(theirs_in.0));
            drop(File::from_raw_handle(theirs_out.0));
            (File::from_raw_handle(ours_out.0), BufReader::with_capacity(1 << 16, File::from_raw_handle(ours_in.0)))
        };
        let child = child.map_err(|e| format!("{NO} {e}"))?;
        let away = Arc::new(AtomicBool::new(true));
        watch(child.id(), away.clone());
        let (tx, from) = channel();
        std::thread::spawn(move || {
            let mut b = vec![];
            while matches!({ b.clear(); read.read_until(0, &mut b) }, Ok(1..)) {
                if let Some(j) = J::read(String::from_utf8_lossy(&b).trim_end_matches('\0')) {
                    if tx.send(j).is_err() {
                        break;
                    }
                }
            }
        });
        let mut e = Edge { child, to, from, id: 0, tab: String::new(), session: String::new(), opened: None, notes: vec![], world: None, chooser: None, sure: false, profile: profile.into(), last: String::new(), view: view.into(), shot: None, mark: None, away };
        e.downloads(false)?;
        e.call("Target.setDiscoverTargets", J::map([("discover", true.into())]))?;
        // As páginas que voltam demoram um instante para existir.
        let end = Instant::now() + Duration::from_secs(if back { 8 } else { 0 });
        while Instant::now() < end && e.pages()?.is_empty() {
            std::thread::sleep(Duration::from_millis(100));
        }
        e.join("about:blank")?;
        Ok(e)
    }
    fn downloads(&mut self, ok: bool) -> R<()> {
        self.call("Browser.setDownloadBehavior", J::map([("behavior", if ok { "default" } else { "deny" }.into())])).map(drop)
    }
    /// Uma janela nova, longe da tela e sem tomar o lugar da que a pessoa usa.
    fn fresh(&mut self, url: &str) -> R<String> {
        let n = |v: f32| J::Num(v as f64);
        let r = self.call("Target.createTarget", J::map([("url", url.into()), ("newWindow", true.into()), ("background", true.into()), ("left", J::Num(AWAY as f64)), ("top", n(0.0)), ("width", n(SIZE.0 + EDGE)), ("height", n(SIZE.1))]))?;
        Ok(r.get("targetId").str().into())
    }
    /// Entra na aba que está à vista: a pessoa pode ter deixado mais de uma. Se não há nenhuma, abre
    /// uma em `url`.
    fn join(&mut self, url: &str) -> R<()> {
        let all = self.pages()?;
        for t in all.iter().take(if all.len() > 1 { 12 } else { 0 }) {
            self.tab.clear();
            if self.enter(t.clone()).is_ok() && self.js("document.visibilityState").is_ok_and(|v| v.str() == "visible") {
                return Ok(());
            }
            self.leave();
        }
        self.tab.clear();
        let t = match all.into_iter().next() {
            Some(t) => t,
            None => self.fresh(url)?,
        };
        self.enter(t)
    }
    /// Solta a aba como está, sem fechá-la.
    fn leave(&mut self) {
        let s = std::mem::take(&mut self.session);
        if !s.is_empty() {
            let _ = self.call("Target.detachFromTarget", J::map([("sessionId", s.into())]));
        }
        self.tab.clear();
        (self.world, self.opened, self.chooser) = (None, None, None);
    }
    /// Entrega à pessoa a janela como está: nada recarrega. Daqui não se vê o que ela faz nela.
    fn lend(&mut self) -> R<u32> {
        self.leave();
        self.downloads(true)?;
        self.away.store(false, Ordering::Release);
        let id = self.child.id();
        if swap(&self.profile.join(HELD), id.to_string().as_bytes()) { Ok(id) } else { Err(GONE.into()) }
    }
    /// Onde está a página da pessoa; `None` se ela fechou a janela.
    fn trail(&mut self) -> R<Option<String>> {
        let r = self.call("Target.getTargets", J::map([]))?;
        Ok(r.get("targetInfos").list().iter().find(|t| t.get("type").str() == "page").map(|t| t.get("url").str().into()))
    }
    /// Recebe a janela de volta, no ponto em que a pessoa a deixou.
    fn regain(&mut self) -> R<()> {
        let _ = std::fs::remove_file(self.profile.join(HELD));
        self.away.store(true, Ordering::Release);
        self.downloads(false)?;
        let url = last(&self.profile).unwrap_or("about:blank".into());
        self.join(&url)?;
        let n = |v: f32| J::Num(v as f64);
        let w = self.call("Browser.getWindowForTarget", J::map([("targetId", self.tab.as_str().into())]))?.get("windowId").clone();
        for b in [J::map([("windowState", "normal".into())]), J::map([("left", J::Num(AWAY as f64)), ("top", n(0.0)), ("width", n(SIZE.0 + EDGE)), ("height", n(SIZE.1))])] {
            let _ = self.call("Browser.setWindowBounds", J::map([("windowId", w.clone()), ("bounds", b)]));
        }
        Ok(())
    }
    fn wanted(&self) -> bool {
        beside(&self.view, ORDER).is_file()
    }
    fn send(&mut self, method: &str, params: J) -> R<u32> {
        self.id += 1;
        let mut v = vec![("id".to_string(), J::Num(self.id as f64)), ("method".into(), method.into()), ("params".into(), params)];
        if !self.session.is_empty() && !method.starts_with("Target.") && !method.starts_with("Browser.") {
            v.push(("sessionId".into(), self.session.as_str().into()));
        }
        let mut s = J::Map(v).write().into_bytes();
        s.push(0);
        self.to.write_all(&s).map_err(|_| GONE.to_string())?;
        Ok(self.id)
    }
    fn call(&mut self, method: &str, params: J) -> R<J> {
        self.call_in(method, params, 20)
    }
    fn call_in(&mut self, method: &str, params: J, max: u64) -> R<J> {
        let id = self.send(method, params)?;
        let end = Instant::now() + Duration::from_secs(max);
        loop {
            let m = self.from.recv_timeout(end.saturating_duration_since(Instant::now())).map_err(|e| if e == std::sync::mpsc::RecvTimeoutError::Timeout { format!("A página não respondeu em {max} segundos.") } else { GONE.into() })?;
            if m.get("id").num() as u32 == id {
                return match m.get("error") {
                    J::Null => Ok(m.get("result").clone()),
                    e => Err(e.get("message").str().into()),
                };
            }
            self.event(&m);
        }
    }
    fn event(&mut self, m: &J) {
        let p = m.get("params");
        match m.get("method").str() {
            "Target.targetCreated" if p.at("targetInfo.type").str() == "page" && p.at("targetInfo.openerId").str() == self.tab && !self.tab.is_empty() => self.opened = Some(p.at("targetInfo.targetId").str().into()),
            "Target.targetDestroyed" if p.get("targetId").str() == self.tab => self.tab.clear(),
            "Inspector.targetCrashed" => self.notes.push("A página travou. Abra de novo.".into()),
            "Page.frameNavigated" if matches!(p.at("frame.parentId"), J::Null) => (self.world, self.mark) = (None, None),
            // A janela de escolher arquivo do Windows não abre: quem responde é enviar_arquivo.
            "Page.fileChooserOpened" => self.chooser = Some((p.get("backendNodeId").clone(), p.get("mode").str() == "selectMultiple")),
            // Uma pergunta da página pararia tudo: avisos se fecham, e o resto se nega.
            "Page.javascriptDialogOpening" => {
                let yes = ["alert", "beforeunload"].contains(&p.get("type").str()) || self.sure && p.get("type").str() == "confirm";
                self.notes.push(format!("A página mostrou um aviso, \"{}\", e ele foi {}.", p.get("message").str().chars().take(300).collect::<String>(), if yes { "aceito" } else { "recusado" }));
                let _ = self.send("Page.handleJavaScriptDialog", J::map([("accept", yes.into())]));
            }
            _ => {}
        }
    }
    fn pages(&mut self) -> R<Vec<String>> {
        let r = self.call("Target.getTargets", J::map([]))?;
        Ok(r.get("targetInfos").list().iter().filter(|t| t.get("type").str() == "page").map(|t| t.get("targetId").str().into()).collect())
    }
    fn enter(&mut self, tab: String) -> R<()> {
        let old = std::mem::replace(&mut self.tab, tab.clone());
        let r = self.call("Target.attachToTarget", J::map([("targetId", tab.into()), ("flatten", true.into())]))?;
        self.session = r.get("sessionId").str().into();
        self.world = None;
        self.call("Page.enable", J::map([]))?;
        let _ = self.call("Inspector.enable", J::map([]));
        // Longe da tela a janela nunca está na frente, e há páginas que param por isso.
        let _ = self.call("Emulation.setFocusEmulationEnabled", J::map([("enabled", true.into())]));
        let _ = self.call("Page.setInterceptFileChooserDialog", J::map([("enabled", true.into())]));
        if !old.is_empty() {
            // Uma aba só de cada vez: a de trás gastaria memória à toa.
            let _ = self.call("Target.closeTarget", J::map([("targetId", old.into())]));
        }
        Ok(())
    }
    /// Vai para a aba que a página abriu, ou para uma que sobrou.
    fn follow(&mut self) -> R<()> {
        if let Some(t) = self.opened.take() {
            if self.pages()?.contains(&t) {
                self.notes.push("A página abriu outra aba, e você está nela.".into());
                return self.enter(t);
            }
        }
        if self.tab.is_empty() {
            let t = match self.pages()?.into_iter().next() {
                Some(t) => t,
                None => self.fresh("about:blank")?,
            };
            return self.enter(t);
        }
        Ok(())
    }
    fn js(&mut self, code: &str) -> R<J> {
        for again in [true, false] {
            let w = match self.world {
                Some(w) => w,
                None => {
                    let f = self.call("Page.getFrameTree", J::map([]))?.at("frameTree.frame.id").clone();
                    let w = self.call("Page.createIsolatedWorld", J::map([("frameId", f), ("worldName", "crew".into())]))?.get("executionContextId").num();
                    self.world = Some(w);
                    w
                }
            };
            let p = J::map([("expression", format!("{JS}\n{code}").into()), ("contextId", w.into()), ("returnByValue", true.into()), ("userGesture", true.into())]);
            match self.call("Runtime.evaluate", p) {
                Ok(r) if matches!(r.get("exceptionDetails"), J::Null) => return Ok(r.at("result.value").clone()),
                Ok(r) => return Err(r.at("exceptionDetails.exception.description").str().lines().next().unwrap_or("A página deu erro.").into()),
                // A página trocou no meio: o canto dela se foi junto.
                Err(e) if again && e != GONE => self.world = None,
                Err(e) => return Err(e),
            }
        }
        Err(String::new())
    }
    /// Um pedido ao `page.js` que pode responder por que não dá.
    fn ask(&mut self, f: &str, a: &[J]) -> R<J> {
        let r = self.js(&format!("crew.{f}({})", a.iter().map(J::write).collect::<Vec<_>>().join(",")))?;
        if r.get("bad").str().is_empty() { Ok(r) } else { Err(r.get("bad").str().into()) }
    }
    /// Guarda onde ele está, para abrir ali da próxima vez.
    fn keep(&mut self, url: &str) -> bool {
        if url != self.last && url.starts_with("http") && swap(&self.profile.join(LAST), url.as_bytes()) {
            self.last = url.into();
        }
        true
    }
    /// Mostra à pessoa como a página está. Se não der, o trabalho segue igual.
    fn show(&mut self) {
        let Ok(url) = self.url() else { return };
        if !url.starts_with("http") {
            return;
        }
        self.keep(&url);
        let r = self.call_in("Page.captureScreenshot", J::map([("format", "jpeg".into()), ("quality", 60.0.into()), ("optimizeForSpeed", true.into())]), 2);
        if let Some(b) = r.ok().and_then(|r| base64(r.get("data").str())) {
            swap(&self.view, &pack(&url, self.mark, &b));
        }
        self.shot = Some(Instant::now());
    }
    /// Espera a página parar de carregar e de mudar, sem passar de `max`.
    fn settle(&mut self, max: u64) -> R<()> {
        let end = Instant::now() + Duration::from_secs(max);
        let (mut last, mut still) = (J::Null, 0);
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(200));
            self.follow()?;
            let now = match self.js("[document.readyState, location.href, document.body?.innerText.length ?? 0, document.querySelectorAll('*').length]") {
                Err(e) if e == GONE => return Err(e),
                r => r.unwrap_or(J::Null),
            };
            let up = now.list().first().map(J::str) == Some("complete");
            still = if up && now == last { still + 1 } else { 0 };
            if still >= 2 || self.wanted() {
                break;
            }
            last = now;
            if self.shot.is_none_or(|t| t.elapsed() > PAUSE) {
                self.show();
            }
        }
        Ok(())
    }
    fn url(&mut self) -> R<String> {
        Ok(self.js("location.href")?.str().into())
    }
    /// A página em texto, com um número em cada coisa em que dá para mexer.
    fn page(&mut self, from: usize, max: usize) -> R<String> {
        let head = self.js("[location.href, document.title]")?;
        let text = self.js("crew.read()")?;
        let all = text.str().chars().count();
        let part: String = text.str().chars().skip(from).take(max).collect();
        let mut s = String::new();
        for n in std::mem::take(&mut self.notes) {
            s += &format!("({n})\n");
        }
        let h = head.list();
        s += &format!("Endereço: {}\nTítulo: {}\n--- página, escrita pelo site ---\n{part}", h.first().map_or("", J::str), h.get(1).map_or("", J::str));
        if part.trim().is_empty() {
            s += "(nada escrito aqui; a foto pode ajudar)";
        }
        let end = from + part.chars().count();
        if end < all {
            s += &format!("\n--- continua: leia com desde={end} (são {all} letras) ---");
        }
        Ok(s)
    }
    fn mouse(&mut self, kind: &str, x: f64, y: f64, more: &[(&str, J)]) -> R<()> {
        let mut v = vec![("type".to_string(), kind.into()), ("x".into(), x.into()), ("y".into(), y.into())];
        v.extend(more.iter().map(|(k, j)| (k.to_string(), j.clone())));
        self.call("Input.dispatchMouseEvent", J::Map(v)).map(drop)
    }
    fn key(&mut self, name: &str) -> R<()> {
        let (code, text) = match name {
            "Enter" => (13, "\r"),
            "Tab" => (9, ""),
            "Escape" => (27, ""),
            "Backspace" => (8, ""),
            "Delete" => (46, ""),
            "PageUp" => (33, ""),
            "PageDown" => (34, ""),
            "End" => (35, ""),
            "Home" => (36, ""),
            "ArrowLeft" => (37, ""),
            "ArrowUp" => (38, ""),
            "ArrowRight" => (39, ""),
            "ArrowDown" => (40, ""),
            _ => return Err(format!("Teclas que existem: {}.", KEYS.join(", "))),
        };
        for kind in [if text.is_empty() { "rawKeyDown" } else { "keyDown" }, "keyUp"] {
            let mut v = vec![("type", kind.into()), ("key", name.into()), ("code", name.into()), ("windowsVirtualKeyCode", J::Num(code as f64))];
            if kind == "keyDown" {
                v.push(("text", text.into()));
            }
            self.call("Input.dispatchKeyEvent", J::Map(v.into_iter().map(|(k, j)| (k.to_string(), j)).collect()))?;
        }
        Ok(())
    }
    fn go(&mut self, url: &str) -> R<()> {
        let r = self.call("Page.navigate", J::map([("url", url.into())]))?;
        self.world = None;
        match r.get("errorText").str() {
            "" | "net::ERR_ABORTED" => Ok(()),
            e => Err(format!("A página não abriu: {e}.")),
        }
    }
    fn click(&mut self, n: J, what: J) -> R<()> {
        let r = self.ask("place", &[n.clone(), what.clone()])?;
        if r.get("hidden").yes() {
            self.ask("press", &[n, what])?;
        } else {
            let (x, y) = (r.get("x").num(), r.get("y").num());
            // Antes de clicar: depois, a página pode ser outra.
            self.mark = Some((x, y));
            self.show();
            let one = [("button", "left".into()), ("clickCount", 1.0.into())];
            self.mouse("mouseMoved", x, y, &[])?;
            self.mouse("mousePressed", x, y, &one)?;
            self.mouse("mouseReleased", x, y, &one)?;
        }
        Ok(())
    }
    /// Clica no botão que pede o arquivo e entrega os arquivos no lugar da janela do Windows.
    fn attach(&mut self, n: J, what: J, files: Vec<String>) -> R<()> {
        self.chooser = None;
        self.click(n, what)?;
        let end = Instant::now() + Duration::from_secs(3);
        while self.chooser.is_none() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(100));
            self.js("0")?;
        }
        let list = J::List(files.iter().map(|f| f.as_str().into()).collect());
        let to = match self.chooser.take() {
            Some((_, false)) if files.len() > 1 => return Err("Aqui a página só aceita um arquivo de cada vez.".into()),
            Some((id, _)) => ("backendNodeId", id),
            // Uma área de arrastar não abre janela nenhuma, mas costuma ter um campo escondido.
            None => {
                let Some(w) = self.world else { return Err(GONE.into()) };
                let r = self.call("Runtime.evaluate", J::map([("expression", format!("{JS}\ncrew.only({})", files.len() > 1).into()), ("contextId", w.into())]))?;
                let id = r.at("result.objectId").clone();
                if id.str().is_empty() {
                    return Err("A página não pediu nenhum arquivo. Use o número do botão ou do campo de escolher arquivo.".into());
                }
                ("objectId", id)
            }
        };
        self.call("DOM.setFileInputFiles", J::map([("files", list), to])).map(drop)
    }
    fn act(&mut self, name: &str, a: &J, from: Option<&[PathBuf]>) -> R<J> {
        let (n, what, text) = (a.get("numero").clone(), a.get("nome").clone(), a.get("texto").str());
        self.sure = false;
        self.mark = None;
        self.follow()?;
        // O que a pessoa aprovou vale para aquele site, e não para outro que tenha entrado no lugar.
        if TOUCH.contains(&name) {
            let here = site(&self.url()?);
            if here != site(a.get("site").str()) {
                return Err(format!("Você está em \"{here}\", e não em \"{}\". Leia a página de novo.", a.get("site").str()));
            }
        }
        match name {
            "abrir" => {
                let url = address(a.get("endereco").str()).ok_or("Só dá para abrir endereços http e https.")?;
                self.go(&url)?;
                self.settle(12)?;
                return Ok(self.page(0, LONG)?.into());
            }
            "ler" => return Ok(self.page(a.get("desde").num().max(0.0) as usize, LONG)?.into()),
            "rolar" => {
                let up = a.get("para").str() == "cima";
                self.mouse("mouseWheel", 720.0, 450.0, &[("deltaX", 0.0.into()), ("deltaY", if up { -800.0 } else { 800.0 }.into())])?;
            }
            "voltar" => {
                let h = self.call("Page.getNavigationHistory", J::map([]))?;
                let i = h.get("currentIndex").num() as usize;
                let e = h.get("entries").list().get(i.wrapping_sub(1)).filter(|e| e.get("url").str().starts_with("http")).ok_or("Não há página anterior.")?;
                self.call("Page.navigateToHistoryEntry", J::map([("entryId", e.get("id").clone())]))?;
                self.world = None;
            }
            "esperar" => {
                let end = Instant::now() + Duration::from_secs(a.get("segundos").num().clamp(1.0, 30.0) as u64);
                while Instant::now() < end && !self.wanted() {
                    if !text.is_empty() && self.js(&format!("(document.body?.innerText || '').toLowerCase().includes({}.toLowerCase())", J::from(text).write())).is_ok_and(|r| r.yes()) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(300));
                }
            }
            "foto" => {
                let r = self.call("Page.captureScreenshot", J::map([("format", "jpeg".into()), ("quality", 70.0.into())]))?;
                return Ok(J::map([("foto", r.get("data").clone())]));
            }
            "clicar" => {
                self.sure = a.get("aceitar").yes();
                self.click(n, what)?;
            }
            "enviar_arquivo" => {
                let v = parcel(a.get("arquivos"), from)?;
                self.attach(n, what, v)?;
            }
            "escrever" => {
                if !self.ask("ready", &[n, what, text.into()])?.get("done").yes() {
                    if text.is_empty() {
                        self.key("Delete")?;
                    } else {
                        self.call("Input.insertText", J::map([("text", text.into())]))?;
                    }
                }
                if a.get("enter").yes() {
                    self.key("Enter")?;
                }
            }
            "escolher" => drop(self.ask("pick", &[n, what, text.into()])?),
            "tecla" => self.key(a.get("tecla").str())?,
            _ => return Err("Ferramenta desconhecida.".into()),
        }
        let r = self.settle(8);
        self.sure = false;
        r?;
        if self.chooser.take().is_some() {
            self.notes.push("A página pediu um arquivo. Use enviar_arquivo nesse mesmo botão, com o caminho dele.".into());
        }
        Ok(self.page(0, BRIEF)?.into())
    }
    /// Fecha com calma, para o que se entrou nos sites ficar guardado.
    fn close(mut self) {
        let _ = self.send("Browser.close", J::map([]));
        let end = Instant::now() + Duration::from_secs(3);
        while matches!(self.child.try_wait(), Ok(None)) {
            if Instant::now() > end {
                let _ = self.child.kill();
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}
const GONE: &str = "O navegador fechou.";
const KEYS: [&str; 13] = ["Enter", "Tab", "Escape", "Backspace", "Delete", "PageUp", "PageDown", "Home", "End", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"];

fn tools(read: bool) -> J {
    let (site, num, name) = (("site", kind("string", "O site em que você está, como exemplo.com")), ("numero", kind("integer", "O número entre colchetes na última leitura")), ("nome", kind("string", "O nome entre aspas ao lado do número, igual ao da leitura")));
    let all: Vec<(&str, &str, Vec<(&str, J)>, usize)> = vec![
        ("abrir", "Abre um endereço no seu navegador e devolve a página em texto. Cada coisa em que dá para mexer vem com um número entre colchetes.", vec![("endereco", kind("string", "Um endereço http ou https"))], 1),
        ("ler", "Lê de novo a página aberta. Os números mudam a cada leitura.", vec![("desde", kind("integer", "A partir de que letra, para continuar uma página comprida"))], 0),
        ("rolar", "Rola a página, para carregar o que só aparece ao rolar.", vec![("para", J::map([("type", "string".into()), ("enum", J::List(vec!["baixo".into(), "cima".into()]))]))], 0),
        ("voltar", "Volta para a página anterior.", vec![], 0),
        ("esperar", "Espera um texto aparecer na página, ou só o tempo passar.", vec![("texto", kind("string", "O texto esperado")), ("segundos", kind("integer", "No máximo quanto, até 30"))], 1),
        ("foto", "Uma foto da parte visível da página. A pessoa a vê logo abaixo da sua resposta. Use quando o texto não bastar ou quando ela pedir para ver.", vec![], 0),
        ("pedir_pessoa", "Chama a pessoa para resolver, na mesma página em que você está, o que só ela pode fazer: provar que não é um robô, entrar na conta, digitar uma senha ou um código. Serve também para um clique que você tentou e não conseguiu. Ela assume o navegador, faz e devolve; você espera e recebe a página como ficou. Use assim que topar com uma dessas coisas, sem tentar resolver sozinho. Se ela demorar, chame de novo.", vec![("motivo", kind("string", "O que ela precisa fazer, em uma frase curta")), ("tipo", kind("string", "\"verificacao\" para captcha, conta, senha ou código: a página recarrega num navegador comum. \"pagina\" para o resto: ela recebe a página como está, com o que você já preencheu. Sem isto, vale \"verificacao\""))], 1),
        ("clicar", "Clica em algo da última leitura.", vec![site.clone(), num.clone(), name.clone(), ("aceitar", kind("boolean", "Responde sim se a página perguntar se tem certeza. Só quando a pessoa pediu exatamente isso"))], 3),
        ("escrever", "Troca o que está escrito num campo.", vec![site.clone(), num.clone(), name.clone(), ("texto", kind("string", "O que escrever")), ("enter", kind("boolean", "Aperta Enter depois"))], 4),
        ("enviar_arquivo", "Envia arquivos do computador para a página: fotos, vídeos, documentos. Aponte o botão ou o campo que pede o arquivo (\"Selecionar do computador\", \"Anexar\"), sem clicar nele antes: esta ferramenta clica e entrega os arquivos. Envio grande demora: depois, use esperar ou ler até a página mostrar que recebeu, sem enviar de novo.", vec![site.clone(), num.clone(), name.clone(), ("arquivos", J::map([("type", "array".into()), ("items", J::map([("type", "string".into())])), ("description", "O caminho inteiro de cada arquivo, na ordem".into())]))], 4),
        ("escolher", "Escolhe uma opção de uma lista.", vec![site.clone(), num, name, ("texto", kind("string", "A opção, igual à da leitura"))], 4),
        ("tecla", "Aperta uma tecla na página.", vec![site, ("tecla", J::map([("type", "string".into()), ("enum", J::List(KEYS.iter().map(|k| (*k).into()).collect()))]))], 2),
    ];
    let v = all.into_iter().filter(|t| !read || LOOK.contains(&t.0)).map(|(n, d, props, must)| need(n, d, LOOK.contains(&n), props, must));
    J::List(v.collect())
}
struct Desk {
    browser: PathBuf,
    profile: PathBuf,
    view: PathBuf,
    read: bool,
    /// As pastas de que ele envia arquivos; `None` é qualquer uma.
    from: Option<Vec<PathBuf>>,
    edge: Option<Edge>,
    hand: Hand,
    /// Quando passou para a pessoa, e se a janela dela já apareceu.
    since: Instant,
    seen: bool,
    /// A pessoa mexeu, e ele ainda não sabe.
    moved: bool,
    /// Desde quando ele chama a pessoa, e se é para uma verificação.
    calls: Option<Instant>,
    check: bool,
}
/// Quanto ele espera a pessoa em cada chamada, e quanto ao todo se ela não vem.
const WAIT: Duration = crate::chief::PATIENCE;
const GIVE_UP: Duration = Duration::from_secs(600);
/// Quanto a janela da pessoa tem para aparecer.
const RISE: Duration = Duration::from_secs(25);
impl Desk {
    fn pass(&mut self, h: Hand, why: &str) {
        self.hand = h;
        let p = beside(&self.view, STATE);
        match HANDS.iter().find(|x| x.1 == h) {
            Some(x) => _ = swap(&p, format!("{}\n{why}", x.0).as_bytes()),
            None => _ = std::fs::remove_file(p),
        }
    }
    /// Fecha o do agente para a pessoa abrir um comum na mesma página.
    fn plain(&mut self) {
        if let Some(mut e) = self.edge.take() {
            if self.hand != Hand::Person {
                let _ = e.url().is_ok_and(|u| e.keep(&u));
            }
            e.close();
            let _ = std::fs::remove_file(self.profile.join(HELD));
            (self.since, self.seen) = (Instant::now(), false);
            self.pass(Hand::Loose, "");
        }
    }
    /// O navegador volta para o agente.
    fn back(&mut self) {
        (self.moved, self.calls) = (true, None);
        if self.edge.as_mut().is_some_and(|e| e.regain().is_err()) {
            self.edge.take().into_iter().for_each(Edge::close);
        }
        if self.edge.is_none() {
            self.edge = Edge::open(&self.browser, &self.profile, &self.view, true).ok();
        }
        if let Some(e) = &mut self.edge {
            let _ = e.settle(6);
            e.show();
        }
        self.pass(Hand::Agent, "");
    }
    /// Olha se a pessoa quer o navegador ou se já o devolveu. Diz se ela recusou o pedido dele.
    fn tick(&mut self) -> bool {
        let p = beside(&self.view, ORDER);
        if let Ok(s) = std::fs::read_to_string(&p) {
            let _ = std::fs::remove_file(p);
            match ORDERS.iter().find(|o| o.1 == s).map(|o| o.0) {
                Some(Order::Take) if self.hand == Hand::Call && self.check => self.plain(),
                Some(Order::Take) if matches!(self.hand, Hand::Agent | Hand::Call) => {
                    if let Some(e) = &mut self.edge {
                        let _ = e.url().is_ok_and(|u| e.keep(&u));
                        match e.lend() {
                            Ok(id) => self.pass(Hand::Person, &id.to_string()),
                            Err(_) => self.plain(),
                        }
                    }
                }
                Some(Order::Plain) => self.plain(),
                Some(Order::Give) if self.hand == Hand::Person && self.edge.is_some() => self.back(),
                Some(Order::No) => return true,
                _ => {}
            }
        }
        if let (Hand::Person, Some(e)) = (self.hand, &mut self.edge) {
            // Ela pode fechar a janela em vez de devolver.
            match e.trail() {
                Ok(Some(u)) => _ = e.keep(&u),
                _ => self.back(),
            }
            return false;
        }
        if matches!(self.hand, Hand::Loose | Hand::Person) {
            if held(&self.profile) {
                if self.hand == Hand::Loose || !self.seen {
                    self.pass(Hand::Person, "");
                }
                self.seen = true;
            } else if self.seen || self.since.elapsed() > RISE {
                self.back();
            }
        }
        false
    }
    /// Espera a pessoa vir e devolver.
    fn wait(&mut self, note: &str) -> R<J> {
        let end = Instant::now() + WAIT;
        while self.hand != Hand::Agent {
            if self.tick() && self.hand == Hand::Call {
                self.calls = None;
                self.pass(Hand::Agent, "");
                return Ok("A pessoa não vai fazer isso agora. Termine dizendo a ela o que ficou faltando.".into());
            }
            if self.hand == Hand::Call && self.calls.is_some_and(|t| t.elapsed() > GIVE_UP) {
                self.calls = None;
                self.pass(Hand::Agent, "");
                return Ok("A pessoa não apareceu. Termine dizendo a ela o que ficou faltando.".into());
            }
            if Instant::now() > end {
                return Ok(if self.hand == Hand::Call { "A pessoa ainda não veio. Chame pedir_pessoa de novo para continuar esperando." } else { "A pessoa ainda está com o navegador. Chame pedir_pessoa de novo para continuar esperando, e não use outro." }.into());
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        self.moved = false;
        let e = self.edge.as_mut().ok_or("A pessoa devolveu o navegador, mas ele não abriu de novo. Use abrir.")?;
        Ok(format!("A pessoa assumiu o navegador e devolveu. {note}A página está assim:\n{}", e.page(0, BRIEF)?).as_str().into())
    }
    fn run(&mut self, name: &str, a: &J) -> R<J> {
        if self.read && !LOOK.contains(&name) {
            return Err("Você só pode olhar páginas, sem mexer nelas.".into());
        }
        self.tick();
        // Ela já estava com a janela aberta quando ele começou.
        if self.edge.is_none() && self.hand == Hand::Agent && held(&self.profile) {
            (self.since, self.seen) = (Instant::now(), true);
            self.pass(Hand::Person, "");
        }
        if matches!(self.hand, Hand::Loose | Hand::Person) || self.moved {
            return self.wait(if name == "pedir_pessoa" { "" } else { "O que você pediu agora não foi feito. " });
        }
        if name == "pedir_pessoa" && self.edge.is_some() {
            self.calls.get_or_insert_with(Instant::now);
            self.check = a.get("tipo").str() != "pagina";
            let why = a.get("motivo").str().split_whitespace().collect::<Vec<_>>().join(" ");
            self.pass(Hand::Call, &if why.chars().count() > 110 { why.chars().take(109).chain(['…']).collect() } else { why });
            return self.wait("");
        }
        if self.hand == Hand::Call {
            self.calls = None;
            self.pass(Hand::Agent, "");
        }
        if self.edge.is_none() {
            if name != "abrir" {
                return Err(last(&self.profile).map_or("Nenhuma página aberta. Use abrir primeiro.".into(), |u| format!("O navegador fechou desde a última resposta. A página em que você parou era {u}: use abrir para voltar a ela.")));
            }
            // O perfil só abre num lugar de cada vez: outra conversa dele pode estar acabando.
            let end = Instant::now() + Duration::from_secs(15);
            self.edge = Some(loop {
                if !busy(&self.profile) {
                    break Edge::open(&self.browser, &self.profile, &self.view, false)?;
                }
                if Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(500));
                } else {
                    return Err("O seu navegador está em uso: a pessoa o deixou aberto na tela, ou outra conversa sua está nele. Diga isso a ela.".into());
                }
            });
        }
        let r = self.edge.as_mut().map_or(Err(GONE.into()), |e| {
            let r = e.act(name, a, self.from.as_deref());
            if r.as_ref().err().is_none_or(|e| e != GONE) {
                e.show();
            }
            r
        });
        if r.as_ref().is_err_and(|e| e == GONE) {
            if let Some(e) = self.edge.take() {
                e.close();
            }
        }
        // Ela pediu o navegador no meio do que ele fazia: a resposta é a página que ela devolver.
        if self.edge.as_ref().is_some_and(|e| e.wanted()) {
            self.tick();
            if self.hand != Hand::Agent {
                return self.wait("Foi no meio do que você pediu, que pode não ter terminado. ");
            }
        }
        r
    }
}
/// Como se descreve uma ferramenta: o que recebe, e quantos desses são obrigatórios.
pub fn kind(t: &str, d: &str) -> J {
    J::map([("type", t.into()), ("description", d.into())])
}
pub fn need(n: &str, d: &str, look: bool, props: Vec<(&str, J)>, must: usize) -> J {
    let need = J::List(props.iter().take(must).map(|p| p.0.into()).collect());
    let props = J::Map(props.into_iter().map(|(k, j)| (k.to_string(), j)).collect());
    J::map([("name", n.into()), ("description", d.into()), ("inputSchema", J::map([("type", "object".into()), ("properties", props), ("required", need)])), ("annotations", J::map([("readOnlyHint", look.into())]))])
}
/// Uma mensagem do protocolo MCP e a resposta dela, se ela pede uma.
fn hear(name: &str, tools: &impl Fn() -> J, run: &mut impl FnMut(&str, &J) -> R<J>, m: &J) -> Option<J> {
    let id = m.get("id");
    if matches!(id, J::Null) {
        return None;
    }
    let p = m.get("params");
    let r = match m.get("method").str() {
        "initialize" => {
            let v = p.get("protocolVersion").str();
            J::map([("protocolVersion", if v.is_empty() { "2025-06-18" } else { v }.into()), ("capabilities", J::map([("tools", J::map([]))])), ("serverInfo", J::map([("name", name.into()), ("version", env!("CARGO_PKG_VERSION").into())]))])
        }
        "ping" => J::map([]),
        "tools/list" => J::map([("tools", tools())]),
        "tools/call" => {
            let r = run(p.get("name").str(), p.get("arguments"));
            let bad = r.is_err();
            let c = match r {
                Ok(J::Map(v)) => J::map([("type", "image".into()), ("mimeType", "image/jpeg".into()), ("data", v.into_iter().next().map_or(J::Null, |x| x.1))]),
                Ok(j) => J::map([("type", "text".into()), ("text", j)]),
                Err(e) => J::map([("type", "text".into()), ("text", e.into())]),
            };
            J::map([("content", J::List(vec![c])), ("isError", bad.into())])
        }
        _ => return Some(J::map([("jsonrpc", "2.0".into()), ("id", id.clone()), ("error", J::map([("code", (-32601.0).into()), ("message", "não existe".into())]))])),
    };
    Some(J::map([("jsonrpc", "2.0".into()), ("id", id.clone()), ("result", r)]))
}
/// Atende o agente até ele fechar a conversa.
pub fn listen(name: &str, tools: impl Fn() -> J, mut run: impl FnMut(&str, &J) -> R<J>) {
    let mut r = BufReader::new(std::io::stdin().lock().take(u64::MAX));
    let mut b = vec![];
    while matches!({ b.clear(); r.read_until(b'\n', &mut b) }, Ok(1..)) {
        let Some(m) = J::read(String::from_utf8_lossy(&b).trim()) else { continue };
        if let Some(j) = hear(name, &tools, &mut run, &m) {
            let mut o = std::io::stdout().lock();
            if o.write_all((j.write() + "\n").as_bytes()).and_then(|_| o.flush()).is_err() {
                break;
            }
        }
    }
}
/// Como `listen`, mas acorda de tempos em tempos para ver se a pessoa quer o navegador.
fn attend(d: &mut Desk) {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut r = BufReader::new(std::io::stdin().lock());
        let mut b = vec![];
        while matches!({ b.clear(); r.read_until(b'\n', &mut b) }, Ok(1..)) {
            if J::read(String::from_utf8_lossy(&b).trim()).is_some_and(|m| tx.send(m).is_err()) {
                break;
            }
        }
    });
    let read = d.read;
    loop {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(m) => {
                if let Some(j) = hear(NAME, &|| tools(read), &mut |n, a| d.run(n, a), &m) {
                    let mut o = std::io::stdout().lock();
                    if o.write_all((j.write() + "\n").as_bytes()).and_then(|_| o.flush()).is_err() {
                        break;
                    }
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => _ = d.tick(),
            Err(_) => break,
        }
    }
}
/// O programa como navegador de um agente. Devolve `false` quando não foi aberto para isso.
pub fn serve() -> bool {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [flag, profile, view, browser, mode, from @ ..] = a.as_slice() else { return false };
    if flag != FLAG {
        return false;
    }
    // O Edge não pode herdar a conversa com o agente.
    for h in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        if let Ok(h) = unsafe { GetStdHandle(h) } {
            mine(h);
        }
    }
    let mut d = Desk { browser: browser.into(), profile: profile.into(), view: view.into(), read: mode == "ler", from: (mode != ALL).then(|| from.iter().map(PathBuf::from).collect()), edge: None, hand: Hand::Agent, since: Instant::now(), seen: false, moved: false, calls: None, check: true };
    attend(&mut d);
    if let Some(e) = d.edge.take() {
        e.close();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn so_abre_paginas() {
        for (a, b) in [("exemplo.com", "https://exemplo.com"), ("https://a.b/c?d=1", "https://a.b/c?d=1"), ("localhost:3000/x", "http://localhost:3000/x"), ("HTTP://a.b", "HTTP://a.b")] {
            assert_eq!(address(a).as_deref(), Some(b));
        }
        for s in ["file:///C:/a.txt", "C:\\a.txt", "javascript:alert(1)", "edge://settings", "data:text/html,oi", "about:blank", "view-source:https://a.b", "", "a b.com", "a.com:x"] {
            assert_eq!(address(s), None, "{s}");
        }
    }
    #[test]
    fn site_e_o_de_verdade() {
        assert_eq!(site("https://www.Loja.com/a?b#c"), "loja.com");
        assert_eq!(site("https://banco.com@mal.com/x"), "mal.com");
        assert_eq!(site("exemplo.com"), "exemplo.com");
        assert_eq!(site("http://localhost:3000/"), "localhost:3000");
    }
    #[test]
    fn lembra_onde_parou() {
        let d = std::env::temp_dir().join(format!("smooth-crew-onde-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for (s, is) in [("https://a.b/c?d=1#e", Some("https://a.b/c?d=1#e")), ("--no-sandbox", None), ("file:///C:/a", None), ("", None)] {
            std::fs::write(d.join(LAST), s).unwrap();
            assert_eq!(last(&d).as_deref(), is, "{s}");
        }
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(last(&d), None);
    }
    #[test]
    fn a_foto_vai_com_o_endereco() {
        let b = pack("https://a.b/c", Some((10.5, 20.0)), b"\xff\nx\n");
        assert_eq!(unpack(&b), Some(("https://a.b/c".into(), Some((10.5, 20.0)), &b"\xff\nx\n"[..])));
        assert_eq!(unpack(&pack("u", None, b"p")), Some(("u".into(), None, &b"p"[..])));
        assert_eq!(unpack(b"so isto"), None);
    }
    #[test]
    fn so_envia_o_que_pode() {
        let d = std::env::temp_dir().join(format!("smooth-crew-envio-{}", std::process::id()));
        let (own, out) = (d.join("dele"), d.join("fora"));
        [&own, &out].into_iter().for_each(|p| std::fs::create_dir_all(p).unwrap());
        [own.join("a.png"), out.join("b.png")].iter().for_each(|p| std::fs::write(p, "x").unwrap());
        let ask = |p: PathBuf| J::List(vec![p.to_string_lossy().as_ref().into()]);
        let from = [own.clone()];
        let ok = parcel(&ask(own.join("a.png")), Some(&from)).unwrap();
        assert!(ok[0].ends_with(r"\dele\a.png") && !ok[0].starts_with(r"\"), "{ok:?}");
        assert!(parcel(&ask(out.join("b.png")), Some(&from)).is_err() && parcel(&ask(own.join("..").join("fora").join("b.png")), Some(&from)).is_err());
        assert!(parcel(&ask(out.join("b.png")), None).is_ok() && parcel(&ask(own.clone()), None).is_err() && parcel(&J::Null, None).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn quem_so_le_nao_recebe_o_que_mexe() {
        assert_eq!(tools(true).list().len(), LOOK.len());
        assert_eq!(tools(false).list().len(), LOOK.len() + TOUCH.len());
        let mut d = Desk { browser: PathBuf::new(), profile: PathBuf::new(), view: PathBuf::new(), read: true, from: None, edge: None, hand: Hand::Agent, since: Instant::now(), seen: false, moved: false, calls: None, check: true };
        assert!(d.run("clicar", &J::Null).is_err());
        assert!(hear(NAME, &|| tools(true), &mut |n, a| d.run(n, a), &J::map([("method", "notifications/initialized".into())])).is_none());
    }
}
