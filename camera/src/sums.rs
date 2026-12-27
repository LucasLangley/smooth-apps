//! As contas da câmera: tamanhos, recorte do zoom, contagem, tempo e nomes.
use smooth_base::pic::Image;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;

/// O maior zoom.
pub const FAR: f32 = 5.0;
/// O que os codificadores de vídeo aceitam sem reclamar.
const MOST: (f32, f32) = (4096.0, 2304.0);

/// Um jeito de a câmera trabalhar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    pub w: u32,
    pub h: u32,
    pub fps: f32,
    /// Qual é na lista da própria câmera.
    pub at: usize,
}
impl Mode {
    pub fn area(&self) -> u64 {
        self.w as u64 * self.h as u64
    }
}
/// Um de cada tamanho, do maior para o menor. De cada tamanho fica o mais perto de 30 quadros por segundo, de preferência sem faltar.
pub fn sizes(all: &[Mode]) -> Vec<Mode> {
    let far = |m: &Mode| if m.fps >= 29.5 { m.fps - 29.5 } else { 1000.0 - m.fps };
    let mut v: Vec<Mode> = vec![];
    for m in all.iter().filter(|m| m.w > 0 && m.h > 0) {
        match v.iter_mut().find(|o| (o.w, o.h) == (m.w, m.h)) {
            Some(o) if far(m) < far(o) => *o = *m,
            Some(_) => {}
            None => v.push(*m),
        }
    }
    v.sort_by_key(|m| (std::cmp::Reverse(m.area()), std::cmp::Reverse(m.w)));
    v
}
/// Com qual começar: o que a pessoa escolheu, ou o maior até Full HD que não fique aos pulos.
pub fn usual(v: &[Mode], want: Option<(u32, u32)>) -> usize {
    let at = |ok: &dyn Fn(&Mode) -> bool| v.iter().position(ok);
    at(&|m| Some((m.w, m.h)) == want).or_else(|| at(&|m| m.fps >= 24.0 && m.w <= 1920 && m.h <= 1200)).or_else(|| at(&|m| m.fps >= 24.0)).unwrap_or(0)
}
/// "16:9", quando a forma tem um nome conhecido.
pub fn shape(w: u32, h: u32) -> Option<&'static str> {
    let r = w as f32 / h.max(1) as f32;
    [("16:9", 16.0 / 9.0), ("4:3", 4.0 / 3.0), ("3:2", 1.5), ("16:10", 1.6), ("1:1", 1.0), ("9:16", 9.0 / 16.0), ("3:4", 0.75)].iter().find(|s| (s.1 - r).abs() < 0.015).map(|s| s.0)
}
/// Duas câmeras do mesmo modelo têm o mesmo nome; da segunda em diante vai um número.
pub fn apart(names: Vec<String>) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for n in names {
        let new = (1..).map(|i| if i == 1 { n.clone() } else { format!("{n} ({i})") }).find(|s| !v.contains(s)).unwrap();
        v.push(new);
    }
    v
}
/// O pedaço do meio que o zoom mostra: x, y, largura, altura.
pub fn cut(w: u32, h: u32, zoom: f32) -> (u32, u32, u32, u32) {
    let z = zoom.clamp(1.0, FAR);
    let side = |n: u32| (((n as f32 / z).round() as u32) & !1).clamp(2.min(n), n);
    let (a, b) = if z == 1.0 { (w, h) } else { (side(w), side(h)) };
    ((w - a) / 2, (h - b) / 2, a, b)
}
/// O zoom depois de girar a roda; perto de 1 ele encaixa.
pub fn turned(zoom: f32, clicks: f32) -> f32 {
    let z = (zoom * 1.12f32.powf(clicks)).clamp(1.0, FAR);
    if z < 1.03 { 1.0 } else { z }
}
/// O tamanho do vídeo: lados pares, e nada além do que o codificador aceita.
pub fn even(w: u32, h: u32) -> (u32, u32) {
    let z = (MOST.0 / w as f32).min(MOST.1 / h as f32).min(1.0);
    let e = |v: u32| (((v as f32 * z) as u32) & !1).max(64);
    (e(w), e(h))
}
/// O número que a contagem mostra, ou nada quando acabou.
pub fn left(all: Duration, gone: Duration) -> Option<u32> {
    let l = all.saturating_sub(gone).as_secs_f32();
    (l > 0.0).then(|| l.ceil() as u32)
}
pub fn time(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}
/// Data e hora de um jeito que a pasta ordena sozinha.
pub fn stamp(y: u16, mo: u16, d: u16, h: u16, mi: u16, s: u16) -> String {
    format!("{y:04}-{mo:02}-{d:02} {h:02}-{mi:02}-{s:02}")
}

