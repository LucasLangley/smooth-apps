//! O formato das mensagens: cabeçalhos, partes, letras de outras épocas, e a montagem de uma nova.
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::{MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime};

const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub fn base64(b: &[u8]) -> String {
    let mut o = String::with_capacity(b.len() * 4 / 3 + 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            o.push(if i <= c.len() { ABC[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    o
}
pub fn unbase64(b: &[u8]) -> Vec<u8> {
    let (mut o, mut n, mut have) = (Vec::with_capacity(b.len() * 3 / 4), 0u32, 0);
    for c in b {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        n = n << 6 | v as u32;
        have += 6;
        if have >= 8 {
            have -= 8;
            o.push((n >> have) as u8);
        }
    }
    o
}
/// Quoted-printable; nos cabeçalhos, o sublinhado é um espaço.
fn unquote(b: &[u8], head: bool) -> Vec<u8> {
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let (mut o, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        match b[i] {
            b'=' => match (b.get(i + 1).copied().and_then(hex), b.get(i + 2).copied().and_then(hex)) {
                (Some(x), Some(y)) => {
                    o.push(x << 4 | y);
                    i += 2;
                }
                _ => {
                    // Um "=" no fim da linha junta com a de baixo.
                    let mut j = i + 1;
                    while matches!(b.get(j), Some(b' ' | b'\t' | b'\r')) {
                        j += 1;
                    }
                    if b.get(j) == Some(&b'\n') { i = j } else { o.push(b'=') }
                }
            },
            b'_' if head => o.push(b' '),
            c => o.push(c),
        }
        i += 1;
    }
    o
}
fn requote(s: &str) -> String {
    let mut o = String::new();
    for l in s.replace("\r\n", "\n").split('\n') {
        let mut n = 0;
        let b = l.as_bytes();
        for (i, c) in b.iter().enumerate() {
            let end = i + 1 == b.len();
            let t = if (33..=126).contains(c) && *c != b'=' || matches!(c, b' ' | b'\t') && !end { (*c as char).to_string() } else { format!("={c:02X}") };
            if n + t.len() > 75 {
                o.push_str("=\r\n");
                n = 0;
            }
            n += t.len();
            o.push_str(&t);
        }
        o.push_str("\r\n");
    }
    o
}
/// Bytes em letras, pela página de códigos que a mensagem diz usar.
pub fn letters(b: &[u8], set: &str) -> String {
    let set = set.trim().trim_matches('"').to_lowercase();
    let page = match set.as_str() {
        "utf-8" | "utf8" | "us-ascii" | "ascii" | "" => match std::str::from_utf8(b) {
            Ok(s) => return s.into(),
            Err(_) if set.starts_with("utf") => return String::from_utf8_lossy(b).into_owned(),
            Err(_) => 1252,
        },
        "iso-8859-1" | "latin1" | "iso-8859-15" | "cp1252" => 1252,
        "utf-16" | "utf-16le" => return String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        "gb2312" | "gbk" | "x-gbk" => 936,
        "gb18030" => 54936,
        "big5" => 950,
        "shift_jis" | "shift-jis" | "sjis" => 932,
        "euc-jp" => 20932,
        "iso-2022-jp" => 50220,
        "euc-kr" | "ks_c_5601-1987" => 949,
        "koi8-r" => 20866,
        "koi8-u" => 21866,
        s => {
            let n = |p: &str| s.strip_prefix(p).and_then(|n| n.parse::<u32>().ok());
            n("windows-").or(n("cp")).or(n("iso-8859-").filter(|n| *n < 16).map(|n| 28590 + n)).unwrap_or(1252)
        }
    };
    if b.is_empty() {
        return String::new();
    }
    unsafe {
        let n = MultiByteToWideChar(page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, None);
        if n <= 0 {
            return String::from_utf8_lossy(b).into_owned();
        }
        let mut u = vec![0; n as usize];
        MultiByteToWideChar(page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut u));
        String::from_utf16_lossy(&u)
    }
}
/// "=?UTF-8?Q?Ol=C3=A1?=" → "Olá". Pedaços vizinhos se juntam antes, porque uma letra pode estar cortada entre eles.
pub fn words(s: &str) -> String {
    let mut o = String::new();
    let mut held: Option<(String, Vec<u8>)> = None;
    let mut rest = s;
    let next = |s: &str| -> Option<(usize, usize, String, Vec<u8>)> {
        let mut from = 0;
        while let Some(i) = s[from..].find("=?").map(|i| i + from) {
            let mut p = s[i + 2..].splitn(3, '?');
            if let (Some(set), Some(how), Some(t)) = (p.next(), p.next(), p.next()) {
                if let (Some(end), true) = (t.find("?="), how.len() == 1 && !set.contains(char::is_whitespace)) {
                    let b = match how {
                        "B" | "b" => unbase64(t[..end].as_bytes()),
                        "Q" | "q" => unquote(t[..end].as_bytes(), true),
                        _ => return None,
                    };
                    let stop = i + 2 + set.len() + 1 + how.len() + 1 + end + 2;
                    return Some((i, stop, set.split('*').next().unwrap_or("").to_lowercase(), b));
                }
            }
            from = i + 2;
        }
        None
    };
    while let Some((a, b, set, bytes)) = next(rest) {
        let gap = &rest[..a];
        let near = held.is_some() && gap.trim().is_empty();
        match &mut held {
            Some(h) if near && h.0 == set => h.1.extend(bytes),
            _ => {
                if let Some(h) = held.take() {
                    o.push_str(&letters(&h.1, &h.0));
                }
                if !near {
                    o.push_str(gap);
                }
                held = Some((set, bytes));
            }
        }
        rest = &rest[b..];
    }
    if let Some(h) = held {
        o.push_str(&letters(&h.1, &h.0));
    }
    (o + rest).chars().filter(|c| !c.is_control()).collect()
}
/// Os cabeçalhos, já com as linhas dobradas juntas, e onde começa o corpo.
pub fn heads(b: &[u8]) -> (Vec<(String, String)>, &[u8]) {
    let mut all: Vec<(String, String)> = vec![];
    let mut rest = b;
    while !rest.is_empty() {
        let n = rest.iter().position(|c| *c == b'\n').map_or(rest.len(), |i| i + 1);
        let l = &rest[..n];
        rest = &rest[n..];
        let l = letters(l.strip_suffix(b"\n").map_or(l, |l| l.strip_suffix(b"\r").unwrap_or(l)), "");
        if l.is_empty() {
            break;
        }
        if l.starts_with([' ', '\t']) {
            if let Some(h) = all.last_mut() {
                h.1.push(' ');
                h.1.push_str(l.trim());
            }
        } else if let Some((k, v)) = l.split_once(':') {
            all.push((k.trim().to_lowercase(), v.trim().into()));
        }
    }
    (all, rest)
}
pub fn head<'a>(all: &'a [(String, String)], k: &str) -> &'a str {
    all.iter().find(|h| h.0 == k).map_or("", |h| h.1.as_str())
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Who {
    pub name: String,
    pub mail: String,
}
impl Who {
    pub fn short(&self) -> &str {
        if self.name.is_empty() { &self.mail } else { &self.name }
    }
    pub fn full(&self) -> String {
        if self.name.is_empty() { self.mail.clone() } else { format!("{} <{}>", self.name, self.mail) }
    }
}
/// `"Silva, Ana" <ana@x>, b@y (Beto)`: vírgulas dentro de aspas não separam.
pub fn people(s: &str) -> Vec<Who> {
    let (mut all, mut cell, mut quoted, mut deep, mut esc, mut angle) = (vec![], String::new(), false, 0, false, false);
    let mut done = |cell: &mut String| {
        let t = std::mem::take(cell);
        let t = t.trim();
        let (name, mail) = match (t.rfind('<'), t.rfind('>')) {
            (Some(a), Some(b)) if a < b => (t[..a].trim().to_string(), t[a + 1..b].trim().to_string()),
            _ => {
                let bare = t.split('(').next().unwrap_or("").trim().to_string();
                (t.split_once('(').map_or(String::new(), |x| x.1.trim_end_matches(')').to_string()), bare)
            }
        };
        let name = words(name.trim().trim_matches('"').replace("\\\"", "\"").replace("\\\\", "\\").trim());
        if mail.contains('@') {
            // Um nome que é um endereço, e outro, está fingindo ser alguém.
            let lie = name.contains('@') && !name.eq_ignore_ascii_case(&mail);
            all.push(Who { name: if lie || name.eq_ignore_ascii_case(&mail) { String::new() } else { name }, mail });
        }
    };
    for c in s.chars() {
        let was = std::mem::take(&mut esc);
        match c {
            '\\' if quoted && !was => esc = true,
            '"' if !was => quoted = !quoted,
            '(' if !quoted => deep += 1,
            ')' if !quoted && deep > 0 => deep -= 1,
            '<' if !quoted => angle = true,
            '>' if !quoted => angle = false,
            ',' | ';' if !quoted && deep == 0 && !angle => {
                done(&mut cell);
                continue;
            }
            // "Turma: a@x, b@y;"
            ':' if !quoted && deep == 0 && !angle => {
                cell.clear();
                continue;
            }
            _ => {}
        }
        cell.push(c);
    }
    done(&mut cell);
    all
}
/// "Sat, 26 Dec 2026 14:05:09 -0300" → segundos desde 1970. Zero se não se entende.
pub fn date(s: &str) -> i64 {
    let s = s.split('(').next().unwrap_or("");
    let w: Vec<&str> = s.split_whitespace().map(|w| w.trim_end_matches(',')).collect();
    let Some(m) = w.iter().position(|w| w.len() >= 3 && MONTHS.iter().any(|m| w.get(..3).is_some_and(|x| m.eq_ignore_ascii_case(x)))) else { return 0 };
    let mon = MONTHS.iter().position(|x| w[m].get(..3).is_some_and(|w| x.eq_ignore_ascii_case(w))).unwrap_or(0) as i64 + 1;
    let num = |i: Option<usize>| i.and_then(|i| w.get(i)).and_then(|w| w.parse::<i64>().ok());
    let (Some(day), Some(mut year)) = (num(m.checked_sub(1)), num(Some(m + 1))) else { return 0 };
    if year < 100 {
        year += if year < 50 { 2000 } else { 1900 };
    }
    if !(1..=31).contains(&day) || !(1970..=9999).contains(&year) {
        return 0;
    }
    let mut t = w.get(m + 2).unwrap_or(&"").split(':').map(|x| x.parse::<i64>().unwrap_or(0).clamp(0, 60));
    let clock = t.next().unwrap_or(0) * 3600 + t.next().unwrap_or(0) * 60 + t.next().unwrap_or(0);
    let zone = match w.get(m + 3).copied().unwrap_or("+0000") {
        z if z.starts_with(['+', '-']) && z.len() == 5 => z[1..].parse::<i64>().map_or(0, |n| (n / 100 * 3600 + n % 100 * 60) * if z.starts_with('-') { -1 } else { 1 }),
        "EST" | "CDT" => -5 * 3600,
        "EDT" => -4 * 3600,
        "CST" | "MDT" => -6 * 3600,
        "MST" | "PDT" => -7 * 3600,
        "PST" => -8 * 3600,
        _ => 0,
    };
    days(year, mon, day) * 86400 + clock - zone
}
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/// Dias desde 1º de janeiro de 1970.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}
fn filetime(t: i64) -> FILETIME {
    let n = ((t.max(0) + 11_644_473_600) * 10_000_000) as u64;
    FILETIME { dwLowDateTime: n as u32, dwHighDateTime: (n >> 32) as u32 }
}
/// O dia e a hora daqui, e quanto isso está adiantado do horário mundial.
pub fn local(t: i64) -> (SYSTEMTIME, i64) {
    let (mut u, mut l, mut f) = (SYSTEMTIME::default(), SYSTEMTIME::default(), FILETIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&filetime(t), &mut u);
        if SystemTimeToTzSpecificLocalTime(None, &u, &mut l).is_err() {
            l = u;
        }
        let _ = SystemTimeToFileTime(&l, &mut f);
    }
    let n = ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as i64 / 10_000_000 - 11_644_473_600;
    (l, n - t.max(0))
}
pub fn stamp(t: i64) -> String {
    let (l, off) = local(t);
    let w = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][l.wDayOfWeek as usize % 7];
    let o = off.abs() / 60;
    format!("{w}, {} {} {} {:02}:{:02}:{:02} {}{:02}{:02}", l.wDay, MONTHS[(l.wMonth as usize).clamp(1, 12) - 1], l.wYear, l.wHour, l.wMinute, l.wSecond, if off < 0 { '-' } else { '+' }, o / 60, o % 60)
}

