//! Grava a tela, ou uma janela, num MP4. As imagens ficam na placa de vídeo do começo ao fim; o
//! som do computador e o do microfone são somados aqui.
use smooth_base::tr;
use smooth_base::pic::Image;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::WinRT::Direct3D11::*;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::*;

const RATE: u32 = 48_000;
/// O que os codificadores aceitam sem reclamar.
const MOST: (f32, f32) = (4096.0, 2304.0);

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(debug_assertions, allow(dead_code))]
pub enum Target {
    /// Um pedaço de um monitor, contado do canto dele.
    Area(isize, RECT),
    Window(isize),
}
#[derive(Clone, Debug)]
pub struct Want {
    pub target: Target,
    pub fps: u32,
    pub computer: bool,
    pub mic: bool,
    pub to: PathBuf,
}
pub struct Film {
    pub path: PathBuf,
    pub time: Duration,
    /// O último quadro.
    pub still: Option<Image>,
    /// O que não saiu como pedido.
    pub note: Option<String>,
}

/// O tempo do vídeo: para quando a gravação está em pausa.
#[derive(Default)]
struct Clock(Mutex<(Duration, Option<Instant>)>);
impl Clock {
    fn now(&self) -> Duration {
        let c = self.0.lock().unwrap();
        c.0 + c.1.map_or(Duration::ZERO, |t| t.elapsed())
    }
    fn run(&self, on: bool) {
        let mut c = self.0.lock().unwrap();
        match (on, c.1) {
            (true, None) => c.1 = Some(Instant::now()),
            (false, Some(t)) => *c = (c.0 + t.elapsed(), None),
            _ => {}
        }
    }
    fn running(&self) -> bool {
        self.0.lock().unwrap().1.is_some()
    }
}
#[derive(Default)]
struct Shared {
    clock: Clock,
    stop: AtomicBool,
    note: Mutex<Option<String>>,
}
type Ending = std::result::Result<Film, String>;
pub struct Recorder {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<Ending>>,
}
impl Recorder {
    pub fn start(w: Want) -> Recorder {
        let shared = Arc::new(Shared::default());
        let s = shared.clone();
        let thread = std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE);
            }
            if let Some(d) = w.to.parent() {
                std::fs::create_dir_all(d).map_err(|e| tr!("Não consegui criar a pasta dos vídeos: {}", e))?;
            }
            // Primeiro com a placa de vídeo codificando; se ela não quiser, o processador.
            let r = film(&w, &s, true).or_else(|e| if e.1 { Err(e) } else { film(&w, &s, false) });
            r.map_err(|e| {
                let _ = std::fs::remove_file(&w.to);
                why(e.0)
            })
        });
        Recorder { shared, thread: Some(thread) }
    }
    pub fn time(&self) -> Duration {
        self.shared.clock.now()
    }
    pub fn pause(&self, on: bool) {
        self.shared.clock.run(!on);
    }
    pub fn stop(&self) {
        self.shared.stop.store(true, Relaxed);
    }
    /// Já terminou, por ter sido parada ou porque a janela gravada fechou.
    pub fn over(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
    pub fn end(mut self) -> Ending {
        self.stop();
        self.thread.take().map_or(Err(tr!("A gravação já tinha terminado").into()), |t| t.join().unwrap_or(Err(tr!("A gravação parou no meio").into())))
    }
}
fn why(e: Error) -> String {
    match e.code().0 as u32 {
        0x80070070 => tr!("O disco está cheio").into(),
        0x80070005 => tr!("O Windows não deixou gravar a tela ou criar o arquivo").into(),
        0xC00D5212 => tr!("Este Windows não tem o codificador de vídeo H.264 (falta o Media Feature Pack)").into(),
        _ => tr!("Não foi possível gravar: {}", e.message()),
    }
}

