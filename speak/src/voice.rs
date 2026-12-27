//! As vozes do Windows (Windows.Media.SpeechSynthesis): quais há, e um texto virando som na memória.
//! Nada toca aqui.
#![allow(non_snake_case, clippy::missing_safety_doc)]
use std::ffi::c_void;
use std::time::Duration;
use windows::core::*;
use windows::Media::Core::{ITimedMetadataTrackProvider, SpeechCue};
use windows::Storage::Streams::{DataReader, IRandomAccessStream};
use windows::Win32::Foundation::{E_ABORT, E_FAIL, E_UNEXPECTED};
use windows::Win32::System::WinRT::{RoActivateInstance, RoGetActivationFactory, RoInitialize, RO_INIT_MULTITHREADED};

// O projeto não liga esta parte do crate `windows`, então as poucas chamadas usadas estão aqui, na
// ordem em que o Windows as publica. As três primeiras de cada uma são de IInspectable.
type Out = *mut *mut c_void;
#[interface("7d526ecc-7533-4c3f-85be-888c2baeebdc")]
unsafe trait IVoices: IUnknown {
    fn I0(&self) -> HRESULT;
    fn I1(&self) -> HRESULT;
    fn I2(&self) -> HRESULT;
    fn AllVoices(&self, o: Out) -> HRESULT;
}
#[interface("ce9f7c76-97f4-4ced-ad68-d51c458e45c6")]
unsafe trait ISynth: IUnknown {
    fn I0(&self) -> HRESULT;
    fn I1(&self) -> HRESULT;
    fn I2(&self) -> HRESULT;
    fn TextToStream(&self, text: *mut c_void, o: Out) -> HRESULT;
    fn SsmlToStream(&self, text: *mut c_void, o: Out) -> HRESULT;
    fn SetVoice(&self, v: *mut c_void) -> HRESULT;
}
#[interface("a7c5ecb2-4339-4d6a-bbf8-c7a4f1544c2e")]
unsafe trait ISynth2: IUnknown {
    fn I0(&self) -> HRESULT;
    fn I1(&self) -> HRESULT;
    fn I2(&self) -> HRESULT;
    fn Options(&self, o: Out) -> HRESULT;
}
#[interface("a0e23871-cc3d-43c9-91b1-ee185324d83d")]
unsafe trait IOptions: IUnknown {
    fn I0(&self) -> HRESULT;
    fn I1(&self) -> HRESULT;
    fn I2(&self) -> HRESULT;
    fn Word(&self, o: *mut bool) -> HRESULT;
    fn SetWord(&self, on: bool) -> HRESULT;
}
#[interface("1cbef60e-119c-4bed-b118-d250c3a25793")]
unsafe trait IOptions2: IUnknown {
    fn I0(&self) -> HRESULT;
    fn I1(&self) -> HRESULT;
    fn I2(&self) -> HRESULT;
    fn Volume(&self, o: *mut f64) -> HRESULT;
    fn SetVolume(&self, v: f64) -> HRESULT;
    fn Rate(&self, o: *mut f64) -> HRESULT;
    fn SetRate(&self, v: f64) -> HRESULT;
    fn Pitch(&self, o: *mut f64) -> HRESULT;
    fn SetPitch(&self, v: f64) -> HRESULT;
}
#[interface("b127d6a4-1291-4604-aa9c-83134083352c")]
unsafe trait IVoice: IUnknown {
    fn I0(&self) -> HRESULT;
    fn I1(&self) -> HRESULT;
    fn I2(&self) -> HRESULT;
    fn Name(&self, o: Out) -> HRESULT;
    fn Id(&self, o: Out) -> HRESULT;
    fn Language(&self, o: Out) -> HRESULT;
}
#[interface("00000036-0000-0000-c000-000000000046")]
unsafe trait IAsync: IUnknown {
    fn I0(&self) -> HRESULT;
    fn I1(&self) -> HRESULT;
    fn I2(&self) -> HRESULT;
    fn Id(&self, o: *mut u32) -> HRESULT;
    fn Status(&self, o: *mut i32) -> HRESULT;
    fn Error(&self, o: *mut HRESULT) -> HRESULT;
}
// Estas duas são genéricas: o código delas depende do que levam, e nunca é preciso perguntar por
// ele, porque o ponteiro que chega já é o certo.
#[interface("00000000-0000-0000-0000-000000000001")]
unsafe trait IStreamOp: IUnknown {
    fn I0(&self) -> HRESULT;
    fn I1(&self) -> HRESULT;
    fn I2(&self) -> HRESULT;
    fn SetCompleted(&self, h: *mut c_void) -> HRESULT;
    fn Completed(&self, o: Out) -> HRESULT;
    fn GetResults(&self, o: Out) -> HRESULT;
}
#[interface("00000000-0000-0000-0000-000000000002")]
unsafe trait IVoiceList: IUnknown {
    fn I0(&self) -> HRESULT;
    fn I1(&self) -> HRESULT;
    fn I2(&self) -> HRESULT;
    fn GetAt(&self, i: u32, o: Out) -> HRESULT;
    fn Size(&self, o: *mut u32) -> HRESULT;
}
/// O objeto que uma chamada devolve.
unsafe fn object<T: Interface>(f: impl FnOnce(Out) -> HRESULT) -> Result<T> {
    let mut p = std::ptr::null_mut();
    f(&mut p).ok()?;
    if p.is_null() { Err(E_UNEXPECTED.into()) } else { Ok(T::from_raw(p)) }
}
unsafe fn string(f: impl FnOnce(Out) -> HRESULT) -> Result<String> {
    let mut p = std::ptr::null_mut();
    f(&mut p).ok()?;
    Ok(std::mem::transmute::<*mut c_void, HSTRING>(p).to_string())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Voice {
    pub id: String,
    pub name: String,
    /// "pt-BR"
    pub lang: String,
}
/// A thread que usa as vozes chama isto antes.
pub fn enter() {
    let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
}
fn each() -> Result<Vec<(IVoice, Voice)>> {
    unsafe {
        let f: IVoices = RoGetActivationFactory(&HSTRING::from("Windows.Media.SpeechSynthesis.SpeechSynthesizer"))?;
        let list: IVoiceList = object(|o| f.AllVoices(o))?;
        let mut n = 0;
        list.Size(&mut n).ok()?;
        (0..n)
            .map(|i| {
                let v: IVoice = object(|o| list.GetAt(i, o))?;
                let name = string(|o| v.Name(o))?;
                let one = Voice { id: string(|o| v.Id(o))?, name: name.trim_start_matches("Microsoft ").into(), lang: string(|o| v.Language(o))? };
                Ok((v, one))
            })
            .collect()
    }
}
pub fn all() -> Vec<Voice> {
    each().unwrap_or_default().into_iter().map(|v| v.1).collect()
}
/// A voz escolhida; sem uma, a da língua do texto; e, se não houver, a do Windows em `home`.
pub fn choose<'a>(all: &'a [Voice], id: &str, tongue: Option<&str>, home: &str) -> Option<&'a Voice> {
    let base = |l: &str| l.split('-').next().unwrap_or("").to_lowercase();
    let by = |l: &str| {
        // Da mesma língua, antes a do país da pessoa.
        let same = |v: &&Voice| base(&v.lang) == base(l);
        all.iter().filter(same).find(|v| v.lang.eq_ignore_ascii_case(home)).or_else(|| all.iter().find(same))
    };
    all.iter().find(|v| v.id == id).or_else(|| tongue.and_then(by)).or_else(|| by(home)).or(all.first())
}

