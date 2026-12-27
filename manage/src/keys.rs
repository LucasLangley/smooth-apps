//! As senhas que o Windows guarda para os programas e a rede. Só os nomes: a senha em si nunca é
//! lida, nem para mostrar, nem para copiar.
use crate::table::Line;
use crate::util::{join, text};
use smooth_base::files::when;
use smooth_base::tr;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Credentials::*;

pub fn line(kind: u32, target: &str, user: &str, stay: u32, note: &str, at: u64) -> Line {
    let mine = kind == CRED_TYPE_GENERIC.0;
    let group = if mine { tr!("Dos programas") } else { tr!("Do Windows e da rede") };
    let stay = match CRED_PERSIST(stay) {
        CRED_PERSIST_SESSION => tr!("Até sair da conta"),
        CRED_PERSIST_ENTERPRISE => tr!("Nos seus computadores da rede"),
        _ => tr!("Neste computador"),
    };
    let how = match CRED_TYPE(kind) {
        CRED_TYPE_GENERIC | CRED_TYPE_DOMAIN_PASSWORD => tr!("Senha"),
        CRED_TYPE_DOMAIN_CERTIFICATE | CRED_TYPE_GENERIC_CERTIFICATE => tr!("Certificado"),
        _ => tr!("Outro"),
    };
    let mut l = Line::new(format!("{kind}|{target}"), vec![target.into(), user.into(), when(at)]).group(group);
    l.nums = vec![0, 0, at];
    l.with(tr!("Usuário"), user).with(tr!("O que é"), how).with(tr!("Fica guardada"), stay).with(tr!("Anotação"), note)
}
pub fn load() -> Result<Vec<Line>> {
    unsafe {
        let (mut n, mut v) = (0, std::ptr::null_mut());
        match CredEnumerateW(None, None, &mut n, &mut v) {
            Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(vec![]),
            r => r?,
        }
        let mut out: Vec<Line> = std::slice::from_raw_parts(v, n as usize).iter().map(|c| &**c).map(|c| line(c.Type.0, &text(c.TargetName.0), &text(c.UserName.0), c.Persist.0, &text(c.Comment.0), join(c.LastWritten))).collect();
        CredFree(v as _);
        out.sort_by_key(|l| (l.id.starts_with("1|"), l.cells[0].to_lowercase()));
        Ok(out)
    }
}
pub fn delete(id: &str) -> Result<()> {
    let (kind, target) = id.split_once('|').ok_or(E_INVALIDARG)?;
    unsafe { CredDeleteW(&HSTRING::from(target), CRED_TYPE(kind.parse().map_err(|_| E_INVALIDARG)?), None) }
}
/// Guarda uma do Windows, usada ao entrar em outro computador da rede.
pub fn save(target: &str, user: &str, word: &str) -> Result<()> {
    unsafe {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (mut t, mut u, mut w) = (wide(target), wide(user), wide(word));
        let c = CREDENTIALW { Type: CRED_TYPE_DOMAIN_PASSWORD, TargetName: PWSTR(t.as_mut_ptr()), UserName: PWSTR(u.as_mut_ptr()), CredentialBlobSize: (w.len() as u32 - 1) * 2, CredentialBlob: w.as_mut_ptr() as _, Persist: CRED_PERSIST_LOCAL_MACHINE, ..Default::default() };
        let r = CredWriteW(&c, 0);
        w.iter_mut().for_each(|c| std::ptr::write_volatile(c, 0));
        r
    }
}
/// O endereço de um computador da rede, como a pessoa o escreve: com barras, ou sem.
pub fn address(s: &str) -> Option<String> {
    let s = s.trim().trim_start_matches('\\').split('\\').next().unwrap_or_default().trim();
    (!s.is_empty() && s.len() < 256 && !s.contains([' ', '/', '\0', '\r', '\n', '|'])).then(|| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn endereco_da_rede() {
        assert_eq!(address(r"\\servidor\fotos").as_deref(), Some("servidor"));
        assert_eq!((address(" 192.0.2.7 ").as_deref(), address("  "), address("a b")), (Some("192.0.2.7"), None, None));
    }
    /// Guarda uma de mentira, acha só ela na lista e apaga.
    #[test]
    #[ignore = "escreve no cofre do Windows e apaga em seguida"]
    fn guarda_acha_e_apaga() {
        let t = format!("smooth-teste-{}.invalid", std::process::id());
        save(&t, "ninguem", "nada").unwrap();
        let mine = |v: Vec<Line>| v.into_iter().find(|l| l.cells[0].contains(&t));
        let l = mine(load().unwrap());
        let gone = delete(&format!("2|{t}"));
        let l = l.expect("não apareceu na lista");
        assert!(l.cells[1].contains("ninguem") && l.id == format!("2|{t}"));
        gone.unwrap();
        assert!(mine(load().unwrap()).is_none());
    }
}
