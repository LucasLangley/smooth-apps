//! O som: listar de onde gravar, gravar num WAV, transformar em M4A e ler a forma da onda.
use smooth_base::tr;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;

pub const RATE: u32 = 48_000;
/// Uma medida da altura do som a cada vinte avos de segundo.
pub const BEAT: usize = 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// O microfone que o Windows usa.
    Default,
    Mic(String),
    /// O que o computador está tocando.
    Computer,
}
/// Os microfones ligados: o código e o nome.
pub fn mics() -> Vec<(String, String)> {
    let go = || -> Result<Vec<(String, String)>> {
        unsafe {
            let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let all = e.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
            let mut v = vec![];
            for i in 0..all.GetCount()? {
                let d = all.Item(i)?;
                let id = d.GetId()?;
                let name = d.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string();
                v.push((id.to_string()?, name));
                CoTaskMemFree(Some(id.0 as _));
            }
            Ok(v)
        }
    };
    go().unwrap_or_default()
}

#[derive(Default)]
pub struct Shared {
    pub stop: AtomicBool,
    pub pause: AtomicBool,
    /// Quadros gravados.
    pub frames: AtomicU64,
    pub peaks: Mutex<Vec<f32>>,
}
pub struct Recorder {
    pub shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<std::result::Result<(), String>>>,
}
struct Wav {
    f: File,
    frames: u64,
    ch: u16,
}
fn header(ch: u16, frames: u64) -> Vec<u8> {
    let n = (frames * ch as u64 * 2).min(u32::MAX as u64 - 36) as u32;
    let mut w = b"RIFF".to_vec();
    w.extend((36 + n).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(ch.to_le_bytes());
    w.extend(RATE.to_le_bytes());
    w.extend((RATE * ch as u32 * 2).to_le_bytes());
    w.extend((ch * 2).to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend(n.to_le_bytes());
    w
}
impl Wav {
    fn new(p: &Path, ch: u16) -> std::io::Result<Wav> {
        let mut f = File::create(p)?;
        f.write_all(&header(ch, 0))?;
        Ok(Wav { f, frames: 0, ch })
    }
    fn put(&mut self, s: &[i16]) -> std::io::Result<()> {
        let b: Vec<u8> = s.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.frames += (s.len() / self.ch as usize) as u64;
        self.f.write_all(&b)
    }
    /// Acerta o tamanho no começo do arquivo: se a luz cair, o que já foi gravado continua valendo.
    fn seal(&mut self) -> std::io::Result<()> {
        self.f.seek(SeekFrom::Start(0))?;
        self.f.write_all(&header(self.ch, self.frames))?;
        self.f.seek(SeekFrom::End(0))?;
        self.f.flush()
    }
}
/// Vai juntando amostras e guarda a altura de cada pedaço.
struct Meter {
    top: f32,
    n: usize,
}
impl Meter {
    fn feed(&mut self, s: &[i16], ch: usize, out: &mut Vec<f32>) {
        for c in s.chunks_exact(ch) {
            self.top = c.iter().fold(self.top, |a, v| a.max((*v as f32 / 32768.0).abs()));
            self.n += 1;
            if self.n >= RATE as usize / BEAT {
                out.push(self.top);
                *self = Meter { top: 0.0, n: 0 };
            }
        }
    }
}

impl Recorder {
    /// `ready` é chamado quando para sozinho, por um erro.
    pub fn start(from: Source, to: PathBuf, ready: impl Fn() + Send + 'static) -> Recorder {
        let shared = Arc::new(Shared::default());
        let s = shared.clone();
        let thread = std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            // As versões de teste nunca ligam o microfone.
            let r = if cfg!(debug_assertions) { pretend(&to, &s) } else { listen(&from, &to, &s) };
            if r.is_err() {
                ready();
            }
            r
        });
        Recorder { shared, thread: Some(thread) }
    }
    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
    pub fn stop(mut self) -> std::result::Result<(), String> {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.thread.take().map_or(Ok(()), |t| t.join().unwrap_or_else(|_| Err(tr!("A gravação parou de repente").into())))
    }
    pub fn secs(&self) -> f64 {
        self.shared.frames.load(Ordering::Relaxed) as f64 / RATE as f64
    }
}
fn pretend(to: &Path, s: &Shared) -> std::result::Result<(), String> {
    let mut w = Wav::new(to, 1).map_err(|e| e.to_string())?;
    let (mut m, mut t) = (Meter { top: 0.0, n: 0 }, 0u64);
    while !s.stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(10));
        if s.pause.load(Ordering::Relaxed) {
            continue;
        }
        let v: Vec<i16> = (0..RATE as u64 / 100).map(|i| { let q = (t + i) as f32 / RATE as f32; ((q * 1382.0).sin() * (0.15 + 0.6 * (q * 2.3).sin().abs() * (q * 0.7).cos().abs()) * 32000.0) as i16 }).collect();
        t += v.len() as u64;
        w.put(&v).map_err(|e| e.to_string())?;
        m.feed(&v, 1, &mut s.peaks.lock().unwrap());
        s.frames.store(w.frames, Ordering::Relaxed);
    }
    w.seal().map_err(|e| e.to_string())
}
unsafe fn open(from: &Source) -> Result<(IAudioClient, IAudioCaptureClient, u16)> {
    let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let (d, ch, more) = match from {
        Source::Default => (e.GetDefaultAudioEndpoint(eCapture, eConsole)?, 1, 0),
        Source::Mic(id) => (e.GetDevice(&HSTRING::from(id)).or_else(|_| e.GetDefaultAudioEndpoint(eCapture, eConsole))?, 1, 0),
        Source::Computer => (e.GetDefaultAudioEndpoint(eRender, eConsole)?, 2, AUDCLNT_STREAMFLAGS_LOOPBACK),
    };
    let c: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
    let f = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: ch, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * ch as u32 * 2, nBlockAlign: ch * 2, wBitsPerSample: 16, cbSize: 0 };
    c.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY | more, 5_000_000, 0, &f, None)?;
    let r: IAudioCaptureClient = c.GetService()?;
    Ok((c, r, ch))
}
fn why(e: Error) -> String {
    match e.code().0 as u32 {
        0x80070005 => tr!("O Windows está bloqueando o microfone. Libere em Configurações, Privacidade, Microfone").into(),
        0x80070490 => tr!("Não achei nenhum microfone ligado").into(),
        0x88890004 => tr!("O microfone foi desligado").into(),
        0x8889000A => tr!("Outro programa está usando o microfone sozinho").into(),
        _ => tr!("Não foi possível gravar: {}", e.message()),
    }
}
/// Junta o que chegou até agora, já com as amostras.
unsafe fn drain(r: &IAudioCaptureClient, ch: u16) -> Result<Vec<i16>> {
    let mut v = vec![];
    while r.GetNextPacketSize()? > 0 {
        let (mut p, mut n, mut flags) = (std::ptr::null_mut(), 0, 0);
        r.GetBuffer(&mut p, &mut n, &mut flags, None, None)?;
        let len = n as usize * ch as usize;
        if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
            v.resize(v.len() + len, 0);
        } else {
            v.extend_from_slice(std::slice::from_raw_parts(p as *const i16, len));
        }
        r.ReleaseBuffer(n)?;
    }
    Ok(v)
}
fn listen(from: &Source, to: &Path, s: &Shared) -> std::result::Result<(), String> {
    unsafe {
        let (c, r, ch) = open(from).map_err(why)?;
        let mut w = Wav::new(to, ch).map_err(|e| tr!("Não consegui criar o arquivo: {}", e))?;
        c.Start().map_err(why)?;
        let mut m = Meter { top: 0.0, n: 0 };
        // Com tudo em silêncio o computador não manda nada; o tempo que falta entra como silêncio.
        let (mut ran, mut since, mut sealed) = (Duration::ZERO, Instant::now(), Instant::now());
        let mut out = Ok(());
        loop {
            let last = s.stop.load(Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(12));
            let paused = s.pause.load(Ordering::Relaxed);
            let mut v = match drain(&r, ch) {
                Ok(v) => v,
                Err(e) => {
                    out = Err(why(e));
                    break;
                }
            };
            if paused {
                since = Instant::now();
                if last { break } else { continue }
            }
            ran += since.elapsed();
            since = Instant::now();
            if *from == Source::Computer {
                let due = (ran.as_secs_f64() * RATE as f64) as u64;
                let have = w.frames + v.len() as u64 / ch as u64;
                if due > have + RATE as u64 / 4 {
                    v.resize(v.len() + ((due - have) * ch as u64) as usize, 0);
                }
            }
            if let Err(e) = w.put(&v) {
                out = Err(tr!("O disco não deixou gravar: {}", e));
                break;
            }
            m.feed(&v, ch as usize, &mut s.peaks.lock().unwrap());
            s.frames.store(w.frames, Ordering::Relaxed);
            if sealed.elapsed().as_secs() >= 2 {
                sealed = Instant::now();
                let _ = w.seal();
            }
            if last {
                break;
            }
        }
        let _ = c.Stop();
        w.seal().map_err(|e| tr!("O disco não deixou gravar: {}", e))?;
        out
    }
}

