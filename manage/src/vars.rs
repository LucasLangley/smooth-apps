//! Variáveis de ambiente, da pessoa e do computador.
use crate::table::{Dot, Line};
use crate::util::cut;
use smooth_base::tr;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const MINE: (HKEY, &str) = (HKEY_CURRENT_USER, "Environment");
const ALL: (HKEY, &str) = (HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment");

fn read(at: (HKEY, &str)) -> Result<Vec<(String, String)>> {
    unsafe {
        let mut k = HKEY::default();
        RegOpenKeyExW(at.0, &HSTRING::from(at.1), None, KEY_READ, &mut k).ok()?;
        let (mut out, mut i) = (vec![], 0);
        loop {
            let mut name = [0u16; 16384];
            let mut b = vec![0u16; 32768];
            let (mut n, mut m, mut kind) = (name.len() as u32, b.len() as u32 * 2, 0);
            let r = RegEnumValueW(k, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, Some(&mut kind), Some(b.as_mut_ptr() as _), Some(&mut m));
            i += 1;
            if r == ERROR_NO_MORE_ITEMS {
                break;
            }
            if r.is_ok() && (kind == REG_SZ.0 || kind == REG_EXPAND_SZ.0) && n > 0 {
                out.push((String::from_utf16_lossy(&name[..n as usize]), cut(&b[..m as usize / 2])));
            }
        }
        let _ = RegCloseKey(k);
        Ok(out)
    }
}
fn expand(s: &str) -> String {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    let mut b = vec![0u16; 32768];
    unsafe { ExpandEnvironmentStringsW(&HSTRING::from(s), Some(&mut b)) };
    cut(&b)
}
/// Se o valor é uma lista de pastas, como o Path.
pub fn many(v: &str) -> bool {
    v.contains(';') && v.split(';').filter(|s| !s.trim().is_empty()).all(|s| s.contains('\\') || s.starts_with('%') || s.starts_with('.'))
}
pub fn line(mine: bool, name: &str, v: &str, there: impl Fn(&str) -> bool) -> Line {
    let mut l = Line::new(format!("{}{name}", if mine { "u:" } else { "s:" }), vec![name.into(), v.into()]).group(if mine { tr!("Suas") } else { tr!("De todo o computador") });
    l.on = mine;
    if many(v) {
        let parts: Vec<&str> = v.split(';').filter(|s| !s.trim().is_empty()).collect();
        let gone: Vec<&str> = parts.iter().copied().filter(|p| !there(p)).collect();
        if !gone.is_empty() {
            l.dot = Dot::Warn;
        }
        l = l.with(tr!("Pastas"), parts.join("\n")).with(tr!("Não existem mais"), gone.join("\n"));
    } else {
        l = l.with(tr!("Valor"), v);
    }
    l
}
pub fn load() -> Result<Vec<Line>> {
    let mut out = vec![];
    for (mine, at) in [(true, MINE), (false, ALL)] {
        let mut v = read(at)?;
        v.sort_by_key(|v| v.0.to_lowercase());
        out.extend(v.iter().map(|(n, v)| line(mine, n, v, |p| std::path::Path::new(expand(p).trim_matches('"')).exists())));
    }
    Ok(out)
}
pub fn valid(name: &str) -> bool {
    !name.trim().is_empty() && name.len() < 255 && !name.contains(['=', '\0', '\r', '\n'])
}
/// Grava, ou apaga quando `v` é `None`. `id` é "u:" ou "s:" e o nome.
pub fn set(id: &str, v: Option<&str>) -> Result<()> {
    let (at, name) = match id.split_at_checked(2) {
        Some(("u:", n)) => (MINE, n),
        Some(("s:", n)) => (ALL, n),
        _ => return Err(E_INVALIDARG.into()),
    };
    if !valid(name) {
        return Err(E_INVALIDARG.into());
    }
    unsafe {
        let mut k = HKEY::default();
        RegOpenKeyExW(at.0, &HSTRING::from(at.1), None, KEY_READ | KEY_WRITE, &mut k).ok()?;
        let n = HSTRING::from(name);
        let r = match v {
            Some(v) => {
                let mut kind = REG_SZ;
                let _ = RegQueryValueExW(k, &n, None, Some(&mut kind), None, None);
                // Com %…% só vale se o Windows souber que tem de trocar.
                if v.matches('%').count() > 1 {
                    kind = REG_EXPAND_SZ;
                } else if kind != REG_EXPAND_SZ {
                    kind = REG_SZ;
                }
                let w: Vec<u8> = v.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
                RegSetValueExW(k, &n, None, kind, Some(&w))
            }
            None => RegDeleteValueW(k, &n),
        };
        let _ = RegCloseKey(k);
        r.ok()?;
        // Quem já está aberto fica sabendo.
        let what = w!("Environment");
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(what.as_ptr() as isize), SMTO_ABORTIFHUNG, 2000, None);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reconhece_lista_de_pastas() {
        assert!(many(r"C:\a;%B%\c;") && !many("a;b") && !many(r"C:\a") && !many(".COM;.EXE;x"));
        let l = line(true, "Path", r"C:\a;C:\b", |p| p.ends_with('a'));
        assert_eq!((l.id.as_str(), l.dot), ("u:Path", Dot::Warn));
        assert_eq!(l.more.last().unwrap().1, r"C:\b");
        assert!(valid("NOVA") && !valid("a=b") && !valid(" "));
    }
}
