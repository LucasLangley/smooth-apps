//! A thread que cuida da câmera: abre, lê os quadros, mostra o mais novo e tira as fotos. A janela só recebe avisos.
use crate::eye::{self, Fault, Knobs};
use crate::reel::Feed;
use crate::sums::{usual, Mode};
use smooth_base::pic::Image;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use windows::core::*;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Com::*;

pub enum Ask {
    Size(usize),
    Photo,
    Feed(Option<Feed>),
    Knob(usize, f32),
    Plain,
}
pub struct Share<T>(pub T);
unsafe impl<T> Send for Share<T> {}
pub enum Tell {
    Cams(Vec<(String, String)>),
    Open { cam: String, modes: Vec<Mode>, knobs: Knobs },
    /// A cadeia de imagens que a janela mostra; a thread desenha nela sem passar pela janela.
    Screen(Share<IDXGISwapChain1>),
    Size(usize),
    /// O tamanho dos quadros mudou.
    Shape(u32, u32),
    Knobs(Knobs),
    Fault(Fault),
    Photo(std::result::Result<Image, Fault>),
}

struct Screen {
    dc: ID3D11DeviceContext,
    swap: IDXGISwapChain1,
    size: (u32, u32),
}
impl Screen {
    fn new((w, h): (u32, u32)) -> Result<Screen> {
        unsafe {
            let (mut dev, mut dc) = (None, None);
            let mut last = Error::empty();
            for kind in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
                match D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut dc)) {
                    Ok(()) => break,
                    Err(e) => last = e,
                }
            }
            let (Some(dev), Some(dc)) = (dev, dc) else { return Err(last) };
            let f: IDXGIFactory2 = dev.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
            let d = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let swap = f.CreateSwapChainForComposition(&dev, &d, None)?;
            Ok(Screen { dc, swap, size: (w, h) })
        }
    }
    fn show(&mut self, i: &Image) -> Result<()> {
        unsafe {
            if self.size != (i.w, i.h) {
                self.swap.ResizeBuffers(0, i.w, i.h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
                self.size = (i.w, i.h);
            }
            let to: ID3D11Texture2D = self.swap.GetBuffer(0)?;
            self.dc.UpdateSubresource(&to, 0, None, i.px.as_ptr() as _, i.w * 4, 0);
            drop(to);
            // Sem esperar a tela: um quadro novo toma o lugar do que ainda não apareceu.
            self.swap.Present(0, DXGI_PRESENT(0)).ok()
        }
    }
}

pub struct Set {
    ask: Sender<Ask>,
    thread: JoinHandle<()>,
}
impl Set {
    /// `before` é a thread que ainda pode estar fechando a câmera de antes.
    pub fn start(cam: String, size: Option<(u32, u32)>, before: Option<JoinHandle<()>>, say: impl Fn(Tell) + Send + 'static) -> Set {
        let (ask, rx) = channel();
        let thread = std::thread::spawn(move || {
            if let Some(b) = before {
                let _ = b.join();
            }
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            if let Err(f) = work(cam, size, &rx, &say) {
                say(Tell::Fault(f));
            }
        });
        Set { ask, thread }
    }
    pub fn ask(&self, a: Ask) {
        let _ = self.ask.send(a);
    }
    /// Desliga a câmera. O que já foi pedido ainda é feito.
    pub fn leave(self) -> JoinHandle<()> {
        self.thread
    }
}
fn work(cam: String, size: Option<(u32, u32)>, rx: &Receiver<Ask>, say: &impl Fn(Tell)) -> std::result::Result<(), Fault> {
    let all = eye::list();
    say(Tell::Cams(all.clone()));
    let id = all.iter().find(|c| c.0 == cam).or(all.first()).ok_or(Fault::Missing)?.0.clone();
    let mut e = eye::open(&id)?;
    let modes = e.modes().to_vec();
    let at = usual(&modes, size);
    e.choose(at)?;
    say(Tell::Open { cam: id, modes, knobs: e.knobs() });
    say(Tell::Size(at));
    let (mut screen, mut feed): (Option<Screen>, Option<Feed>) = (None, None);
    let mut shape = (0, 0);
    loop {
        let mut knobs = Knobs::default();
        loop {
            match rx.try_recv() {
                Ok(Ask::Size(i)) => {
                    e.choose(i)?;
                    say(Tell::Size(i));
                }
                Ok(Ask::Photo) => say(Tell::Photo(e.photo())),
                Ok(Ask::Feed(f)) => feed = f,
                // Arrastando chegam muitos; só o último interessa.
                Ok(Ask::Knob(i, v)) => knobs[i] = Some(v),
                Ok(Ask::Plain) => {
                    knobs = Knobs::default();
                    e.plain();
                    say(Tell::Knobs(e.knobs()));
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        }
        for (i, v) in knobs.iter().enumerate() {
            if let Some(v) = v {
                e.turn(i, *v);
            }
        }
        let Some(i) = e.frame()? else { continue };
        if !screen.as_mut().is_some_and(|s| s.show(&i).is_ok()) {
            // A primeira vez, ou a placa de vídeo foi trocada.
            let mut s = Screen::new((i.w, i.h)).map_err(|e| Fault::Other(e.message()))?;
            s.show(&i).map_err(|e| Fault::Other(e.message()))?;
            say(Tell::Screen(Share(s.swap.clone())));
            screen = Some(s);
        }
        if shape != (i.w, i.h) {
            shape = (i.w, i.h);
            say(Tell::Shape(i.w, i.h));
        }
        if let Some(f) = &feed {
            f.push(&Arc::new(i));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    /// A thread inteira com a câmera de teste: abre, mostra, fotografa e desliga.
    #[test]
    fn abre_fotografa_e_desliga() {
        let (tx, rx) = channel();
        let s = Set::start("dois".into(), Some((640, 480)), None, move |t| drop(tx.send(t)));
        s.ask(Ask::Photo);
        let (mut open, mut shape, mut photo) = (None, None, None);
        while photo.is_none() || shape.is_none() {
            match rx.recv_timeout(Duration::from_secs(10)).unwrap() {
                Tell::Open { cam, modes, .. } => open = Some((cam, modes.len())),
                Tell::Shape(w, h) => shape = Some((w, h)),
                Tell::Photo(p) => photo = p.ok().map(|p| (p.w, p.h)),
                Tell::Fault(f) => panic!("{f:?}"),
                _ => {}
            }
        }
        assert_eq!((open, shape, photo), (Some(("dois".into(), 2)), Some((640, 480)), Some((1280, 720))));
        s.leave().join().unwrap();
    }
}
