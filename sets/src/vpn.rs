//! As VPNs do Windows: a lista, criar, conectar e apagar. É a mesma lista que a tela do Windows mostra.
use smooth_base::tr;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::Rras::*;

/// Como o caminho até o servidor é feito, na ordem da escolha. PPTP fica de fora: é fácil de quebrar.
pub const WAYS: [u32; 4] = [VS_Default, VS_Ikev2Only, VS_SstpOnly, VS_L2tpOnly];
pub fn ways() -> [&'static str; 4] {
    [tr!("Automático"), "IKEv2", "SSTP", tr!("L2TP com chave")]
}
pub const L2TP: usize = 3;
fn way(n: u32) -> String {
    WAYS.iter().position(|w| *w == n).map_or_else(|| if n == VS_PptpOnly { "PPTP" } else { ways()[0] }, |i| ways()[i]).into()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vpn {
    pub name: String,
    /// O arquivo do Windows onde ela está guardada.
    book: String,
    pub server: String,
    pub way: String,
    pub on: bool,
    pub user: String,
    /// O Windows guarda a senha.
    pub kept: bool,
}
fn put<const N: usize>(s: &str) -> [u16; N] {
    let mut b = [0; N];
    s.encode_utf16().take(N - 1).zip(&mut b).for_each(|(c, b)| *b = c);
    b
}
fn cut(b: &[u16]) -> String {
    crate::sys::from_wide(b)
}
fn wipe(b: &mut [u16]) {
    b.iter_mut().for_each(|c| unsafe { std::ptr::write_volatile(c, 0) });
}
/// Os erros da VPN têm números e textos próprios.
fn done(n: u32) -> Result<()> {
    if n == 0 {
        return Ok(());
    }
    let mut b = [0u16; 512];
    if (600..1000).contains(&n) && unsafe { RasGetErrorStringW(n, &mut b) } == 0 {
        return Err(Error::new(HRESULT::from_win32(n), format!("{} ({n})", cut(&b).trim())));
    }
    Err(HRESULT::from_win32(n).into())
}
/// Onde ficam as desta pessoa.
pub fn home() -> String {
    let d = std::path::PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(r"Microsoft\Network\Connections\Pbk");
    let _ = std::fs::create_dir_all(&d);
    d.join("rasphone.pbk").to_string_lossy().into_owned()
}
/// A ficha de uma, ou, com o nome vazio, a em branco. O tamanho é o que este Windows usa.
fn card(book: &str, name: &str) -> Result<Vec<u8>> {
    let (b, n) = (HSTRING::from(book), HSTRING::from(name));
    let mut size = 0;
    unsafe {
        RasGetEntryPropertiesW(&b, &n, None, &mut size, None, None);
        let mut v = vec![0u8; (size as usize).max(size_of::<RASENTRYW>())];
        let e = v.as_mut_ptr() as *mut RASENTRYW;
        std::ptr::addr_of_mut!((*e).dwSize).write_unaligned(size);
        done(RasGetEntryPropertiesW(&b, &n, Some(e), &mut size, None, None))?;
        v.truncate((size as usize).max(size_of::<RASENTRYW>()));
        Ok(v)
    }
}
fn read(v: &[u8]) -> RASENTRYW {
    unsafe { (v.as_ptr() as *const RASENTRYW).read_unaligned() }
}
fn login(book: &str, name: &str, mask: u32) -> Option<RASCREDENTIALSW> {
    let mut c = RASCREDENTIALSW { dwSize: size_of::<RASCREDENTIALSW>() as u32, dwMask: mask, szUserName: [0; 257], szPassword: [0; 257], szDomain: [0; 16] };
    (unsafe { RasGetCredentialsW(&HSTRING::from(book), &HSTRING::from(name), &mut c) } == 0).then_some(c)
}
/// Guarda no Windows, que cifra.
fn remember(book: &str, name: &str, mask: u32, user: &str, secret: &str) -> Result<()> {
    let mut c = RASCREDENTIALSW { dwSize: size_of::<RASCREDENTIALSW>() as u32, dwMask: mask, szUserName: put(user), szPassword: put(secret), szDomain: [0; 16] };
    let r = done(unsafe { RasSetCredentialsW(&HSTRING::from(book), &HSTRING::from(name), &c, false) });
    wipe(&mut c.szPassword);
    r
}
/// As ligações abertas agora: qual é, o nome e o arquivo.
fn open() -> Vec<(HRASCONN, String, String)> {
    unsafe {
        let one = RASCONNW { dwSize: size_of::<RASCONNW>() as u32, ..std::mem::zeroed() };
        let mut v = vec![one; 16];
        let (mut size, mut n) = ((size_of::<RASCONNW>() * v.len()) as u32, 0);
        if RasEnumConnectionsW(Some(v.as_mut_ptr()), &mut size, &mut n) != 0 {
            return vec![];
        }
        v.truncate(n as usize);
        v.iter().map(|c| { let c = *c; (c.hrasconn, cut(&{ c.szEntryName }), cut(&{ c.szPhonebook })) }).collect()
    }
}
/// Todas, ou só as de um arquivo.
pub fn list(book: Option<&str>) -> Vec<Vpn> {
    let from = book.map(HSTRING::from);
    let from = from.as_ref().map_or(PCWSTR::null(), |b| PCWSTR(b.as_ptr()));
    let one = RASENTRYNAMEW { dwSize: size_of::<RASENTRYNAMEW>() as u32, szEntryName: [0; 257], dwFlags: 0, szPhonebookPath: [0; 261] };
    let mut v = vec![one; 64];
    let (mut size, mut n) = ((size_of::<RASENTRYNAMEW>() * v.len()) as u32, 0);
    if unsafe { RasEnumEntriesW(PCWSTR::null(), from, Some(v.as_mut_ptr()), &mut size, &mut n) } != 0 {
        return vec![];
    }
    v.truncate(n as usize);
    let live = open();
    v.iter()
        .filter_map(|e| {
            let (name, book) = (cut(&e.szEntryName), cut(&e.szPhonebookPath));
            let c = read(&card(&book, &name).ok()?);
            if c.dwType != RASET_Vpn {
                return None;
            }
            let c = login(&book, &name, RASCM_UserName | RASCM_Password).map(|mut l| {
                wipe(&mut l.szPassword);
                (cut(&l.szUserName), l.dwMask & RASCM_Password != 0)
            }).map(|l| (c, l)).unwrap_or((c, Default::default()));
            let (c, (user, kept)) = c;
            Some(Vpn { on: live.iter().any(|l| l.1 == name && l.2.eq_ignore_ascii_case(&book)), server: cut(&{ c.szLocalPhoneNumber }), way: way(c.dwVpnStrategy), name, book, user, kept })
        })
        .collect()
}
/// O que pode estar errado no que a pessoa escreveu.
#[derive(Debug, PartialEq)]
pub enum Wrong {
    Name,
    Taken,
    Server,
}
/// Um nome da internet ou um endereço, sem `https://` nem espaços.
pub fn server(s: &str) -> bool {
    !s.is_empty() && s.len() < 128 && !s.starts_with(['-', '.']) && s.chars().all(|c| c.is_alphanumeric() || ".-:[]_".contains(c)) && !s.contains("://")
}
pub fn check(book: &str, name: &str, to: &str) -> std::result::Result<(), Wrong> {
    if name.is_empty() || name.chars().count() > 128 {
        return Err(Wrong::Name);
    }
    match unsafe { RasValidateEntryNameW(&HSTRING::from(book), &HSTRING::from(name)) } {
        n if n == ERROR_ALREADY_EXISTS.0 => return Err(Wrong::Taken),
        n if n == ERROR_INVALID_NAME.0 => return Err(Wrong::Name),
        _ => {}
    }
    if server(to) { Ok(()) } else { Err(Wrong::Server) }
}
/// `kind` é a posição em `WAYS`; `key`, a chave do L2TP.
pub fn add(book: &str, name: &str, to: &str, kind: usize, key: &str) -> Result<()> {
    let mut v = card(book, "")?;
    let mut e = read(&v);
    // Tudo passa pela VPN, cifrado, e a senha nunca vai aberta.
    e.dwfOptions = RASEO_RemoteDefaultGateway | RASEO_RequireDataEncryption | RASEO_PreviewUserPw | RASEO_ShowDialingProgress;
    e.dwfOptions2 = RASEO2_IPv6RemoteDefaultGateway | RASEO2_ReconnectIfDropped | RASEO2_DontNegotiateMultilink;
    if WAYS[kind] == VS_Ikev2Only {
        // Usuário e senha no IKEv2 vão por EAP-MSCHAPv2.
        e.dwfOptions |= RASEO_RequireEAP;
        e.dwCustomAuthKey = 26;
    } else {
        e.dwfOptions |= RASEO_RequireMsCHAP2;
    }
    if WAYS[kind] == VS_L2tpOnly {
        e.dwfOptions2 |= RASEO2_UsePreSharedKey;
    }
    e.szLocalPhoneNumber = put(to);
    e.szDeviceType = put("vpn");
    e.dwfNetProtocols = RASNP_Ip | RASNP_Ipv6;
    e.dwFramingProtocol = 1;
    e.dwType = RASET_Vpn;
    e.dwEncryptionType = ET_Require;
    e.dwVpnStrategy = WAYS[kind];
    e.dwRedialCount = 3;
    e.dwRedialPause = 5;
    unsafe {
        (v.as_mut_ptr() as *mut RASENTRYW).write_unaligned(e);
        done(RasSetEntryPropertiesW(&HSTRING::from(book), &HSTRING::from(name), v.as_ptr() as _, e.dwSize, None, 0))?;
    }
    if WAYS[kind] == VS_L2tpOnly && !key.is_empty() {
        // Sem a chave ela não serve para nada.
        if let Err(e) = remember(book, name, RASCM_PreSharedKey, "", key) {
            let _ = drop_entry(book, name);
            return Err(e);
        }
    }
    Ok(())
}
fn drop_entry(book: &str, name: &str) -> Result<()> {
    done(unsafe { RasDeleteEntryW(&HSTRING::from(book), &HSTRING::from(name)) })
}
/// Demora: chamar de outra thread. Sem senha, vale a que o Windows guardou.
pub fn dial(v: &Vpn, user: &str, pass: &str, keep: bool) -> Result<()> {
    unsafe {
        let mut p = RASDIALPARAMSW { dwSize: size_of::<RASDIALPARAMSW>() as u32, ..std::mem::zeroed() };
        p.szEntryName = put(&v.name);
        p.szUserName = put(user);
        p.szPassword = put(pass);
        if pass.is_empty() {
            // Vem no lugar da senha um código que só o Windows sabe trocar por ela.
            if let Some(mut l) = login(&v.book, &v.name, RASCM_UserName | RASCM_Password | RASCM_Domain) {
                (p.szUserName, p.szPassword, p.szDomain) = (l.szUserName, l.szPassword, l.szDomain);
                wipe(&mut l.szPassword);
            }
        }
        let mut h = HRASCONN::default();
        let r = done(RasDialW(None, &HSTRING::from(v.book.as_str()), &p, 0, None, &mut h));
        let mut secret = p.szPassword;
        wipe(&mut secret);
        std::ptr::write_volatile(std::ptr::addr_of_mut!(p.szPassword), [0; 257]);
        if r.is_err() && !h.is_invalid() {
            hang(h);
        }
        r?;
    }
    if keep && !pass.is_empty() {
        remember(&v.book, &v.name, RASCM_UserName | RASCM_Password, user, pass)?;
    }
    Ok(())
}
/// Desliga e espera terminar, para o Windows não ficar com a porta presa.
fn hang(h: HRASCONN) {
    unsafe {
        RasHangUpW(h);
        for _ in 0..30 {
            let mut s = RASCONNSTATUSW { dwSize: size_of::<RASCONNSTATUSW>() as u32, ..std::mem::zeroed() };
            if RasGetConnectStatusW(h, &mut s) == ERROR_INVALID_HANDLE.0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}
pub fn leave(v: &Vpn) {
    open().into_iter().filter(|l| l.1 == v.name && l.2.eq_ignore_ascii_case(&v.book)).for_each(|l| hang(l.0));
}
/// Some da lista, com a senha guardada.
pub fn delete(v: &Vpn) -> Result<()> {
    leave(v);
    drop_entry(&v.book, &v.name)
}
/// Inventadas, para a versão de teste.
pub fn sample() -> Vec<Vpn> {
    let v = |name: &str, server: &str, i: usize, on, user: &str| Vpn { name: name.into(), book: String::new(), server: server.into(), way: ways()[i].into(), on, user: user.into(), kept: !user.is_empty() };
    vec![v("Escritório", "vpn.exemplo.com", 1, true, "ana"), v("Casa", "198.51.100.7", 3, false, "ana"), v("Faculdade", "vpn.faculdade.example", 0, false, "")]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enderecos() {
        assert!(server("vpn.exemplo.com") && server("198.51.100.7") && server("[2001:db8::1]"));
        assert!(!server("") && !server("https://vpn.exemplo.com") && !server("a b") && !server("-x"));
    }
    /// Num arquivo só do teste: nada aparece na lista do Windows.
    #[test]
    fn cria_le_e_apaga() {
        let d = std::env::temp_dir().join(format!("smooth-vpn-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let file = d.join("teste.pbk");
        std::fs::write(&file, "").unwrap();
        let book = file.to_string_lossy().into_owned();
        for (i, name) in ["Um", "Dois", "Três", "Quatro"].into_iter().enumerate() {
            assert_eq!(check(&book, name, "vpn.exemplo.com"), Ok(()));
            add(&book, name, "vpn.exemplo.com", i, if i == L2TP { "chave de exemplo" } else { "" }).unwrap();
        }
        assert_eq!(check(&book, "Um", "vpn.exemplo.com"), Err(Wrong::Taken));
        assert_eq!(check(&book, "", "vpn.exemplo.com"), Err(Wrong::Name));
        assert_eq!(check(&book, "Cinco", "http://x"), Err(Wrong::Server));
        let v = list(Some(&book));
        assert_eq!(v.iter().map(|v| (v.name.as_str(), v.way.as_str())).collect::<Vec<_>>(), [("Um", "Automático"), ("Dois", "IKEv2"), ("Três", "SSTP"), ("Quatro", "L2TP com chave")]);
        assert!(v.iter().all(|v| v.server == "vpn.exemplo.com" && !v.on && !v.kept && v.user.is_empty()));
        remember(&book, "Um", RASCM_UserName | RASCM_Password, "ana", "senha de exemplo").unwrap();
        let u = &list(Some(&book))[0];
        assert!(u.user == "ana" && u.kept, "{u:?}");
        // A senha não fica no arquivo nem volta para quem pergunta.
        let text = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).into_owned();
        assert!(!text.contains("senha de exemplo") && !text.contains("chave de exemplo"));
        v.iter().for_each(|v| delete(v).unwrap());
        assert!(list(Some(&book)).is_empty() && login(&book, "Um", RASCM_Password).is_none_or(|l| l.dwMask & RASCM_Password == 0));
        std::fs::remove_dir_all(&d).unwrap();
    }
    /// O nome `.invalid` nunca existe: a ligação tem de falhar com o motivo, e não deixar nada aberto.
    #[test]
    #[ignore = "usa o serviço de VPN do Windows por alguns segundos"]
    fn ligacao_que_nao_da() {
        let d = std::env::temp_dir().join(format!("smooth-vpn-d{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let book = d.join("teste.pbk").to_string_lossy().into_owned();
        std::fs::write(&book, "").unwrap();
        for i in 0..4 {
            let name = format!("Teste {i}");
            add(&book, &name, "vpn.invalid", i, "chave").unwrap();
            let v = list(Some(&book)).pop().unwrap();
            let r = dial(&v, "ana", "senha", false);
            println!("{}: {:?}", v.way, r.as_ref().map_err(|e| e.message()));
            assert!(r.is_err() && open().iter().all(|l| l.1 != name));
            delete(&v).unwrap();
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
