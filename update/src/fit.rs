//! Trazer o pacote, conferir, fechar os programas abertos e chamar o instalador.
use smooth_base::tr;
use smooth_base::news::{Release, LARGEST, PACK};
use smooth_base::{net, shell, win};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use windows::core::*;
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

type Said<T> = std::result::Result<T, String>;

fn place() -> Said<PathBuf> {
    shell::folder("Smooth Update").map(|f| f.join("novo")).ok_or_else(|| tr!("O Windows não disse onde guardar arquivos").into())
}
/// O que sobrou de uma instalação que terminou.
pub fn clean() {
    if let Ok(f) = place() {
        let _ = std::fs::remove_dir_all(f);
    }
}
/// Baixa, confere e abre o pacote. `part` ouve quanto já veio e diz se continua.
pub fn bring(r: &Release, mut part: impl FnMut(f32) -> bool) -> Said<PathBuf> {
    let b = net::fetch(&r.url, LARGEST, |n| part((n as f32 / r.size as f32).min(1.0))).map_err(|e| if e.code() == ERROR_CANCELLED.into() { tr!("Parou").into() } else { tr!("Não consegui baixar: {}", e.message()) })?;
    if b.len() as u64 != r.size || net::sha256(&b).as_deref() != Some(&r.sum) {
        return Err(tr!("O que chegou não é igual ao que foi publicado. Nada foi trocado.").into());
    }
    unpack(&b, &place()?)
}
fn unpack(b: &[u8], to: &Path) -> Said<PathBuf> {
    let oops = |e: std::io::Error| tr!("Não consegui abrir o pacote: {}", e);
    match std::fs::remove_dir_all(to) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(oops(e)),
        _ => {}
    }
    std::fs::create_dir_all(to).map_err(oops)?;
    let zip = to.join(PACK);
    std::fs::write(&zip, b).map_err(oops)?;
    let dir = to.join("programas");
    std::fs::create_dir(&dir).map_err(oops)?;
    let a = smooth_zip::Archive::open(&zip).map_err(oops)?;
    a.extract(a.items.iter(), "", &dir, &mut |_| true).map_err(oops)?;
    drop(a);
    let _ = std::fs::remove_file(zip);
    if ["instalar.ps1", "Smooth Files.exe", "Smooth Update.exe"].iter().all(|f| dir.join(f).is_file()) { Ok(dir) } else { Err(tr!("O pacote veio incompleto. Nada foi trocado.").into()) }
}

