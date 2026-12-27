//! As telas: escala, HDR, quem fica ao lado de quem, estender ou duplicar, e a placa de vídeo de cada programa.
use crate::sys::{device, paths, string, values, write, Monitor, REAL};
use windows::core::*;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Registry::*;

type R = (i32, i32, i32, i32);

// A escala. Os dois pedidos não estão nos manuais, mas são os que a tela do próprio Windows usa desde o 8.1.

const STEPS: [u32; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];
#[repr(C)]
struct GetScale {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    min: i32,
    now: i32,
    max: i32,
}
#[repr(C)]
struct SetScale {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    to: i32,
}
/// O Windows conta a partir da escala que ele sugere, para baixo e para cima.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Scale {
    pub all: Vec<u32>,
    pub at: usize,
    pub best: usize,
}
fn steps(min: i32, now: i32, max: i32) -> Option<Scale> {
    let n = usize::try_from(max - min + 1).ok().filter(|n| *n <= STEPS.len())?;
    let (at, best) = (usize::try_from(now.clamp(min, max) - min).ok()?, usize::try_from(-min).ok()?);
    (best < n).then(|| Scale { all: STEPS[..n].to_vec(), at, best })
}
pub fn path(dev: &str) -> Option<DISPLAYCONFIG_PATH_INFO> {
    paths().into_iter().find(|p| device(p) == dev)
}
pub fn scale(dev: &str) -> Option<Scale> {
    let p = path(dev)?;
    let mut g = GetScale { header: DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(-3), size: size_of::<GetScale>() as u32, adapterId: p.sourceInfo.adapterId, id: p.sourceInfo.id }, min: 0, now: 0, max: 0 };
    (unsafe { DisplayConfigGetDeviceInfo(&mut g.header) } == 0).then(|| steps(g.min, g.now, g.max)).flatten()
}
pub fn set_scale(dev: &str, at: usize) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    let (p, s) = path(dev).zip(scale(dev)).ok_or_else(|| Error::from(E_FAIL))?;
    let c = SetScale { header: DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(-4), size: size_of::<SetScale>() as u32, adapterId: p.sourceInfo.adapterId, id: p.sourceInfo.id }, to: at as i32 - s.best as i32 };
    done(unsafe { DisplayConfigSetDeviceInfo(&c.header) })
}
fn done(r: i32) -> Result<()> {
    WIN32_ERROR(r as u32).ok()
}

// O HDR.

/// O que o Windows 11 24H2 separou em dois: HDR e a gama larga de cores.
#[repr(C)]
#[derive(Default)]
struct Color2 {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    value: u32,
    encoding: i32,
    bits: u32,
    active: i32,
}
/// Se esta tela tem HDR, e se está ligado.
pub fn hdr(dev: &str) -> Option<bool> {
    let p = path(dev)?;
    let head = |t, n| DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(t), size: n, adapterId: p.targetInfo.adapterId, id: p.targetInfo.id };
    unsafe {
        let mut c = Color2 { header: head(15, size_of::<Color2>() as u32), ..Default::default() };
        if DisplayConfigGetDeviceInfo(&mut c.header) == 0 {
            return (c.value & 1 << 4 != 0).then_some(c.value & 1 << 5 != 0);
        }
        let mut c = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO { header: head(9, size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32), ..Default::default() };
        let v = (DisplayConfigGetDeviceInfo(&mut c.header) == 0).then_some(c.Anonymous.value)?;
        (v & 1 != 0).then_some(v & 2 != 0)
    }
}
pub fn set_hdr(dev: &str, on: bool) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    let p = path(dev).ok_or_else(|| Error::from(E_FAIL))?;
    // O pedido novo, e o de antes para quem não o conhece: os dois têm o mesmo formato.
    let ask = |t| {
        let mut c = DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE { header: DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(t), size: size_of::<DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE>() as u32, adapterId: p.targetInfo.adapterId, id: p.targetInfo.id }, ..Default::default() };
        c.Anonymous.value = on.into();
        done(unsafe { DisplayConfigSetDeviceInfo(&c.header) })
    };
    ask(16).or_else(|_| ask(10))
}

// Mais de uma tela.

