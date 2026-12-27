//! Imprime pela janela do Windows e exporta em PDF pela impressora que só cria arquivos.
//! As letras vão como letras, não como figura: saem nítidas e dá para copiar do PDF.
use crate::lay::{dip, ink, token, Fonts, Lay, CUT};
use crate::model::*;
use smooth_base::tr;
use smooth_shapes::color::Color;
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::{GlobalFree, COLORREF, HWND, RECT};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::UI::Controls::Dialogs::*;

pub struct Job {
    dc: isize,
    /// Da primeira à última página; `None` são todas.
    some: Option<(usize, usize)>,
    copies: usize,
}
const DM_ORIENTATION: u32 = 1;
const DM_PAPERSIZE: u32 = 2;
const DM_PAPERLENGTH: u32 = 4;
const DM_PAPERWIDTH: u32 = 8;

/// Tem um laço só dela: chamar por `Desk::modal`.
pub fn ask(h: HWND, paper: Paper) -> Option<Job> {
    let mut d = PRINTDLGW { lStructSize: size_of::<PRINTDLGW>() as u32, hwndOwner: h, Flags: PD_RETURNDC | PD_NOSELECTION | PD_USEDEVMODECOPIESANDCOLLATE, nFromPage: 1, nToPage: 1, nMinPage: 1, nMaxPage: 9999, nCopies: 1, ..Default::default() };
    unsafe {
        if !PrintDlgW(&mut d).as_bool() {
            return None;
        }
        // Um documento deitado sai deitado, qualquer que seja a escolha da impressora.
        if paper.w > paper.h && !{ d.hDevMode }.is_invalid() {
            let m = GlobalLock(d.hDevMode) as *mut DEVMODEW;
            if let Some(m) = m.as_mut() {
                m.dmFields |= DEVMODE_FIELD_FLAGS(DM_ORIENTATION);
                m.Anonymous1.Anonymous1.dmOrientation = 2;
                ResetDCW(d.hDC, m);
                let _ = GlobalUnlock(d.hDevMode);
            }
        }
        for g in [d.hDevMode, d.hDevNames] {
            if !g.is_invalid() {
                let _ = GlobalFree(Some(g));
            }
        }
        let some = d.Flags.contains(PD_PAGENUMS).then_some((d.nFromPage as usize, d.nToPage as usize));
        Some(Job { dc: d.hDC.0 as isize, some, copies: { d.nCopies }.max(1) as usize })
    }
}

