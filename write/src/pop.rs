//! O que se abre por cima da folha: listas de fontes e tamanhos, e as cores.
use crate::Act;
use smooth_base::sheet::{Row, Sheet};
use smooth_base::shell::{Desk, Program};
use smooth_base::{style, tr};
use smooth_compose::glass::fade;
use smooth_compose::{Align, Glass, Layer};
use smooth_shapes::color::rgb;
use smooth_shapes::{rect, Rect};
use std::time::Duration;
use windows::core::{Interface, Result};
use windows::UI::Composition::Visual;
use windows_numerics::Vector3;

pub const INKS: [u32; 18] = [0x000000, 0x404040, 0x7f7f7f, 0xc00000, 0xe03131, 0xd9480f, 0xe67700, 0x5c940d, 0x2b8a3e, 0x087f5b, 0x0b7285, 0x1864ab, 0x0b61c4, 0x364fc7, 0x5f3dc4, 0x862e9c, 0xa61e4d, 0x7f4f24];
pub const PENS: [u32; 12] = [0xffff00, 0xffec99, 0xffd8a8, 0xffc9c9, 0xfcc2d7, 0xeebefa, 0xd0bfff, 0xa5d8ff, 0x99e9f2, 0xb2f2bb, 0xd8f5a2, 0xdee2e6];
pub const SIZES: [u16; 15] = [16, 18, 20, 21, 22, 24, 28, 32, 36, 40, 48, 56, 72, 96, 144];