/// O que é preciso para desenhar cada quadro na placa de vídeo.
struct Stage {
    d3d: ID3D11Device,
    dc: ID2D1DeviceContext,
    winrt: IDirect3DDevice,
}
impl Stage {
    unsafe fn new() -> Result<Stage> {
        let mut d3d = None;
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), flags | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut d3d), None, None)
            .or_else(|_| D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut d3d), None, None))?;
        let d3d = d3d.ok_or_else(Error::empty)?;
        // O codificador usa a mesma placa em outras threads.
        let _ = d3d.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
        let dxgi: IDXGIDevice = d3d.cast()?;
        let dc = D2D1CreateDevice(&dxgi, Some(&D2D1_CREATION_PROPERTIES { threadingMode: D2D1_THREADING_MODE_MULTI_THREADED, ..Default::default() }))?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
        let winrt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
        Ok(Stage { d3d, dc, winrt })
    }
    unsafe fn texture(&self, w: u32, h: u32, read: bool) -> Result<ID3D11Texture2D> {
        let (usage, bind, cpu) = if read { (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32) } else { (D3D11_USAGE_DEFAULT, (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32, 0) };
        let d = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: usage, BindFlags: bind, CPUAccessFlags: cpu, MiscFlags: 0 };
        let mut t = None;
        self.d3d.CreateTexture2D(&d, None, Some(&mut t))?;
        t.ok_or_else(Error::empty)
    }
    /// Desenha o pedaço `from` do quadro, inteiro e sem esticar, no meio de `to`.
    unsafe fn draw(&self, frame: &Direct3D11CaptureFrame, from: Option<RECT>, to: &IDXGISurface, size: (u32, u32)) -> Result<()> {
        let props = |o| D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE }, dpiX: 96.0, dpiY: 96.0, bitmapOptions: o, ..Default::default() };
        let out = self.dc.CreateBitmapFromDxgiSurface(to, Some(&props(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)))?;
        let s: IDXGISurface = frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
        let mut p = props(D2D1_BITMAP_OPTIONS_NONE);
        p.pixelFormat.alphaMode = D2D1_ALPHA_MODE_PREMULTIPLIED;
        let img = self.dc.CreateBitmapFromDxgiSurface(&s, Some(&p))?;
        // Uma janela que encolheu continua num quadro maior; só vale o tamanho dela.
        let n = frame.ContentSize()?;
        let all = from.unwrap_or(RECT { left: 0, top: 0, right: n.Width, bottom: n.Height });
        let a = D2D_RECT_F { left: all.left as f32, top: all.top as f32, right: all.right as f32, bottom: all.bottom as f32 };
        let (w, h, tw, th) = (a.right - a.left, a.bottom - a.top, size.0 as f32, size.1 as f32);
        let z = fit(w, h, tw, th);
        let (x, y) = (((tw - w * z) / 2.0).round(), ((th - h * z) / 2.0).round());
        let b = D2D_RECT_F { left: x, top: y, right: x + w * z, bottom: y + h * z };
        self.dc.SetTarget(&out);
        self.dc.BeginDraw();
        self.dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }));
        let how = if z == 1.0 { D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR } else { D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
        self.dc.DrawBitmap(&img, Some(&b), 1.0, how, Some(&a), None);
        let r = self.dc.EndDraw(None, None);
        self.dc.SetTarget(None);
        r
    }
    unsafe fn read(&self, t: &ID3D11Texture2D, w: u32, h: u32) -> Result<Image> {
        let s = self.texture(w, h, true)?;
        let c = self.d3d.GetImmediateContext()?;
        c.CopyResource(&s, t);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        c.Map(&s, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            px.extend_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add((y * m.RowPitch) as usize), (w * 4) as usize));
        }
        c.Unmap(&s, 0);
        px.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        Ok(Image { w, h, px })
    }
}
/// Quanto cabe sem aumentar. A sobra de um ponto, que vem de deixar os lados pares, não conta.
fn fit(w: f32, h: f32, tw: f32, th: f32) -> f32 {
    if (w - tw).abs() <= 1.0 && (h - th).abs() <= 1.0 { 1.0 } else { (tw / w).min(th / h).min(1.0) }
}
/// O tamanho do vídeo: lados pares, e nada além do que o codificador aceita.
fn even(w: i32, h: i32) -> (u32, u32) {
    let z = (MOST.0 / w as f32).min(MOST.1 / h as f32).min(1.0);
    let e = |v: i32| (((v as f32 * z) as u32) & !1).max(64);
    (e(w), e(h))
}
/// Bits por segundo: a tela tem muita coisa parada, então menos que num filme.
fn weight(w: u32, h: u32, fps: u32) -> u32 {
    ((w * h) as f32 * fps as f32 * 0.09) as u32
}
fn pair(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}

