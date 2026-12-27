//! Grava os quadros da câmera e o som do microfone num MP4. Uma thread cuida da imagem, outra do som.
use crate::eye::PRETEND;
use crate::sums::develop;
use smooth_base::pic::Image;
use smooth_base::tr;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;

const RATE: u32 = 48_000;
/// Quanto o codificador pode deixar esperando na memória antes de se perder um quadro.
const HEAP: u32 = 300 << 20;

pub struct Want {
    pub to: PathBuf,
    pub size: (u32, u32),
    pub fps: u32,
    pub sound: bool,
}
pub struct Film {
    pub secs: f64,
    /// O último quadro, para a miniatura.
    pub still: Image,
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
    /// Em pausa, mesmo que o arquivo ainda esteja abrindo.
    hold: AtomicBool,
    note: Mutex<Option<String>>,
    zoom: AtomicU32,
    mirror: AtomicBool,
}
struct Shot {
    img: Arc<Image>,
    zoom: f32,
    mirror: bool,
    at: Duration,
}
/// Por onde a câmera manda os quadros.
#[derive(Clone)]
pub struct Feed {
    shared: Arc<Shared>,
    tx: SyncSender<Shot>,
}
impl Feed {
    pub fn push(&self, img: &Arc<Image>) {
        let s = &self.shared;
        if s.clock.running() {
            // Com a fila cheia o quadro se perde; o tempo do vídeo continua certo.
            let _ = self.tx.try_send(Shot { img: img.clone(), zoom: f32::from_bits(s.zoom.load(Relaxed)), mirror: s.mirror.load(Relaxed), at: s.clock.now() });
        }
    }
}
type Ending = std::result::Result<Film, String>;
pub struct Reel {
    shared: Arc<Shared>,
    feed: Feed,
    thread: std::thread::JoinHandle<Ending>,
}
impl Reel {
    /// `ready` é chamado quando para sozinha, por um erro.
    pub fn start(w: Want, zoom: f32, mirror: bool, ready: impl Fn() + Send + 'static) -> Reel {
        let shared = Arc::new(Shared::default());
        shared.zoom.store(zoom.to_bits(), Relaxed);
        shared.mirror.store(mirror, Relaxed);
        let (tx, rx) = sync_channel(6);
        let s = shared.clone();
        let thread = std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE);
            }
            let r = film(&w, &s, &rx).map_err(|e| {
                // Um arquivo pela metade não abre em lugar nenhum.
                let _ = std::fs::remove_file(&w.to);
                e
            });
            if !s.stop.load(Relaxed) {
                ready();
            }
            r
        });
        Reel { feed: Feed { shared: shared.clone(), tx }, shared, thread }
    }
    pub fn feed(&self) -> Feed {
        self.feed.clone()
    }
    pub fn secs(&self) -> f64 {
        self.shared.clock.now().as_secs_f64()
    }
    pub fn pause(&self, on: bool) {
        self.shared.hold.store(on, Relaxed);
        // Antes de o arquivo abrir, quem começa a contar é a outra thread.
        if on || self.secs() > 0.0 {
            self.shared.clock.run(!on);
        }
    }
    pub fn view(&self, zoom: f32, mirror: bool) {
        self.shared.zoom.store(zoom.to_bits(), Relaxed);
        self.shared.mirror.store(mirror, Relaxed);
    }
    /// Já terminou sem ninguém pedir.
    pub fn over(&self) -> bool {
        self.thread.is_finished()
    }
    /// Fecha o arquivo. Leva um instante; quem chama espera em outra thread.
    pub fn end(self) -> Ending {
        self.shared.stop.store(true, Relaxed);
        self.thread.join().unwrap_or_else(|_| Err(tr!("A gravação parou de repente").into()))
    }
}
fn why(e: Error) -> String {
    match e.code().0 as u32 {
        0x80070070 => tr!("O disco está cheio").into(),
        0x80070005 => tr!("O Windows não deixou criar o vídeo nessa pasta").into(),
        0xC00D5212 => tr!("Este Windows não tem o codificador de vídeo H.264 (falta o Media Feature Pack)").into(),
        _ => tr!("Não foi possível gravar: {}", e.message()),
    }
}
fn pair(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}
/// Bits por segundo: uma câmera tem ruído e movimento em toda parte.
fn weight((w, h): (u32, u32), fps: u32) -> u32 {
    ((w * h) as f32 * fps as f32 * 0.13) as u32
}
struct Out {
    w: IMFSinkWriter,
    video: u32,
    audio: Option<u32>,
}
unsafe fn open(want: &Want, hard: bool) -> Result<Out> {
    let mut a = None;
    MFCreateAttributes(&mut a, 3)?;
    let a = a.ok_or_else(Error::empty)?;
    a.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
    // O rascunho não termina em .mp4.
    a.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
    a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hard as u32)?;
    let w = MFCreateSinkWriterFromURL(&HSTRING::from(want.to.as_path()), None, &a)?;
    let kind = |sub: &GUID| -> Result<IMFMediaType> {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, sub)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pair(want.size.0, want.size.1))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pair(want.fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        Ok(t)
    };
    let t = kind(&MFVideoFormat_H264)?;
    t.SetUINT32(&MF_MT_AVG_BITRATE, weight(want.size, want.fps).clamp(1_500_000, 45_000_000))?;
    t.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
    t.SetUINT32(&MF_MT_MAX_KEYFRAME_SPACING, want.fps * 2)?;
    t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
    t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
    t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
    t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
    let video = w.AddStream(&t)?;
    let i = kind(&MFVideoFormat_RGB32)?;
    // Positivo: as linhas vão de cima para baixo.
    i.SetUINT32(&MF_MT_DEFAULT_STRIDE, want.size.0 * 4)?;
    w.SetInputMediaType(video, &i, None)?;
    let audio = if want.sound {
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
        t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 20_000)?;
        let n = w.AddStream(&t)?;
        let i = kind(&MFAudioFormat_PCM)?;
        i.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
        i.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4)?;
        w.SetInputMediaType(n, &i, None)?;
        Some(n)
    } else {
        None
    };
    w.BeginWriting()?;
    Ok(Out { w, video, audio })
}
unsafe fn sample(b: &[u8]) -> Result<IMFSample> {
    let m = MFCreateMemoryBuffer(b.len() as u32)?;
    let mut p = std::ptr::null_mut();
    m.Lock(&mut p, None, None)?;
    std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
    m.Unlock()?;
    m.SetCurrentLength(b.len() as u32)?;
    let s = MFCreateSample()?;
    s.AddBuffer(&m)?;
    Ok(s)
}
impl Out {
    unsafe fn put(&self, s: &IMFSample, at: Duration, long: Duration) -> Result<()> {
        s.SetSampleTime((at.as_nanos() / 100) as i64)?;
        s.SetSampleDuration((long.as_nanos() / 100) as i64)?;
        self.w.WriteSample(self.video, s)
    }
    /// O codificador não está dando conta.
    unsafe fn full(&self) -> bool {
        let mut s = MF_SINK_WRITER_STATISTICS { cb: size_of::<MF_SINK_WRITER_STATISTICS>() as u32, ..Default::default() };
        self.w.GetStatistics(self.video, &mut s).is_ok() && s.dwByteCountQueued > HEAP
    }
}
struct Share<T>(T);
unsafe impl<T> Send for Share<T> {}