/// Como a voz fala. O volume não entra: ele é aplicado na hora de tocar.
#[derive(Clone, Debug, PartialEq)]
pub struct How {
    pub voice: String,
    pub rate: f64,
    pub pitch: f64,
}
/// Onde uma palavra começa no som, em amostras, e no texto, em letras.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub at: usize,
    pub from: usize,
    pub to: usize,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub hz: u32,
    pub pcm: Vec<i16>,
    pub marks: Vec<Mark>,
}
impl Clip {
    /// Tira o silêncio das pontas: a pausa entre as frases é por nossa conta, sempre igual.
    pub fn trim(mut self) -> Clip {
        let loud = |v: &i16| v.unsigned_abs() > 90;
        let keep = self.hz as usize / 40;
        let Some(a) = self.pcm.iter().position(loud) else { return self };
        let b = self.pcm.iter().rposition(loud).unwrap_or(a);
        let (a, b) = (a.saturating_sub(keep), (b + keep).min(self.pcm.len()));
        self.pcm.truncate(b);
        self.pcm.drain(..a);
        self.marks.iter_mut().for_each(|m| m.at = m.at.saturating_sub(a).min(self.pcm.len()));
        self
    }
}
/// O som de dentro de um WAV de 16 bits; com dois canais, fica a média.
pub fn unwrap(b: &[u8]) -> Option<(u32, Vec<i16>)> {
    if b.get(..4)? != b"RIFF" || b.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut at, mut kind) = (12, None);
    loop {
        let n = u32::from_le_bytes(b.get(at + 4..at + 8)?.try_into().ok()?) as usize;
        let body = &b[at + 8..(at + 8).saturating_add(n).min(b.len())];
        match b.get(at..at + 4)? {
            b"fmt " => {
                let u = |i: usize| Some(u16::from_le_bytes(body.get(i..i + 2)?.try_into().ok()?));
                kind = Some((u(2)?.max(1) as usize, u32::from_le_bytes(body.get(4..8)?.try_into().ok()?), u(14)?));
            }
            b"data" => {
                let (ch, hz, bits) = kind?;
                if bits != 16 || hz == 0 {
                    return None;
                }
                let s: Vec<i16> = body.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
                return Some((hz, s.chunks_exact(ch).map(|c| (c.iter().map(|v| *v as i32).sum::<i32>() / ch as i32) as i16).collect()));
            }
            _ => {}
        }
        at = at.checked_add(8 + n + n % 2)?;
    }
}
/// De unidades de UTF-16 para letras.
pub fn letters(s: &str) -> Vec<usize> {
    let mut v = vec![];
    for (i, c) in s.chars().enumerate() {
        v.extend(std::iter::repeat_n(i, c.len_utf16()));
    }
    v.push(s.chars().count());
    v
}

