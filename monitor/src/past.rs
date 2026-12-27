//! O que já se mediu, para o gráfico: até uma hora, um valor por segundo.
use std::collections::VecDeque;

pub const MOST: usize = 3600;
#[derive(Clone, Default)]
pub struct Past {
    v: VecDeque<f32>,
    /// Quantos já entraram ao todo.
    n: usize,
}
impl Past {
    /// `NAN`: não havia o que medir.
    pub fn push(&mut self, x: f32) {
        self.n += 1;
        self.v.push_back(x);
        if self.v.len() > MOST {
            self.v.pop_front();
        }
    }
    pub fn last(&self, seconds: usize) -> impl Iterator<Item = f32> + '_ {
        self.v.iter().skip(self.v.len().saturating_sub(seconds)).copied()
    }
    /// Há quantos segundos (contando de agora) valia quanto.
    pub fn ago(&self, s: usize) -> Option<f32> {
        self.v.len().checked_sub(s + 1).and_then(|i| self.v.get(i)).copied().filter(|v| v.is_finite())
    }
    /// Os últimos `seconds` em no máximo `points` pontos: cada ponto é o maior do seu pedaço, para um pico não sumir.
    /// Os pedaços são contados desde o começo da medida: assim o gráfico anda sem tremer.
    pub fn points(&self, seconds: usize, points: usize) -> Vec<f32> {
        let by = seconds.div_ceil(points.max(2)).max(1);
        let first = self.n - self.v.len();
        let from = self.n.saturating_sub(seconds).max(first);
        let mut out: Vec<f32> = vec![];
        let mut part = usize::MAX;
        for i in from..self.n {
            let x = self.v[i - first];
            if i / by != part {
                part = i / by;
                out.push(f32::NAN);
            }
            if let Some(o) = out.last_mut() {
                *o = o.max(x);
            }
        }
        out.iter().map(|v| if v.is_finite() { *v } else { 0.0 }).collect()
    }
    /// Menor, médio e maior.
    pub fn sum(&self, seconds: usize) -> Option<(f32, f32, f32)> {
        let (mut a, mut t, mut b, mut n) = (f32::MAX, 0.0f64, f32::MIN, 0);
        for x in self.last(seconds).filter(|x| x.is_finite()) {
            (a, t, b, n) = (a.min(x), t + x as f64, b.max(x), n + 1);
        }
        (n > 0).then(|| (a, (t / n as f64) as f32, b))
    }
}
/// O teto do gráfico: o primeiro número redondo que cobre tudo.
pub fn top(v: f32) -> f32 {
    if v.is_nan() || v <= 0.0 {
        return 1.0;
    }
    let ten = 10f32.powf(v.log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|k| k * ten).find(|t| *t >= v * 0.999).unwrap_or(v)
}
/// O mesmo para bytes por segundo, que se contam de 1024 em 1024. Nunca menos de 100 KB: parado, o gráfico fica rente
/// ao chão.
pub fn top_bytes(v: f32) -> f32 {
    let v = v.max(100.0 * 1024.0);
    let mut unit = 1024.0;
    while v > 500.0 * unit {
        unit *= 1024.0;
    }
    unit * top(v / unit).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pontos_do_grafico() {
        let mut p = Past::default();
        assert!(p.points(60, 100).is_empty() && p.sum(60).is_none());
        (0..100).for_each(|i| p.push(i as f32));
        assert_eq!(p.points(10, 100), (90..100).map(|i| i as f32).collect::<Vec<_>>());
        assert_eq!((p.ago(0), p.ago(99), p.ago(100)), (Some(99.0), Some(0.0), None));
        assert_eq!(p.sum(4), Some((96.0, 97.5, 99.0)));
        // De dez em dez, e o pico de cada dezena fica.
        let q = p.points(100, 10);
        assert_eq!(q, (0..10).map(|i| i as f32 * 10.0 + 9.0).collect::<Vec<_>>());
        // Um segundo depois, os pedaços antigos continuam iguais.
        p.push(5.0);
        assert_eq!(p.points(100, 10)[1..10], q[1..]);
        (0..2 * MOST).for_each(|_| p.push(f32::NAN));
        assert!(p.points(60, 60).iter().all(|v| *v == 0.0) && p.sum(60).is_none() && p.ago(3).is_none());
        assert_eq!(p.last(usize::MAX).count(), MOST);
    }
    #[test]
    fn tetos_redondos() {
        assert_eq!([top(0.0), top(3.0), top(100.0), top(101.0)], [1.0, 5.0, 100.0, 200.0]);
        assert!((top(0.03) - 0.05).abs() < 1e-6);
        let k = 1024.0;
        assert_eq!([top_bytes(0.0), top_bytes(130.0 * k), top_bytes(600.0 * k), top_bytes(3.0 * k * k)], [100.0 * k, 200.0 * k, k * k, 5.0 * k * k]);
    }
}