unsafe fn kind(sub: &GUID, ch: u32) -> Result<IMFMediaType> {
    let t = MFCreateMediaType()?;
    t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
    t.SetGUID(&MF_MT_SUBTYPE, sub)?;
    t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
    t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
    t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, ch)?;
    Ok(t)
}
/// Um WAV nosso vira M4A, umas dez vezes menor.
pub fn to_m4a(wav: &Path, to: &Path) -> std::result::Result<(), String> {
    let go = || -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut f = File::open(wav)?;
        let mut h = [0u8; 44];
        f.read_exact(&mut h)?;
        let ch = u16::from_le_bytes([h[22], h[23]]).clamp(1, 2) as u32;
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let w = MFCreateSinkWriterFromURL(&HSTRING::from(to), None, None)?;
            let out = kind(&MFAudioFormat_AAC, ch)?;
            out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, if ch == 1 { 16_000 } else { 20_000 })?;
            let i = w.AddStream(&out)?;
            let pcm = kind(&MFAudioFormat_PCM, ch)?;
            pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, ch * 2)?;
            pcm.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * ch * 2)?;
            w.SetInputMediaType(i, &pcm, None)?;
            w.BeginWriting()?;
            let mut b = vec![0u8; (RATE * ch * 2) as usize];
            let mut done = 0i64;
            loop {
                let mut n = 0;
                while n < b.len() {
                    match f.read(&mut b[n..])? {
                        0 => break,
                        k => n += k,
                    }
                }
                n -= n % (ch as usize * 2);
                if n == 0 {
                    break;
                }
                let m = MFCreateMemoryBuffer(n as u32)?;
                let mut p = std::ptr::null_mut();
                m.Lock(&mut p, None, None)?;
                std::ptr::copy_nonoverlapping(b.as_ptr(), p, n);
                m.Unlock()?;
                m.SetCurrentLength(n as u32)?;
                let s = MFCreateSample()?;
                s.AddBuffer(&m)?;
                let frames = (n / (ch as usize * 2)) as i64;
                s.SetSampleTime(done * 10_000_000 / RATE as i64)?;
                s.SetSampleDuration(frames * 10_000_000 / RATE as i64)?;
                done += frames;
                w.WriteSample(i, &s)?;
            }
            w.Finalize()?;
        }
        Ok(())
    };
    go().map_err(|e| e.to_string())
}
unsafe fn reader(p: &Path) -> Result<IMFSourceReader> {
    MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
    MFCreateSourceReaderFromURL(&HSTRING::from(p), None)
}
/// Quantos segundos tem, sem ler tudo.
pub fn length(p: &Path) -> Option<f64> {
    unsafe {
        let v = reader(p).ok()?.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION).ok()?;
        u64::try_from(&v).ok().map(|n| n as f64 / 1e7)
    }
}
/// A altura do som do começo ao fim. `live` diz se ainda interessa.
pub fn wave(p: &Path, live: impl Fn() -> bool) -> Result<Vec<f32>> {
    unsafe {
        let r = reader(p)?;
        let first = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        r.SetCurrentMediaType(first, None, &t)?;
        let now = r.GetCurrentMediaType(first)?;
        let (ch, rate) = (now.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?.max(1) as usize, now.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?.max(8000));
        let mut out = vec![];
        let (mut top, mut n) = (0f32, 0usize);
        let each = rate as usize / BEAT * ch;
        while live() {
            let (mut flags, mut s) = (0, None);
            r.ReadSample(first, 0, None, Some(&mut flags), None, Some(&mut s))?;
            if let Some(s) = s {
                let b = s.ConvertToContiguousBuffer()?;
                let (mut p, mut len) = (std::ptr::null_mut(), 0);
                b.Lock(&mut p, None, Some(&mut len))?;
                for v in std::slice::from_raw_parts(p as *const i16, len as usize / 2) {
                    top = top.max((*v as f32 / 32768.0).abs());
                    n += 1;
                    if n == each {
                        out.push(top);
                        (top, n) = (0.0, 0);
                    }
                }
                b.Unlock()?;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        Ok(out)
    }
}
/// Resume em `n` barras.
pub fn bars(v: &[f32], n: usize) -> Vec<f32> {
    if v.is_empty() {
        return vec![0.0; n];
    }
    (0..n)
        .map(|i| {
            let a = i * v.len() / n;
            let b = ((i + 1) * v.len() / n).clamp(a + 1, v.len());
            v[a.min(v.len() - 1)..b].iter().fold(0.0, |a: f32, x| a.max(*x))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp(n: &str) -> PathBuf {
        std::env::temp_dir().join(format!("smooth-voice-{}-{n}", std::process::id()))
    }
    #[test]
    fn grava_converte_e_le() {
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        let (wav, m4a) = (temp("a.wav"), temp("a.m4a"));
        let mut w = Wav::new(&wav, 1).unwrap();
        // Um segundo baixo e dois altos.
        for (secs, loud) in [(1, 0.1f32), (2, 0.8)] {
            let v: Vec<i16> = (0..RATE * secs).map(|i| ((i as f32 * 0.06).sin() * loud * 32000.0) as i16).collect();
            w.put(&v).unwrap();
        }
        w.seal().unwrap();
        drop(w);
        to_m4a(&wav, &m4a).unwrap();
        let (a, b) = (std::fs::metadata(&wav).unwrap().len(), std::fs::metadata(&m4a).unwrap().len());
        assert!(b * 4 < a, "{a} {b}");
        assert!((length(&m4a).unwrap() - 3.0).abs() < 0.1);
        let v = wave(&m4a, || true).unwrap();
        assert!((58..=63).contains(&v.len()), "{}", v.len());
        assert!(v[10] < 0.2 && v[40] > 0.6, "{:?}", (v[10], v[40]));
        let _ = (std::fs::remove_file(wav), std::fs::remove_file(m4a));
    }
    #[test]
    fn o_som_do_computador_abre() {
        // Só abre e joga fora o que vier; nada é guardado, e o microfone não é tocado.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok((c, r, ch)) = open(&Source::Computer) else { return };
            c.Start().unwrap();
            std::thread::sleep(Duration::from_millis(80));
            let v = drain(&r, ch).unwrap();
            assert_eq!(v.len() % 2, 0);
            c.Stop().unwrap();
        }
    }
    #[test]
    fn resumo() {
        assert_eq!(bars(&[0.1, 0.5, 0.2, 0.9], 2), [0.5, 0.9]);
        assert_eq!(bars(&[0.3], 3), [0.3, 0.3, 0.3]);
    }
}
