//! Rede: quem está conectado, o firewall, as pastas compartilhadas e o arquivo hosts.
use crate::table::{Dot, Line};
use crate::util::{leaf, program, text};
use smooth_base::tr;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::NetManagement::NetApiBufferFree;
use windows::Win32::NetworkManagement::WindowsFirewall::*;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::IEnumVARIANT;

struct Link {
    udp: bool,
    here: (IpAddr, u16),
    there: (IpAddr, u16),
    state: u32,
    pid: u32,
}
fn table(ask: impl Fn(Option<*mut core::ffi::c_void>, &mut u32) -> u32) -> Vec<u32> {
    let mut n = 0;
    ask(None, &mut n);
    // Entre uma pergunta e outra a lista pode crescer.
    for _ in 0..5 {
        let mut b = vec![0u32; n as usize / 4 + 1024];
        n = b.len() as u32 * 4;
        if ask(Some(b.as_mut_ptr() as _), &mut n) == 0 {
            return b;
        }
    }
    vec![0]
}
fn port(n: u32) -> u16 {
    u16::from_be(n as u16)
}
unsafe fn rows<T: Copy>(b: &[u32]) -> Vec<T> {
    std::slice::from_raw_parts(b.as_ptr().add(1) as *const T, b[0] as usize).to_vec()
}
fn links() -> Vec<Link> {
    let four = |a: u32| IpAddr::V4(Ipv4Addr::from(a.to_ne_bytes()));
    let six = |a: [u8; 16]| IpAddr::V6(Ipv6Addr::from(a));
    let (v4, v6) = (AF_INET.0 as u32, AF_INET6.0 as u32);
    let mut out = vec![];
    unsafe {
        for r in rows::<MIB_TCPROW_OWNER_PID>(&table(|b, n| GetExtendedTcpTable(b, n, false, v4, TCP_TABLE_OWNER_PID_ALL, 0))) {
            out.push(Link { udp: false, here: (four(r.dwLocalAddr), port(r.dwLocalPort)), there: (four(r.dwRemoteAddr), port(r.dwRemotePort)), state: r.dwState, pid: r.dwOwningPid });
        }
        for r in rows::<MIB_TCP6ROW_OWNER_PID>(&table(|b, n| GetExtendedTcpTable(b, n, false, v6, TCP_TABLE_OWNER_PID_ALL, 0))) {
            out.push(Link { udp: false, here: (six(r.ucLocalAddr), port(r.dwLocalPort)), there: (six(r.ucRemoteAddr), port(r.dwRemotePort)), state: r.dwState, pid: r.dwOwningPid });
        }
        for r in rows::<MIB_UDPROW_OWNER_PID>(&table(|b, n| GetExtendedUdpTable(b, n, false, v4, UDP_TABLE_OWNER_PID, 0))) {
            out.push(Link { udp: true, here: (four(r.dwLocalAddr), port(r.dwLocalPort)), there: (four(0), 0), state: 0, pid: r.dwOwningPid });
        }
        for r in rows::<MIB_UDP6ROW_OWNER_PID>(&table(|b, n| GetExtendedUdpTable(b, n, false, v6, UDP_TABLE_OWNER_PID, 0))) {
            out.push(Link { udp: true, here: (six(r.ucLocalAddr), port(r.dwLocalPort)), there: (six([0; 16]), 0), state: 0, pid: r.dwOwningPid });
        }
    }
    out
}
fn place((ip, port): (IpAddr, u16)) -> String {
    match ip {
        ip if ip.is_unspecified() && port == 0 => String::new(),
        ip if ip.is_unspecified() => tr!("qualquer rede, porta {}", port),
        IpAddr::V6(a) => format!("[{a}]:{port}"),
        a => format!("{a}:{port}"),
    }
}
pub fn connections() -> Result<Vec<Line>> {
    let mut names: HashMap<u32, Option<String>> = HashMap::new();
    let mut v = vec![];
    for l in links() {
        // Restos de conexões que já acabaram não são de ninguém.
        if l.pid == 0 {
            continue;
        }
        let path = names.entry(l.pid).or_insert_with(|| program(l.pid)).clone();
        let name = path.as_deref().map(|p| leaf(p).trim_end_matches(".exe").to_string()).unwrap_or_else(|| if l.pid == 4 { tr!("Windows").into() } else { tr!("Processo {}", l.pid) });
        let (state, dot) = match l.state {
            2 => (tr!("Esperando"), Dot::Off),
            5 => (tr!("Conectado"), Dot::Good),
            0 => ("", Dot::Off),
            _ => (tr!("Abrindo ou fechando"), Dot::Warn),
        };
        let kind = if l.udp { "UDP" } else { "TCP" };
        let far = place(l.there);
        let mut x = Line::new(format!("{kind}|{}|{far}|{}", place(l.here), l.pid), vec![name, state.into(), far, place(l.here), kind.into()]).dot(dot);
        x.on = l.state == 5;
        v.push(x.with(tr!("Programa"), path.unwrap_or_default()).with(tr!("Processo"), l.pid.to_string()));
    }
    v.sort_by_key(|l| (!l.on, smooth_base::files::plain(&l.cells[0])));
    v.dedup_by(|a, b| a.id == b.id);
    Ok(v)
}

