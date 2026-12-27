//! O desenho de um parágrafo pelo DirectWrite: onde quebra, quanto mede e onde está cada letra.
//! Medidas em pontos de tela sem zoom, 96 por polegada. Serve igual para a janela e para o papel.
use crate::model::*;
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::E_NOTIMPL;
use windows::Win32::Graphics::DirectWrite::*;

/// De 1/20 de ponto para pontos de tela.
pub fn dip(v: i32) -> f32 {
    v as f32 / 15.0
}
pub fn units(s: &str) -> usize {
    s.chars().map(|c| c.len_utf16()).sum()
}
/// O byte em que caem tantas unidades de UTF-16.
pub fn byte(s: &str, n: usize) -> usize {
    let mut u = 0;
    for (i, c) in s.char_indices() {
        if u >= n {
            return i;
        }
        u += c.len_utf16();
    }
    s.len()
}
fn range(a: usize, b: usize) -> DWRITE_TEXT_RANGE {
    DWRITE_TEXT_RANGE { startPosition: a as u32, length: (b - a) as u32 }
}

/// O buraco que uma imagem ocupa na linha. Quem a desenha é quem desenha o parágrafo.
#[implement(IDWriteInlineObject)]
struct Hole {
    w: f32,
    h: f32,
}
impl IDWriteInlineObject_Impl for Hole_Impl {
    fn Draw(&self, _: *const core::ffi::c_void, _: Ref<IDWriteTextRenderer>, _: f32, _: f32, _: BOOL, _: BOOL, _: Ref<IUnknown>) -> Result<()> {
        Ok(())
    }
    fn GetMetrics(&self) -> Result<DWRITE_INLINE_OBJECT_METRICS> {
        Ok(DWRITE_INLINE_OBJECT_METRICS { width: self.w, height: self.h, baseline: self.h, supportsSideways: false.into() })
    }
    fn GetOverhangMetrics(&self) -> Result<DWRITE_OVERHANG_METRICS> {
        Ok(DWRITE_OVERHANG_METRICS::default())
    }
    fn GetBreakConditions(&self, a: *mut DWRITE_BREAK_CONDITION, b: *mut DWRITE_BREAK_CONDITION) -> Result<()> {
        if a.is_null() || b.is_null() {
            return Err(E_NOTIMPL.into());
        }
        unsafe { (*a, *b) = (DWRITE_BREAK_CONDITION_NEUTRAL, DWRITE_BREAK_CONDITION_NEUTRAL) };
        Ok(())
    }
}
/// Uma marca qualquer: dois trechos com marcas diferentes nunca são desenhados juntos.
pub fn token() -> IUnknown {
    let h: IDWriteInlineObject = Hole { w: 0.0, h: 0.0 }.into();
    h.into()
}

pub struct Row {
    pub y: f32,
    pub h: f32,
    pub base: f32,
}
pub struct Lay {
    pub layout: IDWriteTextLayout,
    pub rows: Vec<Row>,
    /// Onde o texto começa, contado da margem, e até onde pode ir.
    pub x: f32,
    pub w: f32,
    /// O recuo da primeira linha.
    lead: f32,
    /// O espaço antes, com a faixa da quebra de página, e a altura toda.
    pub top: f32,
    pub h: f32,
    pics: Vec<(usize, Arc<Pic>, f32, f32)>,
}
/// O espaço em que aparece o risco de uma quebra de página.
pub const CUT: f32 = 26.0;

