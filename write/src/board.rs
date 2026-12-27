//! Copiar e colar com formato: RTF para os outros editores e texto simples para o resto.
//! A versão de teste só copia e cola dentro dela.
use crate::model::{flat, Para, Text};
use crate::rtf;
use smooth_base::ops;
use std::cell::RefCell;
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_UNICODETEXT;

/// Mais que isto não se cola.
const MOST: usize = 200 << 20;

thread_local! {
    /// O texto copiado e o RTF dele: se o texto já é outro, o RTF não vale.
    static HELD: RefCell<Option<(String, Vec<u8>)>> = const { RefCell::new(None) };
}
unsafe fn give(f: u32, b: &[u8]) -> Result<()> {
    unsafe {
        let g = GlobalAlloc(GMEM_MOVEABLE, b.len())?;
        std::ptr::copy_nonoverlapping(b.as_ptr(), GlobalLock(g) as *mut u8, b.len());
        let _ = GlobalUnlock(g);
        if let Err(e) = SetClipboardData(f, Some(HANDLE(g.0))) {
            let _ = GlobalFree(Some(g));
            return Err(e);
        }
        Ok(())
    }
}
pub fn copy(h: HWND, paras: &[Arc<Para>], t: &Text) -> Result<()> {
    let plain = flat(paras, "\r\n");
    let rich = rtf::piece(paras, t);
    if ops::pretend() {
        ops::put_text(h, &plain)?;
        HELD.set(Some((plain, rich)));
        return Ok(());
    }
    let wide: Vec<u8> = plain.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    unsafe {
        OpenClipboard(Some(h))?;
        let r = EmptyClipboard().and_then(|_| give(CF_UNICODETEXT.0 as u32, &wide)).and_then(|_| give(RegisterClipboardFormatW(w!("Rich Text Format")), &rich));
        let _ = CloseClipboard();
        r
    }
}
fn held() -> Option<Vec<u8>> {
    if ops::pretend() {
        let now = ops::text()?;
        return HELD.with_borrow(|h| h.as_ref().filter(|h| h.0 == now).map(|h| h.1.clone()));
    }
    unsafe {
        OpenClipboard(None).ok()?;
        let read = || {
            let g = HGLOBAL(GetClipboardData(RegisterClipboardFormatW(w!("Rich Text Format"))).ok()?.0);
            let n = GlobalSize(g);
            let p = GlobalLock(g) as *const u8;
            if p.is_null() || n > MOST {
                return None;
            }
            let v = std::slice::from_raw_parts(p, n).to_vec();
            let _ = GlobalUnlock(g);
            Some(v)
        };
        let v = read();
        let _ = CloseClipboard();
        v
    }
}
/// O que foi copiado, com o formato que veio, e se algo dele não cabe aqui.
pub fn rich() -> Option<(Vec<Para>, u32)> {
    let (t, lost) = rtf::read(&held()?).ok()?;
    let v: Vec<Para> = t.paras.into_iter().map(Arc::unwrap_or_clone).collect();
    v.iter().any(|p| !p.text.is_empty()).then_some((v, lost))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{pos, Doc};
    #[test]
    fn copia_e_cola_igual() {
        let t = crate::sample::text();
        let d = Doc::new(t.clone());
        let (a, b) = (d.clamp(pos(1, 6)), d.clamp(pos(9, 4)));
        copy(HWND::default(), &d.piece(a, b), &t).unwrap();
        let (v, lost) = rich().unwrap();
        assert_eq!(lost, 0);
        let mut e = Doc::new(Text::default());
        let end = e.swap(pos(0, 0), pos(0, 0), v, false, (pos(0, 0), pos(0, 0)), crate::model::Why::Other);
        assert_eq!(end, e.end());
        for (a, b) in e.paras().iter().zip(d.piece(a, b)) {
            assert_eq!((&a.text, a.fmt), (&b.text, b.fmt));
            assert!(a.runs.iter().zip(&b.runs).all(|(x, y)| x.face.bold == y.face.bold && x.face.mark == y.face.mark && x.face.link == y.face.link));
        }
        // Copiado por outro lado, só o texto.
        ops::put_text(HWND::default(), "outra coisa").unwrap();
        assert!(rich().is_none());
    }
}
