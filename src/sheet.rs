//! Um menu de vidro com quantos itens vierem: rola quando não cabe, leva ícones de outros programas
//! e tem itens que se abrem em outro menu.
use smooth_base::halo::Halo;
use smooth_base::style;
use smooth_compose::parts::glide;
use smooth_compose::{Align, Backdrop, Bitmap, Gfx, Glass, GlassStyle, Layer, Shape};
use smooth_motion::{Motion, Spring};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::rc::Rc;
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

#[derive(Clone, Default)]
pub struct Row {
    pub text: String,
    pub keys: String,
    pub icon: Option<char>,
    pub image: Option<Rc<Bitmap>>,
    pub on: bool,
    pub bold: bool,
    pub check: bool,
    pub deep: bool,
    pub line: bool,
}

pub struct Sheet {
    glass: Glass,
    halo: Halo,
    _layer: Layer,
    roll: ContainerVisual,
    /// Só os que dá para escolher ou ver; o número é a posição na lista que veio.
    items: Vec<(Rect, usize, bool)>,
    pub r: Rect,
    pub at: Option<usize>,
    total: f32,
    top: f32,
    k: f32,
}

const TALL: f32 = 32.0;
const EDGE: f32 = 6.0;

/// Onde abrir: no ponto, ou para o outro lado se não couber. Sem altura, ocupa a que houver.
fn place(at: (f32, f32), size: (f32, f32), window: (f32, f32)) -> Rect {
    let h = size.1.min(window.1 - 16.0);
    let x = if at.0 + size.0 + 8.0 > window.0 { (window.0 - size.0 - 8.0).max(8.0) } else { at.0.max(8.0) };
    let y = if at.1 + h + 8.0 > window.1 { (window.1 - h - 8.0).max(8.0) } else { at.1.max(8.0) };
    rect(x.round(), y.round(), size.0, h.round())
}

