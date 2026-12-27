//! Lê o que está escrito numa imagem, com o leitor que já vem no Windows.
use smooth_base::tr;
use smooth_base::pic::Image;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

/// Bloqueia: chamar fora da thread da janela.
pub fn read(img: &Image) -> std::result::Result<String, String> {
    let go = || -> windows::core::Result<Option<String>> {
        let Ok(e) = OcrEngine::TryCreateFromUserProfileLanguages() else { return Ok(None) };
        let w = DataWriter::new()?;
        w.WriteBytes(&img.px)?;
        let b = SoftwareBitmap::CreateCopyFromBuffer(&w.DetachBuffer()?, BitmapPixelFormat::Bgra8, img.w as i32, img.h as i32)?;
        let r = e.RecognizeAsync(&b)?.join()?;
        let mut v = vec![];
        for l in r.Lines()? {
            v.push(l.Text()?.to_string_lossy());
        }
        Ok(Some(v.join("\n")))
    };
    let most = OcrEngine::MaxImageDimension().unwrap_or(2600);
    if img.w > most || img.h > most {
        return Err(tr!("A imagem é grande demais para ler; recorte antes").into());
    }
    match go() {
        Ok(Some(s)) => Ok(s),
        Ok(None) => Err(tr!("Falta o leitor de texto do seu idioma no Windows").into()),
        Err(e) => Err(tr!("Não foi possível ler: {}", e.message())),
    }
}
