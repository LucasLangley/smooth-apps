//! Lê as fotos, em outras threads e só no tamanho que a tela pede. Quem decodifica é o Windows.
//! Só leitura: nenhum arquivo é alterado.
use smooth_base::files::Entry;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use windows::core::*;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::SHCreateMemStream;

/// Acima disto a foto é lida pela metade do tamanho: 40 milhões de pontos ocupam 160 MB.
const MOST: u64 = 40_000_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Want {
    /// Para caber nesta caixa, em pixels.
    Fit(u32, u32),
    /// Dividida por este tanto; 1 é o tamanho real.
    Deep(u32),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub path: PathBuf,
    pub time: u64,
    pub want: Want,
    /// O lado do xadrez por trás do que é transparente: em pixels ou, no detalhe, em relação à
    /// largura da foto.
    pub cell: f32,
}
impl Ask {
    pub fn new(e: &Entry, want: Want, cell: f32) -> Ask {
        Ask { path: e.path.clone(), time: e.time, want, cell }
    }
}

/// BGRA com as cores já multiplicadas pela transparência.
#[derive(Clone, Debug, PartialEq)]
pub struct Px {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}
#[derive(Debug)]
pub struct Photo {
    /// O tamanho real, já na posição certa.
    pub w: u32,
    pub h: u32,
    pub px: Px,
    /// Tem partes transparentes.
    pub clear: bool,
    /// É uma animação.
    pub moves: bool,
}
pub struct Got {
    pub ask: Ask,
    pub photo: Result<Photo>,
}

/// Quanto a foto encolhe para caber. Nunca aumenta, e a largura dá um número inteiro de pixels.
pub fn fit_scale(w: f32, h: f32, bw: f32, bh: f32) -> f32 {
    let k = (bw / w).min(bh / h).min(1.0);
    (w * k).round().max(1.0) / w
}

#[derive(Default)]
struct Queue {
    /// À espera, e sendo feitos.
    asks: Mutex<(Vec<Ask>, Vec<Ask>)>,
    bell: Condvar,
}
pub struct Reader(Arc<Queue>);
impl Reader {
    /// `done` é chamado nas threads de trabalho.
    pub fn new(done: impl Fn(Got) + Send + Sync + 'static) -> Reader {
        let q = Arc::<Queue>::default();
        let done = Arc::new(done);
        for _ in 0..2 {
            let (q, done) = (q.clone(), done.clone());
            std::thread::spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                loop {
                    let ask = {
                        let mut g = q.asks.lock().unwrap();
                        loop {
                            match g.0.pop() {
                                Some(a) => {
                                    g.1.push(a.clone());
                                    break a;
                                }
                                None => g = q.bell.wait(g).unwrap(),
                            }
                        }
                    };
                    let mut photo = read(&ask.path, ask.want);
                    if let Ok(f) = &mut photo {
                        if f.clear {
                            let cell = if matches!(ask.want, Want::Deep(_)) { ask.cell * f.px.w as f32 } else { ask.cell };
                            plate(&mut f.px, cell.max(1.0));
                        }
                    }
                    q.asks.lock().unwrap().1.retain(|a| *a != ask);
                    done(Got { ask, photo });
                }
            });
        }
        Reader(q)
    }
    /// Troca a fila pelo que interessa agora; o primeiro da lista sai primeiro.
    pub fn want(&self, mut v: Vec<Ask>) {
        v.reverse();
        let mut g = self.0.asks.lock().unwrap();
        v.retain(|a| !g.1.contains(a));
        g.0 = v;
        drop(g);
        self.0.bell.notify_all();
    }
}

