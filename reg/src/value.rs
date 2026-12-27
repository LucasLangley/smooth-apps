//! Os tipos de valor: como se leem, como se mostram e como se escrevem.
use smooth_base::tr;

pub const NONE: u32 = 0;
pub const SZ: u32 = 1;
pub const EXPAND: u32 = 2;
pub const BINARY: u32 = 3;
pub const DWORD: u32 = 4;
pub const LINK: u32 = 6;
pub const MULTI: u32 = 7;
pub const QWORD: u32 = 11;
/// Os que se criam, na ordem do menu.
pub const NEW: [u32; 6] = [SZ, EXPAND, MULTI, DWORD, QWORD, BINARY];

pub fn kind_name(k: u32) -> String {
    match k {
        NONE => tr!("Sem tipo").into(),
        SZ => tr!("Texto").into(),
        EXPAND => tr!("Expansível").into(),
        BINARY => tr!("Binário").into(),
        DWORD => "DWORD".into(),
        5 => "DWORD (BE)".into(),
        LINK => tr!("Ligação").into(),
        MULTI => tr!("Várias linhas").into(),
        8..=10 => tr!("Recursos").into(),
        QWORD => "QWORD".into(),
        k => tr!("Tipo {}", format!("{k:x}")),
    }
}
fn units(b: &[u8]) -> Vec<u16> {
    b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}
