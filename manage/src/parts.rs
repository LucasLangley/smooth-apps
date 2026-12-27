//! As partes do Windows que se ligam e desligam: Hyper-V, .NET 3.5, a área restrita…
use crate::table::{Dot, Line};
use crate::util::text;
use smooth_base::tr;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::*;
use windows::Win32::System::Wmi::*;

/// Deu certo, mas só vale depois de reiniciar.
pub const LATER: HRESULT = HRESULT(3010);

/// Para que serve cada um dos mais procurados; o Windows só dá o nome.
fn about(id: &str) -> &'static str {
    match id {
        "Microsoft-Hyper-V-All" | "Microsoft-Hyper-V" => tr!("Cria computadores virtuais dentro deste."),
        "Containers-DisposableClientVM" => tr!("Um Windows descartável, para abrir algo com desconfiança. Ao fechar, tudo o que foi feito nele some."),
        "Microsoft-Windows-Subsystem-Linux" => tr!("Roda programas de Linux dentro do Windows."),
        "VirtualMachinePlatform" => tr!("A base das máquinas virtuais. O Linux e outros programas precisam dela."),
        "HypervisorPlatform" => tr!("Deixa outros programas de máquina virtual usarem a do Windows."),
        "NetFx3" => tr!("Programas antigos pedem isto para abrir."),
        "SMB1Protocol" => tr!("O jeito antigo de compartilhar arquivos. Tem falhas de segurança conhecidas: ligue só se um aparelho velho precisar."),
        "TelnetClient" => tr!("Conversa com aparelhos de rede antigos pela linha de comando. Nada vai cifrado."),
        "TFTP" => tr!("Copia arquivos de aparelhos de rede antigos. Nada vai cifrado."),
        "Printing-PrintToPDFServices-Features" => tr!("A impressora que salva em PDF."),
        "WindowsMediaPlayer" => tr!("O tocador antigo do Windows, que outros programas ainda usam."),
        "DirectPlay" => tr!("Jogos bem antigos pedem isto."),
        "IIS-WebServerRole" => tr!("Um servidor de sites neste computador."),
        _ => "",
    }
}
/// `state`: 1 ligado, 2 desligado, 3 nem está no disco.
pub fn line(id: &str, name: &str, state: i32) -> Line {
    let s = match state {
        1 => tr!("Ligado"),
        2 => tr!("Desligado"),
        3 => tr!("Fora do disco"),
        _ => tr!("Não se sabe"),
    };
    let mut l = Line::new(id, vec![if name.is_empty() { id } else { name }.into(), s.into(), id.into()]).dot(if state == 1 { Dot::Good } else { Dot::Off });
    l.on = state == 1;
    l.with(tr!("Para que serve"), about(id)).with(tr!("Estado"), if state == 3 { tr!("Os arquivos não estão neste computador. Ao ligar, o Windows baixa da Microsoft.") } else { s }).with(tr!("Nome interno"), id)
}
pub fn load() -> Result<Vec<Line>> {
    unsafe {
        let ready = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let r = read();
        if ready {
            CoUninitialize();
        }
        r
    }
}
unsafe fn read() -> Result<Vec<Line>> {
    let at: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
    let none = BSTR::new();
    let s = at.ConnectServer(&BSTR::from(r"ROOT\CIMV2"), &none, &none, &none, 0, &none, None)?;
    // Autenticação e autorização padrão do Windows.
    CoSetProxyBlanket(&s, 10, 0, None, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
    let all = s.ExecQuery(&BSTR::from("WQL"), &BSTR::from("SELECT Name, Caption, InstallState FROM Win32_OptionalFeature"), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)?;
    let mut out = vec![];
    loop {
        let (mut one, mut n) = ([None], 0);
        all.Next(WBEM_INFINITE, &mut one, &mut n).ok()?;
        let Some(o) = one[0].take().filter(|_| n > 0) else { break };
        let get = |name: PCWSTR| {
            let mut v = VARIANT::default();
            let _ = o.Get(name, 0, &mut v, None, None);
            v
        };
        let word = |v: VARIANT| BSTR::try_from(&v).map(|b| text(b.as_ptr())).unwrap_or_default();
        let id = word(get(w!("Name")));
        if !id.is_empty() {
            out.push(line(&id, word(get(w!("Caption"))).trim(), i32::try_from(&get(w!("InstallState"))).unwrap_or(0)));
        }
    }
    out.sort_by_key(|l| smooth_base::files::plain(&l.cells[0]));
    Ok(out)
}
pub fn valid(id: &str) -> bool {
    !id.is_empty() && id.len() < 200 && id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}
/// Quem faz é o instalador de recursos do Windows, o mesmo da janela dele. Leva minutos.
pub fn set(id: &str, on: bool) -> Result<()> {
    use std::os::windows::process::CommandExt;
    if !valid(id) {
        return Err(E_INVALIDARG.into());
    }
    let mut b = [0u16; 260];
    let n = unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut b)) } as usize;
    let exe = std::path::Path::new(&String::from_utf16_lossy(&b[..n.min(260)])).join("Dism.exe");
    let mut c = std::process::Command::new(exe);
    c.args(["/online", "/norestart", "/quiet", if on { "/enable-feature" } else { "/disable-feature" }]).arg(format!("/featurename:{id}"));
    if on {
        c.arg("/all");
    }
    let r = c.creation_flags(0x0800_0000).status().map_err(|e| Error::from(HRESULT::from_win32(e.raw_os_error().unwrap_or(1) as u32)))?;
    match r.code() {
        Some(0) => Ok(()),
        Some(3010) => Err(LATER.into()),
        // Dele saem tanto códigos do Windows como números pequenos.
        Some(c) if c > 0 => Err(HRESULT::from_win32(c as u32).into()),
        Some(c) => Err(HRESULT(c).into()),
        None => Err(E_FAIL.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nomes_que_vao_para_o_instalador() {
        assert!(valid("Microsoft-Hyper-V-All") && !valid("") && !valid("a b") && !valid("x /all") && !valid("a\"b"));
        assert_eq!(set("x /y", true).unwrap_err().code(), E_INVALIDARG);
    }
    #[test]
    fn le_a_lista_do_windows() {
        let v = load().unwrap();
        assert!(v.len() > 20 && v.iter().all(|l| valid(&l.id)), "{}", v.len());
        assert!(v.iter().any(|l| l.id == "NetFx3" && l.cells[0] != l.id));
    }
}
