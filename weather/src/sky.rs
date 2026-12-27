//! Os desenhos do céu, feitos de círculos, linhas e recortes, e as cores do tempo.
use crate::data::Sky;
use smooth_compose::Painter;
use smooth_shapes::color::{rgb, Color, Palette};
use smooth_shapes::{rect, Rect};
use std::f32::consts::{PI, TAU};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows_numerics::Vector2;

/// Um recorte cheio: o pintor só tem linhas e caixas.
fn shape(p: &Painter, v: &[(f32, f32)], col: Color) {
    let at = |p: &(f32, f32)| Vector2 { X: p.0, Y: p.1 };
    let make = || unsafe {
        let g = p.dc().GetFactory()?.CreatePathGeometry()?;
        let s = g.Open()?;
        s.BeginFigure(at(&v[0]), D2D1_FIGURE_BEGIN_FILLED);
        s.AddLines(&v[1..].iter().map(at).collect::<Vec<_>>());
        s.EndFigure(D2D1_FIGURE_END_CLOSED);
        s.Close()?;
        let b = p.dc().CreateSolidColorBrush(&D2D1_COLOR_F { r: col.r, g: col.g, b: col.b, a: col.a }, None)?;
        p.dc().FillGeometry(&g, &b, None);
        windows::core::Result::Ok(())
    };
    let _ = make();
}
/// O que sobra de um círculo de raio `r` tirando outro, de raio `q`, a (`dx`, `dy`) dele.
fn crescent((x, y): (f32, f32), r: f32, (dx, dy): (f32, f32), q: f32) -> Vec<(f32, f32)> {
    let (d, dir) = (dx.hypot(dy), dy.atan2(dx));
    let a = ((r * r + d * d - q * q) / (2.0 * r * d)).clamp(-1.0, 1.0).acos();
    let b = ((q * q + d * d - r * r) / (2.0 * q * d)).clamp(-1.0, 1.0).acos();
    let arc = |x: f32, y: f32, r: f32, from: f32, to: f32| (0..=32).map(move |i| from + (to - from) * i as f32 / 32.0).map(move |t| (x + r * t.cos(), y + r * t.sin()));
    arc(x, y, r, dir + a, dir + TAU - a).chain(arc(x + dx, y + dy, q, dir + PI + b, dir + PI - b)).collect()
}

struct Art<'a, 'b> {
    p: &'a Painter<'b>,
    r: Rect,
    /// Tudo é medido numa caixa de 100 por 100.
    k: f32,
}
impl Art<'_, '_> {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.r.x + x * self.k, self.r.y + y * self.k)
    }
    fn dot(&self, x: f32, y: f32, r: f32, col: Color) {
        let c = self.at(x, y);
        self.p.circle(c.0, c.1, r * self.k, col);
    }
    fn line(&self, a: (f32, f32), b: (f32, f32), w: f32, col: Color) {
        self.p.line(&[self.at(a.0, a.1), self.at(b.0, b.1)], w * self.k, col);
    }
    fn sun(&self, x: f32, y: f32, r: f32) {
        for i in 0..8 {
            let (s, c) = (i as f32 * TAU / 8.0).sin_cos();
            self.line((x + c * r * 1.42, y + s * r * 1.42), (x + c * r * 1.78, y + s * r * 1.78), r * 0.24, rgb(0xffb52e));
        }
        self.dot(x, y, r, rgb(0xffb52e));
        self.dot(x, y, r * 0.8, rgb(0xffc94f));
    }
    fn moon(&self, x: f32, y: f32, r: f32, pal: &Palette) {
        let c = self.at(x, y);
        let r = r * self.k;
        shape(self.p, &crescent(c, r, (r * 0.48, -r * 0.34), r * 0.84), if pal.dark { rgb(0xf3e6b8) } else { rgb(0x7d86c9) });
    }
    fn light(&self, day: bool, x: f32, y: f32, r: f32, pal: &Palette) {
        if day { self.sun(x, y, r) } else { self.moon(x, y, r * 1.25, pal) }
    }
    /// `s` é o tamanho: 1 enche a caixa.
    fn cloud(&self, x: f32, y: f32, s: f32, col: Color) {
        for (a, b, r) in [(-23.0, 2.0, 15.0), (0.0, -9.0, 22.0), (22.0, 3.0, 14.0)] {
            self.dot(x + a * s, y + b * s, r * s, col);
        }
        let o = self.at(x - 38.0 * s, y - 3.0 * s);
        self.p.fill(rect(o.0, o.1, 74.0 * s * self.k, 20.0 * s * self.k), 10.0 * s * self.k, col);
    }
}

