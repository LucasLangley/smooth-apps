//! Uma página e as mudanças nela. O que veio do scanner nunca é tocado: as mudanças ficam anotadas e se aplicam
//! na hora de ver e de salvar.
use crate::bed::Raw;
use smooth_base::pic::{Format, Image};
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::SHCreateMemStream;

/// O maior lado da miniatura, com folga para telas de 200%.
const SMALL: u32 = 220;
/// O maior ângulo de endireitar, em graus.
pub const LEAN: f32 = 10.0;

pub struct Src {
    /// O arquivo como chegou.
    pub bytes: Vec<u8>,
    /// Como o celular segurou a foto: o número de 1 a 8 que vem nela.
    way: u16,
    pub w: u32,
    pub h: u32,
    pub dpi: f32,
    pub small: Image,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit {
    /// Quartos de volta para a direita.
    pub turn: u8,
    /// Graus para a direita.
    pub tilt: f32,
    /// Esquerda, topo, direita e base, de 0 a 1, na página já girada.
    pub crop: [f32; 4],
    /// De -1 a 1.
    pub light: f32,
    pub hard: f32,
    pub white: bool,
}
pub const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
impl Default for Edit {
    fn default() -> Edit {
        Edit { turn: 0, tilt: 0.0, crop: WHOLE, light: 0.0, hard: 0.0, white: false }
    }
}
impl Edit {
    /// Gira a página e leva o corte junto.
    pub fn turned(mut self, right: bool) -> Edit {
        let [a, b, c, d] = self.crop;
        self.turn = (self.turn + if right { 1 } else { 3 }) % 4;
        self.crop = if right { [1.0 - d, a, 1.0 - b, c] } else { [b, 1.0 - c, d, 1.0 - a] };
        self
    }
    /// O tamanho em pontos de uma imagem depois das mudanças.
    pub fn size(&self, (w, h): (u32, u32)) -> (u32, u32) {
        let (w, h) = if self.turn % 2 == 1 { (h, w) } else { (w, h) };
        let [x, y, x1, y1] = cut(self.crop, w, h);
        ((x1 - x) as u32, (y1 - y) as u32)
    }
}
/// O corte em pontos inteiros, com ao menos um.
fn cut(c: [f32; 4], w: u32, h: u32) -> [i32; 4] {
    let q = |a: f32, b: f32, n: u32| {
        let a = ((a * n as f32).round() as i32).clamp(0, n as i32 - 1);
        (a, ((b * n as f32).round() as i32).clamp(a + 1, n as i32))
    };
    let ((x, x1), (y, y1)) = (q(c[0], c[2], w), q(c[1], c[3], h));
    [x, y, x1, y1]
}
/// Do tamanho em pontos da imagem para o do papel, em 1/72 de polegada.
pub fn points((w, h): (u32, u32), dpi: f32) -> (f32, f32) {
    let k = 72.0 / dpi.max(1.0);
    (w as f32 * k, h as f32 * k)
}
/// Uma foto não sabe o tamanho do papel: fica do tamanho que cabe numa folha A4.
pub fn guess(w: u32, h: u32) -> f32 {
    let (a, b) = (w.min(h) as f32, w.max(h) as f32);
    (a / (210.0 / 25.4)).max(b / (297.0 / 25.4)).max(1.0)
}

/// O que o arquivo diz de si: como foi segurado e os pontos por polegada.
fn about(b: &[u8]) -> (u16, f32) {
    let go = || -> Result<(u16, f32)> {
        unsafe {
            let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let s = SHCreateMemStream(Some(b)).ok_or_else(Error::empty)?;
            let frame = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
            let (mut x, mut y) = (0.0, 0.0);
            let _ = frame.GetResolution(&mut x, &mut y);
            let way = || -> Result<u16> {
                let mut v = StructuredStorage::PROPVARIANT::default();
                frame.GetMetadataQueryReader()?.GetMetadataByName(w!("System.Photo.Orientation"), &mut v)?;
                u16::try_from(&v)
            };
            // Nos formatos novos do celular o próprio leitor do Windows já entrega a foto de pé.
            let old = b.starts_with(&[0xff, 0xd8]) || b.starts_with(b"II") || b.starts_with(b"MM");
            Ok((way().ok().filter(|w| old && (1..=8).contains(w)).unwrap_or(1), x as f32))
        }
    };
    go().unwrap_or((1, 0.0))
}
fn upright(i: Image, way: u16) -> Image {
    match way {
        2 => i.flip(true),
        3 => i.flip(true).flip(false),
        4 => i.flip(false),
        5 => i.turn(true).flip(true),
        6 => i.turn(true),
        7 => i.turn(false).flip(true),
        8 => i.turn(false),
        _ => i,
    }
}
/// Papel não tem transparência.
fn flat(mut i: Image) -> Image {
    i.px.as_chunks_mut::<4>().0.iter_mut().filter(|c| c[3] < 255).for_each(|c| {
        let r = 255 - c[3];
        *c = [c[0].saturating_add(r), c[1].saturating_add(r), c[2].saturating_add(r), 255];
    });
    i
}
pub fn shrink(i: &Image, most: u32) -> Image {
    let k = most as f32 / i.w.max(i.h) as f32;
    if k >= 1.0 {
        return i.clone();
    }
    i.resize((i.w as f32 * k).round() as u32, (i.h as f32 * k).round() as u32).unwrap_or_else(|_| i.clone())
}
impl Src {
    pub fn new(r: Raw) -> std::result::Result<Arc<Src>, String> {
        let i = Image::read(&r.bytes).map_err(|e| e.message())?;
        let (way, said) = about(&r.bytes);
        let i = upright(flat(i), way);
        // Um arquivo cru pesa muito; PNG guarda o mesmo em bem menos.
        let raw = r.bytes.starts_with(b"BM") || r.bytes.starts_with(b"II") || r.bytes.starts_with(b"MM");
        // Regravado, já fica de pé.
        let (bytes, way) = if raw { (i.encode(Format::Png).map_err(|e| e.message())?, 1) } else { (r.bytes, way) };
        // 72 e 96 é o que os programas escrevem quando não sabem.
        let dpi = if r.dpi >= 1.0 { r.dpi } else if said >= 100.0 { said } else { guess(i.w, i.h) };
        Ok(Arc::new(Src { bytes, way, w: i.w, h: i.h, dpi, small: shrink(&i, SMALL) }))
    }
    pub fn image(&self) -> Result<Image> {
        Ok(upright(flat(Image::read(&self.bytes)?), self.way))
    }
    /// O arquivo que chegou já serve como está, sem abrir e gravar de novo.
    pub fn ready(&self, e: &Edit) -> bool {
        *e == Edit::default() && self.way == 1 && self.bytes.starts_with(&[0xff, 0xd8])
    }
}

/// Aplica as mudanças.
pub fn develop(mut i: Image, e: &Edit) -> Image {
    i = match e.turn {
        1 => i.turn(true),
        2 => i.flip(true).flip(false),
        3 => i.turn(false),
        _ => i,
    };
    if e.tilt != 0.0 {
        i = tilt(&i, e.tilt);
    }
    if e.crop != WHOLE {
        let [x, y, x1, y1] = cut(e.crop, i.w, i.h);
        i = i.crop(x, y, x1 - x, y1 - y).unwrap_or(i);
    }
    if e.white {
        whiten(&mut i);
    }
    if e.light != 0.0 || e.hard != 0.0 {
        tone(&mut i, e.light, e.hard);
    }
    i
}
/// Gira um pouco em volta do meio, sem mudar o tamanho; o que fica vazio vira branco.
fn tilt(i: &Image, deg: f32) -> Image {
    let (w, h) = (i.w as i32, i.h as i32);
    let (s, c) = deg.to_radians().sin_cos();
    let (mx, my) = ((w - 1) as f32 / 2.0, (h - 1) as f32 / 2.0);
    let mut px = vec![255u8; i.px.len()];
    for (y, row) in px.chunks_exact_mut(w as usize * 4).enumerate() {
        let dy = y as f32 - my;
        for (x, to) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let dx = x as f32 - mx;
            let (u, v) = (dx * c + dy * s + mx, dy * c - dx * s + my);
            let (a, b) = (u.floor(), v.floor());
            let (a, b, fu, fv) = (a as i32, b as i32, u - a, v - b);
            if a < 0 || b < 0 || a + 1 >= w || b + 1 >= h {
                continue;
            }
            let o = ((b * w + a) * 4) as usize;
            let (p, q) = (&i.px[o..o + 8], &i.px[o + w as usize * 4..][..8]);
            for k in 0..3 {
                let up = p[k] as f32 * (1.0 - fu) + p[k + 4] as f32 * fu;
                let down = q[k] as f32 * (1.0 - fu) + q[k + 4] as f32 * fu;
                to[k] = (up * (1.0 - fv) + down * fv + 0.5) as u8;
            }
        }
    }
    Image { w: i.w, h: i.h, px }
}
fn tone(i: &mut Image, light: f32, hard: f32) {
    let k = 1.0 + hard * if hard > 0.0 { 1.5 } else { 0.8 };
    let t: Vec<u8> = (0..256).map(|v| ((v as f32 - 128.0) * k + 128.0 + light * 100.0).round().clamp(0.0, 255.0) as u8).collect();
    i.px.as_chunks_mut::<4>().0.iter_mut().for_each(|p| (0..3).for_each(|c| p[c] = t[p[c] as usize]));
}
/// Colunas da grade que mede o papel; as linhas acompanham a forma da página.
const GRID: usize = 24;
/// Clareia o fundo. Mede a cor do papel em cada pedaço, para tirar também sombras e manchas largas, e divide por ela.
fn whiten(i: &mut Image) {
    let (w, h) = (i.w as usize, i.h as usize);
    let (gx, gy) = (GRID.min(w), (GRID * h / w).clamp(1, 96).min(h));
    let mut cells = vec![[0f32; 3]; gx * gy];
    for (n, c) in cells.iter_mut().enumerate() {
        let (x0, x1) = (n % gx * w / gx, (n % gx + 1) * w / gx);
        let (y0, y1) = (n / gx * h / gy, (n / gx + 1) * h / gy);
        let (sx, sy) = (((x1 - x0) / 24).max(1), ((y1 - y0) / 24).max(1));
        let mut v: Vec<[u8; 3]> = vec![];
        for y in (y0..y1).step_by(sy) {
            v.extend((x0..x1).step_by(sx).map(|x| { let o = (y * w + x) * 4; [i.px[o], i.px[o + 1], i.px[o + 2]] }));
        }
        // O papel é o tom claro do pedaço; as letras ocupam pouco.
        v.sort_by_key(|p| p[0] as u32 + p[1] as u32 * 6 + p[2] as u32 * 3);
        *c = v[v.len() * 8 / 10].map(|b| b as f32);
    }
    let lum = |c: &[f32; 3]| (c[0] + c[1] * 6.0 + c[2] * 3.0) / 10.0;
    let mut all: Vec<usize> = (0..cells.len()).collect();
    all.sort_by(|a, b| lum(&cells[*a]).total_cmp(&lum(&cells[*b])));
    let paper = cells[all[all.len() * 7 / 10]];
    // Um pedaço todo escuro ou de outra cor é figura: ali vale o papel do resto da página.
    for c in cells.iter_mut() {
        let k = lum(c) / lum(&paper).max(1.0);
        let off = (0..3).map(|n| (c[n] - paper[n] * k).abs()).fold(0.0, f32::max);
        if k < 0.6 || off > 26.0 {
            *c = paper;
        }
    }
    for _ in 0..2 {
        let old = cells.clone();
        for (n, c) in cells.iter_mut().enumerate() {
            let (x, y) = (n % gx, n / gx);
            let (mut sum, mut k) = ([0f32; 3], 0.0);
            for q in y.saturating_sub(1)..=(y + 1).min(gy - 1) {
                for p in x.saturating_sub(1)..=(x + 1).min(gx - 1) {
                    (0..3).for_each(|b| sum[b] += old[q * gx + p][b]);
                    k += 1.0;
                }
            }
            *c = sum.map(|s| s / k);
        }
    }
    let spot = |v: usize, n: usize, g: usize| {
        let f = ((v as f32 + 0.5) * g as f32 / n as f32 - 0.5).clamp(0.0, (g - 1) as f32);
        (f as usize, (f as usize + 1).min(g - 1), f.fract())
    };
    let cols: Vec<_> = (0..w).map(|x| spot(x, w, gx)).collect();
    for (y, row) in i.px.chunks_exact_mut(w * 4).enumerate() {
        let (a, b, f) = spot(y, h, gy);
        let line: Vec<[f32; 3]> = (0..gx).map(|x| std::array::from_fn(|c| cells[a * gx + x][c] * (1.0 - f) + cells[b * gx + x][c] * f)).collect();
        for (p, (a, b, f)) in row.as_chunks_mut::<4>().0.iter_mut().zip(&cols) {
            for c in 0..3 {
                // Um pouco acima do papel, para o grão dele sumir também.
                let bg = (line[*a][c] * (1.0 - f) + line[*b][c] * f).max(1.0) * 0.94;
                p[c] = (p[c] as f32 * 255.0 / bg).min(255.0) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(i: &Image, x: u32, y: u32) -> [u8; 4] {
        i.px[((y * i.w + x) * 4) as usize..][..4].try_into().unwrap()
    }
    /// Quatro cantos de cores diferentes.
    fn four(w: u32, h: u32) -> Image {
        let px = (0..w * h).flat_map(|n| { let (x, y) = (n % w, n / w); [if x * 2 < w { 10 } else { 200 }, if y * 2 < h { 20 } else { 220 }, 90, 255] }).collect();
        Image { w, h, px }
    }
    #[test]
    fn tamanho_do_papel() {
        // A4 a 300: 2480 × 3508 pontos dão 595 × 842.
        let (w, h) = points((2480, 3508), 300.0);
        assert!((w - 595.2).abs() < 0.1 && (h - 841.9).abs() < 0.1);
        // Uma foto cabe na folha, em pé ou deitada.
        for (a, b) in [(3000, 4000), (4000, 3000), (1000, 5000)] {
            let (w, h) = points((a, b), guess(a, b));
            assert!(w.min(h) <= 595.4 && w.max(h) <= 842.0 && (w.min(h) > 595.0 || w.max(h) > 841.5));
        }
    }
    #[test]
    fn girar_e_cortar() {
        let i = four(40, 20);
        let e = Edit { crop: [0.0, 0.0, 0.5, 0.5], ..Default::default() };
        let a = develop(i.clone(), &e);
        assert_eq!((a.w, a.h, at(&a, 0, 0), at(&a, 19, 9)), (20, 10, [10, 20, 90, 255], [10, 20, 90, 255]));
        assert_eq!(e.size((40, 20)), (20, 10));
        // O corte acompanha o giro: continua o mesmo pedaço.
        for right in [true, false] {
            let mut t = e;
            for _ in 0..4 {
                t = t.turned(right);
                let b = develop(i.clone(), &t);
                assert_eq!((b.w, b.h), t.size((40, 20)));
                assert!(b.px.chunks_exact(4).all(|p| p == [10, 20, 90, 255]), "{t:?}");
            }
            assert_eq!(t, e);
        }
        assert_eq!(develop(i.clone(), &e.turned(true).turned(false)).px, a.px);
        // Um corte vazio ainda deixa um ponto.
        assert_eq!(Edit { crop: [0.5, 0.5, 0.5, 0.5], ..e }.size((40, 20)), (1, 1));
        // Meia volta troca os cantos.
        let b = develop(i.clone(), &Edit { turn: 2, ..Default::default() });
        assert_eq!(at(&b, 0, 0), at(&i, 39, 19));
    }
    #[test]
    fn endireitar() {
        // Uma linha deitada a 5 graus fica reta.
        let mut i = Image::new(201, 201, [255; 4]);
        for x in 0..201i32 {
            let y = 100.0 - (x - 100) as f32 * 5f32.to_radians().tan();
            for d in -2..=2 {
                i.px[(((y.round() as i32 + d) * 201 + x) * 4) as usize..][..3].copy_from_slice(&[0; 3]);
            }
        }
        let a = develop(i, &Edit { tilt: 5.0, ..Default::default() });
        assert_eq!((a.w, a.h), (201, 201));
        for x in [20, 100, 180] {
            assert!(at(&a, x, 100)[0] < 60 && at(&a, x, 90)[0] > 200 && at(&a, x, 110)[0] > 200, "{x}");
        }
        assert_eq!(at(&a, 0, 0), [255; 4]);
    }
    #[test]
    fn papel_branco() {
        // Papel amarelado com sombra de um lado, letras escuras e uma figura vermelha.
        let (w, h) = (480u32, 640u32);
        let px = (0..w * h).flat_map(|n| {
            let (x, y) = (n % w, n / w);
            let k = 1.0 - 0.35 * x as f32 / w as f32;
            let c = if x > 180 && x < 300 && y > 400 && y < 520 { [40.0, 40.0, 190.0] } else if y % 20 < 3 && x % 9 < 4 && y < 380 { [40.0; 3] } else { [205.0, 222.0, 230.0] };
            [(c[0] * k) as u8, (c[1] * k) as u8, (c[2] * k) as u8, 255]
        }).collect();
        let a = develop(Image { w, h, px }, &Edit { white: true, ..Default::default() });
        for (x, y) in [(5, 10), (240, 10), (474, 10), (5, 630), (474, 630), (100, 450)] {
            assert!(at(&a, x, y)[..3].iter().all(|c| *c >= 250), "{x} {y} {:?}", at(&a, x, y));
        }
        assert!(at(&a, 1, 1)[0] < 70 && at(&a, 451, 1)[0] < 70);
        let r = at(&a, 240, 460);
        assert!(r[2] > 150 && r[0] < 90, "{r:?}");
    }
    #[test]
    fn claro_e_contraste() {
        let g = |v: u8, e: Edit| develop(Image::new(1, 1, [v, v, v, 255]), &e).px[0];
        assert_eq!(g(100, Edit { light: 0.5, ..Default::default() }), 150);
        assert!(g(60, Edit { hard: 0.5, ..Default::default() }) < 20 && g(200, Edit { hard: 0.5, ..Default::default() }) > 240);
        assert_eq!(g(128, Edit { hard: -1.0, ..Default::default() }), 128);
    }
    #[test]
    fn foto_deitada_fica_em_pe() {
        let i = four(40, 20);
        assert_eq!((upright(i.clone(), 6).w, upright(i.clone(), 8).h), (20, 40));
        // O que estava embaixo à esquerda vai para cima à esquerda.
        assert_eq!(at(&upright(i.clone(), 6), 0, 0), at(&i, 0, 19));
        assert_eq!(at(&upright(i.clone(), 3), 0, 0), at(&i, 39, 19));
        assert_eq!(at(&upright(i.clone(), 5), 0, 0), at(&i, 0, 0));
        assert_eq!(at(&upright(i.clone(), 7), 0, 0), at(&i, 39, 19));
    }
}
