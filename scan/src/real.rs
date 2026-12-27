//! O scanner de verdade, pelo Windows. Só a versão final chega aqui: veja `bed::PRETEND`.
use crate::bed::{steps, whole, Bed, Fault, Slot, Ink, Paper, Raw, Tray, Wish};
use crate::raw::{self, ask, take, Dots, IFeeder, IFormat, IInfo, IJob, IPreview, IScanner, ISource};
use smooth_base::pic::Image;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Devices::Enumeration::{DeviceClass, DeviceInformation, DeviceInformationUpdate, DeviceWatcher};
use windows::Foundation::{Rect, TypedEventHandler};
use windows::Storage::Streams::{DataReader, IRandomAccessStream, InMemoryRandomAccessStream};

/// Depois de pedir para parar, quanto esperar o aparelho obedecer.
const PATIENCE: Duration = Duration::from_secs(15);

pub fn list() -> Vec<(String, String)> {
    let go = || -> Result<Vec<(String, String)>> {
        let mut v = vec![];
        for d in DeviceInformation::FindAllAsyncDeviceClass(DeviceClass::ImageScanner)?.join()? {
            if d.IsEnabled().unwrap_or(true) {
                v.push((d.Id()?.to_string(), d.Name()?.to_string()));
            }
        }
        Ok(v)
    };
    go().unwrap_or_default()
}
/// Avisa quando um scanner aparece ou some, também os da rede, que não passam pelo cabo.
pub struct Watch(DeviceWatcher);
impl Watch {
    pub fn new(bell: impl Fn() + Send + Sync + Clone + 'static) -> Option<Watch> {
        let go = || -> Result<Watch> {
            let w = DeviceInformation::CreateWatcherDeviceClass(DeviceClass::ImageScanner)?;
            let b = bell.clone();
            w.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, _| { b(); Ok(()) }))?;
            let b = bell.clone();
            w.Removed(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, _| { b(); Ok(()) }))?;
            // Sem este, o Windows não avisa que algo saiu.
            w.Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(|_, _| Ok(())))?;
            w.Start()?;
            Ok(Watch(w))
        };
        go().ok()
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.0.Stop();
    }
}

