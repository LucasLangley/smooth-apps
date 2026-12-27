//! A moldura que se arrasta sobre a imagem, no corte e na prévia. Tudo de 0 a 1 na imagem.
use smooth_shapes::{rect, Rect};

pub type Frame = [f32; 4];
pub const LEFT: u8 = 1;
pub const TOP: u8 = 2;
pub const RIGHT: u8 = 4;
pub const BASE: u8 = 8;
/// A moldura toda.
pub const ALL: u8 = 15;
/// Menor que isto foi um clique, não um arrasto.
pub const LEAST: f32 = 0.015;

/// Que parte da moldura está sob o ponteiro; 0 começa uma nova.
pub fn grab(f: Option<Frame>, img: Rect, at: (f32, f32)) -> u8 {
    let Some(f) = f else { return 0 };
    let r = over(f, img);
    let near = 12.0f32;
    if !r.inset(-near, -near).contains(at.0, at.1) {
        return 0;
    }
    // Numa moldura estreita, vale o lado mais perto.
    let side = |v: f32, a: f32, b: f32, x: u8, y: u8| if (v - a).abs() <= near && (v - a).abs() <= (v - b).abs() { x } else if (v - b).abs() <= near { y } else { 0 };
    match side(at.0, r.x, r.right(), LEFT, RIGHT) | side(at.1, r.y, r.bottom(), TOP, BASE) {
        0 if f == [0.0, 0.0, 1.0, 1.0] => 0,
        0 => ALL,
        g => g,
    }
}
/// Arrasta de `a` até `b` a parte escolhida.
pub fn pull(f: Frame, grip: u8, a: (f32, f32), b: (f32, f32)) -> Frame {
    let lim = |v: f32| v.clamp(0.0, 1.0);
    if grip == 0 {
        let (a, b) = ((lim(a.0), lim(a.1)), (lim(b.0), lim(b.1)));
        return [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)];
    }
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    if grip == ALL {
        let (dx, dy) = (dx.clamp(-f[0], 1.0 - f[2]), dy.clamp(-f[1], 1.0 - f[3]));
        return [f[0] + dx, f[1] + dy, f[2] + dx, f[3] + dy];
    }
    let mut n = f;
    if grip & LEFT != 0 { n[0] = (f[0] + dx).clamp(0.0, (f[2] - LEAST).max(0.0)) }
    if grip & TOP != 0 { n[1] = (f[1] + dy).clamp(0.0, (f[3] - LEAST).max(0.0)) }
    if grip & RIGHT != 0 { n[2] = (f[2] + dx).clamp((f[0] + LEAST).min(1.0), 1.0) }
    if grip & BASE != 0 { n[3] = (f[3] + dy).clamp((f[1] + LEAST).min(1.0), 1.0) }
    n
}
pub fn tiny(f: Frame) -> bool {
    f[2] - f[0] < LEAST || f[3] - f[1] < LEAST
}
/// Onde a moldura fica na janela.
pub fn over(f: Frame, img: Rect) -> Rect {
    rect(img.x + f[0] * img.w, img.y + f[1] * img.h, (f[2] - f[0]) * img.w, (f[3] - f[1]) * img.h)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pega_e_arrasta() {
        let img = rect(100.0, 0.0, 200.0, 400.0);
        let f = [0.25, 0.25, 0.75, 0.75];
        assert_eq!(grab(None, img, (150.0, 100.0)), 0);
        assert_eq!(grab(Some(f), img, (152.0, 98.0)), LEFT | TOP);
        assert_eq!(grab(Some(f), img, (250.0, 200.0)), RIGHT);
        assert_eq!(grab(Some(f), img, (200.0, 200.0)), ALL);
        assert_eq!(grab(Some(f), img, (120.0, 200.0)), 0);
        // Com a página toda marcada, arrastar no meio marca outra parte.
        assert_eq!(grab(Some([0.0, 0.0, 1.0, 1.0]), img, (200.0, 200.0)), 0);
        assert_eq!(pull(f, 0, (0.9, 0.8), (0.2, -3.0)), [0.2, 0.0, 0.9, 0.8]);
        assert_eq!(pull(f, ALL, (0.5, 0.5), (2.0, 0.5)), [0.5, 0.25, 1.0, 0.75]);
        assert_eq!(pull(f, LEFT | TOP, (0.0, 0.0), (-0.125, 0.125)), [0.125, 0.375, 0.75, 0.75]);
        // Um lado não passa do outro.
        let n = pull(f, RIGHT, (0.75, 0.0), (0.0, 0.0));
        assert!(n[2] > n[0] && !tiny([0.0, 0.0, 0.5, 0.5]) && tiny([0.5, 0.5, 0.5, 0.9]));
    }
}
