//! O que vai para fora: uma página da web com tudo dentro, um PDF, ou as imagens numeradas.
use crate::book::Step;
use crate::paper::{Lines, Pdf, Word};
use smooth_base::pic::{Format, Image};
use smooth_base::tr;
use smooth_compose::{Align, Gfx};
use smooth_shapes::color::{rgb, Color};
use windows::core::Result;

/// Vermelho, em BGR.
const RED: [f32; 3] = [77.0, 72.0, 229.0];

/// O tamanho do sinal, para uma imagem desta largura.
pub fn radius(w: u32) -> f32 {
    (w as f32 * 0.018).clamp(15.0, 34.0)
}
/// Um anel vermelho com um halo claro por fora, que se vê em qualquer fundo.
pub fn mark(i: &mut Image, (cx, cy): (i32, i32)) {
    let r = radius(i.w);
    let far = r as i32 + 5;
    for y in (cy - far).max(0)..(cy + far + 1).min(i.h as i32) {
        for x in (cx - far).max(0)..(cx + far + 1).min(i.w as i32) {
            let d = ((x - cx) as f32).hypot((y - cy) as f32);
            let ring = |at: f32, wide: f32| (wide / 2.0 + 0.5 - (d - at).abs()).clamp(0.0, 1.0);
            let c = &mut i.px[((y as u32 * i.w + x as u32) * 4) as usize..][..3];
            let mut mix = |col: [f32; 3], a: f32| (0..3).for_each(|k| c[k] = (c[k] as f32 + (col[k] - c[k] as f32) * a).round() as u8);
            mix(RED, (r - d).clamp(0.0, 1.0) * 0.14);
            mix([255.0; 3], ring(r + 1.5, 2.5) * 0.85);
            mix(RED, ring(r - 1.0, 3.5));
        }
    }
}
fn drawn(s: &Step, marks: bool) -> Option<Image> {
    let mut i = s.image()?;
    if let (Some(at), true) = (s.at, marks) {
        mark(&mut i, at);
    }
    Some(i)
}
fn shot(s: &Step, marks: bool) -> std::result::Result<Vec<u8>, String> {
    if s.at.is_none() || !marks {
        return Ok(s.png.to_vec());
    }
    drawn(s, marks).and_then(|i| i.encode(Format::Png).ok()).ok_or(tr!("Uma das imagens não abriu").to_string())
}
fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            o.push(if i > c.len() { '=' } else { A[(n >> (18 - 6 * i) & 63) as usize] as char });
        }
    }
    o
}
fn safe(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
/// Uma página que abre em qualquer navegador, sem outro arquivo ao lado e sem pedir nada à internet.
pub fn html(title: &str, all: &[Step], marks: bool) -> std::result::Result<Vec<u8>, String> {
    let mut o = format!("<!doctype html>\n<html lang=\"{}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width\">\n<title>{}</title>\n<style>\n:root{{color-scheme:light dark}}\nbody{{font:17px/1.5 'Segoe UI',system-ui,sans-serif;max-width:900px;margin:48px auto;padding:0 24px;background:light-dark(#fff,#16181d);color:light-dark(#1b1d22,#e8eaf0)}}\nh1{{font-size:30px;line-height:1.25;margin:0 0 32px}}\nol{{list-style:none;margin:0;padding:0;counter-reset:n}}\nli{{counter-increment:n;margin:0 0 44px;break-inside:avoid}}\np{{display:flex;gap:14px;margin:0 0 14px;font-weight:600}}\np::before{{content:counter(n);flex:none;width:28px;height:28px;border-radius:50%;background:#4f7be0;color:#fff;font-size:14px;line-height:28px;text-align:center}}\nimg{{display:block;max-width:100%;height:auto;border-radius:10px;border:1px solid light-dark(#d9dce3,#343844)}}\n</style>\n</head>\n<body>\n<h1>{}</h1>\n<ol>\n", if smooth_base::lang::english() { "en" } else { "pt-BR" }, safe(title), safe(title));
    for s in all {
        let t = safe(&s.text).replace('\n', "<br>");
        o += &format!("<li><p><span>{t}</span></p><img alt=\"\" width=\"{}\" height=\"{}\" src=\"data:image/png;base64,{}\"></li>\n", s.size.0, s.size.1, base64(&shot(s, marks)?));
    }
    o += "</ol>\n</body>\n</html>\n";
    Ok(o.into_bytes())
}

/// Uma folha A4 a 150 pontos por polegada.
const PAGE: (u32, u32) = (1240, 1754);
const EDGE: f32 = 92.0;
const DOT: f32 = 44.0;
pub struct Leaf {
    /// As letras já desenhadas, e onde vão.
    words: Vec<(Image, i32, i32)>,
    /// Qual passo, e em que lugar entra a imagem dele.
    pics: Vec<(Step, i32, i32, u32, u32)>,
    text: Lines,
}
/// Onde cada palavra ficou, para o PDF deixar procurar.
fn found(g: &Gfx, s: &str, size: f32, weight: u16, row: f32, (x, y): (f32, f32), w: f32) -> Result<(f32, Lines)> {
    let (pw, ph) = (PAGE.0 as f32, PAGE.1 as f32);
    let para = g.shared.para(&g.shared.kind("", size, weight, true, row)?, s, w, 0.0)?;
    let mut lines: Lines = vec![];
    let mut last = f32::MIN;
    let mut at = 0;
    for part in s.split_inclusive(char::is_whitespace) {
        let word = part.trim();
        let (from, n) = (at, word.encode_utf16().count());
        at += part.encode_utf16().count();
        let Some(b) = para.boxes(from, from + n).into_iter().next().filter(|_| n > 0) else { continue };
        if b.y > last + 1.0 {
            lines.push(vec![]);
            last = b.y;
        }
        if let Some(l) = lines.last_mut() {
            l.push(Word { text: word.into(), r: [(x + b.x) / pw, (y + b.y + (row - size * 1.2) / 2.0) / ph, b.w / pw, size * 1.2 / ph] });
        }
    }
    Ok((para.height, lines))
}
fn letters(g: &Gfx, s: &str, size: f32, weight: u16, row: f32, w: f32, h: f32) -> Result<Image> {
    let (w, h) = (w.ceil() as u32, h.ceil() as u32 + 4);
    let kind = g.shared.kind("", size, weight, true, row)?;
    let para = g.shared.para(&kind, s, w as f32, 0.0)?;
    let px = g.offscreen(w, h, 1.0, |p| {
        p.fill(p.area(), 0.0, Color::WHITE);
        p.para(&para, 0.0, 0.0, rgb(0x1b1d22));
    })?;
    Ok(Image { w, h, px })
}
/// Arruma as folhas. As letras precisam da placa de vídeo, que é da linha da janela; o resto fica para `pdf`.
pub fn leaves(g: &Gfx, title: &str, all: &[Step]) -> Result<Vec<Leaf>> {
    let wide = PAGE.0 as f32 - 2.0 * EDGE;
    let bottom = PAGE.1 as f32 - EDGE;
    let new = || Leaf { words: vec![], pics: vec![], text: vec![] };
    let mut v = vec![new()];
    let mut y = EDGE;
    if !title.trim().is_empty() {
        let (h, t) = found(g, title, 42.0, 700, 54.0, (EDGE, y), wide)?;
        v[0].words.push((letters(g, title, 42.0, 700, 54.0, wide, h)?, EDGE as i32, y as i32));
        v[0].text.extend(t);
        y += h + 36.0;
    }
    for (i, s) in all.iter().enumerate() {
        let tw = wide - DOT - 18.0;
        let (th, _) = found(g, &s.text, 25.0, 600, 34.0, (0.0, 0.0), tw)?;
        let th = (th + 10.0).max(DOT);
        // Duas imagens por folha, a não ser que sejam altas.
        let k = (wide / s.size.0 as f32).min(560.0 / s.size.1 as f32).min(1.25);
        let (w, h) = ((s.size.0 as f32 * k).max(1.0), (s.size.1 as f32 * k).max(1.0));
        if y + th + 16.0 + h > bottom && y > EDGE {
            v.push(new());
            y = EDGE;
        }
        let Some(l) = v.last_mut() else { continue };
        let n = (i + 1).to_string();
        let px = g.offscreen(DOT as u32, DOT as u32, 1.0, |p| {
            p.fill(p.area(), 0.0, Color::WHITE);
            p.circle(DOT / 2.0, DOT / 2.0, DOT / 2.0 - 1.0, rgb(0x4f7be0));
            p.text(&n, p.area(), smooth_base::style(21.0, 650, Color::WHITE, Align::Center));
        })?;
        l.words.push((Image { w: DOT as u32, h: DOT as u32, px }, EDGE as i32, y as i32));
        let at = (EDGE + DOT + 18.0, y + 5.0);
        if !s.text.trim().is_empty() {
            let (h, t) = found(g, &s.text, 25.0, 600, 34.0, at, tw)?;
            l.words.push((letters(g, &s.text, 25.0, 600, 34.0, tw, h)?, at.0 as i32, at.1 as i32));
            l.text.extend(t);
        }
        l.pics.push((s.clone(), EDGE as i32, (y + th + 16.0) as i32, w as u32, h as u32));
        y += th + 16.0 + h + 52.0;
    }
    Ok(v)
}
/// Junta as imagens às folhas. Demora: chamar fora da linha da janela.
pub fn pdf(title: &str, all: Vec<Leaf>, marks: bool) -> std::result::Result<Vec<u8>, String> {
    let bad = || tr!("Uma das imagens não abriu").to_string();
    let mut o = Pdf::new(title);
    for l in all {
        let mut page = Image::new(PAGE.0, PAGE.1, [255; 4]);
        for (i, x, y) in &l.words {
            page.put(i, *x, *y, true);
        }
        for (s, x, y, w, h) in &l.pics {
            let i = drawn(s, marks).ok_or_else(bad)?;
            let (x, y) = (*x, *y);
            // Um fio em volta, para a imagem branca não se perder na folha branca.
            page.put(&Image::new(w + 2, h + 2, [218, 212, 208, 255]), x - 1, y - 1, true);
            page.put(&i.resize(*w, *h).map_err(|_| bad())?, x, y, false);
        }
        let j = page.encode_at(Format::Jpeg, 0.9).map_err(|e| e.message())?;
        if !o.page(&j, (PAGE.0 as f32 * 72.0 / 150.0, PAGE.1 as f32 * 72.0 / 150.0), &l.text) {
            return Err(bad());
        }
    }
    Ok(o.end())
}
/// As imagens com o sinal, numeradas, numa pasta nova.
pub fn images(dir: &std::path::Path, title: &str, all: &[Step], marks: bool) -> std::result::Result<std::path::PathBuf, String> {
    let no = |_| tr!("O Windows não deixou salvar aí").to_string();
    let to = smooth_base::ops::free(dir, title, "");
    std::fs::create_dir(&to).map_err(no)?;
    let wide = all.len().to_string().len().max(2);
    for (i, s) in all.iter().enumerate() {
        std::fs::write(to.join(format!("{:0wide$}.png", i + 1)), shot(s, marks)?).map_err(no)?;
    }
    Ok(to)
}
/// Um título que serve de nome de arquivo.
pub fn name(title: &str) -> String {
    let s: String = title.chars().map(|c| if smooth_base::ops::allowed(c) { c } else { ' ' }).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_matches(['.', ' ']).chars().take(80).collect::<String>();
    if s.is_empty() { tr!("Passos").into() } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::small_step as step;
    /// Uma linha solta (MTA) nascida antes da fila da janela derruba a placa de vídeo quando acaba. No programa a
    /// janela vem sempre primeiro; aqui os testes correm juntos, e por isso todos são de apartamento.
    fn com() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    }
    #[test]
    fn em_base64() {
        assert_eq!([base64(b""), base64(b"a"), base64(b"ab"), base64(b"abc"), base64(&[0xfb, 0xff])], ["", "YQ==", "YWI=", "YWJj", "+/8="]);
    }
    #[test]
    fn o_sinal_no_lugar() {
        let mut i = Image::new(200, 100, [255; 4]);
        let was = i.clone();
        mark(&mut i, (195, 5));
        let p = |i: &Image, x: usize, y: usize| i.px[(y * 200 + x) * 4..][..4].to_vec();
        // Vermelho no anel, quase igual no meio, e nada mexido longe dele.
        let r = radius(200) as usize - 1;
        assert!(p(&i, 195 - r, 5)[0] < 120 && p(&i, 195 - r, 5)[2] > 200);
        assert!(p(&i, 195, 5)[0] > 200 && p(&i, 100, 5) == p(&was, 100, 5));
        assert!(i.px.chunks_exact(4).all(|c| c[3] == 255));
    }
    #[test]
    fn pagina_da_web() {
        com();
        let b = html("A & <B>", &[step("Clique em “<i>”"), Step { at: None, ..step("dois") }], true).unwrap();
        let s = String::from_utf8(b).unwrap();
        assert!(s.contains("<h1>A &amp; &lt;B&gt;</h1>") && s.contains("“&lt;i&gt;”") && !s.contains("<i>"));
        assert_eq!((s.matches("<li>").count(), s.matches("data:image/png;base64,iVBOR").count()), (2, 2));
        // Nada vem de fora.
        assert!(!s.contains("http"));
    }
    /// `STEPS_OUT` diz a pasta: deixa nela o PDF e a página dos passos inventados, para olhar.
    #[test]
    #[ignore]
    fn exporta_para_olhar() {
        use windows::Win32::System::WinRT::*;
        let Some(d) = std::env::var_os("STEPS_OUT") else { return };
        let o = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _q = unsafe { CreateDispatcherQueueController(o) }.unwrap();
        let g = Gfx::new().unwrap();
        let raw = crate::fake::steps(&g).into_iter().filter_map(|n| if let crate::tape::News::Step(s) = n { Some(*s) } else { None }).collect();
        let mut all = crate::book::told(raw);
        all[1].text = "Uma explicação comprida, que não cabe numa linha só: abra o menu do botão direito em cima do nome da conta e espere ele aparecer inteiro.\nO símbolo → e o 日本 também saem.".into();
        let t = "Como trocar a senha da conta do computador do escritório, passo a passo";
        let b = pdf(t, leaves(&g, t, &all).unwrap(), true).unwrap();
        std::fs::write(std::path::Path::new(&d).join("passos.pdf"), b).unwrap();
        std::fs::write(std::path::Path::new(&d).join("passos.html"), html(t, &all, true).unwrap()).unwrap();
    }
    #[test]
    fn nomes_de_arquivo() {
        assert_eq!(name(" Mudar a senha: passo 1/2? "), "Mudar a senha passo 1 2");
        assert_eq!(name("..."), tr!("Passos"));
    }
    #[test]
    fn imagens_numa_pasta_nova() {
        com();
        let d = std::env::temp_dir().join(format!("smooth-steps-teste-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let a = images(&d, "Ata", &[step("um"), step("dois")], true).unwrap();
        let b = images(&d, "Ata", &[step("um")], false).unwrap();
        assert!(a != b && a.join("02.png").exists() && b.join("01.png").exists());
        assert_eq!(Image::load(&a.join("01.png")).unwrap().w, 60);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
