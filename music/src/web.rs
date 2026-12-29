//! O motor: a página oficial do YouTube Music, numa janela que nunca aparece, faz o som.
//! O programa só manda ordens a ela e lê o que ela conta. A única hora em que a página se mostra
//! é a de entrar na conta, porque a senha é assunto da pessoa com o Google.
use super::data::{quote, read, Say};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{w, Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_DIFF};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const PAGE: &str = include_str!("page.js");
const HOME: &str = "https://music.youtube.com/";
const LOGIN: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";
const LEAN: &str = "--autoplay-policy=no-user-gesture-required --disable-features=msSmartScreenProtection,HardwareMediaKeyHandling --in-process-gpu --renderer-process-limit=1 --disable-background-networking --disable-component-update --js-flags=--optimize-for-size";

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Browse(u32, String, String),
    More(u32, String),
    Search(u32, String, String),
    Hint(u32, String),
    Go(String),
    Play(bool),
    Seek(f64),
    /// De 0 a 100, com fração: ver `loudness`.
    Volume(f32, bool),
    Next,
    Back,
    Repeat,
    Mix,
    Pick(usize),
    Drop(usize),
    Add(String, bool),
    Like(String, bool),
    /// Clipe ou só a música.
    Film(bool),
    Words(String),
}
/// O som de cada ponto do botão, de 0 a 100. O ouvido não é linear, e a metade do botão deve soar como metade;
/// só que no quarto de baixo o quadrado sumiria com a música, e ali a descida é reta.
pub fn loudness(dial: f32) -> f32 {
    (dial * dial).max(dial * 0.25) * 100.0
}
impl Do {
    fn script(&self) -> String {
        let q = |s: &str| quote(s);
        match self {
            Do::Browse(id, b, p) => format!("SM.browse({id},{},{})", q(b), q(p)),
            Do::More(id, c) => format!("SM.more({id},{})", q(c)),
            Do::Search(id, s, p) => format!("SM.search({id},{},{})", q(s), q(p)),
            Do::Hint(id, s) => format!("SM.hint({id},{})", q(s)),
            Do::Go(e) => format!("SM.go(JSON.parse({}))", q(e)),
            Do::Play(on) => format!("SM.play({on})"),
            Do::Seek(t) => format!("SM.seek({t:.2})"),
            Do::Volume(v, _) => format!("SM.volume({:.3})", v.max(loudness(0.01))),
            Do::Next => "SM.next()".into(),
            Do::Back => "SM.back()".into(),
            Do::Repeat => "SM.repeat()".into(),
            Do::Mix => "SM.mix()".into(),
            Do::Pick(i) => format!("SM.pick({i})"),
            Do::Drop(i) => format!("SM.drop({i})"),
            Do::Add(v, soon) => format!("SM.add({},{soon})", q(v)),
            Do::Like(v, on) => format!("SM.like({},{on})", q(v)),
            Do::Film(on) => format!("SM.film({on})"),
            Do::Words(v) => format!("SM.words({})", q(v)),
        }
    }
    /// Escondida, a página não começa a carregar uma música: nestas ordens ela precisa se achar à vista.
    fn loads(&self) -> bool {
        matches!(self, Do::Go(_) | Do::Next | Do::Back | Do::Pick(_) | Do::Play(true) | Do::Film(_))
    }
}

