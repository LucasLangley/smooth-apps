//! O que cada programa pode: câmera, microfone, localização, arquivos e avisos. E os da Microsoft Store.
use crate::sys::{num, string, subkeys, values, write, App, REAL};
use smooth_base::tr;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;
use windows::core::*;
use windows::ApplicationModel::{Package, PackageSignatureKind};
use windows::Management::Deployment::PackageManager;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::UI::Shell::*;

pub struct Kind {
    pub id: &'static str,
    pub icon: char,
    pub name: &'static str,
    pub words: &'static str,
}
const fn k(id: &'static str, icon: char, name: &'static str, words: &'static str) -> Kind {
    Kind { id, icon, name, words }
}
pub const KINDS: [Kind; 14] = [
    k("webcam", '\u{E722}', "Câmera", "webcam video"),
    k("microphone", '\u{E720}', "Microfone", "gravar voz audio"),
    k("location", '\u{E707}', "Localização", "gps onde estou"),
    k("userNotificationListener", '\u{EA8F}', "Ler seus avisos", "notificacoes"),
    k("contacts", '\u{E77B}', "Contatos", "pessoas agenda telefone"),
    k("appointments", '\u{E787}', "Calendário", "agenda compromissos"),
    k("email", '\u{E715}', "E-mail", "mensagens"),
    k("phoneCall", '\u{E717}', "Ligações", "telefone chamadas"),
    k("documentsLibrary", '\u{E8A5}', "Pasta Documentos", "arquivos"),
    k("picturesLibrary", '\u{E8B9}', "Pasta Imagens", "fotos arquivos"),
    k("videosLibrary", '\u{E714}', "Pasta Vídeos", "filmes arquivos"),
    k("musicLibrary", '\u{E8D6}', "Pasta Músicas", "arquivos"),
    k("broadFileSystemAccess", '\u{E8B7}', "Todos os seus arquivos", "disco pastas"),
    k("graphicsCaptureProgrammatic", '\u{E7F4}', "Capturar a tela", "print gravar captura"),
];
const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";

