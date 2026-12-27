//! Salvar a leitura num arquivo de som. O arquivo só aparece com o nome dele quando está inteiro.
use crate::reader::{gap, loud};
use crate::text::Phrase;
use crate::voice::{enter, Clip, How, Speaker};
use smooth_base::tr;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::core::*;
use windows::Win32::Media::MediaFoundation::*;

pub fn header(hz: u32, frames: u64) -> Vec<u8> {
    let n = (frames * 2).min(u32::MAX as u64 - 36) as u32;
    let mut w = b"RIFF".to_vec();
    w.extend((36 + n).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(hz.to_le_bytes());
    w.extend((hz * 2).to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend(n.to_le_bytes());
    w
}

#[derive(Default)]
pub struct Shared {
    pub stop: AtomicBool,
    /// Frases prontas.
    pub done: AtomicU32,
}
/// O que se quer salvar, e como.
pub struct Order {
    pub phrases: Vec<Phrase>,
    pub how: How,
    pub volume: f32,
    pub to: PathBuf,
}
/// `Ok(false)`: cancelado.
pub type Done = std::result::Result<bool, String>;

/// Os arquivos provisórios somem de qualquer jeito, menos quando viram o definitivo.
struct Draft(PathBuf);
impl Drop for Draft {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn draft(to: &Path, ext: &str) -> Draft {
    let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Draft(to.with_file_name(format!("~{name}-{}.{ext}", std::process::id())))
}

/// `tell` é chamada a cada frase pronta.
pub fn run(o: &Order, s: &Shared, tell: impl Fn()) -> Done {
    enter();
    let mut voice = Speaker::new().map_err(|e| e.message())?;
    write(o, s, |t| {
        tell();
        voice.say(t, &o.how).map_err(|e| e.message())
    })
}
pub fn write(o: &Order, s: &Shared, mut say: impl FnMut(&str) -> std::result::Result<Clip, String>) -> Done {
    let disk = |e: std::io::Error| tr!("O disco não deixou gravar: {}", e);
    let wav = draft(&o.to, "wav");
    let mut f = File::create(&wav.0).map_err(disk)?;
    f.write_all(&header(16_000, 0)).map_err(disk)?;
    let (mut hz, mut frames) = (0, 0u64);
    for p in &o.phrases {
        if s.stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let c = say(&p.text)?;
        hz = if hz == 0 { c.hz } else { hz };
        let mut pcm = loud(&c.pcm, o.volume);
        pcm.resize(pcm.len() + (gap(p.rest, o.how.rate) * c.hz as f64) as usize, 0);
        frames += pcm.len() as u64;
        f.write_all(&pcm.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()).map_err(disk)?;
        s.done.fetch_add(1, Ordering::Relaxed);
    }
    f.seek(SeekFrom::Start(0)).map_err(disk)?;
    f.write_all(&header(hz, frames)).map_err(disk)?;
    f.sync_all().map_err(disk)?;
    drop(f);
    let m4a = o.to.extension().is_some_and(|e| e.eq_ignore_ascii_case("m4a"));
    let last = if m4a {
        let d = draft(&o.to, "m4a");
        match to_m4a(&wav.0, &d.0, &s.stop) {
            Ok(true) => d,
            r => return r,
        }
    } else {
        wav
    };
    std::fs::rename(&last.0, &o.to).map_err(disk)?;
    Ok(true)
}

unsafe fn kind(sub: &GUID, hz: u32) -> Result<IMFMediaType> {
    let t = MFCreateMediaType()?;
    t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
    t.SetGUID(&MF_MT_SUBTYPE, sub)?;
    t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
    t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, hz)?;
    t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 1)?;
    Ok(t)
}
/// O AAC só aceita 44,1 e 48 kHz. As vozes usam um divisor de um deles, e basta repetir ligando os
/// pontos.
fn raise(hz: u32) -> (u32, u32) {
    [48_000, 44_100].into_iter().find(|t| t % hz.max(1) == 0).map_or((hz, 1), |t| (t, t / hz.max(1)))
}
fn to_m4a(wav: &Path, to: &Path, stop: &AtomicBool) -> Done {
    let go = || -> std::result::Result<bool, Box<dyn std::error::Error>> {
        let mut f = File::open(wav)?;
        let mut h = [0u8; 44];
        f.read_exact(&mut h)?;
        let from = u32::from_le_bytes([h[24], h[25], h[26], h[27]]);
        let (hz, times) = raise(from);
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let w = MFCreateSinkWriterFromURL(&HSTRING::from(to), None, None)?;
            let out = kind(&MFAudioFormat_AAC, hz)?;
            out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 12_000)?;
            let i = w.AddStream(&out)?;
            let pcm = kind(&MFAudioFormat_PCM, hz)?;
            pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2)?;
            pcm.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, hz * 2)?;
            w.SetInputMediaType(i, &pcm, None)?;
            w.BeginWriting()?;
            let (mut done, mut last) = (0i64, 0i32);
            loop {
                if stop.load(Ordering::Relaxed) {
                    return Ok(false);
                }
                let mut b = vec![];
                (&mut f).take(from as u64 * 2).read_to_end(&mut b)?;
                if b.len() < 2 {
                    break;
                }
                let mut v: Vec<i16> = Vec::with_capacity(b.len() / 2 * times as usize);
                for c in b.chunks_exact(2) {
                    let x = i16::from_le_bytes([c[0], c[1]]) as i32;
                    v.extend((1..=times as i32).map(|k| (last + (x - last) * k / times as i32) as i16));
                    last = x;
                }
                let n = v.len() * 2;
                let m = MFCreateMemoryBuffer(n as u32)?;
                let mut p = std::ptr::null_mut();
                m.Lock(&mut p, None, None)?;
                std::ptr::copy_nonoverlapping(v.as_ptr() as *const u8, p, n);
                m.Unlock()?;
                m.SetCurrentLength(n as u32)?;
                let s = MFCreateSample()?;
                s.AddBuffer(&m)?;
                s.SetSampleTime(done * 10_000_000 / hz as i64)?;
                s.SetSampleDuration(v.len() as i64 * 10_000_000 / hz as i64)?;
                done += v.len() as i64;
                w.WriteSample(i, &s)?;
            }
            w.Finalize()?;
        }
        Ok(true)
    };
    go().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::split;
    use crate::voice::unwrap;
    fn place(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-speak-teste-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn order(to: PathBuf) -> Order {
        Order { phrases: split("Uma frase. Outra frase.\n\nFim."), how: How { voice: String::new(), rate: 1.0, pitch: 1.0 }, volume: 1.0, to }
    }
    fn tone(t: &str) -> Clip {
        Clip { hz: 16_000, pcm: (0..t.chars().count() * 1600).map(|i| ((i as f32 * 0.17).sin() * 9000.0) as i16).collect(), marks: vec![] }
    }
    const ALL: f64 = (10 + 12 + 4) as f64 * 0.1 + 0.28 + 0.6 + 0.6;
    #[test]
    fn wav_com_cabecalho_e_duracao_certos() {
        let d = place("wav");
        let o = order(d.join("leitura.wav"));
        std::fs::write(&o.to, b"o de antes").unwrap();
        let s = Shared::default();
        assert_eq!(write(&o, &s, |t| Ok(tone(t))), Ok(true));
        let b = std::fs::read(&o.to).unwrap();
        assert_eq!((u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize, u32::from_le_bytes(b[40..44].try_into().unwrap()) as usize), (b.len() - 8, b.len() - 44));
        assert_eq!((u32::from_le_bytes(b[24..28].try_into().unwrap()), u32::from_le_bytes(b[28..32].try_into().unwrap())), (16_000, 32_000));
        let (hz, pcm) = unwrap(&b).unwrap();
        assert!((pcm.len() as f64 / hz as f64 - ALL).abs() < 0.001);
        assert_eq!(s.done.load(Ordering::Relaxed), 3);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn cancelar_ou_falhar_nao_deixa_metade() {
        let d = place("meio");
        let o = order(d.join("leitura.m4a"));
        let s = Shared::default();
        let r = write(&o, &s, |t| {
            s.stop.store(true, Ordering::Relaxed);
            Ok(tone(t))
        });
        assert_eq!((r, std::fs::read_dir(&d).unwrap().count()), (Ok(false), 0));
        std::fs::write(&o.to, b"o de antes").unwrap();
        assert!(write(&o, &Shared::default(), |_| Err("x".into())).is_err());
        assert_eq!(std::fs::read(&o.to).unwrap(), b"o de antes");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn m4a_com_a_duracao_certa() {
        enter();
        assert_eq!((raise(16_000), raise(22_050), raise(24_000), raise(48_000)), ((48_000, 3), (44_100, 2), (48_000, 2), (48_000, 1)));
        let d = place("m4a");
        let o = order(d.join("leitura.m4a"));
        assert_eq!(write(&o, &Shared::default(), |t| Ok(tone(t))), Ok(true));
        let secs = unsafe {
            let r = MFCreateSourceReaderFromURL(&HSTRING::from(o.to.as_path()), None).unwrap();
            let v = r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION).unwrap();
            u64::try_from(&v).unwrap() as f64 / 1e7
        };
        assert!((secs - ALL).abs() < 0.12, "{secs} {ALL}");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(d);
    }
}
