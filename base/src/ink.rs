//! Riscos: o que a caneta, o marca-texto, as setas e as formas deixam. O mesmo desenho serve para
//! mostrar enquanto se risca e para gravar na imagem.
use smooth_compose::Painter;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Pen,
    Marker,
    Line,
    Arrow,
    Box,
    Oval,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub tool: Tool,
    pub color: Color,
    pub width: f32,
    pub fill: bool,
    /// Em pixels da imagem. Nas formas só contam o primeiro e o último.
    pub points: Vec<(f32, f32)>,
}
impl Stroke {
    pub fn new(tool: Tool, color: Color, width: f32, fill: bool, at: (f32, f32)) -> Stroke {
        Stroke { tool, color, width, fill, points: vec![at] }
    }
    fn free(&self) -> bool {
        matches!(self.tool, Tool::Pen | Tool::Marker)
    }
    /// `square`: com Shift, a forma fica regular e a linha em ângulos certos.
    pub fn to(&mut self, at: (f32, f32), square: bool) {
        if self.free() {
            if self.points.last().is_some_and(|l| (l.0 - at.0).abs() + (l.1 - at.1).abs() >= 0.7) {
                self.points.push(at);
            }
            return;
        }
        let a = self.points[0];
        let (dx, dy) = (at.0 - a.0, at.1 - a.1);
        let at = match self.tool {
            _ if !square => at,
            Tool::Line | Tool::Arrow => {
                let step = std::f32::consts::FRAC_PI_4;
                let (t, far) = ((dy.atan2(dx) / step).round() * step, dx.hypot(dy));
                (a.0 + t.cos() * far, a.1 + t.sin() * far)
            }
            _ => {
                let m = dx.abs().max(dy.abs());
                (a.0 + m.copysign(dx), a.1 + m.copysign(dy))
            }
        };
        self.points.truncate(1);
        self.points.push(at);
    }
    pub fn frame(&self) -> Rect {
        let (a, b) = (self.points[0], *self.points.last().unwrap());
        rect(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
    }
    /// Um toque sem arrastar não faz uma forma.
    pub fn empty(&self) -> bool {
        !self.free() && { let f = self.frame(); f.w.max(f.h) < 2.0 }
    }
    /// Tudo o que o risco toca, com folga para a espessura.
    pub fn bounds(&self) -> Rect {
        let m = self.width * if self.tool == Tool::Arrow { 3.2 } else { 1.0 } + 2.0;
        let mut r = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in &self.points {
            r = (r.0.min(p.0), r.1.min(p.1), r.2.max(p.0), r.3.max(p.1));
        }
        rect(r.0 - m, r.1 - m, r.2 - r.0 + m * 2.0, r.3 - r.1 + m * 2.0)
    }
    /// `at`: onde fica o canto da imagem; `z`: quanto ela está ampliada.
    pub fn draw(&self, p: &Painter, at: (f32, f32), z: f32) {
        let on = |q: &(f32, f32)| (at.0 + q.0 * z, at.1 + q.1 * z);
        let w = self.width * z;
        match self.tool {
            Tool::Pen | Tool::Marker => {
                let c = if self.tool == Tool::Marker { self.color.alpha(self.color.a * 0.42) } else { self.color };
                let v: Vec<_> = smooth(&self.points).iter().map(on).collect();
                p.line(&v, w, c);
            }
            Tool::Line => p.line(&[on(&self.points[0]), on(self.points.last().unwrap())], w, self.color),
            Tool::Arrow => {
                let (a, b) = (on(&self.points[0]), on(self.points.last().unwrap()));
                let far = (b.0 - a.0).hypot(b.1 - a.1);
                if far < 1.0 {
                    return;
                }
                let (ux, uy) = ((b.0 - a.0) / far, (b.1 - a.1) / far);
                let h = (w * 3.4).max(9.0 * z).min(far);
                let wing = |s: f32| (b.0 - ux * h * 0.88 - uy * h * 0.62 * s, b.1 - uy * h * 0.88 + ux * h * 0.62 * s);
                p.line(&[a, b], w, self.color);
                p.line(&[wing(1.0), b, wing(-1.0)], w, self.color);
            }
            Tool::Box | Tool::Oval => {
                let f = self.frame();
                let r = rect(at.0 + f.x * z, at.1 + f.y * z, f.w * z, f.h * z);
                let q = if self.tool == Tool::Oval { None } else { Some((w * 0.8).min(6.0 * z)) };
                match (q, self.fill) {
                    (Some(q), true) => p.fill(r, q, self.color),
                    (Some(q), false) => p.stroke(r.inset(-w / 2.0, -w / 2.0), q + w / 2.0, w, self.color),
                    (None, fill) => p.oval(r, if fill { 0.0 } else { w }, self.color),
                }
            }
        }
    }
}
/// Passa uma curva pelos pontos, para o risco não parecer feito de retas.
pub fn smooth(v: &[(f32, f32)]) -> Vec<(f32, f32)> {
    if v.len() < 3 {
        return v.to_vec();
    }
    let mid = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let mut o = vec![v[0]];
    let mut from = v[0];
    for i in 1..v.len() - 1 {
        let (c, to) = (v[i], if i + 2 == v.len() { v[i + 1] } else { mid(v[i], v[i + 1]) });
        let n = (((c.0 - from.0).hypot(c.1 - from.1) + (to.0 - c.0).hypot(to.1 - c.1)) / 3.0).ceil().clamp(1.0, 24.0) as usize;
        for s in 1..=n {
            let t = s as f32 / n as f32;
            let u = 1.0 - t;
            o.push((u * u * from.0 + 2.0 * u * t * c.0 + t * t * to.0, u * u * from.1 + 2.0 * u * t * c.1 + t * t * to.1));
        }
        from = to;
    }
    o
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formas_regulares() {
        let mut s = Stroke::new(Tool::Box, Color::WHITE, 4.0, false, (10.0, 10.0));
        s.to((30.0, 5.0), true);
        assert_eq!(s.frame(), rect(10.0, -10.0, 20.0, 20.0));
        let mut l = Stroke::new(Tool::Line, Color::WHITE, 4.0, false, (0.0, 0.0));
        assert!(l.empty());
        l.to((100.0, 8.0), true);
        assert!(l.points[1].1.abs() < 0.01 && !l.empty());
    }
    #[test]
    fn curva_comeca_e_termina_no_lugar() {
        let v = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (20.0, 10.0)];
        let s = smooth(&v);
        assert!(s.len() > 8 && s[0] == v[0]);
        let e = s.last().unwrap();
        assert!((e.0 - 20.0).abs() < 1e-3 && (e.1 - 10.0).abs() < 1e-3);
    }
}
