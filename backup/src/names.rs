//! Nomes, datas e caminhos: contas sem tocar no disco.
use smooth_base::tr;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf, Prefix};
use windows::Win32::System::SystemInformation::GetLocalTime;

pub const DAY: i64 = 86400;

/// Dias desde 1970, e de volta.
pub fn day(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m as i64 + if m > 2 { -3 } else { 9 }) + 2) / 5 + d as i64 - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}
pub fn civil(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((yoe + era * 400 + (m <= 2) as i64) as i32, m, (doy - (153 * mp + 2) / 5 + 1) as u32)
}
/// Segundos no relógio daqui.
pub fn now() -> i64 {
    let t = unsafe { GetLocalTime() };
    day(t.wYear as i32, t.wMonth as u32, t.wDay as u32) * DAY + t.wHour as i64 * 3600 + t.wMinute as i64 * 60 + t.wSecond as i64
}
/// O nome da pasta de uma rodada: em ordem alfabética, ficam em ordem de data.
pub fn stamp(t: i64) -> String {
    let ((y, m, d), s) = (civil(t.div_euclid(DAY)), t.rem_euclid(DAY));
    format!("{y:04}-{m:02}-{d:02} {:02}.{:02}.{:02}", s / 3600, s / 60 % 60, s % 60)
}
/// Só aceita o que `stamp` escreveria: nenhuma outra pasta passa por uma de versões.
pub fn read_stamp(s: &str) -> Option<i64> {
    let n: Vec<i64> = s.split(['-', ' ', '.']).map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [y, m, d, h, i, c] = n[..] else { return None };
    if !(1970..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || i > 59 || c > 59 {
        return None;
    }
    let t = day(y as i32, m as u32, d as u32) * DAY + h * 3600 + i * 60 + c;
    (stamp(t) == s).then_some(t)
}
pub fn when(t: i64) -> String {
    let s = t.rem_euclid(DAY);
    let at = format!("{:02}:{:02}", s / 3600, s / 60 % 60);
    let today = now().div_euclid(DAY);
    match today - t.div_euclid(DAY) {
        0 => tr!("Hoje {}", at),
        1 => tr!("Ontem {}", at),
        _ => {
            let (y, m, d) = civil(t.div_euclid(DAY));
            tr!("{}/{}/{} {}", format_args!("{d:02}"), format_args!("{m:02}"), y, at)
        }
    }
}
/// "há 5 min", "há 3 dias".
pub fn ago(secs: i64) -> String {
    match secs.max(0) {
        0..=59 => tr!("agora há pouco").into(),
        s @ 60..=3599 => tr!("há {} min", s / 60),
        s @ 3600..=5399 if s < 5400 => tr!("há 1 hora").into(),
        s if s < DAY => tr!("há {} horas", (s + 1800) / 3600),
        s if s < DAY * 2 => tr!("há 1 dia").into(),
        s => tr!("há {} dias", s / DAY),
    }
}

/// O Windows não distingue maiúsculas: duas grafias, o mesmo arquivo.
pub fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}
/// O caminho com `\\?\`: sem limite de tamanho, e nomes que terminam em ponto ou espaço continuam certos.
pub fn long(p: &Path) -> PathBuf {
    let p = std::path::absolute(p).unwrap_or(p.into());
    let Some(Component::Prefix(x)) = p.components().next() else { return p };
    let mut o = OsString::from(r"\\?\");
    match x.kind() {
        Prefix::Disk(_) => o.push(p.as_os_str()),
        Prefix::UNC(server, share) => {
            o.push(r"UNC\");
            o.push(server);
            o.push(r"\");
            o.push(share);
            for c in p.components().skip(1).filter(|c| matches!(c, Component::Normal(_))) {
                o.push(r"\");
                o.push(c.as_os_str());
            }
        }
        _ => return p,
    }
    o.into()
}
/// O mesmo sem o `\\?\`, para mostrar e para entregar a outros programas.
pub fn short(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    match (s.strip_prefix(r"\\?\UNC\"), s.strip_prefix(r"\\?\")) {
        (Some(r), _) => format!(r"\\{r}").into(),
        (_, Some(r)) => r.into(),
        _ => p.into(),
    }
}
/// `a` é `b` ou está dentro dele. Compara parte por parte: `C:\Fotos 2` não está em `C:\Fotos`.
pub fn inside(a: &Path, b: &Path) -> bool {
    let parts = |p: &Path| -> Vec<String> {
        let p = std::fs::canonicalize(p).unwrap_or(p.into());
        short(&p).components().filter(|c| *c != Component::RootDir).map(|c| key(Path::new(c.as_os_str()))).collect()
    };
    parts(a).starts_with(&parts(b))
}
/// Um padrão como `*.tmp`: `*` é qualquer trecho e `?` uma letra. `s` já em minúsculas.
pub fn fits(pat: &str, s: &str) -> bool {
    fn go(p: &[char], s: &[char]) -> bool {
        match p.first() {
            None => s.is_empty(),
            Some('*') => (0..=s.len()).any(|i| go(&p[1..], &s[i..])),
            Some('?') => !s.is_empty() && go(&p[1..], &s[1..]),
            Some(c) => s.first() == Some(c) && go(&p[1..], &s[1..]),
        }
    }
    // Vários `*` seguidos valem um, e não multiplicam o trabalho.
    let mut p: Vec<char> = pat.to_lowercase().chars().collect();
    p.dedup_by(|a, b| *a == '*' && *b == '*');
    go(&p, &s.chars().collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn datas_vao_e_voltam() {
        for t in [0, 951_827_696, 1_798_380_333, 4_102_444_799] {
            assert_eq!(read_stamp(&stamp(t)), Some(t));
        }
        assert_eq!(stamp(day(2026, 12, 27) * DAY + 14 * 3600 + 5 * 60 + 9), "2026-12-27 14.05.09");
        for s in ["", "2026-12-27", "2026-02-30 10.00.00", "2026-12-27 14.05.9", "2026-12-27 14.05.09x", "..", "2026-12-27 25.00.00", "2026-13-01 00.00.00", "-026-12-27 14.05.09"] {
            assert_eq!(read_stamp(s), None, "{s}");
        }
    }
    #[test]
    fn caminhos_longos() {
        let l = |s: &str| long(Path::new(s)).to_string_lossy().into_owned();
        assert_eq!(l(r"C:\a\b"), r"\\?\C:\a\b");
        assert_eq!(l(r"E:\"), r"\\?\E:\");
        assert_eq!(l(r"\\casa\fotos\2026"), r"\\?\UNC\casa\fotos\2026");
        assert_eq!(l(r"\\?\C:\a"), r"\\?\C:\a");
        for s in [r"C:\a\b", r"\\casa\fotos\2026", r"E:\"] {
            assert_eq!(short(&long(Path::new(s))), Path::new(s));
        }
    }
    #[test]
    fn dentro_e_fora() {
        let i = |a: &str, b: &str| inside(Path::new(a), Path::new(b));
        assert!(i(r"Q:\Fotos\praia", r"q:\fotos") && i(r"Q:\Fotos", r"Q:\Fotos\") && i(r"Q:\x", r"Q:\"));
        assert!(!i(r"Q:\Fotos 2", r"Q:\Fotos") && !i(r"Q:\", r"Q:\x") && !i(r"R:\x", r"Q:\"));
    }
    #[test]
    fn padroes() {
        assert!(fits("*.tmp", "a.b.tmp") && fits("node_modules", "node_modules") && fits("THUMBS.db", "thumbs.db") && fits("~$*", "~$carta.docx") && fits("f?to*", "foto 1"));
        assert!(!fits("*.tmp", "tmp") && !fits("temp", "temporada") && !fits("temp", "meu temp") && !fits("", "a") && !fits("?", ""));
        assert!(!fits("*a*a*a*a**a*b", &"a".repeat(24)));
    }
}