#[derive(Clone, Debug, PartialEq)]
pub struct Who {
    /// O código no registro; vazio quando este não se escolhe um por um.
    pub key: String,
    pub name: String,
    pub icon: Option<PathBuf>,
    pub on: bool,
    /// Quando usou pela última vez; zero é nunca, e o máximo é agora mesmo.
    pub used: u64,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Rule {
    pub on: bool,
    /// Um administrador desligou para o computador todo.
    pub shut: bool,
    /// Os programas comuns, todos de uma vez, quando este tipo os separa.
    pub plain: Option<bool>,
    pub apps: Vec<Who>,
}
fn allowed(key: &str) -> Option<bool> {
    string(HKEY_CURRENT_USER, key, "Value").map(|v| v != "Deny")
}
fn used(key: &str) -> u64 {
    let v = values(HKEY_CURRENT_USER, key);
    let t = |n: &str| v.iter().find(|x| x.0 == n).and_then(|x| x.1.get(..8)).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()));
    let (from, to) = (t("LastUsedTimeStart"), t("LastUsedTimeStop"));
    if from > 0 && to == 0 { u64::MAX } else { to }
}
/// Só se este tipo está ligado, que é rápido de ler.
pub fn open(kind: &str) -> bool {
    allowed(&format!(r"{STORE}\{kind}")).unwrap_or(true)
}
pub fn rule(kind: &str) -> Rule {
    let key = format!(r"{STORE}\{kind}");
    let mut r = Rule { on: allowed(&key).unwrap_or(true), shut: string(HKEY_LOCAL_MACHINE, &key, "Value").is_some_and(|v| v == "Deny"), ..Default::default() };
    for k in subkeys(HKEY_CURRENT_USER, &key) {
        let at = format!(r"{key}\{k}");
        if k == "NonPackaged" {
            r.plain = Some(allowed(&at).unwrap_or(true));
            // Destes o Windows só guarda quem usou; o caminho vem com # no lugar das barras.
            for p in subkeys(HKEY_CURRENT_USER, &at) {
                let exe = PathBuf::from(p.replace('#', r"\"));
                let used = used(&format!(r"{at}\{p}"));
                if used > 0 && exe.is_file() {
                    r.apps.push(Who { key: String::new(), name: title(&exe), icon: Some(exe), on: true, used });
                }
            }
        } else if let Some((name, icon)) = family(&k) {
            r.apps.push(Who { used: used(&at), on: allowed(&at).unwrap_or(false), key: k, name, icon: Some(icon) });
        }
    }
    r.apps.sort_by_key(|a| (a.key.is_empty(), a.name.to_lowercase()));
    r
}
/// `app`: um da Loja; vazio é o tipo todo, e `NonPackaged` são os comuns.
pub fn allow(kind: &str, app: &str, on: bool) -> Result<()> {
    let key = if app.is_empty() { format!(r"{STORE}\{kind}") } else { format!(r"{STORE}\{kind}\{app}") };
    let b: Vec<u8> = if on { "Allow" } else { "Deny" }.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    write(HKEY_CURRENT_USER, &key, "Value", REG_SZ, &b)
}
/// Há quanto tempo, como se fala.
pub fn ago(t: u64, now: u64) -> String {
    if t == 0 {
        return String::new();
    }
    if t == u64::MAX {
        return tr!("Usando agora").into();
    }
    let m = now.saturating_sub(t) / 600_000_000;
    match m {
        0..=1 => tr!("Usou agora há pouco").into(),
        2..=59 => tr!("Usou há {} minutos", m),
        60..=119 => tr!("Usou há 1 hora").into(),
        120..=1439 => tr!("Usou há {} horas", m / 60),
        1440..=2879 => tr!("Usou há 1 dia").into(),
        _ => tr!("Usou há {} dias", m / 1440),
    }
}
pub fn now() -> u64 {
    let t = unsafe { GetSystemTimeAsFileTime() };
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

// Os nomes.

/// Tudo que aparece no Iniciar: o código e o nome. Lido uma vez só.
fn known() -> &'static HashMap<String, (String, String)> {
    static ALL: OnceLock<HashMap<String, (String, String)>> = OnceLock::new();
    ALL.get_or_init(|| unsafe {
        let go = || -> Result<HashMap<String, (String, String)>> {
            let f: IShellItem = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None)?;
            let e: IEnumShellItems = f.BindToHandler(None, &BHID_EnumItems)?;
            let mut m = HashMap::new();
            loop {
                let mut one = [None];
                let mut n = 0;
                if e.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                    return Ok(m);
                }
                let Some(i) = one[0].take() else { return Ok(m) };
                let text = |w| i.GetDisplayName(w).ok().map(|p| {
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as _));
                    s
                });
                if let (Some(id), Some(name)) = (text(SIGDN_PARENTRELATIVEPARSING), text(SIGDN_NORMALDISPLAY)) {
                    m.insert(id.to_lowercase(), (id, name));
                }
            }
        };
        go().unwrap_or_default()
    })
}
fn face(id: &str) -> PathBuf {
    PathBuf::from(format!(r"shell:AppsFolder\{id}"))
}
/// Um programa da Loja pela família dele.
pub fn family(f: &str) -> Option<(String, PathBuf)> {
    let start = format!("{}!", f.to_lowercase());
    known().iter().filter(|x| x.0.starts_with(&start)).map(|x| x.1).min_by_key(|x| x.0.clone()).map(|(id, name)| (name.clone(), face(id)))
}
fn title(exe: &std::path::Path) -> String {
    known().values().find(|v| v.0.to_lowercase().ends_with(&exe.to_string_lossy().to_lowercase())).map(|v| v.1.clone()).unwrap_or_else(|| exe.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
}
/// O nome e o ícone de um programa, seja um caminho ou o código de um da Loja.
pub fn named(app: &str) -> (String, PathBuf) {
    if app.contains(r":\") {
        let p = PathBuf::from(app);
        return (title(&p), p);
    }
    known().get(&app.to_lowercase()).map(|x| (x.1.clone(), face(&x.0))).or_else(|| family(app)).unwrap_or_else(|| (app.into(), face(app)))
}

// Os avisos.

const TOASTS: &str = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";
/// Quem já avisou alguma coisa, e se ainda pode.
pub fn tellers() -> Vec<Who> {
    let mut v: Vec<Who> = subkeys(HKEY_CURRENT_USER, TOASTS)
        .into_iter()
        .filter_map(|id| {
            let class = format!(r"Software\Classes\AppUserModelId\{id}");
            let (name, icon) = match known().get(&id.to_lowercase()) {
                Some(x) => (x.1.clone(), Some(face(&x.0))),
                // Um programa que se apresenta por conta própria. As partes do Windows sem nome ficam de fora.
                None => {
                    let get = |n| string(HKEY_CURRENT_USER, &class, n).or_else(|| string(HKEY_LOCAL_MACHINE, &class, n)).filter(|s| !s.is_empty() && !s.starts_with('@') && !s.starts_with("ms-"));
                    (get("DisplayName")?, get("IconUri").map(PathBuf::from).filter(|p| p.is_file()))
                }
            };
            Some(Who { on: num(HKEY_CURRENT_USER, &format!(r"{TOASTS}\{id}"), "Enabled") != Some(0), key: id, name, icon, used: 0 })
        })
        .collect();
    v.sort_by_key(|a| a.name.to_lowercase());
    v
}
pub fn hush(app: &str, on: bool) -> Result<()> {
    write(HKEY_CURRENT_USER, &format!(r"{TOASTS}\{app}"), "Enabled", REG_DWORD, &u32::from(on).to_le_bytes())
}
/// Como um programa avisa: um quadro na tela, uma linha na lista e um som.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Way {
    pub banner: bool,
    pub list: bool,
    pub sound: bool,
}
pub fn way(app: &str) -> Way {
    let key = format!(r"{TOASTS}\{app}");
    let on = |n| num(HKEY_CURRENT_USER, &key, n) != Some(0);
    // O som desligado é um nome vazio; sem nome nenhum, vale o de sempre.
    Way { banner: on("ShowBanner"), list: on("ShowInActionCenter"), sound: string(HKEY_CURRENT_USER, &key, "SoundFile").is_none_or(|s| !s.is_empty()) }
}
/// Grava só o que mudou.
pub fn set_way(app: &str, was: Way, to: Way) -> Result<()> {
    let key = format!(r"{TOASTS}\{app}");
    for (n, a, b) in [("ShowBanner", was.banner, to.banner), ("ShowInActionCenter", was.list, to.list)] {
        if a != b {
            write(HKEY_CURRENT_USER, &key, n, REG_DWORD, &u32::from(b).to_le_bytes())?;
        }
    }
    match (was.sound, to.sound) {
        (true, false) => write(HKEY_CURRENT_USER, &key, "SoundFile", REG_SZ, &[0, 0])?,
        (false, true) if crate::sys::REAL => unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(&key), w!("SoundFile")) }.ok()?,
        _ => {}
    }
    Ok(())
}

