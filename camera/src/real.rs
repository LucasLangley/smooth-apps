//! A câmera de verdade, pelo Windows. Só a versão final chega aqui: veja `eye::PRETEND`.
use crate::eye::{Eye, Fault, Knobs};
use crate::sums::{sizes, Mode};
use smooth_base::pic::Image;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Devices::Enumeration::{DeviceClass, DeviceInformation};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Capture::Frames::*;
use windows::Media::Capture::*;
use windows::Media::Devices::MediaDeviceControl;
use windows::Media::MediaProperties::*;
use windows::Storage::Streams::{Buffer, IBuffer, InMemoryRandomAccessStream, InputStreamOptions};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::WinRT::IBufferByteAccess;

/// Quanto esperar por uma imagem antes de dizer que a câmera parou.
const PATIENCE: Duration = Duration::from_secs(8);

pub fn list() -> Vec<(String, String)> {
    let go = || -> Result<Vec<(String, String)>> {
        let all = DeviceInformation::FindAllAsyncDeviceClass(DeviceClass::VideoCapture)?.join()?;
        let mut v = vec![];
        for d in all {
            if d.IsEnabled().unwrap_or(true) {
                v.push((d.Id()?.to_string(), d.Name()?.to_string()));
            }
        }
        Ok(v)
    };
    go().unwrap_or_default()
}
/// O que o código do Windows quer dizer para quem usa.
fn fault(code: u32, text: String) -> Fault {
    match code {
        0x80070005 => Fault::Blocked,
        // Não começou a mandar imagem, outro programa tomou, arquivo em uso, recurso em uso.
        0xC00D3704 | 0xC00D3EA3 | 0x80070020 | 0x800700AA | 0xA00F4243 => Fault::Busy,
        // Saiu do computador, não há nenhuma, não está ligada, não foi achada.
        0xC00D3EA2 | 0xC00DABE0 | 0x8007048F | 0x80070490 | 0x80070002 => Fault::Gone,
        _ => Fault::Other(text),
    }
}
impl From<Error> for Fault {
    fn from(e: Error) -> Fault {
        fault(e.code().0 as u32, e.message())
    }
}

