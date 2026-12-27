//! Miniaturas e ícones, feitos em outras threads. O Windows já guarda as miniaturas dele em
//! cache; aqui só se pede a imagem pronta.
use crate::files::Entry;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use windows::core::*;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

/// Arquivos do mesmo tipo dividem o ícone; miniaturas e programas têm o seu.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Kind(String),
    Own(PathBuf, u64),
}
#[derive(Clone, Debug)]
pub struct Job {
    pub key: Key,
    pub path: PathBuf,
    pub thumb: bool,
    pub px: i32,
}
pub struct Picture {
    pub key: Key,
    /// Uma miniatura de verdade, e não o ícone do tipo.
    pub thumb: bool,
    /// A miniatura ainda está sendo preparada; vale pedir de novo daqui a pouco.
    pub pending: bool,
    pub image: Option<(u32, u32, Vec<u8>)>,
}

const PICTURES: [&str; 24] = ["jpg", "jpeg", "png", "gif", "bmp", "webp", "heic", "avif", "tif", "tiff", "jxl", "ico", "mp4", "mov", "mkv", "avi", "webm", "wmv", "m4v", "pdf", "svg", "psd", "mp3", "flac"];
const OWN: [&str; 6] = ["exe", "lnk", "url", "msi", "appref-ms", "scr"];

/// O que pedir por um arquivo. Pastas são desenhadas aqui mesmo.
pub fn job(e: &Entry, px: i32) -> Option<Job> {
    if e.dir {
        return None;
    }
    let x = e.ext();
    let thumb = PICTURES.contains(&x.as_str());
    // Dentro de um zip não há arquivo para o Windows olhar; vale o ícone do tipo.
    let thumb = thumb && !e.packed;
    let own = thumb || !e.packed && OWN.contains(&x.as_str());
    let key = if own { Key::Own(e.path.clone(), e.time) } else { Key::Kind(x) };
    Some(Job { key, path: e.path.clone(), thumb, px })
}

struct Queue {
    jobs: Mutex<Vec<Job>>,
    bell: Condvar,
}
#[derive(Clone)]
pub struct Studio(Arc<Queue>);

impl Studio {
    /// `done` é chamado nas threads de trabalho.
    pub fn new(done: impl Fn(Picture) + Send + Sync + 'static) -> Studio {
        let q = Arc::new(Queue { jobs: Mutex::new(vec![]), bell: Condvar::new() });
        let done = Arc::new(done);
        for _ in 0..3 {
            let (q, done) = (q.clone(), done.clone());
            std::thread::spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
                }
                loop {
                    let j = {
                        let mut g = q.jobs.lock().unwrap();
                        loop {
                            match g.pop() {
                                Some(j) => break j,
                                None => g = q.bell.wait(g).unwrap(),
                            }
                        }
                    };
                    done(make(j));
                }
            });
        }
        Studio(q)
    }
    /// Troca a fila pelo que está à vista agora; o primeiro da lista sai primeiro.
    pub fn want(&self, mut v: Vec<Job>) {
        v.reverse();
        *self.0.jobs.lock().unwrap() = v;
        self.0.bell.notify_all();
    }
}

/// O que o OneDrive responde enquanto busca a miniatura. O arquivo em si não é baixado.
const PENDING: HRESULT = HRESULT(0x8004B205u32 as i32);

fn make(j: Job) -> Picture {
    // O ícone do tipo sai de um arquivo vazio com o mesmo fim no nome.
    if matches!(j.key, Key::Kind(_)) && !crate::ops::exists(&j.path) {
        static TURN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = TURN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("smooth-icone-{}-{n}", std::process::id())).with_extension(j.path.extension().unwrap_or_default());
        if std::fs::File::create_new(&p).is_err() {
            return Picture { key: j.key, thumb: false, pending: false, image: None };
        }
        let r = make(Job { path: p.clone(), ..j });
        let _ = std::fs::remove_file(&p);
        return r;
    }
    let shot = |flags: SIIGBF, px: i32| unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(j.path.as_os_str()), None)?;
        let b = f.GetImage(SIZE { cx: px, cy: px }, flags)?;
        let out = pixels(b);
        let _ = DeleteObject(b.into());
        out.ok_or_else(Error::empty)
    };
    let mut pending = false;
    if j.thumb {
        match shot(SIIGBF_THUMBNAILONLY, j.px) {
            Ok(p) => return Picture { key: j.key, thumb: true, pending, image: Some(p) },
            Err(e) => pending = e.code() == PENDING,
        }
    }
    let image = shot(SIIGBF_ICONONLY, 96).ok();
    // Um ícone que não veio também merece outra tentativa.
    Picture { key: j.key, thumb: false, pending: pending || image.is_none(), image }
}

/// Para BGRA com as cores já multiplicadas pela transparência.
unsafe fn pixels(b: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut i = BITMAP::default();
        if GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut i as *mut _ as _)) == 0 {
            return None;
        }
        let (w, h) = (i.bmWidth, i.bmHeight.abs());
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut px = vec![0u8; (w * h * 4) as usize];
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let dc = CreateCompatibleDC(None);
        let n = GetDIBits(dc, b, 0, h as u32, Some(px.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        if n == 0 {
            return None;
        }
        if px.iter().skip(3).step_by(4).all(|a| *a == 0) {
            px.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        }
        Some((w as u32, h as u32, px))
    }
}