pub struct Fonts {
    dw: IDWriteFactory,
    formats: RefCell<HashMap<(Arc<str>, u16), IDWriteTextFormat>>,
    locale: HSTRING,
}
impl Fonts {
    pub fn new() -> Result<Fonts> {
        Ok(Fonts { dw: unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? }, formats: Default::default(), locale: smooth_base::lang::locale().into() })
    }
    pub fn gdi(&self) -> Result<IDWriteGdiInterop> {
        unsafe { self.dw.GetGdiInterop() }
    }
    /// Os nomes das famílias instaladas, em ordem.
    pub fn families(&self) -> Vec<String> {
        let go = || -> Result<Vec<String>> {
            unsafe {
                let mut c = None;
                self.dw.GetSystemFontCollection(&mut c, false)?;
                let c = c.ok_or_else(Error::empty)?;
                Ok((0..c.GetFontFamilyCount()).filter_map(|i| {
                    let n = c.GetFontFamily(i).ok()?.GetFamilyNames().ok()?;
                    let (mut at, mut ok) = (0, BOOL(0));
                    let _ = n.FindLocaleName(&self.locale, &mut at, &mut ok);
                    if !ok.as_bool() {
                        let _ = n.FindLocaleName(w!("en-us"), &mut at, &mut ok);
                    }
                    let at = if ok.as_bool() { at } else { 0 };
                    let mut b = vec![0u16; n.GetStringLength(at).ok()? as usize + 1];
                    n.GetString(at, &mut b).ok()?;
                    Some(String::from_utf16_lossy(&b[..b.len() - 1]))
                }).filter(|n| !n.starts_with('@')).collect())
            }
        };
        let mut v = go().unwrap_or_default();
        v.sort_by_key(|n| n.to_lowercase());
        v.dedup();
        v
    }
    fn format(&self, f: &Face) -> Result<IDWriteTextFormat> {
        let key = (f.font.clone(), f.size);
        if let Some(x) = self.formats.borrow().get(&key) {
            return Ok(x.clone());
        }
        let x = unsafe { self.dw.CreateTextFormat(&HSTRING::from(&*f.font), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size(f), &self.locale)? };
        let mut m = self.formats.borrow_mut();
        if m.len() > 500 {
            m.clear();
        }
        m.insert(key, x.clone());
        Ok(x)
    }
    unsafe fn dress(l: &IDWriteTextLayout, f: &Face, r: DWRITE_TEXT_RANGE) -> Result<()> {
        unsafe {
            l.SetFontFamilyName(&HSTRING::from(&*f.font), r)?;
            l.SetFontSize(size(f), r)?;
            if f.bold {
                l.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, r)?;
            }
            if f.italic {
                l.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, r)?;
            }
            if f.under {
                l.SetUnderline(true, r)?;
            }
            if f.strike {
                l.SetStrikethrough(true, r)?;
            }
            Ok(())
        }
    }
    /// `room` é a largura do texto, e `tall` a altura da página: uma imagem não passa de nenhuma das duas.
    pub fn lay(&self, p: &Para, room: f32, tall: f32) -> Result<Lay> {
        let f = &p.fmt;
        let x = dip(f.pad).clamp(-room * 0.2, (room - 60.0).max(0.0));
        let w = (room - x - dip(f.end).max(0.0)).max(40.0);
        let lead = if f.list.is_none() && matches!(f.side, Side::Left | Side::Both) { dip(f.first).clamp(0.0, w * 0.8) } else { 0.0 };
        unsafe {
            let text: Vec<u16> = p.text.encode_utf16().collect();
            let l = self.dw.CreateTextLayout(&text, &self.format(&p.face)?, w, 1e6)?;
            l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            l.SetIncrementalTabStop(dip(STEP))?;
            l.SetTextAlignment(match f.side {
                Side::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Side::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Side::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
                Side::Both => DWRITE_TEXT_ALIGNMENT_JUSTIFIED,
            })?;
            let mut pics = vec![];
            let mut at = 0;
            let mut big = p.face.size;
            for (a, b, face) in p.spans() {
                let n = units(&p.text[a..b]);
                Self::dress(&l, face, range(at, at + n))?;
                big = big.max(face.size);
                if let Some(q) = &face.pic {
                    for i in at..at + n {
                        let (pw, ph) = (dip(q.w as i32), dip(q.h as i32));
                        let k = (w / pw).min(tall / ph).min(1.0);
                        let h: IDWriteInlineObject = Hole { w: pw * k, h: ph * k }.into();
                        l.SetInlineObject(&h, range(i, i + 1))?;
                        pics.push((i, q.clone(), pw * k, ph * k));
                    }
                }
                at += n;
            }
            if text.is_empty() {
                Self::dress(&l, &p.face, range(0, 1))?;
            } else if lead > 0.0 {
                l.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(lead, 0.0, 0.0, range(0, 1))?;
            }
            let em = big as f32 * 2.0 / 3.0;
            let even = |h: f32| (DWRITE_LINE_SPACING_METHOD_UNIFORM, h, h * 0.8);
            let how = match f.line {
                Line::Times(240) => None,
                Line::Times(n) => {
                    let k = (n as f32 / 240.0).clamp(0.25, 20.0);
                    // Metade da folga em cima e metade embaixo.
                    Some((DWRITE_LINE_SPACING_METHOD_PROPORTIONAL, k, (k + 1.0) / 2.0))
                }
                Line::Exact(n) => Some(even(dip(n as i32).max(4.0))),
                Line::Least(n) => (dip(n as i32) > em * 1.25 && pics.is_empty()).then(|| even(dip(n as i32))),
            };
            if let (Some((method, height, baseline)), Ok(l)) = (how, l.cast::<IDWriteTextLayout3>()) {
                let _ = l.SetLineSpacing(&DWRITE_LINE_SPACING { method, height, baseline, ..Default::default() });
            }
            let mut n = 0;
            let _ = l.GetLineMetrics(None, &mut n);
            let mut m = vec![DWRITE_LINE_METRICS::default(); n.max(1) as usize];
            l.GetLineMetrics(Some(&mut m), &mut n)?;
            let mut y = 0.0;
            let rows: Vec<Row> = m.iter().map(|m| {
                y += m.height;
                Row { y: y - m.height, h: m.height, base: m.baseline }
            }).collect();
            let top = dip(f.before as i32) + if f.fresh { CUT } else { 0.0 };
            Ok(Lay { layout: l, rows, x, w, lead, top, h: top + y + dip(f.after as i32), pics })
        }
    }
    /// O sinal de uma lista: o desenho, a largura e a altura até a linha de base.
    pub fn label(&self, s: &str, f: &Face) -> Result<(IDWriteTextLayout, f32, f32)> {
        unsafe {
            let t: Vec<u16> = s.encode_utf16().collect();
            let l = self.dw.CreateTextLayout(&t, &self.format(f)?, 1e4, 1e4)?;
            if f.bold {
                l.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range(0, t.len()))?;
            }
            let (mut m, mut r, mut n) = (DWRITE_TEXT_METRICS::default(), [DWRITE_LINE_METRICS::default()], 0);
            l.GetMetrics(&mut m)?;
            l.GetLineMetrics(Some(&mut r), &mut n)?;
            Ok((l, m.width, r[0].baseline))
        }
    }
}
fn size(f: &Face) -> f32 {
    f.size as f32 * 2.0 / 3.0
}
impl Lay {
    /// O texto mais perto de um ponto, contado do canto do texto.
    pub fn at(&self, p: &Para, x: f32, y: f32) -> usize {
        unsafe {
            let (mut trail, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
            if self.layout.HitTestPoint(x, y.max(0.0), &mut trail, &mut inside, &mut m).is_err() {
                return 0;
            }
            let b = byte(&p.text, m.textPosition as usize + if trail.as_bool() { m.length as usize } else { 0 });
            // O recuo da primeira linha faz parte da primeira letra.
            if self.lead > 0.0 && m.textPosition == 0 && x < self.lead + (m.width - self.lead) / 2.0 { 0 } else { b }
        }
    }
    /// Onde o cursor fica: x, y e a altura dele.
    pub fn spot(&self, p: &Para, at: usize) -> (f32, f32, f32) {
        if p.text.is_empty() {
            let r = &self.rows[0];
            let x = match p.fmt.side {
                Side::Center => self.w / 2.0,
                Side::Right => self.w,
                _ => self.lead,
            };
            return (x, r.y, r.h);
        }
        unsafe {
            let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
            let _ = self.layout.HitTestTextPosition(units(&p.text[..at]) as u32, false, &mut x, &mut y, &mut m);
            let r = &self.rows[self.row(m.top + m.height / 2.0)];
            (if at == 0 { x + self.lead } else { x }, r.y, r.h)
        }
    }
    pub fn row(&self, y: f32) -> usize {
        self.rows.iter().position(|r| y < r.y + r.h).unwrap_or(self.rows.len() - 1)
    }
    /// As caixas que um trecho cobre, cada uma da altura da linha.
    pub fn boxes(&self, p: &Para, a: usize, b: usize) -> Vec<Rect> {
        if a >= b {
            return vec![];
        }
        let from = units(&p.text[..a]);
        let len = units(&p.text[a..b]);
        let mut v = vec![DWRITE_HIT_TEST_METRICS::default(); 8];
        let mut n = 0;
        unsafe {
            loop {
                match self.layout.HitTestTextRange(from as u32, len as u32, 0.0, 0.0, Some(&mut v), &mut n) {
                    Ok(()) => break,
                    Err(_) if n as usize > v.len() => v.resize(n as usize, Default::default()),
                    Err(_) => return vec![],
                }
            }
        }
        let mut o: Vec<Rect> = vec![];
        for m in &v[..n as usize] {
            let r = &self.rows[self.row(m.top + m.height / 2.0)];
            let lead = if m.textPosition == 0 { self.lead.min(m.width) } else { 0.0 };
            let q = rect(m.left + lead, r.y, m.width - lead, r.h);
            match o.last_mut() {
                Some(l) if l.y == q.y && (l.right() - q.x).abs() < 1.0 => l.w = q.right() - l.x,
                _ => o.push(q),
            }
        }
        o
    }
    /// As imagens: em que lugar do texto, e onde.
    pub fn pics(&self) -> impl Iterator<Item = (usize, &Arc<Pic>, Rect)> {
        self.pics.iter().map(|(at, p, w, h)| {
            let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
            let _ = unsafe { self.layout.HitTestTextPosition(*at as u32, false, &mut x, &mut y, &mut m) };
            let r = &self.rows[self.row(m.top + m.height / 2.0)];
            (*at, p, rect(m.left, r.y + r.base - h, *w, *h))
        })
    }
    /// Dá a cada trecho a cor dele.
    pub fn tint(&self, p: &Para, of: &mut dyn FnMut(&Face) -> Option<IUnknown>) {
        let mut at = 0;
        for (a, b, f) in p.spans() {
            let n = units(&p.text[a..b]);
            let _ = unsafe { self.layout.SetDrawingEffect(of(f).as_ref(), range(at, at + n)) };
            at += n;
        }
    }
}

/// A cor das letras neste papel; `None` é a de costume. No escuro, uma cor escura clareia até dar para ler.
pub fn ink(f: &Face, dark: bool) -> Option<Color> {
    let over = |c: Color, back: Color| if c.contrast(back) >= 3.0 { c } else if back.luminance() > 0.35 { rgb(0x101014) } else { rgb(0xf6f6f8) };
    match (f.color, f.mark) {
        (None, None) => None,
        (c, Some(m)) => {
            let back = rgb(m);
            Some(over(c.map_or(if back.luminance() > 0.35 { rgb(0x101014) } else { rgb(0xf6f6f8) }, rgb), back))
        }
        (Some(c), None) if dark => {
            let (h, s, l) = rgb(c).hsl();
            Some(if l < 0.62 { Color::from_hsl(h, s.min(0.9), 0.62 + (0.62 - l) * 0.35) } else { rgb(c) })
        }
        (Some(c), None) => Some(rgb(c)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mede_e_acha_lugares() {
        let f = Fonts::new().unwrap();
        let t = crate::sample::text();
        for p in &t.paras {
            for w in [120.0, 600.0] {
                let l = f.lay(p, w, 900.0).unwrap();
                assert!(l.h > 5.0 && !l.rows.is_empty());
                let mut last = -1.0f32;
                for (i, _) in p.text.char_indices().chain([(p.text.len(), ' ')]) {
                    let (x, y, h) = l.spot(p, i);
                    assert!(y >= last && h > 5.0 && x >= -1.0 && x <= l.w + 40.0, "{i} {x} {y}");
                    last = y;
                    // No meio da linha, o ponto do cursor volta ao mesmo lugar.
                    let back = l.at(p, x + 0.2, y + h / 2.0);
                    let (_, by, _) = l.spot(p, back);
                    assert!(back == i || by != y || p.text[i.min(back)..i.max(back)].trim().is_empty() || l.spot(p, back).0 - x < 1.0, "{i} {back}");
                }
                assert!(l.boxes(p, 0, p.text.len()).len() <= l.rows.len() + 1);
            }
        }
        let mut p = Para::new(t.base.clone(), Fmt { first: 720, ..Fmt::default() });
        p.push("Recuado", &t.base);
        let l = f.lay(&p, 500.0, 900.0).unwrap();
        assert!((l.spot(&p, 0).0 - 48.0).abs() < 1.0 && l.spot(&p, 1).0 > 48.0 && l.at(&p, 20.0, 5.0) == 0);
        assert!(f.families().len() > 5);
    }
}