fn home() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
}
/// Os programas Smooth abertos que saíram da mesma pasta que este: nome e processo. O Smooth Crew
/// que o Claude Code ou o Codex abriu não conta: não tem janela para fechar, e o instalador troca
/// o arquivo sem interromper a conversa de lá.
pub fn open() -> Vec<(String, u32)> {
    let Some(home) = home() else { return vec![] };
    let mut out = vec![];
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut go = Process32FirstW(s, &mut e).is_ok();
        while go {
            let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&e.szExeFile[..n]);
            if e.th32ProcessID != std::process::id() && name.starts_with("Smooth ") && path(e.th32ProcessID).is_some_and(|p| p.parent().is_some_and(|d| d.as_os_str().eq_ignore_ascii_case(&home))) && !(name == "Smooth Crew.exe" && line(e.th32ProcessID).is_some_and(|l| bridge(&l))) {
                out.push((name.trim_end_matches(".exe").to_string(), e.th32ProcessID));
            }
            go = Process32NextW(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
    }
    out
}
fn path(id: u32) -> Option<PathBuf> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let (mut b, mut n) = ([0u16; 1024], 1024u32);
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok().map(|_| PathBuf::from(String::from_utf16_lossy(&b[..n as usize])))
    }
}
/// Com o que um processo foi aberto.
fn line(id: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        // Alinhado como o texto do Windows pede: ele vem no começo, e as letras logo depois.
        let mut b = vec![0u64; 8200];
        let mut n = 0;
        let r = NtQueryInformationProcess(h, ProcessCommandLineInformation, b.as_mut_ptr() as _, (b.len() * 8) as u32, &mut n);
        let _ = CloseHandle(h);
        r.ok().ok()?;
        let s = &*(b.as_ptr() as *const UNICODE_STRING);
        (!s.Buffer.is_null()).then(|| String::from_utf16_lossy(std::slice::from_raw_parts(s.Buffer.0, s.Length as usize / 2)))
    }
}
fn bridge(line: &str) -> bool {
    let l = line.to_ascii_lowercase();
    let Some((_, rest)) = l.split_once(".exe") else { return false };
    rest.trim_start_matches('"').split_whitespace().next().is_some_and(|a| a.trim_matches('"') == "--mcp")
}
/// Os que trabalham no fundo: a pessoa espera que continuem depois.
pub fn behind(open: &[(String, u32)]) -> Vec<String> {
    let mut v: Vec<String> = open.iter().map(|o| o.0.clone()).filter(|n| ["Smooth Zones", "Smooth Desk", "Smooth Clock", "Smooth Crew"].contains(&n.as_str())).collect();
    v.sort();
    v.dedup();
    v
}
/// Pede que fechem. Nenhum é encerrado à força: quem tem algo sem salvar pergunta.
pub fn close(open: &[(String, u32)]) {
    unsafe extern "system" fn one(h: HWND, l: LPARAM) -> BOOL {
        let ids = &*(l.0 as *const Vec<u32>);
        let mut id = 0;
        let mut c = [0u16; 64];
        GetWindowThreadProcessId(h, Some(&mut id));
        let n = GetClassNameW(h, &mut c) as usize;
        // Só a janela do programa, e não as que o Windows cria por ele.
        if ids.contains(&id) && String::from_utf16_lossy(&c[..n]).starts_with("Smooth") {
            let _ = PostMessageW(Some(h), win::LEAVE, WPARAM(0), LPARAM(0));
        }
        TRUE
    }
    let ids: Vec<u32> = open.iter().map(|o| o.1).collect();
    unsafe {
        let _ = EnumWindows(Some(one), LPARAM(&ids as *const _ as _));
    }
}
/// O instalador do pacote novo espera este programa fechar, troca tudo e o abre de novo.
pub fn install(dir: &Path, again: &[String]) -> Said<()> {
    if cfg!(debug_assertions) {
        return Err(tr!("Nos testes nada é instalado").into());
    }
    let home = home().ok_or(tr!("Não sei onde os programas estão"))?;
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).ok_or(tr!("O Windows não disse onde está"))?;
    Command::new(root.join("System32\\WindowsPowerShell\\v1.0\\powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(dir.join("instalar.ps1"))
        .args(["-Atualizar", "-Espera", &std::process::id().to_string(), "-Destino"])
        .arg(home)
        .args(["-Reabrir", &again.join(",")])
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .map(drop)
        .map_err(|e| tr!("Não consegui abrir o instalador: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_ponte_nao_conta_como_aberta() {
        assert!(bridge(r#""C:\Programs\Smooth Apps\Smooth Crew.exe" --mcp claude"#));
        assert!(bridge(r#"C:\x\Smooth Crew.exe "--mcp" codex"#));
        for l in [r#""C:\x\Smooth Crew.exe""#, r#""C:\x\Smooth Crew.exe" --fundo"#, r#""C:\x\Smooth Crew.exe" --navegador --mcp"#, r#""C:\x\Smooth Crew.exe" --mcp-config"#, ""] {
            assert!(!bridge(l), "{l}");
        }
        assert!(line(std::process::id()).unwrap().contains("smooth_update"));
    }
    /// Baixa a versão publicada de verdade: precisa de internet.
    #[test]
    #[ignore]
    fn baixa_e_confere() {
        let mut r = smooth_base::news::look().unwrap().expect("há uma versão");
        let mut last = 0.0;
        // A 1.2.0 ainda não tem o Smooth Update; a partir da 1.3.0 o pacote passa inteiro.
        let got = bring(&r, |p| {
            last = p;
            true
        });
        assert_eq!(last, 1.0);
        println!("{} {got:?}", r.version);
        assert!(got.is_ok() || got == Err("O pacote veio incompleto. Nada foi trocado.".into()));
        r.sum = "00".repeat(32);
        assert!(bring(&r, |_| true).unwrap_err().contains("não é igual"));
        assert_eq!(bring(&r, |_| false).unwrap_err(), "Parou");
        clean();
    }
}
