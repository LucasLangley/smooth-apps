//! O que não se pode tirar, e o que costuma sobrar. Aqui só se olha: quem apaga é a pessoa.
use smooth_base::tr;
use crate::scan::{At, Tree};
use smooth_base::files::{places, plain};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};

pub const DAY: u64 = 864_000_000_000;
pub const MB: u64 = 1 << 20;

pub fn now() -> u64 {
    let t = unsafe { GetSystemTimeAsFileTime() };
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}
fn env(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from)
}
/// `a` é `b`, ou está dentro de `b`. Sem ligar para maiúsculas, como o Windows.
fn within(a: &Path, b: &Path) -> bool {
    let low = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    low(a).starts_with(low(b))
}

/// O que o Windows, a pessoa ou os programas precisam que continue no lugar.
pub struct Guard {
    /// Nem elas, nem nada dentro delas, com o motivo.
    all: Vec<(PathBuf, &'static str)>,
    /// Só a própria pasta; o que há dentro pode sair.
    own: Vec<PathBuf>,
}
const WINDOWS: &str = "Isso é do Windows e não pode sair daqui";
const PROGRAMS: &str = "Programas se tiram em Configurações → Aplicativos, para não deixar restos";
const PLACE: &str = "Essa pasta precisa continuar existindo; escolha o que há dentro dela";
impl Guard {
    pub fn new() -> Guard {
        let mut all: Vec<(PathBuf, &'static str)> = vec![];
        all.extend(["SystemRoot"].iter().filter_map(|k| env(k)).map(|p| (p, WINDOWS)));
        all.extend(["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"].iter().filter_map(|k| env(k)).map(|p| (p, PROGRAMS)));
        let mut own: Vec<PathBuf> = places().into_iter().map(|p| p.path).collect();
        own.extend(["ProgramData", "APPDATA", "LOCALAPPDATA", "TEMP", "TMP", "PUBLIC", "OneDrive"].iter().filter_map(|k| env(k)));
        if let Some(u) = env("USERPROFILE") {
            own.push(u.join("AppData"));
            own.push(u.join("AppData").join("LocalLow"));
        }
        Guard { all, own }
    }
    /// Por que não pode, ou nada se pode.
    pub fn why(&self, p: &Path) -> Option<&'static str> {
        let Some(name) = p.file_name() else { return Some(tr!("Um disco inteiro não vai para a Lixeira")) };
        let name = name.to_string_lossy().to_lowercase();
        // Na raiz de um disco moram as peças do Windows.
        if p.parent().is_some_and(|p| p.parent().is_none()) && ["windows", "users", "program files", "program files (x86)", "programdata", "recovery", "boot", "efi", "bootmgr", "pagefile.sys", "hiberfil.sys", "swapfile.sys", "dumpstack.log.tmp"].contains(&&*name) {
            return Some(WINDOWS);
        }
        if p.iter().any(|x| x.eq_ignore_ascii_case("$recycle.bin")) {
            return Some(tr!("Isso já está na Lixeira; ela se esvazia em Limpeza"));
        }
        if p.iter().any(|x| x.eq_ignore_ascii_case("system volume information")) {
            return Some(WINDOWS);
        }
        if let Some(a) = self.all.iter().find(|a| within(p, &a.0)) {
            return Some(a.1);
        }
        // Uma pasta que contém uma dessas levaria ela junto.
        if self.all.iter().any(|a| within(&a.0, p)) || self.own.iter().any(|o| within(o, p)) {
            return Some(PLACE);
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tip {
    pub icon: char,
    pub name: String,
    pub about: String,
    pub size: u64,
    pub paths: Vec<PathBuf>,
}

/// Quanto há na Lixeira: itens e tamanho.
pub fn bin() -> (u64, u64) {
    let mut q = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    if unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut q) }.is_err() {
        return (0, 0);
    }
    (q.i64NumItems.max(0) as u64, q.i64Size.max(0) as u64)
}

fn ago(t: u64, now: u64) -> String {
    match now.saturating_sub(t) / DAY {
        0 => tr!("mexida hoje").into(),
        1 => tr!("mexida ontem").into(),
        n @ 2..=59 => tr!("parada há {} dias", n),
        n @ 60..=729 => tr!("parada há {} meses", n / 30),
        n => tr!("parada há {} anos", n / 365),
    }
}
/// Pastas que os programas refazem sozinhos quando precisam.
fn again(t: &Tree, d: u32) -> Option<&'static str> {
    let x = &t.dirs[d as usize];
    let up = &t.dirs[x.up as usize];
    let beside = |n: &str| up.files.iter().any(|f| f.name.eq_ignore_ascii_case(n));
    Some(match &*x.name.to_lowercase() {
        "node_modules" if beside("package.json") => tr!("npm install refaz"),
        "target" if beside("Cargo.toml") => tr!("cargo build refaz"),
        ".next" | ".nuxt" | ".turbo" | ".parcel-cache" | ".svelte-kit" => tr!("o próximo build refaz"),
        "__pycache__" | ".pytest_cache" | ".mypy_cache" => tr!("o Python refaz"),
        "npm-cache" | "_cacache" => tr!("o npm baixa de novo o que precisar"),
        "caches" if up.name.eq_ignore_ascii_case(".gradle") => tr!("o Gradle baixa de novo o que precisar"),
        "cache" if up.name.eq_ignore_ascii_case("pip") => tr!("o pip baixa de novo o que precisar"),
        _ => return None,
    })
}

/// O que costuma sobrar, do maior para o menor. `least`: abaixo disso não vale a pena mostrar.
pub fn tips(t: &Tree, g: &Guard, least: u64) -> Vec<Tip> {
    let now = now();
    let mut out = vec![];
    if t.dirs.is_empty() {
        return out;
    }
    let mut todo = vec![0u32];
    while let Some(d) = todo.pop() {
        for k in &t.dirs[d as usize].dirs {
            let x = &t.dirs[*k as usize];
            if x.size < least {
                continue;
            }
            let Some(how) = again(t, *k) else {
                todo.push(*k);
                continue;
            };
            let p = t.path(At::Dir(*k));
            if g.why(&p).is_none() {
                let of = p.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                out.push(Tip { icon: '\u{E943}', name: tr!("{} de {}", x.name, of), about: format!("{how} · {}", ago(x.newest, now)), size: x.size, paths: vec![p] });
            }
        }
    }
    // O que ninguém tocou há dois dias na pasta de temporários.
    if let Some(At::Dir(d)) = env("TEMP").and_then(|p| t.find(&p)) {
        let v: Vec<At> = t.inside(d).into_iter().filter(|a| !matches!(a, At::Small(_)) && now.saturating_sub(t.time(*a)) > DAY * 2).collect();
        let size = v.iter().map(|a| t.size(*a)).sum();
        if size >= least {
            out.push(Tip { icon: '\u{E823}', name: tr!("Arquivos temporários").into(), about: tr!("{} itens parados há mais de 2 dias", v.len()), size, paths: v.iter().map(|a| t.path(*a)).collect() });
        }
    }
    // Instaladores e pacotes esquecidos em Downloads.
    if let Some(At::Dir(d)) = places().iter().find(|p| p.name == "Downloads").and_then(|p| t.find(&p.path)) {
        for (i, f) in t.dirs[d as usize].files.iter().enumerate() {
            let ext = plain(f.name.rsplit_once('.').map_or("", |e| e.1));
            if f.size >= least && now.saturating_sub(f.time) > DAY * 30 && ["exe", "msi", "msix", "iso", "zip", "rar", "7z"].contains(&&*ext) {
                out.push(Tip { icon: '\u{E896}', name: f.name.to_string(), about: tr!("baixado, {}", ago(f.time, now).replace("parada há", "parado há").replace("mexida ", "mexido ")), size: f.size, paths: vec![t.path(At::File(d, i as u32))] });
            }
        }
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.size));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::tests::{place, wait};

