//! Os temas: papel de parede, cor, claro ou escuro, ponteiros e sons, todos de uma vez. O arquivo é o
//! `.theme` do próprio Windows, que abre lá também.
use crate::sys::{is, string, turn, Flag, REAL};
use crate::{hands, more, tunes};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf, Prefix};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub name: String,
    file: PathBuf,
    /// Feito aqui: dá para apagar.
    pub mine: bool,
    pub wall: Option<PathBuf>,
    /// Sem cor escrita, ela sai do papel de parede.
    pub ink: Option<u32>,
    /// Os programas e as barras do Windows.
    pub dark: [bool; 2],
    /// Um arquivo para cada ponteiro, na ordem de `hands`.
    hands: Option<Vec<String>>,
    sound: Option<String>,
}
type Ini = HashMap<(String, String), String>;
fn ini(s: &str) -> Ini {
    let (mut at, mut m) = (String::new(), HashMap::new());
    for l in s.lines().map(str::trim).filter(|l| !l.starts_with(';')) {
        if let Some(s) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            at = s.to_lowercase();
        } else if let Some((k, v)) = l.split_once('=') {
            m.entry((at.clone(), k.trim().to_lowercase())).or_insert_with(|| v.trim().to_string());
        }
    }
    m
}
/// Só arquivo deste computador: um endereço de rede entregaria a senha do Windows a quem fez o tema.
fn local(s: &str) -> Option<PathBuf> {
    let p = PathBuf::from(s);
    matches!(p.components().next(), Some(Component::Prefix(x)) if matches!(x.kind(), Prefix::Disk(_))).then_some(p)
}
fn parse(text: &str, file: &Path, mine: bool) -> Option<Look> {
    let m = ini(text);
    let get = |a: &str, b: &str| m.get(&(a.to_string(), b.to_string())).map(String::as_str).filter(|s| !s.is_empty());
    let dir = file.parent()?.to_string_lossy().into_owned();
    let path = |s: &str| {
        let s = if s.get(..10).is_some_and(|h| h.eq_ignore_ascii_case("%ThemeDir%")) { format!(r"{dir}\{}", s[10..].trim_start_matches('\\')) } else { hands::full(s) };
        local(&s)
    };
    let raw = get("theme", "displayname").unwrap_or_default();
    let name = if raw.starts_with('@') { tunes::named(raw) } else { Some(raw.to_string()) }.filter(|s| !s.is_empty()).or_else(|| Some(file.file_stem()?.to_string_lossy().into_owned()))?;
    let auto = get("visualstyles", "autocolorization") == Some("1");
    let ink = get("visualstyles", "colorizationcolor").and_then(|s| u32::from_str_radix(s.to_lowercase().trim_start_matches("0x"), 16).ok()).map(|c| c & 0xffffff);
    let dark = ["appmode", "systemmode"].map(|k| get("visualstyles", k).is_some_and(|s| s.eq_ignore_ascii_case("dark")));
    let set = hands::keys().map(|k| get(r"control panel\cursors", &k.to_lowercase()).and_then(path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
    let sound = get("smooth", "sons").map(str::to_string).or_else(|| match get("sounds", "schemename")? {
        s if s.ends_with("-800") => Some(".Default".into()),
        s if s.ends_with("-801") => Some(".None".into()),
        _ => None,
    });
    // Um tema sem o ponteiro normal não mexe nos ponteiros.
    Some(Look { name, file: file.into(), mine, wall: get(r"control panel\desktop", "wallpaper").and_then(path).filter(|p| p.is_file()), ink: ink.filter(|_| !auto), dark, hands: (!set[0].is_empty()).then(|| set.to_vec()), sound })
}
fn write(l: &Look, wall: &str, set: &[String]) -> String {
    let mode = |d: bool| if d { "Dark" } else { "Light" };
    let mut s = format!("[Theme]\r\nDisplayName={}\r\n\r\n[Control Panel\\Desktop]\r\nWallpaper={wall}\r\nTileWallpaper=0\r\nWallpaperStyle=10\r\n\r\n[Control Panel\\Cursors]\r\n", l.name);
    for (k, f) in hands::keys().iter().zip(set) {
        s += &format!("{k}={f}\r\n");
    }
    s += &format!("\r\n[VisualStyles]\r\nPath=%ResourceDir%\\Themes\\Aero\\Aero.msstyles\r\nColorStyle=NormalColor\r\nSize=NormalSize\r\nAutoColorization={}\r\nColorizationColor=0XC4{:06X}\r\nAppMode={}\r\nSystemMode={}\r\n", u8::from(l.ink.is_none()), l.ink.unwrap_or(0x0078d4), mode(l.dark[0]), mode(l.dark[1]));
    if let Some(id) = &l.sound {
        let name = string(HKEY_CURRENT_USER, &format!(r"AppEvents\Schemes\Names\{id}"), "").unwrap_or_default();
        s += &format!("\r\n[Sounds]\r\nSchemeName={name}\r\n\r\n[Smooth]\r\nSons={id}\r\n");
    }
    s + "\r\n[MasterThemeSelector]\r\nMTSM=RJSPBS\r\n"
}

fn windir() -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from)
}
/// Onde ficam os que a pessoa guardou, um em cada pasta.
fn home() -> Option<PathBuf> {
    if !REAL {
        return Some(std::env::temp_dir().join("smooth-temas-teste"));
    }
    Some(smooth_base::shell::folder("Smooth Settings")?.join("temas"))
}
fn read(p: &Path, mine: bool) -> Option<Look> {
    let m = p.metadata().ok()?;
    (m.is_file() && m.len() < 1 << 20 && p.extension()?.eq_ignore_ascii_case("theme")).then_some(())?;
    parse(&hands::decode(&std::fs::read(p).ok()?), p, mine)
}
fn inside(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    v.sort();
    v
}
/// O que troca de foto todo dia pela internet: aqui só viria a imagem de agora, parada.
fn turns(l: &Look) -> bool {
    l.file.file_stem().is_some_and(|s| s.eq_ignore_ascii_case("spotlight"))
}
/// Os da pessoa primeiro, depois os do Windows.
pub fn all() -> Vec<Look> {
    let mut v: Vec<Look> = home().iter().flat_map(|h| inside(h)).flat_map(|d| inside(&d)).filter_map(|p| read(&p, true)).collect();
    if let Some(d) = std::env::var_os("LOCALAPPDATA").filter(|_| REAL) {
        // O que está com um nome só do Windows é o visual de agora, e não um tema guardado.
        v.extend(inside(&Path::new(&d).join(r"Microsoft\Windows\Themes")).iter().filter(|p| !p.file_stem().is_some_and(|s| s.eq_ignore_ascii_case("Custom"))).filter_map(|p| read(p, false)));
    }
    v.sort_by_key(|l| smooth_base::files::plain(&l.name));
    v.extend(inside(&windir().join(r"Resources\Themes")).iter().filter_map(|p| read(p, false)).filter(|l| l.wall.is_some() && !turns(l)));
    v
}
/// O visual de agora.
pub fn now() -> Look {
    let dark = [is(Flag::AppsDark), is(Flag::SystemDark)];
    if !REAL {
        return Look { wall: Some(windir().join(r"Web\Wallpaper\Windows\img0.jpg")), ink: Some(0x0078d4), dark, hands: Some(hands::now()), sound: Some(".Default".into()), ..Default::default() };
    }
    Look { wall: crate::sys::wallpaper(), ink: more::accent().filter(|_| !is(Flag::AutoAccent)), dark, hands: Some(hands::now()), sound: tunes::scheme(&tunes::all()), ..Default::default() }
}
/// A mesma imagem, mesmo que uma seja cópia da outra.
fn twin(a: &Path, b: &Path) -> bool {
    let long = |p: &Path| p.metadata().ok().map(|m| m.len());
    a == b || long(a).is_some() && long(a) == long(b)
}
pub fn same(a: &Look, b: &Look) -> bool {
    a.dark == b.dark && a.ink == b.ink && a.wall.as_deref().zip(b.wall.as_deref()).is_some_and(|(a, b)| twin(a, b))
}
fn io(e: std::io::Error) -> Error {
    HRESULT::from_win32(e.raw_os_error().unwrap_or(5) as u32).into()
}
/// O nome que serve também de pasta.
pub fn good(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches('.').trim();
    let kept = ["con", "nul", "prn", "aux"].contains(&s.to_lowercase().as_str());
    (!s.is_empty() && !kept && s.chars().count() <= 40 && !s.starts_with(['@', '.']) && !s.chars().any(|c| c.is_control() || r#"\/:*?"<>|%"#.contains(c))).then(|| s.to_string())
}
fn keep_in(l: &Look, home: &Path) -> Result<Look> {
    let dir = home.join(&l.name);
    if dir.exists() {
        return Err(ERROR_ALREADY_EXISTS.into());
    }
    std::fs::create_dir_all(&dir).map_err(io)?;
    let go = || -> Result<Look> {
        // Copiados: o original pode mudar de lugar ou sumir. Os do Windows ficam onde estão.
        let copy = |p: &Path, name: String| -> Result<String> {
            if p.starts_with(windir()) {
                return Ok(p.to_string_lossy().into_owned());
            }
            std::fs::copy(p, dir.join(&name)).map_err(io)?;
            Ok(format!(r"%ThemeDir%\{name}"))
        };
        let ext = |p: &Path| p.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default();
        let wall = l.wall.as_ref().map(|w| copy(w, format!("papel{}", ext(w)))).transpose()?.unwrap_or_default();
        let mut set = vec![];
        for (k, f) in hands::keys().iter().zip(l.hands.iter().flatten()) {
            let f = Path::new(f);
            set.push(if f.is_file() { copy(f, format!("{k}{}", ext(f)))? } else { String::new() });
        }
        let file = dir.join(format!("{}.theme", l.name));
        let text = write(l, &wall, &set);
        std::fs::write(&file, [0xff, 0xfe].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect::<Vec<u8>>()).map_err(io)?;
        parse(&text, &file, true).ok_or_else(|| E_FAIL.into())
    };
    go().inspect_err(|_| clear(&dir))
}
/// Guarda o visual de agora com este nome.
pub fn keep(name: &str) -> Result<Look> {
    let name = good(name).ok_or_else(|| Error::from(E_INVALIDARG))?;
    keep_in(&Look { name, ..now() }, &home().ok_or_else(|| Error::from(E_FAIL))?)
}
/// Usa um tema. O que falhar não impede o resto.
pub fn wear(l: &Look) -> Result<()> {
    let mut out = Ok(());
    let mut go = |r: Result<()>| if out.is_ok() { out = r };
    go(turn(Flag::AppsDark, l.dark[0]));
    go(turn(Flag::SystemDark, l.dark[1]));
    if let Some(w) = &l.wall {
        go(crate::sys::set_wallpaper(w));
    }
    // Depois do papel de parede, que é de onde sai a cor quando ela é automática.
    go(match l.ink {
        Some(c) => more::set_accent(c),
        None => more::auto_accent(true),
    });
    if let Some(h) = &l.hands {
        go(hands::wear(&hands::from(h)));
    }
    if let Some(s) = l.sound.as_ref().filter(|s| tunes::schemes().iter().any(|x| &x.0 == *s)) {
        go(tunes::set_scheme(s));
    }
    out
}
/// O Windows está usando um arquivo da pasta dele.
pub fn worn(l: &Look) -> bool {
    let Some(d) = l.file.parent() else { return true };
    REAL && (crate::sys::wallpaper().is_some_and(|w| w.starts_with(d)) || hands::now().iter().any(|h| Path::new(h).starts_with(d)))
}
pub fn drop(l: &Look) -> Result<()> {
    let (Some(d), Some(h)) = (l.file.parent(), home()) else { return Err(E_FAIL.into()) };
    if !l.mine || d.parent() != Some(&h) || worn(l) {
        return Err(E_ACCESSDENIED.into());
    }
    clear(d);
    if d.exists() { Err(E_ACCESSDENIED.into()) } else { Ok(()) }
}
/// Só o que nós pusemos lá: outra coisa na pasta fica, e a pasta com ela.
fn clear(d: &Path) {
    for p in inside(d) {
        let ours = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("theme")) || p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s == "papel" || hands::keys().contains(&s));
        if ours && p.is_file() {
            let _ = std::fs::remove_file(p);
        }
    }
    let _ = std::fs::remove_dir(d);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn os_do_windows() {
        let v: Vec<Look> = inside(&windir().join(r"Resources\Themes")).iter().filter_map(|p| read(p, false)).filter(|l| l.wall.is_some()).collect();
        assert!(v.len() >= 4 && v.iter().all(|l| !l.name.starts_with('@') && l.hands.is_some() && l.ink.is_some()), "{v:?}");
        let light = v.iter().find(|l| l.file.ends_with("aero.theme")).unwrap();
        assert_eq!((light.dark, light.ink, light.sound.as_deref()), ([false; 2], Some(0x0078d4), Some(".Default")));
        assert!(v.iter().any(|l| l.dark == [true; 2]));
    }
    #[test]
    fn nada_que_venha_da_rede() {
        let p = Path::new(r"C:\t\x.theme");
        for bad in [r"\\longe\a\b.jpg", r"\\?\UNC\longe\a\b.jpg", "http://longe/a.jpg", "b.jpg", "//longe/a/b.jpg", r"\\.\pipe\x"] {
            assert!(local(bad).is_none(), "{bad}");
            let l = parse(&format!("[Theme]\nDisplayName=x\n[Control Panel\\Desktop]\nWallpaper={bad}\n[Control Panel\\Cursors]\nArrow={bad}"), p, false).unwrap();
            assert!(l.wall.is_none() && l.hands.is_none());
        }
        assert!(local(r"C:\a\b.jpg").is_some());
    }
    #[test]
    fn nomes() {
        assert_eq!(good(" Noite azul. ").as_deref(), Some("Noite azul"));
        assert!(["", "..", "a/b", "@x", "nul", "a%b", &"x".repeat(41)].iter().all(|s| good(s).is_none()));
    }
    #[test]
    fn guarda_le_e_apaga() {
        let root = std::env::temp_dir().join(format!("smooth-tema-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let wall = root.join("Minha foto.JPG");
        std::fs::write(&wall, b"imagem").unwrap();
        let l = Look { name: "Noite é azul".into(), wall: Some(wall.clone()), ink: Some(0x123456), dark: [true, false], hands: Some(hands::now()), sound: Some(".None".into()), ..Default::default() };
        let home = root.join("temas");
        let a = keep_in(&l, &home).unwrap();
        let dir = home.join("Noite é azul");
        assert_eq!((a.name.as_str(), a.mine, a.ink, a.dark, a.sound.as_deref()), ("Noite é azul", true, Some(0x123456), [true, false], Some(".None")));
        assert!(a.wall == Some(dir.join("papel.jpg")) && a.hands == l.hands && same(&a, &l));
        // Lido do disco, é o mesmo.
        assert_eq!(read(&dir.join("Noite é azul.theme"), true), Some(a));
        assert_eq!(keep_in(&l, &home).unwrap_err().code(), ERROR_ALREADY_EXISTS.to_hresult());
        // Sem cor escrita, ela volta a sair do papel de parede.
        assert_eq!(keep_in(&Look { name: "b".into(), ink: None, ..l }, &home).unwrap().ink, None);
        std::fs::write(dir.join("outra coisa.txt"), "x").unwrap();
        clear(&dir);
        assert_eq!(inside(&dir), [dir.join("outra coisa.txt")]);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