pub struct Real {
    cap: MediaCapture,
    src: MediaFrameSource,
    stream: MediaStreamType,
    formats: Vec<MediaFrameFormat>,
    modes: Vec<Mode>,
    at: usize,
    reader: Option<MediaFrameReader>,
    arrived: Option<Receiver<()>>,
    /// O código do último erro que o Windows avisou.
    bad: Arc<AtomicU32>,
    last: Instant,
    buf: Option<Buffer>,
}
fn modes_of(f: &[MediaFrameFormat]) -> Vec<Mode> {
    let one = |(at, f): (usize, &MediaFrameFormat)| -> Result<Mode> {
        let sub = f.Subtype()?.to_string().to_uppercase();
        // Estes já vêm como filme pronto, sem quadros soltos.
        if ["H264", "H265", "HEVC", "H264ES", "HEVCES"].contains(&sub.as_str()) {
            return Err(Error::empty());
        }
        let (v, r) = (f.VideoFormat()?, f.FrameRate()?);
        Ok(Mode { w: v.Width()?, h: v.Height()?, fps: r.Numerator()? as f32 / r.Denominator()?.max(1) as f32, at })
    };
    sizes(&f.iter().enumerate().filter_map(|f| one(f).ok()).collect::<Vec<_>>())
}
impl Real {
    pub fn open(id: &str) -> std::result::Result<Real, Fault> {
        let s = MediaCaptureInitializationSettings::new()?;
        s.SetVideoDeviceId(&HSTRING::from(id))?;
        // O som é gravado à parte; assim um microfone bloqueado não impede a imagem.
        s.SetStreamingCaptureMode(StreamingCaptureMode::Video)?;
        s.SetSharingMode(MediaCaptureSharingMode::ExclusiveControl)?;
        s.SetMemoryPreference(MediaCaptureMemoryPreference::Cpu)?;
        let cap = MediaCapture::new()?;
        let bad = Arc::new(AtomicU32::new(0));
        let b = bad.clone();
        cap.Failed(&MediaCaptureFailedEventHandler::new(move |_, a| {
            b.store(a.as_ref().and_then(|a| a.Code().ok()).unwrap_or(E_FAIL.0 as u32), Relaxed);
            Ok(())
        }))?;
        let made = cap.InitializeWithSettingsAsync(&s).and_then(|a| a.join()).and_then(|_| pick(&cap));
        let (src, stream, formats, modes) = match made {
            Ok(v) => v,
            Err(e) => {
                let _ = cap.Close();
                return Err(e.into());
            }
        };
        Ok(Real { cap, src, stream, formats, modes, at: 0, reader: None, arrived: None, bad, last: Instant::now(), buf: None })
    }
    fn halt(&mut self) {
        self.arrived = None;
        if let Some(r) = self.reader.take() {
            let _ = r.StopAsync().and_then(|a| a.join());
            let _ = r.Close();
        }
    }
    fn begin(&mut self) -> std::result::Result<(), Fault> {
        let r = self.cap.CreateFrameReaderWithSubtypeAsync(&self.src, &MediaEncodingSubtypes::Bgra8()?)?.join()?;
        r.SetAcquisitionMode(MediaFrameReaderAcquisitionMode::Realtime)?;
        let (tx, rx) = channel();
        r.FrameArrived(&TypedEventHandler::new(move |_, _| {
            let _ = tx.send(());
            Ok(())
        }))?;
        let how = r.StartAsync()?.join()?;
        (self.arrived, self.last) = (Some(rx), Instant::now());
        self.reader = Some(r);
        match how {
            MediaFrameReaderStartStatus::Success => Ok(()),
            MediaFrameReaderStartStatus::DeviceNotAvailable => Err(Fault::Gone),
            MediaFrameReaderStartStatus::ExclusiveControlNotAvailable => Err(Fault::Busy),
            _ => Err(Fault::Quiet),
        }
    }
    fn pixels(&mut self, b: &SoftwareBitmap) -> Result<Image> {
        let other;
        let b = if b.BitmapPixelFormat()? == BitmapPixelFormat::Bgra8 {
            b
        } else {
            other = SoftwareBitmap::ConvertWithAlpha(b, BitmapPixelFormat::Bgra8, BitmapAlphaMode::Ignore)?;
            &other
        };
        let (w, h) = (b.PixelWidth()? as u32, b.PixelHeight()? as u32);
        let n = w * h * 4;
        if self.buf.as_ref().is_none_or(|b| b.Capacity().ok() != Some(n)) {
            self.buf = Some(Buffer::Create(n)?);
        }
        let buf = self.buf.as_ref().ok_or_else(Error::empty)?;
        b.CopyToBuffer(buf)?;
        Ok(Image { w, h, px: bytes(&buf.cast()?)? })
    }
    /// Um retrato pela saída de fotos da câmera, quando ela tem uma separada.
    fn still(&self) -> Result<Image> {
        let dev = self.cap.VideoDeviceController()?;
        let size = |p: &IMediaEncodingProperties| -> u64 {
            let i = p.cast::<ImageEncodingProperties>().and_then(|i| Ok(i.Width()? as u64 * i.Height()? as u64));
            i.or_else(|_| p.cast::<VideoEncodingProperties>().and_then(|v| Ok(v.Width()? as u64 * v.Height()? as u64))).unwrap_or(0)
        };
        let best = dev.GetAvailableMediaStreamProperties(MediaStreamType::Photo)?.into_iter().max_by_key(size).ok_or_else(Error::empty)?;
        // O vídeo desta câmera chega a mais: melhor tirar dele.
        if size(&best) < self.modes.first().map_or(0, |m| m.area()) {
            return Err(Error::empty());
        }
        dev.SetMediaStreamPropertiesAsync(MediaStreamType::Photo, &best)?.join()?;
        let s = InMemoryRandomAccessStream::new()?;
        self.cap.CapturePhotoToStreamAsync(&ImageEncodingProperties::CreateJpeg()?, &s)?.join()?;
        s.Seek(0)?;
        let n = s.Size()? as u32;
        let b = s.ReadAsync(&Buffer::Create(n)?, n, InputStreamOptions::None)?.join()?;
        Image::read(&bytes(&b)?)
    }
    /// O próximo quadro que chegar com este tamanho, depois de `calm` para a luz se acertar.
    fn next(&mut self, size: Option<(u32, u32)>, calm: Duration) -> std::result::Result<Option<Image>, Fault> {
        let (begun, mut last) = (Instant::now(), None);
        while begun.elapsed() < Duration::from_secs(5) {
            if let Some(i) = self.frame()? {
                if size.is_none_or(|s| s == (i.w, i.h)) {
                    last = Some(i);
                }
            }
            if last.is_some() && begun.elapsed() >= calm {
                break;
            }
        }
        Ok(last)
    }
}
fn bytes(b: &IBuffer) -> Result<Vec<u8>> {
    unsafe {
        let p = b.cast::<IBufferByteAccess>()?.Buffer()?;
        Ok(std::slice::from_raw_parts(p, b.Length()? as usize).to_vec())
    }
}
type Source = (MediaFrameSource, MediaStreamType, Vec<MediaFrameFormat>, Vec<Mode>);
/// A saída em cores que chega ao maior tamanho; empatando, a de ver ao vivo.
fn pick(cap: &MediaCapture) -> Result<Source> {
    let mut best: Option<Source> = None;
    for kv in cap.FrameSources()? {
        let s = kv.Value()?;
        let info = s.Info()?;
        let stream = info.MediaStreamType()?;
        if info.SourceKind()? != MediaFrameSourceKind::Color || ![MediaStreamType::VideoPreview, MediaStreamType::VideoRecord].contains(&stream) {
            continue;
        }
        let formats: Vec<_> = s.SupportedFormats()?.into_iter().collect();
        let modes = modes_of(&formats);
        let Some(top) = modes.first().map(|m| m.area()) else { continue };
        let was = best.as_ref().map_or(0, |b| b.3[0].area());
        if top > was || (top == was && stream == MediaStreamType::VideoPreview) {
            best = Some((s, stream, formats, modes));
        }
    }
    best.ok_or_else(|| Error::from(HRESULT(0xC00DABE0_u32 as i32)))
}
impl Eye for Real {
    fn modes(&self) -> &[Mode] {
        &self.modes
    }
    fn choose(&mut self, i: usize) -> std::result::Result<(), Fault> {
        self.halt();
        let m = self.modes.get(i).ok_or(Fault::Quiet)?;
        self.src.SetFormatAsync(&self.formats[m.at])?.join()?;
        self.at = i;
        self.begin()
    }
    fn frame(&mut self) -> std::result::Result<Option<Image>, Fault> {
        if let Some(a) = &self.arrived {
            let _ = a.recv_timeout(Duration::from_millis(100));
            while a.try_recv().is_ok() {}
        } else {
            // Não conseguiu voltar ao tamanho de antes: espera a paciência acabar sem girar em falso.
            std::thread::sleep(Duration::from_millis(100));
        }
        let bad = self.bad.load(Relaxed);
        if bad != 0 {
            return Err(fault(bad, HRESULT(bad as i32).message()));
        }
        // Sem quadro novo o Windows devolve vazio, que aqui chega como erro.
        let got = self.reader.as_ref().and_then(|r| r.TryAcquireLatestFrame().ok()).and_then(|f| {
            let b = f.VideoMediaFrame().and_then(|v| v.SoftwareBitmap());
            let i = b.ok().and_then(|b| { let i = self.pixels(&b).ok(); let _ = b.Close(); i });
            let _ = f.Close();
            i
        });
        if got.is_some() {
            self.last = Instant::now();
        } else if self.last.elapsed() > PATIENCE {
            return Err(Fault::Quiet);
        }
        Ok(got)
    }
    fn photo(&mut self) -> std::result::Result<Image, Fault> {
        type C = VideoDeviceCharacteristic;
        let apart = match self.cap.MediaCaptureSettings().and_then(|s| s.VideoDeviceCharacteristic()) {
            Ok(C::AllStreamsIndependent | C::PreviewRecordStreamsIdentical) => true,
            Ok(C::RecordPhotoStreamsIdentical) => self.stream == MediaStreamType::VideoPreview,
            Ok(C::PreviewPhotoStreamsIdentical) => self.stream == MediaStreamType::VideoRecord,
            _ => false,
        };
        if apart {
            if let Ok(i) = self.still() {
                return Ok(i);
            }
        }
        // Uma saída só: passa por um instante para o maior tamanho e volta.
        let (was, top) = (self.at, self.modes[0]);
        if was != 0 && top.area() > self.modes[was].area() {
            let got = self.choose(0).and_then(|_| self.next(Some((top.w, top.h)), Duration::from_millis(500)));
            self.choose(was)?;
            if let Ok(Some(i)) = got {
                return Ok(i);
            }
        }
        self.next(None, Duration::ZERO)?.ok_or(Fault::Quiet)
    }
    fn knobs(&self) -> Knobs {
        [0, 1].map(|i| {
            let c = self.knob(i).ok()?;
            let (min, max) = reach(&c)?;
            let mut v = 0.0;
            c.TryGetValue(&mut v).ok()?.then(|| ((v - min) / (max - min)).clamp(0.0, 1.0) as f32)
        })
    }
    fn turn(&mut self, which: usize, v: f32) {
        let go = || -> Result<()> {
            let c = self.knob(which)?;
            let (min, max) = reach(&c).ok_or_else(Error::empty)?;
            let step = c.Capabilities()?.Step()?.max(1e-6);
            c.TrySetValue((min + (((max - min) * v as f64) / step).round() * step).clamp(min, max)).map(|_| ())
        };
        let _ = go();
    }
    fn plain(&mut self) {
        for i in 0..2 {
            let _ = self.knob(i).and_then(|c| c.TrySetValue(c.Capabilities()?.Default()?));
        }
    }
}
impl Real {
    fn knob(&self, which: usize) -> Result<MediaDeviceControl> {
        let d = self.cap.VideoDeviceController()?;
        if which == 0 { d.Brightness() } else { d.Contrast() }
    }
}
fn reach(c: &MediaDeviceControl) -> Option<(f64, f64)> {
    let k = c.Capabilities().ok().filter(|k| k.Supported().unwrap_or(false))?;
    let (min, max) = (k.Min().ok()?, k.Max().ok()?);
    (max > min).then_some((min, max))
}
impl Drop for Real {
    /// É isto que apaga a luz.
    fn drop(&mut self) {
        self.halt();
        let _ = self.cap.Close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn o_que_cada_erro_quer_dizer() {
        let f = |c| fault(c, "x".into());
        assert_eq!([f(0x80070005), f(0xC00D3704), f(0xC00D3EA3), f(0xC00D3EA2)], [Fault::Blocked, Fault::Busy, Fault::Busy, Fault::Gone]);
        assert_eq!(f(0x80004005), Fault::Other("x".into()));
    }
}