struct Out {
    w: IMFSinkWriter,
    video: u32,
    audio: Option<u32>,
    pool: Option<IMFVideoSampleAllocatorEx>,
}
unsafe fn open(st: &Stage, want: &Want, size: (u32, u32), hard: bool) -> Result<Out> {
    let mut a = None;
    MFCreateAttributes(&mut a, 4)?;
    let a = a.ok_or_else(Error::empty)?;
    a.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
    let mut manager = None;
    if hard {
        let mut token = 0;
        MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
        let m = manager.as_ref().ok_or_else(Error::empty)?;
        m.ResetDevice(&st.d3d, token)?;
        a.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, m)?;
        a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
    }
    let w = MFCreateSinkWriterFromURL(&HSTRING::from(want.to.as_path()), None, &a)?;
    let kind = |sub: &GUID| -> Result<IMFMediaType> {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, sub)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pair(size.0, size.1))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pair(want.fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        Ok(t)
    };
    let t = kind(&MFVideoFormat_H264)?;
    t.SetUINT32(&MF_MT_AVG_BITRATE, weight(size.0, size.1, want.fps).clamp(1_500_000, 45_000_000))?;
    t.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
    t.SetUINT32(&MF_MT_MAX_KEYFRAME_SPACING, want.fps * 2)?;
    t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
    t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
    t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
    t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
    let video = w.AddStream(&t)?;
    let i = kind(&MFVideoFormat_ARGB32)?;
    i.SetUINT32(&MF_MT_DEFAULT_STRIDE, size.0 * 4)?;
    w.SetInputMediaType(video, &i, None)?;
    let audio = if want.computer || want.mic {
        let kind = |sub: &GUID| -> Result<IMFMediaType> {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            t.SetGUID(&MF_MT_SUBTYPE, sub)?;
            t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
            t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            Ok(t)
        };
        let t = kind(&MFAudioFormat_AAC)?;
        t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
        let n = w.AddStream(&t)?;
        let i = kind(&MFAudioFormat_PCM)?;
        i.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
        i.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4)?;
        w.SetInputMediaType(n, &i, None)?;
        Some(n)
    } else {
        None
    };
    // Os quadros voltam para cá quando o codificador acaba com eles.
    let pool = match &manager {
        Some(m) => {
            let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
            MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut p)?;
            let p = IMFVideoSampleAllocatorEx::from_raw(p);
            p.SetDirectXManager(m)?;
            let mut a = None;
            MFCreateAttributes(&mut a, 2)?;
            let a = a.ok_or_else(Error::empty)?;
            a.SetUINT32(&MF_SA_D3D11_BINDFLAGS, (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32)?;
            a.SetUINT32(&MF_SA_D3D11_USAGE, D3D11_USAGE_DEFAULT.0 as u32)?;
            p.InitializeSampleAllocatorEx(4, 24, &a, &i)?;
            Some(p)
        }
        None => None,
    };
    w.BeginWriting()?;
    Ok(Out { w, video, audio, pool })
}
/// Um quadro vazio, pronto para receber o desenho.
unsafe fn blank(st: &Stage, o: &Out, size: (u32, u32)) -> Result<(IMFSample, IDXGISurface)> {
    let (s, b) = match &o.pool {
        Some(p) => {
            let s = p.AllocateSample()?;
            let b = s.GetBufferByIndex(0)?;
            (s, b)
        }
        None => {
            let b = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, &st.texture(size.0, size.1, false)?, 0, false)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&b)?;
            (s, b)
        }
    };
    b.SetCurrentLength(b.cast::<IMF2DBuffer>()?.GetContiguousLength()?)?;
    let d: IMFDXGIBuffer = b.cast()?;
    let mut t: *mut core::ffi::c_void = std::ptr::null_mut();
    d.GetResource(&ID3D11Texture2D::IID, &mut t)?;
    let t = ID3D11Texture2D::from_raw(t);
    let n = d.GetSubresourceIndex()?;
    let f = if n == 0 { t.cast()? } else { t.cast::<IDXGIResource1>()?.CreateSubresourceSurface(n)?.cast()? };
    Ok((s, f))
}

