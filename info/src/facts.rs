//! Os detalhes que o próprio arquivo traz, e quem pode mexer nele.
use smooth_base::tr;
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::PropertiesSystem::*;

/// A lista do que mostrar de cada tipo, no registro dos tipos do Windows.
const FULL: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xc9944a21_a406_48fe_8225_aec7e24c211b), pid: 2 };
fn take(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}
/// Grupos de (nome, valor): imagem, som, origem… como o Windows os separa.
pub fn details(p: &Path) -> Vec<(String, Vec<(String, String)>)> {
    let run = || unsafe {
        let s: IPropertyStore = SHGetPropertyStoreFromParsingName(&HSTRING::from(p.as_os_str()), None, GPS_BESTEFFORT)?;
        // O tipo diz o que vale mostrar, e em que ordem.
        let plan = s.GetValue(&FULL)?.to_string();
        let plan = if plan.is_empty() { "prop:System.ItemTypeText;System.Size;System.DateModified".into() } else { plan };
        let mut list = std::ptr::null_mut();
        PSGetPropertyDescriptionListFromString(&HSTRING::from(plan), &IPropertyDescriptionList::IID, &mut list)?;
        let list = IPropertyDescriptionList::from_raw(list);
        let mut out: Vec<(String, Vec<(String, String)>)> = vec![];
        for i in 0..list.GetCount()? {
            let Ok(d) = list.GetAt::<IPropertyDescription>(i) else { continue };
            let mut k = PROPERTYKEY::default();
            d.GetPropertyKey(&mut k)?;
            let name = d.GetDisplayName().map(take).unwrap_or_default();
            if d.GetTypeFlags(PDTF_ISGROUP).is_ok_and(|f| f == PDTF_ISGROUP) {
                out.push((name, vec![]));
                continue;
            }
            let Ok(v) = s.GetValue(&k) else { continue };
            if v.is_empty() {
                continue;
            }
            let text = PSFormatForDisplayAlloc(&k, &v, PDFF_DEFAULT).map(take).unwrap_or_default();
            // O Windows põe marcas de direção em volta das datas.
            let text: String = text.chars().filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}')).collect();
            if !text.trim().is_empty() && !name.is_empty() {
                if out.is_empty() {
                    out.push((String::new(), vec![]));
                }
                out.last_mut().unwrap().1.push((name, text));
            }
        }
        out.retain(|g| !g.1.is_empty());
        Ok::<_, Error>(out)
    };
    run().unwrap_or_default()
}
#[derive(Clone, Debug, PartialEq)]
pub struct Right {
    pub who: String,
    pub what: &'static str,
    pub deny: bool,
    /// Vem da pasta de cima.
    pub given: bool,
}
unsafe fn name(sid: PSID) -> String {
    let (mut n, mut d) = ([0u16; 256], [0u16; 256]);
    let (mut a, mut b) = (256, 256);
    let mut kind = SID_NAME_USE::default();
    if LookupAccountSidW(None, sid, Some(PWSTR(n.as_mut_ptr())), &mut a, Some(PWSTR(d.as_mut_ptr())), &mut b, &mut kind).is_ok() {
        return String::from_utf16_lossy(&n[..a as usize]);
    }
    let mut s = PWSTR::null();
    if ConvertSidToStringSidW(sid, &mut s).is_ok() {
        let t = s.to_string().unwrap_or_default();
        let _ = LocalFree(Some(HLOCAL(s.0 as _)));
        return t;
    }
    tr!("Desconhecido").into()
}
/// O que a máscara do Windows deixa fazer, em palavras.
pub fn power(mask: u32) -> &'static str {
    // Os pedidos genéricos valem pelo que significam em arquivos.
    let mask = mask | if mask & 0x1000_0000 != 0 { 0x1f_01ff } else { 0 } | if mask & 0x8000_0000 != 0 { 0x12_0089 } else { 0 } | if mask & 0x4000_0000 != 0 { 0x12_0116 } else { 0 } | if mask & 0x2000_0000 != 0 { 0x12_00a0 } else { 0 };
    let has = |m: u32| mask & m == m;
    if has(0x1f_01ff) {
        tr!("Tudo")
    } else if has(0x13_01bf) {
        tr!("Ler, mudar e apagar")
    } else if has(0x12_0089 | 0x12_0116) {
        tr!("Ler e mudar")
    } else if has(0x12_00a9) {
        tr!("Ler e abrir")
    } else if has(0x12_0089) {
        tr!("Ler")
    } else if has(0x12_0116) {
        tr!("Mudar")
    } else {
        tr!("Permissões especiais")
    }
}
/// O dono e quem pode o quê. Só para ver.
pub fn rights(p: &Path) -> Result<(String, Vec<Right>)> {
    unsafe {
        let (mut owner, mut acl, mut sd) = (PSID::default(), std::ptr::null_mut::<ACL>(), PSECURITY_DESCRIPTOR::default());
        GetNamedSecurityInfoW(&HSTRING::from(p.as_os_str()), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, Some(&mut owner), None, Some(&mut acl), None, &mut sd).ok()?;
        let boss = name(owner);
        let mut out: Vec<Right> = vec![];
        if !acl.is_null() {
            for i in 0..(*acl).AceCount as u32 {
                let mut a = std::ptr::null_mut();
                if GetAce(acl, i, &mut a).is_err() {
                    continue;
                }
                let h = &*(a as *const ACE_HEADER);
                // 0 permite, 1 proíbe; os outros não são sobre quem abre o arquivo.
                if h.AceType > 1 || h.AceFlags as u32 & INHERIT_ONLY_ACE.0 != 0 {
                    continue;
                }
                let x = &*(a as *const ACCESS_ALLOWED_ACE);
                let r = Right { who: name(PSID(&x.SidStart as *const _ as _)), what: power(x.Mask), deny: h.AceType == 1, given: h.AceFlags as u32 & INHERITED_ACE.0 != 0 };
                if !out.contains(&r) {
                    out.push(r);
                }
            }
        }
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        Ok((boss, out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn permissoes_em_palavras() {
        assert_eq!([power(0x1f_01ff), power(0x13_01bf), power(0x12_00a9), power(0x12_0089), power(0x1000_0000), power(1)], [tr!("Tudo"), tr!("Ler, mudar e apagar"), tr!("Ler e abrir"), tr!("Ler"), tr!("Tudo"), tr!("Permissões especiais")]);
    }
    #[test]
    fn le_um_arquivo_de_verdade() {
        let p = std::env::temp_dir().join(format!("smooth-info-fatos-{}.txt", std::process::id()));
        std::fs::write(&p, "abc").unwrap();
        let (boss, v) = rights(&p).unwrap();
        assert!(!boss.is_empty() && !v.is_empty());
        std::fs::remove_file(p).unwrap();
    }
}