/// `text/html; charset="utf-8"; name*=UTF-8''a%20b` → o tipo e os seus dados.
fn kind(s: &str) -> (String, Vec<(String, String)>) {
    let mut parts = vec![String::new()];
    let (mut quoted, mut esc) = (false, false);
    for c in s.chars() {
        let was = std::mem::take(&mut esc);
        match c {
            '\\' if quoted && !was => {
                esc = true;
                continue;
            }
            '"' if !was => {
                quoted = !quoted;
                continue;
            }
            ';' if !quoted => parts.push(String::new()),
            c => parts.last_mut().unwrap().push(c),
        }
    }
    let main = parts.remove(0).trim().to_lowercase();
    // Um nome comprido vem em pedaços, name*0, name*1…, e pode dizer a página de códigos.
    let mut raw: Vec<(String, u32, bool, String)> = vec![];
    for p in parts {
        let Some((k, v)) = p.split_once('=') else { continue };
        let k = k.trim().to_lowercase();
        let (k, coded) = k.strip_suffix('*').map_or((k.as_str(), false), |k| (k, true));
        let (k, n) = k.split_once('*').map_or((k, 0), |(k, n)| (k, n.parse().unwrap_or(0)));
        raw.push((k.into(), n, coded, v.trim().into()));
    }
    // O mesmo dado dos dois jeitos: vale o que diz a página de códigos.
    raw.sort_by(|a, b| (&a.0, a.1, !a.2).cmp(&(&b.0, b.1, !b.2)));
    raw.dedup_by(|b, a| (&a.0, a.1) == (&b.0, b.1));
    let mut all: Vec<(String, String)> = vec![];
    for g in raw.chunk_by(|a, b| a.0 == b.0) {
        let mut set = String::new();
        let mut b = vec![];
        let any = g.iter().any(|p| p.2);
        for (i, p) in g.iter().enumerate() {
            let mut v = p.3.as_str();
            if p.2 {
                if i == 0 {
                    let mut x = v.splitn(3, '\'');
                    if let (Some(s), Some(_), Some(t)) = (x.next(), x.next(), x.next()) {
                        (set, v) = (s.into(), t);
                    }
                }
                b.extend(unquote(v.replace('=', "=3D").replace('%', "=").as_bytes(), false));
            } else {
                b.extend(v.as_bytes());
            }
        }
        let v = letters(&b, &set);
        all.push((g[0].0.clone(), if any { v } else { words(&v) }));
    }
    (main, all)
}
fn get<'a>(v: &'a [(String, String)], k: &str) -> &'a str {
    head(v, k)
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct File {
    pub name: String,
    pub kind: String,
    /// O nome pelo qual o texto em HTML chama esta imagem.
    pub id: String,
    pub data: Vec<u8>,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Letter {
    pub from: Who,
    pub to: Vec<Who>,
    pub cc: Vec<Who>,
    pub back: Vec<Who>,
    pub subject: String,
    pub at: i64,
    pub id: String,
    pub refs: String,
    pub text: String,
    pub html: String,
    pub files: Vec<File>,
    /// Só com os cabeçalhos à mão: se parece ter anexos.
    pub clip: bool,
}
/// Um nome que pode virar arquivo: sem caminho, sem letras proibidas, sem disfarces.
pub fn tidy(s: &str) -> String {
    let s: String = s.rsplit(['/', '\\']).next().unwrap_or("").chars().filter(|c| !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).collect();
    let s = s.trim().trim_end_matches(['.', ' ']);
    let stem = s.split('.').next().unwrap_or("").to_uppercase();
    let dos = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT"));
    let s = if dos { format!("_{s}") } else { s.into() };
    if s.chars().count() > 120 {
        let ext = s.rsplit_once('.').map(|x| x.1).filter(|e| e.chars().count() < 12).map(|e| format!(".{e}")).unwrap_or_default();
        return s.chars().take(100).collect::<String>() + &ext;
    }
    s
}
impl Letter {
    pub fn heads(b: &[u8]) -> Letter {
        let (h, _) = heads(b);
        let list = |k: &str| people(&h.iter().filter(|x| x.0 == k).map(|x| x.1.as_str()).collect::<Vec<_>>().join(","));
        let one = |k: &str| head(&h, k).to_string();
        Letter { from: list("from").into_iter().next().unwrap_or_default(), to: list("to"), cc: list("cc"), back: list("reply-to"), subject: words(head(&h, "subject")), at: date(head(&h, "date")), id: one("message-id"), refs: one("references"), clip: kind(head(&h, "content-type")).0 == "multipart/mixed", ..Default::default() }
    }
    pub fn read(b: &[u8]) -> Letter {
        let mut l = Letter::heads(b);
        l.part(b, 0, false);
        l.clip = l.files.iter().any(|f| f.id.is_empty());
        l
    }
    fn part(&mut self, b: &[u8], deep: usize, digest: bool) {
        let (h, body) = heads(b);
        let (mut main, p) = kind(head(&h, "content-type"));
        if main.is_empty() {
            main = if digest { "message/rfc822" } else { "text/plain" }.into();
        }
        if main.starts_with("multipart/") && deep < 20 {
            let by = get(&p, "boundary").trim_end();
            if by.is_empty() {
                return;
            }
            let all = split(body, by.as_bytes());
            if main == "multipart/alternative" {
                // As mesmas palavras em formatos diferentes: cada formato no seu lugar, uma vez.
                let (t, w) = (self.text.clone(), self.html.clone());
                for q in all {
                    let mut o = Letter::default();
                    o.part(q, deep + 1, false);
                    if !o.text.is_empty() {
                        self.text = join(&t, &o.text);
                    }
                    if !o.html.is_empty() {
                        self.html = w.clone() + &o.html;
                    }
                    self.files.extend(o.files);
                }
                return;
            }
            for q in all {
                self.part(q, deep + 1, main == "multipart/digest");
            }
            return;
        }
        let how = head(&h, "content-transfer-encoding").to_lowercase();
        let data = match how.trim() {
            "base64" => unbase64(body),
            "quoted-printable" => unquote(body, false),
            _ => body.to_vec(),
        };
        let (place, q) = kind(head(&h, "content-disposition"));
        let name = [get(&q, "filename"), get(&p, "name")].into_iter().find(|s| !s.is_empty()).unwrap_or("");
        let words = main == "text/plain" || main == "text/html";
        if words && place != "attachment" && (name.is_empty() || place == "inline" && deep < 2) {
            let s = letters(&data, get(&p, "charset")).replace("\r\n", "\n");
            if main == "text/html" { self.html.push_str(&s) } else { self.text = join(&self.text, &s) }
            return;
        }
        let id = head(&h, "content-id").trim().trim_start_matches('<').trim_end_matches('>').to_string();
        let mut name = tidy(name);
        if name.is_empty() {
            let ext = match main.as_str() {
                "message/rfc822" => "eml",
                "text/calendar" => "ics",
                "application/pdf" => "pdf",
                "image/jpeg" => "jpg",
                m if m.starts_with("image/") => m[6..].split('+').next().unwrap_or("img"),
                _ => "bin",
            };
            name = tidy(&format!("{}.{ext}", smooth_base::tr!("anexo")));
        }
        // Uma imagem no meio do texto não é anexo; outra coisa com número de imagem é.
        let id = if main.starts_with("image/") && place != "attachment" { id } else { String::new() };
        self.files.push(File { name, kind: main, id, data });
    }
}
fn join(a: &str, b: &str) -> String {
    if a.trim().is_empty() { b.into() } else { format!("{}\n\n{b}", a.trim_end()) }
}
/// As partes entre as linhas que separam.
fn split<'a>(b: &'a [u8], by: &[u8]) -> Vec<&'a [u8]> {
    let (mut all, mut from, mut at) = (vec![], None, 0);
    while at < b.len() {
        let n = b[at..].iter().position(|c| *c == b'\n').map_or(b.len(), |i| at + i + 1);
        let l = &b[at..n];
        if let Some(rest) = l.strip_prefix(b"--").and_then(|l| l.strip_prefix(by)) {
            let end = rest.starts_with(b"--");
            if end || rest.iter().all(|c| c.is_ascii_whitespace()) {
                if let Some(f) = from {
                    // A quebra antes da linha que separa é dela, não do texto.
                    let mut e = at;
                    e -= (e > f && b[e - 1] == b'\n') as usize;
                    e -= (e > f && b[e - 1] == b'\r') as usize;
                    all.push(&b[f..e]);
                }
                from = Some(n);
                if end {
                    return all;
                }
            }
        }
        at = n;
    }
    if let Some(f) = from.filter(|f| *f < b.len()) {
        all.push(&b[f..]);
    }
    all
}

