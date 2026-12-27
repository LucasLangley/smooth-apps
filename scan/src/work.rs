//! O que demora, longe da janela: conversar com o scanner, abrir fotos, desenhar a página mudada, ler e salvar.
use crate::bed::{self, Fault, Raw, Slot, Tray, Wish};
use crate::out::{self, Pdf};
use crate::page::{develop, points, shrink, Edit, Src};
use crate::read;
use smooth_base::pic::{Format, Image};
use smooth_base::tr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

pub type Stop = Arc<AtomicBool>;
/// Lado maior da imagem que a janela mostra.
const VIEW: u32 = 1600;

pub enum Ask {
    Peek(Slot, Stop),
    Scan(Wish, Stop),
}
pub enum Tell {
    Ready(Vec<Tray>),
    /// Não abriu.
    Shut(Fault),
    Peeked(Image),
    Page(Arc<Src>),
    Done(Result<(), Fault>),
}
fn spawn(f: impl FnOnce() + Send + 'static) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        f()
    })
}
pub fn run(f: impl FnOnce() + Send + 'static) -> JoinHandle<()> {
    spawn(f)
}
/// Um scanner aberto, na thread dele. Fecha quando ninguém mais pode pedir nada.
pub fn scanner(id: String, say: impl Fn(Tell) + Send + 'static) -> (Sender<Ask>, JoinHandle<()>) {
    let (tx, rx) = channel();
    let h = spawn(move || {
        let mut b = match bed::open(&id) {
            Ok(b) => b,
            Err(f) => return say(Tell::Shut(f)),
        };
        say(Tell::Ready(b.trays().to_vec()));
        for a in rx {
            match a {
                Ask::Peek(from, stop) => match b.peek(from, &stop) {
                    Ok(i) => {
                        say(Tell::Peeked(shrink(&i, VIEW)));
                        say(Tell::Done(Ok(())));
                    }
                    Err(f) => say(Tell::Done(Err(f))),
                },
                Ask::Scan(w, stop) => {
                    let mut n = 0;
                    let r = b.scan(&w, &stop, &mut |p| {
                        if let Ok(s) = Src::new(p) {
                            n += 1;
                            say(Tell::Page(s));
                        }
                    });
                    // O alimentador acaba dizendo que ficou sem papel: é assim que ele termina.
                    let r = match r {
                        Err(Fault::Empty) if n > 0 => Ok(()),
                        Ok(()) if n == 0 => Err(Fault::Look),
                        r => r,
                    };
                    say(Tell::Done(r));
                }
            }
        }
    });
    (tx, h)
}

pub struct Job {
    pub id: u64,
    pub src: Arc<Src>,
    pub edit: Edit,
}
/// Desenha a página à vista. Arrastando um ajuste chegam muitos pedidos; só o último interessa.
pub fn lab(say: impl Fn(u64, Edit, Image) + Send + 'static) -> Sender<Job> {
    let (tx, rx) = channel::<Job>();
    spawn(move || {
        let mut near: Vec<(u64, Image)> = vec![];
        while let Ok(mut j) = rx.recv() {
            while let Ok(n) = rx.try_recv() {
                j = n;
            }
            let i = match near.iter().position(|n| n.0 == j.id) {
                Some(p) => near.remove(p).1,
                None => match j.src.image() {
                    Ok(i) => shrink(&i, VIEW),
                    Err(_) => continue,
                },
            };
            say(j.id, j.edit, develop(i.clone(), &j.edit));
            near.insert(0, (j.id, i));
            near.truncate(3);
        }
    });
    tx
}

