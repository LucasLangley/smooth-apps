//! O aumento em si, num fio próprio, no ritmo da tela: a tela inteira ou uma lente que segue o ponteiro.
use smooth_motion::Animated;
use smooth_motion::Motion;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, INFINITE};
use windows::Win32::UI::Magnification::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const MOST: f32 = 16.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tint {
    Plain,
    Turned,
    Gray,
    GrayTurned,
    /// Para quem confunde cores: o que se perde numa passa para as que se veem.
    Red,
    Green,
    Blue,
}
/// Como vê quem não tem cada tipo de cone (Machado, Oliveira e Fernandes, 2009). Linha: a cor que
/// se vê. Coluna: a que chega.
const CONES: [[[f32; 3]; 3]; 3] = [
    [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
    [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]],
    [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]],
];
impl Tint {
    pub const ALL: [Tint; 7] = [Tint::Plain, Tint::Turned, Tint::Gray, Tint::GrayTurned, Tint::Red, Tint::Green, Tint::Blue];
    /// Qual tabela de `CONES` este filtro compensa.
    fn lack(self) -> Option<usize> {
        [Tint::Red, Tint::Green, Tint::Blue].iter().position(|t| *t == self)
    }
    /// A cor original mais o que a pessoa não veria dela, somado nas cores que ela vê.
    fn mend(n: usize) -> [f32; 25] {
        let share: [[f32; 3]; 3] = if n == 2 { [[1.0, 0.0, 0.7], [0.0, 1.0, 0.7], [0.0; 3]] } else { [[0.0; 3], [0.7, 1.0, 0.0], [0.7, 0.0, 1.0]] };
        let one = |a: usize, b: usize| (a == b) as u8 as f32;
        let mut m = [0.0; 25];
        for i in 0..3 {
            for o in 0..3 {
                m[i * 5 + o] = one(i, o) + (0..3).map(|k| share[o][k] * (one(k, i) - CONES[n][k][i])).sum::<f32>();
            }
        }
        m[18] = 1.0;
        m[24] = 1.0;
        m
    }
    /// Linha: a cor que entra. Coluna: a que sai.
    pub fn matrix(self) -> [f32; 25] {
        if let Some(n) = self.lack() {
            return Tint::mend(n);
        }
        let (gray, turned) = (matches!(self, Tint::Gray | Tint::GrayTurned), matches!(self, Tint::Turned | Tint::GrayTurned));
        let s = if turned { -1.0 } else { 1.0 };
        let mut m = [0.0; 25];
        for (i, weight) in [0.299, 0.587, 0.114].into_iter().enumerate() {
            for o in 0..3 {
                m[i * 5 + o] = s * if gray { weight } else { (i == o) as u8 as f32 };
            }
        }
        m[18] = 1.0;
        m[24] = 1.0;
        if turned {
            m[20..23].fill(1.0);
        }
        m
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Want {
    pub zoom: f32,
    pub lens: bool,
    /// Largura e altura da lente, em pontos da tela.
    pub size: (i32, i32),
    pub tint: Tint,
    /// Vai também aonde se está escrevendo.
    pub caret: bool,
    pub motion: Motion,
    pub end: bool,
}
pub struct Eye {
    want: Arc<Mutex<Want>>,
    call: isize,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Eye {
    /// Na versão de teste nada é aumentado.
    pub fn new(w: Want) -> Eye {
        if cfg!(debug_assertions) { Eye { want: Arc::new(Mutex::new(w)), call: 0, thread: None } } else { Eye::real(w) }
    }
    pub fn real(w: Want) -> Eye {
        let want = Arc::new(Mutex::new(w));
        let call = unsafe { CreateEventW(None, false, true, None) }.map_or(0, |h| h.0 as isize);
        let thread = (call != 0).then(|| {
            let want = want.clone();
            std::thread::spawn(move || see(want, HANDLE(call as _)))
        });
        Eye { want, call, thread }
    }
    pub fn set(&self, w: Want) {
        *self.want.lock().unwrap_or_else(|e| e.into_inner()) = w;
        if self.call != 0 {
            let _ = unsafe { SetEvent(HANDLE(self.call as _)) };
        }
    }
}
/// Ao fechar, a tela volta ao tamanho normal antes de o programa sair.
impl Drop for Eye {
    fn drop(&mut self) {
        let w = *self.want.lock().unwrap_or_else(|e| e.into_inner());
        self.set(Want { end: true, ..w });
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        if self.call != 0 {
            let _ = unsafe { CloseHandle(HANDLE(self.call as _)) };
        }
    }
}

/// O canto do pedaço aumentado, para que o ponto `p` apareça onde ele está de verdade. Assim o
/// ponteiro nunca pula, e cada beirada da tela é alcançada quando ele chega nela.
pub fn corner(p: f32, z: f32) -> f32 {
    p * (1.0 - 1.0 / z)
}
/// O pedaço da tela que cabe na lente.
pub fn source(at: (i32, i32), size: (i32, i32), z: f32) -> RECT {
    let (w, h) = ((size.0 as f32 / z).round() as i32, (size.1 as f32 / z).round() as i32);
    RECT { left: at.0 - w / 2, top: at.1 - h / 2, right: at.0 - w / 2 + w, bottom: at.1 - h / 2 + h }
}

struct Glass {
    host: HWND,
    mag: HWND,
    /// O contorno, por cima: o Windows não deixa pintar sobre o que a lente mostra.
    rim: HWND,
    size: (i32, i32),
    tint: Option<Tint>,
    shown: bool,
}
const RIM: i32 = 2;
unsafe extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}
impl Glass {
    fn new() -> Result<Glass> {
        unsafe {
            let me = GetModuleHandleW(None)?.into();
            let class = w!("SmoothLensGlass");
            let c = WNDCLASSW { lpfnWndProc: Some(plain), hInstance: me, lpszClassName: class, hbrBackground: CreateSolidBrush(COLORREF(0x00f0_8a5b)), ..Default::default() };
            RegisterClassW(&c);
            let ex = WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let top = || -> Result<HWND> {
                let h = CreateWindowExW(ex, class, w!(""), WS_POPUP | WS_CLIPCHILDREN, 0, 0, 10, 10, None, None, Some(me), None)?;
                SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA)?;
                Ok(h)
            };
            let (host, rim) = (top()?, top()?);
            let mag = CreateWindowExW(WINDOW_EX_STYLE(0), WC_MAGNIFIER, w!(""), WS_CHILD | WS_VISIBLE, 0, 0, 10, 10, Some(host), None, Some(me), None)?;
            let mut skip = [host, rim];
            let _ = MagSetWindowFilterList(mag, MW_FILTERMODE_EXCLUDE, 2, skip.as_mut_ptr());
            Ok(Glass { host, mag, rim, size: (0, 0), tint: None, shown: false })
        }
    }
    fn show(&mut self, at: (i32, i32), w: &Want, z: f32) {
        unsafe {
            if self.size != w.size {
                self.size = w.size;
                let (a, b) = w.size;
                for h in [self.host, self.mag, self.rim] {
                    let _ = SetWindowPos(h, None, 0, 0, a, b, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                }
                let round = |n: i32| CreateRoundRectRgn(n, n, a - n + 1, b - n + 1, 36 - 2 * n, 36 - 2 * n);
                SetWindowRgn(self.host, Some(round(1)), true);
                let (ring, hole) = (round(0), round(RIM));
                CombineRgn(Some(ring), Some(ring), Some(hole), RGN_DIFF);
                let _ = DeleteObject(hole.into());
                SetWindowRgn(self.rim, Some(ring), true);
            }
            if self.tint != Some(w.tint) {
                self.tint = Some(w.tint);
                let mut e = MAGCOLOREFFECT { transform: w.tint.matrix() };
                let _ = MagSetColorEffect(self.mag, &mut e);
            }
            let mut t = MAGTRANSFORM { v: [z, 0.0, 0.0, 0.0, z, 0.0, 0.0, 0.0, 1.0] };
            let _ = MagSetWindowTransform(self.mag, &mut t);
            let _ = MagSetWindowSource(self.mag, source(at, w.size, z));
            for h in [self.host, self.rim] {
                let _ = SetWindowPos(h, Some(HWND_TOPMOST), at.0 - w.size.0 / 2, at.1 - w.size.1 / 2, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOREDRAW);
            }
            let _ = InvalidateRect(Some(self.mag), None, true);
            if !self.shown {
                self.shown = true;
                let _ = ShowWindow(self.host, SW_SHOWNOACTIVATE);
                let _ = ShowWindow(self.rim, SW_SHOWNOACTIVATE);
            }
        }
    }
    fn hide(&mut self) {
        if std::mem::take(&mut self.shown) {
            unsafe {
                let _ = ShowWindow(self.rim, SW_HIDE);
                let _ = ShowWindow(self.host, SW_HIDE);
            }
        }
    }
}

fn pointer() -> (i32, i32) {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}
/// Onde se está escrevendo na janela da frente, se ela diz.
fn caret() -> Option<(i32, i32)> {
    unsafe {
        let mut i = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(0, &mut i).ok()?;
        if i.hwndCaret.is_invalid() {
            return None;
        }
        let mut p = POINT { x: i.rcCaret.left, y: (i.rcCaret.top + i.rcCaret.bottom) / 2 };
        ClientToScreen(i.hwndCaret, &mut p).as_bool().then_some((p.x, p.y))
    }
}
/// O ponto que se segue: o ponteiro, ou o cursor de texto quando foi ele que andou por último. Na
/// troca de um para o outro a vista desliza em vez de pular.
pub struct Track {
    mouse: (i32, i32),
    text: Option<(i32, i32)>,
    typing: bool,
    gap: (f32, f32),
}
impl Track {
    pub fn new(mouse: (i32, i32)) -> Track {
        Track { mouse, text: None, typing: false, gap: (0.0, 0.0) }
    }
    fn aim(&self) -> (f32, f32) {
        let p = self.text.filter(|_| self.typing).unwrap_or(self.mouse);
        (p.0 as f32, p.1 as f32)
    }
    pub fn step(&mut self, mouse: (i32, i32), text: Option<(i32, i32)>, dt: f32) -> (f32, f32) {
        let was = self.aim();
        let old = self.typing;
        let wrote = text.is_some() && self.text.is_some() && text != self.text;
        let moved = mouse != self.mouse;
        (self.mouse, self.text) = (mouse, text);
        self.typing = text.is_some() && !moved && (self.typing || wrote);
        let now = self.aim();
        // O ponteiro é seguido na hora; o resto desliza.
        if self.typing || old {
            self.gap = (self.gap.0 + was.0 - now.0, self.gap.1 + was.1 - now.1);
        }
        let k = (-dt / 0.07).exp();
        self.gap = (self.gap.0 * k, self.gap.1 * k);
        (now.0 + self.gap.0, now.1 + self.gap.1)
    }
}

/// Guarda o que já foi pedido ao Windows, para não repetir.
struct Full {
    at: (f32, i32, i32),
    tint: Tint,
}
impl Full {
    fn put(&mut self, z: f32, x: i32, y: i32) {
        if self.at != (z, x, y) && unsafe { MagSetFullscreenTransform(z, x, y) }.as_bool() {
            self.at = (z, x, y);
        }
    }
    fn tint(&mut self, t: Tint) {
        if self.tint != t && unsafe { MagSetFullscreenColorEffect(&MAGCOLOREFFECT { transform: t.matrix() }) }.as_bool() {
            self.tint = t;
        }
    }
}
/// O que o Windows diz que está aumentado, para o teste. Só o fio que ligou a lupa pode perguntar.
#[cfg(test)]
static SEEN: Mutex<(f32, i32, i32)> = Mutex::new((0.0, 0, 0));

fn see(want: Arc<Mutex<Want>>, call: HANDLE) {
    if !unsafe { MagInitialize() }.as_bool() {
        return;
    }
    let mut zoom = Animated::new(0.0);
    let mut full = Full { at: (1.0, 0, 0), tint: Tint::Plain };
    let mut glass: Option<Glass> = None;
    let mut track = Track::new(pointer());
    let mut last = Instant::now();
    let mut lens = false;
    loop {
        let mut m = MSG::default();
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&m) };
        }
        let w = *want.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        // As contas são no logaritmo: cada passo parece igual ao outro, e a troca de jeito passa pelo 1.
        let to = if w.end || w.lens != lens { 0.0 } else { w.zoom.clamp(1.0, MOST).ln() };
        if zoom.target() != to {
            zoom.go(now, to, if w.end { w.motion.sink() } else { w.motion.follow() });
        }
        let ln = zoom.value(now);
        let still = zoom.settled(now);
        let z = if still { zoom.target().exp() } else { ln.exp().max(1.0) };
        let on = z > 1.0005;
        if !on && still && w.lens != lens {
            lens = w.lens;
            continue;
        }
        let at = track.step(pointer(), if w.caret && !lens { caret() } else { None }, now.duration_since(last).as_secs_f32().min(0.1));
        last = now;
        if lens {
            full.put(1.0, 0, 0);
            full.tint(Tint::Plain);
            if on && glass.is_none() {
                glass = Glass::new().ok();
            }
            if let Some(g) = &mut glass {
                if on { g.show((at.0.round() as i32, at.1.round() as i32), &w, z) } else { g.hide() }
            }
        } else {
            if let Some(g) = &mut glass {
                g.hide();
            }
            full.tint(if w.end { Tint::Plain } else { w.tint });
            if on { full.put(z, corner(at.0, z).round() as i32, corner(at.1, z).round() as i32) } else { full.put(1.0, 0, 0) }
        }
        #[cfg(test)]
        {
            let (mut z, mut x, mut y) = (0.0, 0, 0);
            let _ = unsafe { MagGetFullscreenTransform(&mut z, &mut x, &mut y) };
            *SEEN.lock().unwrap() = (z, x, y);
        }
        if !on && still {
            if w.end {
                break;
            }
            // Nada a fazer até mudarem algo.
            unsafe { MsgWaitForMultipleObjects(Some(&[call]), false, INFINITE, QS_ALLINPUT) };
            last = Instant::now();
        } else if unsafe { DwmFlush() }.is_err() {
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
    }
    if let Some(g) = glass {
        unsafe {
            let _ = DestroyWindow(g.rim);
            let _ = DestroyWindow(g.host);
        }
    }
    let _ = unsafe { MagUninitialize() };
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cantos() {
        // O ponto seguido aparece onde está, e as beiradas batem.
        for z in [1.0, 1.5, 4.0, 16.0] {
            for p in [-1080.0, 0.0, 700.0, 1920.0, 3000.0] {
                assert!(((p - corner(p, z)) * z - p).abs() < 0.01);
            }
        }
        let r = source((500, 300), (400, 200), 2.0);
        assert_eq!((r.left, r.top, r.right, r.bottom), (400, 250, 600, 350));
    }
    #[test]
    fn cores() {
        let go = |t: Tint, c: [f32; 3]| {
            let m = t.matrix();
            let v = [c[0], c[1], c[2], 1.0, 1.0];
            [0, 1, 2].map(|o| ((0..5).map(|i| v[i] * m[i * 5 + o]).sum::<f32>() * 100.0).round() / 100.0)
        };
        assert_eq!(go(Tint::Plain, [0.2, 0.5, 1.0]), [0.2, 0.5, 1.0]);
        assert_eq!(go(Tint::Turned, [0.2, 0.5, 1.0]), [0.8, 0.5, 0.0]);
        assert_eq!(go(Tint::Gray, [1.0, 1.0, 1.0]), [1.0; 3]);
        assert_eq!(go(Tint::GrayTurned, [1.0, 1.0, 1.0]), [0.0; 3]);
        assert_eq!(go(Tint::GrayTurned, [0.0, 1.0, 0.0]), [0.41; 3]);
        // Cores que cada um confunde, e que o filtro separa. O branco e os cinzas não mudam.
        let mix = [([0.6, 0.35, 0.2], [0.4, 0.4, 0.2]), ([0.6, 0.35, 0.2], [0.4, 0.45, 0.2]), ([0.3, 0.6, 0.8], [0.3, 0.7, 0.55])];
        for (n, t) in [Tint::Red, Tint::Green, Tint::Blue].into_iter().enumerate() {
            let see = |c: [f32; 3]| CONES[n].map(|r| r.iter().zip(c).map(|(a, b)| a * b).sum::<f32>());
            let far = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f32>().sqrt();
            assert_eq!((go(t, [1.0; 3]), go(t, [0.5; 3])), ([1.0; 3], [0.5; 3]));
            let (a, b) = mix[n];
            let (before, after) = (far(see(a), see(b)), far(see(go(t, a)), see(go(t, b))));
            assert!(after > before * 1.3, "{t:?}: {before} {after}");
        }
    }
    #[test]
    fn segue_o_que_andou() {
        let mut t = Track::new((100, 100));
        assert_eq!(t.step((140, 100), None, 0.016), (140.0, 100.0));
        // Aparecer um cursor de texto não puxa a vista; ele andar, sim, e deslizando.
        assert_eq!(t.step((140, 100), Some((800, 500)), 0.016), (140.0, 100.0));
        let a = t.step((140, 100), Some((810, 500)), 0.016);
        assert!(a.0 > 140.0 && a.0 < 500.0, "{a:?}");
        for _ in 0..80 {
            t.step((140, 100), Some((810, 500)), 0.016);
        }
        let a = t.step((140, 100), Some((810, 500)), 0.016);
        assert!((a.0 - 810.0).abs() < 1.0);
        // O mouse manda de novo assim que se mexe.
        let a = t.step((150, 100), Some((810, 500)), 0.016);
        assert!(a.0 > 500.0);
        for _ in 0..80 {
            t.step((150, 100), Some((810, 500)), 0.016);
        }
        assert!((t.step((150, 100), Some((810, 500)), 0.016).0 - 150.0).abs() < 1.0);
    }
    /// Aumenta a tela de verdade por um instante e confere que ela volta.
    #[test]
    #[ignore]
    fn de_verdade() {
        let read = || *SEEN.lock().unwrap();
        let nap = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
        let motion = Motion::default();
        let w = Want { zoom: 1.5, lens: false, size: (320, 200), tint: Tint::Plain, caret: false, motion, end: false };
        let e = Eye::real(w);
        nap(900);
        let p = pointer();
        let a = read();
        e.set(Want { lens: true, ..w });
        nap(900);
        let b = read();
        let seen = unsafe { FindWindowW(w!("SmoothLensGlass"), None).is_ok_and(|h| IsWindowVisible(h).as_bool()) };
        e.set(w);
        nap(900);
        e.set(Want { zoom: 1.0, ..w });
        nap(700);
        let c = read();
        drop(e);
        let gone = unsafe { FindWindowW(w!("SmoothLensGlass"), None).is_err() };
        println!("{a:?} {b:?} {c:?} {p:?}");
        assert!((a.0 - 1.5).abs() < 0.001 && (a.1 - corner(p.0 as f32, 1.5) as i32).abs() <= 1 && (a.2 - corner(p.1 as f32, 1.5) as i32).abs() <= 1);
        assert_eq!((b.0, c.0), (1.0, 1.0));
        assert!(seen && gone);
    }
    /// Um pedaço do que o monitor principal recebe: a cópia comum da tela não enxerga a lente.
    fn photo(x: u32, y: u32, w: u32, h: u32) -> Result<Vec<u8>> {
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
        use windows::Win32::Graphics::{Direct3D11::*, Dxgi::Common::*, Dxgi::*};
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            let (dev, ctx) = (dev.unwrap(), ctx.unwrap());
            let card = dev.cast::<IDXGIDevice>()?.GetAdapter()?;
            let main = |o: &IDXGIOutput| o.GetDesc().is_ok_and(|d| (d.DesktopCoordinates.left, d.DesktopCoordinates.top) == (0, 0));
            let out: IDXGIOutput1 = (0..8).map_while(|i| card.EnumOutputs(i).ok()).find(main).unwrap().cast()?;
            let dup = out.DuplicateOutput(&dev)?;
            let (mut i, mut r) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            for _ in 0..20 {
                dup.AcquireNextFrame(500, &mut i, &mut r)?;
                if i.LastPresentTime != 0 {
                    break;
                }
                dup.ReleaseFrame()?;
            }
            let d = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default() };
            let mut t = None;
            dev.CreateTexture2D(&d, None, Some(&mut t))?;
            let t = t.unwrap();
            let from: ID3D11Texture2D = r.unwrap().cast()?;
            ctx.CopySubresourceRegion(&t, 0, 0, 0, 0, &from, 0, Some(&D3D11_BOX { left: x, top: y, front: 0, right: x + w, bottom: y + h, back: 1 }));
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&t, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let mut v = vec![];
            for l in 0..h {
                v.extend_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add((l * m.RowPitch) as usize), w as usize * 4));
            }
            Ok(v)
        }
    }
    /// Deixa a lente à vista por uns segundos, para fotografar.
    #[test]
    #[ignore]
    fn lente_a_vista() {
        let e = Eye::real(Want { zoom: 2.0, lens: true, size: (480, 300), tint: Tint::Plain, caret: false, motion: Motion::default(), end: false });
        std::thread::sleep(std::time::Duration::from_millis(1500));
        // Só o pedaço pedido, que quem chama cobre com uma janela sua.
        if let Ok(v) = std::env::var("SMOOTH_LENTE_FOTO") {
            let n: Vec<u32> = v.split(',').take(4).map(|x| x.parse().unwrap()).collect();
            std::fs::write(v.split(',').nth(4).unwrap(), photo(n[0], n[1], n[2], n[3]).unwrap()).unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(1200));
        drop(e);
    }
}