    #[test]
    fn protegidos() {
        let g = Guard::new();
        let home = env("USERPROFILE").unwrap();
        for p in ["C:\\", "C:\\Windows", "c:\\windows\\System32\\drivers", "C:\\Users", "C:\\pagefile.sys", "C:\\Program Files\\Algum", "C:\\$Recycle.Bin\\S-1", "D:\\Windows", "C:\\System Volume Information\\x"] {
            assert!(g.why(Path::new(p)).is_some(), "{p}");
        }
        for p in [home.clone(), home.join("AppData"), home.join("AppData/Local"), home.join("Downloads")] {
            assert!(g.why(&p).is_some(), "{p:?}");
        }
        for p in [home.join("Downloads").join("filme.mp4"), home.join("projeto"), home.join("AppData/Local/Temp/x"), PathBuf::from("C:\\jogos"), PathBuf::from("D:\\backup.zip"), PathBuf::from("C:\\WindowsVelho")] {
            assert_eq!(g.why(&p), None, "{p:?}");
        }
    }
    #[test]
    fn o_que_sobra() {
        let d = place("sobra");
        for (p, n) in [("loja/node_modules/a/i.js", 9000), ("loja/package.json", 10), ("motor/target/x.o", 7000), ("motor/Cargo.toml", 10), ("treino/target/alvo.png", 8000), ("solto/node_modules/i.js", 9000), ("pouco/node_modules/i.js", 5), ("pouco/package.json", 5)] {
            let p = d.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, vec![1; n]).unwrap();
        }
        let s = wait(&d);
        let v = tips(&s.tree(), &Guard::new(), 1000);
        // "target" sem Cargo.toml e "node_modules" sem package.json podem ser qualquer coisa.
        assert_eq!(v.iter().map(|t| (&*t.name, t.size)).collect::<Vec<_>>(), [("node_modules de loja", 9000), ("target de motor", 7000)]);
        assert_eq!(v[0].paths, [d.join("loja").join("node_modules")]);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
