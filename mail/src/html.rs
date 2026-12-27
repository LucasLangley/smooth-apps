//! O texto de uma mensagem em HTML, sem abrir nada da internet: palavras, negritos e links.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Page {
    pub text: String,
    /// De onde até onde, em unidades de UTF-16, e para que endereço.
    pub links: Vec<(usize, usize, String)>,
    pub bold: Vec<(usize, usize)>,
}
fn entity(s: &str) -> Option<char> {
    if let Some(n) = s.strip_prefix('#') {
        let n = n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())?;
        return char::from_u32(n).filter(|c| *c != '\0');
    }
    const ALL: &str = "amp&lt<gt>quot\"apos'nbsp\u{a0}copy©reg®trade™hellip…mdash—ndash–lsquo‘rsquo’ldquo“rdquo”laquo«raquo»bull•middot·euro€pound£yen¥cent¢deg°ordfªordmºaacuteáeacuteéiacuteíoacuteóuacuteúagraveàegraveèigraveìograveòugraveùacircâecircêicircîocircôucircûatildeãotildeõntildeñccedilçumluaaumläoumlöuumlüAacuteÁEacuteÉIacuteÍOacuteÓUacuteÚAgraveÀAcircÂEcircÊOcircÔAtildeÃOtildeÕCcedilÇUumlÜrarr→larr←times×frac12½sup2²sect§iexcl¡iquest¿shy\u{ad}zwnj\u{200c}zwj\u{200d}";
    // Cada nome é seguido da sua letra.
    let mut from = 0;
    while let Some(i) = ALL[from..].find(s).map(|i| i + from) {
        let before = ALL[..i].chars().next_back();
        let after = ALL[i + s.len()..].chars().next()?;
        if !before.is_some_and(|c| c.is_ascii_alphanumeric()) && !after.is_ascii_alphanumeric() && after != ' ' {
            return Some(after);
        }
        from = i + s.len().max(1);
    }
    None
}
pub fn plain(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        o.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.char_indices().take(12).find(|c| c.1 == ';').map(|c| c.0);
        match end.and_then(|e| entity(&rest[1..e]).map(|c| (c, e))) {
            Some((c, e)) => {
                o.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                o.push('&');
                rest = &rest[1..];
            }
        }
    }
    o + rest
}
/// O valor de um atributo, com ou sem aspas.
fn attr(tag: &str, name: &str) -> Option<String> {
    let low = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = low[from..].find(name).map(|i| i + from) {
        from = i + name.len();
        if !low[..i].ends_with(|c: char| c.is_ascii_whitespace() || c == '"' || c == '\'' || c == '/') {
            continue;
        }
        let Some(v) = tag[from..].trim_start().strip_prefix('=') else { continue };
        let v = v.trim_start();
        let v = match v.chars().next() {
            Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or(""),
            _ => v.split(|c: char| c.is_ascii_whitespace() || c == '>').next().unwrap_or(""),
        };
        return Some(plain(v));
    }
    None
}
struct Out {
    page: Page,
    /// Quantas unidades já foram, e se o próximo espaço conta.
    at: usize,
    gap: bool,
    rows: usize,
}
impl Out {
    fn put(&mut self, c: char) {
        self.page.text.push(c);
        self.at += c.len_utf16();
    }
    fn row(&mut self, n: usize) {
        if self.page.text.is_empty() {
            return;
        }
        while self.rows < n {
            // Um espaço no fim da linha não serve para nada.
            self.put('\n');
            self.rows += 1;
        }
        self.gap = false;
    }
    fn say(&mut self, s: &str, pre: bool) {
        for c in s.chars() {
            match c {
                '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}' | '\u{34f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {}
                '\n' if pre => self.row(self.rows + 1),
                c if c.is_whitespace() && !pre => self.gap = !self.page.text.is_empty() && self.rows == 0,
                c if c.is_control() => {}
                c => {
                    if std::mem::take(&mut self.gap) {
                        self.put(' ');
                    }
                    self.rows = 0;
                    self.put(c);
                }
            }
        }
    }
}
pub fn read(html: &str) -> Page {
    // Uma parte escondida que nunca fecha levaria a mensagem inteira: aí mostra tudo.
    let (p, open) = walk(html, true);
    if open && p.text.is_empty() { walk(html, false).0 } else { p }
}
fn walk(html: &str, hiding: bool) -> (Page, bool) {
    let mut o = Out { page: Page::default(), at: 0, gap: false, rows: 0 };
    let mut link: Option<(usize, String)> = None;
    let mut bold: Vec<usize> = vec![];
    // O nome de uma marca escondida, e quantas iguais há dentro dela.
    let mut hide: Option<(String, usize)> = None;
    let (mut pre, mut rest) = (0, html);
    while !rest.is_empty() {
        let i = rest.find('<').unwrap_or(rest.len());
        if hide.is_none() {
            o.say(&plain(&rest[..i]), pre > 0);
        }
        rest = &rest[i..];
        if rest.is_empty() {
            break;
        }
        if rest.starts_with("<!--") {
            rest = rest[4..].find("-->").map_or("", |e| &rest[4 + e + 3..]);
            continue;
        }
        if !rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?')) {
            if hide.is_none() {
                o.say("<", pre > 0);
            }
            rest = &rest[1..];
            continue;
        }
        // Um ">" dentro de aspas não fecha a marca.
        let mut q = None;
        let end = rest.char_indices().find(|(_, c)| {
            match (q, c) {
                (None, '"' | '\'') => q = Some(*c),
                (Some(x), c) if x == *c => q = None,
                (None, '>') => return true,
                _ => {}
            }
            false
        });
        let end = end.map(|e| e.0).or_else(|| rest.find('>')).unwrap_or(rest.len());
        let tag = &rest[1..end];
        rest = rest.get(end + 1..).unwrap_or("");
        let close = tag.starts_with('/');
        let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        let empty = matches!(name.as_str(), "br" | "img" | "hr" | "input" | "meta" | "link" | "col" | "wbr" | "base" | "source") || tag.ends_with('/');
        if hide.as_ref().is_some_and(|h| h.0 == "head") && name == "body" {
            hide = None;
        }
        if let Some(h) = &mut hide {
            if h.0 == name && !empty {
                if close {
                    h.1 -= 1;
                    if h.1 == 0 {
                        hide = None;
                    }
                } else {
                    h.1 += 1;
                }
            }
            continue;
        }
        if !close && matches!(name.as_str(), "script" | "style" | "title") {
            // Aqui dentro nada é marca, até a que fecha.
            let low = rest.to_ascii_lowercase();
            rest = low.find(&format!("</{name}")).and_then(|i| low[i..].find('>').map(|e| &rest[i + e + 1..])).unwrap_or("");
            continue;
        }
        if !close && !empty && hiding {
            let style = attr(tag, "style").unwrap_or_default().to_ascii_lowercase().replace(' ', "");
            let gone = matches!(name.as_str(), "head" | "noscript" | "template" | "svg" | "select" | "object" | "iframe") || ["display:none", "visibility:hidden", "mso-hide:all", "font-size:0;", "font-size:0px", "max-height:0;", "max-height:0px", "opacity:0;"].iter().any(|s| (style.clone() + ";").contains(s));
            if gone {
                hide = Some((name, 1));
                continue;
            }
        }
        match name.as_str() {
            "br" => {
                let n = o.rows + 1;
                o.row(n.min(3));
            }
            "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "table" | "blockquote" | "hr" | "pre" => o.row(2),
            "div" | "tr" | "section" | "article" | "header" | "footer" | "center" | "dt" | "dd" | "li" => o.row(1),
            "td" | "th" => o.gap = o.gap || (!o.page.text.is_empty() && o.rows == 0),
            _ => {}
        }
        match (name.as_str(), close) {
            ("li", false) => o.say("• ", true),
            ("pre", _) => pre = if close { 0 } else { 1 },
            ("a", false) => {
                let u = attr(tag, "href").unwrap_or_default();
                link = Some((o.at + o.gap as usize, u.trim().into()));
            }
            ("a", true) => {
                if let Some((from, u)) = link.take() {
                    if o.at > from && safe(&u) {
                        o.page.links.push((from, o.at, u));
                    }
                }
            }
            ("b" | "strong" | "h1" | "h2" | "h3" | "h4" | "th", false) => bold.push(o.at),
            ("b" | "strong" | "h1" | "h2" | "h3" | "h4" | "th", true) => {
                if let Some(f) = bold.pop().filter(|f| o.at > *f && bold.is_empty()) {
                    o.page.bold.push((f, o.at));
                }
            }
            _ => {}
        }
    }
    let t = o.page.text.trim_end();
    o.page.text.truncate(t.len());
    let most = o.page.text.encode_utf16().count();
    o.page.links.iter_mut().for_each(|l| l.1 = l.1.min(most));
    o.page.bold.iter_mut().for_each(|l| l.1 = l.1.min(most));
    o.page.links.retain(|l| l.0 < l.1);
    o.page.bold.retain(|l| l.0 < l.1);
    (o.page, hide.is_some())
}
pub fn safe(u: &str) -> bool {
    let l = u.to_ascii_lowercase();
    (l.starts_with("https://") || l.starts_with("http://") || l.starts_with("mailto:")) && !u.contains(|c: char| c.is_whitespace() || c.is_control())
}
/// Um texto comum, com os endereços que há nele.
pub fn bare(s: &str) -> Page {
    let mut p = Page { text: s.trim_end().into(), ..Default::default() };
    let mut at = 0;
    let mut from = 0;
    while let Some(i) = ["https://", "http://"].iter().filter_map(|h| s[from..].find(h)).min().map(|i| i + from) {
        at += s[from..i].encode_utf16().count();
        let u: &str = s[i..].split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"')).next().unwrap_or("");
        let u = u.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '\'']);
        let n = u.encode_utf16().count();
        if safe(u) && u.len() > 10 {
            p.links.push((at, at + n, u.into()));
        }
        at += n;
        from = i + u.len().max(1);
    }
    p
}
/// O nome do site de um endereço, para mostrar para onde se vai mesmo.
pub fn host(u: &str) -> String {
    let r = u.split_once("://").map_or(u, |x| x.1);
    r.split(['/', '?', '#', '\\']).next().unwrap_or("").rsplit('@').next().unwrap_or("").to_lowercase()
}
/// Se o texto do link mostra um site, e o link leva a outro.
pub fn lies(shown: &str, u: &str) -> bool {
    let s = shown.trim();
    if s.contains(char::is_whitespace) || !s.contains('.') || s.contains('@') {
        return false;
    }
    let base = |h: &str| {
        let h = h.strip_prefix("www.").unwrap_or(h).to_string();
        h.split(':').next().unwrap_or("").to_string()
    };
    let (a, b) = (base(&host(s)), base(&host(u)));
    let tail = a.rsplit('.').next().unwrap_or("");
    tail.len() >= 2 && tail.chars().all(|c| c.is_alphabetic()) && a != b && !b.ends_with(&format!(".{a}"))
}
/// A mensagem como foi feita, para o navegador, mas presa: sem programas, e sem buscar nada fora se não for pedido.
pub fn cage(html: &str, files: &[crate::mime::File], images: bool) -> String {
    let mut s = html.to_string();
    for f in files.iter().filter(|f| !f.id.is_empty()) {
        s = s.replace(&format!("cid:{}", f.id), &format!("data:{};base64,{}", f.kind, crate::mime::base64(&f.data)));
    }
    // A regra de cima não segura um "vá para outra página"; a marca que faz isso perde o nome.
    let low = s.to_ascii_lowercase();
    let mut o = String::with_capacity(s.len() + 300);
    let mut from = 0;
    for (i, _) in low.match_indices('<') {
        let t = low[i + 1..].trim_start_matches('/');
        if ["meta", "script", "iframe", "base", "object", "embed", "form", "frame", "link"].iter().any(|n| t.starts_with(n)) {
            let cut = i + 1 + (low[i + 1..].len() - t.len());
            o.push_str(&s[from..cut]);
            o.push_str("x-");
            from = cut;
        }
    }
    o.push_str(&s[from..]);
    format!("<!doctype html><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:{}; style-src 'unsafe-inline'; form-action 'none'\"><meta name=\"referrer\" content=\"no-referrer\">{o}", if images { " https:" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cut(p: &Page, a: usize, b: usize) -> String {
        String::from_utf16_lossy(&p.text.encode_utf16().collect::<Vec<_>>()[a..b])
    }
    #[test]
    fn vira_texto() {
        let p = read("<html><head><title>x</title><style>p{a>b}</style></head><body><div style='display:none'>escondido<div>mais</div></div><h1>Ol&aacute;, Ana 📦</h1><p>Seu  pedido\n <b>saiu</b>.<br>Veja <a href=\"https://loja.com/a?b=1&amp;c=2\">aqui</a>.</p><ul><li>Um</li><li>Dois</li></ul><script>if(a<b)alert(1)</script><a href='javascript:x'>nada</a> 5 < 6 &amp; fim &naoexiste;</body>");
        assert_eq!(p.text, "Olá, Ana 📦\n\nSeu pedido saiu.\nVeja aqui.\n\n• Um\n• Dois\n\nnada 5 < 6 & fim &naoexiste;");
        assert_eq!(p.links.len(), 1);
        assert_eq!((cut(&p, p.links[0].0, p.links[0].1).as_str(), p.links[0].2.as_str()), ("aqui", "https://loja.com/a?b=1&c=2"));
        assert_eq!(p.bold.iter().map(|b| cut(&p, b.0, b.1).trim().to_string()).collect::<Vec<_>>(), ["Olá, Ana 📦", "saiu"]);
        assert_eq!((read("<head><meta a><body>oi").text, read("<div style=display:none>oi").text), ("oi".into(), "oi".into()));
        let s = "<p a='>\"é<b><a href=x>🔑</a><!-- <td style=\"display:none\">x</td>&#x1F511;&#0;&#xffffff;<";
        for i in (0..=s.len()).filter(|i| s.is_char_boundary(*i)) {
            read(&s[..i]);
            cage(&s[..i], &[], false);
        }
        assert_eq!((entity("ccedil"), entity("amp"), entity("nbsp"), entity("#233"), entity("cute"), entity("ordf"), entity("ordm")), (Some('ç'), Some('&'), Some('\u{a0}'), Some('é'), None, Some('ª'), Some('º')));
    }
    #[test]
    fn enderecos() {
        let p = bare("🔑 veja https://a.com/x. E (http://b.com)\nfim https://");
        assert_eq!(p.links.iter().map(|l| (cut(&p, l.0, l.1), l.2.clone())).collect::<Vec<_>>(), [("https://a.com/x".to_string(), "https://a.com/x".to_string()), ("http://b.com".into(), "http://b.com".into())]);
        assert!(lies("www.banco.com.br", "https://golpe.com/banco.com.br") && lies("https://banco.com", "https://banco.com@golpe.com"));
        assert!(!lies("banco.com", "https://www.banco.com/x") && !lies("banco.com", "https://login.banco.com") && !lies("Clique aqui", "https://x.com") && !lies("Fim.", "https://x.com"));
    }
    #[test]
    fn preso() {
        let f = crate::mime::File { id: "f1".into(), kind: "image/png".into(), data: vec![1, 2, 3], name: "x".into() };
        let s = cage("<META http-equiv=refresh content='0;url=//x'><img src=\"cid:f1\"></ScRipt><script>1</script><p>é</p>", &[f], false);
        let body = s.split_once("no-referrer\">").unwrap().1;
        assert_eq!(body, "<x-META http-equiv=refresh content='0;url=//x'><img src=\"data:image/png;base64,AQID\"></x-ScRipt><x-script>1</x-script><p>é</p>");
        assert!(s.contains("img-src data:;") && cage("", &[], true).contains("img-src data: https:;"));
    }
}
