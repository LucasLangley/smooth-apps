//! No lugar dos programas da Microsoft: quando o Windows abriria um deles e há um nosso, abre o
//! nosso. O programa de outra empresa que a pessoa escolheu continua abrindo.
use crate::ops::sibling;
use crate::tr;
use std::path::{Path, PathBuf};
use windows::core::{HSTRING, PWSTR};
use windows::Win32::UI::Shell::*;

/// (como o Windows chama o dele, o nosso)
const APPS: [(&str, &str); 8] = [
    ("microsoft.windowsnotepad_", "Notes"),
    ("microsoft.windows.photos_", "Photos"),
    ("microsoft.zunemusic_", "Play"),
    ("microsoft.zunevideo_", "Play"),
    ("microsoft.paint_", "Paint"),
    ("microsoft.windowsalarms_", "Clock"),
    ("microsoft.windowsterminal_", "Terminal"),
    ("microsoft.mediaplayer", "Play"),
];
const FILES: [(&str, &str); 7] = [("notepad.exe", "Notes"), ("wordpad.exe", "Write"), ("wab.exe", "People"), ("wmplayer.exe", "Play"), ("mspaint.exe", "Paint"), ("photoviewer.dll", "Photos"), ("fontview.exe", "Fonts")];
/// O que o Windows não sabe abrir sozinho, e um dos nossos sabe.
const KINDS: [(&str, &str); 8] = [("rtf", "Write"), ("docx", "Write"), ("vcf", "People"), ("ics", "Calendar"), ("heic", "Photos"), ("avif", "Photos"), ("flac", "Play"), ("mkv", "Play")];
const FILMS: [&str; 9] = ["mp4", "m4v", "mov", "mkv", "avi", "wmv", "webm", "m2ts", "3gp"];
/// O que o nosso programa de desenho abre.
const DRAWN: [&str; 11] = ["png", "jpg", "jpeg", "jpe", "jfif", "bmp", "dib", "gif", "tif", "tiff", "webp"];

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}
fn ask(what: ASSOCSTR, ext: &str, verb: &str) -> Option<String> {
    let mut b = [0u16; 1024];
    let mut n = b.len() as u32;
    let r = unsafe { AssocQueryStringW(ASSOCF_NONE, what, &HSTRING::from(format!(".{ext}")), &HSTRING::from(verb), Some(PWSTR(b.as_mut_ptr())), &mut n) };
    let s = String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]).to_lowercase();
    (r.is_ok() && !s.is_empty()).then_some(s)
}
/// Do programa que o Windows abriria, qual dos nossos faz o mesmo.
fn same(app: Option<&str>, exe: Option<&str>, ext: &str) -> Option<&'static str> {
    if let Some(n) = app.and_then(|a| APPS.iter().find(|x| a.starts_with(x.0))) {
        return Some(n.1);
    }
    let kind = || KINDS.iter().find(|x| x.0 == ext).map(|x| x.1);
    // O correio da Microsoft também se oferece para os eventos.
    if ext == "ics" && app.is_some_and(|a| a.starts_with("microsoft.outlookforwindows_")) {
        return kind();
    }
    let Some(name) = exe.and_then(|e| e.rsplit('\\').next()) else { return if app.is_none() { kind() } else { None } };
    // Ninguém abre este tipo: o Windows perguntaria com o quê.
    if name == "openwith.exe" {
        return kind();
    }
    if let Some(n) = FILES.iter().find(|x| x.0 == name) {
        return Some(n.1);
    }
    // O navegador da Microsoft é o leitor de PDF de quem nunca escolheu um.
    (name == "msedge.exe" && ext == "pdf").then_some("PDF")
}
/// O nosso que abre ou edita este arquivo no lugar do da Microsoft.
fn ours(p: &Path, verb: &str) -> Option<&'static str> {
    let e = ext(p);
    if e.is_empty() || p.is_dir() {
        return None;
    }
    same(ask(ASSOCSTR_APPID, &e, verb).as_deref(), ask(ASSOCSTR_EXECUTABLE, &e, verb).as_deref(), &e)
}
fn start(name: &str, v: &[PathBuf]) -> bool {
    sibling(name).is_some_and(|x| std::process::Command::new(x).args(v).spawn().is_ok())
}
/// Abre no nosso. `false`: quem abre é o Windows.
pub fn open(p: &Path) -> bool {
    p.is_file() && ours(p, "open").is_some_and(|n| start(n, &[p.to_path_buf()]))
}
/// Se este tipo é o próprio Windows que abre, ou ninguém: nenhum outro programa foi escolhido.
pub fn windows_own(p: &Path) -> bool {
    ask(ASSOCSTR_EXECUTABLE, &ext(p), "open").is_none_or(|e| ["explorer.exe", "openwith.exe", "isoburn.exe"].iter().any(|x| e.ends_with(x)))
}
/// O programa nosso que muda este arquivo: texto, documento ou imagem.
pub fn editor(p: &Path) -> Option<&'static str> {
    let e = ext(p);
    let n = if DRAWN.contains(&e.as_str()) {
        "Paint"
    } else if ours(p, "open") == Some("Write") {
        "Write"
    } else if ours(p, "open") == Some("Notes") || ours(p, "edit") == Some("Notes") {
        "Notes"
    } else {
        return None;
    };
    sibling(n).map(|_| n)
}