/// O que o código do Windows quer dizer para quem usa.
fn fault(code: u32, text: String) -> Fault {
    match code {
        0x8021_0002 => Fault::Jam,
        0x8021_0003 => Fault::Empty,
        0x8021_0004 => Fault::Paper,
        // Desligado, sem conversa, sumiu, serviço parado, não está ligado, não achado.
        0x8021_0005 | 0x8021_000A | 0x8021_0009 | 0x8021_0015 | 0x8007_06BA | 0x8007_048F | 0x8007_0490 | 0x8007_0002 | 0x8000_0013 => Fault::Off,
        0x8021_0006 | 0x8021_000D | 0x8021_0013 | 0x8007_00AA | 0x8007_0020 => Fault::Busy,
        0x8021_0007 => Fault::Warm,
        0x8021_0008 | 0x8021_000B | 0x8021_000C => Fault::Look,
        0x8021_0010 => Fault::Open,
        0x8021_0014 => Fault::Twice,
        0x8000_4004 | 0x8007_04C7 | 0x8007_03E3 => Fault::Stopped,
        _ => Fault::Other(text),
    }
}
impl std::convert::From<Error> for Fault {
    fn from(e: Error) -> Fault {
        fault(e.code().0 as u32, e.message())
    }
}
/// Espera um trabalho, cuidando de quem quer parar no meio. `beat` roda de tempos em tempos.
fn wait(op: &IUnknown, stop: &AtomicBool, mut beat: impl FnMut()) -> std::result::Result<(), Fault> {
    let info: IInfo = op.cast()?;
    let mut asked: Option<Instant> = None;
    loop {
        match ask(|v| unsafe { info.status(v) })? {
            0 => {}
            1 => return Ok(()),
            2 => return Err(Fault::Stopped),
            _ => {
                let e: HRESULT = ask(|v| unsafe { info.error(v) })?;
                return Err(if asked.is_some() { Fault::Stopped } else { fault(e.0 as u32, e.message()) });
            }
        }
        match asked {
            None if stop.load(Relaxed) => {
                let _ = unsafe { info.cancel() };
                asked = Some(Instant::now());
            }
            Some(t) if t.elapsed() > PATIENCE => return Err(Fault::Stopped),
            _ => {}
        }
        beat();
        std::thread::sleep(Duration::from_millis(120));
    }
}
/// Espera um trabalho que devolve um objeto. Ele vem como o Windows mandou, sem trocar de ponteiro.
fn got(op: IUnknown, stop: &AtomicBool) -> std::result::Result<IUnknown, Fault> {
    wait(&op, stop, || {})?;
    let job = unsafe { IJob::from_raw(op.into_raw()) };
    Ok(take(|p| unsafe { job.results(p) })?)
}
/// Uma pasta só para esta digitalização, que some no fim.
struct Nook(PathBuf);
impl Nook {
    fn new() -> std::io::Result<Nook> {
        let p = std::env::temp_dir().join(format!("smooth-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p)?;
        Ok(Nook(p))
    }
    /// Os arquivos na ordem em que saíram do aparelho.
    fn files(&self) -> Vec<PathBuf> {
        let mut v: Vec<_> = std::fs::read_dir(&self.0).into_iter().flatten().flatten().filter_map(|e| { let m = e.metadata().ok()?; m.is_file().then_some((m.created().ok()?, e.path())) }).collect();
        v.sort();
        v.into_iter().map(|f| f.1).collect()
    }
}
impl Drop for Nook {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn read(p: &Path) -> Option<Vec<u8>> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::io::Read;
    // Sem dividir com ninguém: se o aparelho ainda escreve, não abre.
    let mut b = vec![];
    std::fs::OpenOptions::new().read(true).share_mode(0).open(p).ok()?.read_to_end(&mut b).ok()?;
    whole(&b).then_some(b)
}

pub struct Real {
    dev: IScanner,
    trays: Vec<Tray>,
}
fn code(f: Slot) -> i32 {
    match f {
        Slot::Glass => raw::FLATBED,
        Slot::Feeder => raw::FEEDER,
        Slot::Auto => raw::AUTO,
    }
}
fn shade(i: Ink) -> i32 {
    match i {
        Ink::Color => 0,
        Ink::Gray => 1,
        Ink::Mono => 2,
    }
}
impl Real {
    pub fn open(id: &str) -> std::result::Result<Real, Fault> {
        let id = HSTRING::from(id);
        let all = raw::scanners()?;
        let op = take(|p| unsafe { all.from_id(raw::text(&id), p) })?;
        let dev: IScanner = got(op, &AtomicBool::new(false))?.cast()?;
        let mut s = Real { dev, trays: vec![] };
        s.trays = [Slot::Glass, Slot::Feeder, Slot::Auto].into_iter().filter_map(|f| s.tray(f).ok()).collect();
        if s.trays.is_empty() {
            return Err(Fault::Off);
        }
        Ok(s)
    }
    fn conf(&self, f: Slot) -> Result<IUnknown> {
        take(|p| unsafe {
            match f {
                Slot::Glass => self.dev.flatbed(p),
                Slot::Feeder => self.dev.feeder(p),
                Slot::Auto => self.dev.auto(p),
            }
        })
    }
    fn tray(&self, from: Slot) -> Result<Tray> {
        if !ask(|v| unsafe { self.dev.has_source(code(from), v) })? {
            return Err(Error::empty());
        }
        let peek = ask(|v| unsafe { self.dev.has_preview(code(from), v) }).unwrap_or(false);
        let mut t = Tray { from, inks: vec![], dpis: vec![], most: (0.0, 0.0), papers: vec![], auto: true, both: false, peek };
        if from == Slot::Auto {
            return Ok(t);
        }
        let c = self.conf(from)?;
        let s: ISource = c.cast()?;
        t.inks = Ink::ALL.into_iter().filter(|i| ask(|v| unsafe { s.has_color(shade(*i), v) }).unwrap_or(false)).collect();
        let (lo, hi): (Dots, Dots) = (ask(|v| unsafe { s.min_dots(v) })?, ask(|v| unsafe { s.max_dots(v) })?);
        t.dpis = steps(lo.x.max(lo.y), hi.x.min(hi.y));
        let m = ask::<windows::Foundation::Size>(|v| unsafe { s.max_area(v) })?;
        t.most = (m.Width, m.Height);
        if from == Slot::Glass {
            t.auto = ask(|v| unsafe { s.has_cropping(1, v) }).unwrap_or(false);
            t.papers = Paper::ALL.into_iter().filter(|p| p.fits(t.most)).collect();
        } else {
            let f: IFeeder = c.cast()?;
            t.auto = ask(|v| unsafe { f.can_detect(v) }).unwrap_or(false);
            t.both = ask(|v| unsafe { f.can_duplex(v) }).unwrap_or(false);
            t.papers = Paper::ALL.into_iter().filter(|p| p.media().is_none_or(|m| ask(|v| unsafe { f.has_page(m, raw::UPRIGHT, v) }).unwrap_or(false)) && *p != Paper::Photo).collect();
        }
        Ok(t)
    }
    /// Passa as escolhas ao aparelho. Devolve com quantos pontos por polegada ele vai trabalhar.
    fn prepare(&self, w: &Wish) -> Result<f32> {
        let c = self.conf(w.from)?;
        let f: IFormat = c.cast()?;
        // JPEG é o mais leve; em preto e branco ele suja as letras. Os outros são para quem não tem nenhum dos dois.
        let order = if w.ink == Ink::Mono { [1, 2, 3, 0] } else { [0, 1, 2, 3] };
        if let Some(k) = order.into_iter().find(|k| ask(|v| unsafe { f.has_format(*k, v) }).unwrap_or(false)) {
            unsafe { f.set_format(k) }.ok()?;
        }
        if w.from == Slot::Auto {
            return Ok(0.0);
        }
        let s: ISource = c.cast()?;
        unsafe {
            let auto = w.paper == Paper::Auto && w.area.is_none();
            // Com o corte automático ligado o Windows recusa uma área.
            let crop = |m: i32| { if ask(|v| s.has_cropping(m, v)).unwrap_or(false) { let _ = s.set_cropping(m); } };
            crop(0);
            s.set_color(shade(w.ink)).ok()?;
            s.set_dots(Dots { x: w.dpi as f32, y: w.dpi as f32 }).ok()?;
            if w.from == Slot::Feeder {
                let q: IFeeder = c.cast()?;
                let can = ask(|v| q.can_detect(v)).unwrap_or(false);
                if can {
                    q.set_detect(auto).ok()?;
                }
                if let Some(m) = w.paper.media() {
                    q.set_page(m).ok()?;
                    let _ = q.set_way(raw::UPRIGHT);
                }
                if ask(|v| q.can_duplex(v)).unwrap_or(false) {
                    q.set_duplex(w.both).ok()?;
                }
                // Todas as folhas que houver.
                let _ = q.set_most(0);
            } else {
                let m = ask::<windows::Foundation::Size>(|v| s.max_area(v))?;
                let (lw, lh) = ask::<windows::Foundation::Size>(|v| s.min_area(v)).map(|l| (l.Width, l.Height)).unwrap_or_default();
                let [x, y, wd, hg] = w.region((m.Width, m.Height));
                let (wd, hg) = (wd.max(lw).min(m.Width), hg.max(lh).min(m.Height));
                s.set_region(Rect { X: x.min(m.Width - wd), Y: y.min(m.Height - hg), Width: wd, Height: hg }).ok()?;
                if auto {
                    crop(1);
                }
            }
            Ok(ask::<Dots>(|v| s.actual_dots(v)).map(|d| d.x).unwrap_or(w.dpi as f32))
        }
    }
}
impl Bed for Real {
    fn trays(&self) -> &[Tray] {
        &self.trays
    }
    fn peek(&mut self, from: Slot, stop: &AtomicBool) -> std::result::Result<Image, Fault> {
        let m = InMemoryRandomAccessStream::new()?;
        let s: IRandomAccessStream = m.cast()?;
        if from != Slot::Auto {
            // A área toda, sem o corte da digitalização anterior.
            let c: ISource = self.conf(from)?.cast()?;
            unsafe {
                let _ = c.set_cropping(0);
                if let Ok(z) = ask::<windows::Foundation::Size>(|v| c.max_area(v)) {
                    let _ = c.set_region(Rect { X: 0.0, Y: 0.0, Width: z.Width, Height: z.Height });
                }
            }
        }
        let op = take(|p| unsafe { self.dev.preview(code(from), s.as_raw(), p) })?;
        let r: IPreview = got(op, stop)?.cast()?;
        if !ask(|v| unsafe { r.good(v) })? {
            return Err(Fault::Look);
        }
        let n = m.Size()? as u32;
        let r = DataReader::CreateDataReader(&m.GetInputStreamAt(0)?)?;
        r.LoadAsync(n)?.join()?;
        let mut b = vec![0; n as usize];
        r.ReadBytes(&mut b)?;
        Ok(Image::read(&b)?)
    }
    fn scan(&mut self, w: &Wish, stop: &AtomicBool, page: &mut dyn FnMut(Raw)) -> std::result::Result<(), Fault> {
        let dpi = self.prepare(w)?;
        let nook = Nook::new().map_err(|e| Fault::Other(e.to_string()))?;
        let (path, all) = (HSTRING::from(&*nook.0), raw::folders()?);
        let folder = got(take(|p| unsafe { all.from_path(raw::text(&path), p) })?, stop)?;
        let op: IUnknown = take(|p| unsafe { self.dev.scan(code(w.from), folder.as_raw(), p) })?;
        let mut seen = HashSet::new();
        let mut pull = |last: bool| {
            let mut v = nook.files();
            if !last {
                // O mais novo pode ainda estar sendo escrito.
                v.pop();
            }
            for f in v {
                if !seen.contains(&f) {
                    // As páginas entram em ordem: uma que ainda não abre segura as seguintes.
                    let Some(bytes) = read(&f) else { if last { continue } else { break } };
                    page(Raw { bytes, dpi });
                    seen.insert(f);
                }
            }
        };
        let r = wait(&op, stop, || pull(false));
        // O que já passou vale, mesmo se parou no meio.
        pull(true);
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn o_que_cada_erro_quer_dizer() {
        let f = |c| fault(c, "x".into());
        assert_eq!([f(0x80210002), f(0x80210003), f(0x80210010), f(0x80210006), f(0x80210005), f(0x80004004)], [Fault::Jam, Fault::Empty, Fault::Open, Fault::Busy, Fault::Off, Fault::Stopped]);
        assert_eq!(f(0x80004005), Fault::Other("x".into()));
    }
    /// O caminho dos pedidos demorados, com uma pasta em vez de um scanner: nenhum aparelho é procurado.
    #[test]
    fn espera_o_windows() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let (all, go) = (raw::folders().unwrap(), AtomicBool::new(false));
        let open = |p: &Path| { let path = HSTRING::from(p); got(take(|o| unsafe { all.from_path(raw::text(&path), o) }).unwrap(), &go) };
        let dir = std::env::temp_dir().join(format!("smooth-scan-teste-pasta-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(open(&dir).unwrap().cast::<IInspectable>().unwrap().GetRuntimeClassName().unwrap() == "Windows.Storage.StorageFolder");
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(open(&dir).unwrap_err(), Fault::Off);
    }
}
