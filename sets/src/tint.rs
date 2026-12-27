//! O perfil de cor de cada tela: o arquivo que diz como as cores dela saem, para os programas de foto compensarem.
use crate::show::path;
use crate::sys::REAL;
use smooth_base::tr;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::ColorSystem::*;

/// Quantos cabem na lista.
const MOST: usize = 14;
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Tint {
    /// O arquivo, sem a pasta, e o nome que vem dentro dele.
    pub all: Vec<(String, String)>,
    /// O que vale agora; nenhum quer dizer o do próprio Windows.
    pub at: Option<usize>,
}
fn word(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
}
/// O nome de um perfil de tela. O de uma impressora ou de outro aparelho não serve aqui.
fn name(b: &[u8]) -> Option<String> {
    if b.get(12..16)? != b"mntr" || b.get(36..40)? != b"acsp" {
        return None;
    }
    let at = (0..word(b, 128)?.min(200)).map(|i| 132 + i * 12).find(|i| b.get(*i..i + 4) == Some(b"desc")).and_then(|i| word(b, i + 4));
    let own = at.and_then(|at| match b.get(at..at + 4)? {
        // O jeito antigo: um texto só, em inglês.
        b"desc" => {
            let n = word(b, at + 8)?;
            Some(String::from_utf8_lossy(b.get(at + 12..(at + 12).checked_add(n)?)?).into_owned())
        }
        // O novo: um texto por língua. O primeiro basta.
        b"mluc" => {
            let (n, from) = (word(b, at + 20)?, at.checked_add(word(b, at + 24)?)?);
            let w: Vec<u16> = b.get(from..from.checked_add(n)?)?.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            Some(String::from_utf16_lossy(&w))
        }
        _ => None,
    });
    Some(own.map(|s| s.trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string()).unwrap_or_default())
}
fn folder() -> Option<PathBuf> {
    let mut b = [0u16; 260];
    let mut n = size_of_val(&b) as u32;
    unsafe { GetColorDirectoryW(None, Some(PWSTR(b.as_mut_ptr())), &mut n) }.as_bool().then(|| crate::sys::from_wide(&b).into())
}
fn stem(p: &Path) -> String {
    p.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}
