//! Entender o que foi escrito e abrir, como a caixa Executar do Windows.
use smooth_base::files::plain;
use smooth_base::ops::sibling;
use smooth_base::tr;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// (nome para a pessoa, o que escrever, desenho)
pub type Tool = (fn() -> &'static str, &'static str, char);
macro_rules! n {
    ($s:literal) => {
        || tr!($s)
    };
}
pub const TOOLS: [Tool; 48] = [
    (n!("Prompt de Comando"), "cmd", '\u{E756}'),
    (n!("PowerShell"), "powershell", '\u{E756}'),
    (n!("Bloco de notas"), "notepad", '\u{E70F}'),
    (n!("Calculadora"), "calc", '\u{E8EF}'),
    (n!("Paint"), "mspaint", '\u{E771}'),
    (n!("Gerenciador de Tarefas"), "taskmgr", '\u{E9D9}'),
    (n!("Editor do Registro"), "regedit", '\u{E8F1}'),
    (n!("Serviços"), "services.msc", '\u{E9F5}'),
    (n!("Visualizador de Eventos"), "eventvwr", '\u{E7BA}'),
    (n!("Monitor de Confiabilidade"), "perfmon /rel", '\u{E95E}'),
    (n!("Informações do sistema"), "msinfo32", '\u{E977}'),
    (n!("Variáveis de ambiente"), "rundll32 sysdm.cpl,EditEnvironmentVariables", '\u{E943}'),
    (n!("Gerenciador de Dispositivos"), "devmgmt.msc", '\u{E772}'),
    (n!("Gerenciamento de Disco"), "diskmgmt.msc", '\u{EDA2}'),
    (n!("Gerenciamento do Computador"), "compmgmt.msc", '\u{E912}'),
    (n!("Agendador de Tarefas"), "taskschd.msc", '\u{E787}'),
    (n!("Firewall avançado"), "wf.msc", '\u{EA18}'),
    (n!("Segurança do Windows"), "windowsdefender:", '\u{EA18}'),
    (n!("Certificados"), "certmgr.msc", '\u{EB95}'),
    (n!("Políticas do computador"), "gpedit.msc", '\u{E8D7}'),
    (n!("Painel de Controle"), "control", '\u{E713}'),
    (n!("Programas e recursos"), "appwiz.cpl", '\u{E74C}'),
    (n!("Conexões de rede"), "ncpa.cpl", '\u{E839}'),
    (n!("Volume de cada programa"), "sndvol", '\u{E9E9}'),
    (n!("Som"), "mmsys.cpl", '\u{E767}'),
    (n!("Mouse"), "main.cpl", '\u{E962}'),
    (n!("Data e hora"), "timedate.cpl", '\u{E823}'),
    (n!("Região"), "intl.cpl", '\u{E774}'),
    (n!("Opções de energia"), "powercfg.cpl", '\u{E945}'),
    (n!("Propriedades do sistema"), "sysdm.cpl", '\u{E977}'),
    (n!("Configuração do sistema"), "msconfig", '\u{E9F5}'),
    (n!("Monitor de Recursos"), "resmon", '\u{E9D9}'),
    (n!("Monitor de Desempenho"), "perfmon", '\u{E9D9}'),
    (n!("Limpeza de Disco"), "cleanmgr", '\u{EA99}'),
    (n!("Desfragmentar unidades"), "dfrgui", '\u{EDA2}'),
    (n!("Diagnóstico do DirectX"), "dxdiag", '\u{E7F4}'),
    (n!("Versão do Windows"), "winver", '\u{E946}'),
    (n!("Teclado Virtual"), "osk", '\u{E765}'),
    (n!("Lupa"), "magnify", '\u{E8A3}'),
    (n!("Mapa de Caracteres"), "charmap", '\u{E8D2}'),
    (n!("Gravador de passos"), "psr", '\u{E7C8}'),
    (n!("Área de trabalho remota"), "mstsc", '\u{E8AF}'),
    (n!("Configurações"), "ms-settings:", '\u{E713}'),
    (n!("Pasta de inicialização"), "shell:startup", '\u{E8B7}'),
    (n!("Pasta dos programas instalados"), "shell:appsfolder", '\u{E8B7}'),
    (n!("Pasta temporária"), "%temp%", '\u{E8B7}'),
    (n!("Dados dos programas"), "%appdata%", '\u{E8B7}'),
    (n!("Lixeira"), "shell:recyclebinfolder", '\u{E74D}'),
];
/// O nosso que faz o mesmo que o do Windows, e com que pedido abre.
const OURS: [(&str, &str, &str); 59] = [
    ("shell:recyclebinfolder", "Bin", ""),
    ("notepad", "Notes", ""),
    ("write", "Write", ""),
    ("wordpad", "Write", ""),
    ("sndvol", "Mixer", ""),
    ("wab", "People", ""),
    ("fc", "Compare", ""),
    ("ping", "Net", "--resposta"),
    ("tracert", "Net", "--caminho"),
    ("nslookup", "Net", "--nomes"),
    ("calc", "Calc", ""),
    ("mspaint", "Paint", ""),
    ("pbrush", "Paint", ""),
    ("taskmgr", "Tasks", ""),
    ("explorer", "Files", ""),
    ("regedit", "Registry", ""),
    ("regedt32", "Registry", ""),
    ("services.msc", "Manage", "--servicos"),
    ("eventvwr", "Manage", "--eventos"),
    ("eventvwr.msc", "Manage", "--eventos"),
    ("msinfo32", "Manage", "--pc"),
    ("osk", "Keys", ""),
    ("magnify", "Lens", ""),
    ("charmap", "Fonts", "--caracteres"),
    ("snippingtool", "Snip", ""),
    ("cleanmgr", "Clean", ""),
    ("dfrgui", "Drives", ""),
    ("wfs", "Scan", ""),
    ("fontview", "Fonts", ""),
    ("psr", "Steps", ""),
    ("resmon", "Monitor", ""),
    ("perfmon", "Monitor", "--contadores"),
    ("perfmon /rel", "Manage", "--saude"),
    ("timedate.cpl", "Settings", "data"),
    ("intl.cpl", "Settings", "data"),
    ("ncpa.cpl", "Settings", "rede"),
    ("mmsys.cpl", "Settings", "som"),
    ("main.cpl", "Settings", "mouse"),
    ("powercfg.cpl", "Settings", "energia"),
    ("appwiz.cpl", "Settings", "programas"),
    ("sysdm.cpl", "Settings", "sistema"),
    ("desk.cpl", "Settings", "tela"),
    ("access.cpl", "Settings", "acessibilidade"),
    ("colorcpl", "Settings", "tela"),
    ("ms-settings:", "Settings", ""),
    ("winver", "Settings", "sistema"),
    ("windowsdefender:", "Guard", ""),
    ("wscui.cpl", "Guard", ""),
    // O console do Windows continua a um `mmc` de distância: `mmc devmgmt.msc`.
    ("diskmgmt.msc", "Manage", "--discos"),
    ("devmgmt.msc", "Manage", "--aparelhos"),
    ("hdwwiz.cpl", "Manage", "--aparelhos"),
    ("certmgr.msc", "Manage", "--certificados"),
    ("compmgmt.msc", "Manage", ""),
    ("taskschd.msc", "Manage", "--tarefas"),
    ("wf.msc", "Manage", "--firewall"),
    ("firewall.cpl", "Manage", "--firewall"),
    ("optionalfeatures", "Manage", "--recursos"),
    ("control printers", "Manage", "--impressoras"),
    ("rundll32 sysdm.cpl,editenvironmentvariables", "Manage", "--variaveis"),
];
#[derive(Debug, PartialEq)]
pub struct Want {
    pub file: String,
    pub args: String,
}
pub fn expand(s: &str) -> String {
    let mut b = vec![0u16; 32_768];
    let n = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(s), Some(&mut b)) } as usize;
    if n == 0 || n > b.len() { s.into() } else { String::from_utf16_lossy(&b[..n - 1]) }
}
/// Separa o programa do que vai para ele. `there` diz se um caminho existe.
pub fn split(s: &str, there: impl Fn(&str) -> bool) -> Want {
    let s = s.trim();
    let make = |a: &str, b: &str| Want { file: a.trim().into(), args: b.trim().into() };
    if let Some(r) = s.strip_prefix('"') {
        let (a, b) = r.split_once('"').unwrap_or((r, ""));
        return make(a, b);
    }
    // Um endereço vai inteiro, e um caminho com espaços vale mesmo sem aspas.
    let web = s.split_once("://").is_some_and(|x| x.0.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)));
    if web || there(s) {
        return make(s, "");
    }
    // Do primeiro espaço em diante, o primeiro corte que dá num arquivo de verdade.
    if s.contains('\\') || s.contains('/') {
        for (i, _) in s.match_indices(' ') {
            if there(&s[..i]) || there(&format!("{}.exe", &s[..i])) {
                return make(&s[..i], &s[i..]);
            }
        }
    }
    let (a, b) = s.split_once(' ').unwrap_or((s, ""));
    make(a, b)
}
/// O nosso programa para este pedido. Uma ferramenta do Windows com um pedido próprio, como `perfmon /rel`, vem antes
/// da mesma ferramenta sozinha. `true`: o pedido já foi entendido inteiro.
fn known(w: &Want) -> Option<(&'static str, &'static str, bool)> {
    let f = w.file.to_lowercase();
    let f = f.strip_suffix(".exe").unwrap_or(&f);
    let all = format!("{f} {}", w.args.to_lowercase());
    let find = |s: &str| OURS.iter().find(|o| o.0 == s);
    find(&all).map(|o| (o.1, o.2, true)).or_else(|| find(f).map(|o| (o.1, o.2, w.args.is_empty())))
}
/// Abre. `boss`: com a permissão do administrador.
pub fn run(h: HWND, s: &str, boss: bool) -> std::result::Result<(), String> {
    let w = split(&expand(s), |p| smooth_base::ops::exists(Path::new(p)) && Path::new(p).is_absolute());
    if w.file.is_empty() {
        return Ok(());
    }
    if cfg!(debug_assertions) {
        return if w.file == "naoexiste" { Err(lost(&w.file)) } else { Ok(()) };
    }
    let p = Path::new(&w.file);
    // Uma pasta abre no Files, e um arquivo no programa certo dele.
    if !boss && w.args.is_empty() && p.is_absolute() && p.is_dir() {
        smooth_base::ops::open_in("Files", p);
        return Ok(());
    }
    let mut verb = if boss { w!("runas") } else { PCWSTR::null() };
    let (mut file, mut args) = (w.file.clone(), w.args.clone());
    if let Some((n, more, whole)) = known(&w).filter(|o| sibling(o.0).is_some()) {
        // O pedido de um programa nosso não é igual ao do Windows, salvo o arquivo a abrir.
        if let Some(x) = sibling(n).filter(|_| whole || matches!(n, "Notes" | "Write" | "Paint" | "Files")) {
            file = x.to_string_lossy().into_owned();
            args = if more.is_empty() { args } else { more.into() };
            verb = if boss && n != "Files" { verb } else { PCWSTR::null() };
        }
    } else if !boss && w.args.is_empty() && p.is_absolute() && smooth_base::stand::open(p) {
        return Ok(());
    }
    let (f, a) = (HSTRING::from(&file), HSTRING::from(&args));
    let home = HSTRING::from(std::env::var("USERPROFILE").unwrap_or_default());
    let mut i = SHELLEXECUTEINFOW { cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC, hwnd: h, lpVerb: verb, lpFile: PCWSTR(f.as_ptr()), lpParameters: PCWSTR(a.as_ptr()), lpDirectory: PCWSTR(home.as_ptr()), nShow: SW_SHOWNORMAL.0, ..Default::default() };
    match unsafe { ShellExecuteExW(&mut i) } {
        Ok(()) => Ok(()),
        // A pessoa disse não quando o Windows pediu a permissão.
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Err(String::new()),
        Err(e) if [ERROR_FILE_NOT_FOUND.to_hresult(), ERROR_PATH_NOT_FOUND.to_hresult()].contains(&e.code()) => Err(lost(&w.file)),
        Err(e) => Err(e.message()),
    }
}
fn lost(s: &str) -> String {
    tr!("O Windows não achou “{}”. Confira se o nome está certo.", s)
}
/// O que já foi escrito na caixa do Windows, do mais novo para o mais velho.
pub fn past() -> Vec<String> {
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\RunMRU");
    let get = |n: &str| {
        let mut b = [0u16; 1024];
        let mut z = size_of_val(&b) as u32;
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, &HSTRING::from(n), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut z)) };
        r.is_ok().then(|| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]))
    };
    let order = get("MRUList").unwrap_or_default();
    order.chars().filter_map(|c| get(&c.to_string())).map(|s| s.trim_end_matches("\\1").to_string()).filter(|s| !s.trim().is_empty()).collect()
}
/// O caminho que está sendo escrito: o que há na pasta com esse começo.
pub fn complete(s: &str) -> Vec<(String, bool)> {
    let quoted = s.starts_with('"');
    let raw = s.trim_start_matches('"');
    let cut = match raw.rfind(['\\', '/']) {
        Some(i) => i + 1,
        None => return vec![],
    };
    let (dir, start) = raw.split_at(cut);
    let at = PathBuf::from(expand(dir));
    // Numa pasta da rede que não responde, a janela ficaria esperando.
    if !at.is_absolute() || at.to_string_lossy().starts_with(r"\\") {
        return vec![];
    }
    let start = plain(start);
    let Ok(all) = std::fs::read_dir(&at) else { return vec![] };
    let mut v: Vec<(String, bool)> = all.flatten().take(5000).filter_map(|e| {
        let n = e.file_name().to_string_lossy().into_owned();
        let hidden = { use std::os::windows::fs::MetadataExt; e.metadata().is_ok_and(|m| m.file_attributes() & 2 != 0) };
        (plain(&n).starts_with(&start) && (!hidden || !start.is_empty())).then(|| (n, e.path().is_dir()))
    }).collect();
    v.sort_by_key(|(n, d)| (!d, plain(n)));
    v.truncate(60);
    v.into_iter().map(|(n, d)| (format!("{}{dir}{n}{}", if quoted { "\"" } else { "" }, if d { "\\" } else { "" }), d)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separa_o_programa_dos_pedidos() {
        let there = |p: &str| [r"C:\Program Files\A B\x.exe", r"C:\Meus documentos"].contains(&p);
        let f = |s: &str| { let w = split(s, there); (w.file, w.args) };
        let is = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(f("  notepad  a b.txt "), is("notepad", "a b.txt"));
        assert_eq!(f(r#""C:\x y\z.exe" /a "b c""#), is(r"C:\x y\z.exe", r#"/a "b c""#));
        assert_eq!(f(r"C:\Program Files\A B\x.exe /q"), is(r"C:\Program Files\A B\x.exe", "/q"));
        assert_eq!(f(r"C:\Program Files\A B\x /q"), is(r"C:\Program Files\A B\x", "/q"));
        assert_eq!(f(r"C:\Meus documentos"), is(r"C:\Meus documentos", ""));
        assert_eq!(f("https://exemplo.com/a b"), is("https://exemplo.com/a b", ""));
        assert_eq!(f("rundll32 sysdm.cpl,EditEnvironmentVariables"), is("rundll32", "sysdm.cpl,EditEnvironmentVariables"));
        assert_eq!(f(""), is("", ""));
        assert_eq!(f("\""), is("", ""));
    }
    #[test]
    fn acha_o_nosso() {
        let f = |s: &str| known(&split(s, |_| false));
        assert_eq!(f("ncpa.cpl"), Some(("Settings", "rede", true)));
        assert_eq!(f("rundll32 sysdm.cpl,EditEnvironmentVariables"), Some(("Manage", "--variaveis", true)));
        assert_eq!(f("control printers"), Some(("Manage", "--impressoras", true)));
        // O que é do Windows continua com ele, e um pedido próprio também.
        assert!(f("mmc devmgmt.msc").is_none() && f("control").is_none() && f("ms-settings:about").is_none() && f("rundll32 shell32.dll,Outra").is_none());
        assert_eq!(f("PSR.exe"), Some(("Steps", "", true)));
        assert_eq!(f("shell:RecycleBinFolder"), Some(("Bin", "", true)));
        assert_eq!(f("perfmon /REL"), Some(("Manage", "--saude", true)));
        // O Monitor de Desempenho é outra coisa, e um pedido que não conhecemos fica com o Windows.
        assert_eq!(f("perfmon"), Some(("Monitor", "--contadores", true)));
        assert_eq!(f("ping exemplo.com"), Some(("Net", "--resposta", false)));
        assert_eq!(f("ping"), Some(("Net", "--resposta", true)));
    }
    #[test]
    fn completa_caminhos() {
        let d = std::env::temp_dir().join(format!("smooth-run-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Pasta á")).unwrap();
        std::fs::write(d.join("pasteis.txt"), "").unwrap();
        std::fs::write(d.join("outro.txt"), "").unwrap();
        let s = format!(r"{}\", d.display());
        assert_eq!(complete(&format!("{s}pas")), [(format!(r"{s}Pasta á\"), true), (format!("{s}pasteis.txt"), false)]);
        assert_eq!(complete(&format!("\"{s}OUT")), [(format!("\"{s}outro.txt"), false)]);
        assert_eq!((complete("notepad").len(), complete(r"\\longe\x").len(), complete(r"x\y").len()), (0, 0, 0));
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn variaveis() {
        assert!(expand(r"%SystemRoot%\x").to_lowercase().ends_with(r"windows\x"));
        assert_eq!(expand("sem nada"), "sem nada");
    }
}