/// Recebe o desenho do DirectWrite e o repete na impressora.
#[implement(IDWriteTextRenderer)]
struct Pen {
    dc: HDC,
    gdi: IDWriteGdiInterop,
    k: f32,
    /// As marcas de cor e a cor de cada uma.
    inks: Rc<RefCell<Vec<(IUnknown, Color)>>>,
    /// Só as linhas entre estas alturas, no desenho do parágrafo; e quanto ele anda.
    rows: Rc<Cell<(f32, f32, f32)>>,
}
fn color(c: Color) -> COLORREF {
    let n = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    COLORREF(n(c.r) | n(c.g) << 8 | n(c.b) << 16)
}
unsafe fn fill(dc: HDC, r: RECT, c: COLORREF) {
    unsafe {
        let b = CreateSolidBrush(c);
        FillRect(dc, &r, b);
        let _ = DeleteObject(b.into());
    }
}
impl Pen_Impl {
    fn ink(&self, e: &Ref<IUnknown>) -> COLORREF {
        let e = e.as_ref().map(|e| e.as_raw());
        self.inks.borrow().iter().find(|i| Some(i.0.as_raw()) == e).map_or(COLORREF(0), |i| color(i.1))
    }
    /// Onde a linha fica na página, se for uma das pedidas.
    fn at(&self, y: f32) -> Option<f32> {
        let (from, to, by) = self.rows.get();
        (y >= from && y < to).then_some(y + by)
    }
    fn bar(&self, x: f32, y: f32, w: f32, h: f32, e: &Ref<IUnknown>) {
        let n = |v: f32| (v * self.k).round() as i32;
        unsafe { fill(self.dc, RECT { left: n(x), top: n(y), right: n(x + w), bottom: n(y) + n(h).max(1) }, self.ink(e)) }
    }
}
impl IDWritePixelSnapping_Impl for Pen_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const core::ffi::c_void) -> Result<BOOL> {
        Ok(true.into())
    }
    fn GetCurrentTransform(&self, _: *const core::ffi::c_void, m: *mut DWRITE_MATRIX) -> Result<()> {
        unsafe { m.write(DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() }) };
        Ok(())
    }
    fn GetPixelsPerDip(&self, _: *const core::ffi::c_void) -> Result<f32> {
        Ok(1.0)
    }
}
impl IDWriteTextRenderer_Impl for Pen_Impl {
    fn DrawGlyphRun(&self, _: *const core::ffi::c_void, x: f32, y: f32, _: DWRITE_MEASURING_MODE, run: *const DWRITE_GLYPH_RUN, _: *const DWRITE_GLYPH_RUN_DESCRIPTION, e: Ref<IUnknown>) -> Result<()> {
        let (Some(y), Some(run)) = (self.at(y), unsafe { run.as_ref() }) else { return Ok(()) };
        let (Some(face), n) = (run.fontFace.as_ref(), run.glyphCount as usize) else { return Ok(()) };
        if n == 0 || run.glyphIndices.is_null() || run.glyphAdvances.is_null() {
            return Ok(());
        }
        unsafe {
            let (glyphs, wide) = (std::slice::from_raw_parts(run.glyphIndices, n), std::slice::from_raw_parts(run.glyphAdvances, n));
            let shift = (!run.glyphOffsets.is_null()).then(|| std::slice::from_raw_parts(run.glyphOffsets, n)).filter(|o| o.iter().any(|o| o.advanceOffset != 0.0 || o.ascenderOffset != 0.0));
            let mut f = LOGFONTW::default();
            self.gdi.ConvertFontFaceToLOGFONT(face, &mut f)?;
            (f.lfHeight, f.lfWidth, f.lfQuality) = (-(run.fontEmSize * self.k).round() as i32, 0, PROOF_QUALITY);
            let font = CreateFontIndirectW(&f);
            let old = SelectObject(self.dc, font.into());
            SetTextColor(self.dc, self.ink(&e));
            // Da direita para a esquerda, o ponto de partida é a direita do trecho.
            let back = run.bidiLevel % 2 == 1;
            let mut at = x;
            let mut spots = Vec::with_capacity(n + 1);
            for w in wide {
                if back {
                    at -= w;
                }
                spots.push(at);
                if !back {
                    at += w;
                }
            }
            spots.push(at);
            let px = |v: f32| (v * self.k).round() as i32;
            if shift.is_some() || back {
                for i in 0..n {
                    let (dx, dy) = shift.map_or((0.0, 0.0), |o| (if back { -o[i].advanceOffset } else { o[i].advanceOffset }, o[i].ascenderOffset));
                    let _ = ExtTextOutW(self.dc, px(spots[i] + dx), px(y - dy), ETO_GLYPH_INDEX, None, PCWSTR(&glyphs[i]), 1, None);
                }
            } else {
                let dx: Vec<i32> = spots.windows(2).map(|w| px(w[1]) - px(w[0])).collect();
                let _ = ExtTextOutW(self.dc, px(x), px(y), ETO_GLYPH_INDEX, None, PCWSTR(glyphs.as_ptr()), n as u32, Some(dx.as_ptr()));
            }
            SelectObject(self.dc, old);
            let _ = DeleteObject(font.into());
        }
        Ok(())
    }
    fn DrawUnderline(&self, _: *const core::ffi::c_void, x: f32, y: f32, u: *const DWRITE_UNDERLINE, e: Ref<IUnknown>) -> Result<()> {
        if let (Some(y), Some(u)) = (self.at(y), unsafe { u.as_ref() }) {
            self.bar(x, y + u.offset, u.width, u.thickness, &e);
        }
        Ok(())
    }
    fn DrawStrikethrough(&self, _: *const core::ffi::c_void, x: f32, y: f32, u: *const DWRITE_STRIKETHROUGH, e: Ref<IUnknown>) -> Result<()> {
        if let (Some(y), Some(u)) = (self.at(y), unsafe { u.as_ref() }) {
            self.bar(x, y + u.offset, u.width, u.thickness, &e);
        }
        Ok(())
    }
    fn DrawInlineObject(&self, _: *const core::ffi::c_void, _: f32, _: f32, _: Ref<IDWriteInlineObject>, _: BOOL, _: BOOL, _: Ref<IUnknown>) -> Result<()> {
        Ok(())
    }
}

