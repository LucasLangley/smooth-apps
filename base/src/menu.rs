//! O menu do botão direito: uma peça de vidro que nasce no ponteiro.
use crate::halo::Halo;
use crate::style;
use smooth_compose::{Align, Backdrop, Gfx, Glass, GlassStyle, Layer, Shape};
use smooth_motion::Motion;
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::rc::Rc;
use windows::core::*;
use windows_numerics::Vector3;

/// `D` é o que cada programa sabe fazer.
pub struct Item<D> {
    pub icon: char,
    pub text: &'static str,
    pub keys: &'static str,
    pub on: bool,
    /// Em vermelho: apaga ou encerra.
    pub red: bool,
    pub act: D,
}
pub enum Row<D> {
    Item(Item<D>),
    Line,
}

pub struct Menu<D> {
    glass: Glass,
    halo: Halo,
    _layer: Layer,
    items: Vec<(Rect, D, bool)>,
    /// Na janela, sem escala.
    pub r: Rect,
    pub at: Option<usize>,
    k: f32,
}

const WIDE: f32 = 276.0;

impl<D: Copy> Menu<D> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(gfx: &Rc<Gfx>, pal: &Palette, m: &Motion, live: bool, k: f32, window: (f32, f32), at: (f32, f32), rows: &[Row<D>]) -> Result<Menu<D>> {
        // Numa janela baixa os itens se apertam, para caberem todos.
        let lines = rows.iter().filter(|r| matches!(r, Row::Line)).count();
        let each = ((window.1 - 28.0 - lines as f32 * 9.0) / (rows.len() - lines).max(1) as f32).floor().clamp(22.0, 34.0);
        let mut y = 6.0;
        let mut items = vec![];
        for r in rows {
            match r {
                Row::Item(i) => {
                    items.push((rect(6.0, y, WIDE - 12.0, each), i.act, i.on));
                    y += each;
                }
                Row::Line => y += 9.0,
            }
        }
        let tall = y + 6.0;
        // Se não couber para baixo ou para a direita, abre para o outro lado.
        let x = if at.0 + WIDE + 8.0 > window.0 { (at.0 - WIDE).max(8.0) } else { at.0 };
        let top = if at.1 + tall + 8.0 > window.1 { (at.1 - tall).max(8.0) } else { at.1 };
        let r = rect(x.round(), top.round(), WIDE, tall);

        let glass = Glass::new(gfx, (window.0 * k, window.1 * k))?;
        glass.over()?;
        glass.style(&GlassStyle::new(gfx, if live { Backdrop::Live } else { Backdrop::Solid }, k, if pal.dark { 0.9 } else { 0.42 })?, pal)?;
        glass.move_to(Shape { rect: r.scale(k), radius: 14.0 * k }, None)?;
        let halo = Halo::new(gfx, 9.0 * k, pal.track, Color::WHITE.alpha(0.0))?;
        let layer = gfx.layer()?;
        layer.paint(r.w, r.h, k, |p| {
            let mut n = 0;
            let mut last = 6.0;
            for row in rows {
                let Row::Item(i) = row else {
                    p.fill(rect(16.0, last + 4.0, r.w - 32.0, 1.0), 0.0, pal.line);
                    last += 9.0;
                    continue;
                };
                let a = items[n].0;
                n += 1;
                last = a.bottom();
                let dim = |c: Color| if i.on { c } else { c.alpha(c.a * 0.4) };
                let red = i.red;
                p.icon(i.icon, rect(a.x + 8.0, a.y, 22.0, a.h), 14.0, dim(if red { pal.bad } else { pal.dim }));
                p.text(i.text, rect(a.x + 40.0, a.y, a.w - 48.0, a.h), style(13.0, 450, dim(if red { pal.bad } else { pal.text }), Align::Left));
                p.text(i.keys, rect(a.x + 40.0, a.y, a.w - 50.0, a.h), style(11.5, 400, dim(pal.faint), Align::Right));
            }
        })?;
        layer.visual.SetOffset(Vector3 { X: (r.x * k).round(), Y: (r.y * k).round(), Z: 0.0 })?;
        glass.content.Children()?.InsertAtTop(&halo.visual)?;
        glass.content.Children()?.InsertAtTop(&layer.visual)?;
        glass.pop_in((at.0 * k, at.1 * k), m.popover())?;
        Ok(Menu { glass, halo, _layer: layer, items, r, at: None, k })
    }
    pub fn root(&self) -> &windows::UI::Composition::ContainerVisual {
        &self.glass.root
    }
    pub fn find(&self, x: f32, y: f32) -> Option<usize> {
        self.items.iter().position(|i| i.2 && i.0.offset(self.r.x, self.r.y).contains(x, y))
    }
    pub fn over(&mut self, i: Option<usize>, m: &Motion) -> Result<()> {
        if self.at == i {
            return Ok(());
        }
        self.at = i;
        match i {
            Some(i) => self.halo.go(self.items[i].0.offset(self.r.x, self.r.y).scale(self.k), m.follow(), m.content_in()),
            None => self.halo.hide(m.content_in()),
        }
    }
    /// O próximo que se pode escolher, para cima ou para baixo.
    pub fn step(&self, down: bool) -> Option<usize> {
        let n = self.items.len();
        let from = self.at.unwrap_or(if down { n - 1 } else { 0 });
        (1..=n).map(|d| if down { (from + d) % n } else { (from + n * 2 - d) % n }).find(|i| self.items[*i].2)
    }
    pub fn act(&self, i: usize) -> D {
        self.items[i].1
    }
    pub fn close(&self, m: &Motion) -> Result<()> {
        self.glass.pop_out(m.content_out())
    }
}