struct Share<T>(T);
unsafe impl<T> Send for Share<T> {}

/// O erro vem com `true` quando já havia gravação: aí não adianta começar de novo.
fn film(want: &Want, sh: &Arc<Shared>, hard: bool) -> std::result::Result<Film, (Error, bool)> {
    let early = |e: Error| (e, false);
    unsafe {
        let st = Stage::new().map_err(early)?;
        let make = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(early)?;
        let (item, from): (GraphicsCaptureItem, Option<RECT>) = match want.target {
            Target::Area(m, r) => (make.CreateForMonitor(HMONITOR(m as _)).map_err(early)?, Some(r)),
            Target::Window(h) => (make.CreateForWindow(HWND(h as _)).map_err(early)?, None),
        };
        let mut seen = item.Size().map_err(early)?;
        let size = from.map_or(even(seen.Width, seen.Height), |r| even(r.right - r.left, r.bottom - r.top));
        let o = open(&st, want, size, hard).map_err(early)?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&st.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 3, seen).map_err(early)?;
        let session = pool.CreateCaptureSession(&item).map_err(early)?;
        // O contorno amarelo e o limite de quadros dependem da versão do Windows.
        let _ = session.SetIsBorderRequired(false);
        let _ = session.SetMinUpdateInterval(windows::Foundation::TimeSpan { Duration: 50_000 });
        session.StartCapture().map_err(early)?;

        let mut last: Option<Direct3D11CaptureFrame> = None;
        let begun = Instant::now();
        while last.is_none() {
            last = pool.TryGetNextFrame().ok();
            if begun.elapsed().as_secs() >= 4 {
                return Err(early(Error::new(E_FAIL, tr!("a tela não mandou nenhuma imagem"))));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        // Só agora o tempo começa a contar.
        sh.clock.run(true);
        let sound = o.audio.map(|n| {
            let (w, s, want) = (Share(o.w.clone()), sh.clone(), want.clone());
            std::thread::spawn(move || {
                let w = w;
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                listen(&w.0, n, &s, &want)
            })
        });
        let step = 1.0 / want.fps as f64;
        let mut n = 0u64;
        let mut bad = None;
        let mut asked = Instant::now();
        loop {
            let stop = sh.stop.load(Relaxed);
            let now = sh.clock.now().as_secs_f64();
            let due = n as f64 * step;
            if stop && (n > 0 || now > 1.0) {
                break;
            }
            if let Target::Window(h) = want.target {
                if asked.elapsed().as_millis() > 300 {
                    asked = Instant::now();
                    if !IsWindow(Some(HWND(h as _))).as_bool() {
                        *sh.note.lock().unwrap() = Some(tr!("A janela foi fechada, e a gravação terminou ali").into());
                        break;
                    }
                }
            }
            if now < due || !sh.clock.running() {
                std::thread::sleep(Duration::from_secs_f64((due - now).clamp(0.001, 0.008)));
                continue;
            }
            while let Ok(f) = pool.TryGetNextFrame() {
                last = Some(f);
            }
            let Some(f) = &last else { continue };
            // Atrasou: pula para o quadro de agora em vez de acumular.
            n = n.max((now / step) as u64);
            let made = (|| -> Result<()> {
                let (s, to) = match blank(&st, &o, size) {
                    // Todos os quadros ainda estão com o codificador; este se perde.
                    Err(e) if e.code() == MF_E_SAMPLEALLOCATOR_EMPTY => return Ok(()),
                    r => r?,
                };
                st.draw(f, from, &to, size)?;
                s.SetSampleTime((n as f64 * step * 1e7) as i64)?;
                s.SetSampleDuration((step * 1e7) as i64)?;
                o.w.WriteSample(o.video, &s)
            })();
            if let Err(e) = made {
                bad = Some(e);
                break;
            }
            n += 1;
            let c = f.ContentSize().unwrap_or(seen);
            if c != seen && c.Width > 0 && c.Height > 0 {
                seen = SizeInt32 { ..c };
                let _ = pool.Recreate(&st.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 3, seen);
            }
        }
        sh.clock.run(false);
        sh.stop.store(true, Relaxed);
        if let Some(t) = sound {
            let _ = t.join();
        }
        let still = last.as_ref().and_then(|f| {
            let t = st.texture(size.0, size.1, false).ok()?;
            st.draw(f, from, &t.cast().ok()?, size).ok()?;
            st.read(&t, size.0, size.1).ok()
        });
        drop(last);
        let _ = session.Close();
        let _ = pool.Close();
        let end = o.w.Finalize();
        match (bad, end) {
            // Se deu errado logo no primeiro quadro, ainda vale tentar do outro jeito.
            (Some(e), _) if n == 0 => {
                sh.stop.store(false, Relaxed);
                *sh.clock.0.lock().unwrap() = Default::default();
                return Err((e, false));
            }
            (Some(e), Ok(())) => *sh.note.lock().unwrap() = Some(tr!("A gravação parou antes da hora: {}", e.message())),
            (_, Err(e)) => return Err((e, true)),
            _ => {}
        }
        Ok(Film { path: want.to.clone(), time: Duration::from_secs_f64(n as f64 * step), still, note: sh.note.lock().unwrap().take() })
    }
}

/// Um lado do som: o que o computador toca, ou o microfone. Sempre vira 48 mil por segundo, dois canais.
struct Ear {
    c: IAudioClient,
    r: IAudioCaptureClient,
    ch: usize,
    held: VecDeque<[f32; 2]>,
}
impl Ear {
    unsafe fn new(mic: bool) -> Result<Ear> {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let (d, ch, more) = if mic { (e.GetDefaultAudioEndpoint(eCapture, eConsole)?, 1u16, 0) } else { (e.GetDefaultAudioEndpoint(eRender, eConsole)?, 2, AUDCLNT_STREAMFLAGS_LOOPBACK) };
        let c: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
        let f = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: ch, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * ch as u32 * 2, nBlockAlign: ch * 2, wBitsPerSample: 16, cbSize: 0 };
        c.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY | more, 5_000_000, 0, &f, None)?;
        let r: IAudioCaptureClient = c.GetService()?;
        c.Start()?;
        Ok(Ear { c, r, ch: ch as usize, held: VecDeque::new() })
    }
    unsafe fn hear(&mut self, keep: bool) -> Result<()> {
        while self.r.GetNextPacketSize()? > 0 {
            let (mut p, mut n, mut flags) = (std::ptr::null_mut(), 0, 0);
            self.r.GetBuffer(&mut p, &mut n, &mut flags, None, None)?;
            if keep && flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                self.held.extend(std::iter::repeat_n([0.0; 2], n as usize));
            } else if keep {
                let v = std::slice::from_raw_parts(p as *const i16, n as usize * self.ch);
                self.held.extend(v.chunks(self.ch).map(|c| [c[0] as f32, c[self.ch - 1] as f32]));
            }
            self.r.ReleaseBuffer(n)?;
        }
        Ok(())
    }
}
/// Soma o que cada lado tem; quem não mandou nada entra como silêncio.
fn mix(all: &mut [VecDeque<[f32; 2]>], n: usize) -> Vec<i16> {
    let mut out = Vec::with_capacity(n * 2);
    for _ in 0..n {
        let mut s = [0.0f32; 2];
        for q in all.iter_mut() {
            if let Some(v) = q.pop_front() {
                (s[0], s[1]) = (s[0] + v[0], s[1] + v[1]);
            }
        }
        out.extend(s.map(|v| v.clamp(-32768.0, 32767.0) as i16));
    }
    out
}
unsafe fn write(w: &IMFSinkWriter, stream: u32, v: &[i16], at: u64) -> Result<()> {
    let bytes = std::mem::size_of_val(v);
    let m = MFCreateMemoryBuffer(bytes as u32)?;
    let mut p = std::ptr::null_mut();
    m.Lock(&mut p, None, None)?;
    std::ptr::copy_nonoverlapping(v.as_ptr() as *const u8, p, bytes);
    m.Unlock()?;
    m.SetCurrentLength(bytes as u32)?;
    let s = MFCreateSample()?;
    s.AddBuffer(&m)?;
    s.SetSampleTime((at as f64 * 1e7 / RATE as f64) as i64)?;
    s.SetSampleDuration((v.len() as f64 / 2.0 * 1e7 / RATE as f64) as i64)?;
    w.WriteSample(stream, &s)
}
fn listen(w: &IMFSinkWriter, stream: u32, sh: &Shared, want: &Want) {
    /// Quanto o som espera antes de ser escrito, para os dois lados chegarem.
    const LATE: u64 = RATE as u64 / 12;
    unsafe {
        let mut ears: Vec<Ear> = vec![];
        // Os testes usam um tom, e nunca o som de quem está usando o computador.
        let fake = cfg!(debug_assertions);
        for (on, mic) in [(want.computer, false), (want.mic, true)] {
            if on && !fake {
                match Ear::new(mic) {
                    Ok(e) => ears.push(e),
                    Err(_) => *sh.note.lock().unwrap() = Some(if mic { tr!("Gravei sem o microfone: não achei um ligado, ou o Windows não deixou usar") } else { tr!("Gravei sem o som do computador") }.into()),
                }
            }
        }
        let mut done = 0u64;
        loop {
            let last = sh.stop.load(Relaxed);
            std::thread::sleep(Duration::from_millis(8));
            let running = sh.clock.running();
            for e in &mut ears {
                // Um aparelho que sumiu fica mudo; o vídeo continua.
                let _ = e.hear(running || last);
                // Um relógio um pouco mais rápido que o nosso não pode ir atrasando o som.
                let most = LATE as usize * 4;
                if e.held.len() > most {
                    let cut = e.held.len() - LATE as usize;
                    e.held.drain(..cut);
                }
            }
            let due = (sh.clock.now().as_secs_f64() * RATE as f64) as u64;
            let to = if last { due } else { due.saturating_sub(LATE) };
            // Em pedaços de um centésimo; no fim, o que sobrar.
            while to > done && (to - done >= 480 || last) {
                let n = (to - done).min(480) as usize;
                let v = if fake {
                    (0..n as u64).flat_map(|i| { let v = (((done + i) as f32 / RATE as f32 * 440.0 * std::f32::consts::TAU).sin() * 8000.0) as i16; [v, v] }).collect()
                } else {
                    let mut q: Vec<_> = ears.iter_mut().map(|e| std::mem::take(&mut e.held)).collect();
                    let v = mix(&mut q, n);
                    ears.iter_mut().zip(q).for_each(|(e, q)| e.held = q);
                    v
                };
                if write(w, stream, &v, done).is_err() {
                    return;
                }
                done += n as u64;
            }
            if last {
                break;
            }
        }
        for e in ears {
            let _ = e.c.Stop();
        }
    }
}