/// O que fazer com duas telas ou mais, na ordem em que aparece.
pub const WAYS: [SET_DISPLAY_CONFIG_FLAGS; 4] = [SDC_TOPOLOGY_EXTEND, SDC_TOPOLOGY_CLONE, SDC_TOPOLOGY_INTERNAL, SDC_TOPOLOGY_EXTERNAL];
/// O jeito de agora, se há mais de uma tela ligada ao computador, mesmo que apagada.
pub fn way() -> Option<usize> {
    unsafe {
        let (mut n, mut m) = (0, 0);
        GetDisplayConfigBufferSizes(QDC_ALL_PATHS, &mut n, &mut m).ok().ok()?;
        let (mut p, mut q) = (vec![DISPLAYCONFIG_PATH_INFO::default(); n as usize], vec![DISPLAYCONFIG_MODE_INFO::default(); m as usize]);
        QueryDisplayConfig(QDC_ALL_PATHS, &mut n, p.as_mut_ptr(), &mut m, q.as_mut_ptr(), None).ok().ok()?;
        let mut all: Vec<(u32, i32, u32)> = p[..n as usize].iter().filter(|p| p.targetInfo.targetAvailable.as_bool()).map(|p| (p.targetInfo.adapterId.LowPart, p.targetInfo.adapterId.HighPart, p.targetInfo.id)).collect();
        all.sort();
        all.dedup();
        if all.len() < 2 {
            return None;
        }
        GetDisplayConfigBufferSizes(QDC_DATABASE_CURRENT, &mut n, &mut m).ok().ok()?;
        let (mut p, mut q) = (vec![DISPLAYCONFIG_PATH_INFO::default(); n as usize], vec![DISPLAYCONFIG_MODE_INFO::default(); m as usize]);
        let mut t = DISPLAYCONFIG_TOPOLOGY_ID::default();
        QueryDisplayConfig(QDC_DATABASE_CURRENT, &mut n, p.as_mut_ptr(), &mut m, q.as_mut_ptr(), Some(&mut t)).ok().ok()?;
        WAYS.iter().position(|w| w.0 == t.0 as u32)
    }
}
pub fn set_way(i: usize) -> bool {
    !REAL || unsafe { SetDisplayConfig(None, None, SDC_APPLY | WAYS[i]) } == 0
}
fn meet(a: R, b: R) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}
/// Encostadas em mais que uma quina.
fn touch(a: R, b: R) -> bool {
    let over = |a: i32, n: i32, b: i32, m: i32| (a + n).min(b + m) - a.max(b) > 0;
    ((a.0 + a.2 == b.0 || b.0 + b.2 == a.0) && over(a.1, a.3, b.1, b.3)) || ((a.1 + a.3 == b.1 || b.1 + b.3 == a.1) && over(a.0, a.2, b.0, b.2))
}
fn whole(all: &[R]) -> bool {
    let mut seen = vec![0];
    let mut i = 0;
    while i < seen.len() {
        let a = all[seen[i]];
        (0..all.len()).for_each(|j| if !seen.contains(&j) && touch(a, all[j]) { seen.push(j) });
        i += 1;
    }
    seen.len() == all.len()
}
/// Onde a tela `i` cabe mais perto de onde foi solta: encostada em outra, sem cobrir nenhuma nem deixar buraco.
pub fn settle(all: &[R], i: usize, to: (i32, i32)) -> Option<Vec<R>> {
    let (w, h) = (all[i].2, all[i].3);
    let mut best: Option<(i64, Vec<R>)> = None;
    // Perto de alinhar, alinha.
    let near = |v: i32, marks: [i32; 3], n: i32| marks.into_iter().find(|m| (m - v).abs() < n / 8).unwrap_or(v);
    for (_, o) in all.iter().enumerate().filter(|x| x.0 != i) {
        let y = near(to.1.clamp(o.1 - h + h / 5, o.1 + o.3 - h / 5), [o.1, o.1 + o.3 - h, o.1 + (o.3 - h) / 2], o.3);
        let x = near(to.0.clamp(o.0 - w + w / 5, o.0 + o.2 - w / 5), [o.0, o.0 + o.2 - w, o.0 + (o.2 - w) / 2], o.2);
        for (x, y) in [(o.0 + o.2, y), (o.0 - w, y), (x, o.1 + o.3), (x, o.1 - h)] {
            let mut v = all.to_vec();
            v[i] = (x, y, w, h);
            if v.iter().enumerate().any(|(k, r)| k != i && meet(*r, v[i])) || !whole(&v) {
                continue;
            }
            let far = (x as i64 - to.0 as i64).pow(2) + (y as i64 - to.1 as i64).pow(2);
            if best.as_ref().is_none_or(|b| far < b.0) {
                best = Some((far, v));
            }
        }
    }
    best.map(|b| b.1)
}
/// A tela principal fica sempre no ponto zero; as outras andam junto.
pub fn anchor(all: &[R], main: usize) -> Vec<R> {
    let (x, y) = (all[main].0, all[main].1);
    all.iter().map(|r| (r.0 - x, r.1 - y, r.2, r.3)).collect()
}
/// Grava onde cada uma fica e qual é a principal, tudo de uma vez.
pub fn arrange(m: &[Monitor], to: &[R], main: usize) -> bool {
    if !REAL {
        return true;
    }
    unsafe {
        let to = anchor(to, main);
        // A principal vai primeiro: o Windows recusa duas no ponto zero.
        let order = std::iter::once(main).chain((0..m.len()).filter(|i| *i != main));
        for i in order {
            let mut d = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, dmFields: DM_POSITION, ..Default::default() };
            d.Anonymous1.Anonymous2.dmPosition = POINTL { x: to[i].0, y: to[i].1 };
            let how = CDS_UPDATEREGISTRY | CDS_NORESET | if i == main { CDS_SET_PRIMARY } else { CDS_TYPE(0) };
            if ChangeDisplaySettingsExW(&HSTRING::from(&m[i].dev), Some(&d), None, how, None) != DISP_CHANGE_SUCCESSFUL {
                return false;
            }
        }
        ChangeDisplaySettingsExW(None, None, None, CDS_TYPE(0), None) == DISP_CHANGE_SUCCESSFUL
    }
}

