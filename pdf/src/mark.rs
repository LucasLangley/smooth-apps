//! Guarda marcas no próprio PDF, do jeito que todo leitor entende. O arquivo só cresce: o que já
//! estava nele não muda, então desfazer é cortar o que se juntou.
use crate::doc::{Dict, File, Obj, Page};
use crate::text::Area;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    Highlight,
    Underline,
    Strike,
}
fn n(v: f32) -> Obj {
    Obj::Num((v as f64 * 100.0).round() / 100.0)
}
fn name(s: &str) -> Obj {
    Obj::Name(s.into())
}
fn dict(v: Vec<(&str, Obj)>) -> Dict {
    Dict(v.into_iter().map(|(k, o)| (k.to_string(), o)).collect())
}
fn nums(v: &[f32]) -> Obj {
    Obj::Arr(v.iter().map(|x| n(*x)).collect())
}
/// Um objeto novo: o número, o dicionário e os dados, quando é um fluxo.
type New = (u32, Dict, Option<Vec<u8>>);

fn finish(f: &File, new: Vec<New>) -> Option<Vec<u8>> {
    let (last, modern) = f.last?;
    let base = f.data.len();
    let mut o = vec![];
    if f.data.last().is_some_and(|b| *b != 10) {
        o.push(10);
    }
    let mut at: Vec<(u32, usize)> = vec![];
    let mut size = f.most() + 1;
    for (id, d, s) in new {
        at.push((id, base + o.len()));
        size = size.max(id + 1);
        o.extend(format!("{id} 0 obj\n").bytes());
        Obj::Dict(d).write(&mut o);
        if let Some(s) = s {
            o.extend(b"\nstream\n");
            o.extend(s);
            o.extend(b"\nendstream");
        }
        o.extend(b"\nendobj\n");
    }
    let mut t = Dict::default();
    for k in ["Root", "Info", "ID"] {
        if !matches!(f.trailer.get(k), Obj::Null) {
            t.set(k, f.trailer.get(k).clone());
        }
    }
    t.set("Prev", Obj::Num(last as f64));
    let table = base + o.len();
    if modern {
        // A tabela nova segue o jeito da anterior.
        at.push((size, table));
        t.set("Type", name("XRef"));
        t.set("Size", Obj::Num((size + 1) as f64));
        t.set("W", Obj::Arr(vec![Obj::Num(1.0), Obj::Num(6.0), Obj::Num(1.0)]));
        at.sort_unstable();
        t.set("Index", Obj::Arr(at.iter().flat_map(|a| [Obj::Num(a.0 as f64), Obj::Num(1.0)]).collect()));
        let mut b = vec![];
        for (_, p) in &at {
            b.push(1);
            b.extend(&(*p as u64).to_be_bytes()[2..]);
            b.push(0);
        }
        t.set("Length", Obj::Num(b.len() as f64));
        o.extend(format!("{size} 0 obj\n").bytes());
        Obj::Dict(t).write(&mut o);
        o.extend(b"\nstream\n");
        o.extend(b);
        o.extend(b"\nendstream\nendobj\n");
    } else {
        t.set("Size", Obj::Num(size as f64));
        o.extend(b"xref\n0 1\n0000000000 65535 f\r\n");
        for (id, p) in &at {
            o.extend(format!("{id} 1\n{p:010} 00000 n\r\n").bytes());
        }
        o.extend(b"trailer\n");
        Obj::Dict(t).write(&mut o);
        o.push(10);
    }
    o.extend(format!("startxref\n{table}\n%%EOF\n").bytes());
    Some(o)
}
/// Os bytes que juntam uma marca. `color` de 0 a 1. `when`: a data no jeito do PDF.
pub fn add(f: &File, p: &Page, how: How, color: [f32; 3], bands: &[Area], text: &str, when: &str) -> Option<Vec<u8>> {
    let first = bands.first()?;
    let all = bands.iter().fold(*first, |a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
    let all = [all[0] - 1.0, all[1] - 1.0, all[2] + 1.0, all[3] + 1.0];
    let next = f.most() + 1;
    let quads: Vec<f32> = bands.iter().flat_map(|b| [b[0], b[3], b[2], b[3], b[0], b[1], b[2], b[1]]).collect();
    let [r, g, b] = color;
    let mut ap = String::from("/G gs\n");
    for a in bands {
        let (w, h) = (a[2] - a[0], a[3] - a[1]);
        let line = (h * 0.07).max(0.8);
        let (y, t) = match how {
            How::Highlight => (a[1], h),
            How::Underline => (a[1] + h * 0.08, line),
            How::Strike => (a[1] + h * 0.42, line),
        };
        ap += &format!("{r:.3} {g:.3} {b:.3} rg {:.2} {y:.2} {w:.2} {t:.2} re f\n", a[0]);
    }
    let sub = match how {
        How::Highlight => "Highlight",
        How::Underline => "Underline",
        How::Strike => "StrikeOut",
    };
    let gs = dict(vec![("Type", name("ExtGState")), ("BM", name(if how == How::Highlight { "Multiply" } else { "Normal" }))]);
    let form = dict(vec![
        ("Type", name("XObject")),
        ("Subtype", name("Form")),
        ("BBox", nums(&all)),
        ("Resources", Obj::Dict(dict(vec![("ExtGState", Obj::Dict(dict(vec![("G", Obj::Dict(gs))])))]))),
        ("Group", Obj::Dict(dict(vec![("S", name("Transparency"))]))),
        ("Length", Obj::Num(ap.len() as f64)),
    ]);
    let wide: Vec<u8> = [0xfe, 0xff].into_iter().chain(text.encode_utf16().take(4000).flat_map(|u| u.to_be_bytes())).collect();
    let note = dict(vec![
        ("Type", name("Annot")),
        ("Subtype", name(sub)),
        ("Rect", nums(&all)),
        ("QuadPoints", nums(&quads)),
        ("C", nums(&color)),
        ("F", Obj::Num(4.0)),
        ("P", Obj::Ref(p.id)),
        ("M", Obj::Str(when.bytes().collect())),
        ("Contents", Obj::Str(wide)),
        ("AP", Obj::Dict(dict(vec![("N", Obj::Ref(next + 1))]))),
    ]);
    let mut page = p.dict.clone();
    let mut v = f.of(&p.dict, "Annots").arr().to_vec();
    v.push(Obj::Ref(next));
    page.set("Annots", Obj::Arr(v));
    finish(f, vec![(p.id, page, None), (next, note, None), (next + 1, form, Some(ap.into_bytes()))])
}
/// As marcas de uma página: o número e onde estão.
pub fn all(f: &File, p: &Page) -> Vec<(u32, Vec<Area>)> {
    let mut out = vec![];
    for o in f.of(&p.dict, "Annots").arr() {
        let (Obj::Ref(id), a) = (o, f.at(o)) else { continue };
        let Some(d) = a.dict() else { continue };
        if !["Highlight", "Underline", "StrikeOut", "Squiggly"].contains(&f.of(d, "Subtype").name()) {
            continue;
        }
        let v: Vec<f32> = f.of(d, "QuadPoints").arr().iter().filter_map(|o| f.at(o).num()).map(|n| n as f32).collect();
        let quads = v.chunks_exact(8).map(|q| {
            let x = [q[0], q[2], q[4], q[6]];
            let y = [q[1], q[3], q[5], q[7]];
            let m = |v: [f32; 4], f: fn(f32, f32) -> f32| v.into_iter().reduce(f).unwrap();
            [m(x, f32::min), m(y, f32::min), m(x, f32::max), m(y, f32::max)]
        });
        out.push((*id, quads.collect()));
    }
    out
}
pub fn remove(f: &File, p: &Page, id: u32) -> Option<Vec<u8>> {
    let mut page = p.dict.clone();
    let v = f.of(&p.dict, "Annots").arr().iter().filter(|o| **o != Obj::Ref(id)).cloned().collect();
    page.set("Annots", Obj::Arr(v));
    finish(f, vec![(p.id, page, None)])
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::text::Text;
    /// Um PDF pequeno feito à mão, com a tabela antiga.
    pub fn sample() -> Vec<u8> {
        let mut o = b"%PDF-1.4\n".to_vec();
        let body = "BT /F1 24 Tf 72 700 Td (Rela\\163\\363rio da casa) Tj 0 -40 Td [(Segunda li) -20 (nha com pa-)] TJ 0 -30 Td (lavra cortada) Tj ET";
        let v = [
            "<</Type/Catalog/Pages 2 0 R>>".to_string(),
            "<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 612 792]>>".into(),
            "<</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>".into(),
            format!("<</Length {}>>\nstream\n{body}\nendstream", body.len()),
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".into(),
        ];
        let mut at = vec![];
        for (i, s) in v.iter().enumerate() {
            at.push(o.len());
            o.extend(format!("{} 0 obj\n{s}\nendobj\n", i + 1).bytes());
        }
        let x = o.len();
        o.extend(b"xref\n0 6\n0000000000 65535 f \n");
        at.iter().for_each(|a| o.extend(format!("{a:010} 00000 n \n").bytes()));
        o.extend(format!("trailer\n<</Size 6/Root 1 0 R>>\nstartxref\n{x}\n%%EOF").bytes());
        o
    }
    #[test]
    fn le_procura_e_marca() {
        let f = File::open(sample());
        let p = f.pages();
        assert_eq!((p.len(), p[0].crop), (1, [0.0, 0.0, 612.0, 792.0]));
        let t = Text::of(&f, &p[0]);
        assert_eq!(t.string(0, 999), "Relasório da casa\nSegunda linha com pa-\nlavra cortada");
        assert!(t.good());
        assert_eq!(t.find("DA  CASA").len(), 1);
        assert_eq!(t.find("linha com palavra").len(), 1);
        let (a, b) = t.find("casa")[0];
        assert_eq!(t.string(a, b), "casa");
        let bands = t.bands(a, b);
        // "Relasório da " em Helvetica 24 e a palavra marcada.
        assert_eq!(bands.len(), 1);
        assert!((bands[0][0] - 72.0 - 24.0 * 6.17).abs() < 8.0, "{bands:?}");
        assert_eq!(t.near(bands[0][0] + 1.0, 705.0), Some(a));
        assert_eq!(t.word(a + 2), (a, b));
        // Marca, relê, tira e desfaz.
        let more = add(&f, &p[0], How::Highlight, [1.0, 0.9, 0.3], &bands, "casa", "D:20260101120000").unwrap();
        let (n, mut data) = (f.data.len(), f.data.to_vec());
        data.extend(more);
        let f = File::open(data);
        let p = f.pages();
        let m = all(&f, &p[0]);
        assert_eq!(m.len(), 1);
        assert!((m[0].1[0][0] - bands[0][0]).abs() < 0.02);
        assert_eq!(Text::of(&f, &p[0]).string(0, 999), t.string(0, 999));
        let mut data = f.data.to_vec();
        data.extend(remove(&f, &p[0], m[0].0).unwrap());
        let g = File::open(data.clone());
        assert!(all(&g, &g.pages()[0]).is_empty());
        data.truncate(n);
        assert_eq!(data, sample());
    }
    #[test]
    fn aguenta_arquivo_estragado() {
        // Sem tabela: acha tudo procurando.
        let mut b = sample();
        let x = b.windows(4).rposition(|w| w == b"xref").unwrap();
        b.truncate(x - 40);
        let f = File::open(b);
        assert_eq!(f.pages().len(), 1);
        assert!(Text::of(&f, &f.pages()[0]).string(0, 999).starts_with("Relasório"));
        assert!(remove(&f, &f.pages()[0], 1).is_none());
        // Cortado e trocado em todo canto: nunca pode travar nem estourar.
        let b = sample();
        for i in 0..b.len() {
            let mut c = b.clone();
            c[i] = c[i].wrapping_mul(31).wrapping_add(i as u8);
            for v in [c, b[..i].to_vec()] {
                let f = File::open(v);
                for p in f.pages() {
                    let t = Text::of(&f, &p);
                    let _ = (t.find("a"), all(&f, &p), t.bands(0, 50));
                }
            }
        }
    }
}
