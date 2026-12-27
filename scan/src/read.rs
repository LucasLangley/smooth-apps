//! Lê o que está escrito numa página, com o leitor que já vem no Windows. Nada sai do computador.
use crate::page::shrink;
use smooth_base::pic::Image;
use smooth_base::tr;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

/// Uma palavra e onde ela está: x, y, largura e altura, de 0 a 1 na página.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub r: [f32; 4],
}
pub type Lines = Vec<Vec<Word>>;
/// Letras maiores que isto não ajudam o leitor, só demoram.
const LONG: u32 = 3600;

pub fn able() -> bool {
    OcrEngine::TryCreateFromUserProfileLanguages().is_ok()
}
/// Bloqueia: chamar fora da thread da janela.
pub fn read(img: &Image) -> Result<Lines, String> {
    let Ok(e) = OcrEngine::TryCreateFromUserProfileLanguages() else { return Err(tr!("Falta o leitor de texto do seu idioma no Windows").into()) };
    let i = shrink(img, OcrEngine::MaxImageDimension().unwrap_or(2600).min(LONG));
    let go = || -> windows::core::Result<Lines> {
        let w = DataWriter::new()?;
        w.WriteBytes(&i.px)?;
        let b = SoftwareBitmap::CreateCopyFromBuffer(&w.DetachBuffer()?, BitmapPixelFormat::Bgra8, i.w as i32, i.h as i32)?;
        let (w, h) = (i.w as f32, i.h as f32);
        let mut v = vec![];
        for l in e.RecognizeAsync(&b)?.join()?.Lines()? {
            let mut line = vec![];
            for q in l.Words()? {
                let r = q.BoundingRect()?;
                line.push(Word { text: q.Text()?.to_string_lossy(), r: [r.X / w, r.Y / h, r.Width / w, r.Height / h] });
            }
            v.push(line);
        }
        Ok(v)
    };
    go().map_err(|e| tr!("Não foi possível ler: {}", e.message()))
}
pub fn plain(v: &Lines) -> String {
    v.iter().map(|l| l.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\r\n")
}
