//! O que o Windows faz: ler os vídeos, montar a prévia, tirar as miniaturas e escrever o final.
use crate::cut::{Cut, STILL};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use windows::core::*;
use windows::Foundation::*;
use windows::Media::Core::*;
use windows::Media::Editing::*;
use windows::Media::MediaProperties::*;
use windows::Media::Transcoding::TranscodeFailureReason;
use windows::Storage::StorageFile;
use windows_future::*;

pub const VIDEO: [&str; 12] = ["mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "mpg", "mpeg", "ts", "m2ts", "3gp"];
pub const SOUND: [&str; 7] = ["mp3", "m4a", "wav", "flac", "aac", "wma", "ogg"];
pub const PHOTO: [&str; 6] = ["jpg", "jpeg", "png", "bmp", "webp", "heic"];

pub fn is(p: &Path, all: &[&str]) -> bool {
    p.extension().is_some_and(|e| all.iter().any(|x| e.eq_ignore_ascii_case(x)))
}
pub fn ticks(s: f64) -> TimeSpan {
    TimeSpan { Duration: (s.max(0.0) * 1e7).round() as i64 }
}
pub fn secs(t: TimeSpan) -> f64 {
    t.Duration as f64 / 1e7
}
fn file(p: &Path) -> Result<StorageFile> {
    // O Windows só aceita aqui o caminho inteiro, com as barras dele.
    let p = std::path::absolute(p).unwrap_or_else(|_| p.into());
    StorageFile::GetFileFromPathAsync(&HSTRING::from(p.as_path()))?.join()
}

/// O Windows mede a velocidade pela média, que nunca dá redonda: vale a de costume mais perto.
fn steady(fps: f64) -> f64 {
    let near = [23.976, 25.0, 29.97, 30.0, 50.0, 59.94, 60.0].into_iter().min_by(|a, b| (a - fps).abs().total_cmp(&(b - fps).abs())).unwrap_or(30.0);
    if (near - fps).abs() < near * 0.03 {
        near
    } else if (1.0..=240.0).contains(&fps) {
        fps
    } else {
        30.0
    }
}
/// Um arquivo já aberto, de onde saem os pedaços.
#[derive(Clone)]
pub enum Source {
    Film {
        clip: MediaClip,
        secs: f64,
        /// Como se vê, já de pé.
        size: (u32, u32),
        fps: f64,
    },
    Sound { track: BackgroundAudioTrack, secs: f64 },
}
impl Source {
    pub fn secs(&self) -> f64 {
        match self {
            Source::Film { secs, .. } | Source::Sound { secs, .. } => *secs,
        }
    }
}
/// Abre um arquivo. Demora; nunca na janela.
pub fn open(p: &Path) -> Result<Source> {
    let f = file(p)?;
    if is(p, &SOUND) {
        let track = BackgroundAudioTrack::CreateFromFileAsync(&f)?.join()?;
        return Ok(Source::Sound { secs: secs(track.OriginalDuration()?), track });
    }
    if is(p, &PHOTO) {
        let q = f.Properties()?.GetImagePropertiesAsync()?.join()?;
        let clip = MediaClip::CreateFromImageFileAsync(&f, ticks(STILL))?.join()?;
        return Ok(Source::Film { clip, secs: STILL, size: (q.Width()?, q.Height()?), fps: 30.0 });
    }
    let clip = MediaClip::CreateFromFileAsync(&f)?.join()?;
    let v = clip.GetVideoEncodingProperties()?;
    // Vídeo de celular vem deitado, com um aviso de que é para virar; aqui as medidas já são de pé.
    let (w, h) = (v.Width()?, v.Height()?);
    let r = v.FrameRate()?;
    let fps = r.Numerator()? as f64 / r.Denominator()?.max(1) as f64;
    Ok(Source::Film { secs: secs(clip.OriginalDuration()?), clip, size: (w, h), fps: steady(fps) })
}

/// Monta tudo na ordem. Os arquivos que ainda não abriram ficam de fora.
pub fn build(c: &Cut, all: &HashMap<PathBuf, Source>) -> Result<MediaComposition> {
    let m = MediaComposition::new()?;
    let clips = m.Clips()?;
    for p in &c.pieces {
        let Some(Source::Film { clip, secs, .. }) = all.get(&p.path) else { continue };
        let q = clip.Clone()?;
        q.SetTrimTimeFromStart(ticks(p.from))?;
        q.SetTrimTimeFromEnd(ticks(secs - p.to))?;
        q.SetVolume(p.volume as f64)?;
        clips.Append(&q)?;
    }
    if let Some((s, Source::Sound { track, secs })) = c.music.as_ref().and_then(|s| Some((s, all.get(&s.path)?))) {
        let total = c.total();
        // Repete até o fim do vídeo e para junto com ele.
        let mut at = 0.0;
        while at < total && *secs > 0.5 {
            let t = track.Clone()?;
            t.SetDelay(ticks(at))?;
            t.SetVolume(s.volume as f64)?;
            if at + secs > total {
                t.SetTrimTimeFromEnd(ticks(at + secs - total))?;
            }
            m.BackgroundAudioTracks()?.Append(&t)?;
            at += secs;
        }
    }
    Ok(m)
}
/// O tamanho e a velocidade do vídeo: os do primeiro pedaço que for vídeo, ou os da primeira foto.
pub fn shape(c: &Cut, all: &HashMap<PathBuf, Source>) -> ((u32, u32), f64) {
    let of = |photo: bool| {
        c.pieces.iter().filter(|p| is(&p.path, &PHOTO) == photo).find_map(|p| match all.get(&p.path) {
            Some(Source::Film { size, fps, .. }) if size.0 > 0 && size.1 > 0 => Some((*size, *fps)),
            _ => None,
        })
    };
    let (s, f) = of(false).or_else(|| of(true)).unwrap_or(((1920, 1080), 30.0));
    // Foto de câmera é grande demais para um vídeo.
    (fit(s, 3840), f.min(60.0))
}
/// Reduz para o lado maior caber em `most`, sempre em números pares, como o formato pede.
pub fn fit((w, h): (u32, u32), most: u32) -> (u32, u32) {
    let k = (most as f64 / w.max(h) as f64).min(1.0);
    let n = |v: u32| (((v as f64 * k / 2.0).round() as u32) * 2).max(16);
    (n(w), n(h))
}
pub fn preview(m: &MediaComposition, size: (u32, u32)) -> Result<MediaSource> {
    let (w, h) = fit(size, 1280);
    MediaSource::CreateFromMediaStreamSource(&m.GeneratePreviewMediaStreamSource(w as i32, h as i32)?)
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Same,
    High,
    Medium,
    /// Leve, para mandar por mensagem.
    Small,
    Sound,
}
/// O que se acompanha de fora enquanto o vídeo é escrito.
#[derive(Default)]
pub struct Work {
    pub done: AtomicU32,
    pub stop: AtomicBool,
}
fn profile(kind: Kind, size: (u32, u32), fps: f64) -> Result<MediaEncodingProfile> {
    if kind == Kind::Sound {
        return MediaEncodingProfile::CreateM4a(AudioEncodingQuality::High);
    }
    let e = MediaEncodingProfile::CreateMp4(VideoEncodingQuality::HD1080p)?;
    let (long, bits) = match kind {
        Kind::High => (1920, 0.16),
        Kind::Medium => (1280, 0.15),
        Kind::Small => (854, 0.09),
        _ => (3840, 0.16),
    };
    let (w, h) = fit(size, long);
    let v = e.Video()?;
    v.SetWidth(w)?;
    v.SetHeight(h)?;
    // Cada ponto de cada quadro vale uma fração de bit; menos que meio milhão não fica bom em nada.
    v.SetBitrate(((w as f64 * h as f64 * fps * bits) as u32).clamp(500_000, 80_000_000))?;
    let r = v.FrameRate()?;
    r.SetNumerator((fps * 1000.0).round() as u32)?;
    r.SetDenominator(1000)?;
    Ok(e)
}
/// Escreve o vídeo em `to`. Primeiro num arquivo ao lado; o nome final só aparece quando está pronto.
/// Devolve `false` se mandaram parar.
pub fn render(c: &Cut, all: &HashMap<PathBuf, Source>, kind: Kind, to: &Path, w: &Arc<Work>) -> Result<bool> {
    let m = build(c, all)?;
    let (size, fps) = shape(c, all);
    let e = profile(kind, size, fps)?;
    let ext = to.extension().unwrap_or_default().to_string_lossy().to_string();
    let part = to.with_file_name(format!("{}.{:x}.{ext}", to.file_stem().unwrap_or_default().to_string_lossy(), std::process::id()));
    std::fs::File::create_new(&part)?;
    let run = || -> Result<bool> {
        let op = m.RenderToFileWithProfileAsync(&file(&part)?, MediaTrimmingPreference::Precise, &e)?;
        let w2 = w.clone();
        op.SetProgress(&AsyncOperationProgressHandler::new(move |op: Ref<IAsyncOperationWithProgress<TranscodeFailureReason, f64>>, v| {
            w2.done.store((*v * 10.0) as u32, Ordering::Relaxed);
            if w2.stop.load(Ordering::Relaxed) {
                op.ok()?.Cancel()?;
            }
            Ok(())
        }))?;
        let r = op.join();
        if w.stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        match r? {
            TranscodeFailureReason::None => Ok(true),
            _ => Err(Error::from_hresult(windows::Win32::Foundation::E_FAIL)),
        }
    };
    let r = run().and_then(|ok| {
        if ok {
            std::fs::rename(&part, to)?;
        }
        Ok(ok)
    });
    if !matches!(r, Ok(true)) {
        let _ = std::fs::remove_file(&part);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cut::{Music, Piece};
    use crate::eye::{self, Eye};
    use windows::UI::Color;
    fn piece(p: &Path, from: f64, to: f64, whole: f64) -> Piece {
        Piece { path: p.into(), from, to, whole, volume: 1.0 }
    }
    fn plain(to: &Path, r: u8, g: u8, b: u8, size: (u32, u32), s: f64) {
        let m = MediaComposition::new().unwrap();
        m.Clips().unwrap().Append(&MediaClip::CreateFromColor(Color { A: 255, R: r, G: g, B: b }, ticks(s)).unwrap()).unwrap();
        std::fs::File::create(to).unwrap();
        let r = m.RenderToFileWithProfileAsync(&file(to).unwrap(), MediaTrimmingPreference::Precise, &profile(Kind::Same, size, 30.0).unwrap()).unwrap().join().unwrap();
        assert_eq!(r, TranscodeFailureReason::None);
    }
    /// Um tom, escrito à mão num WAV.
    fn tone(to: &Path, s: u32) {
        let n = 44100 * s;
        let mut b = [b"RIFF".as_slice(), &(36 + n * 2).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes(), &[1, 0, 1, 0], &44100u32.to_le_bytes(), &88200u32.to_le_bytes(), &[2, 0, 16, 0], b"data", &(n * 2).to_le_bytes()].concat();
        b.extend((0..n).flat_map(|i| (((i as f32 * 0.06).sin() * 9000.0) as i16).to_le_bytes()));
        std::fs::write(to, b).unwrap();
    }
    fn color(p: &Path, at: f64) -> [u8; 3] {
        let f = Eye::open(p, 60).unwrap().frame(at, 60).unwrap();
        let i = ((f.h / 2 * f.w + f.w / 2) * 4) as usize;
        let c = &f.px[i..i + 3];
        [c[2], c[1], c[0]]
    }
    #[test]
    fn corta_junta_e_exporta() {
        eye::start();
        let d = std::env::temp_dir().join(format!("smooth-clip-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (a, b, s, out) = (d.join("a.mp4"), d.join("b.mp4"), d.join("s.wav"), d.join("final ção.mp4"));
        plain(&a, 220, 30, 30, (640, 360), 3.0);
        plain(&b, 30, 30, 220, (320, 320), 2.0);
        tone(&s, 1);
        let all: HashMap<_, _> = [&a, &b, &s].map(|p| (p.clone(), open(p).unwrap())).into();
        assert!((all[&a].secs() - 3.0).abs() < 0.1 && (all[&s].secs() - 1.0).abs() < 0.1);
        let mut c = Cut { pieces: vec![piece(&a, 1.0, 2.5, all[&a].secs()), piece(&b, 0.0, 1.0, all[&b].secs())], music: Some(Music { path: s.clone(), whole: 1.0, volume: 0.5 }) };
        assert_eq!(shape(&c, &all), ((640, 360), 30.0));
        // A prévia mede o mesmo que a conta, mesmo com a música se repetindo.
        let m = build(&c, &all).unwrap();
        assert!((secs(m.Duration().unwrap()) - c.total()).abs() < 0.05, "{:?}", m.Duration());
        assert_eq!(m.BackgroundAudioTracks().unwrap().Size().unwrap(), 3);
        preview(&m, (640, 360)).unwrap();
        let w = Arc::new(Work::default());
        assert!(render(&c, &all, Kind::Same, &out, &w).unwrap());
        let r = open(&out).unwrap();
        assert!((r.secs() - 2.5).abs() < 0.15, "{}", r.secs());
        let (x, y) = (color(&out, 0.0), color(&out, 2.4));
        assert!(x[0] > 180 && x[2] < 90, "{x:?}");
        assert!(y[2] > 180 && y[0] < 90, "{y:?}");
        // Só o som.
        let song = d.join("som.m4a");
        assert!(render(&c, &all, Kind::Sound, &song, &w).unwrap());
        assert!((open(&song).unwrap().secs() - 2.5).abs() < 0.2);
        // Parar no meio não deixa nada, nem mexe no que já existia com aquele nome.
        w.stop.store(true, Ordering::Relaxed);
        c.pieces = vec![piece(&a, 0.0, 3.0, 3.0); 30];
        let was = std::fs::metadata(&out).unwrap().len();
        assert!(!render(&c, &all, Kind::Same, &out, &w).unwrap());
        assert_eq!(std::fs::metadata(&out).unwrap().len(), was);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 5);
        assert!(open(&d.join("nada.mp4")).is_err());
        std::fs::write(d.join("ruim.mp4"), b"isto nao e um video").unwrap();
        assert!(open(&d.join("ruim.mp4")).is_err());
        drop((all, r));
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn medidas() {
        assert_eq!((fit((1921, 1081), 9999), fit((4000, 3000), 1920), fit((100, 3), 1920)), ((1922, 1082), (1920, 1440), (100, 16)));
    }
}
