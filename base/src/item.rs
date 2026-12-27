//! O desenho de um arquivo: a pasta na cor do Smooth e o nome em duas linhas.
use smooth_compose::Painter;
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};

/// Corta no meio o que não cabe: o fim do nome é o que distingue "foto 1" de "foto 2".
pub fn middle(p: &Painter, s: &str, w: f32, size: f32, weight: u16) -> String {
    if p.measure(s, size, weight) <= w {
        return s.into();
    }
    let c: Vec<char> = s.chars().collect();
    let ext = c.iter().rev().position(|x| *x == '.').filter(|n| *n <= 5).map_or(0, |n| n + 1);
    let mut tail = (ext + 5).min(c.len() / 2);
    let mut head = c.len() - tail;
    loop {
        let t = format!("{}…{}", c[..head].iter().collect::<String>().trim_end(), c[c.len() - tail..].iter().collect::<String>());
        if p.measure(&t, size, weight) <= w || head + tail < 3 {
            return t;
        }
        if head > 3 {
            head -= 1;
        } else {
            tail = tail.saturating_sub(1);
            head = head.clamp(1, 3);
            if tail == 0 {
                return t;
            }
        }
    }
}

/// Quebra um nome em duas linhas, de preferência num espaço, num sinal ou antes de uma maiúscula.
pub fn split<'a>(p: &Painter, s: &'a str, w: f32, size: f32, weight: u16) -> (&'a str, &'a str) {
    if p.measure(s, size, weight) <= w {
        return (s, "");
    }
    let (mut fits, mut soft, mut wide, mut small) = (0, 0, 0.0, false);
    for (i, c) in s.char_indices() {
        wide += p.measure(c.encode_utf8(&mut [0; 4]), size, weight);
        if small && c.is_uppercase() {
            soft = i;
        }
        small = c.is_lowercase();
        if wide > w {
            break;
        }
        fits = i + c.len_utf8();
        if matches!(c, ' ' | '-' | '_' | '.' | ')') {
            soft = fits;
        }
    }
    let at = if soft * 3 > fits { soft } else { fits };
    (s[..at].trim_end(), s[at..].trim_start())
}

/// Uma pasta na cor do Smooth.
pub fn folder(p: &Painter, a: Rect, pal: &Palette, icon: Option<char>, cut: bool) {
    let c = if cut { pal.accent.mix(pal.solid, 0.55) } else { pal.accent };
    let q = a.w * 0.10;
    let back = c.mix(Color::BLACK, 0.34);
    p.fill(rect(a.x, a.y, a.w * 0.46, a.h * 0.5), q, back);
    p.fill(rect(a.x, a.y + a.h * 0.13, a.w, a.h * 0.8), q, back);
    let f = rect(a.x, a.y + a.h * 0.27, a.w, a.h * 0.73);
    p.fill_gradient(f, q, &[(0.0, c.mix(Color::WHITE, 0.20)), (1.0, c.mix(Color::BLACK, 0.10))], false);
    p.stroke(f, q, (a.w * 0.012).max(0.6), Color::WHITE.alpha(0.22));
    if let Some(i) = icon {
        p.icon(i, f, a.h * 0.32, Color::BLACK.alpha(0.42));
    }
}