pub fn bytes(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
}
pub fn pack(s: &str) -> Vec<u8> {
    [bytes(s), vec![0, 0]].concat()
}
/// Uma linha para cada texto; as vazias não existem neste tipo.
pub fn pack_many(s: &str) -> Vec<u8> {
    let mut b: Vec<u8> = s.split('\n').map(|l| l.trim_end_matches('\r')).filter(|l| !l.is_empty()).flat_map(pack).collect();
    if b.is_empty() {
        b = vec![0, 0];
    }
    [b, vec![0, 0]].concat()
}
/// O texto, e se ele diz tudo o que está guardado; quando não diz, só os bytes servem para mudar.
pub fn text(b: &[u8]) -> (String, bool) {
    let u = units(b);
    let n = u.iter().position(|c| *c == 0).unwrap_or(u.len());
    let s = String::from_utf16(&u[..n]);
    let clean = s.is_ok() && b.len() % 2 == 0 && u.len() - n <= 1;
    (s.unwrap_or_else(|_| String::from_utf16_lossy(&u[..n])), clean)
}
/// Vários textos, um por linha.
pub fn many(b: &[u8]) -> (String, bool) {
    let u = units(b);
    let s = String::from_utf16_lossy(&u);
    let v: Vec<&str> = s.trim_end_matches('\0').split('\0').filter(|l| !l.is_empty()).collect();
    let t = v.join("\n");
    let clean = !v.iter().any(|l| l.contains(['\n', '\r'])) && (b.is_empty() || b == [0, 0] || pack_many(&t) == b);
    (t, clean)
}
pub fn number(kind: u32, b: &[u8]) -> Option<u64> {
    match (kind, b.len()) {
        (DWORD, 4) => Some(u32::from_le_bytes(b.try_into().ok()?) as u64),
        (5, 4) => Some(u32::from_be_bytes(b.try_into().ok()?) as u64),
        (QWORD, 8) => Some(u64::from_le_bytes(b.try_into().ok()?)),
        _ => None,
    }
}
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")
}
/// O que cabe numa linha da lista.
pub fn show(kind: u32, b: &[u8]) -> String {
    const LONG: usize = 260;
    let one = |s: &str| s.chars().take(LONG).map(|c| if c.is_control() { ' ' } else { c }).collect::<String>();
    match kind {
        SZ | EXPAND | LINK => one(&text(&b[..b.len().min(LONG * 4)]).0),
        MULTI => one(&many(&b[..b.len().min(LONG * 4)]).0.replace('\n', "; ")),
        DWORD | QWORD | 5 => match number(kind, b) {
            Some(n) if kind == QWORD => format!("0x{n:016x} ({n})"),
            Some(n) => format!("0x{n:08x} ({n})"),
            None => tr!("Número com tamanho errado: {}", hex(&b[..b.len().min(16)])),
        },
        _ if b.is_empty() => tr!("(vazio)").into(),
        _ => hex(&b[..b.len().min(80)]) + if b.len() > 80 { " …" } else { "" },
    }
}
/// Para copiar: o dado inteiro, como texto.
pub fn whole(kind: u32, b: &[u8]) -> String {
    match kind {
        SZ | EXPAND | LINK => text(b).0,
        MULTI => many(b).0.replace('\n', "\r\n"),
        _ => number(kind, b).map_or_else(|| hex(b), |n| n.to_string()),
    }
}
/// O número digitado, se couber no tipo.
pub fn parse_number(s: &str, hexa: bool, kind: u32) -> Option<u64> {
    let s = s.trim();
    let n = if hexa { u64::from_str_radix(s.strip_prefix("0x").or(s.strip_prefix("0X")).unwrap_or(s), 16) } else { s.parse() }.ok()?;
    (kind == QWORD || n <= u32::MAX as u64).then_some(n)
}
pub fn pack_number(n: u64, kind: u32) -> Vec<u8> {
    if kind == QWORD { n.to_le_bytes().to_vec() } else { (n as u32).to_le_bytes().to_vec() }
}
/// Bytes escritos em hexa, com qualquer separação.
pub fn unhex(s: &str) -> Option<Vec<u8>> {
    let d: Vec<u8> = s.replace("0x", "").chars().filter(|c| !c.is_whitespace() && !",;:-\\".contains(*c)).map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
    (d.len() % 2 == 0).then(|| d.chunks(2).map(|c| c[0] << 4 | c[1]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vai_e_volta() {
        assert_eq!(text(&pack("ação 🎈")), ("ação 🎈".into(), true));
        assert_eq!(text(&bytes("sem fim")), ("sem fim".into(), true));
        // O que está depois do fim, ou um byte sobrando, só se vê em hexa.
        assert_eq!(text(&[pack("a"), pack("b")].concat()), ("a".into(), false));
        assert_eq!(text(&[0x61, 0, 0x62]), ("a".into(), false));
        assert!(!text(&[0, 0xd8, 0, 0]).1);
        assert_eq!(many(&pack_many("um\ndois")), ("um\ndois".into(), true));
        assert_eq!(pack_many("a\r\n\nb"), pack_many("a\nb"));
        assert_eq!((many(&pack_many("")), many(&[])), ((String::new(), true), (String::new(), true)));
        assert!(!many(&bytes("a\0\0b\0\0")).1);
        assert_eq!(number(DWORD, &pack_number(4_000_000_000, DWORD)), Some(4_000_000_000));
        assert_eq!(number(QWORD, &pack_number(u64::MAX, QWORD)), Some(u64::MAX));
        assert_eq!(number(DWORD, &[1, 2]), None);
    }
    #[test]
    fn numeros_digitados() {
        assert_eq!(parse_number("ff", true, DWORD), Some(255));
        assert_eq!(parse_number("0xFF", true, DWORD), Some(255));
        assert_eq!(parse_number("4294967296", false, DWORD), None);
        assert_eq!(parse_number("4294967296", false, QWORD), Some(1 << 32));
        assert_eq!((parse_number("", false, DWORD), parse_number("-1", false, DWORD), parse_number("fg", true, DWORD)), (None, None, None));
        assert_eq!(unhex("0a, 0B-ff\n01"), Some(vec![10, 11, 255, 1]));
        assert_eq!((unhex("abc"), unhex("oi")), (None, None));
    }
    #[test]
    fn mostra() {
        assert_eq!(show(DWORD, &[10, 0, 0, 0]), "0x0000000a (10)");
        assert_eq!(show(BINARY, &[1, 255]), "01 ff");
        assert_eq!(show(MULTI, &pack_many("a\nb")), "a; b");
        assert_eq!(whole(QWORD, &pack_number(7, QWORD)), "7");
        assert!(show(BINARY, &[0; 500]).chars().count() < 250);
    }
}