fn factory() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}
fn number(m: &IWICMetadataQueryReader, name: PCWSTR) -> Option<u32> {
    unsafe {
        let mut v = PROPVARIANT::default();
        m.GetMetadataByName(name, &mut v).ok()?;
        PropVariantToUInt32(&v).ok()
    }
}
/// Paleta e formatos com transparência precisam ser convertidos antes de encolher.
fn may_be_clear(f: &IWICImagingFactory, format: &GUID) -> bool {
    let indexed = [GUID_WICPixelFormat1bppIndexed, GUID_WICPixelFormat2bppIndexed, GUID_WICPixelFormat4bppIndexed, GUID_WICPixelFormat8bppIndexed];
    indexed.contains(format) || unsafe { f.CreateComponentInfo(format).and_then(|c| c.cast::<IWICPixelFormatInfo2>()).and_then(|i| i.SupportsTransparency()) }.is_ok_and(|b| b.as_bool())
}
fn premultiplied(f: &IWICImagingFactory, s: &IWICBitmapSource) -> Result<IWICBitmapSource> {
    unsafe {
        let c = f.CreateFormatConverter()?;
        c.Initialize(s, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        c.cast()
    }
}
fn shrink(f: &IWICImagingFactory, s: &IWICBitmapSource, w: u32, h: u32) -> Result<IWICBitmapSource> {
    unsafe {
        let c = f.CreateBitmapScaler()?;
        c.Initialize(s, w, h, WICBitmapInterpolationModeFant)?;
        c.cast()
    }
}
/// Fotos de celular costumam trazer cores próprias (Display P3); passa para as da tela.
fn colors(f: &IWICImagingFactory, frame: &IWICBitmapFrameDecode, s: &IWICBitmapSource) -> Result<IWICBitmapSource> {
    unsafe {
        let mut n = 0;
        frame.GetColorContexts(&mut [], &mut n)?;
        let mut v = (0..n).map(|_| f.CreateColorContext().map(Some)).collect::<Result<Vec<_>>>()?;
        frame.GetColorContexts(&mut v, &mut n)?;
        let own = |c: &IWICColorContext| c.GetType().is_ok_and(|t| t == WICColorContextProfile || t == WICColorContextExifColorSpace && c.GetExifColorSpace() == Ok(2));
        let from = v.into_iter().flatten().find(own);
        let from = from.ok_or_else(Error::empty)?;
        let to = f.CreateColorContext()?;
        to.InitializeFromExifColorSpace(1)?;
        let t = f.CreateColorTransformer()?;
        t.Initialize(s, &from, &to, &GUID_WICPixelFormat32bppBGRA)?;
        t.cast()
    }
}
fn pixels(s: &IWICBitmapSource) -> Result<Px> {
    unsafe {
        let (mut w, mut h) = (0, 0);
        s.GetSize(&mut w, &mut h)?;
        let mut bgra = vec![0u8; w as usize * h as usize * 4];
        s.CopyPixels(std::ptr::null(), w * 4, &mut bgra)?;
        Ok(Px { w, h, bgra })
    }
}

pub fn read(p: &Path, want: Want) -> Result<Photo> {
    unsafe {
        let f = factory()?;
        let d = f.CreateDecoderFromFilename(&HSTRING::from(p.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let n = d.GetFrameCount()?;
        let size = |x: &IWICBitmapFrameDecode| -> Result<(u32, u32)> {
            let (mut w, mut h) = (0, 0);
            x.GetSize(&mut w, &mut h)?;
            Ok((w, h))
        };
        let mut frame = d.GetFrame(0)?;
        // Um ícone traz vários tamanhos; interessa o maior.
        if ext == "ico" {
            for i in 1..n {
                let x = d.GetFrame(i)?;
                if size(&x)?.0 > size(&frame)?.0 {
                    frame = x;
                }
            }
        }
        let moves = ext == "gif" && n > 1;
        let (w, h) = size(&frame)?;
        if w == 0 || h == 0 {
            return Err(Error::empty());
        }
        // Nos formatos novos o próprio leitor do Windows já entrega a foto de pé.
        let own = ["heic", "heif", "avif", "jxl"].contains(&ext.as_str());
        let way = if own { 1 } else { frame.GetMetadataQueryReader().ok().and_then(|m| number(&m, w!("System.Photo.Orientation"))).unwrap_or(1) };
        let (ow, oh) = if way >= 5 { (h, w) } else { (w, h) };
        let (tw, th) = match want {
            Want::Fit(bw, bh) => {
                let k = fit_scale(ow as f32, oh as f32, bw as f32, bh as f32);
                ((w as f32 * k).round().max(1.0) as u32, (h as f32 * k).round().max(1.0) as u32)
            }
            Want::Deep(mut by) => {
                while w as u64 * h as u64 / (by as u64 * by as u64) > MOST {
                    by *= 2;
                }
                (w.div_ceil(by), h.div_ceil(by))
            }
        };
        let raw: IWICBitmapSource = frame.cast()?;
        let clear = may_be_clear(&f, &raw.GetPixelFormat()?);
        let small = (tw, th) != (w, h);
        // Encolher antes é bem mais rápido, mas com transparência sujaria as bordas.
        let s = if clear {
            let s = premultiplied(&f, &colors(&f, &frame, &raw).unwrap_or(raw))?;
            if small { shrink(&f, &s, tw, th)? } else { s }
        } else {
            let s = if small { shrink(&f, &raw, tw, th).or_else(|_| shrink(&f, &premultiplied(&f, &raw)?, tw, th))? } else { raw };
            premultiplied(&f, &colors(&f, &frame, &s).unwrap_or(s))?
        };
        let px = pixels(&s)?;
        let clear = clear && px.bgra.iter().skip(3).step_by(4).any(|a| *a < 255);
        Ok(Photo { w: ow, h: oh, px: turn(px, way), clear, moves })
    }
}

/// Põe de pé conforme o número que a câmera gravou (de 1 a 8).
pub fn turn(p: Px, way: u32) -> Px {
    if !(2..=8).contains(&way) {
        return p;
    }
    let (w, h) = (p.w as usize, p.h as usize);
    let (nw, nh) = if way >= 5 { (h, w) } else { (w, h) };
    let mut out = vec![0u8; p.bgra.len()];
    for y in 0..nh {
        for x in 0..nw {
            let (sx, sy) = match way {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            let (a, b) = ((y * nw + x) * 4, (sy * w + sx) * 4);
            out[a..a + 4].copy_from_slice(&p.bgra[b..b + 4]);
        }
    }
    Px { w: nw as u32, h: nh as u32, bgra: out }
}

/// Um xadrez cinza por trás do que é transparente, para se ver tanto o claro quanto o escuro.
pub fn plate(p: &mut Px, cell: f32) {
    let w = p.w as usize;
    for (i, c) in p.bgra.chunks_exact_mut(4).enumerate() {
        let a = c[3] as u32;
        if a == 255 {
            continue;
        }
        let odd = ((i % w) as f32 / cell) as u32 + ((i / w) as f32 / cell) as u32;
        let g = if odd % 2 == 0 { 0x9c } else { 0x8a };
        for v in &mut c[..3] {
            *v = (*v as u32 + g * (255 - a) / 255).min(255) as u8;
        }
        c[3] = 255;
    }
}

/// Um quadro inteiro de uma animação, e quanto ele dura.
pub struct Frame {
    pub px: Px,
    pub ms: u32,
}
/// Os quadros de um GIF, feitos um pouco antes da hora. Para quando ninguém mais recebe.
pub fn reel(p: &Path) -> Receiver<Frame> {
    let (tx, rx) = sync_channel(2);
    let p = p.to_path_buf();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let _ = play(&p, |f| tx.send(f).is_ok());
    });
    rx
}
fn play(p: &Path, mut show: impl FnMut(Frame) -> bool) -> Result<()> {
    unsafe {
        let f = factory()?;
        // Da memória, para não segurar o arquivo enquanto a animação roda.
        let bytes = std::fs::read(p).map_err(|_| Error::empty())?;
        let s = SHCreateMemStream(Some(&bytes)).ok_or_else(Error::empty)?;
        drop(bytes);
        let d = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let m = d.GetMetadataQueryReader()?;
        let (w, h) = (number(&m, w!("/logscrdesc/Width")).unwrap_or(0) as usize, number(&m, w!("/logscrdesc/Height")).unwrap_or(0) as usize);
        let n = d.GetFrameCount()?;
        if w == 0 || h == 0 || n == 0 {
            return Err(Error::empty());
        }
        loop {
            let mut canvas = vec![0u8; w * h * 4];
            for i in 0..n {
                let x = d.GetFrame(i)?;
                let q = x.GetMetadataQueryReader()?;
                let get = |n: PCWSTR| number(&q, n).unwrap_or(0) as usize;
                let (left, top) = (get(w!("/imgdesc/Left")), get(w!("/imgdesc/Top")));
                let (delay, after) = (get(w!("/grctlext/Delay")), get(w!("/grctlext/Disposal")));
                let part = pixels(&premultiplied(&f, &x.cast()?)?)?;
                let before = (after == 3).then(|| canvas.clone());
                let (pw, ph) = (part.w as usize, part.h as usize);
                let spots = |y: usize| (0..pw).filter(move |x| left + x < w && top + y < h).map(move |x| (((top + y) * w + left + x) * 4, (y * pw + x) * 4));
                for (to, from) in (0..ph).flat_map(spots) {
                    if part.bgra[from + 3] > 0 {
                        canvas[to..to + 4].copy_from_slice(&part.bgra[from..from + 4]);
                    }
                }
                // Como nos navegadores: sem tempo marcado, um décimo de segundo.
                let ms = if delay <= 1 { 100 } else { delay as u32 * 10 };
                if !show(Frame { px: Px { w: w as u32, h: h as u32, bgra: canvas.clone() }, ms }) {
                    return Ok(());
                }
                match (after, before) {
                    (2, _) => (0..ph).flat_map(spots).for_each(|(to, _)| canvas[to..to + 4].fill(0)),
                    (3, Some(b)) => canvas = b,
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uma foto de teste gravada pelo próprio Windows, com a posição da câmera marcada.
    fn write(p: &Path, kind: &GUID, w: u32, h: u32, way: Option<u16>, bgra: &[u8]) {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let f = factory().unwrap();
            let s = f.CreateStream().unwrap();
            s.InitializeFromFilename(&HSTRING::from(p.as_os_str()), windows::Win32::Foundation::GENERIC_WRITE.0).unwrap();
            let e = f.CreateEncoder(kind, std::ptr::null()).unwrap();
            e.Initialize(&s, WICBitmapEncoderNoCache).unwrap();
            let mut x = None;
            e.CreateNewFrame(&mut x, std::ptr::null_mut()).unwrap();
            let x = x.unwrap();
            x.Initialize(None).unwrap();
            x.SetSize(w, h).unwrap();
            let src = f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGRA, w * 4, bgra).unwrap();
            let mut format = GUID_WICPixelFormat32bppBGRA;
            x.SetPixelFormat(&mut format).unwrap();
            if let Some(n) = way {
                x.GetMetadataQueryWriter().unwrap().SetMetadataByName(w!("/app1/ifd/{ushort=274}"), &PROPVARIANT::from(n)).unwrap();
            }
            let c = f.CreateFormatConverter().unwrap();
            c.Initialize(&src, &format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).unwrap();
            x.WriteSource(&c, std::ptr::null()).unwrap();
            x.Commit().unwrap();
            e.Commit().unwrap();
        }
    }
    fn dir() -> PathBuf {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let d = std::env::temp_dir().join(format!("smooth-photos-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn foto_deitada_aparece_de_pe_e_no_tamanho_pedido() {
        let d = dir();
        let p = d.join("deitada.jpg");
        // Metade esquerda vermelha, direita azul; a câmera diz para girar à direita.
        let (w, h) = (800u32, 400u32);
        let px: Vec<u8> = (0..w * h).flat_map(|i| if i % w < w / 2 { [0, 0, 255, 255] } else { [255, 0, 0, 255] }).collect();
        write(&p, &GUID_ContainerFormatJpeg, w, h, Some(6), &px);
        let before = std::fs::read(&p).unwrap();
        let f = read(&p, Want::Fit(200, 200)).unwrap();
        assert_eq!((f.w, f.h), (400, 800));
        assert_eq!((f.px.w, f.px.h), (100, 200));
        let at = |x: usize, y: usize| &f.px.bgra[(y * 100 + x) * 4..][..4];
        // De pé, o vermelho fica em cima.
        assert!(at(50, 20)[2] > 200 && at(50, 20)[0] < 60, "{:?}", at(50, 20));
        assert!(at(50, 180)[0] > 200 && at(50, 180)[2] < 60, "{:?}", at(50, 180));
        assert!(!f.clear && !f.moves);
        let f = read(&p, Want::Deep(1)).unwrap();
        assert_eq!((f.px.w, f.px.h), (400, 800));
        assert_eq!((read(&p, Want::Deep(4)).unwrap().px.w, before), (100, std::fs::read(&p).unwrap()));
        // Pequena não cresce.
        assert_eq!(read(&p, Want::Fit(3000, 3000)).unwrap().px.w, 400);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn transparencia_e_arquivo_estragado() {
        let d = dir();
        let p = d.join("logo.png");
        let px: Vec<u8> = (0..64 * 64).flat_map(|i| if i % 64 < 32 { [0, 0, 0, 0] } else { [10, 20, 30, 255] }).collect();
        write(&p, &GUID_ContainerFormatPng, 64, 64, None, &px);
        let mut f = read(&p, Want::Fit(500, 500)).unwrap();
        assert!(f.clear);
        assert_eq!(f.px.bgra[..4], [0, 0, 0, 0]);
        plate(&mut f.px, 8.0);
        assert_eq!(f.px.bgra[..4], [0x9c, 0x9c, 0x9c, 255]);
        assert_eq!(f.px.bgra[40 * 4..][..4], [10, 20, 30, 255]);
        std::fs::write(d.join("ruim.jpg"), "isto não é uma foto").unwrap();
        assert!(read(&d.join("ruim.jpg"), Want::Fit(10, 10)).is_err());
        assert!(read(&d.join("nada.jpg"), Want::Fit(10, 10)).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn todas_as_posicoes_da_camera() {
        // Letras em 3x2: ABC / DEF.
        let p = Px { w: 3, h: 2, bgra: b"ABCDEF".iter().flat_map(|c| [*c; 4]).collect() };
        let see = |way| -> String { turn(p.clone(), way).bgra.iter().step_by(4).map(|c| *c as char).collect() };
        let all = [(1, "ABCDEF"), (2, "CBAFED"), (3, "FEDCBA"), (4, "DEFABC"), (5, "ADBECF"), (6, "DAEBFC"), (7, "FCEBDA"), (8, "CFBEAD")];
        all.iter().for_each(|(way, s)| assert_eq!(see(*way), *s, "{way}"));
    }
    #[test]
    fn gif_anda_e_recomeca() {
        // Dois quadros de 2x1: o segundo só cobre o ponto da direita.
        let d = dir();
        let p = d.join("anda.gif");
        let mut g = b"GIF89a".to_vec();
        g.extend([2, 0, 1, 0, 0x80, 0, 0, 255, 0, 0, 0, 0, 255]);
        g.extend([0x21, 0xf9, 4, 4, 5, 0, 0, 0, 0x2c, 0, 0, 0, 0, 2, 0, 1, 0, 0, 2, 2, 0x04, 0x0a, 0]);
        g.extend([0x21, 0xf9, 4, 4, 0, 0, 0, 0, 0x2c, 1, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x4c, 0x01, 0, 0x3b]);
        std::fs::write(&p, g).unwrap();
        assert!(read(&p, Want::Fit(9, 9)).unwrap().moves);
        let r = reel(&p);
        let v: Vec<Frame> = (0..3).map(|_| r.recv_timeout(std::time::Duration::from_secs(5)).unwrap()).collect();
        let (red, blue) = ([0, 0, 255, 255], [255, 0, 0, 255]);
        assert_eq!((v[0].ms, v[1].ms), (50, 100));
        assert_eq!(v[0].px.bgra[..4], red);
        assert_eq!((&v[1].px.bgra[..4], &v[1].px.bgra[4..]), (&red[..], &blue[..]));
        assert_eq!(v[2].px, v[0].px);
        std::fs::remove_dir_all(d).unwrap();
    }
}