/// Quem fala, numa thread só dele.
pub struct Speaker {
    synth: ISynth,
    how: Option<How>,
}
impl Speaker {
    pub fn new() -> Result<Speaker> {
        unsafe {
            let synth: ISynth = RoActivateInstance(&HSTRING::from("Windows.Media.SpeechSynthesis.SpeechSynthesizer"))?.cast()?;
            Ok(Speaker { synth, how: None })
        }
    }
    fn set(&mut self, how: &How) -> Result<()> {
        if self.how.as_ref() == Some(how) {
            return Ok(());
        }
        unsafe {
            if let Some((v, _)) = each()?.iter().find(|v| v.1.id == how.voice) {
                self.synth.SetVoice(v.as_raw()).ok()?;
            }
            let o: IUnknown = { let s: ISynth2 = self.synth.cast()?; object(|p| s.Options(p))? };
            o.cast::<IOptions>()?.SetWord(true).ok()?;
            let o: IOptions2 = o.cast()?;
            o.SetRate(how.rate.clamp(0.5, 6.0)).ok()?;
            o.SetPitch(how.pitch.clamp(0.0, 2.0)).ok()?;
        }
        self.how = Some(how.clone());
        Ok(())
    }
    pub fn say(&mut self, text: &str, how: &How) -> Result<Clip> {
        self.set(how)?;
        let stream: IUnknown = unsafe {
            let h = HSTRING::from(text);
            let op: IStreamOp = object(|o| self.synth.TextToStream(std::mem::transmute_copy(&h), o))?;
            let info: IAsync = op.cast()?;
            let mut n = 0;
            loop {
                let mut s = 0;
                info.Status(&mut s).ok()?;
                match s {
                    0 if n > 15_000 => return Err(E_ABORT.into()),
                    0 => std::thread::sleep(Duration::from_millis(2)),
                    1 => break,
                    _ => return Err(E_FAIL.into()),
                }
                n += 1;
            }
            object(|o| op.GetResults(o))?
        };
        let s: IRandomAccessStream = stream.cast()?;
        let size = s.Size()? as u32;
        let r = DataReader::CreateDataReader(&s.GetInputStreamAt(0)?)?;
        r.LoadAsync(size)?.join()?;
        let mut b = vec![0u8; r.UnconsumedBufferLength()? as usize];
        r.ReadBytes(&mut b)?;
        let (hz, pcm) = unwrap(&b).ok_or(Error::from(E_FAIL))?;
        let mut marks = vec![];
        let map = letters(text);
        for t in stream.cast::<ITimedMetadataTrackProvider>()?.TimedMetadataTracks()? {
            if t.Id()? != "SpeechWord" {
                continue;
            }
            for c in t.Cues()? {
                let c: SpeechCue = c.cast()?;
                let at = (c.StartTime()?.Duration.max(0) as u128 * hz as u128 / 10_000_000) as usize;
                let place = |v: i32| map[(v.max(0) as usize).min(map.len() - 1)];
                // O fim é a última letra da palavra, não a seguinte.
                let (from, to) = (place(c.StartPositionInInput()?.Value()?), place(c.EndPositionInInput()?.Value()?) + 1);
                marks.push(Mark { at, from, to: to.min(map[map.len() - 1]).max(from) });
            }
        }
        marks.sort_by_key(|m| m.at);
        Ok(Clip { hz, pcm, marks }.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(id: &str, lang: &str) -> Voice {
        Voice { id: id.into(), name: id.into(), lang: lang.into() }
    }
    #[test]
    fn escolhe_pela_lingua() {
        let all = [v("Helena", "pt-PT"), v("Maria", "pt-BR"), v("Daniel", "pt-BR"), v("Zira", "en-US")];
        let f = |id, t| choose(&all, id, t, "pt-BR").unwrap().id.as_str();
        assert_eq!((f("", Some("pt")), f("", Some("en")), f("Daniel", Some("en"))), ("Maria", "Zira", "Daniel"));
        // Sem voz da língua, ou com uma escolhida que foi desinstalada, fica a da pessoa.
        assert_eq!((f("", Some("de")), f("sumiu", None)), ("Maria", "Maria"));
        assert_eq!(choose(&all[..1], "", Some("pt"), "pt-BR").unwrap().id, "Helena");
        assert_eq!(choose(&all[3..], "", None, "pt-BR").unwrap().id, "Zira");
        assert!(choose(&[], "", Some("pt"), "pt-BR").is_none());
    }
    #[test]
    fn letras_e_unidades() {
        assert_eq!(letters("a🌧b"), [0, 1, 1, 2, 3]);
    }
    #[test]
    fn tira_o_silencio() {
        let mut pcm = vec![0i16; 4000];
        pcm[1000..2000].fill(900);
        let c = Clip { hz: 8000, pcm, marks: vec![Mark { at: 1000, from: 0, to: 2 }, Mark { at: 3900, from: 3, to: 4 }] }.trim();
        assert_eq!((c.pcm.len(), c.marks[0].at, c.marks[1].at), (1399, 200, 1399));
        let quiet = Clip { hz: 8000, pcm: vec![3; 50], marks: vec![] };
        assert_eq!(quiet.clone().trim(), quiet);
    }
    /// Só na memória. Num computador sem vozes não há o que conferir.
    #[test]
    fn fala_e_marca_as_palavras() {
        enter();
        let all = all();
        let Some(one) = choose(&all, "", Some("pt"), "pt-BR") else { return };
        let how = How { voice: one.id.clone(), rate: 1.0, pitch: 1.0 };
        let mut s = Speaker::new().unwrap();
        let text = "O rio 🌧 desce até o mar.";
        let c = s.say(text, &how).unwrap();
        let secs = |c: &Clip| c.pcm.len() as f32 / c.hz as f32;
        assert!(secs(&c) > 0.6 && secs(&c) < 6.0, "{}", secs(&c));
        let t: Vec<char> = text.chars().collect();
        let words: Vec<String> = c.marks.iter().map(|m| t[m.from..m.to].iter().collect()).collect();
        assert!(words.iter().any(|w| w == "rio") && words.iter().any(|w| w.starts_with("mar")), "{words:?}");
        assert!(c.marks.windows(2).all(|w| w[0].at <= w[1].at && w[0].from <= w[1].from), "{:?}", c.marks);
        let fast = s.say(text, &How { rate: 2.0, ..how }).unwrap();
        assert!(secs(&fast) < secs(&c) * 0.75, "{} {}", secs(&fast), secs(&c));
    }
}