#[derive(Clone, Copy, PartialEq)]
pub enum What {
    Font,
    Size,
    Ink,
    Pen,
}
enum Body {
    List(Sheet, Vec<Option<Act>>),
    Colors(Glass, #[allow(dead_code)] Layer, Vec<(Rect, Act)>),
}
pub struct Pop {
    pub what: What,
    /// O que se digitou para achar.
    pub query: String,
    body: Body,
    /// De onde saiu, para refazer ao digitar.
    from: Rect,
}
pub fn points(n: u16) -> String {
    let s = (n / 2).to_string();
    if n % 2 == 1 { format!("{s}{}5", smooth_base::lang::comma()) } else { s }
}
/// "11,5" em meios pontos.
pub fn half(s: &str) -> Option<u16> {
    let v = s.trim().replace(',', ".").parse::<f32>().ok()? * 2.0;
    (2.0..=800.0).contains(&v).then(|| v.round() as u16)
}
impl Pop {
    /// `fonts`: todas; `now`: a fonte ou o tamanho atual, e a cor.
    pub fn new<P: Program<Act = Act>>(d: &Desk<P>, what: What, from: Rect, query: String, fonts: &[String], now: &str, color: Option<u32>) -> Result<Pop> {
        let body = if matches!(what, What::Ink | What::Pen) { Self::colors(d, what, from, color)? } else { Self::list(d, what, from, &query, fonts, now)? };
        Ok(Pop { what, query, body, from })
    }
    pub fn from(&self) -> Rect {
        self.from
    }
    fn list<P: Program<Act = Act>>(d: &Desk<P>, what: What, from: Rect, query: &str, fonts: &[String], now: &str) -> Result<Body> {
        let (mut rows, mut acts) = (vec![], vec![]);
        let mut add = |text: String, on: bool, check: bool, act: Option<Act>| {
            rows.push(Row { text, on, check, ..Default::default() });
            acts.push(act);
        };
        if what == What::Size {
            if let Some(n) = half(query) {
                add(points(n), true, false, Some(Act::Size(n)));
            } else {
                SIZES.iter().for_each(|n| add(points(*n), true, points(*n) == now, Some(Act::Size(*n))));
                add(tr!("Digite outro tamanho").into(), false, false, None);
            }
        } else {
            let q = query.to_lowercase();
            // A lista é uma figura só, e a placa de vídeo tem um limite de altura.
            let most = (14_000.0 / (32.0 * d.k)) as usize - 2;
            let all: Vec<usize> = (0..fonts.len()).filter(|i| fonts[*i].to_lowercase().contains(&q)).collect();
            if !q.is_empty() {
                add(tr!("Com “{}” no nome", query), false, false, None);
            }
            all.iter().take(most).for_each(|i| add(fonts[*i].clone(), true, fonts[*i] == now, Some(Act::Font(*i))));
            if all.is_empty() {
                add(tr!("Nenhuma fonte com esse nome").into(), false, false, None);
            } else if all.len() > most {
                add(tr!("Digite o nome para achar as outras").into(), false, false, None);
            }
        }
        let t = &d.theme;
        let room = rect(0.0, from.bottom(), d.size.0, d.size.1 - from.bottom());
        let mut s = Sheet::new(&d.gfx, &t.pal, &t.motion, t.glass, d.k, room, (from.x, from.bottom() + 6.0), &rows)?;
        d.front.Children()?.InsertAtTop(s.root())?;
        // Já aberta no que vale agora, ou no primeiro achado.
        if let Some(i) = rows.iter().position(|r| r.check).or(if query.is_empty() { None } else { rows.iter().position(|r| r.on) }) {
            for _ in 0..rows.len() {
                if s.at.is_some_and(|a| s.row(a) == i) {
                    break;
                }
                s.step(true, &t.motion)?;
            }
        }
        Ok(Body::List(s, acts))
    }
    fn colors<P: Program<Act = Act>>(d: &Desk<P>, what: What, from: Rect, now: Option<u32>) -> Result<Body> {
        const EACH: f32 = 34.0;
        let all: &[u32] = if what == What::Ink { &INKS } else { &PENS };
        let set = |c: Option<u32>| if what == What::Ink { Act::Ink(c) } else { Act::Pen(c) };
        let (w, h) = (EACH * 6.0 + 20.0, 20.0 + 38.0 + (all.len() / 6) as f32 * EACH);
        let x = from.x.min(d.size.0 - w - 8.0).max(8.0).round();
        let r = rect(x, (from.bottom() + 6.0).round(), w, h);
        let g = d.glass(r, 14.0)?;
        let layer = d.gfx.layer()?;
        let pal = d.theme.pal;
        let mut hits = vec![];
        layer.paint(w, h, d.k, |p| {
            let none = rect(10.0, 10.0, w - 20.0, 32.0);
            p.fill(none, 9.0, pal.track);
            p.text(if what == What::Ink { tr!("Cor de costume") } else { tr!("Sem marca") }, none, style(12.5, 500, pal.text, Align::Center));
            if now.is_none() {
                p.stroke(none, 9.0, 1.6, pal.accent);
            }
            hits.push((none.offset(r.x, r.y), set(None)));
            for (i, c) in all.iter().enumerate() {
                let q = rect(10.0 + (i % 6) as f32 * EACH, 48.0 + (i / 6) as f32 * EACH, EACH, EACH);
                let dot = q.inset(4.0, 4.0);
                p.fill(dot, 8.0, rgb(*c));
                p.stroke(dot, 8.0, 1.0, pal.line);
                if now == Some(*c) {
                    p.stroke(q.inset(1.0, 1.0), 11.0, 2.0, pal.accent);
                }
                hits.push((q.offset(r.x, r.y), set(Some(*c))));
            }
        })?;
        layer.visual.SetOffset(Vector3 { X: (r.x * d.k).round(), Y: (r.y * d.k).round(), Z: 0.0 })?;
        g.content.Children()?.InsertAtTop(&layer.visual)?;
        g.pop_in((from.cx() * d.k, from.bottom() * d.k), d.theme.motion.popover())?;
        Ok(Body::Colors(g, layer, hits))
    }
    /// O que um clique ali faz. `Err`: fora, e fecha.
    pub fn pick(&self, at: (f32, f32)) -> std::result::Result<Option<Act>, ()> {
        match &self.body {
            Body::List(s, acts) => match s.find(at.0, at.1) {
                Some(i) => Ok(acts[s.row(i)]),
                None if s.r.contains(at.0, at.1) => Ok(None),
                None => Err(()),
            },
            Body::Colors(_, _, hits) => {
                let r = hits.iter().fold(hits[0].0, |a, h| rect(a.x, a.y, a.w.max(h.0.right() - a.x), a.h.max(h.0.bottom() - a.y))).inset(-10.0, -10.0);
                match hits.iter().find(|h| h.0.contains(at.0, at.1)) {
                    Some(h) => Ok(Some(h.1)),
                    None if r.contains(at.0, at.1) => Ok(None),
                    None => Err(()),
                }
            }
        }
    }
    pub fn over<P: Program<Act = Act>>(&mut self, d: &Desk<P>, at: (f32, f32)) -> Result<()> {
        if let Body::List(s, _) = &mut self.body {
            let i = s.find(at.0, at.1);
            return s.over(i, &d.theme.motion);
        }
        Ok(())
    }
    pub fn roll<P: Program<Act = Act>>(&mut self, d: &Desk<P>, by: f32) -> Result<()> {
        if let Body::List(s, _) = &mut self.body {
            return s.roll(by, d.theme.motion.sink());
        }
        Ok(())
    }
    pub fn step<P: Program<Act = Act>>(&mut self, d: &Desk<P>, down: bool) -> Result<()> {
        if let Body::List(s, _) = &mut self.body {
            return s.step(down, &d.theme.motion);
        }
        Ok(())
    }
    pub fn enter(&self) -> Option<Act> {
        match &self.body {
            Body::List(s, acts) => s.at.and_then(|i| acts[s.row(i)]),
            _ => None,
        }
    }
    pub fn typing(&self) -> bool {
        matches!(self.body, Body::List(..))
    }
    /// Some da tela. Devolve o que precisa viver até acabar de sair.
    pub fn close<P: Program<Act = Act>>(self, d: &Desk<P>) -> Result<Gone> {
        let time = d.theme.motion.content_out();
        let v: Visual = match &self.body {
            Body::List(s, _) => {
                s.close(&d.theme.motion)?;
                s.root().cast()?
            }
            Body::Colors(g, ..) => {
                g.pop_out(time)?;
                g.root.cast()?
            }
        };
        fade(&v, None, 0.0, time, Duration::ZERO)?;
        Ok(Gone(self, v))
    }
}
pub struct Gone(#[allow(dead_code)] Pop, Visual);
impl Drop for Gone {
    fn drop(&mut self) {
        let _ = self.1.Parent().and_then(|p| p.Children()).and_then(|c| c.Remove(&self.1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tamanhos_escritos() {
        assert_eq!((half("11,5"), half("12"), half("12.5"), half("0"), half("999"), half("x")), (Some(23), Some(24), Some(25), None, None, None));
        assert_eq!(half(&points(23)), Some(23));
    }
}