// Os da Microsoft Store.

pub const APPX: &str = "appx:";
/// Os que a pessoa pode tirar: nem as peças que outros usam, nem os do próprio Windows.
pub fn store() -> Vec<App> {
    let go = || -> Result<Vec<App>> {
        let mut v = vec![];
        for p in PackageManager::new()?.FindPackagesByUserSecurityId(h!(""))? {
            v.extend(one(&p).ok().flatten());
        }
        Ok(v)
    };
    go().unwrap_or_default()
}
fn one(p: &Package) -> Result<Option<App>> {
    if p.IsFramework()? || p.IsResourcePackage()? || p.SignatureKind()? == PackageSignatureKind::System {
        return Ok(None);
    }
    let id = p.Id()?;
    // Sem lugar no Iniciar, é uma peça de outro programa.
    let Some((name, icon)) = family(&id.FamilyName()?.to_string()) else { return Ok(None) };
    let v = id.Version()?;
    let maker = p.PublisherDisplayName().map(|s| s.to_string()).unwrap_or_default();
    Ok(Some(App { name, maker, version: format!("{}.{}.{}", v.Major, v.Minor, v.Build), size: 0, icon: Some(icon), remove: format!("{APPX}{}", id.FullName()?) }))
}
/// Tira um da Loja, só desta conta. Demora: chamar de outra thread.
pub fn uninstall(full: &str) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    let r = PackageManager::new()?.RemovePackageAsync(&HSTRING::from(full))?.join()?;
    match r.ExtendedErrorCode() {
        Ok(c) if c.is_err() => Err(Error::new(c, r.ErrorText()?.to_string())),
        _ => Ok(()),
    }
}