/// Uma janela que muda de cor, para os testes terem o que gravar sem olhar a tela da pessoa.
#[cfg(debug_assertions)]
pub fn dummy() -> isize {
    use windows::Win32::Graphics::Gdi::*;
    unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        static TURN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        match m {
            WM_TIMER => {
                TURN.fetch_add(1, Relaxed);
                let _ = InvalidateRect(Some(h), None, false);
            }
            WM_PAINT => {
                let mut p = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut p);
                let mut r = RECT::default();
                let _ = GetClientRect(h, &mut r);
                let n = TURN.load(Relaxed);
                let b = CreateSolidBrush(COLORREF(0x40_30_20 + (n * 4 % 200)));
                FillRect(dc, &r, b);
                let x = (n * 6 % 500) as i32;
                let c = CreateSolidBrush(COLORREF(0x30_c0_ff));
                FillRect(dc, &RECT { left: x, top: 120, right: x + 80, bottom: 200 }, c);
                let _ = DeleteObject(b.into());
                let _ = DeleteObject(c.into());
                let _ = EndPaint(h, &p);
            }
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
    // Um ponto fica dentro da tela: uma janela toda fora dela o Windows nem desenha.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let class = w!("SmoothSnipAlvo");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: class, ..Default::default() });
        let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED, class, w!("Alvo"), WS_POPUP, GetSystemMetrics(SM_XVIRTUALSCREEN) - 640, 200, 641, 361, None, None, None, None).unwrap_or_default();
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
        let _ = ShowWindow(h, SW_SHOWNA);
        SetTimer(Some(h), 1, 16, None);
        let _ = tx.send(h.0 as isize);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    });
    rx.recv().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contas() {
        assert_eq!(even(1921, 1081), (1920, 1080));
        assert_eq!(even(5120, 1440), (4096, 1152));
        assert_eq!(fit(641.0, 361.0, 640.0, 360.0), 1.0);
        assert_eq!(fit(1280.0, 720.0, 640.0, 720.0), 0.5);
        assert_eq!(fit(100.0, 100.0, 640.0, 360.0), 1.0);
        let mut q = [VecDeque::from([[100.0, 200.0]; 2]), VecDeque::from([[30000.0; 2]; 3]), VecDeque::from([[30000.0; 2]; 1])];
        assert_eq!(mix(&mut q, 4), [32767, 32767, 30100, 30200, 30000, 30000, 0, 0]);
    }
    /// Uma gravação inteira, com pausa, nos dois jeitos de codificar.
    #[test]
    fn grava_pausa_e_le() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE);
        }
        let h = dummy();
        let dir = std::env::temp_dir().join(format!("smooth-snip-teste-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (hard, fps) in [(true, 60), (false, 30)] {
            let want = Want { target: Target::Window(h), fps, computer: true, mic: false, to: dir.join(format!("Gravação {hard}.mp4")) };
            let s = Arc::new(Shared::default());
            let (a, b) = (s.clone(), want.clone());
            let t = std::thread::spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                film(&b, &a, hard).map_err(|e| e.0.to_string())
            });
            let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
            while !s.clock.running() && !t.is_finished() {
                wait(5);
            }
            wait(900);
            s.clock.run(false);
            wait(700);
            s.clock.run(true);
            wait(900);
            s.stop.store(true, Relaxed);
            let f = t.join().unwrap().unwrap();
            let secs = f.time.as_secs_f64();
            assert!((1.6..2.3).contains(&secs), "{hard}: {secs}");
            let i = f.still.unwrap();
            assert_eq!((i.w, i.h), (640, 360));
            // O retângulo laranja da janela de teste está no quadro.
            assert!(i.px.chunks(4).any(|c| c[2] > 220 && c[1] > 150 && c[0] < 90), "quadro sem imagem");
            let len = std::fs::metadata(&f.path).unwrap().len();
            assert!(len > 5_000, "{len}");
            println!("{hard} {} {secs:.2}s {len} bytes", f.path.display());
        }
        if std::env::var_os("GUARDA").is_none() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