/// O quadro como vai para o arquivo: com o zoom, espelhado ou não, em outro tamanho se for o caso.
pub fn develop(i: &Image, zoom: f32, mirror: bool, to: Option<(u32, u32)>) -> Result<Image> {
    let (x, y, w, h) = cut(i.w, i.h, zoom);
    let (tw, th) = to.unwrap_or((w, h));
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let mut s: IWICBitmapSource = f.CreateBitmapFromMemory(i.w, i.h, &GUID_WICPixelFormat32bppBGR, i.w * 4, &i.px)?.cast()?;
        if (w, h) != (i.w, i.h) {
            let c = f.CreateBitmapClipper()?;
            c.Initialize(&s, &WICRect { X: x as i32, Y: y as i32, Width: w as i32, Height: h as i32 })?;
            s = c.cast()?;
        }
        if (tw, th) != (w, h) {
            let c = f.CreateBitmapScaler()?;
            c.Initialize(&s, tw, th, if tw < w { WICBitmapInterpolationModeFant } else { WICBitmapInterpolationModeLinear })?;
            s = c.cast()?;
        }
        if mirror {
            let c = f.CreateBitmapFlipRotator()?;
            c.Initialize(&s, WICBitmapTransformFlipHorizontal)?;
            s = c.cast()?;
        }
        let mut px = vec![0; tw as usize * th as usize * 4];
        s.CopyPixels(std::ptr::null(), tw * 4, &mut px)?;
        // A câmera deixa o quarto byte com qualquer valor.
        px.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        Ok(Image { w: tw, h: th, px })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn m(w: u32, h: u32, fps: f32, at: usize) -> Mode {
        Mode { w, h, fps, at }
    }
    #[test]
    fn tamanhos_sem_repetir_e_em_ordem() {
        let all = [m(640, 480, 30.0, 0), m(1920, 1080, 5.0, 1), m(1280, 720, 60.0, 2), m(1920, 1080, 30.0, 3), m(1280, 720, 30.0, 4), m(640, 480, 15.0, 5), m(0, 0, 30.0, 6), m(2592, 1944, 10.0, 7), m(2592, 1944, 15.0, 8)];
        let v = sizes(&all);
        assert_eq!(v.iter().map(|m| m.at).collect::<Vec<_>>(), [8, 3, 4, 0]);
        // Sem escolha, o maior que anda bem; com escolha, ela; uma que sumiu não vale.
        assert_eq!((usual(&v, None), usual(&v, Some((640, 480))), usual(&v, Some((1, 1)))), (1, 3, 1));
        assert_eq!(usual(&[m(3840, 2160, 30.0, 0)], None), 0);
        assert_eq!((usual(&sizes(&[m(1600, 1200, 8.0, 0)]), None), usual(&[], None)), (0, 0));
        assert_eq!((shape(1920, 1080), shape(640, 480), shape(1000, 100)), (Some("16:9"), Some("4:3"), None));
        // Quase 16:9, de uma câmera de verdade.
        assert_eq!(shape(1360, 768), Some("16:9"));
    }
    #[test]
    fn nomes_sem_repetir() {
        let n = |v: &[&str]| apart(v.iter().map(|s| s.to_string()).collect());
        assert_eq!(n(&["A", "B", "A", "A"]), ["A", "B", "A (2)", "A (3)"]);
        assert_eq!(n(&["A", "A (2)", "A"]), ["A", "A (2)", "A (3)"]);
    }
    #[test]
    fn zoom() {
        assert_eq!(cut(1920, 1080, 1.0), (0, 0, 1920, 1080));
        assert_eq!(cut(1920, 1080, 2.0), (480, 270, 960, 540));
        assert_eq!(cut(641, 481, 1.0), (0, 0, 641, 481));
        for z in [1.1, 1.7, 3.3, 5.0, 99.0] {
            let (x, y, w, h) = cut(1280, 720, z);
            assert!(x + w <= 1280 && y + h <= 720 && w % 2 == 0 && h % 2 == 0 && w >= 256);
            assert!((w as f32 / h as f32 - 16.0 / 9.0).abs() < 0.03);
        }
        assert_eq!(turned(1.0, -3.0), 1.0);
        assert_eq!(turned(4.9, 5.0), FAR);
        assert_eq!(turned(turned(1.0, 1.0), -1.0), 1.0);
        assert_eq!((even(1921, 1081), even(7680, 4320)), ((1920, 1080), (4096, 2304)));
    }
    #[test]
    fn contagem_e_tempo() {
        let s = Duration::from_millis;
        assert_eq!([0, 1, 1000, 2999, 3000, 9000].map(|g| left(s(3000), s(g))), [Some(3), Some(3), Some(2), Some(1), None, None]);
        assert_eq!(left(s(0), s(0)), None);
        assert_eq!((time(0.0), time(61.9), time(3725.0), time(-1.0)), ("00:00".into(), "01:01".into(), "1:02:05".into(), "00:00".into()));
        assert_eq!(stamp(2026, 3, 7, 9, 5, 1), "2026-03-07 09-05-01");
    }
    #[test]
    fn revela() {
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        // Vermelho à esquerda, azul à direita, e o quarto byte com lixo.
        let px = (0..40 * 20).flat_map(|i| if i % 40 < 20 { [0, 0, 200, 0] } else { [200, 0, 0, 77] }).collect();
        let i = Image { w: 40, h: 20, px };
        let same = develop(&i, 1.0, false, None).unwrap();
        assert_eq!((same.w, same.h, &same.px[..4], &same.px[156..160]), (40, 20, &[0u8, 0, 200, 255][..], &[200u8, 0, 0, 255][..]));
        let m = develop(&i, 1.0, true, None).unwrap();
        assert_eq!((&m.px[..4], &m.px[156..160]), (&[200u8, 0, 0, 255][..], &[0u8, 0, 200, 255][..]));
        let z = develop(&i, 2.0, false, None).unwrap();
        assert_eq!((z.w, z.h, z.px[2], z.px[19 * 4]), (20, 10, 200, 200));
        let b = develop(&i, 2.0, true, Some((40, 20))).unwrap();
        assert_eq!((b.w, b.h, b.px[0], b.px[39 * 4 + 2]), (40, 20, 200, 200));
    }
}
