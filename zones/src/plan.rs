//! Como uma tela se divide. Cada corte separa um pedaço em dois; por isso não há buraco nem
//! zona em cima de outra, seja o que for que a pessoa arraste.
use smooth_shapes::{rect, Rect};

#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    Whole,
    /// `side`: um ao lado do outro. `at`: quanto fica com o primeiro, de 0 a 1.
    Cut { side: bool, at: f32, a: Box<Plan>, b: Box<Plan> },
}
/// Uma divisória que se arrasta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub cut: usize,
    pub side: bool,
    /// O pedaço inteiro que ela divide.
    pub all: Rect,
    pub at: f32,
}
/// Mais do que isso não cabe nos atalhos, nem na cabeça.
pub const MOST: usize = 12;
const LEAST: f32 = 0.08;

fn halves(r: Rect, side: bool, at: f32) -> (Rect, Rect) {
    if side {
        (rect(r.x, r.y, r.w * at, r.h), rect(r.x + r.w * at, r.y, r.w * (1.0 - at), r.h))
    } else {
        (rect(r.x, r.y, r.w, r.h * at), rect(r.x, r.y + r.h * at, r.w, r.h * (1.0 - at)))
    }
}
impl Plan {
    pub fn cut(side: bool, at: f32, a: Plan, b: Plan) -> Plan {
        Plan::Cut { side, at, a: Box::new(a), b: Box::new(b) }
    }
    pub fn count(&self) -> usize {
        match self {
            Plan::Whole => 1,
            Plan::Cut { a, b, .. } => a.count() + b.count(),
        }
    }
    pub fn text(&self) -> String {
        match self {
            Plan::Whole => ".".into(),
            Plan::Cut { side, at, a, b } => format!("{}{:.4} {} {}", if *side { 'l' } else { 'c' }, at, a.text(), b.text()),
        }
    }
    pub fn read(s: &str) -> Option<Plan> {
        fn one<'a>(w: &mut impl Iterator<Item = &'a str>, deep: usize) -> Option<Plan> {
            let s = w.next()?;
            if s == "." {
                return Some(Plan::Whole);
            }
            let side = match s.as_bytes().first()? {
                b'l' => true,
                b'c' => false,
                _ => return None,
            };
            let at = s[1..].parse::<f32>().ok().filter(|v| (LEAST - 0.001..=1.0 - LEAST + 0.001).contains(v) && deep < MOST)?;
            Some(Plan::cut(side, at, one(w, deep + 1)?, one(w, deep + 1)?))
        }
        let mut w = s.split_whitespace();
        let p = one(&mut w, 0)?;
        (w.next().is_none() && p.count() <= MOST).then_some(p)
    }
    /// Os pedaços, na ordem dos números.
    pub fn zones(&self, r: Rect) -> Vec<Rect> {
        match self {
            Plan::Whole => vec![r],
            Plan::Cut { side, at, a, b } => {
                let (x, y) = halves(r, *side, *at);
                let mut v = a.zones(x);
                v.extend(b.zones(y));
                v
            }
        }
    }
    /// O mesmo, com `gap` de folga entre eles e nas bordas.
    pub fn spaced(&self, r: Rect, gap: f32) -> Vec<Rect> {
        let g = gap / 2.0;
        self.zones(r.inset(g, g)).into_iter().map(|z| z.inset(g, g)).collect()
    }
    pub fn edges(&self, r: Rect) -> Vec<Edge> {
        fn go(p: &Plan, r: Rect, n: &mut usize, v: &mut Vec<Edge>) {
            if let Plan::Cut { side, at, a, b } = p {
                v.push(Edge { cut: *n, side: *side, all: r, at: *at });
                *n += 1;
                let (x, y) = halves(r, *side, *at);
                go(a, x, n, v);
                go(b, y, n, v);
            }
        }
        let mut v = vec![];
        go(self, r, &mut 0, &mut v);
        v
    }
    /// Leva a divisória `i` para `to`, sem esmagar ninguém.
    pub fn slide(&mut self, i: usize, to: f32) {
        fn go(p: &mut Plan, i: usize, n: &mut usize, to: f32) {
            if let Plan::Cut { at, a, b, .. } = p {
                if *n == i {
                    // Perto de um lugar redondo, encaixa.
                    let round = [0.25, 1.0 / 3.0, 0.5, 2.0 / 3.0, 0.75].into_iter().find(|r| (to - r).abs() < 0.012);
                    *at = round.unwrap_or(to).clamp(LEAST, 1.0 - LEAST);
                }
                *n += 1;
                go(a, i, n, to);
                go(b, i, n, to);
            }
        }
        go(self, i, &mut 0, to);
    }
    /// O pedaço `i`, para trocar.
    fn leaf(&mut self, i: usize) -> Option<&mut Plan> {
        match self {
            Plan::Whole => (i == 0).then_some(self),
            Plan::Cut { a, b, .. } => {
                let n = a.count();
                if i < n { a.leaf(i) } else { b.leaf(i - n) }
            }
        }
    }
    pub fn split(&mut self, i: usize, side: bool) -> bool {
        if self.count() >= MOST {
            return false;
        }
        self.leaf(i).map(|l| *l = Plan::cut(side, 0.5, Plan::Whole, Plan::Whole)).is_some()
    }
    /// Tira o pedaço `i`; o vizinho toma o lugar dele.
    pub fn join(&mut self, i: usize) {
        if let Plan::Cut { a, b, .. } = self {
            let n = a.count();
            let new = match (&mut **a, &mut **b) {
                (Plan::Whole, b) if i == 0 => b.clone(),
                (a, Plan::Whole) if i == n => a.clone(),
                (a, _) if i < n => return a.join(i),
                (_, b) => return b.join(i - n),
            };
            *self = new;
        }
    }
}
/// O pedaço em que cai o ponto; fora de todos, o mais perto.
pub fn under(v: &[Rect], x: f32, y: f32) -> Option<usize> {
    let far = |r: &Rect| (r.x - x).max(x - r.right()).max(0.0).hypot((r.y - y).max(y - r.bottom()).max(0.0));
    (0..v.len()).min_by(|a, b| far(&v[*a]).total_cmp(&far(&v[*b])))
}
/// O pedaço em que uma janela já está.
pub fn closest(v: &[Rect], w: Rect) -> Option<usize> {
    let far = |r: &Rect| (r.x - w.x).abs() + (r.y - w.y).abs() + (r.right() - w.right()).abs() + (r.bottom() - w.bottom()).abs();
    (0..v.len()).min_by(|a, b| far(&v[*a]).total_cmp(&far(&v[*b])))
}
/// O vizinho numa direção.
pub fn beside(v: &[Rect], from: usize, (dx, dy): (f32, f32)) -> Option<usize> {
    let f = v[from];
    (0..v.len())
        .filter(|i| *i != from)
        .filter_map(|i| {
            let (x, y) = (v[i].cx() - f.cx(), v[i].cy() - f.cy());
            let (along, across) = (x * dx + y * dy, (x * dy + y * dx).abs());
            (along > 1.0).then_some((i, along + across * 2.0))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|x| x.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn three() -> Plan {
        Plan::cut(true, 0.6, Plan::Whole, Plan::cut(false, 0.5, Plan::Whole, Plan::Whole))
    }
    #[test]
    fn divide_e_junta() {
        let mut p = three();
        let r = rect(0.0, 0.0, 1000.0, 600.0);
        let whole = |v: Vec<Rect>| v.into_iter().map(|z| rect(z.x.round(), z.y.round(), z.w.round(), z.h.round())).collect::<Vec<_>>();
        assert_eq!(whole(p.zones(r)), [rect(0.0, 0.0, 600.0, 600.0), rect(600.0, 0.0, 400.0, 300.0), rect(600.0, 300.0, 400.0, 300.0)]);
        assert_eq!(p.spaced(r, 10.0)[0].x, 10.0);
        assert!((p.spaced(r, 10.0)[1].x - p.spaced(r, 10.0)[0].right() - 10.0).abs() < 0.01);
        assert!(p.split(2, true));
        assert_eq!(p.count(), 4);
        p.join(1);
        assert_eq!(p.count(), 3);
        assert_eq!(whole(p.zones(r))[1], rect(600.0, 0.0, 200.0, 600.0));
        p.join(0);
        assert_eq!(p, Plan::cut(true, 0.5, Plan::Whole, Plan::Whole));
        p.join(1);
        assert_eq!(p, Plan::Whole);
        p.join(0);
        assert_eq!(p, Plan::Whole);
    }
    #[test]
    fn cobre_a_tela_sem_sobra() {
        let mut p = Plan::Whole;
        for i in 0..MOST - 1 {
            assert!(p.split(i * 7 % p.count(), i % 2 == 0));
            p.slide(i / 2, 0.07 * i as f32);
        }
        assert!(!p.split(0, true));
        let r = rect(0.0, 0.0, 1920.0, 1040.0);
        let v = p.zones(r);
        assert_eq!(v.len(), MOST);
        assert!((v.iter().map(|z| z.w * z.h).sum::<f32>() - r.w * r.h).abs() < 10.0);
        assert_eq!(p.edges(r).len(), MOST - 1);
        assert_eq!(Plan::read(&p.text()).unwrap().text(), p.text());
    }
    #[test]
    fn arrasta_e_le() {
        let mut p = three();
        p.slide(0, 0.505);
        p.slide(1, 5.0);
        assert_eq!(p.text(), "l0.5000 . c0.9200 . .");
        for bad in ["", "l0.5 .", "x", "l0.5 . . .", "l9 . .", "l0.5 . lNaN . ."] {
            assert_eq!(Plan::read(bad), None, "{bad}");
        }
    }
    #[test]
    fn anda_entre_zonas() {
        let v = three().zones(rect(0.0, 0.0, 1000.0, 600.0));
        assert_eq!(under(&v, 700.0, 500.0), Some(2));
        assert_eq!(under(&v, -50.0, 10.0), Some(0));
        assert_eq!(closest(&v, rect(610.0, 5.0, 380.0, 290.0)), Some(1));
        assert_eq!(beside(&v, 1, (0.0, 1.0)), Some(2));
        assert_eq!(beside(&v, 1, (-1.0, 0.0)), Some(0));
        assert_eq!(beside(&v, 0, (-1.0, 0.0)), None);
    }
}