unsafe fn policy() -> Result<INetFwPolicy2> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    CoCreateInstance(&NetFwPolicy2, None, CLSCTX_ALL)
}
unsafe fn rules(p: &INetFwPolicy2) -> Result<Vec<INetFwRule>> {
    let all: IEnumVARIANT = p.Rules()?._NewEnum()?.cast()?;
    let mut out = vec![];
    loop {
        let mut v = std::array::from_fn::<_, 32, _>(|_| Default::default());
        let mut n = 0;
        let _ = all.Next(&mut v, &mut n).ok();
        out.extend(v[..n as usize].iter().filter_map(|v| IDispatch::try_from(v).ok()?.cast::<INetFwRule>().ok()));
        if n == 0 {
            return Ok(out);
        }
    }
}
/// Regras não têm número, e os nomes se repetem: a chave junta o que as distingue.
unsafe fn key(r: &INetFwRule) -> String {
    let s = |v: Result<BSTR>| v.unwrap_or_default().to_string();
    [s(r.Name()), r.Direction().unwrap_or_default().0.to_string(), r.Action().unwrap_or_default().0.to_string(), r.Protocol().unwrap_or(0).to_string(), s(r.LocalPorts()), s(r.RemotePorts()), s(r.RemoteAddresses()), s(r.ApplicationName()), s(r.ServiceName()), r.Profiles().unwrap_or(0).to_string()].join("|")
}
pub fn firewall() -> Result<Vec<Line>> {
    unsafe {
        let p = policy()?;
        let mut out = vec![];
        for r in rules(&p)? {
            let s = |v: Result<BSTR>| v.unwrap_or_default().to_string();
            let (on, enters, allow) = (r.Enabled()?.as_bool(), r.Direction()? == NET_FW_RULE_DIR_IN, r.Action()? == NET_FW_ACTION_ALLOW);
            let proto = match r.Protocol().unwrap_or(256) {
                6 => "TCP".to_string(),
                17 => "UDP".into(),
                1 | 58 => "ICMP".into(),
                256 => tr!("Todos").into(),
                n => n.to_string(),
            };
            let (app, ports) = (s(r.ApplicationName()), s(r.LocalPorts()));
            let any = |s: String| if s == "*" { tr!("Todas").to_string() } else { s };
            let mut l = Line::new(key(&r), vec![s(r.Name()), if allow { tr!("Permite") } else { tr!("Bloqueia") }.into(), if on { tr!("Ligada") } else { tr!("Desligada") }.into(), leaf(&app).to_string(), any(ports.clone())]);
            l.on = on;
            l.dot = if !on { Dot::Off } else if allow { Dot::Good } else { Dot::Bad };
            l.group = if enters { tr!("Entrada") } else { tr!("Saída") }.into();
            let pr = r.Profiles().unwrap_or(0);
            let nets: Vec<&str> = [(NET_FW_PROFILE2_DOMAIN.0, tr!("domínio")), (NET_FW_PROFILE2_PRIVATE.0, tr!("privada")), (NET_FW_PROFILE2_PUBLIC.0, tr!("pública"))].into_iter().filter(|x| pr & x.0 != 0).map(|x| x.1).collect();
            // As que vêm com o Windows têm o nome do grupo guardado num arquivo dele, com uma arroba.
            if !s(r.Grouping()).starts_with('@') {
                l = l.with("", "sua");
            }
            out.push(l.with(tr!("O que faz"), s(r.Description())).with(tr!("Programa"), app).with(tr!("Serviço"), s(r.ServiceName())).with(tr!("Protocolo"), proto).with(tr!("Portas daqui"), any(ports)).with(tr!("Portas de lá"), any(s(r.RemotePorts()))).with(tr!("Endereços de lá"), any(s(r.RemoteAddresses()))).with(tr!("Em rede"), nets.join(", ")));
        }
        out.sort_by_key(|l| (l.group != tr!("Entrada"), !l.on, smooth_base::files::plain(&l.cells[0])));
        Ok(out)
    }
}
/// O firewall de cada tipo de rede: domínio, privada e pública.
pub fn shields() -> Option<[bool; 3]> {
    unsafe {
        let p = policy().ok()?;
        let on = |t| p.get_FirewallEnabled(t).map(|b| b.as_bool()).ok();
        Some([on(NET_FW_PROFILE2_DOMAIN)?, on(NET_FW_PROFILE2_PRIVATE)?, on(NET_FW_PROFILE2_PUBLIC)?])
    }
}
pub fn set_rule(id: &str, on: bool) -> Result<()> {
    unsafe {
        let mut any = false;
        for r in rules(&policy()?)? {
            if key(&r) == id {
                r.SetEnabled(VARIANT_BOOL::from(on))?;
                any = true;
            }
        }
        if any { Ok(()) } else { Err(E_INVALIDARG.into()) }
    }
}
/// As portas de um texto como "80, 443, 5000-5010", do jeito que o firewall escreve.
pub fn ports(s: &str) -> Option<String> {
    let one = |s: &str| s.trim().parse::<u16>().ok().filter(|n| *n > 0);
    let v: Option<Vec<String>> = s
        .split(',')
        .map(|s| match s.split_once('-') {
            Some((a, b)) => one(a).zip(one(b)).filter(|(a, b)| a < b).map(|(a, b)| format!("{a}-{b}")),
            None => one(s).map(|n| n.to_string()),
        })
        .collect();
    v.map(|v| v.join(","))
}
/// O programa de uma regra: o caminho inteiro de um .exe que existe.
pub fn app(s: &str) -> Option<PathBuf> {
    let p = PathBuf::from(s.trim().trim_matches('"'));
    (p.is_absolute() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) && p.is_file()).then_some(p)
}
/// Se o firewall aceita este nome.
pub fn rule_name(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty() && s.chars().count() <= 100 && !s.eq_ignore_ascii_case("all") && !s.starts_with('@') && !s.chars().any(|c| c.is_control() || c == '|')
}
/// As regras de um pedido, ainda fora do firewall. "bloquear" fecha a rede toda para um programa;
/// "permitir" deixa ele, ou uma porta, receber conexões, e só em rede privada ou de domínio.
unsafe fn draft(how: &str, name: &str, exe: &str, gates: &str) -> Result<Vec<INetFwRule>> {
    let bad = || Error::from(E_INVALIDARG);
    let name = name.trim();
    let exe = if exe.trim().is_empty() { None } else { Some(app(exe).ok_or_else(bad)?) };
    let gates = if gates.trim().is_empty() { None } else { Some(ports(gates).ok_or_else(bad)?) };
    let block = match how {
        "bloquear" if exe.is_some() && gates.is_none() => true,
        "permitir" if exe.is_some() || gates.is_some() => false,
        _ => return Err(bad()),
    };
    if !rule_name(name) {
        return Err(bad());
    }
    let any = NET_FW_IP_PROTOCOL_ANY.0;
    let all: Vec<(String, NET_FW_RULE_DIRECTION, i32)> = if block {
        vec![(tr!("{} (saída)", name), NET_FW_RULE_DIR_OUT, any), (tr!("{} (entrada)", name), NET_FW_RULE_DIR_IN, any)]
    } else if gates.is_some() {
        vec![(format!("{name} (TCP)"), NET_FW_RULE_DIR_IN, NET_FW_IP_PROTOCOL_TCP.0), (format!("{name} (UDP)"), NET_FW_RULE_DIR_IN, NET_FW_IP_PROTOCOL_UDP.0)]
    } else {
        vec![(name.to_string(), NET_FW_RULE_DIR_IN, any)]
    };
    all.into_iter()
        .map(|(n, dir, proto)| {
            let r: INetFwRule = CoCreateInstance(&NetFwRule, None, CLSCTX_ALL)?;
            r.SetName(&n.into())?;
            r.SetDescription(&BSTR::from(tr!("Criada no Smooth Manage")))?;
            if let Some(e) = &exe {
                r.SetApplicationName(&e.to_string_lossy().as_ref().into())?;
            }
            // O tipo vem antes das portas: sem ele o firewall não as aceita.
            r.SetProtocol(proto)?;
            if let Some(g) = &gates {
                r.SetLocalPorts(&g.as_str().into())?;
            }
            r.SetDirection(dir)?;
            r.SetAction(if block { NET_FW_ACTION_BLOCK } else { NET_FW_ACTION_ALLOW })?;
            r.SetProfiles(if block { NET_FW_PROFILE2_ALL.0 } else { NET_FW_PROFILE2_DOMAIN.0 | NET_FW_PROFILE2_PRIVATE.0 })?;
            r.SetEnabled(VARIANT_TRUE)?;
            Ok(r)
        })
        .collect()
}
pub fn make_rule(how: &str, name: &str, exe: &str, gates: &str) -> Result<()> {
    unsafe {
        let p = policy()?;
        let new = draft(how, name, exe, gates)?;
        let names = |v: &[INetFwRule]| v.iter().map(|r| r.Name().unwrap_or_default().to_string().to_lowercase()).collect::<Vec<_>>();
        let (old, mine) = (names(&rules(&p)?), names(&new));
        if mine.iter().any(|n| old.contains(n)) {
            return Err(ERROR_ALREADY_EXISTS.into());
        }
        let all = p.Rules()?;
        for (i, r) in new.iter().enumerate() {
            if let Err(e) = all.Add(r) {
                // Metade de um bloqueio engana: ou entram todas, ou nenhuma.
                for r in &new[..i] {
                    let _ = all.Remove(&r.Name()?);
                }
                return Err(e);
            }
        }
        Ok(())
    }
}
/// O Windows só apaga pelo nome, e nomes se repetem: antes ela ganha um que é só dela.
pub fn delete_rule(id: &str) -> Result<()> {
    unsafe {
        let p = policy()?;
        let mut any = false;
        for (i, r) in rules(&p)?.into_iter().enumerate() {
            if key(&r) != id {
                continue;
            }
            if r.Grouping().unwrap_or_default().to_string().starts_with('@') {
                return Err(E_ACCESSDENIED.into());
            }
            let (old, own) = (r.Name()?, BSTR::from(format!("smooth-{}-{i}", std::process::id())));
            r.SetName(&own)?;
            if let Err(e) = p.Rules()?.Remove(&own) {
                let _ = r.SetName(&old);
                return Err(e);
            }
            any = true;
        }
        if any { Ok(()) } else { Err(E_INVALIDARG.into()) }
    }
}

