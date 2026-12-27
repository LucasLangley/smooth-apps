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
                    push(text(s.shi1_netname.0), s.shi1_type, text(s.shi1_remark.0), String::new(), None);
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
    #[ignore = "lê a rede deste computador e só diz quantos itens são"]
    fn le_a_rede() {
        println!("conexões {}, regras {}, compartilhadas {}, hosts {}, firewall {:?}", connections().unwrap().len(), firewall().unwrap().len(), shares().unwrap().len(), hosts().map_or(0, |v| v.len()), shields().map(|s| s.len()));
    }
}
