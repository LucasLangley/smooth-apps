//! O que os botões fazem. O que mexe no computador inteiro passa por uma cópia deste programa
//! aberta como administrador, que o Windows só abre se a pessoa deixar, e que faz uma coisa e sai.
use crate::util::text;
use crate::{devices, keys, net, parts, power, prints, services, tasks, vars};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

pub const DO: &str = "--faz";

/// Se já dá para fazer sem pedir, ou se só o administrador pode.
fn free(op: &[String]) -> bool {
    match op[0].as_str() {
        "impressora" | "documento" | "senha" => true,
        "variavel" => op.get(1).is_some_and(|id| id.starts_with("u:")),
        _ => false,
    }
}
fn apply(op: &[String]) -> Result<()> {
    let a = |i: usize| op.get(i).map(String::as_str).unwrap_or_default();
    match a(0) {
        "servico" => match a(1) {
            "iniciar" => services::start(a(2)),
            "parar" => services::stop(a(2)).map(|_| ()),
            "reiniciar" => services::restart(a(2)),
            how => services::set_start(a(2), how),
        },
        "aparelho" => match a(1) {
            "ligar" => devices::set(a(2), true),
            "desligar" => devices::set(a(2), false),
            "procurar" => devices::scan(),
            _ => Err(E_INVALIDARG.into()),
        },
        "tarefa" => tasks::act(a(2), a(1)),
        "impressora" => match a(1) {
            "preferir" => prints::favor(a(2)),
            what => prints::control(a(2), what),
        },
        "documento" => prints::cancel(a(1)),
        "senha" if op.len() == 5 && a(1) == "guardar" => keys::save(a(2), a(3), a(4)),
        "senha" if op.len() == 3 && a(1) == "apagar" => keys::delete(a(2)),
        "despertar" => power::set(a(2), a(1) == "ligar"),
        "recurso" => parts::set(a(2), a(1) == "ligar"),
        "regra" => net::set_rule(a(2), a(1) == "ligar"),
        "host" if op.len() == 3 => net::set_host(a(1), a(2)),
        "variavel" => vars::set(a(1), op.get(2).map(String::as_str)),
        _ => Err(E_INVALIDARG.into()),
    }
}
/// Um pedaço da linha de comando, do jeito que o Windows separa de volta.
fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    let mut bars = 0;
    for c in s.chars() {
        match c {
            '\\' => bars += 1,
            '"' => {
                o += &"\\".repeat(bars + 1);
                bars = 0;
            }
            _ => bars = 0,
        }
        o.push(c);
    }
    o + &"\\".repeat(bars) + "\""
}
/// A pessoa disse não quando o Windows perguntou.
pub fn refused(e: &Error) -> bool {
    e.code() == ERROR_CANCELLED.to_hresult()
}
fn raise(op: &[String]) -> Result<()> {
    unsafe {
        let exe = std::env::current_exe().map_err(|_| Error::from(E_FAIL))?;
        let file = HSTRING::from(exe.as_os_str());
        let with = HSTRING::from(std::iter::once(DO).chain(op.iter().map(String::as_str)).map(quote).collect::<Vec<_>>().join(" "));
        // Mais que isso o Windows corta.
        if with.len() > 32_000 {
            return Err(E_INVALIDARG.into());
        }
        let mut i = SHELLEXECUTEINFOW { cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOCLOSEPROCESS, lpVerb: w!("runas"), lpFile: PCWSTR(file.as_ptr()), lpParameters: PCWSTR(with.as_ptr()), nShow: SW_HIDE.0, ..Default::default() };
        ShellExecuteExW(&mut i)?;
        WaitForSingleObject(i.hProcess, INFINITE);
        let mut c = 0;
        let r = GetExitCodeProcess(i.hProcess, &mut c);
        let _ = CloseHandle(i.hProcess);
        r?;
        if c == 0 { Ok(()) } else { Err(HRESULT(c as i32).into()) }
    }
}
/// Demora: chamar de outra thread.
pub fn run(op: &[String]) -> Result<()> {
    // A versão de teste não muda o computador.
    if cfg!(debug_assertions) {
        std::thread::sleep(std::time::Duration::from_millis(400));
        return Ok(());
    }
    // Do Agendador, o que é da própria pessoa não precisa de administrador.
    if free(op) || op[0] == "tarefa" {
        match apply(op) {
            // Uma senha nunca vai para a linha de comando de outro programa.
            Err(e) if e.code() == E_ACCESSDENIED && op[0] != "senha" => {}
            r => return r,
        }
    }
    raise(op)
}
/// Na cópia aberta como administrador: faz e devolve o código para quem pediu.
pub fn serve(op: &[String]) -> i32 {
    if op.is_empty() || cfg!(debug_assertions) {
        return E_INVALIDARG.0;
    }
    match apply(op) {
        Ok(()) => 0,
        Err(e) if e.code().0 == 0 => E_FAIL.0,
        Err(e) => e.code().0,
    }
}
#[allow(dead_code)]
pub fn split(line: &str) -> Vec<String> {
    unsafe {
        let mut n = 0;
        let v = CommandLineToArgvW(&HSTRING::from(line), &mut n);
        let out = (0..n as usize).map(|i| text((*v.add(i)).0)).collect();
        let _ = LocalFree(Some(HLOCAL(v as _)));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linha_de_comando_vai_e_volta() {
        let all = ["prog", "a b", r#"diz "oi""#, r"C:\pasta com espaço\", r#"\\"fim\"#, "", "ção", r"a\\b", "%PATH%;C:\\x"];
        let line = all.iter().map(|s| quote(s)).collect::<Vec<_>>().join(" ");
        assert_eq!(split(&line), all);
    }
    #[test]
    fn a_versao_de_teste_nao_muda_nada() {
        assert_eq!(serve(&["servico".into(), "parar".into(), "Spooler".into()]), E_INVALIDARG.0);
        assert!(run(&["variavel".into(), "u:NADA".into(), "x".into()]).is_ok());
        assert!(crate::util::reg(windows::Win32::System::Registry::HKEY_CURRENT_USER, "Environment", "NADA").is_none());
    }
    #[test]
    fn quem_precisa_de_permissao() {
        let f = |v: &[&str]| free(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(f(&["variavel", "u:A", "1"]) && !f(&["variavel", "s:A", "1"]) && !f(&["servico", "parar", "x"]) && f(&["documento", "3|x"]) && f(&["senha", "apagar", "1|x"]) && !f(&["recurso", "ligar", "x"]));
        assert_eq!(apply(&["host".into(), "a".into()]).unwrap_err().code(), E_INVALIDARG);
        assert_eq!(apply(&["nada".into()]).unwrap_err().code(), E_INVALIDARG);
    }
}