/// Nas versões de teste, programas inventados.
pub mod sample {
    use super::*;
    fn w(key: &str, name: &str, on: bool, used: u64) -> Who {
        Who { key: key.into(), name: name.into(), icon: Some(PathBuf::from(r"C:\Windows\notepad.exe")), on, used }
    }
    pub fn rule(kind: &str) -> Rule {
        let (h, n) = (36_000_000_000, now());
        match kind {
            "webcam" | "microphone" => Rule { on: true, shut: false, plain: Some(true), apps: vec![w("a", "Chamadas Farol", true, n - 3 * h), w("b", "Editor de Vídeo Aurora", false, 0), w("c", "Mensagens", true, n - 50 * h), w("", "Navegador Farol", true, u64::MAX), w("", "Reuniões", true, n - 9 * 24 * h)] },
            "location" => Rule { on: false, shut: false, plain: Some(true), apps: vec![w("a", "Mapas", true, 0), w("b", "Tempo", true, n - h)] },
            _ => Rule { on: true, shut: false, plain: None, apps: vec![w("b", "Mensagens", true, 0)] },
        }
    }
    pub fn tellers() -> Vec<Who> {
        vec![w("a", "Agenda", true, 0), w("b", "Jogo das Ilhas", false, 0), w("c", "Mensagens", true, 0), w("d", "Navegador Farol", true, 0)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ha_quanto_tempo() {
        let (m, n) = (600_000_000u64, 100_000_000 * 600_000_000u64);
        let f = |x: u64| ago(n - x * m, n);
        assert_eq!((f(0), f(5), f(60), f(150), f(1500), f(4500)), ("Usou agora há pouco".into(), "Usou há 5 minutos".into(), "Usou há 1 hora".into(), "Usou há 2 horas".into(), "Usou há 1 dia".into(), "Usou há 3 dias".into()));
        assert_eq!((ago(0, n), ago(u64::MAX, n), ago(n + m, n)), (String::new(), "Usando agora".into(), "Usou agora há pouco".into()));
    }
    /// Só lê; mostra as contagens, nunca os nomes.
    #[test]
    fn le_quem_pode_o_que() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        assert!(known().len() > 10);
        let n: Vec<usize> = KINDS.iter().map(|k| rule(k.id).apps.len()).collect();
        let (t, s) = (tellers(), store());
        println!("permissoes {n:?}, avisos {}, loja {}", t.len(), s.len());
        assert!(n[0] > 0 && !t.is_empty() && !s.is_empty());
        assert!(t.iter().all(|w| !w.name.is_empty()) && s.iter().all(|a| !a.name.is_empty() && a.remove.starts_with(APPX)));
        assert!(!named(r"C:\Windows\notepad.exe").0.is_empty());
    }
}