/// O céu de uma hora. Serve do tamanho de um ícone ao de um cartaz.
pub fn art(p: &Painter, r: Rect, sky: Sky, day: bool, pal: &Palette) {
    let side = r.w.min(r.h);
    let r = r.center(side, side);
    if !p.sees(r) {
        return;
    }
    let a = Art { p, r, k: side / 100.0 };
    // No tema claro uma nuvem branca sumiria.
    let (front, back, gray) = if pal.dark { (rgb(0xe9eef6), rgb(0xa9b4c6), rgb(0xb7c1d1)) } else { (rgb(0xb3c0d3), rgb(0x8d9cb4), rgb(0x94a2b8)) };
    let water = rain(pal);
    let drops = |n: usize, top: f32| {
        for i in 0..n {
            let x = 50.0 + (i as f32 - (n as f32 - 1.0) / 2.0) * 17.0;
            a.line((x + 3.0, top + (i % 2) as f32 * 4.0), (x - 3.0, top + 15.0 + (i % 2) as f32 * 4.0), 5.0, water);
        }
    };
    match sky {
        Sky::Clear if day => a.sun(50.0, 50.0, 24.0),
        Sky::Clear => a.moon(50.0, 51.0, 33.0, pal),
        Sky::Partly => {
            a.light(day, 63.0, 36.0, 17.0, pal);
            a.cloud(45.0, 63.0, 0.92, front);
        }
        Sky::Cloudy => {
            a.cloud(62.0, 41.0, 0.68, back);
            a.cloud(46.0, 60.0, 0.95, front);
        }
        Sky::Fog => {
            a.cloud(50.0, 40.0, 0.86, gray);
            for (i, (x, w)) in [(20.0, 60.0), (28.0, 56.0), (22.0, 46.0)].into_iter().enumerate() {
                let y = 66.0 + i as f32 * 12.0;
                a.line((x, y), (x + w, y), 6.0, back.alpha(0.85 - i as f32 * 0.2));
            }
        }
        Sky::Rain => {
            a.cloud(50.0, 42.0, 0.98, gray);
            drops(4, 68.0);
        }
        Sky::Snow => {
            a.cloud(50.0, 42.0, 0.98, front);
            for (x, y) in [(28.0, 72.0), (50.0, 75.0), (72.0, 72.0), (39.0, 88.0), (61.0, 88.0)] {
                a.dot(x, y, 4.4, if pal.dark { rgb(0xbfe0ff) } else { rgb(0x5f9fd8) });
            }
        }
        Sky::Storm => {
            a.cloud(50.0, 40.0, 0.98, if pal.dark { rgb(0x8f9bb1) } else { rgb(0x74829b) });
            a.line((26.0, 68.0), (21.0, 81.0), 5.0, water);
            a.line((78.0, 68.0), (73.0, 81.0), 5.0, water);
            let v = [(53.0, 56.0), (38.0, 78.0), (49.0, 78.0), (43.0, 97.0), (64.0, 71.0), (53.0, 71.0), (60.0, 56.0)].map(|(x, y)| a.at(x, y));
            shape(p, &v, rgb(0xffc23d));
        }
    }
}
pub fn rain(pal: &Palette) -> Color {
    if pal.dark { rgb(0x64b1ff) } else { rgb(0x2b7fd6) }
}
/// Do azul do frio ao vermelho do calor.
pub fn warm(c: f32) -> Color {
    const S: [(f32, u32); 5] = [(-5.0, 0x5b9bff), (8.0, 0x4fc3d9), (18.0, 0x6fcf87), (26.0, 0xf6c445), (36.0, 0xf0643c)];
    let i = S.iter().rposition(|s| c >= s.0).unwrap_or(0).min(S.len() - 2);
    rgb(S[i].1).mix(rgb(S[i + 1].1), ((c - S[i].0) / (S[i + 1].0 - S[i].0)).clamp(0.0, 1.0))
}
/// A cor que desce do alto da janela. `edge`: perto de o sol nascer ou se pôr.
pub fn air(sky: Sky, day: bool, edge: bool) -> Color {
    match (sky, day) {
        (Sky::Clear | Sky::Partly, _) if edge => rgb(0xf08a4b),
        (Sky::Clear, true) => rgb(0x2f9bff),
        (Sky::Partly, true) => rgb(0x5ea6e0),
        (Sky::Clear | Sky::Partly, false) => rgb(0x3b46b0),
        (Sky::Storm, _) => rgb(0x6a55a8),
        (Sky::Rain, _) => rgb(0x4a78a6),
        (Sky::Snow, _) => rgb(0xa9cdea),
        (Sky::Fog | Sky::Cloudy, true) => rgb(0x8c9aae),
        (Sky::Fog | Sky::Cloudy, false) => rgb(0x4f5a78),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_lua_fica_dentro_do_circulo() {
        let v = crescent((50.0, 50.0), 30.0, (14.0, -10.0), 25.0);
        assert!(v.iter().all(|(x, y)| (x - 50.0).hypot(y - 50.0) < 30.01 && (x - 64.0).hypot(y - 40.0) > 24.99));
        // As duas pontas se encontram.
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).hypot(a.1 - b.1) < 0.01;
        assert!(near(v[32], v[33]) && near(v[0], v[65]));
    }
    #[test]
    fn do_frio_ao_calor() {
        assert_eq!((warm(-40.0), warm(36.0), warm(60.0)), (rgb(0x5b9bff), rgb(0xf0643c), rgb(0xf0643c)));
        assert_eq!(warm(18.0), rgb(0x6fcf87));
    }
}