pub type Sheet = (Arc<Src>, Edit);
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Pdf,
    /// PDF em que se procura e copia o texto.
    Text,
    Jpg,
    Png,
}
impl Kind {
    pub fn ext(self) -> &'static str {
        match self {
            Kind::Pdf | Kind::Text => "pdf",
            Kind::Jpg => "jpg",
            Kind::Png => "png",
        }
    }
}
fn full(s: &Sheet) -> Result<Image, String> {
    Ok(develop(s.0.image().map_err(|e| e.message())?, &s.1))
}
/// Grava tudo. `step` diz quantas páginas já foram. Cancelado, devolve `None` e não deixa nada para trás.
pub fn save(all: &[Sheet], kind: Kind, to: &Path, over: bool, stop: &AtomicBool, step: impl Fn(usize)) -> Result<Option<Vec<PathBuf>>, String> {
    let bad = |e: windows::core::Error| tr!("Não foi possível salvar: {}", e.message());
    let stem = to.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if matches!(kind, Kind::Pdf | Kind::Text) {
        let mut p = Pdf::new(&stem);
        for (n, s) in all.iter().enumerate() {
            if stop.load(Relaxed) {
                return Ok(None);
            }
            step(n);
            let asis = s.0.ready(&s.1) && out::jpeg(&s.0.bytes).is_some();
            let img = if asis && kind == Kind::Pdf { None } else { Some(full(s)?) };
            let text = match &img {
                Some(i) if kind == Kind::Text => read::read(i)?,
                _ => vec![],
            };
            let size = points(s.1.size((s.0.w, s.0.h)), s.0.dpi);
            let done = match &img {
                Some(i) if !asis => p.page(&i.encode(Format::Jpeg).map_err(bad)?, size, &text),
                _ => p.page(&s.0.bytes, size, &text),
            };
            if !done {
                return Err(tr!("Não foi possível salvar: {}", tr!("página {}", n + 1)));
            }
        }
        if stop.load(Relaxed) {
            return Ok(None);
        }
        return out::land(to, &p.end(), over).map(|_| Some(vec![to.into()]));
    }
    let names = if all.len() == 1 { vec![to.to_path_buf()] } else { out::names(to.parent().unwrap_or(Path::new(".")), &stem, kind.ext(), all.len()) };
    let mut done: Vec<PathBuf> = vec![];
    let r = (|| {
        for (n, (s, to)) in all.iter().zip(&names).enumerate() {
            if stop.load(Relaxed) {
                return Ok(false);
            }
            step(n);
            let b = if kind == Kind::Jpg && s.0.ready(&s.1) { s.0.bytes.clone() } else { full(s)?.encode(if kind == Kind::Jpg { Format::Jpeg } else { Format::Png }).map_err(bad)? };
            out::land(to, &out::stamp(b, s.0.dpi), over && all.len() == 1)?;
            done.push(to.clone());
        }
        Ok(true)
    })();
    if !matches!(r, Ok(true)) && all.len() > 1 {
        done.iter().for_each(|p| { let _ = std::fs::remove_file(p); });
    }
    r.map(|ok| ok.then_some(done))
}
pub fn text(s: &Sheet) -> Result<String, String> {
    Ok(read::plain(&read::read(&full(s)?)?))
}
pub fn picture(s: &Sheet) -> Result<Image, String> {
    full(s)
}
pub fn photo(p: &Path) -> Result<Arc<Src>, String> {
    let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
    Src::new(Raw { bytes, dpi: 0.0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bed::{Ink, Paper};
    use std::time::Duration;
    /// Do scanner de teste ao arquivo, pela mesma porta que a janela usa.
    #[test]
    fn do_scanner_ao_arquivo() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let dir = std::env::temp_dir().join(format!("smooth-scan-teste-tudo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (tell, rx) = channel();
        let (ask, h) = scanner("um".into(), move |t| { let _ = tell.send(t); });
        let next = || rx.recv_timeout(Duration::from_secs(60)).unwrap();
        let Tell::Ready(t) = next() else { panic!() };
        assert_eq!(t.len(), 3);
        let stop = Stop::default();
        ask.send(Ask::Peek(Slot::Glass, stop.clone())).unwrap();
        assert!(matches!(next(), Tell::Peeked(i) if i.w == 510));
        assert!(matches!(next(), Tell::Done(Ok(()))));
        let w = Wish { from: Slot::Feeder, both: false, ink: Ink::Color, dpi: 100, paper: Paper::A4, area: None };
        ask.send(Ask::Scan(w, stop.clone())).unwrap();
        let mut v: Vec<Sheet> = vec![];
        loop {
            match next() {
                Tell::Page(s) => v.push((s, Edit::default())),
                Tell::Done(r) => { assert_eq!(r, Ok(())); break }
                _ => panic!(),
            }
        }
        assert_eq!(v.len(), 3);
        drop(ask);
        h.join().unwrap();
        // Uma como veio, uma girada e uma cortada.
        v[1].1 = v[1].1.turned(true);
        v[2].1.crop = [0.0, 0.0, 1.0, 0.5];
        let to = dir.join("Ata.pdf");
        assert_eq!(save(&v, Kind::Pdf, &to, false, &stop, |_| {}).unwrap(), Some(vec![to.clone()]));
        let b = std::fs::read(&to).unwrap();
        // A primeira foi para o arquivo sem ser regravada.
        assert!(b.windows(v[0].0.bytes.len()).any(|w| w == &v[0].0.bytes[..]));
        let s = String::from_utf8_lossy(&b);
        for m in ["595.440 841.680", "841.680 595.440", "/Count 3"] {
            assert!(s.contains(m), "{m}");
        }
        assert!(save(&v, Kind::Pdf, &to, false, &stop, |_| {}).is_err());
        let i = save(&v, Kind::Jpg, &dir.join("Ata.jpg"), false, &stop, |_| {}).unwrap().unwrap();
        assert!(i.len() == 3 && i[2].ends_with("Ata 03.jpg"));
        let p = photo(&i[2]).unwrap();
        assert_eq!((p.w, p.h, p.dpi), (827, 585, 100.0));
        // Com o leitor de texto do Windows, o que está escrito vai junto.
        if read::able() {
            let t = dir.join("Texto.pdf");
            save(&v, Kind::Text, &t, false, &stop, |_| {}).unwrap().unwrap();
            assert!(String::from_utf8_lossy(&std::fs::read(&t).unwrap()).contains(" Tm (Reuni"));
            assert!(text(&v[0]).unwrap().contains("Reuni"));
            std::fs::remove_file(&t).unwrap();
        }
        // Cancelar não deixa nada.
        stop.store(true, Relaxed);
        assert_eq!(save(&v, Kind::Png, &dir.join("Ata.png"), false, &stop, |_| {}).unwrap(), None);
        assert_eq!(save(&v, Kind::Pdf, &dir.join("Outra.pdf"), false, &stop, |_| {}).unwrap(), None);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 4);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