impl Sheet {
    #[allow(clippy::too_many_arguments)]
    pub fn new(gfx: &Rc<Gfx>, pal: &Palette, m: &Motion, live: bool, k: f32, window: (f32, f32), at: (f32, f32), rows: &[Row]) -> Result<Sheet> {
        let size = |t: &str, w: u16| gfx.shared.measure(t, 13.0, w, None).0;
        let need = rows.iter().map(|r| size(&r.text, if r.bold { 650 } else { 450 }) + 40.0 + 24.0 + if r.keys.is_empty() { 0.0 } else { size(&r.keys, 400) + 16.0 } + if r.deep { 18.0 } else { 0.0 });
        let wide = need.fold(0.0, f32::max).clamp(230.0, 380.0f32.min(window.0 - 16.0)).round();
        let (mut y, mut items, mut lines) = (0.0, vec![], vec![]);
        for (i, r) in rows.iter().enumerate() {
            if r.line {
                lines.push(y + 4.0);
                y += 9.0;
            } else {
                items.push((rect(EDGE, y, wide - EDGE * 2.0, TALL), i, r.on));
                y += TALL;
            }
        }
        let total = y;
        let r = place(at, (wide, total + EDGE * 2.0), window);

        let glass = Glass::new(gfx, (window.0 * k, window.1 * k))?;
        glass.over()?;
        glass.style(&GlassStyle::new(gfx, if live { Backdrop::Live } else { Backdrop::Solid }, k, if pal.dark { 0.9 } else { 0.42 })?, pal)?;
        glass.move_to(Shape { rect: r.scale(k), radius: 14.0 * k }, None)?;
        let c = &gfx.compositor;
        let (view, roll) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        view.SetOffset(Vector3 { X: (r.x * k).round(), Y: ((r.y + EDGE) * k).round(), Z: 0.0 })?;
        view.SetSize(Vector2 { X: r.w * k, Y: (r.h - EDGE * 2.0) * k })?;
        view.SetClip(&c.CreateInsetClip()?)?;
        let halo = Halo::new(gfx, 9.0 * k, pal.track, Color::WHITE.alpha(0.0))?;
        let layer = gfx.layer()?;
        layer.paint(r.w, total.max(1.0), k, |p| {
            for y in &lines {
                p.fill(rect(16.0, *y, r.w - 32.0, 1.0), 0.0, pal.line);
            }
            for (a, i, on) in &items {
                let w = &rows[*i];
                let dim = |c: Color| if *on { c } else { c.alpha(c.a * 0.4) };
                let i = rect(a.x + 11.0, a.y + (a.h - 16.0) / 2.0, 16.0, 16.0);
                if let Some(b) = &w.image {
                    p.image_fit(b, i, if *on { 1.0 } else { 0.4 });
                } else if let Some(c) = w.icon.or(w.check.then_some('\u{E73E}')) {
                    p.icon(c, i.inset(-3.0, -3.0), 13.0, dim(if w.check { pal.accent } else { pal.dim }));
                }
                let mut right = a.w - 10.0;
                if w.deep {
                    p.icon('\u{E76C}', rect(a.right() - 26.0, a.y, 18.0, a.h), 9.0, dim(pal.faint));
                    right -= 20.0;
                }
                if !w.keys.is_empty() {
                    let kw = p.measure(&w.keys, 11.5, 400) + 4.0;
                    p.text(&w.keys, rect(a.x + right - kw, a.y, kw, a.h), style(11.5, 400, dim(pal.faint), Align::Right));
                    right -= kw + 8.0;
                }
                p.text(&w.text, rect(a.x + 38.0, a.y, right - 38.0, a.h), style(13.0, if w.bold { 650 } else { 450 }, dim(pal.text), Align::Left));
            }
        })?;
        roll.Children()?.InsertAtTop(&halo.visual)?;
        roll.Children()?.InsertAtTop(&layer.visual)?;
        view.Children()?.InsertAtTop(&roll)?;
        glass.content.Children()?.InsertAtTop(&view)?;
        glass.pop_in((at.0 * k, at.1 * k), m.popover())?;
        Ok(Sheet { glass, halo, _layer: layer, roll, items, r, at: None, total, top: 0.0, k })
    }
    pub fn root(&self) -> &ContainerVisual {
        &self.glass.root
    }
    fn view(&self) -> f32 {
        self.r.h - EDGE * 2.0
    }
    /// O item num ponto da janela, se der para escolher.
    pub fn find(&self, x: f32, y: f32) -> Option<usize> {
        let (x, y) = (x - self.r.x, y - self.r.y - EDGE);
        if y < 0.0 || y >= self.view() {
            return None;
        }
        self.items.iter().position(|i| i.2 && i.0.contains(x, y + self.top))
    }
    /// A posição desse item na lista que veio.
    pub fn row(&self, i: usize) -> usize {
        self.items[i].1
    }
    pub fn over(&mut self, i: Option<usize>, m: &Motion) -> Result<()> {
        if self.at == i {
            return Ok(());
        }
        self.at = i;
        match i {
            Some(i) => self.halo.go(self.items[i].0.scale(self.k), m.follow(), m.content_in()),
            None => self.halo.hide(m.content_in()),
        }
    }
    pub fn roll(&mut self, by: f32, on: Option<Spring>) -> Result<()> {
        let top = (self.top + by).clamp(0.0, (self.total - self.view()).max(0.0));
        if top != self.top {
            self.top = top;
            glide(&self.roll, 0.0, -(top * self.k).round(), on)?;
        }
        Ok(())
    }
    /// O próximo que se pode escolher, trazido para a vista.
    pub fn step(&mut self, down: bool, m: &Motion) -> Result<()> {
        let n = self.items.len();
        if n == 0 {
            return Ok(());
        }
        let from = self.at.unwrap_or(if down { n - 1 } else { 0 });
        let Some(i) = (1..=n).map(|d| if down { (from + d) % n } else { (from + n * 2 - d) % n }).find(|i| self.items[*i].2) else { return Ok(()) };
        let r = self.items[i].0;
        let by = if r.y < self.top { r.y - self.top } else { (r.bottom() - self.top - self.view()).max(0.0) };
        self.roll(by, m.sink())?;
        self.over(Some(i), m)
    }
    pub fn close(&self, m: &Motion) -> Result<()> {
        self.glass.pop_out(m.content_out())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sempre_dentro_da_janela() {
        assert_eq!(place((100.0, 100.0), (300.0, 200.0), (800.0, 600.0)), rect(100.0, 100.0, 300.0, 200.0));
        assert_eq!(place((700.0, 550.0), (300.0, 200.0), (800.0, 600.0)), rect(492.0, 392.0, 300.0, 200.0));
        // Mais alto que a janela: fica com a altura dela, e rola.
        assert_eq!(place((10.0, 300.0), (300.0, 2000.0), (800.0, 600.0)), rect(10.0, 8.0, 300.0, 584.0));
    }
}