const SHARES: &str = r"SYSTEM\CurrentControlSet\Services\LanmanServer\Shares";
/// A pasta de uma compartilhada, de onde qualquer conta pode ler.
fn shared_path(name: &str) -> Option<String> {
    use windows::Win32::System::Registry::*;
    let mut n = 0u32;
    unsafe {
        let (k, v) = (HSTRING::from(SHARES), HSTRING::from(name));
        RegGetValueW(HKEY_LOCAL_MACHINE, &k, &v, RRF_RT_REG_MULTI_SZ, None, None, Some(&mut n)).ok().ok()?;
        let mut b = vec![0u16; n as usize / 2 + 2];
        RegGetValueW(HKEY_LOCAL_MACHINE, &k, &v, RRF_RT_REG_MULTI_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)).ok().ok()?;
        b.split(|c| *c == 0).find_map(|s| String::from_utf16_lossy(s).strip_prefix("Path=").map(str::to_string))
    }
}
/// Se dá para compartilhar esta pasta: uma daqui, e nunca um disco inteiro nem a do Windows.
pub fn shareable(s: &str) -> Option<PathBuf> {
    use std::path::{Component, Prefix};
    let p = PathBuf::from(s.trim().trim_matches('"').trim_end_matches('\\'));
    let local = matches!(p.components().next(), Some(Component::Prefix(x)) if matches!(x.kind(), Prefix::Disk(_)));
    let win = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase();
    let low = p.to_string_lossy().to_lowercase();
    let inside = low == win || low.starts_with(&format!("{win}\\"));
    let up = p.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir));
    (local && p.is_absolute() && p.parent().is_some() && !up && !inside && p.is_dir()).then_some(p)
}
/// Se a rede aceita este nome. Com `$` no fim ela ficaria escondida.
pub fn share_name(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty() && s.chars().count() <= 80 && !["pipe", "mailslot"].iter().any(|n| s.eq_ignore_ascii_case(n)) && !s.chars().any(|c| c.is_control() || r#""/\[]:|<>+=;,*?$"#.contains(c))
}
/// Quem pode: as contas deste computador ou da rede, com senha; nunca um convidado.
fn grant(change: bool) -> &'static str {
    if change { "D:(A;;0x1301bf;;;AU)" } else { "D:(A;;0x1200a9;;;AU)" }
}
pub fn share(name: &str, path: &str, how: &str) -> Result<()> {
    use windows::Win32::Security::Authorization::*;
    use windows::Win32::Security::PSECURITY_DESCRIPTOR;
    let bad = || Error::from(E_INVALIDARG);
    let dir = shareable(path).ok_or_else(bad)?;
    let change = match how {
        "ver" => false,
        "mudar" => true,
        _ => return Err(bad()),
    };
    if !share_name(name) {
        return Err(bad());
    }
    let (mut n, mut p) = (HSTRING::from(name.trim()).to_vec(), HSTRING::from(dir.as_path()).to_vec());
    n.push(0);
    p.push(0);
    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(grant(change)), SDDL_REVISION_1, &mut sd, None)?;
        let i = SHARE_INFO_502 { shi502_netname: PWSTR(n.as_mut_ptr()), shi502_type: STYPE_DISKTREE, shi502_max_uses: u32::MAX, shi502_path: PWSTR(p.as_mut_ptr()), shi502_security_descriptor: sd, ..Default::default() };
        let r = NetShareAdd(None, 502, &i as *const _ as _, None);
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        // 2118 é o "já existe" da rede, que o Windows não sabe explicar por este caminho.
        if r == 2118 { Err(ERROR_ALREADY_EXISTS.into()) } else { WIN32_ERROR(r).ok() }
    }
}
/// A pasta fica onde está; só deixa de aparecer na rede.
pub fn unshare(name: &str) -> Result<()> {
    if !share_name(name) {
        return Err(E_INVALIDARG.into());
    }
    unsafe { WIN32_ERROR(NetShareDel(None, &HSTRING::from(name), None)).ok() }
}
pub fn shares() -> Result<Vec<Line>> {
    unsafe {
        let mut out = vec![];
        // O nível 2 diz a pasta, mas só ao administrador.
        for level in [2u32, 1] {
            let (mut b, mut n, mut all) = (std::ptr::null_mut(), 0, 0);
            if NetShareEnum(None, level, &mut b, u32::MAX, &mut n, &mut all, None) != 0 || b.is_null() {
                continue;
            }
            let mut push = |name: String, kind: SHARE_TYPE, note: String, path: String, used: Option<u32>| {
                let hidden = name.ends_with('$');
                let mut l = Line::new(name.clone(), vec![name.clone(), path.clone(), note.clone(), used.map(|n| n.to_string()).unwrap_or_default()]).dot(if hidden { Dot::Off } else { Dot::Good });
                l.group = if hidden { tr!("Do próprio Windows") } else { tr!("Compartilhadas por você") }.into();
                l.on = kind.0 & 0xff == 0;
                out.push(l.with(tr!("Pasta"), path).with(tr!("Anotação"), note).with(tr!("Endereço na rede"), format!(r"\\{}\{name}", std::env::var("COMPUTERNAME").unwrap_or_default())));
            };
            if level == 2 {
                for s in std::slice::from_raw_parts(b as *const SHARE_INFO_2, n as usize) {
                    push(text(s.shi2_netname.0), s.shi2_type, text(s.shi2_remark.0), text(s.shi2_path.0), Some(s.shi2_current_uses));
                }
            } else {
                for s in std::slice::from_raw_parts(b as *const SHARE_INFO_1, n as usize) {
                    let n = text(s.shi1_netname.0);
                    let at = shared_path(&n).unwrap_or_default();
                    push(n, s.shi1_type, text(s.shi1_remark.0), at, None);
                }
            }
            NetApiBufferFree(Some(b as _));
            break;
        }
        out.sort_by_key(|l| (l.group == tr!("Do próprio Windows"), l.id.to_lowercase()));
        Ok(out)
    }
}

