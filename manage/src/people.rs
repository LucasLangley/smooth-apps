//! Contas do computador e certificados.
use crate::table::{Dot, Line};
use crate::util::{join, text};
use smooth_base::files::when;
use smooth_base::tr;
use windows::core::*;
use windows::Win32::NetworkManagement::NetManagement::*;
use windows::Win32::Security::Cryptography::*;

pub fn users() -> Result<Vec<Line>> {
    unsafe {
        let (mut b, mut n, mut all) = (std::ptr::null_mut(), 0, 0);
        let r = NetUserEnum(None, 2, FILTER_NORMAL_ACCOUNT, &mut b, u32::MAX, &mut n, &mut all, None);
        if r != 0 {
            return Err(HRESULT::from_win32(r).into());
        }
        let me = std::env::var("USERNAME").unwrap_or_default();
        let mut out = vec![];
        for u in std::slice::from_raw_parts(b as *const USER_INFO_2, n as usize) {
            let name = text(u.usri2_name.0);
            let off = u.usri2_flags.0 & UF_ACCOUNTDISABLE.0 != 0;
            let kind = match u.usri2_priv {
                USER_PRIV_ADMIN => tr!("Administrador"),
                USER_PRIV_GUEST => tr!("Convidado"),
                _ => tr!("Comum"),
            };
            let last = if u.usri2_last_logon == 0 { 0 } else { (u.usri2_last_logon as u64 + 11_644_473_600) * 10_000_000 };
            let mine = name.eq_ignore_ascii_case(&me);
            let mut l = Line::new(name.clone(), vec![name, kind.into(), if off { tr!("Desativada") } else if mine { tr!("Você") } else { tr!("Ativa") }.into(), when(last)]).dot(if off { Dot::Off } else { Dot::Good });
            l.nums = vec![0, 0, 0, last];
            l.nums.clear();
            out.push(l.with(tr!("Nome completo"), text(u.usri2_full_name.0)).with(tr!("O que é"), text(u.usri2_comment.0)).with(tr!("Senha"), if u.usri2_flags.0 & UF_PASSWD_NOTREQD.0 != 0 { tr!("Pode ficar sem") } else if u.usri2_flags.0 & UF_DONT_EXPIRE_PASSWD.0 != 0 { tr!("Não vence") } else { tr!("Vence") }).with(tr!("Entrou"), if u.usri2_num_logons == u32::MAX { String::new() } else { tr!("{} vezes", u.usri2_num_logons) }));
        }
        NetApiBufferFree(Some(b as _));
        out.sort_by_key(|l| (l.dot == Dot::Off, l.id.to_lowercase()));
        Ok(out)
    }
}

pub const STORES: [&str; 5] = ["MY", "Root", "CA", "TrustedPublisher", "Disallowed"];
pub fn store_name(s: &str) -> &'static str {
    match s {
        "MY" => tr!("Seus"),
        "Root" => tr!("Autoridades em que o Windows confia"),
        "CA" => tr!("Autoridades intermediárias"),
        "TrustedPublisher" => tr!("Fabricantes de confiança"),
        _ => tr!("Recusados"),
    }
}
unsafe fn name(c: *const CERT_CONTEXT, issuer: bool) -> String {
    let flags = if issuer { CERT_NAME_ISSUER_FLAG } else { 0 };
    let n = CertGetNameStringW(c, CERT_NAME_SIMPLE_DISPLAY_TYPE, flags, None, None);
    let mut b = vec![0u16; n as usize];
    CertGetNameStringW(c, CERT_NAME_SIMPLE_DISPLAY_TYPE, flags, None, Some(&mut b));
    crate::util::cut(&b)
}
unsafe fn print(c: *const CERT_CONTEXT) -> String {
    let mut b = [0u8; 20];
    let mut n = 20;
    let _ = CertGetCertificateContextProperty(c, CERT_SHA1_HASH_PROP_ID, Some(b.as_mut_ptr() as _), &mut n);
    b.iter().map(|b| format!("{b:02X}")).collect()
}
/// Passa por todos; `see` diz se quer parar.
unsafe fn each(store: &str, mut see: impl FnMut(*const CERT_CONTEXT) -> bool) -> Result<()> {
    let s = CertOpenSystemStoreW(None, &HSTRING::from(store))?;
    let mut c: *mut CERT_CONTEXT = std::ptr::null_mut();
    loop {
        c = CertEnumCertificatesInStore(s, (!c.is_null()).then_some(c as *const _));
        if c.is_null() {
            break;
        }
        if see(c) {
            let _ = CertFreeCertificateContext(Some(c));
            break;
        }
    }
    CertCloseStore(Some(s), 0)
}
pub fn certs() -> Result<Vec<Line>> {
    let now = unsafe { join(windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime()) };
    let mut out = vec![];
    for s in STORES {
        let mut v = vec![];
        unsafe {
            each(s, |c| {
                let i = &*(*c).pCertInfo;
                let (from, to) = (join(i.NotBefore), join(i.NotAfter));
                let old = to < now;
                let hash = print(c);
                let mut l = Line::new(format!("{s}|{hash}"), vec![name(c, false), name(c, true), when(to), if old { tr!("Vencido") } else { tr!("Vale") }.into()]).group(store_name(s)).dot(if s == "Disallowed" { Dot::Bad } else if old { Dot::Off } else { Dot::Good });
                l.nums = vec![];
                l = l.with(tr!("De"), when(from)).with(tr!("Até"), when(to)).with(tr!("Assinado com"), PCSTR(i.SignatureAlgorithm.pszObjId.0).to_string().map(|o| algorithm(&o).to_string()).unwrap_or_default());
                let serial = std::slice::from_raw_parts(i.SerialNumber.pbData, i.SerialNumber.cbData as usize);
                l = l.with(tr!("Número de série"), serial.iter().rev().map(|b| format!("{b:02X}")).collect::<String>()).with(tr!("Impressão digital"), hash);
                v.push(l);
                false
            })?;
        }
        v.sort_by_key(|l| smooth_base::files::plain(&l.cells[0]));
        out.extend(v);
    }
    Ok(out)
}
fn algorithm(oid: &str) -> &str {
    match oid {
        "1.2.840.113549.1.1.5" => "SHA-1, RSA",
        "1.2.840.113549.1.1.11" => "SHA-256, RSA",
        "1.2.840.113549.1.1.12" => "SHA-384, RSA",
        "1.2.840.113549.1.1.13" => "SHA-512, RSA",
        "1.2.840.113549.1.1.4" => "MD5, RSA",
        "1.2.840.10045.4.3.2" => "SHA-256, ECDSA",
        "1.2.840.10045.4.3.3" => "SHA-384, ECDSA",
        o => o,
    }
}
/// O certificado como está guardado, sem a chave secreta de quem o tem.
pub fn bytes(id: &str) -> Option<Vec<u8>> {
    let (s, hash) = id.split_once('|')?;
    let mut out = None;
    unsafe {
        each(s, |c| {
            let hit = print(c) == hash;
            if hit {
                out = Some(std::slice::from_raw_parts((*c).pbCertEncoded, (*c).cbCertEncoded as usize).to_vec());
            }
            hit
        })
        .ok()?;
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "lê contas e certificados deste computador e só diz quantos são"]
    fn le_contas_e_certificados() {
        let c = super::certs().unwrap();
        println!("{} contas, {} certificados; o primeiro tem {:?} bytes", super::users().unwrap().len(), c.len(), super::bytes(&c.last().unwrap().id).map(|b| b.len()));
    }
}
