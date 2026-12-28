//! O texto de um documento do Word, do Excel ou do PowerPoint. Um agente não abre esses arquivos
//! sem rodar um programa; com o texto ao lado, ele só lê.
use smooth_zip::Archive;
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

/// Um documento feito para crescer sem fim ao abrir para aqui.
const BIG: usize = 64 << 20;
const MOST: usize = 4 << 20;

struct Cup(Vec<u8>);
impl Write for Cup {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.0.len() + b.len() > BIG {
            return Err(smooth_zip::stopped());
        }
        self.0.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
enum Bit<'a> {
    /// O nome e o resto da marca.
    Open(&'a str, &'a str),
    Close(&'a str),
    Text(&'a str),
}
/// Passa por um XML na ordem. O nome vem sem o prefixo: `w:p` é `p`.
fn walk<'a>(mut s: &'a str, mut f: impl FnMut(Bit<'a>)) {
    let bare = |n: &'a str| n.rsplit(':').next().unwrap_or(n);
    while let Some(i) = s.find('<') {
        if i > 0 {
            f(Bit::Text(&s[..i]));
        }
        let Some(n) = s[i..].find('>') else { return };
        let tag = &s[i + 1..i + n];
        s = &s[i + n + 1..];
        if let Some(t) = tag.strip_prefix('/') {
            f(Bit::Close(bare(t.trim())));
        } else if !tag.starts_with(['?', '!']) {
            let whole = tag.strip_suffix('/');
            let t = whole.unwrap_or(tag);
            let (name, rest) = t.split_once(|c: char| c.is_ascii_whitespace()).unwrap_or((t, ""));
            f(Bit::Open(bare(name), rest));
            if whole.is_some() {
                f(Bit::Close(bare(name)));
            }
        }
    }
}
fn attr(rest: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = rest[from..].find(name).map(|i| i + from) {
        from = i + name.len();
        let first = i == 0 || rest.as_bytes()[i - 1].is_ascii_whitespace();
        if let (true, Some(v)) = (first, rest[from..].trim_start().strip_prefix('=')) {
            let v = v.trim_start();
            let q = v.chars().next().filter(|c| ['"', '\''].contains(c))?;
            return v[1..].split(q).next().map(plain);
        }
    }
    None
}
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut s = s;
    while let Some(i) = s.find('&') {
        out += &s[..i];
        s = &s[i..];
        let end = s.find(';').filter(|e| *e < 12);
        let c = end.and_then(|e| match &s[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n => n.strip_prefix("#x").map_or_else(|| n.strip_prefix('#').and_then(|n| n.parse().ok()), |n| u32::from_str_radix(n, 16).ok()).and_then(char::from_u32),
        });
        match (c, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                s = &s[e + 1..];
            }
            _ => {
                out.push('&');
                s = &s[1..];
            }
        }
    }
    out + s
}
/// Parágrafos de Word ou de PowerPoint; numa tabela, uma linha por linha e as células entre tabulações.
fn paragraphs(xml: &str) -> String {
    let (mut out, mut on, mut cells) = (String::new(), false, 0);
    walk(xml, |b| match b {
        Bit::Open("t", _) => on = true,
        Bit::Close("t") => on = false,
        Bit::Text(t) if on => out += &plain(t),
        Bit::Open("tab", r) if r.is_empty() => out.push('\t'),
        Bit::Open("br" | "cr", _) => out.push(if cells > 0 { ' ' } else { '\n' }),
        Bit::Open("tc", _) => cells += 1,
        Bit::Close("tc") => {
            cells -= 1;
            out.truncate(out.trim_end_matches(' ').len());
            out.push('\t');
        }
        Bit::Close("tr") => out.push('\n'),
        Bit::Close("p") => out.push(if cells > 0 { ' ' } else { '\n' }),
        _ => {}
    });
    out
}
/// Um dia do Excel, contado desde o fim de 1899, como 2026-12-28 ou 2026-12-28 14:30.
fn date(v: f64) -> String {
    let secs = (v * 86_400.0).round() as i64;
    let (day, clock) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // De dias corridos para ano, mês e dia, no calendário de sempre.
    let z = day - 25_569 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + (m <= 2) as i64;
    let time = format!("{:02}:{:02}", clock / 3600, clock / 60 % 60);
    if day == 0 { time } else if clock == 0 { format!("{y:04}-{m:02}-{d:02}") } else { format!("{y:04}-{m:02}-{d:02} {time}") }
}
/// Se um formato de número mostra um dia ou uma hora.
fn dated(code: &str) -> bool {
    let (mut quote, mut brace) = (false, false);
    code.chars().any(|c| {
        match c {
            '"' => quote = !quote,
            '[' => brace = true,
            ']' => brace = false,
            _ => return !quote && !brace && matches!(c.to_ascii_lowercase(), 'y' | 'd' | 'h' | 's'),
        }
        false
    })
}
/// "C12" é a terceira coluna.
fn column(cell: &str) -> usize {
    cell.bytes().take_while(u8::is_ascii_alphabetic).fold(0, |n, c| (n * 26 + (c.to_ascii_uppercase() - b'A') as usize + 1).min(20_000))
}
fn sheet(xml: &str, words: &[String], dates: &[bool]) -> String {
    let (mut out, mut col, mut at, mut kind, mut day, mut on, mut v) = (String::new(), 0, 0, String::new(), false, false, String::new());
    let mut n = 0;
    walk(xml, |b| {
        match b {
            _ if out.len() > MOST => {}
            Bit::Open("row", r) => {
                n = attr(r, "r").and_then(|r| r.parse().ok()).unwrap_or(n + 1);
                out += &n.to_string();
                col = 0;
            }
            Bit::Open("c", r) => {
                at = attr(r, "r").map_or(col + 1, |r| column(&r)).max(col + 1);
                kind = attr(r, "t").unwrap_or_default();
                day = attr(r, "s").and_then(|s| s.parse::<usize>().ok()).and_then(|s| dates.get(s)).is_some_and(|d| *d);
                v.clear();
            }
            Bit::Open("v" | "t", _) => on = true,
            Bit::Close("v" | "t") => on = false,
            Bit::Text(t) if on => v += &plain(t),
            Bit::Close("c") if !v.is_empty() => {
                out.extend(std::iter::repeat_n('\t', at - col));
                col = at;
                let s = match kind.as_str() {
                    "s" => v.parse::<usize>().ok().and_then(|i| words.get(i)).cloned().unwrap_or_default(),
                    "b" => if v == "1" { "VERDADEIRO" } else { "FALSO" }.into(),
                    "" | "n" if day => v.parse().map_or(v.clone(), date),
                    _ => v.clone(),
                };
                out += &s.replace(['\n', '\r', '\t'], " ");
            }
            Bit::Close("row") => {
                // Uma linha só com o número não diz nada.
                let from = out.rfind('\n').map_or(0, |i| i + 1);
                if out[from..].contains('\t') { out.push('\n') } else { out.truncate(from) }
            }
            _ => {}
        }
    });
    out
}
/// O texto, ou `None` se não é um desses ou não abre.
pub fn text(p: &Path) -> Option<String> {
    let ext = p.extension()?.to_string_lossy().to_lowercase();
    if !["docx", "docm", "xlsx", "xlsm", "pptx", "pptm"].contains(&ext.as_str()) {
        return None;
    }
    let z = Archive::open(p).ok()?;
    let get = |n: &str| -> Option<String> {
        let mut c = Cup(vec![]);
        z.read(z.items.iter().find(|i| i.name == n)?, &mut c, &mut |_| true).ok()?;
        Some(String::from_utf8_lossy(&c.0).into_owned())
    };
    let mut s = match &ext[..1] {
        "d" => paragraphs(&get("word/document.xml")?),
        "p" => {
            let mut v: Vec<u32> = z.items.iter().filter_map(|i| i.name.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?.parse().ok()).collect();
            v.sort();
            v.iter().filter_map(|n| Some(format!("## Slide {n}\n{}\n", paragraphs(&get(&format!("ppt/slides/slide{n}.xml"))?).trim()))).collect()
        }
        _ => {
            let (mut words, mut on) = (vec![], false);
            walk(&get("xl/sharedStrings.xml").unwrap_or_default(), |b| match b {
                Bit::Open("si", _) => words.push(String::new()),
                Bit::Open("t", _) => on = true,
                Bit::Close("t") => on = false,
                Bit::Text(t) if on => words.last_mut().into_iter().for_each(|w| *w += &plain(t)),
                _ => {}
            });
            let (mut codes, mut dates, mut inside) = (HashMap::new(), vec![], false);
            walk(&get("xl/styles.xml").unwrap_or_default(), |b| match b {
                Bit::Open("numFmt", r) => _ = codes.insert(attr(r, "numFmtId").unwrap_or_default(), dated(&attr(r, "formatCode").unwrap_or_default())),
                Bit::Open("cellXfs", _) => inside = true,
                Bit::Close("cellXfs") => inside = false,
                Bit::Open("xf", r) if inside => {
                    let id = attr(r, "numFmtId").unwrap_or_default();
                    dates.push(codes.get(&id).copied().unwrap_or(matches!(id.parse::<u32>(), Ok(14..=22 | 45..=47))));
                }
                _ => {}
            });
            let mut files = HashMap::new();
            walk(&get("xl/_rels/workbook.xml.rels").unwrap_or_default(), |b| {
                if let Bit::Open("Relationship", r) = b {
                    files.insert(attr(r, "Id").unwrap_or_default(), attr(r, "Target").unwrap_or_default());
                }
            });
            let mut all = vec![];
            walk(&get("xl/workbook.xml")?, |b| {
                if let Bit::Open("sheet", r) = b {
                    all.push((attr(r, "name").unwrap_or_default(), attr(r, "r:id").unwrap_or_default()));
                }
            });
            let mut out = String::from("Cada linha começa com o número dela na planilha; as colunas vêm separadas por tabulação.\n");
            for (name, id) in all {
                let Some(t) = files.get(&id) else { continue };
                let t = t.strip_prefix('/').map_or_else(|| format!("xl/{t}"), String::from);
                let Some(x) = get(&t) else { continue };
                out += &format!("\n## Planilha: {name}\n{}", sheet(&x, &words, &dates));
                if out.len() > MOST {
                    break;
                }
            }
            out
        }
    };
    if s.len() > MOST {
        let n = (0..=MOST).rev().find(|i| s.is_char_boundary(*i)).unwrap_or(0);
        s.truncate(n);
        s += "\n[o resto não coube]\n";
    }
    (!s.trim().is_empty()).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tira_o_texto() {
        let w = r#"<?xml version="1.0"?><w:document><w:p><w:pPr><w:tabs><w:tab w:val="left"/></w:tabs></w:pPr><w:r><w:t xml:space="preserve">Pão &amp; </w:t></w:r><w:r><w:t>bolo&#33;</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/></w:document>"#;
        assert_eq!(paragraphs(w), "Pão & bolo!\na\tb\t\n\n");
        let x = r#"<sheetData><row r="2"><c r="A2" t="s"><v>1</v></c><c r="C2" s="1"><v>46384.5</v></c></row><row r="3"><c r="A3"/></row><row r="4"><c r="B4"><f>1+1</f><v>2</v></c><c r="C4" t="inlineStr"><is><t>x&lt;y</t></is></c></row></sheetData>"#;
        assert_eq!(sheet(x, &["zero".into(), "um\ndois".into()], &[false, true]), "2\tum dois\t\t2026-12-28 12:00\n4\t\t2\tx<y\n");
    }
    #[test]
    fn conta_os_dias() {
        assert_eq!((date(25_569.0), date(45_351.0), date(0.75)), ("1970-01-01".into(), "2024-02-29".into(), "18:00".into()));
        assert!(dated("dd/mm/yyyy") && dated("[$-416]d\\ mmm") && !dated("#,##0.00") && !dated("\"dias\" 0") && !dated("[Red]0%"));
        assert_eq!((column("C12"), column("AA1")), (3, 27));
        assert_eq!(attr(r#"xr:uid="1" r="A1" s="2""#, "r").as_deref(), Some("A1"));
        assert_eq!(plain("a & b &amp;lt; &nada;"), "a & b &lt; &nada;");
        assert!(text(Path::new("C:\\nada.xlsx")).is_none() && text(Path::new("foto.png")).is_none());
    }
}
