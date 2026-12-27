//! Os sons que o Windows toca em cada coisa que acontece, e os conjuntos deles.
use crate::sys::{string, subkeys, values, write, REAL};
use std::path::Path;
use windows::core::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::SHLoadIndirectString;

const ROOT: &str = r"AppEvents\Schemes";
/// Os nomes que o Windows dá ao conjunto dele e ao vazio.
const OWN: &str = ".Default";

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Tune {
    app: String,
    id: String,
    pub name: String,
    /// O arquivo que toca; vazio, nenhum.
    pub now: String,
    /// O que vem com o Windows.
    pub own: String,
    /// Toca sem parar até alguém atender: alarmes e chamadas.
    pub long: bool,
}
impl Tune {
    pub fn file(&self) -> String {
        Path::new(&self.now).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }
}
/// `@mmres.dll,-5824` no idioma do Windows.
pub fn named(s: &str) -> Option<String> {
    let mut b = [0u16; 260];
    unsafe { SHLoadIndirectString(&HSTRING::from(s), &mut b, None) }.ok()?;
    Some(crate::sys::from_wide(&b)).filter(|s| !s.is_empty())
}
fn label(key: &str, res: &str) -> Option<String> {
    let s = |name| string(HKEY_CURRENT_USER, key, name).filter(|s| !s.is_empty());
    s(res).and_then(|r| named(&r)).or_else(|| s("")).map(|s| if s.starts_with('@') { named(&s).unwrap_or(s) } else { s })
}
fn full(s: &str) -> String {
    let mut b = [0u16; 1024];
    let n = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(s), Some(&mut b)) };
    if n == 0 || n > 1024 { s.into() } else { crate::sys::from_wide(&b) }
}
/// O arquivo deste conjunto para isto, como está escrito no registro.
fn raw(app: &str, id: &str, set: &str) -> Option<String> {
    let all = values(HKEY_CURRENT_USER, &format!(r"{ROOT}\Apps\{app}\{id}\{set}"));
    let b = all.into_iter().find(|v| v.0.is_empty())?.1;
    Some(crate::sys::from_wide(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()))
}
pub fn all() -> Vec<Tune> {
    let mut v = vec![];
    for app in [".Default", "Explorer"] {
        for id in subkeys(HKEY_CURRENT_USER, &format!(r"{ROOT}\Apps\{app}")) {
            // Os que o Windows já não usa não têm som de fábrica nem nome.
            let sets = subkeys(HKEY_CURRENT_USER, &format!(r"{ROOT}\Apps\{app}\{id}"));
            let Some(name) = label(&format!(r"AppEvents\EventLabels\{id}"), "DispFileName").filter(|_| sets.iter().any(|s| s == OWN)) else { continue };
            let get = |set| raw(app, &id, set).map(|s| full(&s)).unwrap_or_default();
            // O que a pessoa escolheu não aparece na versão de teste.
            let own = get(OWN);
            let now = if REAL { get(".Current") } else { own.clone() };
            v.push(Tune { app: app.into(), now, own, long: id.contains(".Looping."), id, name });
        }
    }
    // Alarme 2 antes do 10.
    let order = |t: &Tune| (t.long, smooth_base::files::plain(t.name.trim_end_matches(|c: char| c.is_ascii_digit())), t.name.rsplit(' ').next().and_then(|n| n.parse::<u32>().ok()));
    v.sort_by_key(order);
    v
}
fn store(app: &str, id: &str, path: &str) -> Result<()> {
    let b: Vec<u8> = path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    write(HKEY_CURRENT_USER, &format!(r"{ROOT}\Apps\{app}\{id}\.Current"), "", if path.contains('%') { REG_EXPAND_SZ } else { REG_SZ }, &b)
}
pub fn set(t: &Tune, path: &str) -> Result<()> {
    store(&t.app, &t.id, path)
}
/// Os conjuntos, pelo nome de dentro e o que se lê.
pub fn schemes() -> Vec<(String, String)> {
    let mut v: Vec<_> = subkeys(HKEY_CURRENT_USER, &format!(r"{ROOT}\Names")).into_iter().map(|id| (label(&format!(r"{ROOT}\Names\{id}"), "").unwrap_or_else(|| id.clone()), id)).map(|(n, id)| (id, n)).collect();
    v.sort_by_key(|s| (s.0 != OWN, s.0 != ".None", s.1.clone()));
    v
}
/// O conjunto em uso, se nada nele foi trocado depois.
pub fn scheme(all: &[Tune]) -> Option<String> {
    let id = if REAL { string(HKEY_CURRENT_USER, ROOT, "")? } else { OWN.into() };
    let same = |t: &Tune| full(&raw(&t.app, &t.id, &id).unwrap_or_default()).eq_ignore_ascii_case(&t.now);
    all.iter().all(same).then_some(id)
}
pub fn set_scheme(id: &str) -> Result<()> {
    for app in subkeys(HKEY_CURRENT_USER, &format!(r"{ROOT}\Apps")) {
        for e in subkeys(HKEY_CURRENT_USER, &format!(r"{ROOT}\Apps\{app}")) {
            store(&app, &e, &raw(&app, &e, id).unwrap_or_default())?;
        }
    }
    let b: Vec<u8> = id.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    write(HKEY_CURRENT_USER, ROOT, "", REG_SZ, &b)
}
/// Toca uma vez, sem parar a janela.
pub fn hear(path: &str) -> bool {
    !REAL || !path.is_empty() && unsafe { PlaySoundW(&HSTRING::from(path), None, SND_FILENAME | SND_ASYNC | SND_NODEFAULT) }.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn le_os_sons_do_windows() {
        let v = all();
        assert!(v.len() > 20 && v.iter().all(|t| !t.name.is_empty() && !t.name.starts_with('@')), "{}", v.len());
        // Os que tocam sem parar ficam no fim, na ordem dos números.
        let long: Vec<_> = v.iter().skip_while(|t| !t.long).collect();
        assert!(long.len() > 5 && long.iter().all(|t| t.long));
        let at = |id: &str| v.iter().position(|t| t.id == id).unwrap();
        assert!(at("Notification.Looping.Alarm2") < at("Notification.Looping.Alarm10"));
        assert!(v.iter().any(|t| t.own.to_lowercase().ends_with(".wav") && Path::new(&t.own).is_file()));
        assert_eq!(scheme(&v).as_deref(), Some(OWN));
    }
    #[test]
    fn conjuntos() {
        let v = schemes();
        assert!(v[0].0 == OWN && v[1].0 == ".None" && v.iter().all(|s| !s.1.starts_with('@')), "{v:?}");
        assert!(set_scheme(".None").is_ok() && set(&all()[0], "x.wav").is_ok());
    }
    #[test]
    #[ignore = "grava de novo os mesmos sons, na versão final"]
    fn grava_o_mesmo() {
        let before = all();
        for t in &before {
            set(t, &raw(&t.app, &t.id, ".Current").unwrap_or_default()).unwrap();
        }
        assert_eq!(all(), before);
    }
    #[test]
    fn nome_do_arquivo() {
        assert_eq!(Tune { now: r"C:\Sons\Um som.wav".into(), ..Default::default() }.file(), "Um som");
        assert_eq!(Tune::default().file(), "");
    }
}