/// O que fazer com um item do menu do Windows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Swap {
    Keep,
    /// O nosso já faz isso em outro item.
    Drop,
    /// Abre o nosso; com `true`, o item passa a dizer o nome dele.
    To(&'static str, bool),
}
/// `verb` é o nome interno do item: uma palavra ou o código do programa que o pôs ali.
pub fn swap(verb: &str, v: &[PathBuf]) -> Swap {
    let Some(p) = v.first() else { return Swap::Keep };
    let all = |set: &[&str]| v.iter().all(|p| set.contains(&ext(p).as_str()));
    let to = |n: &'static str, says: bool| if sibling(n).is_some() { Swap::To(n, says) } else { Swap::Keep };
    let same = |verb: &str| ours(p, verb).filter(|n| v.iter().all(|p| ours(p, verb) == Some(n)));
    match verb.to_ascii_lowercase().as_str() {
        "{ca6cc9f1-867a-481e-951e-a28c5e4f01ea}" if v.iter().all(|p| p.is_file()) => to("Notes", true),
        "{2430f218-b743-4fd6-97bf-5c76541b4ae9}" if v.len() == 1 && all(&DRAWN) => to("Paint", true),
        // Editar uma foto é com o Paint, que tem o seu próprio item.
        "{bfe0e2a4-c70c-4ad7-ac3d-10d1ecebb5b4}" if v.len() == 1 && all(&DRAWN) && sibling("Paint").is_some() => Swap::Drop,
        "{8ab635f8-9a67-4698-ab99-784ad929f3b4}" if all(&FILMS) => to("Clip", true),
        "{9f156763-7844-4dc4-b2b1-901f640f5155}" if v.len() == 1 => to("Terminal", true),
        "openas" if v.iter().all(|p| p.is_file()) && sibling("Info").is_some() => Swap::To("Abrir com", false),
        "properties" if v.iter().all(|p| p.is_absolute()) && sibling("Info").is_some() => Swap::To("Propriedades", false),
        "open" => same("open").map_or(Swap::Keep, |n| to(n, false)),
        "edit" => same("edit").map_or(Swap::Keep, |n| to(n, true)),
        "play" if same("open") == Some("Play") => to("Play", true),
        "enqueue" if same("open") == Some("Play") && sibling("Play").is_some() => Swap::Drop,
        _ => Swap::Keep,
    }
}
/// O que o item trocado diz.
pub fn says(name: &str) -> String {
    match name {
        "Play" => tr!("Tocar no {}", "Smooth Play"),
        "Terminal" => tr!("Abrir no {}", "Smooth Terminal"),
        n => tr!("Editar no {}", format!("Smooth {n}")),
    }
}
pub fn run(name: &str, v: &[PathBuf]) -> bool {
    match name {
        "Abrir com" => crate::ops::open_with(Default::default(), v),
        "Propriedades" => return crate::ops::properties(Default::default(), v).is_ok(),
        n => return start(n, v),
    }
    true
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn so_troca_o_que_e_da_microsoft() {
        let f = |a, e, x| same(a, e, x);
        assert_eq!(f(Some("microsoft.windowsnotepad_8wekyb3d8bbwe!app"), None, "txt"), Some("Notes"));
        assert_eq!(f(None, Some(r"c:\windows\system32\notepad.exe"), "bat"), Some("Notes"));
        assert_eq!(f(None, Some(r"c:\program files (x86)\microsoft\edge\application\msedge.exe"), "pdf"), Some("PDF"));
        assert_eq!(f(None, Some(r"c:\program files (x86)\microsoft\edge\application\msedge.exe"), "html"), None);
        assert_eq!(f(None, Some(r"c:\programas\outro\editor.exe"), "txt"), None);
        assert_eq!(f(Some("videolan.vlc"), Some(r"c:\vlc\vlc.exe"), "mp4"), None);
        assert_eq!(f(None, None, "txt"), None);
        assert_eq!(f(None, Some(r"c:\windows\system32\openwith.exe"), "rtf"), Some("Write"));
        assert_eq!(f(None, Some(r"c:\windows\system32\openwith.exe"), "xyz"), None);
        assert_eq!(f(Some("outro.editor!app"), None, "docx"), None);
        assert_eq!(f(None, Some(r"c:\office\winword.exe"), "docx"), None);
        assert_eq!(f(Some("microsoft.outlookforwindows_8wekyb3d8bbwe!app"), Some(r"c:\olk.exe"), "ics"), Some("Calendar"));
    }
    #[test]
    fn pasta_e_nada_ficam_com_o_windows() {
        assert!(!open(Path::new("C:\\Windows")) && !open(Path::new("ms-settings:display")) && !open(Path::new("C:\\nao existe.txt")));
        assert_eq!(swap("open", &[]), Swap::Keep);
        assert_eq!(swap("properties", &[PathBuf::from("a.txt")]), Swap::Keep);
        assert_eq!(swap("open", &[PathBuf::from("a.exe")]), Swap::Keep);
    }
}
