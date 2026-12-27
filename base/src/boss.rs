//! O que só o administrador muda. Uma cópia do programa abre com a permissão, que o Windows só dá se
//! a pessoa deixar; faz uma coisa e sai.
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// O primeiro pedido dessa cópia; o resto é o que ela deve fazer.
pub const DO: &str = "--faz";

/// Um pedaço da linha de comando, do jeito que o Windows separa de volta.
pub fn quote(s: &str) -> String {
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
pub fn split(line: &str) -> Vec<String> {
    unsafe {
        let mut n = 0;
        let v = CommandLineToArgvW(&HSTRING::from(line), &mut n);
        let out = (0..n as usize).map(|i| (*v.add(i)).to_string().unwrap_or_default()).collect();
        let _ = LocalFree(Some(HLOCAL(v as _)));
        out
    }
}
/// A pessoa disse não quando o Windows perguntou.
pub fn refused(e: &Error) -> bool {
    e.code() == ERROR_CANCELLED.to_hresult()
}
/// Abre a cópia e espera ela terminar: chamar de outra thread.
pub fn raise(op: &[String]) -> Result<()> {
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
/// Na cópia: o código que volta para quem pediu.
pub fn code(r: Result<()>) -> i32 {
    match r {
        Ok(()) => 0,
        Err(e) if e.code().0 == 0 => E_FAIL.0,
        Err(e) => e.code().0,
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
        assert_eq!((code(Ok(())), code(Err(E_INVALIDARG.into()))), (0, E_INVALIDARG.0));
    }
}
