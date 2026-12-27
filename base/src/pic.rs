//! Uma imagem na memória: abrir, salvar, recortar e passar pela área de transferência.
use crate::tr;
use crate::ops;
use smooth_compose::Bitmap;
use std::path::Path;
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5};
use windows::Win32::UI::Shell::SHCreateMemStream;

#[derive(Clone, PartialEq)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    /// BGRA com as cores já multiplicadas pela transparência.
    pub px: Vec<u8>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Png,
    Jpeg,
    Bmp,
}
impl Format {
    pub fn of(p: &Path) -> Format {
        match p.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
            Some("jpg" | "jpeg" | "jfif") => Format::Jpeg,
            Some("bmp" | "dib") => Format::Bmp,
            _ => Format::Png,
        }
    }
}
fn factory() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}
/// Acima disto a placa de vídeo não guarda numa peça só.
pub const MOST: u32 = 16_000;

impl Image {
    pub fn new(w: u32, h: u32, bgra: [u8; 4]) -> Image {
        Image { w, h, px: bgra.iter().copied().cycle().take((w * h * 4) as usize).collect() }
    }
    pub fn bitmap(&self) -> Rc<Bitmap> {
        Bitmap::new(self.w, self.h, self.px.clone())
    }
    fn decode(d: IWICBitmapDecoder) -> Result<Image> {
        unsafe {
            let f = factory()?;
            let c = f.CreateFormatConverter()?;
            let frame = d.GetFrame(0)?;
            let (mut w, mut h) = (0, 0);
            frame.GetSize(&mut w, &mut h)?;
            if w == 0 || h == 0 || w > MOST || h > MOST {
                return Err(Error::new(E_FAIL, tr!("A imagem é grande demais")));
            }
            c.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let mut px = vec![0; (w * h * 4) as usize];
            c.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
            Ok(Image { w, h, px })
        }
    }
    pub fn read(b: &[u8]) -> Result<Image> {
        unsafe {
            let s = SHCreateMemStream(Some(b)).ok_or(Error::from(E_OUTOFMEMORY))?;
            Self::decode(factory()?.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?)
        }
    }
    pub fn load(p: &Path) -> std::result::Result<Image, String> {
        let b = std::fs::read(p).map_err(|e| e.to_string())?;
        Self::read(&b).map_err(|e| if e.code() == E_FAIL { e.message() } else { tr!("Este arquivo não é uma imagem que o Windows saiba abrir").into() })
    }
    pub fn encode(&self, to: Format) -> Result<Vec<u8>> {
        self.encode_at(to, 0.93)
    }
    /// `fine`: o quanto o JPEG guarda, de 0 a 1.
    pub fn encode_at(&self, to: Format, fine: f32) -> Result<Vec<u8>> {
        unsafe {
            let f = factory()?;
            let s = SHCreateMemStream(None).ok_or(Error::from(E_OUTOFMEMORY))?;
            let (kind, mut format) = match to {
                Format::Png => (GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA),
                Format::Jpeg => (GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR),
                Format::Bmp => (GUID_ContainerFormatBmp, GUID_WICPixelFormat24bppBGR),
            };
            let flat;
            // Sem transparência no arquivo, o que é transparente fica branco.
            let px = if to == Format::Png {
                &self.px
            } else {
                flat = self.px.chunks_exact(4).flat_map(|c| { let r = 255 - c[3]; [c[0].saturating_add(r), c[1].saturating_add(r), c[2].saturating_add(r), 255] }).collect::<Vec<u8>>();
                &flat
            };
            let e = f.CreateEncoder(&kind, std::ptr::null())?;
            e.Initialize(&s, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            let mut bag = None;
            e.CreateNewFrame(&mut frame, &mut bag)?;
            let (frame, bag) = (frame.ok_or(Error::from(E_FAIL))?, bag);
            if let (Format::Jpeg, Some(b)) = (to, &bag) {
                let mut n: Vec<u16> = "ImageQuality".encode_utf16().chain([0]).collect();
                let q = StructuredStorage::PROPBAG2 { pstrName: PWSTR(n.as_mut_ptr()), ..Default::default() };
                let _ = b.Write(1, &q, &windows::Win32::System::Variant::VARIANT::from(fine));
            }
            frame.Initialize(bag.as_ref())?;
            frame.SetSize(self.w, self.h)?;
            frame.SetPixelFormat(&mut format)?;
            let src = f.CreateBitmapFromMemory(self.w, self.h, &GUID_WICPixelFormat32bppPBGRA, self.w * 4, px)?;
            let c = f.CreateFormatConverter()?;
            c.Initialize(&src, &format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            frame.WriteSource(&c, std::ptr::null())?;
            frame.Commit()?;
            e.Commit()?;
            let mut n = 0;
            s.Seek(0, STREAM_SEEK_END, Some(&mut n))?;
            s.Seek(0, STREAM_SEEK_SET, None)?;
            let mut b = vec![0u8; n as usize];
            let mut got = 0;
            s.Read(b.as_mut_ptr() as _, b.len() as u32, Some(&mut got)).ok()?;
            b.truncate(got as usize);
            Ok(b)
        }
    }
    pub fn save(&self, p: &Path) -> std::result::Result<(), String> {
        let b = self.encode(Format::of(p)).map_err(|e| e.message())?;
        std::fs::write(p, b).map_err(|e| if e.kind() == std::io::ErrorKind::PermissionDenied { tr!("O Windows não deixou salvar aí").into() } else { e.to_string() })
    }
    /// O pedaço que cai dentro da imagem.
    pub fn crop(&self, x: i32, y: i32, w: i32, h: i32) -> Option<Image> {
        let (a, b) = (x.clamp(0, self.w as i32), y.clamp(0, self.h as i32));
        let (c, d) = ((x + w).clamp(0, self.w as i32), (y + h).clamp(0, self.h as i32));
        if c <= a || d <= b {
            return None;
        }
        let row = self.w as usize * 4;
        let px = (b..d).flat_map(|l| { let o = l as usize * row; &self.px[o + a as usize * 4..o + c as usize * 4] }).copied().collect();
        Some(Image { w: (c - a) as u32, h: (d - b) as u32, px })
    }
    /// Põe `other` por cima, com a transparência dela. `cover`: troca tudo, sem misturar.
    pub fn put(&mut self, other: &Image, x: i32, y: i32, cover: bool) {
        for l in 0..other.h as i32 {
            let ty = y + l;
            if ty < 0 || ty >= self.h as i32 {
                continue;
            }
            for c in 0..other.w as i32 {
                let tx = x + c;
                if tx < 0 || tx >= self.w as i32 {
                    continue;
                }
                let s = &other.px[((l as u32 * other.w + c as u32) * 4) as usize..][..4];
                let t = &mut self.px[((ty as u32 * self.w + tx as u32) * 4) as usize..][..4];
                if cover || s[3] == 255 {
                    t.copy_from_slice(s);
                } else if s[3] > 0 {
                    let k = 255 - s[3] as u32;
                    for i in 0..4 {
                        t[i] = (s[i] as u32 + (t[i] as u32 * k + 127) / 255).min(255) as u8;
                    }
                }
            }
        }
    }
    /// Outro tamanho, com a suavização do Windows.
    pub fn resize(&self, w: u32, h: u32) -> Result<Image> {
        let (w, h) = (w.clamp(1, MOST), h.clamp(1, MOST));
        unsafe {
            let f = factory()?;
            let src = f.CreateBitmapFromMemory(self.w, self.h, &GUID_WICPixelFormat32bppPBGRA, self.w * 4, &self.px)?;
            let s = f.CreateBitmapScaler()?;
            s.Initialize(&src, w, h, if w > self.w * 3 { WICBitmapInterpolationModeCubic } else { WICBitmapInterpolationModeFant })?;
            let mut px = vec![0; (w * h * 4) as usize];
            s.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
            Ok(Image { w, h, px })
        }
    }
    fn remap(&self, w: u32, h: u32, from: impl Fn(u32, u32) -> (u32, u32)) -> Image {
        let mut px = Vec::with_capacity(self.px.len());
        for y in 0..h {
            for x in 0..w {
                let (a, b) = from(x, y);
                let i = ((b * self.w + a) * 4) as usize;
                px.extend_from_slice(&self.px[i..i + 4]);
            }
        }
        Image { w, h, px }
    }
    /// Um quarto de volta, para a direita ou para a esquerda.
    pub fn turn(&self, right: bool) -> Image {
        let (w, h) = (self.w, self.h);
        self.remap(h, w, |x, y| if right { (y, h - 1 - x) } else { (w - 1 - y, x) })
    }
    /// Espelha: de lado, ou de cabeça para baixo.
    pub fn flip(&self, across: bool) -> Image {
        let (w, h) = (self.w, self.h);
        self.remap(w, h, |x, y| if across { (w - 1 - x, y) } else { (x, h - 1 - y) })
    }
    pub fn clear(&self) -> bool {
        self.px.chunks_exact(4).any(|c| c[3] < 255)
    }
    /// Enche de uma cor a mancha em volta do ponto. Devolve o que mudou: x, y, largura, altura.
    pub fn pour(&mut self, x: u32, y: u32, col: [u8; 4], slack: i32) -> Option<(i32, i32, i32, i32)> {
        let (w, h) = (self.w as i32, self.h as i32);
        let at = |x: i32, y: i32| ((y * w + x) * 4) as usize;
        let seed: [u8; 4] = self.px[at(x as i32, y as i32)..][..4].try_into().ok()?;
        if seed == col {
            return None;
        }
        let mut done = vec![false; (w * h) as usize];
        let like = |px: &[u8], i: usize| (0..4).all(|c| (px[i + c] as i32 - seed[c] as i32).abs() <= slack);
        let mut todo = vec![(x as i32, y as i32)];
        let mut b = (x as i32, y as i32, x as i32, y as i32);
        while let Some((x, y)) = todo.pop() {
            if done[(y * w + x) as usize] || !like(&self.px, at(x, y)) {
                continue;
            }
            let (mut l, mut r) = (x, x);
            while l > 0 && !done[(y * w + l - 1) as usize] && like(&self.px, at(l - 1, y)) {
                l -= 1;
            }
            while r + 1 < w && !done[(y * w + r + 1) as usize] && like(&self.px, at(r + 1, y)) {
                r += 1;
            }
            for x in l..=r {
                done[(y * w + x) as usize] = true;
                self.px[at(x, y)..][..4].copy_from_slice(&col);
            }
            b = (b.0.min(l), b.1.min(y), b.2.max(r), b.3.max(y));
            for ny in [y - 1, y + 1] {
                if ny < 0 || ny >= h {
                    continue;
                }
                let mut open = false;
                for x in l..=r {
                    let ok = !done[(ny * w + x) as usize] && like(&self.px, at(x, ny));
                    if ok && !open {
                        todo.push((x, ny));
                    }
                    open = ok;
                }
            }
        }
        Some((b.0, b.1, b.2 - b.0 + 1, b.3 - b.1 + 1))
    }
    /// Troca por quadrados da cor média, para esconder o que está escrito.
    pub fn blocks(&self, side: u32) -> Image {
        let mut o = self.clone();
        let side = side.max(1);
        for by in (0..self.h).step_by(side as usize) {
            for bx in (0..self.w).step_by(side as usize) {
                let (w, h) = (side.min(self.w - bx), side.min(self.h - by));
                let mut sum = [0u32; 4];
                for y in by..by + h {
                    for x in bx..bx + w {
                        let i = ((y * self.w + x) * 4) as usize;
                        (0..4).for_each(|c| sum[c] += self.px[i + c] as u32);
                    }
                }
                let n = w * h;
                let c = sum.map(|s| (s / n) as u8);
                for y in by..by + h {
                    for x in bx..bx + w {
                        let i = ((y * self.w + x) * 4) as usize;
                        self::copy(&mut o.px[i..i + 4], &c);
                    }
                }
            }
        }
        o
    }
    /// Copia: em PNG para quem entende transparência, e do jeito antigo para os outros.
    pub fn copy(&self, h: HWND) -> Result<()> {
        let png = self.encode(Format::Png)?;
        if ops::pretend() {
            ops::HELD_IMAGE.with_borrow_mut(|v| *v = Some(png));
            return Ok(());
        }
        let head = BITMAPV5HEADER {
            bV5Size: size_of::<BITMAPV5HEADER>() as u32,
            bV5Width: self.w as i32,
            bV5Height: self.h as i32,
            bV5Planes: 1,
            bV5BitCount: 32,
            bV5Compression: BI_BITFIELDS,
            bV5SizeImage: self.w * self.h * 4,
            bV5RedMask: 0xff0000,
            bV5GreenMask: 0xff00,
            bV5BlueMask: 0xff,
            bV5AlphaMask: 0xff000000,
            bV5CSType: 0x73524742, // sRGB
            bV5Intent: 4,
            ..Default::default()
        };
        // As linhas vão de baixo para cima, e as cores sem a transparência embutida.
        let mut dib = unsafe { std::slice::from_raw_parts(&head as *const _ as *const u8, size_of::<BITMAPV5HEADER>()) }.to_vec();
        for l in self.px.chunks_exact(self.w as usize * 4).rev() {
            for c in l.chunks_exact(4) {
                let a = c[3] as u32;
                let un = |v: u8| if a == 0 { 0 } else { (v as u32 * 255 / a).min(255) as u8 };
                dib.extend([un(c[0]), un(c[1]), un(c[2]), c[3]]);
            }
        }
        unsafe {
            let own = |b: &[u8]| -> Result<HANDLE> {
                let g = GlobalAlloc(GMEM_MOVEABLE, b.len())?;
                std::ptr::copy_nonoverlapping(b.as_ptr(), GlobalLock(g) as *mut u8, b.len());
                let _ = GlobalUnlock(g);
                Ok(HANDLE(g.0))
            };
            OpenClipboard(Some(h))?;
            let r = (|| {
                EmptyClipboard()?;
                SetClipboardData(RegisterClipboardFormatW(w!("PNG")), Some(own(&png)?))?;
                SetClipboardData(CF_DIBV5.0 as u32, Some(own(&dib)?)).map(|_| ())
            })();
            let _ = CloseClipboard();
            r
        }
    }
    pub fn paste() -> Option<Image> {
        if ops::pretend() {
            return ops::HELD_IMAGE.with_borrow(|v| v.as_ref().and_then(|b| Self::read(b).ok()));
        }
        unsafe {
            OpenClipboard(None).ok()?;
            let get = |f: u32| -> Option<Vec<u8>> {
                let g = HGLOBAL(GetClipboardData(f).ok()?.0);
                let p = GlobalLock(g) as *const u8;
                if p.is_null() {
                    return None;
                }
                let v = std::slice::from_raw_parts(p, GlobalSize(g)).to_vec();
                let _ = GlobalUnlock(g);
                Some(v)
            };
            let (png, dib) = (get(RegisterClipboardFormatW(w!("PNG"))), get(CF_DIB.0 as u32));
            let _ = CloseClipboard();
            png.and_then(|b| Self::read(&b).ok()).or_else(|| {
                // Um DIB é um BMP sem o cabeçalho do arquivo.
                let d = dib?;
                let u = |i: usize| Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?));
                let (head, bits, how, colors) = (u(0)?, *d.get(14)? as u32, u(16)?, u(32)?);
                let table = if colors > 0 { colors * 4 } else if bits <= 8 { 4 << bits } else { 0 } + if how == 3 && head == 40 { 12 } else { 0 };
                let mut b = b"BM".to_vec();
                b.extend((d.len() as u32 + 14).to_le_bytes());
                b.extend([0; 4]);
                b.extend((14 + head + table).to_le_bytes());
                b.extend(d);
                Self::read(&b).ok()
            })
        }
    }
}
fn copy(to: &mut [u8], from: &[u8]) {
    to.copy_from_slice(from);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Image {
        let px = (0..20 * 10).flat_map(|i| [(i % 20 * 12) as u8, (i / 20 * 25) as u8, 90, 255]).collect();
        Image { w: 20, h: 10, px }
    }
    #[test]
    fn vai_e_volta() {
        unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); }
        let mut i = sample();
        i.px[..4].copy_from_slice(&[0, 0, 0, 0]);
        assert!(Image::read(&i.encode(Format::Png).unwrap()).unwrap() == i);
        let b = Image::read(&i.encode(Format::Bmp).unwrap()).unwrap();
        assert_eq!((&b.px[..4], &b.px[4..8]), (&[255u8; 4][..], &i.px[4..8]));
        let j = Image::read(&i.encode(Format::Jpeg).unwrap()).unwrap();
        assert_eq!((j.w, j.h), (20, 10));
        assert!(Image::read(b"nada disso").is_err());
        let r = i.resize(10, 5).unwrap();
        assert_eq!((r.w, r.h, r.px.len()), (10, 5, 200));
    }
    #[test]
    fn recorta_e_junta() {
        let i = sample();
        let c = i.crop(-5, 2, 10, 100).unwrap();
        assert_eq!((c.w, c.h, &c.px[..4]), (5, 8, &i.px[2 * 80..2 * 80 + 4]));
        assert!(i.crop(30, 0, 5, 5).is_none());
        let mut a = Image::new(4, 4, [0, 0, 0, 255]);
        a.put(&Image::new(2, 2, [100, 100, 100, 128]), 3, 3, false);
        assert_eq!((&a.px[60..64], &a.px[56..60]), (&[100u8, 100, 100, 255][..], &[0u8, 0, 0, 255][..]));
        let t = i.turn(true);
        assert_eq!((t.w, t.h, &t.px[36..40]), (10, 20, &i.px[..4]));
        assert!(t.turn(false) == i && i.flip(true).flip(true) == i && i.flip(false).flip(false) == i);
        // A tinta para na parede e não passa pela quina.
        let mut a = Image::new(5, 5, [255; 4]);
        for k in 0..5 { a.px[((k * 5 + 2) * 4) as usize..][..4].copy_from_slice(&[0, 0, 0, 255]); }
        assert_eq!(a.pour(0, 0, [9, 9, 9, 255], 10), Some((0, 0, 2, 5)));
        assert_eq!((a.px[4], a.px[12], a.px[8]), (9, 255, 0));
        assert_eq!(a.pour(0, 0, [9, 9, 9, 255], 0), None);
        let q = i.blocks(10);
        assert_eq!(&q.px[..4], &q.px[9 * 4 + 9 * 80..][..4]);
    }
}