/// Os perfis de tela instalados, em ordem.
fn installed() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = folder()
        .and_then(|f| std::fs::read_dir(f).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("icm") || x.eq_ignore_ascii_case("icc")))
        .filter_map(|p| {
            let n = name(&std::fs::read(&p).ok()?)?;
            Some((p.file_name()?.to_string_lossy().into_owned(), if n.is_empty() { stem(&p) } else { n }))
        })
        .collect();
    v.sort_by_key(|x| x.1.to_lowercase());
    v
}
fn spot(dev: &str) -> Option<(LUID, u32)> {
    path(dev).map(|p| (p.sourceInfo.adapterId, p.sourceInfo.id))
}
pub fn read(dev: &str) -> Option<Tint> {
    let (gpu, id) = spot(dev)?;
    let now = unsafe {
        let who = ColorProfileGetDisplayUserScope(gpu, id).unwrap_or(WCS_PROFILE_MANAGEMENT_SCOPE_CURRENT_USER);
        ColorProfileGetDisplayDefault(who, gpu, id, CPT_ICC, CPST_STANDARD_DISPLAY_COLOR_MODE).ok().filter(|p| !p.is_null()).map(|p| {
            let s = p.to_string().unwrap_or_default();
            let _ = LocalFree(Some(HLOCAL(p.0 as _)));
            s
        })
    };
    let mut all = installed();
    let mut at = now.and_then(|n| all.iter().position(|x| x.0.eq_ignore_ascii_case(&n)));
    // O que vale não pode ficar de fora da lista curta.
    if let Some(i) = at.filter(|i| *i >= MOST) {
        all.swap(i, MOST - 1);
        at = Some(MOST - 1);
    }
    all.truncate(MOST);
    Some(Tint { all, at })
}
/// O Windows só olha a escolha da pessoa depois que ela pede para não usar a de todos.
fn mine(dev: &str) -> Result<()> {
    unsafe {
        let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        EnumDisplayDevicesW(&HSTRING::from(dev), 0, &mut d, 0).ok()?;
        // `mntr`, a classe dos monitores.
        WcsSetUsePerUserProfiles(PCWSTR(d.DeviceKey.as_ptr()), u32::from_be_bytes(*b"mntr"), true).ok()
    }
}
/// Passa a usar este perfil; `None` volta ao do Windows, tirando o que valia.
pub fn set(dev: &str, was: Option<&str>, to: Option<&str>) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    let (gpu, id) = spot(dev).ok_or_else(|| Error::from(E_FAIL))?;
    mine(dev)?;
    let who = WCS_PROFILE_MANAGEMENT_SCOPE_CURRENT_USER;
    unsafe {
        match (to, was) {
            (Some(f), _) => ColorProfileAddDisplayAssociation(who, &HSTRING::from(f), gpu, id, true, false),
            (None, Some(f)) => ColorProfileRemoveDisplayAssociation(who, &HSTRING::from(f), gpu, id, false),
            _ => Ok(()),
        }
    }
}
/// Copia o arquivo para a pasta dos perfis do Windows e devolve como ele ficou lá.
pub fn install(p: &Path) -> Result<String> {
    let bad = || Error::new(E_INVALIDARG, tr!("não é um perfil de cor de tela"));
    // Um perfil tem poucos quilobytes; nada de ler um vídeo escolhido por engano.
    if std::fs::metadata(p).map_or(true, |m| m.len() > 64 << 20) || std::fs::read(p).ok().and_then(|b| name(&b)).is_none() {
        return Err(bad());
    }
    let own = p.file_name().ok_or_else(bad)?.to_string_lossy().into_owned();
    if REAL {
        unsafe { InstallColorProfileW(None, &HSTRING::from(p)) }.ok()?;
    }
    Ok(own)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn made(kind: &[u8; 4], tag: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 128];
        b[12..16].copy_from_slice(kind);
        b[36..40].copy_from_slice(b"acsp");
        b.extend(1u32.to_be_bytes());
        b.extend(b"desc");
        b.extend(144u32.to_be_bytes());
        b.extend((tag.len() as u32).to_be_bytes());
        b.extend(tag);
        b
    }
    #[test]
    fn le_o_nome_do_perfil() {
        let mut old = b"desc\0\0\0\0\0\0\0\x05Mesa\0".to_vec();
        assert_eq!(name(&made(b"mntr", &old)).as_deref(), Some("Mesa"));
        assert_eq!(name(&made(b"prtr", &old)), None);
        // Um tamanho mentiroso não derruba o programa: fica sem nome.
        old[8] = 0xff;
        assert_eq!(name(&made(b"mntr", &old)).as_deref(), Some(""));
        let mut new = b"mluc\0\0\0\0\0\0\0\x01\0\0\0\x0cptBR\0\0\0\x06\0\0\0\x1c".to_vec();
        new.extend("Olá".encode_utf16().flat_map(u16::to_be_bytes));
        assert_eq!(name(&made(b"mntr", &new)).as_deref(), Some("Olá"));
        assert_eq!((name(&[]), name(&[0; 200])), (None, None));
    }
    #[test]
    fn so_instala_perfil_de_tela() {
        let d = std::env::temp_dir().join(format!("smooth-perfil-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (a, b) = (d.join("bom.icc"), d.join("ruim.icc"));
        std::fs::write(&a, made(b"mntr", b"desc\0\0\0\0\0\0\0\x02A\0")).unwrap();
        std::fs::write(&b, "nada").unwrap();
        assert_eq!((install(&a).unwrap(), install(&b).is_err()), ("bom.icc".to_string(), true));
        std::fs::remove_dir_all(&d).unwrap();
    }
    /// Só lê; não mostra o que achou.
    #[test]
    fn le_os_perfis_instalados() {
        for m in crate::sys::monitors() {
            let t = read(&m.dev).expect("perfis");
            assert!(!t.all.is_empty() && t.at.is_none_or(|i| i < t.all.len()));
        }
    }
}
