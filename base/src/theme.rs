//! Cores, molas e fonte: as mesmas do Smooth quando ele está instalado.
use smooth_motion::{Motion, Speed, Style};
use smooth_shapes::color::{accent, readable, rgb, vivid, Color, Palette};
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Theme {
    pub pal: Palette,
    pub motion: Motion,
    pub font: String,
    /// O Windows deixa usar vidro.
    pub glass: bool,
}

fn number(path: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    unsafe { RegGetValueW(HKEY_CURRENT_USER, path, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)) }.is_ok().then_some(v)
}

/// O que está escrito nas configurações do Smooth, na parte de aparência.
fn smooth(key: &str) -> Option<String> {
    let f = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Smooth").join("config.toml");
    let text = std::fs::read_to_string(f).ok()?;
    let mut look = false;
    for l in text.lines().map(str::trim) {
        if l.starts_with('[') {
            look = l == "[look]";
        } else if let Some((k, v)) = l.split_once('=').filter(|_| look) {
            if k.trim() == key {
                return Some(v.trim().trim_matches('"').to_string()).filter(|s| !s.is_empty());
            }
        }
    }
    None
}

/// Põe esta imagem no papel de parede de todas as telas. Fora da thread da janela: pode demorar.
pub fn hang(p: &std::path::Path) -> bool {
    if cfg!(debug_assertions) {
        return true;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let r = CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL).and_then(|d| d.SetWallpaper(PCWSTR::null(), &HSTRING::from(p.as_os_str())));
        CoUninitialize();
        r.is_ok()
    }
}
/// A imagem do papel de parede, bem pequena, só para tirar a cor dela.
fn wallpaper() -> Option<Vec<u8>> {
    unsafe {
        let d: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL).ok()?;
        let p = d.GetWallpaper(PCWSTR::null()).ok()?;
        let path = p.to_hstring();
        CoTaskMemFree(Some(p.0 as _));
        if path.is_empty() {
            return None;
        }
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let img = f.CreateDecoderFromFilename(&path, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?.GetFrame(0).ok()?;
        let small = f.CreateBitmapScaler().ok()?;
        small.Initialize(&img, 64, 64, WICBitmapInterpolationModeFant).ok()?;
        let c = f.CreateFormatConverter().ok()?;
        c.Initialize(&small, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut px = vec![0u8; 64 * 64 * 4];
        c.CopyPixels(std::ptr::null(), 64 * 4, &mut px).ok()?;
        Some(px)
    }
}

pub fn read() -> Theme {
    const LOOK: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let dark = match smooth("theme").as_deref() {
        Some("dark") => true,
        Some("light") => false,
        _ => number(LOOK, w!("AppsUseLightTheme")) == Some(0),
    };
    // Guardada como 0xAABBGGRR.
    let system = || number(w!("Software\\Microsoft\\Windows\\DWM"), w!("AccentColor")).map(|c| vivid(rgb((c & 0xff) << 16 | c & 0xff00 | c >> 16 & 0xff)));
    let set = smooth("accent");
    let col = match set.as_deref() {
        Some("windows") => system(),
        Some(c) => Color::parse(c).map(readable),
        None => None,
    };
    let col = col.or_else(|| accent(&wallpaper()?)).unwrap_or(rgb(0x7aa2f7));
    let tint = smooth("tint").and_then(|t| t.parse().ok()).unwrap_or(0.62);
    let mut on = BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as _), Default::default());
    }
    Theme {
        pal: Palette::new(dark, col, tint),
        motion: Motion {
            style: if smooth("style").as_deref() == Some("calm") { Style::Calm } else { Style::Springy },
            speed: match smooth("speed").as_deref() {
                Some("relaxed") => Speed::Relaxed,
                Some("snappy") => Speed::Snappy,
                _ => Speed::Normal,
            },
            reduced: !on.as_bool(),
        },
        font: smooth("font").unwrap_or_default(),
        glass: number(LOOK, w!("EnableTransparency")) != Some(0) && smooth("glass").as_deref() != Some("solid"),
    }
}
