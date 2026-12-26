//! Um destaque arredondado que desliza de um lugar a outro. Quem o move é o compositor.
use smooth_compose::glass::{fade, go, put};
use smooth_compose::{Gfx, Layer};
use smooth_motion::Spring;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;

pub struct Halo {
    pub visual: SpriteVisual,
    layer: Layer,
    radius: f32,
    at: Cell<Option<Rect>>,
    /// Quando apareceu: antes do primeiro quadro uma mola partiria do canto da janela.
    born: Cell<Instant>,
}

impl Halo {
    /// `radius` em pixels.
    pub fn new(gfx: &Rc<Gfx>, radius: f32, fill: Color, line: Color) -> Result<Halo> {
        let c = &gfx.compositor;
        let layer = gfx.layer()?;
        let nine = c.CreateNineGridBrush()?;
        let visual = c.CreateSpriteVisual()?;
        let h = Halo { visual, layer, radius, at: Cell::new(None), born: Cell::new(Instant::now()) };
        h.color(fill, line)?;
        h.layer.stretch()?;
        nine.SetInsets(radius.ceil() + 2.0)?;
        nine.SetSource(h.layer.brush())?;
        h.visual.SetBrush(&nine)?;
        h.visual.SetOpacity(0.0)?;
        Ok(h)
    }
    pub fn color(&self, fill: Color, line: Color) -> Result<()> {
        let n = (self.radius.ceil() + 2.0) * 2.0 + 2.0;
        self.layer.paint(n, n, 1.0, |p| {
            p.fill(p.area(), self.radius, fill);
            if line.a > 0.0 {
                p.stroke(p.area(), self.radius, 1.0, line);
            }
        })
    }
    pub fn at(&self) -> Option<Rect> {
        self.at.get()
    }
    /// Desliza quando já está à vista; senão aparece no lugar. `r` em pixels.
    pub fn go(&self, r: Rect, on: Option<Spring>, time: Duration) -> Result<()> {
        let r = rect(r.x.round(), r.y.round(), r.w.round(), r.h.round());
        let was = self.at.replace(Some(r));
        if was == Some(r) {
            return Ok(());
        }
        if was.is_none() {
            self.born.set(Instant::now());
        }
        self.shape(r, on.filter(|_| was.is_some() && self.born.get().elapsed().as_millis() > 40))?;
        if was.is_none() {
            fade(&self.visual, None, 1.0, time, Duration::ZERO)?;
        }
        Ok(())
    }
    fn shape(&self, r: Rect, on: Option<Spring>) -> Result<()> {
        for (n, v) in [(h!("Offset.X"), r.x), (h!("Offset.Y"), r.y), (h!("Size.X"), r.w), (h!("Size.Y"), r.h)] {
            match on {
                Some(_) => go(&self.visual, n, None, v, on, Duration::ZERO)?,
                None => put(&self.visual, n, v)?,
            }
        }
        Ok(())
    }
    /// Cede um pouco sob o dedo; 0 para voltar.
    pub fn squeeze(&self, by: f32, on: Option<Spring>) -> Result<()> {
        match self.at.get() {
            Some(r) => self.shape(r.inset(by, by), on),
            None => Ok(()),
        }
    }
    pub fn hide(&self, time: Duration) -> Result<()> {
        if self.at.take().is_some() {
            fade(&self.visual, None, 0.0, time, Duration::ZERO)?;
        }
        Ok(())
    }
}