/// Um pedaço de parágrafo numa página: de que linha a que linha, e a altura em que a primeira começa.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bit {
    line: usize,
    from: usize,
    to: usize,
    y: f32,
}
/// Divide em páginas. `heights`: espaço antes, linhas, espaço depois, página nova e se é título.
fn split(all: &[(f32, Vec<f32>, f32, bool, bool)], tall: f32) -> Vec<Vec<Bit>> {
    let mut out: Vec<Vec<Bit>> = vec![vec![]];
    let mut y = 0.0;
    for (n, (before, rows, after, fresh, head)) in all.iter().enumerate() {
        let next = |out: &mut Vec<Vec<Bit>>, y: &mut f32| {
            if out.last().is_some_and(|p| !p.is_empty()) {
                out.push(vec![]);
            }
            *y = 0.0;
        };
        if *fresh {
            next(&mut out, &mut y);
        }
        // Um título não fica sozinho no pé da página.
        let whole: f32 = rows.iter().sum();
        let after_it = all.get(n + 1).filter(|_| *head).map_or(0.0, |p| after + p.0 + p.1.first().unwrap_or(&0.0));
        if *head && y + before + whole + after_it > tall && whole + after_it < tall {
            next(&mut out, &mut y);
        }
        y += if y == 0.0 && !fresh && n > 0 { 0.0 } else { *before };
        let mut from = 0;
        let mut top = y;
        for (i, h) in rows.iter().enumerate() {
            if y + h > tall + 0.5 && y > 0.0 {
                if i > from {
                    out.last_mut().unwrap().push(Bit { line: n, from, to: i, y: top });
                }
                next(&mut out, &mut y);
                (from, top) = (i, 0.0);
            }
            y += h;
        }
        out.last_mut().unwrap().push(Bit { line: n, from, to: rows.len(), y: top });
        y += after;
    }
    out
}

