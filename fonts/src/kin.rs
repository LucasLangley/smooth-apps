//! As famílias de fontes, pelo DirectWrite: as instaladas e as de arquivos soltos.
use crate::own::Owned;
use smooth_base::lang::locale;
use smooth_compose::{Align, Painter};
use smooth_shapes::color::Color;
use smooth_shapes::Rect;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::{D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_DRAW_TEXT_OPTIONS_NONE};
use windows::Win32::Graphics::DirectWrite::*;
use windows_numerics::Vector2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Class {
    Serif,
    Sans,
    /// A fonte não diz, ou é de desenhos.
    Other,
}
/// De onde vem a família.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum From {
    System,
    /// De um arquivo aberto só para ver.
    Peek,
    /// Instalada de mentira, na versão de teste.
    Pretend,
}
#[derive(Clone, Debug)]
pub struct Fam {
    pub name: String,
    pub from: From,
    pub class: Class,
    pub mono: bool,
    pub styles: usize,
    pub files: Vec<PathBuf>,
    /// Os arquivos que a pessoa instalou.
    pub mine: Vec<Owned>,
    /// Alguns desenhos dela, quando não tem letras.
    pub own: String,
}
/// Um estilo da família.
#[derive(Clone)]
pub struct Cut {
    pub name: String,
    pub weight: i32,
    pub font: IDWriteFont,
    pub look: Look,
    pub file: PathBuf,
}
/// O que basta para escrever com ela.
#[derive(Clone)]
pub struct Look {
    coll: IDWriteFontCollection,
    family: HSTRING,
    weight: DWRITE_FONT_WEIGHT,
    style: DWRITE_FONT_STYLE,
    stretch: DWRITE_FONT_STRETCH,
    /// Tem reticências para terminar um texto que não cabe.
    dots: bool,
}

pub fn system() -> Result<IDWriteFontCollection> {
    unsafe {
        let f: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut c = None;
        f.GetSystemFontCollection(&mut c, true)?;
        c.ok_or_else(Error::empty)
    }
}
/// Uma coleção só com estes arquivos; nada é instalado.
pub fn loose(files: &[PathBuf]) -> Result<IDWriteFontCollection> {
    unsafe {
        let f: IDWriteFactory3 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let b: IDWriteFontSetBuilder1 = f.CreateFontSetBuilder()?.cast()?;
        for p in files {
            b.AddFontFile(&f.CreateFontFileReference(&HSTRING::from(p.as_os_str()), None)?)?;
        }
        f.CreateFontCollectionFromFontSet(&b.CreateFontSet()?)?.cast()
    }
}
/// Se o Windows consegue desenhar com este arquivo.
pub fn valid(p: &Path) -> bool {
    unsafe {
        let go = || -> Result<bool> {
            let f: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let (mut ok, mut kind, mut n) = (BOOL(0), DWRITE_FONT_FILE_TYPE_UNKNOWN, 0);
            f.CreateFontFileReference(&HSTRING::from(p.as_os_str()), None)?.Analyze(&mut ok, &mut kind, None, &mut n)?;
            Ok(ok.as_bool() && n > 0)
        };
        go().unwrap_or(false)
    }
}