/// Letras de fora do ASCII num cabeçalho, em pedaços que não cortam uma letra.
fn code(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if s.is_ascii() && !s.contains("=?") && s.len() < 900 {
        return s;
    }
    let (mut o, mut p) = (vec![], String::new());
    for c in s.chars() {
        if p.len() + c.len_utf8() > 42 {
            o.push(std::mem::take(&mut p));
        }
        p.push(c);
    }
    o.push(p);
    o.iter().map(|p| format!("=?UTF-8?B?{}?=", base64(p.as_bytes()))).collect::<Vec<_>>().join("\r\n ")
}
fn person(w: &Who) -> String {
    let name = w.name.trim();
    if name.is_empty() {
        return w.mail.clone();
    }
    let c = code(name);
    if c.starts_with("=?") { format!("{c} <{}>", w.mail) } else { format!("\"{}\" <{}>", c.replace('\\', "\\\\").replace('"', "\\\""), w.mail) }
}
#[derive(Clone, Debug, Default)]
pub struct Draft {
    pub from: Who,
    pub to: Vec<Who>,
    pub cc: Vec<Who>,
    pub subject: String,
    pub text: String,
    /// A mensagem que se responde, e as de antes dela.
    pub reply: String,
    pub refs: String,
    pub files: Vec<File>,
}
fn ids(s: &str) -> String {
    s.split_whitespace().filter(|w| w.starts_with('<') && w.ends_with('>') && w.is_ascii()).collect::<Vec<_>>().join("\r\n ")
}
impl Draft {
    /// A mensagem pronta para enviar. Quem está em cópia oculta não aparece nela.
    pub fn write(&self, at: i64, id: &str) -> Vec<u8> {
        let list = |v: &[Who]| v.iter().map(person).collect::<Vec<_>>().join(",\r\n ");
        let host = self.from.mail.rsplit('@').next().unwrap_or("localhost");
        let mut o = format!("Date: {}\r\nFrom: {}\r\n", stamp(at), person(&self.from));
        for (k, v) in [("To", &self.to), ("Cc", &self.cc)] {
            if !v.is_empty() {
                o += &format!("{k}: {}\r\n", list(v));
            }
        }
        o += &format!("Subject: {}\r\nMessage-ID: <{id}@{host}>\r\nMIME-Version: 1.0\r\n", code(&self.subject));
        if !ids(&self.reply).is_empty() {
            o += &format!("In-Reply-To: {}\r\nReferences: {}\r\n", ids(&self.reply), ids(&format!("{} {}", self.refs, self.reply)));
        }
        let text = format!("Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n{}", requote(&self.text));
        if self.files.is_empty() {
            return (o + &text).into_bytes();
        }
        let by = format!("=_{id}");
        o += &format!("Content-Type: multipart/mixed; boundary=\"{by}\"\r\n\r\n--{by}\r\n{text}");
        for f in &self.files {
            let name = tidy(&f.name);
            // O nome vai dos dois jeitos: o moderno e o que os programas antigos leem.
            let coded: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
            let plain: String = name.chars().map(|c| if c.is_ascii() && c != '"' && c != '\\' { c } else { '_' }).collect();
            o += &format!("--{by}\r\nContent-Type: {}; name=\"{plain}\"\r\nContent-Disposition: attachment; filename=\"{plain}\"; filename*=UTF-8''{coded}\r\nContent-Transfer-Encoding: base64\r\n\r\n", f.kind);
            let b = base64(&f.data);
            for l in b.as_bytes().chunks(76) {
                o += std::str::from_utf8(l).unwrap_or("");
                o += "\r\n";
            }
        }
        (o + &format!("--{by}--\r\n")).into_bytes()
    }
}
pub fn sort(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "pdf" => "application/pdf",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "txt" | "log" | "md" => "text/plain",
        "csv" => "text/csv",
        "zip" => "application/zip",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "ics" => "text/calendar",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn letras() {
        for (a, b) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg==")] {
            assert_eq!((base64(a.as_bytes()).as_str(), unbase64(b.as_bytes())), (b, a.as_bytes().to_vec()));
        }
        assert_eq!(words("=?UTF-8?Q?Ol=C3=A1,_tudo?= bem =?iso-8859-1?q?caf=E9?="), "Olá, tudo bem café");
        // Uma letra cortada entre dois pedaços, e o espaço entre eles some.
        assert_eq!(words("=?utf-8?B?w6E=?= =?utf-8?Q?=C3?=\t=?utf-8?Q?=A9?="), "áé");
        assert_eq!(words("=?utf-8?X?a?= =? =?a?"), "=?utf-8?X?a?= =? =?a?");
        assert_eq!(letters(&[0x82, 0xa0], "Shift_JIS"), "あ");
        assert_eq!(letters(b"caf\xe9", ""), "café");
        assert_eq!(unquote(b"a=\r\nb=3D=C3=A9 =zz", false), "ab=é =zz".as_bytes());
        for s in ["Olá = mundo\n.ponto\nfim ", &"ação ".repeat(60)] {
            let q = requote(s);
            assert!(q.lines().all(|l| l.len() <= 76) && q.is_ascii());
            assert_eq!(letters(&unquote(q.as_bytes(), false), "utf-8").replace("\r\n", "\n"), format!("{s}\n"));
        }
    }
    #[test]
    fn gente_e_datas() {
        let p = people(r#""Silva, Ana" <ana@x.com>, b@y.com (Beto), =?UTF-8?Q?Jos=C3=A9?= <j@z.com>, Turma: c@w.com;, "banco@seguro.com" <mau@x.com>"#);
        let p: Vec<_> = p.iter().map(|w| (w.name.as_str(), w.mail.as_str())).collect();
        assert_eq!(p, [("Silva, Ana", "ana@x.com"), ("Beto", "b@y.com"), ("José", "j@z.com"), ("", "c@w.com"), ("", "mau@x.com")]);
        assert_eq!(date("Sat, 26 Dec 2026 14:05:09 -0300"), 1798304709);
        assert_eq!(date("1 Jan 70 00:00 GMT"), 0);
        assert_eq!(date("Thu, 29 Feb 2024 23:59:59 +0530 (IST)"), 1709231399);
        for s in ["", "Dec", "99 Dec 2026", "ontem", "1 é", "ação Dec 2020"] {
            date(s);
        }
        let t = 1798304709;
        assert_eq!(date(&stamp(t)), t);
    }
    #[test]
    fn partes() {
        let m = b"From: Loja <loja@x.com>\r\nSubject: =?utf-8?B?UGVkaWRvIPCfk6Y=?=\r\nContent-Type: multipart/mixed; boundary=\"a b\"\r\n\r\npreambulo\r\n--a b\r\nContent-Type: multipart/alternative; boundary=in\r\n\r\n--in\r\n\r\nOi\r\n--in\r\nContent-Type: text/html; charset=iso-8859-1\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n<b>Ol=E1</b>\r\n--in--\r\n--a b\r\nContent-Type: image/png\r\nContent-ID: <foto@1>\r\nContent-Transfer-Encoding: base64\r\n\r\niVBO\r\n--a b\r\nContent-Type: application/pdf; name=x\r\nContent-Disposition: attachment; filename*0*=UTF-8''..%2F..%2Frelat; filename*1*=%C3%B3rio.pdf\r\n\r\n%PDF\r\n--a b--\r\nresto";
        let l = Letter::read(m);
        assert_eq!((l.subject.as_str(), l.text.as_str(), l.html.as_str(), l.files.len(), l.clip), ("Pedido 📦", "Oi", "<b>Olá</b>", 2, true));
        assert_eq!((l.files[0].id.as_str(), l.files[1].name.as_str(), l.files[1].data.as_slice()), ("foto@1", "relatório.pdf", &b"%PDF"[..]));
        // Cortada em qualquer ponto, nunca derruba.
        for i in 0..m.len() {
            Letter::read(&m[..i]);
        }
        assert_eq!((tidy("..\\..\\a:b.exe"), tidy("con.txt"), tidy("foto\u{202e}gpj.exe"), tidy("...")), ("ab.exe".into(), "_con.txt".into(), "fotogpj.exe".into(), "".into()));
    }
    #[test]
    fn ida_e_volta() {
        let d = Draft {
            from: Who { name: "Ana \"Aninha\" Lima".into(), mail: "ana@exemplo.com".into() },
            to: vec![Who { name: "João Conceição".into(), mail: "joao@x.com".into() }, Who { name: String::new(), mail: "b@y.com".into() }],
            subject: format!("Ação\r\nBcc: x@y.com {}", "é".repeat(80)),
            text: "Olá\n.\n.. pontos\n\nfim".into(),
            reply: "<1@a>".into(),
            refs: "<0@a> lixo".into(),
            files: vec![File { name: "relatório \"1\".pdf".into(), kind: "application/pdf".into(), data: (0..=255).collect(), id: String::new() }],
            ..Default::default()
        };
        let b = d.write(1798304709, "abc");
        let s = String::from_utf8(b.clone()).unwrap();
        // Uma quebra no assunto não vira outro cabeçalho.
        assert!(s.is_ascii() && !s.to_lowercase().contains("\nbcc") && s.split("\r\n").all(|l| l.len() < 200 && !l.contains('\n')));
        let l = Letter::read(&b);
        assert_eq!((&l.from, &l.to, l.at, l.id.as_str(), l.refs.as_str()), (&d.from, &d.to, 1798304709, "<abc@exemplo.com>", "<0@a> <1@a>"));
        assert_eq!((l.text.trim_end(), &l.files[0].data, l.files[0].name.as_str()), (d.text.as_str(), &d.files[0].data, "relatório 1.pdf"));
        assert!(l.subject.starts_with("Ação  Bcc: x@y.com éé"));
    }
}
