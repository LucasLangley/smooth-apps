//! Os programas que abrem um tipo de arquivo.
use smooth_base::pic::Image;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

#[derive(Clone)]
pub struct App {
    /// O caminho do programa, ou o código dele na loja.
    pub id: String,
    pub name: String,
    pub good: bool,
    pub icon: Option<Image>,
}
fn take(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}
fn each(p: &Path, mut see: impl FnMut(&IAssocHandler, String) -> bool) -> Result<()> {
    unsafe {
        let e = format!(".{}", p.extension().unwrap_or_default().to_string_lossy());
        let all: IEnumAssocHandlers = SHAssocEnumHandlers(&HSTRING::from(e), ASSOC_FILTER_NONE)?;
        loop {
            let (mut v, mut n) = ([None], 0);
            if all.Next(&mut v, Some(&mut n)).is_err() || n == 0 {
                return Ok(());
            }
            let Some(h) = v[0].take() else { continue };
            let id = h.GetName().map(take).unwrap_or_default();
            if see(&h, id) {
                return Ok(());
            }
        }
    }
}
pub fn icon(p: &Path, px: i32) -> Option<Image> {
    unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(p.as_os_str()), None).ok()?;
        let b = f.GetImage(SIZE { cx: px, cy: px }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let mut i = BITMAP::default();
        GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut i as *mut _ as _));
        let (w, h) = (i.bmWidth, i.bmHeight.abs());
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut out = Image::new(w as u32, h as u32, [0; 4]);
        let dc = GetDC(None);
        let n = GetDIBits(dc, b, 0, h as u32, Some(out.px.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(b.into());
        (n > 0).then_some(out)
    }
}
/// O desenho de um programa da loja está num arquivo dentro do pacote dele.
unsafe fn store(h: &IAssocHandler) -> Option<Image> {
    let (mut p, mut i) = (PWSTR::null(), 0);
    h.GetIconLocation(&mut p, &mut i).ok()?;
    let s = take(p);
    if !s.starts_with('@') {
        return None;
    }
    let mut b = [0u16; 1024];
    SHLoadIndirectString(&HSTRING::from(s), &mut b, None).ok()?;
    Image::load(Path::new(&String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0)?]))).ok()
}
/// Os recomendados primeiro. A thread precisa de COM.
pub fn list(p: &Path, px: i32) -> Vec<App> {
    let mut out: Vec<App> = vec![];
    let _ = each(p, |h, id| unsafe {
        let name = h.GetUIName().map(take).unwrap_or_default();
        if !name.is_empty() && !out.iter().any(|a| a.id.eq_ignore_ascii_case(&id)) {
            let image = store(h).or_else(|| icon(Path::new(&id), px));
            out.push(App { id, name, good: h.IsRecommended() == S_OK, icon: image });
        }
        false
    });
    // Os nossos na frente dos outros recomendados, que é o que a pessoa instalou para usar.
    out.sort_by_key(|a| (!a.good, !a.name.starts_with("Smooth "), smooth_base::files::plain(&a.name)));
    out
}
pub fn open(app: &str, v: &[PathBuf]) -> bool {
    let run = || unsafe {
        let mut r = Err(Error::from(E_FAIL));
        let first = v.first().ok_or(Error::from(E_FAIL))?;
        each(first, |h, id| {
            let hit = id.eq_ignore_ascii_case(app);
            if hit {
                r = smooth_base::ops::package(v, None).and_then(|d| h.Invoke(&d));
            }
            hit
        })?;
        r
    };
    run().is_ok()
}
/// Um programa que a pessoa foi buscar.
pub fn with(exe: &Path, v: &[PathBuf]) -> bool {
    std::process::Command::new(exe).args(v).spawn().is_ok()
}
/// Trocar o programa de sempre é uma pergunta que só o Windows pode fazer.
pub fn always(h: HWND, p: &Path) -> bool {
    unsafe {
        let f = HSTRING::from(p.as_os_str());
        let i = OPENASINFO { pcszFile: PCWSTR(f.as_ptr()), pcszClass: PCWSTR::null(), oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_REGISTER_EXT | OAIF_FORCE_REGISTRATION };
        SHOpenWithDialog(Some(h), &i).is_ok()
    }
}
