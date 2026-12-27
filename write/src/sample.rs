//! O documento inventado das fotos, e figuras feitas de conta para ele e para os testes.
use crate::model::*;
use std::sync::Arc;

pub fn png(w: u32, h: u32, at: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let raw: Vec<u8> = (0..h).flat_map(|y| std::iter::once(0).chain((0..w).flat_map(|x| at(x, y)).collect::<Vec<_>>())).collect();
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), v| ((a + *v as u32) % 65521, (b + a + *v as u32) % 65521));
    let mut z = vec![0x78, 0x9c];
    z.extend(smooth_zip::deflate::deflate(&raw, 0, true));
    z.extend((b << 16 | a).to_be_bytes());
    let mut o = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut part = |kind: &[u8], d: &[u8]| {
        o.extend((d.len() as u32).to_be_bytes());
        let all = [kind, d].concat();
        o.extend(&all);
        o.extend(crate::pack::crc(&all).to_be_bytes());
    };
    part(b"IHDR", &[&w.to_be_bytes()[..], &h.to_be_bytes()[..], &[8, 2, 0, 0, 0]].concat());
    part(b"IDAT", &z);
    part(b"IEND", &[]);
    o
}
#[cfg(test)]
pub fn dot(w: u32, h: u32) -> Vec<u8> {
    png(w, h, |x, y| [x as u8, y as u8, 90])
}

pub fn text() -> Text {
    let mut t = Text::default();
    let base = t.base.clone();
    let with = |f: &dyn Fn(&mut Face)| {
        let mut q = (*base).clone();
        f(&mut q);
        Arc::new(q)
    };
    let head = |h: u8| Arc::new(crate::docx::heading(&base, h));
    let v = std::cell::RefCell::new(vec![]);
    let add = |fmt: Fmt, parts: &[(&str, &Arc<Face>)]| {
        let mut p = Para::new(base.clone(), fmt);
        parts.iter().for_each(|(s, f)| p.push(s, f));
        v.borrow_mut().push(p);
    };
    let body = Fmt::new();
    let title = |h: u8| Fmt { head: h, before: if h == 1 { 0 } else { 240 }, ..body };
    let list = |mark: Mark, level: u8| Fmt { list: Some(List { mark, level, close: false, start: None }), pad: STEP * (level as i32 + 1), first: -360, after: 40, ..body };
    let (bold, ital) = (with(&|f| f.bold = true), with(&|f| f.italic = true));
    let pen = with(&|f| f.mark = Some(0xffff00));
    let red = with(&|f| (f.color, f.bold) = (Some(0xc00000), true));
    let link = with(&|f| (f.link, f.color, f.under) = (Some("https://exemplo.com/horta".into()), Some(crate::LINK), true));
    let gone = with(&|f| f.strike = true);
    add(title(1), &[("Horta do bairro", &head(1))]);
    add(Fmt { side: Side::Both, ..body }, &[("Este plano reúne o que foi combinado na última reunião: ", &base), ("quem cuida de quê", &bold), (", quando plantar e quanto custa. O terreno tem ", &base), ("120 m²", &pen), (", recebe sol pela manhã e fica a duas quadras da praça. Tudo aqui ainda pode mudar, e as sugestões são bem-vindas ", &base), ("até sexta-feira", &ital), (".", &base)]);
    add(title(2), &[("O que plantar primeiro", &head(2))]);
    add(list(Mark::Dot, 0), &[("Alface, rúcula e cheiro-verde, que crescem depressa", &base)]);
    add(list(Mark::Dot, 0), &[("Tomate-cereja, com apoio de bambu", &base)]);
    add(list(Mark::Dot, 1), &[("Regar cedo, sem molhar as folhas", &base)]);
    add(Fmt { after: 160, ..list(Mark::Dot, 0) }, &[("Abóbora, no canto que já tem sombra ", &base), ("e milho", &gone)]);
    v.borrow_mut().push(picture(&base));
    add(Fmt { side: Side::Center, ..body }, &[("Os canteiros vistos de cima, com a água no meio", &ital)]);
    add(title(2), &[("Próximos passos", &head(2))]);
    add(list(Mark::Num, 0), &[("Medir o terreno e marcar os canteiros", &base)]);
    add(list(Mark::Num, 0), &[("Pedir a terra e o adubo ", &base), ("antes do dia 12", &red)]);
    add(list(Mark::Low, 1), &[("três orçamentos", &base)]);
    add(list(Mark::Low, 1), &[("entrega no portão de trás", &base)]);
    add(list(Mark::Num, 0), &[("Plantar as primeiras mudas", &base)]);
    add(title(3), &[("Contato", &head(3))]);
    add(body, &[("Dúvidas e a lista de voluntários ficam em ", &base), ("exemplo.com/horta", &link), (".", &base)]);
    t.paras = v.into_inner().into_iter().map(Arc::new).collect();
    t
}
fn picture(base: &Face) -> Para {
    let data = png(560, 220, |x, y| {
        let (cx, cy) = (x as f32 - 280.0, y as f32 - 110.0);
        if cx * cx / 1600.0 + cy * cy / 900.0 < 1.0 {
            return [0x5a, 0xa9, 0xd6];
        }
        let (a, b) = (x % 112, y % 74);
        if a < 14 || b < 14 {
            return [0xc9, 0xa8, 0x7a];
        }
        let k = ((x / 112 + y / 74) % 3) as u8;
        let leaf = ((x * 7 + y * 13) % 23) as u8;
        [0x3c + k * 30 + leaf / 2, 0x86 + k * 16 + leaf, 0x3a + k * 12]
    });
    let mut p = Para::new(Arc::new(base.clone()), Fmt { side: Side::Center, after: 60, ..Fmt::new() });
    p.push_pic(Arc::new(Pic { data: Arc::new(data), jpeg: false, w: 6300, h: 2475, alt: "Canteiros verdes em volta de um lago".into() }), base);
    p
}
/// Muitas páginas, para ver se tudo continua leve.
pub fn long(pages: usize) -> Text {
    let mut t = Text::default();
    let base = t.base.clone();
    let words = ["manhã", "terreno", "água", "folha", "semente", "canteiro", "sombra", "vizinho", "colheita", "chuva", "terra", "caminho", "quando", "depois", "porque", "sempre", "perto", "de", "a", "o", "e", "com"];
    let mut n = 7usize;
    for i in 0..pages * 7 {
        let mut p = Para::new(base.clone(), if i % 21 == 0 { Fmt { head: 2, ..Fmt::new() } } else { Fmt::new() });
        let f = if i % 21 == 0 { Arc::new(crate::docx::heading(&base, 2)) } else { base.clone() };
        let mut s = String::new();
        for _ in 0..if i % 21 == 0 { 4 } else { 75 } {
            n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            s.push_str(words[(n >> 33) % words.len()]);
            s.push(' ');
        }
        p.push(s.trim_end(), &f);
        t.paras.push(Arc::new(p));
    }
    t.paras.remove(0);
    t
}
