//! Reparte um retângulo em blocos com área proporcional ao tamanho, o mais quadrados que der.
use smooth_shapes::{rect, Rect};

/// `sizes` do maior para o menor. Devolve um retângulo para cada um, na mesma ordem.
pub fn blocks(sizes: &[f64], into: Rect) -> Vec<Rect> {
    let sum: f64 = sizes.iter().sum();
    if sum <= 0.0 || into.w <= 0.0 || into.h <= 0.0 {
        return vec![rect(into.x, into.y, 0.0, 0.0); sizes.len()];
    }
    let k = into.w as f64 * into.h as f64 / sum;
    let v: Vec<f64> = sizes.iter().map(|s| s * k).collect();
    let mut out = Vec::with_capacity(v.len());
    let (mut x, mut y, mut w, mut h) = (into.x as f64, into.y as f64, into.w as f64, into.h as f64);
    let mut i = 0;
    while i < v.len() {
        let side = w.min(h).max(1e-6);
        // Quanto o pior bloco da fileira foge de um quadrado.
        let worst = |sum: f64, most: f64, least: f64| {
            let s = sum * sum;
            let q = side * side;
            (q * most / s).max(s / (q * least.max(1e-9)))
        };
        let (mut n, mut sum) = (i + 1, v[i]);
        while n < v.len() && worst(sum + v[n], v[i], v[n]) <= worst(sum, v[i], v[n - 1]) {
            sum += v[n];
            n += 1;
        }
        let deep = sum / side;
        let mut at = 0.0;
        for a in &v[i..n] {
            let long = if deep > 0.0 { a / deep } else { 0.0 };
            out.push(if w >= h { rect(x as f32, (y + at) as f32, deep as f32, long as f32) } else { rect((x + at) as f32, y as f32, long as f32, deep as f32) });
            at += long;
        }
        if w >= h {
            x += deep;
            w = (w - deep).max(0.0);
        } else {
            y += deep;
            h = (h - deep).max(0.0);
        }
        i = n;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proporcional_e_dentro() {
        let into = rect(10.0, 20.0, 600.0, 400.0);
        for v in [vec![6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0], vec![1.0], vec![1e12, 1e6, 1.0], (1..200).rev().map(|n| n as f64).collect()] {
            let sum: f64 = v.iter().sum();
            let r = blocks(&v, into);
            assert_eq!(r.len(), v.len());
            for (a, s) in r.iter().zip(&v) {
                let want = (s / sum * 240_000.0) as f32;
                assert!((a.w * a.h - want).abs() < want * 0.01 + 1.0, "{a:?} {want}");
                assert!(a.x >= into.x - 0.1 && a.y >= into.y - 0.1 && a.right() <= into.right() + 0.1 && a.bottom() <= into.bottom() + 0.1, "{a:?}");
            }
            for (i, a) in r.iter().enumerate() {
                for b in &r[i + 1..] {
                    let (w, h) = (a.right().min(b.right()) - a.x.max(b.x), a.bottom().min(b.bottom()) - a.y.max(b.y));
                    assert!(w < 0.1 || h < 0.1, "{a:?} por cima de {b:?}");
                }
            }
        }
        // Sem nada para mostrar, nada quebra.
        assert!(blocks(&[], into).is_empty());
        assert_eq!(blocks(&[0.0, 0.0], into).len(), 2);
    }
}
