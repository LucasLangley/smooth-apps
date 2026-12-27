//! Se há uma versão nova dos programas. Pergunta ao GitHub no máximo uma vez por dia, sem mandar
//! nada sobre a pessoa, e só avisa: quem instala é o Smooth Update, quando ela pede.
use crate::net;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::*;
use windows::Data::Json::JsonObject;

/// A versão do conjunto. O instalador e o README dizem a mesma.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const ASK: &str = "https://api.github.com/repos/LucasLangley/smooth-apps/releases/latest";
const FROM: &str = "https://github.com/LucasLangley/smooth-apps/releases/download/";
pub const PACK: &str = "smooth-apps.zip";
/// Nenhum pacote chega perto disto.
pub const LARGEST: usize = 200 << 20;
const DAY: u64 = 24 * 60 * 60;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub url: String,
    pub size: u64,
    /// SHA-256 que o GitHub calculou ao receber o arquivo.
    pub sum: String,
}
fn parts(v: &str) -> Option<[u32; 3]> {
    let mut i = v.strip_prefix('v').unwrap_or(v).split('.').map(|p| p.parse().ok());
    let r = [i.next()??, i.next()??, i.next()??];
    i.next().is_none().then_some(r)
}
pub fn newer(a: &str, than: &str) -> bool {
    matches!((parts(a), parts(than)), (Some(a), Some(b)) if a > b)
}
/// O que a resposta do GitHub diz, ou nada se faltar algo de que a instalação precisa.
pub fn read(json: &str) -> Option<Release> {
    let o = JsonObject::Parse(&HSTRING::from(json)).ok()?;
    let s = |o: &JsonObject, k: &str| o.GetNamedString(&HSTRING::from(k)).ok().map(|s| s.to_string());
    let version = s(&o, "tag_name")?;
    let version = version.strip_prefix('v').unwrap_or(&version).to_string();
    parts(&version)?;
    let all = o.GetNamedArray(h!("assets")).ok()?;
    let a = (0..all.Size().ok()?).filter_map(|i| all.GetObjectAt(i).ok()).find(|a| s(a, "name").as_deref() == Some(PACK))?;
    let (url, sum) = (s(&a, "browser_download_url")?, s(&a, "digest")?);
    let sum = sum.strip_prefix("sha256:")?.to_lowercase();
    let size = a.GetNamedNumber(h!("size")).ok()? as u64;
    let good = url.starts_with(FROM) && sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()) && size > 0 && size <= LARGEST as u64;
    good.then(|| Release { version, notes: s(&o, "body").unwrap_or_default(), url, size, sum })
}
/// Pergunta agora. `None`: não há nada que este programa possa usar.
pub fn look() -> Result<Option<Release>> {
    let r = net::fetch(ASK, 2 << 20, |_| true).map(|b| read(&String::from_utf8_lossy(&b)))?;
    remember(r.as_ref().map(|r| r.version.as_str()));
    Ok(r)
}

fn file(name: &str) -> Option<PathBuf> {
    Some(crate::shell::folder("Smooth Update")?.join(name))
}
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
fn remember(v: Option<&str>) {
    if let Some(f) = file("visto.txt") {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, format!("{}\n{}", now(), v.unwrap_or("")));
    }
}
/// Avisar quando sair uma versão nova. Ligado até a pessoa desligar.
pub fn on() -> bool {
    file("sem-avisos").is_none_or(|f| !f.exists())
}
pub fn set(yes: bool) {
    if let Some(f) = file("sem-avisos") {
        if yes {
            let _ = std::fs::remove_file(f);
        } else {
            let _ = std::fs::create_dir_all(f.parent().unwrap());
            let _ = std::fs::write(f, "");
        }
    }
}
/// O que se sabe sem perguntar de novo antes da hora.
fn due(saved: &str, now: u64) -> (bool, Option<&str>) {
    let mut l = saved.lines();
    let at = l.next().and_then(|t| t.parse::<u64>().ok()).unwrap_or(0);
    // Um relógio que andou para trás não cala o aviso para sempre.
    (now < at || now - at >= DAY, l.next().filter(|v| newer(v, VERSION)))
}
/// Numa thread à parte: a versão nova, se houver e se a pessoa quer saber.
pub fn whisper() -> Option<String> {
    if cfg!(debug_assertions) || !on() {
        return None;
    }
    let saved = std::fs::read_to_string(file("visto.txt")?).unwrap_or_default();
    let (ask, known) = due(&saved, now());
    if !ask {
        return known.map(str::to_string);
    }
    match look() {
        Ok(r) => r.map(|r| r.version).filter(|v| newer(v, VERSION)),
        Err(_) => {
            // Sem internet: tenta de novo só amanhã, sem esquecer o que já sabia.
            remember(known);
            known.map(str::to_string)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versoes() {
        assert!(newer("1.10.0", "1.9.9") && newer("v2.0.0", "1.9.9") && !newer("1.3.0", "1.3.0") && !newer("1.2.9", "1.3.0"));
        for v in ["", "1", "1.2", "1.2.3.4", "1.2.x", "9.9.9-beta"] {
            assert!(!newer(v, "0.0.1"), "{v}");
        }
        // O instalador escreve a mesma versão no Windows.
        // Todos os programas saem com a mesma versão, e o instalador lê a deles.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut n = 0;
        for d in std::fs::read_dir(root).unwrap().flatten() {
            if let Ok(s) = std::fs::read_to_string(d.path().join("Cargo.toml")) {
                assert!(s.replace("\r\n", "\n").contains(&format!("\nversion = \"{VERSION}\"\n")), "{:?}", d.path());
                n += 1;
            }
        }
        assert!(n > 25);
    }
    #[test]
    fn le_a_resposta() {
        let sum = "ab".repeat(32);
        let j = |tag: &str, url: &str, sum: &str| format!(r#"{{"tag_name":"{tag}","body":"- Novo: á","assets":[{{"name":"outro.zip"}},{{"name":"smooth-apps.zip","size":1234,"digest":"{sum}","browser_download_url":"{url}"}}]}}"#);
        let url = format!("{FROM}v1.4.0/smooth-apps.zip");
        let r = read(&j("v1.4.0", &url, &format!("sha256:{sum}"))).unwrap();
        assert_eq!((r.version.as_str(), r.size, r.notes.as_str(), &r.sum), ("1.4.0", 1234, "- Novo: á", &sum));
        // Nada que venha de outro lugar, sem conferência ou com número estranho.
        assert_eq!(read(&j("v1.4.0", "https://exemplo.com/smooth-apps.zip", &format!("sha256:{sum}"))), None);
        assert_eq!(read(&j("v1.4.0", &url, "")), None);
        assert_eq!(read(&j("v1.4.0", &url, "sha256:zz")), None);
        assert_eq!(read(&j("nova", &url, &format!("sha256:{sum}"))), None);
        assert_eq!(read("não é json"), None);
    }
    #[test]
    fn uma_vez_por_dia() {
        assert_eq!(due("", 5 * DAY), (true, None));
        assert_eq!(due("1000\n9.0.0", 1000 + DAY - 1), (false, Some("9.0.0")));
        assert_eq!(due("1000\n1.0.0", 1000 + DAY), (true, None));
        assert_eq!(due("9000\n", 1000), (true, None));
    }
}
