//! A conta do zoom: onde a foto fica e de que tamanho. Em pixels da janela.
use crate::read::fit_scale;
use smooth_shapes::Rect;

/// O meio da foto e quantos pixels da tela vale um dela.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub x: f32,
    pub y: f32,
    pub s: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Onde a foto aparece.
    pub area: Rect,
    /// Onde ela cabe inteira, sem nada por cima.
    pub free: Rect,
    /// O tamanho real, sem contar os giros.
    pub size: (f32, f32),
    /// Quartos de volta.
    pub turns: i32,
}

impl View {
    fn odd(&self) -> bool {
        self.turns.rem_euclid(2) == 1
    }
    /// A largura e a altura como se vê.
    fn seen(&self) -> (f32, f32) {
        if self.odd() { (self.size.1, self.size.0) } else { self.size }
    }
    /// A caixa em que a foto deve caber, na posição do arquivo.
    pub fn room(&self) -> (f32, f32) {
        if self.odd() { (self.free.h, self.free.w) } else { (self.free.w, self.free.h) }
    }
    pub fn fit(&self) -> f32 {
        let r = self.room();
        fit_scale(self.size.0, self.size.1, r.0, r.1)
    }
    pub fn most(&self) -> f32 {
        (self.fit() * 4.0).max(16.0)
    }
    /// Inteira, no meio, com as bordas em pixels inteiros para ficar nítida.
    pub fn home(&self) -> Pose {
        let s = self.fit();
        let (w, h) = self.seen();
        let edge = |mid: f32, side: f32| (mid - side / 2.0).round() + side / 2.0;
        Pose { x: edge(self.free.cx(), (w * s).round()), y: edge(self.free.cy(), (h * s).round()), s }
    }
    /// Até onde o meio pode ir sem abrir um vão.
    fn reach(&self, s: f32) -> ((f32, f32), (f32, f32)) {
        let (w, h) = self.seen();
        let one = |side: f32, from: f32, to: f32, mid: f32| if side <= to - from { (mid, mid) } else { (to - side / 2.0, from + side / 2.0) };
        let (a, m) = (self.area, self.free);
        let (w, h) = (w * s, h * s);
        let x = if w <= m.w { (m.cx(), m.cx()) } else { one(w, a.x, a.right(), a.cx()) };
        let y = if h <= m.h { (m.cy(), m.cy()) } else { one(h, a.y, a.bottom(), a.cy()) };
        (x, y)
    }
    pub fn hold(&self, p: Pose) -> Pose {
        let (x, y) = self.reach(p.s);
        Pose { x: p.x.clamp(x.0, x.1), y: p.y.clamp(y.0, y.1), s: p.s }
    }
    /// Passando da beira, resiste em vez de travar.
    pub fn soft(&self, p: Pose) -> Pose {
        let q = self.hold(p);
        Pose { x: q.x + (p.x - q.x) * 0.32, y: q.y + (p.y - q.y) * 0.32, s: p.s }
    }
    /// Muda o tamanho sem tirar do lugar o ponto `at`. `None` quando volta a caber inteira.
    pub fn zoom(&self, from: Pose, at: (f32, f32), to: f32) -> Option<Pose> {
        if to <= self.fit() * 1.004 {
            return None;
        }
        let s = to.min(self.most());
        let k = s / from.s;
        Some(self.hold(Pose { x: at.0 - (at.0 - from.x) * k, y: at.1 - (at.1 - from.y) * k, s }))
    }
    /// A parte da foto que aparece, de 0 a 1 em cada lado, na posição do arquivo.
    pub fn shown(&self, p: Pose) -> Rect {
        let a = self.area;
        let mut v = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for (x, y) in [(a.x, a.y), (a.right(), a.y), (a.x, a.bottom()), (a.right(), a.bottom())] {
            let (x, y) = ((x - p.x) / p.s, (y - p.y) / p.s);
            let (x, y) = match self.turns.rem_euclid(4) {
                0 => (x, y),
                1 => (y, -x),
                2 => (-x, -y),
                _ => (-y, x),
            };
            let (x, y) = (x / self.size.0 + 0.5, y / self.size.1 + 0.5);
            v = [v[0].min(x), v[1].min(y), v[2].max(x), v[3].max(y)];
        }
        let v = v.map(|n| n.clamp(0.0, 1.0));
        Rect { x: v[0], y: v[1], w: v[2] - v[0], h: v[3] - v[1] }
    }
}

