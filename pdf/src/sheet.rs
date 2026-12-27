//! As páginas desenhadas pelo leitor de PDF que já vem no Windows.
use smooth_base::pic::Image;
use windows::core::*;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Graphics::Imaging::BitmapEncoder;
use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
use windows::UI::Color;

pub struct Sheets(PdfDocument);
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bad {
    /// Pede senha, ou a senha não serviu.
    Locked,
    Broken,
}
/// Uma página não passa disto, para não encher a memória.
const MOST: f64 = 16_000_000.0;

impl Sheets {
    /// Bloqueia: chamar fora da thread da janela.
    pub fn open(b: &[u8], key: &str) -> std::result::Result<Sheets, Bad> {
        let go = || -> Result<PdfDocument> {
            let s = InMemoryRandomAccessStream::new()?;
            let w = DataWriter::CreateDataWriter(&s.GetOutputStreamAt(0)?)?;
            w.WriteBytes(b)?;
            w.StoreAsync()?.join()?;
            w.FlushAsync()?.join()?;
            PdfDocument::LoadFromStreamWithPasswordAsync(&s, &HSTRING::from(key))?.join()
        };
        // ERROR_WRONG_PASSWORD
        go().map(Sheets).map_err(|e| if e.code().0 as u32 == 0x8007_052b { Bad::Locked } else { Bad::Broken })
    }
    /// O tamanho de uma página, em pontos da tela a 100%.
    pub fn size(&self, i: usize) -> Option<(f32, f32)> {
        let s = self.0.GetPage(i as u32).and_then(|p| p.Size()).ok()?;
        (s.Width >= 1.0 && s.Height >= 1.0).then_some((s.Width, s.Height))
    }
    pub fn sizes(&self) -> Vec<(f32, f32)> {
        (0..self.0.PageCount().unwrap_or(0)).map(|i| self.size(i as usize).unwrap_or((816.0, 1056.0))).collect()
    }
    /// `night`: papel escuro e letra clara, com os tons no lugar.
    pub fn draw(&self, i: usize, wide: u32, night: bool) -> Result<Image> {
        let p = self.0.GetPage(i as u32)?;
        let s = p.Size()?;
        let ratio = (s.Height / s.Width.max(1.0)) as f64;
        let w = (wide as f64).min((MOST / ratio.max(0.01)).sqrt()).max(1.0);
        let o = PdfPageRenderOptions::new()?;
        o.SetDestinationWidth(w as u32)?;
        o.SetDestinationHeight(((w * ratio) as u32).max(1))?;
        o.SetBackgroundColor(Color { A: 255, R: 255, G: 255, B: 255 })?;
        o.SetBitmapEncoderId(BitmapEncoder::BmpEncoderId()?)?;
        let m = InMemoryRandomAccessStream::new()?;
        p.RenderWithOptionsToStreamAsync(&m, &o)?.join()?;
        let n = m.Size()? as u32;
        let r = DataReader::CreateDataReader(&m.GetInputStreamAt(0)?)?;
        r.LoadAsync(n)?.join()?;
        let mut b = vec![0; n as usize];
        r.ReadBytes(&mut b)?;
        let mut img = Image::read(&b)?;
        for c in img.px.as_chunks_mut::<4>().0 {
            if night {
                let (hi, lo) = (c[0].max(c[1]).max(c[2]) as i32, c[0].min(c[1]).min(c[2]) as i32);
                // Do branco ao preto vira do cinza escuro ao claro.
                for x in &mut c[..3] {
                    *x = (26 + (*x as i32 + 255 - hi - lo) * 214 / 255) as u8;
                }
            }
            c[3] = 255;
        }
        Ok(img)
    }
}