// Qual placa de vídeo cada programa usa.

const GPU: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
/// O valor guarda vários ajustes, separados por ponto e vírgula; só este é nosso.
fn prefer(s: &str) -> usize {
    s.split(';').find_map(|p| p.trim().strip_prefix("GpuPreference=")).and_then(|n| n.parse().ok()).filter(|n| *n < 3).unwrap_or(0)
}
fn with(s: &str, n: usize) -> String {
    let mut v: Vec<String> = s.split(';').map(str::trim).filter(|p| !p.is_empty() && !p.starts_with("GpuPreference=")).map(String::from).collect();
    v.push(format!("GpuPreference={n}"));
    v.join(";") + ";"
}
/// O programa (caminho, ou o código de um da Loja) e a escolha: 0 é o Windows decidir, 1 economia, 2 desempenho.
pub fn cards() -> Vec<(String, usize)> {
    let mut v: Vec<(String, usize)> = values(HKEY_CURRENT_USER, GPU)
        .into_iter()
        .filter(|v| v.0 != "DirectXUserGlobalSettings" && !v.0.is_empty())
        .map(|(k, b)| {
            let s: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            (k, prefer(&String::from_utf16_lossy(&s)))
        })
        .collect();
    v.sort_by_key(|v| v.0.to_lowercase());
    v
}
pub fn set_card(app: &str, n: usize) -> Result<()> {
    let was = string(HKEY_CURRENT_USER, GPU, app).unwrap_or_default();
    let b: Vec<u8> = with(&was, n).encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    write(HKEY_CURRENT_USER, GPU, app, REG_SZ, &b)?;
    Ok(())
}
pub fn drop_card(app: &str) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(GPU), &HSTRING::from(app)) }.ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escalas_contam_da_sugerida() {
        assert_eq!(steps(0, 0, 3), Some(Scale { all: vec![100, 125, 150, 175], at: 0, best: 0 }));
        // Numa tela que pede 150%, o zero é o terceiro.
        assert_eq!(steps(-2, -1, 1), Some(Scale { all: vec![100, 125, 150, 175], at: 1, best: 2 }));
        assert_eq!(steps(-2, 9, 1).map(|s| s.at), Some(3));
        assert_eq!((steps(0, 0, 40), steps(3, 3, 1)), (None, None));
    }
    #[test]
    fn a_tela_solta_encosta_em_outra() {
        let two = [(0, 0, 1920, 1080), (1920, 0, 1920, 1080)];
        // Quase alinhada, alinha; por cima da outra, vai para o lado mais perto.
        assert_eq!(settle(&two, 1, (2100, 60)).unwrap()[1], (1920, 0, 1920, 1080));
        assert_eq!(settle(&two, 1, (-1500, 30)).unwrap()[1], (-1920, 0, 1920, 1080));
        assert_eq!(settle(&two, 1, (40, -900)).unwrap()[1], (0, -1080, 1920, 1080));
        assert_eq!(settle(&two, 1, (1900, 700)).unwrap()[1], (1920, 700, 1920, 1080));
        // Longe na diagonal, ainda encosta em mais que a quina.
        let v = settle(&two, 1, (9000, 9000)).unwrap();
        assert!(whole(&v) && !meet(v[0], v[1]));
        // Tirar a do meio deixaria as pontas separadas.
        let three = [(0, 0, 1000, 1000), (1000, 0, 1000, 1000), (2000, 0, 1000, 1000)];
        for to in [(5000, 0), (900, -1500), (400, 1200)] {
            let v = settle(&three, 1, to);
            assert!(v.is_none_or(|v| whole(&v)), "{to:?}");
        }
        assert_eq!(settle(&[(0, 0, 800, 600)], 0, (50, 50)), None);
    }
    #[test]
    fn a_principal_vai_para_o_zero() {
        assert_eq!(anchor(&[(0, 0, 1920, 1080), (1920, -200, 1280, 1024)], 1), [(-1920, 200, 1920, 1080), (0, 0, 1280, 1024)]);
    }
    #[test]
    fn placa_de_video_guarda_o_resto() {
        assert_eq!((prefer("SwapEffectUpgradeEnable=1;GpuPreference=2;"), prefer(""), prefer("GpuPreference=9;")), (2, 0, 0));
        assert_eq!(with("GpuPreference=2;SwapEffectUpgradeEnable=1;", 1), "SwapEffectUpgradeEnable=1;GpuPreference=1;");
        assert_eq!(with("", 0), "GpuPreference=0;");
    }
    /// Só lê; não mostra o que achou.
    #[test]
    fn le_as_telas() {
        for m in crate::sys::monitors() {
            let s = scale(&m.dev).expect("escala");
            assert!(s.at < s.all.len() && s.best < s.all.len());
            hdr(&m.dev);
        }
        way();
        assert!(cards().iter().all(|c| c.1 < 3));
    }
}
