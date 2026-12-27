//! Imprime pela janela de impressão do Windows.
use smooth_base::tr;
use crate::sheet::Sheets;
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::Controls::Dialogs::*;

pub struct Job {
    dc: isize,
    from: usize,
    to: usize,
    copies: usize,
}
/// Tem um laço só dela: chamar por `Desk::modal`.
pub fn ask(h: HWND, pages: usize) -> Option<Job> {
    let most = pages.min(u16::MAX as usize) as u16;
    let mut d = PRINTDLGW {
        lStructSize: size_of::<PRINTDLGW>() as u32,
        hwndOwner: h,
        Flags: PD_RETURNDC | PD_NOSELECTION | PD_USEDEVMODECOPIESANDCOLLATE,
        nFromPage: 1,
        nToPage: most,
        nMinPage: 1,
        nMaxPage: most,
        nCopies: 1,
        ..Default::default()
    };
    unsafe {
        if !PrintDlgW(&mut d).as_bool() {
            return None;
        }
        for g in [d.hDevMode, d.hDevNames] {
            if !g.is_invalid() {
                let _ = windows::Win32::Foundation::GlobalFree(Some(g));
            }
        }
        let some = d.Flags.contains(PD_PAGENUMS);
        let (from, to) = if some { (d.nFromPage as usize, d.nToPage as usize) } else { (1, pages) };
        Some(Job { dc: d.hDC.0 as isize, from: from.clamp(1, pages) - 1, to: to.clamp(from.clamp(1, pages), pages), copies: { d.nCopies }.max(1) as usize })
    }
}
/// Bloqueia até a última página ir para a fila da impressora.
pub fn run(j: Job, data: Arc<Vec<u8>>, key: &str, spin: u8, name: &str) -> std::result::Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let dc = HDC(j.dc as _);
        let r = go(dc, &j, &data, key, spin, name, None);
        let _ = DeleteDC(dc);
        r.map_err(|e| tr!("Não foi possível imprimir: {}", e.message()))
    }
}
unsafe fn go(dc: HDC, j: &Job, data: &[u8], key: &str, spin: u8, name: &str, file: Option<&str>) -> Result<()> {
    let s = Sheets::open(data, key).map_err(|_| Error::from(windows::Win32::Foundation::E_FAIL))?;
    let name = HSTRING::from(name);
    let file = file.map(HSTRING::from);
    let info = DOCINFOW { cbSize: size_of::<DOCINFOW>() as i32, lpszDocName: PCWSTR(name.as_ptr()), lpszOutput: file.as_ref().map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr())), ..Default::default() };
    if StartDocW(dc, &info) <= 0 {
        return Err(Error::from_thread());
    }
    let cap = |i| GetDeviceCaps(Some(dc), i);
    let (w, h, dpi) = (cap(HORZRES) as f32, cap(VERTRES) as f32, cap(LOGPIXELSX).max(72) as f32);
    let page = |i: usize| -> Result<()> {
        let mut img = s.draw(i, (s.size(i).map_or(816.0, |z| z.0) / 96.0 * dpi.min(300.0)) as u32, false)?;
        for _ in 0..spin % 4 {
            img = img.turn(true);
        }
        // Deitada num papel em pé: vira para caber maior.
        if (img.w > img.h) != (w > h) {
            img = img.turn(true);
        }
        // No tamanho de verdade, ou menor se não couber.
        let k = (w / img.w as f32).min(h / img.h as f32).min(dpi / dpi.min(300.0));
        let (a, b) = ((img.w as f32 * k) as i32, (img.h as f32 * k) as i32);
        let head = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: img.w as i32, biHeight: -(img.h as i32), biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        if StartPage(dc) <= 0 {
            return Err(Error::from_thread());
        }
        SetStretchBltMode(dc, HALFTONE);
        StretchDIBits(dc, (w as i32 - a) / 2, (h as i32 - b) / 2, a, b, 0, 0, img.w as i32, img.h as i32, Some(img.px.as_ptr() as _), &head, DIB_RGB_COLORS, SRCCOPY);
        if EndPage(dc) <= 0 { Err(Error::from_thread()) } else { Ok(()) }
    };
    for _ in 0..j.copies {
        for i in j.from..j.to {
            if let Err(e) = page(i) {
                AbortDoc(dc);
                return Err(e);
            }
        }
    }
    if EndDoc(dc) <= 0 { Err(Error::from_thread()) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Usa a impressora que só cria arquivos, com o destino já dito: não gasta papel nem pergunta nada.
    #[test]
    #[ignore]
    fn imprime_em_arquivo() {
        let out = std::env::temp_dir().join(format!("smooth-print-{}.pdf", std::process::id()));
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let dc = CreateDCW(None, w!("Microsoft Print to PDF"), None, None);
            assert!(!dc.is_invalid());
            let b = crate::mark::tests::sample();
            go(dc, &Job { dc: 0, from: 0, to: 1, copies: 2 }, &b, "", 0, "teste", Some(&out.to_string_lossy())).unwrap();
            let _ = DeleteDC(dc);
        }
        let mut n = 0;
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(200));
            if let Ok(s) = std::fs::read(&out).map_err(|_| ()).and_then(|b| Sheets::open(&b, "").map_err(|_| ())) {
                n = s.sizes().len();
                break;
            }
        }
        let _ = std::fs::remove_file(&out);
        assert_eq!(n, 2);
    }
}
