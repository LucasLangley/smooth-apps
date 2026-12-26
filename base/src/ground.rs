//! O fundo de vidro que cobre a janela toda.
use crate::theme::Theme;
use smooth_compose::effect::Effect;
use smooth_compose::glass::ui_color;
use smooth_compose::Gfx;
use std::rc::Rc;
use windows::core::*;
use windows::Graphics::Effects::IGraphicsEffectSource;
use windows::UI::Composition::*;
use windows_numerics::Vector2;

pub fn ground(gfx: &Rc<Gfx>, root: &ContainerVisual, t: &Theme) -> Result<()> {
    let c = &gfx.compositor;
    let p = &t.pal;
    // O fundo acompanha a janela sozinho, para não atrasar enquanto ela muda de tamanho.
    let full = |b: &CompositionBrush| -> Result<()> {
        let v = c.CreateSpriteVisual()?;
        v.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        v.SetBrush(b)?;
        root.Children()?.InsertAtTop(&v)
    };
    let solid = || -> Result<CompositionBrush> { c.CreateColorBrushWithColor(ui_color(p.solid))?.cast() };
    let live = || -> Result<CompositionBrush> {
        let src = CompositionEffectSourceParameter::Create(h!("behind"))?;
        let fx = Effect::saturation(src.cast::<IGraphicsEffectSource>()?, if p.dark { 1.55 } else { 1.35 });
        let b = c.CreateEffectFactory(&fx)?.CreateBrush()?;
        b.SetSourceParameter(h!("behind"), &c.CreateHostBackdropBrush()?)?;
        b.cast()
    };
    full(&if t.glass { live().or_else(|_| solid())? } else { solid()? })?;
    let tint = c.CreateLinearGradientBrush()?;
    tint.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
    tint.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
    for (at, col) in [(0.0, p.tint.0), (1.0, p.tint.1)] {
        tint.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(col))?)?;
    }
    full(&tint.cast()?)?;
    Ok(())
}