/// O tamanho da página enquanto ninguém a vê.
const SMALL: (i32, i32) = (900, 600);
/// O lugar do vídeo na janela, em pontos da tela.
#[derive(Clone, Copy, PartialEq)]
pub struct Spot {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub round: i32,
    /// O que fica por cima dele: os quatro lados e o raio dos cantos.
    pub cut: Option<(i32, i32, i32, i32, i32)>,
    /// Já pode aparecer.
    pub up: bool,
}
struct In {
    win: Cell<HWND>,
    ctl: RefCell<Option<ICoreWebView2Controller>>,
    /// A janela do programa, dona da janela da página.
    host: HWND,
    film: Cell<Option<Spot>>,
    web: RefCell<Option<ICoreWebView2>>,
    env: RefCell<Option<ICoreWebView2Environment>>,
    tx: Sender<Say>,
    bell: Box<dyn Fn()>,
    dir: PathBuf,
    login: Cell<bool>,
    ready: Cell<bool>,
    /// Muda a cada vez que a página é aberta de novo; o que era da anterior não vale mais.
    turn: Cell<u32>,
}
pub struct Web(Rc<In>);
thread_local!(static HERE: RefCell<Option<Rc<In>>> = const { RefCell::new(None) });

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let me = HERE.with(|s| s.borrow().clone()).filter(|s| s.win.get() == h);
    match (m, me) {
        (WM_SIZE, Some(s)) => {
            s.fit();
            LRESULT(0)
        }
        (WM_CLOSE, Some(s)) => {
            s.say(Say::Left);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(h, m, w, l) },
    }
}
impl In {
    fn say(&self, s: Say) {
        let _ = self.tx.send(s);
        (self.bell)();
    }
    fn fit(&self) {
        let mut r = RECT::default();
        if let (Some(c), Ok(())) = (&*self.ctl.borrow(), unsafe { GetClientRect(self.win.get(), &mut r) }) {
            let _ = unsafe { c.SetBounds(r) };
        }
    }
    fn dead(&self, turn: u32, e: impl std::fmt::Display) {
        if self.turn.get() == turn {
            self.say(Say::Dead(e.to_string()));
        }
    }
    fn close(&self) {
        self.turn.set(self.turn.get() + 1);
        self.ready.set(false);
        self.web.take();
        self.film.set(None);
        if let Some(c) = self.ctl.take() {
            let _ = unsafe { c.Close() };
        }
        let h = self.win.replace(HWND::default());
        if !h.is_invalid() {
            let _ = unsafe { DestroyWindow(h) };
        }
    }
    fn open(self: &Rc<Self>) -> windows::core::Result<()> {
        let (turn, login) = (self.turn.get(), self.login.get());
        unsafe {
            let inst = GetModuleHandleW(None)?;
            let icon = LoadIconW(Some(inst.into()), PCWSTR(1 as _)).unwrap_or_default();
            let c = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: w!("SmoothMusicPage"), hIcon: icon, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
            RegisterClassW(&c);
            let k = windows::Win32::UI::HiDpi::GetDpiForSystem() as f32 / 96.0;
            let (w, h) = if login { ((1000.0 * k) as i32, (760.0 * k) as i32) } else { SMALL };
            let at = |n, long: i32| ((GetSystemMetrics(n) - long) / 2).max(0);
            let title = HSTRING::from(smooth_base::tr!("Entre na sua conta do Google"));
            // Para tocar, uma filha escondida da janela do programa, que só aparece com o vídeo. Desligada, os cliques passam
            // para o programa; em camada, ela tem onde desenhar mesmo dentro de uma janela que não tem.
            let (over, style) = if login { (WINDOW_EX_STYLE(0), WS_OVERLAPPEDWINDOW) } else { (WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_NOPARENTNOTIFY, WS_CHILD | WS_DISABLED | WS_CLIPCHILDREN) };
            let win = CreateWindowExW(over, w!("SmoothMusicPage"), &title, style, if login { at(SM_CXSCREEN, w) } else { 0 }, if login { at(SM_CYSCREEN, h) } else { 0 }, w, h, (!login).then_some(self.host), None, Some(inst.into()), None)?;
            if !login {
                SetLayeredWindowAttributes(win, COLORREF(0), 255, LWA_ALPHA)?;
            }
            self.win.set(win);
            if login {
                // Criada escondida, a página de entrada fica em branco.
                let _ = ShowWindow(win, SW_SHOW);
                let _ = SetForegroundWindow(win);
            }
        }
        if self.env.borrow().is_some() {
            return self.controller(turn);
        }
        let _ = std::fs::create_dir_all(&self.dir);
        let o = CoreWebView2EnvironmentOptions::default();
        unsafe { o.set_additional_browser_arguments(LEAN.into()) };
        let o: ICoreWebView2EnvironmentOptions = o.into();
        let me = self.clone();
        let done = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |e, v| {
            match (e, v) {
                (Ok(()), Some(v)) => {
                    *me.env.borrow_mut() = Some(v);
                    if me.turn.get() == turn {
                        if let Err(e) = me.controller(turn) {
                            me.dead(turn, e);
                        }
                    }
                }
                (e, _) => me.dead(turn, e.err().map(|e| e.message()).unwrap_or_default()),
            }
            Ok(())
        }));
        unsafe { CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &HSTRING::from(self.dir.as_path()), &o, &done) }
    }
    fn controller(self: &Rc<Self>, turn: u32) -> windows::core::Result<()> {
        let env = self.env.borrow().clone().ok_or(windows::core::Error::from(E_FAIL))?;
        let me = self.clone();
        let done = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |e, v| {
            match (e, v) {
                (Ok(()), Some(c)) if me.turn.get() == turn => {
                    if let Err(e) = me.set(turn, c) {
                        me.dead(turn, e);
                    }
                }
                (_, Some(c)) => unsafe {
                    let _ = c.Close();
                },
                (e, _) => me.dead(turn, e.err().map(|e| e.message()).unwrap_or_default()),
            }
            Ok(())
        }));
        unsafe { env.CreateCoreWebView2Controller(self.win.get(), &done) }
    }
    fn set(self: &Rc<Self>, turn: u32, c: ICoreWebView2Controller) -> windows::core::Result<()> {
        let login = self.login.get();
        unsafe {
            let web = c.CoreWebView2()?;
            *self.ctl.borrow_mut() = Some(c.clone());
            *self.web.borrow_mut() = Some(web.clone());
            if let (false, Ok(c)) = (login, c.cast::<ICoreWebView2Controller3>()) {
                // O tamanho já vai em pontos da tela.
                c.SetShouldDetectMonitorScaleChanges(false)?;
                c.SetRasterizationScale(1.0)?;
            }
            self.fit();
            c.SetIsVisible(true)?;
            c.NotifyParentWindowPositionChanged()?;
            let s = web.Settings()?;
            s.SetAreDevToolsEnabled(false)?;
            s.SetIsStatusBarEnabled(false)?;
            s.SetAreHostObjectsAllowed(false)?;
            let mut t = 0i64;
            if !login {
                // Sem imagens nem letras: ninguém vê a página, e elas pesam na memória.
                for k in [COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT] {
                    #[allow(deprecated)]
                    web.AddWebResourceRequestedFilter(w!("*"), k)?;
                }
                let env = self.env.borrow().clone().ok_or(windows::core::Error::from(E_FAIL))?;
                web.add_WebResourceRequested(
                    &WebResourceRequestedEventHandler::create(Box::new(move |_, a| {
                        if let Some(a) = a {
                            a.SetResponse(&env.CreateWebResourceResponse(None, 404, w!("Not Found"), w!(""))?)?;
                        }
                        Ok(())
                    })),
                    &mut t,
                )?;
                web.add_NewWindowRequested(&NewWindowRequestedEventHandler::create(Box::new(|_, a| a.map_or(Ok(()), |a| a.SetHandled(true)))), &mut t)?;
            }
            let me = self.clone();
            web.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |_, a| {
                    let Some(a) = a.filter(|_| me.turn.get() == turn) else { return Ok(()) };
                    let (mut from, mut json) = (PWSTR::null(), PWSTR::null());
                    a.Source(&mut from)?;
                    a.WebMessageAsJson(&mut json)?;
                    let (from, json) = (take_pwstr(from), take_pwstr(json));
                    if from.starts_with(HOME) {
                        if let Some(s) = read(&json) {
                            if matches!(s, Say::Run) {
                                me.rest();
                            }
                            me.say(s);
                        }
                    }
                    Ok(())
                })),
                &mut t,
            )?;
            let me = self.clone();
            web.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, a| {
                    let mut k = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                    if let Some(a) = a {
                        a.ProcessFailedKind(&mut k)?;
                    }
                    // Se caiu o navegador inteiro, o ambiente dele também não serve mais.
                    if k == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                        me.env.take();
                    }
                    if k == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED || k == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                        me.dead(turn, "");
                    }
                    Ok(())
                })),
                &mut t,
            )?;
            web.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(PAGE), None)?;
            web.Navigate(&HSTRING::from(if login { LOGIN } else { HOME }))
        }
    }
    /// Tocando, a página pode se esconder e devolver memória.
    fn rest(&self) {
        if self.login.get() || self.film.get().is_some() {
            return;
        }
        if let Some(c) = &*self.ctl.borrow() {
            let _ = unsafe { c.SetIsVisible(false) };
        }
        if let Some(Ok(w)) = self.web.borrow().as_ref().map(|w| w.cast::<ICoreWebView2_19>()) {
            let _ = unsafe { w.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW) };
        }
    }
    fn run(&self, js: &str, done: impl FnOnce(String) + 'static) {
        if let Some(w) = &*self.web.borrow() {
            let h = ExecuteScriptCompletedHandler::create(Box::new(move |_, r| {
                done(r);
                Ok(())
            }));
            let _ = unsafe { w.ExecuteScript(&HSTRING::from(js), &h) };
        }
    }
}
impl Web {
    pub fn new(host: HWND, tx: Sender<Say>, bell: impl Fn() + 'static, dir: PathBuf) -> Web {
        let i = Rc::new(In { win: Default::default(), ctl: Default::default(), host, film: Default::default(), web: Default::default(), env: Default::default(), tx, bell: Box::new(bell), dir, login: Cell::new(false), ready: Cell::new(false), turn: Cell::new(0) });
        HERE.with(|s| *s.borrow_mut() = Some(i.clone()));
        Web(i)
    }
    /// Mostra o vídeo neste lugar da janela, ou volta a só tocar.
    pub fn film(&self, to: Option<Spot>) {
        if cfg!(debug_assertions) || !self.0.ready.get() {
            return self.0.film.set(None);
        }
        let was = self.0.film.replace(to);
        if was == to {
            return;
        }
        let win = self.0.win.get();
        match to {
            Some(s) => unsafe {
                let _ = SetWindowPos(win, None, s.x, s.y, s.w, s.h, SWP_NOZORDER | SWP_NOACTIVATE);
                // Uma janela filha fica por cima do desenho: o que precisa aparecer por cima dela é recortado.
                let all = CreateRoundRectRgn(0, 0, s.w + 1, s.h + 1, s.round * 2, s.round * 2);
                if let Some((l, t, r, b, q)) = s.cut {
                    let c = CreateRoundRectRgn(l - s.x, t - s.y, r - s.x + 1, b - s.y + 1, q * 2, q * 2);
                    CombineRgn(Some(all), Some(all), Some(c), RGN_DIFF);
                    let _ = DeleteObject(c.into());
                }
                SetWindowRgn(win, Some(all), true);
                let _ = ShowWindow(win, if s.up { SW_SHOWNA } else { SW_HIDE });
                if was.is_none() {
                    if let Some(c) = &*self.0.ctl.borrow() {
                        let _ = c.SetIsVisible(true);
                    }
                    if let Some(Ok(w)) = self.0.web.borrow().as_ref().map(|w| w.cast::<ICoreWebView2_19>()) {
                        let _ = w.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
                    }
                }
            },
            None => unsafe {
                let _ = ShowWindow(win, SW_HIDE);
            },
        }
        let look = |s: Option<Spot>| s.map_or("", |s| if s.h > 900 { "hd1080" } else if s.h > 420 { "hd720" } else { "large" });
        if look(was) != look(to) {
            let me = self.0.clone();
            self.0.run(&format!("SM.look('{}');0", look(to)), move |_| {
                // Escondido, o vídeo volta a gastar pouco.
                if me.film.get().is_none() {
                    let _ = unsafe { SetWindowPos(me.win.get(), None, 0, 0, SMALL.0, SMALL.1, SWP_NOZORDER | SWP_NOACTIVATE) };
                    me.rest();
                }
            });
        }
    }
    /// Abre a página; com `login`, à vista, na entrada do Google.
    pub fn open(&self, login: bool) {
        self.0.close();
        self.0.login.set(login);
        if cfg!(debug_assertions) {
            self.0.ready.set(true);
            return self.0.say(Say::Ready(true));
        }
        if let Err(e) = self.0.open() {
            self.0.dead(self.0.turn.get(), e.message());
        }
    }
    pub fn close(&self) {
        self.0.close();
    }
    pub fn is_login(&self) -> bool {
        self.0.login.get()
    }
    /// Pergunta à página se ela já está pronta; a resposta chega como `Say::Ready`.
    pub fn check(&self) {
        let (me, turn) = (self.0.clone(), self.0.turn.get());
        if me.ready.get() {
            return;
        }
        self.0.run("window.SM&&SM.ready()?JSON.stringify(Object.assign({k:'ready'},SM.ready())):''", move |r| {
            if me.turn.get() != turn || me.ready.get() {
                return;
            }
            // Vem como texto dentro de texto.
            let r = r.trim_matches('"').replace("\\\"", "\"");
            if let Some(Say::Ready(on)) = read(&r) {
                // Entrando na conta, a página só interessa depois de entrar.
                if on || !me.login.get() {
                    me.ready.set(true);
                    me.say(Say::Ready(on));
                }
            }
        });
    }
    pub fn ready(&self) -> bool {
        self.0.ready.get()
    }
    /// Sem música, a página também descansa.
    pub fn rest(&self) {
        self.0.rest();
    }
    pub fn send(&self, a: Do) {
        if cfg!(debug_assertions) {
            for s in super::fake::answer(&a) {
                if let Some(s) = read(&s) {
                    self.0.say(s);
                }
            }
            return;
        }
        if a.loads() {
            if let Some(c) = &*self.0.ctl.borrow() {
                let _ = unsafe { c.SetIsVisible(true) };
            }
        }
        if let Do::Volume(v, m) = a {
            // O navegador pausa um vídeo mudo que ninguém vê: quem cala é o programa, e não a página.
            if let Some(Ok(w)) = self.0.web.borrow().as_ref().map(|w| w.cast::<ICoreWebView2_8>()) {
                let _ = unsafe { w.SetIsMuted(m || v == 0.0) };
            }
        }
        self.0.run(&format!("{};0", a.script()), |_| {});
    }
    /// Esquece a conta neste computador.
    pub fn forget(&self) -> windows::core::Result<()> {
        let Some(w) = self.0.web.borrow().clone() else { return Ok(()) };
        let me = self.0.clone();
        let done = ClearBrowsingDataCompletedHandler::create(Box::new(move |_| {
            me.say(Say::Dead(String::new()));
            Ok(())
        }));
        unsafe { w.cast::<ICoreWebView2_13>()?.Profile()?.cast::<ICoreWebView2Profile2>()?.ClearBrowsingDataAll(&done) }
    }
}
impl Drop for Web {
    fn drop(&mut self) {
        self.0.close();
        HERE.with(|s| s.borrow_mut().take());
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn todo_ponto_do_volume_soa() {
        let v: Vec<f32> = (0..=100).map(|n| loudness(n as f32 / 100.0)).collect();
        assert_eq!((v[0], v[50], v[100]), (0.0, 25.0, 100.0));
        assert!(v.windows(2).all(|w| w[1] > w[0]));
        assert_eq!(Do::Volume(v[7], false).script(), "SM.volume(1.750)");
        // Zerado, quem cala é o programa: a página nunca recebe zero.
        assert_eq!(Do::Volume(v[0], false).script(), "SM.volume(0.250)");
    }
}