pub fn hosts_path() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join(r"System32\drivers\etc\hosts")
}
/// Uma linha do hosts: endereço, nomes, anotação e se vale. `None` se é só comentário.
pub fn host(line: &str) -> Option<(IpAddr, String, String, bool)> {
    let s = line.trim().trim_start_matches('\u{feff}');
    let (s, on) = match s.strip_prefix('#') {
        Some(r) => (r.trim_start_matches('#').trim(), false),
        None => (s, true),
    };
    let (s, note) = s.split_once('#').unwrap_or((s, ""));
    let mut w = s.split_whitespace();
    let ip: IpAddr = w.next()?.parse().ok()?;
    let names: Vec<&str> = w.collect();
    (!names.is_empty() && names.iter().all(|n| n.chars().all(|c| c.is_alphanumeric() || "._-".contains(c)))).then(|| (ip, names.join(" "), note.trim().to_string(), on))
}
pub fn hosts() -> Result<Vec<Line>> {
    let b = std::fs::read(hosts_path()).map_err(|e| Error::new(HRESULT::from_win32(e.raw_os_error().unwrap_or(2) as u32), e.to_string()))?;
    let s = String::from_utf8_lossy(&b);
    Ok(s.lines()
        .filter_map(|l| {
            let (ip, names, note, on) = host(l)?;
            let mut x = Line::new(l.trim(), vec![names, ip.to_string(), if on { tr!("Vale") } else { tr!("Desligado") }.into(), note]).dot(if on { Dot::Good } else { Dot::Off });
            x.on = on;
            Some(x)
        })
        .collect())
}
/// O arquivo com uma linha trocada. Sem `old`, a nova entra no fim; sem `new`, a velha sai.
pub fn swap(all: &str, old: &str, new: &str) -> Option<String> {
    let nl = if all.contains("\r\n") { "\r\n" } else { "\n" };
    let mut v: Vec<&str> = all.lines().collect();
    if old.is_empty() {
        v.push(new);
    } else {
        // Se a linha mudou enquanto a pergunta estava na tela, não mexe.
        let i = v.iter().position(|l| l.trim() == old)?;
        if new.is_empty() {
            v.remove(i);
        } else {
            v[i] = new;
        }
    }
    Some(v.join(nl) + nl)
}
pub fn set_host(old: &str, new: &str) -> Result<()> {
    let bad = || Error::from(E_INVALIDARG);
    if !new.is_empty() && host(new).is_none() || new.contains(['\r', '\n']) || old.is_empty() && new.is_empty() {
        return Err(bad());
    }
    let io = |e: std::io::Error| Error::from(HRESULT::from_win32(e.raw_os_error().unwrap_or(5) as u32));
    let p = hosts_path();
    let now = std::fs::read(&p).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(vec![]) } else { Err(e) }).map_err(io)?;
    let s = String::from_utf8(now.clone()).map_err(|_| bad())?;
    let next = swap(&s, old, new).ok_or_else(bad)?;
    std::fs::write(p.with_file_name("hosts.antes"), now).map_err(io)?;
    // No mesmo arquivo, para as permissões dele continuarem.
    std::fs::write(&p, next).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linhas_do_hosts() {
        let h = |s| host(s).map(|(ip, n, c, on)| format!("{ip} {n} [{c}] {on}"));
        assert_eq!(h("127.0.0.1  localhost teste.com # meu").as_deref(), Some("127.0.0.1 localhost teste.com [meu] true"));
        assert_eq!(h("#::1 localhost").as_deref(), Some("::1 localhost [] false"));
        assert_eq!(h("# Copyright (c) 1993-2009 Microsoft Corp."), None);
        assert_eq!(h("# For example: 102.54.94.97 rhino"), None);
        assert_eq!((h(""), h("127.0.0.1"), h("127.0.0.1 a/b")), (None, None, None));
    }
    #[test]
    fn troca_uma_linha_so() {
        let a = "# oi\r\n1.1.1.1 a\r\n2.2.2.2 b";
        assert_eq!(swap(a, "1.1.1.1 a", "#1.1.1.1 a").unwrap(), "# oi\r\n#1.1.1.1 a\r\n2.2.2.2 b\r\n");
        assert_eq!(swap(a, "2.2.2.2 b", "").unwrap(), "# oi\r\n1.1.1.1 a\r\n");
        assert_eq!(swap(a, "", "3.3.3.3 c").unwrap(), "# oi\r\n1.1.1.1 a\r\n2.2.2.2 b\r\n3.3.3.3 c\r\n");
        assert_eq!(swap(a, "9.9.9.9 z", "x"), None);
        assert_eq!(swap("", "", "3.3.3.3 c").unwrap(), "3.3.3.3 c\n");
    }
    #[test]
    fn regras_novas() {
        assert_eq!(ports("80, 443,5000-5010").as_deref(), Some("80,443,5000-5010"));
        assert!(["", "0", "a", "80,", "70000", "90-80", "80-80", "*"].iter().all(|s| ports(s).is_none()));
        assert!(rule_name("Jogo") && !["", " ", "ALL", "a|b", "@x"].iter().any(|s| rule_name(s)));
        let exe = std::env::current_exe().unwrap().display().to_string();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let d = |how, exe: &str, g| draft(how, "Exemplo", exe, g);
            // Nada disto entra no firewall: são só os papéis preenchidos.
            let v = d("bloquear", &exe, "").unwrap();
            assert_eq!(v.len(), 2);
            for r in &v {
                assert!(r.Action().unwrap() == NET_FW_ACTION_BLOCK && r.Profiles().unwrap() == NET_FW_PROFILE2_ALL.0 && r.Enabled().unwrap().as_bool());
                assert!(r.ApplicationName().unwrap().to_string().eq_ignore_ascii_case(&exe));
            }
            assert!(v[0].Direction().unwrap() == NET_FW_RULE_DIR_OUT && v[1].Direction().unwrap() == NET_FW_RULE_DIR_IN);
            let v = d("permitir", "", "80, 443").unwrap();
            assert_eq!(v.iter().map(|r| (r.Protocol().unwrap(), r.LocalPorts().unwrap().to_string())).collect::<Vec<_>>(), [(6, "80,443".to_string()), (17, "80,443".into())]);
            // Numa rede pública continua fechado.
            assert!(v.iter().all(|r| r.Profiles().unwrap() & NET_FW_PROFILE2_PUBLIC.0 == 0 && r.Direction().unwrap() == NET_FW_RULE_DIR_IN));
            assert_eq!(d("permitir", &exe, "").unwrap().len(), 1);
            // Abrir tudo para todos, ou fechar sem dizer quem, não existe.
            assert!(d("permitir", "", "").is_err() && d("bloquear", "", "").is_err() && d("bloquear", "", "80").is_err() && d("bloquear", r"C:\nao\existe.exe", "").is_err() && d("outra", &exe, "").is_err());
        }
    }
    #[test]
    fn pastas_que_se_compartilham() {
        let t = std::env::temp_dir();
        let t = t.to_str().unwrap();
        assert!(shareable(t).is_some() && shareable(&format!("\"{t}\"")).is_some());
        let win = std::env::var("SystemRoot").unwrap();
        assert!([win.as_str(), &format!("{win}\\System32"), "C:\\", "C:", "", "pasta", r"\\outro\pasta", &format!("{t}\\..")].iter().all(|s| shareable(s).is_none()));
        assert!(share_name("Filmes de casa") && !["", "ADMIN$", "a/b", "pipe", "a:b"].iter().any(|s| share_name(s)));
        assert!([share("a$", t, "ver"), share("a", "C:\\", "ver"), share("a", t, "tudo"), unshare("C$"), unshare("")].into_iter().all(|r| r.unwrap_err().code() == E_INVALIDARG));
    }
    #[test]
    #[ignore = "lê a rede deste computador e só diz quantos itens são"]
    fn le_a_rede() {
        println!("conexões {}, regras {}, compartilhadas {}, hosts {}, firewall {:?}", connections().unwrap().len(), firewall().unwrap().len(), shares().unwrap().len(), hosts().map_or(0, |v| v.len()), shields().map(|s| s.len()));
    }
}
