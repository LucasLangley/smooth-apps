//! A barra de formato: o que há nela, onde cada coisa fica e como se desenha.
use crate::model::{Mark, Side};
use crate::Act;
use smooth_base::shell::{Ui, BAR, PAD};
use smooth_base::{style, tr};
use smooth_compose::{Align, Painter};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};

const TALL: f32 = 34.0;
const ONE: f32 = 31.0;
/// Entre um grupo e outro.
const GAP: f32 = 10.0;

/// O que está valendo onde o cursor está.
#[derive(Clone, PartialEq)]
pub struct Now {
    pub style: &'static str,
    pub font: String,
    pub size: String,
    pub on: [bool; 4],
    pub ink: Option<u32>,
    pub pen: Option<u32>,
    pub side: Side,
    pub list: Option<Mark>,
    pub link: bool,
}
const GROUPS: [&[(Act, f32)]; 7] = [
    &[(Act::PickStyle, 96.0), (Act::PickFont, 142.0), (Act::PickSize, 60.0)],
    &[(Act::Bold, ONE), (Act::Italic, ONE), (Act::Under, ONE), (Act::Strike, ONE)],
    &[(Act::PickInk, ONE), (Act::PickPen, ONE)],
    &[(Act::Side(Side::Left), ONE), (Act::Side(Side::Center), ONE), (Act::Side(Side::Right), ONE), (Act::Side(Side::Both), ONE)],
    &[(Act::List(Mark::Dot), ONE), (Act::List(Mark::Num), ONE)],
    &[(Act::Indent(false), ONE), (Act::Indent(true), ONE), (Act::PickPara, ONE)],
    &[(Act::Picture, ONE), (Act::Link, ONE)],
];
/// Cada botão no lugar, e a altura toda. O que não cabe numa linha desce inteiro, por grupo.
pub fn places(w: f32) -> (Vec<(Act, Rect)>, f32) {
    let (mut x, mut y, mut v) = (PAD, BAR, vec![]);
    for g in GROUPS {
        let gaps = if g[0].0 == Act::PickStyle { 6.0 } else { 0.0 };
        let long: f32 = g.iter().map(|t| t.1 + gaps).sum();
        if x > PAD && x + long - gaps > w - PAD {
            (x, y) = (PAD, y + TALL + 4.0);
        }
        for (a, wide) in g {
            v.push((*a, rect(x, y, *wide, TALL)));
            x += wide + gaps;
        }
        x += GAP - gaps.min(4.0);
    }
    (v, y + TALL + 8.0 - BAR)
}
fn tip(a: Act) -> &'static str {
    match a {
        Act::PickStyle => tr!("Título ou texto"),
        Act::PickFont => tr!("Fonte"),
        Act::PickSize => tr!("Tamanho"),
        Act::Bold => tr!("Negrito (Ctrl+B)"),
        Act::Italic => tr!("Itálico (Ctrl+I)"),
        Act::Under => tr!("Sublinhado (Ctrl+U)"),
        Act::Strike => tr!("Riscado"),
        Act::PickInk => tr!("Cor das letras"),
        Act::PickPen => tr!("Marca-texto"),
        Act::Side(Side::Left) => tr!("À esquerda (Ctrl+L)"),
        Act::Side(Side::Center) => tr!("No centro (Ctrl+E)"),
        Act::Side(Side::Right) => tr!("À direita (Ctrl+R)"),
        Act::Side(Side::Both) => tr!("Dos dois lados (Ctrl+J)"),
        Act::List(Mark::Dot) => tr!("Lista com marcador"),
        Act::List(_) => tr!("Lista numerada"),
        Act::Indent(false) => tr!("Menos recuo"),
        Act::Indent(true) => tr!("Mais recuo"),
        Act::PickPara => tr!("Espaço entre linhas e parágrafo"),
        Act::Picture => tr!("Pôr imagem"),
        Act::Link => tr!("Link (Ctrl+K)"),
        _ => "",
    }
}
/// Quatro linhas de texto em miniatura: começo e largura de cada uma.
fn rows(p: &Painter, r: Rect, c: Color, all: [(f32, f32); 4]) {
    for (i, (x, w)) in all.into_iter().enumerate() {
        p.fill(rect(r.cx() - 7.0 + x, r.cy() - 6.0 + i as f32 * 3.7, w, 1.4), 0.7, c);
    }
}
pub fn draw(p: &mut Painter, ui: &mut Ui<Act>, now: &Now) {
    let pal = ui.pal;
    for (a, r) in places(ui.size.0).0 {
        if let Act::PickStyle | Act::PickFont | Act::PickSize = a {
            let s = match a {
                Act::PickStyle => now.style,
                Act::PickFont => &now.font,
                _ => &now.size,
            };
            let q = r.inset(0.0, 1.0);
            p.fill(q, 10.0, pal.well);
            p.stroke(q, 10.0, 1.0, pal.line);
            p.text(s, rect(q.x + 11.0, q.y, q.w - 30.0, q.h), style(12.5, 500, pal.text, Align::Left));
            p.icon('\u{E70D}', rect(q.right() - 21.0, q.y, 14.0, q.h), 8.0, pal.dim);
            ui.push_tip(q, a, tip(a));
            continue;
        }
        let on = match a {
            Act::Bold => now.on[0],
            Act::Italic => now.on[1],
            Act::Under => now.on[2],
            Act::Strike => now.on[3],
            Act::Side(s) => s == now.side,
            Act::List(Mark::Dot) => now.list == Some(Mark::Dot),
            Act::List(_) => now.list.is_some_and(|m| m != Mark::Dot),
            Act::Link => now.link,
            _ => false,
        };
        let b = r.inset(1.0, 2.0);
        if on {
            p.fill(b, 9.0, pal.accent.alpha(0.22));
        }
        let c = if on { pal.accent } else { pal.text };
        match a {
            Act::Bold | Act::Italic | Act::Under | Act::Strike => {
                let g = match a {
                    Act::Bold => '\u{E8DD}',
                    Act::Italic => '\u{E8DB}',
                    Act::Under => '\u{E8DC}',
                    _ => '\u{EDE0}',
                };
                p.icon(g, r, 13.5, c);
            }
            Act::PickInk | Act::PickPen => {
                let ink = a == Act::PickInk;
                p.icon(if ink { '\u{E8D3}' } else { '\u{E7E6}' }, r.offset(0.0, -2.0), 13.5, c);
                let line = rect(r.cx() - 7.0, r.cy() + 7.0, 14.0, 3.0);
                match if ink { now.ink } else { now.pen } {
                    Some(v) => {
                        p.fill(line, 1.5, rgb(v));
                        p.stroke(line, 1.5, 0.6, pal.line);
                    }
                    None => p.fill(line, 1.5, if ink { pal.text } else { pal.track }),
                }
            }
            Act::Side(s) => rows(p, r, c, match s {
                Side::Left => [(0.0, 14.0), (0.0, 9.0), (0.0, 14.0), (0.0, 7.0)],
                Side::Center => [(0.0, 14.0), (2.5, 9.0), (0.0, 14.0), (3.5, 7.0)],
                Side::Right => [(0.0, 14.0), (5.0, 9.0), (0.0, 14.0), (7.0, 7.0)],
                Side::Both => [(0.0, 14.0); 4],
            }),
            Act::List(m) => {
                for i in 0..3 {
                    let y = r.cy() - 5.0 + i as f32 * 5.0;
                    p.fill(rect(r.cx() - 2.0, y - 0.7, 9.5, 1.4), 0.7, c);
                    if m == Mark::Dot {
                        p.circle(r.cx() - 6.0, y, 1.4, c);
                    } else {
                        p.text(["1", "2", "3"][i], rect(r.cx() - 10.0, y - 5.0, 8.0, 10.0), style(6.5, 700, c, Align::Center));
                    }
                }
            }
            Act::Indent(more) => {
                rows(p, r, c, [(0.0, 14.0), (7.0, 7.0), (7.0, 7.0), (0.0, 14.0)]);
                p.icon(if more { '\u{E76C}' } else { '\u{E76B}' }, rect(r.cx() - 8.0, r.cy() - 5.0, 8.0, 10.0), 6.0, c);
            }
            Act::PickPara => {
                for i in 0..3 {
                    p.fill(rect(r.cx() - 1.0, r.cy() - 5.7 + i as f32 * 5.0, 8.5, 1.4), 0.7, c);
                }
                p.icon('\u{E70E}', rect(r.cx() - 9.0, r.cy() - 7.5, 7.0, 7.0), 6.0, c);
                p.icon('\u{E70D}', rect(r.cx() - 9.0, r.cy() + 0.5, 7.0, 7.0), 6.0, c);
            }
            Act::Picture => p.icon('\u{E8B9}', r, 14.0, c),
            _ => p.icon('\u{E71B}', r, 14.0, c),
        }
        ui.push_tip(b, a, tip(a));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cabe_em_qualquer_largura() {
        for w in [620.0, 700.0, 860.0, 940.0, 1400.0] {
            let (v, h) = places(w);
            assert_eq!(v.len(), GROUPS.iter().map(|g| g.len()).sum::<usize>());
            assert!(v.iter().all(|(_, r)| r.x >= PAD && r.right() <= w - PAD && r.bottom() <= BAR + h));
            for (i, a) in v.iter().enumerate() {
                assert!(v[i + 1..].iter().all(|b| a.1.right() <= b.1.x || a.1.bottom() <= b.1.y || b.1.right() <= a.1.x));
            }
        }
        assert!(places(940.0).1 < 50.0 && places(620.0).1 < 90.0);
    }
}