fn film(want: &Want, sh: &Arc<Shared>, rx: &Receiver<Shot>) -> Ending {
    unsafe {
        if let Some(d) = want.to.parent() {
            std::fs::create_dir_all(d).map_err(|e| tr!("Não consegui criar a pasta dos vídeos: {}", e))?;
        }
        // Primeiro com a placa de vídeo codificando; se ela não quiser, o processador.
        let o = open(want, true).or_else(|_| open(want, false)).map_err(why)?;
        // Só agora o tempo começa a contar.
        sh.clock.run(!sh.hold.load(Relaxed));
        let sound = o.audio.map(|n| {
            let (w, s) = (Share(o.w.clone()), sh.clone());
            std::thread::spawn(move || {
                let w = w;
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                listen(&w.0, n, &s)
            })
        });
        let step = Duration::from_secs_f64(1.0 / want.fps as f64);
        // Cada quadro espera o seguinte para saber quanto dura.
        let mut held: Option<(IMFSample, Duration)> = None;
        let (mut last, mut bad): (Option<Shot>, Option<Error>) = (None, None);
        let begun = Instant::now();
        loop {
            match rx.recv_timeout(Duration::from_millis(40)) {
                Ok(s) => {
                    let at = if held.is_none() { Duration::ZERO } else { s.at };
                    if held.as_ref().is_some_and(|h| at <= h.1) || o.full() {
                        continue;
                    }
                    let made = develop(&s.img, s.zoom, s.mirror, Some(want.size)).and_then(|i| sample(&i.px)).and_then(|new| match held.replace((new, at)) {
                        Some((s, t)) => o.put(&s, t, at - t),
                        None => Ok(()),
                    });
                    last = Some(s);
                    if let Err(e) = made {
                        bad = Some(e);
                        break;
                    }
                }
                // Quem parou logo depois de começar ainda leva um quadro.
                Err(RecvTimeoutError::Timeout) => {
                    if sh.stop.load(Relaxed) && (last.is_some() || begun.elapsed() > Duration::from_secs(1)) {
                        break;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if sh.stop.load(Relaxed) && last.is_some() {
                sh.clock.run(false);
            }
        }
        sh.clock.run(false);
        let end = sh.clock.now();
        if let (Some((s, t)), None) = (held, &bad) {
            bad = o.put(&s, t, end.saturating_sub(t).max(step)).err();
        }
        let asked = sh.stop.swap(true, Relaxed);
        if let Some(t) = sound {
            let _ = t.join();
        }
        if !asked {
            sh.stop.store(false, Relaxed);
        }
        let Some(last) = last else { return Err(tr!("A gravação ficou curta demais e não foi guardada").into()) };
        o.w.Finalize().map_err(why)?;
        let still = develop(&last.img, last.zoom, last.mirror, Some(want.size)).map_err(why)?;
        let note = bad.map(|e| tr!("A gravação parou antes da hora: {}", e.message())).or_else(|| sh.note.lock().unwrap().take());
        Ok(Film { secs: end.as_secs_f64(), still, note })
    }
}

/// O microfone que o Windows usa, em 48 mil amostras por segundo.
struct Ear {
    c: IAudioClient,
    r: IAudioCaptureClient,
    held: VecDeque<i16>,
}
impl Ear {
    unsafe fn new() -> Result<Ear> {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let c: IAudioClient = e.GetDefaultAudioEndpoint(eCapture, eConsole)?.Activate(CLSCTX_ALL, None)?;
        let f = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 1, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 };
        c.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 5_000_000, 0, &f, None)?;
        let r: IAudioCaptureClient = c.GetService()?;
        c.Start()?;
        Ok(Ear { c, r, held: VecDeque::new() })
    }
    unsafe fn hear(&mut self, keep: bool) -> Result<()> {
        while self.r.GetNextPacketSize()? > 0 {
            let (mut p, mut n, mut flags) = (std::ptr::null_mut(), 0, 0);
            self.r.GetBuffer(&mut p, &mut n, &mut flags, None, None)?;
            if keep && flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                self.held.extend(std::iter::repeat_n(0, n as usize));
            } else if keep {
                self.held.extend(std::slice::from_raw_parts(p as *const i16, n as usize));
            }
            self.r.ReleaseBuffer(n)?;
        }
        Ok(())
    }
}
unsafe fn write(w: &IMFSinkWriter, stream: u32, v: &[i16], at: u64) -> Result<()> {
    let s = sample(std::slice::from_raw_parts(v.as_ptr() as *const u8, size_of_val(v)))?;
    s.SetSampleTime((at as f64 * 1e7 / RATE as f64) as i64)?;
    s.SetSampleDuration((v.len() as f64 / 2.0 * 1e7 / RATE as f64) as i64)?;
    w.WriteSample(stream, &s)
}
fn listen(w: &IMFSinkWriter, stream: u32, sh: &Shared) {
    /// Quanto o som espera antes de ser escrito, para o microfone entregar.
    const LATE: u64 = RATE as u64 / 12;
    unsafe {
        // Os testes usam um tom, e nunca o microfone de quem está usando o computador.
        let mut ear = if PRETEND { None } else { Ear::new().ok() };
        if ear.is_none() && !PRETEND {
            *sh.note.lock().unwrap() = Some(tr!("Gravei sem o microfone: não achei um ligado, ou o Windows não deixou usar").into());
        }
        let mut done = 0u64;
        loop {
            let last = sh.stop.load(Relaxed) && !sh.clock.running();
            std::thread::sleep(Duration::from_millis(8));
            if let Some(e) = &mut ear {
                // Um microfone que sumiu fica mudo; o vídeo continua.
                let _ = e.hear(sh.clock.running() || last);
                // Um relógio um pouco mais rápido que o nosso não pode ir atrasando o som.
                if e.held.len() > LATE as usize * 4 {
                    e.held.drain(..e.held.len() - LATE as usize);
                }
            }
            let due = (sh.clock.now().as_secs_f64() * RATE as f64) as u64;
            let to = if last { due } else { due.saturating_sub(LATE) };
            // Em pedaços de um centésimo; no fim, o que sobrar.
            while to > done && (to - done >= 480 || last) {
                let n = (to - done).min(480);
                let one = |i: u64| if PRETEND { (((done + i) as f32 / RATE as f32 * 440.0 * std::f32::consts::TAU).sin() * 8000.0) as i16 } else { ear.as_mut().and_then(|e| e.held.pop_front()).unwrap_or(0) };
                let v: Vec<i16> = (0..n).map(one).flat_map(|v| [v, v]).collect();
                if write(w, stream, &v, done).is_err() {
                    return;
                }
                done += n;
            }
            if last {
                break;
            }
        }
        if let Some(e) = ear {
            let _ = e.c.Stop();
        }
    }
}
/// O rascunho pronto ganha o nome dele, nunca por cima de outro arquivo.
pub fn name(draft: &Path, dir: &Path, stem: &str) -> std::result::Result<PathBuf, String> {
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};
    for _ in 0..20 {
        let to = smooth_base::ops::free(dir, stem, ".mp4");
        // Sem pedir para substituir, o Windows recusa se alguém criou o mesmo nome nesse meio-tempo.
        match unsafe { MoveFileExW(&HSTRING::from(draft), &HSTRING::from(to.as_path()), MOVE_FILE_FLAGS(0)) } {
            Ok(()) => return Ok(to),
            Err(_) if to.exists() => {}
            Err(e) => return Err(tr!("Não consegui guardar o vídeo: {}", e.message())),
        }
    }
    Err(tr!("Não consegui guardar o vídeo: {}", ""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eye::{self, ORANGE};
    unsafe fn read(p: &Path) -> (f64, Vec<GUID>, Image) {
        let mut a = None;
        MFCreateAttributes(&mut a, 1).unwrap();
        let a = a.unwrap();
        a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1).unwrap();
        let r = MFCreateSourceReaderFromURL(&HSTRING::from(p), &a).unwrap();
        let v = r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION).unwrap();
        let secs = u64::try_from(&v).unwrap() as f64 / 1e7;
        let kinds = (0..).map_while(|i| r.GetNativeMediaType(i, 0).ok()).map(|t| t.GetGUID(&MF_MT_SUBTYPE).unwrap()).collect();
        let one = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let t = MFCreateMediaType().unwrap();
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).unwrap();
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).unwrap();
        r.SetCurrentMediaType(one, None, &t).unwrap();
        let n = r.GetCurrentMediaType(one).unwrap().GetUINT64(&MF_MT_FRAME_SIZE).unwrap();
        let (w, h) = ((n >> 32) as u32, n as u32);
        let (mut s, mut flags) = (None, 0);
        while s.is_none() {
            r.ReadSample(one, 0, None, Some(&mut flags), None, Some(&mut s)).unwrap();
        }
        let b = s.unwrap().ConvertToContiguousBuffer().unwrap();
        let (mut from, mut len) = (std::ptr::null_mut(), 0);
        b.Lock(&mut from, None, Some(&mut len)).unwrap();
        let px = std::slice::from_raw_parts(from, (w * h * 4) as usize).to_vec();
        b.Unlock().unwrap();
        (secs, kinds, Image { w, h, px })
    }
    fn near(i: &Image, x: u32, y: u32, c: [u8; 4]) -> bool {
        let o = ((y * i.w + x) * 4) as usize;
        (0..3).all(|k| (i.px[o + k] as i32 - c[k] as i32).abs() < 26)
    }
    /// Da câmera de teste até um MP4 que abre, com e sem som, com zoom e com pausa.
    #[test]
    fn grava_um_segundo_e_le() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE);
        }
        let dir = std::env::temp_dir().join(format!("smooth-camera-teste-{}", std::process::id()));
        for (sound, zoom, mirror, pause) in [(true, 1.0, false, false), (false, 1.0, true, true)] {
            let mut e = eye::open("um").unwrap();
            e.choose(1).unwrap();
            let draft = dir.join("gravando.parte");
            let r = Reel::start(Want { to: draft.clone(), size: (1280, 720), fps: 30, sound }, zoom, mirror, || {});
            let feed = r.feed();
            let mut rested = !pause;
            while r.secs() < 1.0 && !r.over() {
                feed.push(&Arc::new(e.frame().unwrap().unwrap()));
                if !rested && r.secs() > 0.5 {
                    rested = true;
                    r.pause(true);
                    let was = r.secs();
                    std::thread::sleep(Duration::from_millis(400));
                    assert_eq!(r.secs(), was);
                    r.pause(false);
                }
            }
            let f = r.end().unwrap();
            assert!((0.95..1.35).contains(&f.secs), "{}", f.secs);
            assert_eq!((f.still.w, f.still.h, f.note), (1280, 720, None));
            // O segundo vídeo não apaga o primeiro.
            let to = name(&draft, &dir, "Vídeo").unwrap();
            assert!(!draft.exists() && to.ends_with(if sound { "Vídeo.mp4" } else { "Vídeo (2).mp4" }));
            let (secs, kinds, i) = unsafe { read(&to) };
            assert!((secs - f.secs).abs() < 0.12, "{secs} {}", f.secs);
            assert!(kinds.contains(&MFVideoFormat_H264) && kinds.contains(&MFAudioFormat_AAC) == sound, "{kinds:?}");
            assert_eq!((i.w, i.h), (1280, 720));
            // O quadrado laranja está do lado certo, com a cor certa e em pé.
            let (a, b) = ((160, 500), (1280 - 160, 500));
            let (yes, no) = if mirror { (b, a) } else { (a, b) };
            assert!(near(&i, yes.0, yes.1, ORANGE) && !near(&i, no.0, no.1, ORANGE) && !near(&i, yes.0, 200, ORANGE), "{:?}", &i.px[((yes.1 * 1280 + yes.0) * 4) as usize..][..4]);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn erro_nao_deixa_resto() {
        let dir = std::env::temp_dir().join(format!("smooth-camera-resto-{}", std::process::id()));
        // Nenhum quadro chegou: não há vídeo, nem arquivo.
        let to = dir.join("gravando.parte");
        let r = Reel::start(Want { to: to.clone(), size: (640, 480), fps: 30, sound: true }, 1.0, false, || {});
        assert!(r.end().is_err());
        assert!(!to.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