struct Press<'a> {
    t: &'a Text,
    fonts: Fonts,
    lays: Vec<Lay>,
    pages: Vec<Vec<Bit>>,
    numbers: Vec<u32>,
}
impl Press<'_> {
    fn new(t: &Text) -> Result<Press<'_>> {
        let fonts = Fonts::new()?;
        let (w, h) = t.paper.room();
        let (w, h) = (dip(w), dip(h));
        let lays = t.paras.iter().map(|p| fonts.lay(p, w, h)).collect::<Result<Vec<_>>>()?;
        let mut c = Count::default();
        let numbers = t.paras.iter().map(|p| c.next(&p.fmt)).collect();
        let all: Vec<_> = t.paras.iter().zip(&lays).map(|(p, l)| (l.top - if p.fmt.fresh { CUT } else { 0.0 }, l.rows.iter().map(|r| r.h).collect(), dip(p.fmt.after as i32), p.fmt.fresh, p.fmt.head > 0)).collect();
        Ok(Press { t, pages: split(&all, h), fonts, lays, numbers })
    }
    /// Desenha uma página. A origem é o canto do papel, e `k` são os pontos da impressora em cada um dos nossos.
    unsafe fn page(&self, dc: HDC, gdi: &IDWriteGdiInterop, n: usize, k: f32) -> Result<()> {
        let inks = Rc::new(RefCell::new(vec![]));
        let rows = Rc::new(Cell::new((0.0, 0.0, 0.0)));
        let pen: IDWriteTextRenderer = Pen { dc, gdi: gdi.clone(), k, inks: inks.clone(), rows: rows.clone() }.into();
        let (left, top) = (dip(self.t.paper.l), dip(self.t.paper.t));
        let px = |v: f32| (v * k).round() as i32;
        for b in &self.pages[n] {
            let (p, l) = (&self.t.paras[b.line], &self.lays[b.line]);
            let first = l.rows[b.from].y;
            let end = l.rows[b.to - 1].y + l.rows[b.to - 1].h;
            // `x` e `by` levam do desenho do parágrafo ao papel.
            let (x, by) = (left + l.x, top + b.y - first);
            let shown = |y: f32| y >= first - 0.01 && y < end - 0.01;
            for (s, e, f) in p.spans() {
                if let Some(m) = f.mark {
                    for r in l.boxes(p, s, e).into_iter().filter(|r| shown(r.y)) {
                        unsafe { fill(dc, RECT { left: px(x + r.x), top: px(by + r.y), right: px(x + r.right()), bottom: px(by + r.bottom()) }, color(smooth_shapes::color::rgb(m))) };
                    }
                }
            }
            inks.borrow_mut().clear();
            l.tint(p, &mut |f| {
                let c = ink(f, false)?;
                let mut v = inks.borrow_mut();
                if let Some(i) = v.iter().find(|i: &&(IUnknown, Color)| i.1 == c) {
                    return Some(i.0.clone());
                }
                v.push((token(), c));
                v.last().map(|i| i.0.clone())
            });
            rows.set((first, end, by));
            unsafe { l.layout.Draw(None, &pen, x, 0.0)? };
            if let (Some(g), 0) = (&p.fmt.list, b.from) {
                let f = p.runs.first().map_or(&p.face, |r| &r.face);
                let (s, w, base) = self.fonts.label(&label(g, self.numbers[b.line]), f)?;
                let hang = if p.fmt.first < 0 { dip(-p.fmt.first) } else { 24.0 };
                rows.set((f32::MIN, f32::MAX, top + b.y + l.rows[0].base - base));
                if let Some(c) = ink(f, false).filter(|_| f.mark.is_none() && f.link.is_none()) {
                    let t = token();
                    unsafe { s.SetDrawingEffect(&t, DWRITE_TEXT_RANGE { startPosition: 0, length: 99 })? };
                    inks.borrow_mut().push((t, c));
                }
                unsafe { s.Draw(None, &pen, x - hang.max(w + 4.0), 0.0)? };
            }
            for (_, q, r) in l.pics().filter(|q| { let y = q.2.y + q.2.h / 2.0; y >= first && y < end }) {
                let Some(img) = crate::shelf::load(&q.data) else { continue };
                // No papel não há transparência: o que é claro vira branco.
                let px4: Vec<u8> = img.px.chunks_exact(4).flat_map(|c| { let w = 255 - c[3]; [c[0].saturating_add(w), c[1].saturating_add(w), c[2].saturating_add(w), 255] }).collect();
                let head = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: img.w as i32, biHeight: -(img.h as i32), biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
                unsafe {
                    SetStretchBltMode(dc, HALFTONE);
                    StretchDIBits(dc, px(x + r.x), px(by + r.y), px(r.w), px(r.h), 0, 0, img.w as i32, img.h as i32, Some(px4.as_ptr() as _), &head, DIB_RGB_COLORS, SRCCOPY);
                }
            }
        }
        Ok(())
    }
}
fn go(dc: HDC, t: &Text, some: Option<(usize, usize)>, copies: usize, name: &str, file: Option<&Path>) -> std::result::Result<usize, String> {
    let bad = |e: Error| tr!("Não foi possível imprimir: {}", e.message());
    let s = Press::new(t).map_err(bad)?;
    let n = s.pages.len();
    let (from, to) = some.map_or((0, n), |(a, b)| (a.min(b).max(1) - 1, a.max(b).min(n)));
    if from >= to {
        return Err(tr!("O documento só tem {} páginas", n));
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let name = HSTRING::from(name);
        let file = file.map(|f| HSTRING::from(f.as_os_str()));
        let info = DOCINFOW { cbSize: size_of::<DOCINFOW>() as i32, lpszDocName: PCWSTR(name.as_ptr()), lpszOutput: file.as_ref().map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr())), ..Default::default() };
        if StartDocW(dc, &info) <= 0 {
            return Err(bad(Error::from_thread()));
        }
        let cap = |i| GetDeviceCaps(Some(dc), i) as f32;
        // Num papel menor que o do documento, tudo encolhe junto.
        let (pw, ph) = (cap(PHYSICALWIDTH), cap(PHYSICALHEIGHT));
        let k = (cap(LOGPIXELSX).max(72.0) / 96.0).min(pw / dip(t.paper.w)).min(ph / dip(t.paper.h));
        let gdi = s.fonts.gdi().map_err(bad)?;
        let all = || -> Result<()> {
            for _ in 0..copies {
                for i in from..to {
                    if StartPage(dc) <= 0 {
                        return Err(Error::from_thread());
                    }
                    SetBkMode(dc, TRANSPARENT);
                    SetTextAlign(dc, TA_BASELINE | TA_LEFT);
                    let _ = SetViewportOrgEx(dc, -(cap(PHYSICALOFFSETX) as i32), -(cap(PHYSICALOFFSETY) as i32), None);
                    s.page(dc, &gdi, i, k)?;
                    if EndPage(dc) <= 0 {
                        return Err(Error::from_thread());
                    }
                }
            }
            if EndDoc(dc) <= 0 { Err(Error::from_thread()) } else { Ok(()) }
        };
        all().map_err(|e| {
            AbortDoc(dc);
            bad(e)
        })?;
    }
    Ok(n)
}
/// Bloqueia até a última página ir para a fila da impressora.
pub fn run(j: Job, t: &Text, name: &str) -> std::result::Result<(), String> {
    let dc = HDC(j.dc as _);
    let r = go(dc, t, j.some, j.copies, name, None);
    unsafe {
        let _ = DeleteDC(dc);
    }
    r.map(|_| ())
}
/// Cria o PDF ao lado e só depois troca o que houver em `to`.
pub fn pdf(t: &Text, to: &Path, name: &str) -> std::result::Result<(), String> {
    let new = to.with_file_name(format!("~{}.{}.tmp", to.file_name().unwrap_or_default().to_string_lossy(), std::process::id()));
    let p = t.paper;
    let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, dmSpecVersion: 0x0401, dmFields: DEVMODE_FIELD_FLAGS(DM_ORIENTATION | DM_PAPERSIZE | DM_PAPERLENGTH | DM_PAPERWIDTH), ..Default::default() };
    // Deitado, a impressora quer o papel em pé e o aviso de virar. Medidas em décimos de milímetro.
    let mm = |v: i32| (v as f32 / 1440.0 * 254.0).round() as i16;
    let near = |a: i32, b: i32| (a - b).abs() < 40;
    let (short, long) = (p.w.min(p.h), p.w.max(p.h));
    m.Anonymous1.Anonymous1 = DEVMODEW_0_0 {
        dmOrientation: if p.w > p.h { 2 } else { 1 },
        dmPaperSize: if near(short, 11906) && near(long, 16838) { 9 } else if near(short, 12240) && near(long, 15840) { 1 } else { 0 },
        dmPaperLength: mm(long),
        dmPaperWidth: mm(short),
        ..Default::default()
    };
    let r = unsafe {
        let dc = CreateDCW(None, w!("Microsoft Print to PDF"), None, Some(&m));
        if dc.is_invalid() {
            return Err(tr!("O Windows daqui não tem a impressora Microsoft Print to PDF").into());
        }
        let r = go(dc, t, None, 1, name, Some(&new));
        let _ = DeleteDC(dc);
        r
    };
    // A fila do Windows ainda está gravando: espera o fim do arquivo aparecer.
    let whole = || std::fs::read(&new).is_ok_and(|b| b.starts_with(b"%PDF") && b[b.len().saturating_sub(64)..].windows(5).any(|w| w == b"%%EOF"));
    let ready = r.is_ok() && (0..600).any(|_| {
        let ok = whole();
        if !ok {
            std::thread::sleep(Duration::from_millis(200));
        }
        ok
    });
    if !ready {
        let _ = std::fs::remove_file(&new);
        return Err(r.err().unwrap_or_else(|| tr!("Não foi possível criar o PDF").into()));
    }
    std::fs::rename(&new, to).map_err(|e| {
        let _ = std::fs::remove_file(&new);
        crate::form::trouble(&e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn divide_em_paginas() {
        let p = |rows: usize, head: bool, fresh: bool| (10.0, vec![20.0; rows], 10.0, fresh, head);
        // Cinco linhas por página de 100: 10 + 3x20 + 10 e sobra uma linha.
        let v = split(&[p(3, false, false), p(4, false, false)], 100.0);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0], [Bit { line: 0, from: 0, to: 3, y: 10.0 }]);
        assert_eq!(v[1], [Bit { line: 1, from: 0, to: 4, y: 0.0 }]);
        let v = split(&[p(2, false, false), p(6, false, false)], 100.0);
        assert_eq!((v[0][1].to, v[1][0].from, v[1][0].to), (1, 1, 6));
        // O título vai junto com o que vem depois, e uma página nova é nova.
        let v = split(&[p(2, false, false), p(1, true, false), p(3, false, false)], 100.0);
        assert_eq!((v[0].len(), v[1][0].line), (1, 1));
        assert_eq!(split(&[p(1, false, false), p(1, false, true)], 100.0).len(), 2);
        // Uma linha mais alta que a página não prende ninguém.
        assert_eq!(split(&[(0.0, vec![500.0, 500.0], 0.0, false, false)], 100.0).len(), 2);
    }
    #[test]
    fn todas_as_linhas_saem_uma_vez() {
        let t = crate::sample::long(12);
        let s = Press::new(&t).unwrap();
        assert!((8..20).contains(&s.pages.len()), "{}", s.pages.len());
        let mut seen: Vec<usize> = vec![0; t.paras.len()];
        for b in s.pages.iter().flatten() {
            assert_eq!(seen[b.line], b.from);
            seen[b.line] = b.to;
        }
        assert!(seen.iter().zip(&s.lays).all(|(n, l)| *n == l.rows.len()));
    }
    /// Usa a impressora que só cria arquivos, com o destino já dito: não gasta papel nem pergunta nada.
    #[test]
    #[ignore]
    fn cria_um_pdf() {
        let out = std::env::var_os("SMOOTH_WRITE_OUT").map_or(std::env::temp_dir(), Into::into).join(format!("smooth-write-{}.pdf", std::process::id()));
        pdf(&crate::sample::text(), &out, "teste").unwrap();
        let b = std::fs::read(&out).unwrap();
        assert!(b.len() > 5000);
        if std::env::var_os("SMOOTH_WRITE_OUT").is_none() {
            std::fs::remove_file(&out).unwrap();
        }
    }
}