/// Dividir por quanto para ter, no mínimo, um ponto da foto por pixel da tela.
pub fn depth(s: f32) -> u32 {
    let mut d = 1;
    while d < 64 && 1.0 / (d * 2) as f32 >= s {
        d *= 2;
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_shapes::rect;
    fn v(w: f32, h: f32, turns: i32) -> View {
        View { area: rect(0.0, 0.0, 1000.0, 700.0), free: rect(20.0, 20.0, 960.0, 580.0), size: (w, h), turns }
    }
    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn cabe_e_nao_cresce() {
        let p = v(4000.0, 3000.0, 0).home();
        assert!(near(p.s * 4000.0, 773.0) && near(p.y, 310.0), "{p:?}");
        // De lado, é a altura que passa a mandar.
        assert!((v(4000.0, 3000.0, 1).home().s * 4000.0 - 580.0).abs() < 1.0);
        let p = v(100.0, 60.0, 0).home();
        assert_eq!((p.s, p.x, p.y), (1.0, 500.0, 310.0));
        // Borda em pixel inteiro, mesmo com lado ímpar.
        assert_eq!((v(101.0, 60.0, 0).home().x - 50.5).fract(), 0.0);
    }
    #[test]
    fn o_ponto_sob_o_ponteiro_nao_sai_do_lugar() {
        let v = v(4000.0, 3000.0, 0);
        let a = v.zoom(v.home(), (500.0, 350.0), 0.8).unwrap();
        for at in [(430.0, 300.0), (560.0, 400.0)] {
            let b = v.zoom(a, at, 1.3).unwrap();
            let point = |p: Pose| ((at.0 - p.x) / p.s, (at.1 - p.y) / p.s);
            assert!(near(point(a).0, point(b).0) && near(point(a).1, point(b).1));
        }
        assert_eq!(v.zoom(a, (0.0, 0.0), 0.01), None);
        assert_eq!(v.zoom(a, (0.0, 0.0), 900.0).unwrap().s, 16.0);
    }
    #[test]
    fn nao_abre_vao_na_beira() {
        let v = v(4000.0, 3000.0, 0);
        let p = v.hold(Pose { x: 9000.0, y: -9000.0, s: 1.0 });
        assert_eq!((p.x - 2000.0, p.y + 1500.0), (0.0, 700.0));
        assert!(v.soft(Pose { x: 2100.0, y: 0.0, s: 1.0 }).x > 2000.0);
    }
    #[test]
    fn a_parte_que_aparece() {
        let v0 = v(4000.0, 3000.0, 0);
        let all = v0.shown(v0.home());
        assert!(near(all.w, 1.0) && near(all.h, 1.0));
        let r = v0.shown(Pose { x: 2000.0, y: 1500.0, s: 1.0 });
        assert!(near(r.x, 0.0) && near(r.y, 0.0) && near(r.w, 0.25) && near(r.h, 700.0 / 3000.0));
        // Girada à direita, o canto de cima à esquerda da tela mostra o de baixo à esquerda da foto.
        let r = v(4000.0, 3000.0, 1).shown(Pose { x: 1500.0, y: 2000.0, s: 1.0 });
        assert!(near(r.x, 0.0) && near(r.y + r.h, 1.0) && near(r.w, 0.175), "{r:?}");
    }
    #[test]
    fn detalhe_na_medida() {
        assert_eq!([0.2, 0.25, 0.3, 0.5, 0.51, 1.0, 9.0].map(depth), [4, 4, 2, 2, 1, 1, 1]);
    }
}