/// O texto na língua da pessoa, ou em inglês, ou o que houver.
fn local(s: &IDWriteLocalizedStrings) -> String {
    unsafe {
        let mut i = 0;
        for tag in [locale(), "en-us"] {
            let mut ok = BOOL(0);
            if s.FindLocaleName(&HSTRING::from(tag), &mut i, &mut ok).is_ok() && ok.as_bool() {
                break;
            }
            i = 0;
        }
        let mut b = vec![0u16; s.GetStringLength(i).unwrap_or(0) as usize + 1];
        let _ = s.GetString(i, &mut b);
        String::from_utf16_lossy(&b[..b.len() - 1])
    }
}
fn file(font: &IDWriteFont) -> Option<PathBuf> {
    unsafe {
        let face = font.CreateFontFace().ok()?;
        let mut n = 1;
        let mut f: Option<IDWriteFontFile> = None;
        face.GetFiles(&mut n, Some(&mut f)).ok()?;
        let f = f?;
        let (mut key, mut long) = (std::ptr::null_mut(), 0);
        f.GetReferenceKey(&mut key, &mut long).ok()?;
        let l: IDWriteLocalFontFileLoader = f.GetLoader().ok()?.cast().ok()?;
        let mut b = vec![0u16; l.GetFilePathLengthFromKey(key, long).ok()? as usize + 1];
        l.GetFilePathFromKey(key, long, &mut b).ok()?;
        Some(HSTRING::from_wide(&b[..b.len() - 1]).to_os_string().into())
    }
}
/// O caminho com as maiúsculas de verdade: o DirectWrite devolve tudo em maiúsculas.
fn cased(p: PathBuf) -> PathBuf {
    let real = std::fs::canonicalize(&p).ok().and_then(|r| r.to_str()?.strip_prefix(r"\\?\").map(PathBuf::from));
    real.filter(|r| same(r, &p)).unwrap_or(p)
}
pub fn ranges(font: &IDWriteFont) -> Vec<(u32, u32)> {
    unsafe {
        let Ok(f) = font.cast::<IDWriteFont1>() else { return vec![] };
        let mut n = 0;
        // A primeira vez só diz quantos são.
        let _ = f.GetUnicodeRanges(None, &mut n);
        let mut v = vec![DWRITE_UNICODE_RANGE::default(); n as usize];
        if n == 0 || f.GetUnicodeRanges(Some(&mut v), &mut n).is_err() {
            return vec![];
        }
        v.iter().map(|r| (r.first, r.last)).collect()
    }
}
/// O que os dez números da classificação PANOSE dizem da letra.
pub fn class(p: [u8; 10]) -> Class {
    match (p[0], p[1]) {
        (2, 2..=10) => Class::Serif,
        (2, 11..=15) => Class::Sans,
        _ => Class::Other,
    }
}
fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

/// Todas as famílias da coleção, em ordem. `mine`: o que a pessoa instalou.
pub fn scan(c: &IDWriteFontCollection, from: From, mine: &[Owned]) -> Vec<Fam> {
    unsafe {
        let one = |i: u32| -> Result<Fam> {
            let f = c.GetFontFamily(i)?;
            let name = local(&f.GetFamilyNames()?);
            let fonts: Vec<IDWriteFont> = (0..f.GetFontCount()).filter_map(|i| f.GetFont(i).ok()).filter(|f| f.GetSimulations() == DWRITE_FONT_SIMULATIONS_NONE).collect();
            let mut files: Vec<PathBuf> = vec![];
            for p in fonts.iter().filter_map(file) {
                if !files.iter().any(|f| same(f, &p)) {
                    files.push(p);
                }
            }
            let first = f.GetFirstMatchingFont(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)?;
            let more: IDWriteFont1 = first.cast()?;
            let letters = ['a', 'A'].iter().any(|c| first.HasCharacter(*c as u32).is_ok_and(|b| b.as_bool())) && !first.IsSymbolFont().as_bool();
            let own = if letters { String::new() } else { ranges(&first).iter().flat_map(|r| r.0..=r.1).filter(|c| *c > 0x20 && *c != 0xa0).filter_map(char::from_u32).filter(|c| !c.is_control()).take(24).collect() };
            Ok(Fam {
                name,
                from,
                class: class(more.GetPanose().values),
                mono: more.IsMonospacedFont().as_bool(),
                styles: fonts.len(),
                mine: mine.iter().filter(|o| files.iter().any(|f| same(f, &o.file))).cloned().collect(),
                files,
                own,
            })
        };
        let mut v: Vec<Fam> = (0..c.GetFontFamilyCount()).filter_map(|i| one(i).ok()).filter(|f| f.styles > 0).collect();
        v.sort_by_cached_key(|f| smooth_base::files::plain(&f.name));
        v
    }
}
fn look(c: &IDWriteFontCollection, family: &str, f: &IDWriteFont) -> Look {
    unsafe { Look { coll: c.clone(), family: family.into(), weight: f.GetWeight(), style: f.GetStyle(), stretch: f.GetStretch(), dots: has(f, '…') } }
}
fn family(c: &IDWriteFontCollection, name: &str) -> Result<IDWriteFontFamily> {
    unsafe {
        let (mut i, mut ok) = (0, BOOL(0));
        c.FindFamilyName(&HSTRING::from(name), &mut i, &mut ok)?;
        if !ok.as_bool() {
            return Err(Error::empty());
        }
        c.GetFontFamily(i)
    }
}
/// O estilo comum da família, para a lista.
pub fn first(c: &IDWriteFontCollection, name: &str) -> Result<(IDWriteFont, Look)> {
    let f = unsafe { family(c, name)?.GetFirstMatchingFont(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)? };
    let l = look(c, name, &f);
    Ok((f, l))
}
/// Os estilos, do mais fino ao mais grosso, o reto antes do itálico.
pub fn cuts(c: &IDWriteFontCollection, name: &str) -> Vec<Cut> {
    unsafe {
        let Ok(f) = family(c, name) else { return vec![] };
        let mut v: Vec<Cut> = (0..f.GetFontCount())
            .filter_map(|i| f.GetFont(i).ok())
            .filter(|f| f.GetSimulations() == DWRITE_FONT_SIMULATIONS_NONE)
            .map(|f| Cut { name: f.GetFaceNames().map(|n| local(&n)).unwrap_or_default(), weight: f.GetWeight().0, look: look(c, name, &f), file: file(&f).map(cased).unwrap_or_default(), font: f })
            .collect();
        v.sort_by_key(|c| (c.look.stretch.0 != DWRITE_FONT_STRETCH_NORMAL.0, c.look.stretch.0, c.weight, c.look.style.0));
        v
    }
}
pub fn has(f: &IDWriteFont, c: char) -> bool {
    c.is_whitespace() || unsafe { f.HasCharacter(c as u32) }.is_ok_and(|b| b.as_bool())
}
/// Versão, quem fez e os direitos, quando o arquivo conta.
pub fn about(f: &IDWriteFont) -> [String; 4] {
    [DWRITE_INFORMATIONAL_STRING_VERSION_STRINGS, DWRITE_INFORMATIONAL_STRING_DESIGNER, DWRITE_INFORMATIONAL_STRING_MANUFACTURER, DWRITE_INFORMATIONAL_STRING_COPYRIGHT_NOTICE].map(|id| unsafe {
        let (mut s, mut ok) = (None, BOOL(0));
        let _ = f.GetInformationalStrings(id, &mut s, &mut ok);
        s.filter(|_| ok.as_bool()).map(|s| local(&s).split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default()
    })
}

/// Um tamanho desta letra, pronto para escrever.
pub struct Pen {
    dw: IDWriteFactory,
    format: IDWriteTextFormat,
}
impl Look {
    pub fn slanted(&self) -> bool {
        self.style != DWRITE_FONT_STYLE_NORMAL
    }
    pub fn pen(&self, size: f32, align: Align) -> Option<Pen> {
        unsafe {
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let format = dw.CreateTextFormat(&self.family, &self.coll, self.weight, self.style, self.stretch, size, &HSTRING::from(locale())).ok()?;
            format.SetTextAlignment(if align == Align::Center { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING }).ok()?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER).ok()?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP).ok()?;
            if align != Align::Center && self.dots {
                let dots = dw.CreateEllipsisTrimmingSign(&format).ok()?;
                format.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dots).ok()?;
            }
            Some(Pen { dw, format })
        }
    }
}
impl Pen {
    /// Uma linha no meio de `r`. O que passar da altura aparece: quem chama corta, se precisar.
    pub fn text(&self, p: &Painter, s: &str, r: Rect, c: Color) {
        if s.is_empty() || r.w <= 0.0 || !p.sees(r) {
            return;
        }
        unsafe {
            let Ok(l) = self.dw.CreateTextLayout(&s.encode_utf16().collect::<Vec<_>>(), &self.format, r.w, r.h) else { return };
            let Ok(b) = p.dc().CreateSolidColorBrush(&D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a }, None) else { return };
            p.dc().DrawTextLayout(Vector2 { X: r.x, Y: r.y }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_NONE | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DIR: &str = r"C:\Windows\Fonts";
    #[test]
    fn familia_de_um_arquivo() {
        let files: Vec<PathBuf> = ["arial.ttf", "arialbi.ttf", "consola.ttf", "wingding.ttf", "times.ttf"].iter().map(|n| Path::new(DIR).join(n)).collect();
        let own = Owned { value: "Consolas (TrueType)".into(), file: r"c:\windows\fonts\CONSOLA.TTF".into() };
        let c = loose(&files).unwrap();
        let v = scan(&c, From::Peek, std::slice::from_ref(&own));
        assert_eq!(v.iter().map(|f| (f.name.as_str(), f.class, f.mono, f.styles)).collect::<Vec<_>>(), [
            ("Arial", Class::Sans, false, 2),
            ("Consolas", Class::Sans, true, 1),
            ("Times New Roman", Class::Serif, false, 1),
            ("Wingdings", Class::Other, false, 1),
        ]);
        assert_eq!(v[1].mine, [own]);
        assert!(v[0].mine.is_empty() && v[0].own.is_empty() && !v[3].own.is_empty());
        let k = cuts(&c, "Arial");
        assert_eq!(k.iter().map(|c| (c.weight, same(&c.file, &files[if c.weight == 400 { 0 } else { 1 }]))).collect::<Vec<_>>(), [(400, true), (700, true)]);
        assert!(has(&k[0].font, 'ç') && !has(&k[0].font, '😀'));
        assert!(about(&k[0].font)[0].contains("Version") && about(&k[0].font)[3].contains("Monotype"));
        assert!(ranges(&k[0].font).iter().any(|r| r.0 <= 0xe7 && 0xe7 <= r.1));
    }
    #[test]
    fn arquivo_valido() {
        assert!(valid(&Path::new(DIR).join("cambria.ttc")));
        assert!(!valid(Path::new(r"C:\Windows\win.ini")));
        assert!(!valid(Path::new(r"C:\nao existe.ttf")));
    }
    #[test]
    fn com_e_sem_serifa() {
        assert_eq!(class([2, 2, 6, 3, 5, 4, 5, 2, 3, 4]), Class::Serif);
        assert_eq!(class([2, 11, 6, 4, 2, 2, 2, 2, 2, 4]), Class::Sans);
        assert_eq!(class([5, 0, 0, 0, 0, 0, 0, 0, 0, 0]), Class::Other);
        assert_eq!(class([0; 10]), Class::Other);
    }
}
