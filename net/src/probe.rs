//! Perguntas à rede: resposta, caminho e nomes. A versão de teste inventa tudo e não manda nada.
use smooth_base::tr;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::Dns::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinSock::*;

pub const TEST: bool = cfg!(debug_assertions);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Echo {
    /// Chegou a quem se queria, em tantos milésimos de segundo.
    There(f32),
    /// Parou no meio do caminho, neste aparelho.
    Midway(IpAddr, f32),
    Lost,
}
/// Do que a pessoa escreveu ou colou, o nome do computador: sem `https://`, porta nem página.
pub fn clean(s: &str) -> String {
    let s = s.trim();
    let s = s.split_once("://").map_or(s, |x| x.1);
    let s = s.split(['/', '?', '#']).next().unwrap_or_default();
    let s = s.rsplit('@').next().unwrap_or_default();
    if let Some(v6) = s.strip_prefix('[').and_then(|s| s.split(']').next()) {
        return v6.into();
    }
    // Um só dois-pontos é porta; vários são um endereço IPv6.
    if s.matches(':').count() == 1 { s.split(':').next().unwrap_or_default().into() } else { s.into() }
}
pub fn find(name: &str) -> Result<IpAddr, String> {
    if let Ok(ip) = name.parse() {
        return Ok(ip);
    }
    if TEST {
        return Ok(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 80)));
    }
    let all: Vec<IpAddr> = (name, 0).to_socket_addrs().map(|v| v.map(|a| a.ip()).collect()).unwrap_or_default();
    // O endereço antigo responde em mais redes.
    all.iter().find(|a| a.is_ipv4()).or(all.first()).copied().ok_or_else(|| tr!("Não achei esse endereço").into())
}
pub fn echo(to: IpAddr, ttl: u8, wait: u32, turn: u32) -> Echo {
    if !TEST {
        return real_echo(to, ttl, wait);
    }
    std::thread::sleep(Duration::from_millis(15));
    let wave = ((turn * 37) % 17) as f32 * 0.6;
    match ttl {
        3 => Echo::Lost,
        1..=8 => Echo::Midway(IpAddr::V4(if ttl < 2 { Ipv4Addr::new(192, 0, 2, 1) } else { Ipv4Addr::new(198, 51, 100, ttl * 7) }), [0.0, 0.6, 4.2, 0.0, 9.8, 11.0, 12.4, 31.0, 30.2][ttl as usize] + wave * 0.2),
        _ if turn % 23 == 11 => Echo::Lost,
        _ => Echo::There(28.0 + wave + if turn % 19 == 7 { 41.0 } else { 0.0 }),
    }
}
struct Icmp(HANDLE);
impl Drop for Icmp {
    fn drop(&mut self) {
        unsafe {
            let _ = IcmpCloseHandle(self.0);
        }
    }
}
/// O que o Windows respondeu: quem, em que estado e em quanto tempo.
fn sort(from: IpAddr, status: u32, ms: f32) -> Echo {
    match status {
        IP_SUCCESS => Echo::There(ms),
        IP_TTL_EXPIRED_TRANSIT => Echo::Midway(from, ms),
        _ => Echo::Lost,
    }
}
fn real_echo(to: IpAddr, ttl: u8, wait: u32) -> Echo {
    let data = [b's'; 32];
    // Alinhado para as estruturas do Windows, com lugar para a resposta e o que ela traz de volta.
    let mut back = [0u64; 64];
    let size = std::mem::size_of_val(&back) as u32;
    let how = IP_OPTION_INFORMATION { Ttl: ttl, ..Default::default() };
    unsafe {
        let t = Instant::now();
        // O Windows só conta milésimos inteiros; dentro de casa, isso seria sempre zero.
        let time = |whole: u32| if whole > 5 { whole as f32 } else { t.elapsed().as_secs_f32() * 1000.0 };
        match to {
            IpAddr::V4(a) => {
                let Ok(h) = IcmpCreateFile().map(Icmp) else { return Echo::Lost };
                if IcmpSendEcho(h.0, u32::from_ne_bytes(a.octets()), data.as_ptr() as _, 32, Some(&how), back.as_mut_ptr() as _, size, wait) == 0 {
                    return Echo::Lost;
                }
                let r = &*(back.as_ptr() as *const ICMP_ECHO_REPLY);
                sort(IpAddr::V4(Ipv4Addr::from(r.Address.to_ne_bytes())), r.Status, time(r.RoundTripTime))
            }
            IpAddr::V6(a) => {
                let Ok(h) = Icmp6CreateFile().map(Icmp) else { return Echo::Lost };
                let from = SOCKADDR_IN6 { sin6_family: AF_INET6, ..Default::default() };
                let mut dest = from;
                dest.sin6_addr.u.Byte = a.octets();
                if Icmp6SendEcho2(h.0, None, None, None, &from, &dest, data.as_ptr() as _, 32, Some(&how), back.as_mut_ptr() as _, size, wait) == 0 {
                    return Echo::Lost;
                }
                // Porta (2), fluxo (4), endereço (16), zona (4), dois de folga, estado e tempo.
                let b = std::slice::from_raw_parts(back.as_ptr() as *const u8, 36);
                let who: [u8; 16] = b[6..22].try_into().unwrap();
                let num = |i: usize| u32::from_ne_bytes(b[i..i + 4].try_into().unwrap());
                sort(IpAddr::V6(Ipv6Addr::from(who)), num(28), time(num(32)))
            }
        }
    }
}
/// O nome de um endereço, se alguém souber.
pub fn called(ip: IpAddr) -> Option<String> {
    if TEST {
        let IpAddr::V4(a) = ip else { return None };
        return match a.octets() {
            [192, 0, 2, 1] => Some("roteador.casa".into()),
            [198, 51, 100, n] if n != 14 => Some(format!("ponto-{n}.provedor.example")),
            [203, 0, 113, _] => Some("www.exemplo.com.br".into()),
            _ => None,
        };
    }
    unsafe {
        // Só para o Windows ligar a parte de rede deste programa.
        let _ = std::net::UdpSocket::bind("127.0.0.1:0");
        let mut b = [0u16; 512];
        let r = match ip {
            IpAddr::V4(a) => {
                let mut s = SOCKADDR_IN { sin_family: AF_INET, ..Default::default() };
                s.sin_addr.S_un.S_addr = u32::from_ne_bytes(a.octets());
                GetNameInfoW(&s as *const _ as _, socklen_t(std::mem::size_of_val(&s) as i32), Some(&mut b), None, NI_NAMEREQD as i32)
            }
            IpAddr::V6(a) => {
                let mut s = SOCKADDR_IN6 { sin6_family: AF_INET6, ..Default::default() };
                s.sin6_addr.u.Byte = a.octets();
                GetNameInfoW(&s as *const _ as _, socklen_t(std::mem::size_of_val(&s) as i32), Some(&mut b), None, NI_NAMEREQD as i32)
            }
        };
        let s = String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]);
        (r == 0 && !s.is_empty()).then_some(s)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Record {
    pub kind: &'static str,
    pub value: String,
    /// Por quantos segundos a resposta vale.
    pub life: u32,
}
pub const KINDS: [(&str, DNS_TYPE); 7] = [("A", DNS_TYPE_A), ("AAAA", DNS_TYPE_AAAA), ("CNAME", DNS_TYPE_CNAME), ("MX", DNS_TYPE_MX), ("NS", DNS_TYPE_NS), ("TXT", DNS_TYPE_TEXT), ("PTR", DNS_TYPE_PTR)];
/// O que este tipo quer dizer, para quem não é da área.
pub fn meaning(kind: &str) -> &'static str {
    match kind {
        "A" => tr!("Endereço"),
        "AAAA" => tr!("Endereço IPv6"),
        "CNAME" => tr!("É outro nome para"),
        "MX" => tr!("Recebe os e-mails"),
        "NS" => tr!("Quem cuida do nome"),
        "TXT" => tr!("Anotação"),
        _ => tr!("Nome do endereço"),
    }
}
/// O nome que se pergunta para saber de quem é um endereço.
pub fn backwards(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(a) => {
            let [a, b, c, d] = a.octets();
            format!("{d}.{c}.{b}.{a}.in-addr.arpa")
        }
        IpAddr::V6(a) => {
            let s: Vec<String> = a.octets().iter().rev().flat_map(|b| [b & 15, b >> 4]).map(|n| format!("{n:x}")).collect();
            format!("{}.ip6.arpa", s.join("."))
        }
    }
}
pub fn records(name: &str, kind: usize) -> Vec<Record> {
    let (what, code) = KINDS[kind];
    if TEST {
        let r = |v: &[(&str, u32)]| v.iter().map(|x| Record { kind: what, value: x.0.into(), life: x.1 }).collect();
        return match what {
            "A" => r(&[("203.0.113.80", 300), ("203.0.113.81", 300)]),
            "AAAA" => r(&[("2001:db8::80", 300)]),
            "MX" => r(&[("10  correio.exemplo.com.br", 3600)]),
            "NS" => r(&[("a.dns.example", 86400), ("b.dns.example", 86400)]),
            "TXT" => r(&[("v=spf1 include:correio.exemplo.com.br -all", 3600)]),
            _ => vec![],
        };
    }
    real_records(name, what, code)
}
fn real_records(name: &str, what: &'static str, code: DNS_TYPE) -> Vec<Record> {
    let mut out = vec![];
    unsafe {
        let mut p: *mut DNS_RECORDA = std::ptr::null_mut();
        if DnsQuery_W(&HSTRING::from(name), code, DNS_QUERY_STANDARD, None, &mut p, None).0 != 0 {
            return out;
        }
        let mut at = p as *const DNS_RECORDW;
        while let Some(r) = at.as_ref() {
            at = r.pNext;
            // Junto da resposta vem de carona o que não se perguntou.
            if r.wType != code.0 {
                continue;
            }
            let s = |p: windows::core::PWSTR| if p.is_null() { String::new() } else { p.to_string().unwrap_or_default() };
            let value = match what {
                "A" => Ipv4Addr::from(r.Data.A.IpAddress.to_ne_bytes()).to_string(),
                "AAAA" => Ipv6Addr::from(r.Data.AAAA.Ip6Address.IP6Byte).to_string(),
                "MX" => format!("{}  {}", r.Data.MX.wPreference, s(r.Data.MX.pNameExchange)),
                "TXT" => {
                    let t = &r.Data.TXT;
                    std::slice::from_raw_parts(t.pStringArray.as_ptr(), t.dwStringCount as usize).iter().map(|p| s(*p)).collect()
                }
                _ => s(r.Data.PTR.pNameHost),
            };
            if !value.is_empty() {
                out.push(Record { kind: what, value, life: r.dwTtl });
            }
        }
        DnsFree(Some(p as _), DnsFreeRecordList);
    }
    out.sort_by(|a, b| a.value.cmp(&b.value));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limpa_o_que_foi_colado() {
        for (a, b) in [("https://www.exemplo.com.br/pagina?x=1", "www.exemplo.com.br"), (" exemplo.com:8080 ", "exemplo.com"), ("ftp://eu@exemplo.com/a", "exemplo.com"), ("2001:db8::1", "2001:db8::1"), ("http://[2001:db8::1]:80/", "2001:db8::1"), ("192.0.2.1", "192.0.2.1"), ("", "")] {
            assert_eq!(clean(a), b, "{a}");
        }
    }
    #[test]
    fn endereco_ao_contrario() {
        assert_eq!(backwards("192.0.2.7".parse().unwrap()), "7.2.0.192.in-addr.arpa");
        let six = backwards("2001:db8::1".parse().unwrap());
        assert!(six.starts_with("1.0.0.0.") && six.ends_with("8.b.d.0.1.0.0.2.ip6.arpa") && six.len() == 72, "{six}");
    }
    #[test]
    fn estados_da_resposta() {
        let a = IpAddr::V4(Ipv4Addr::LOCALHOST);
        assert_eq!(sort(a, IP_SUCCESS, 2.0), Echo::There(2.0));
        assert_eq!(sort(a, IP_TTL_EXPIRED_TRANSIT, 2.0), Echo::Midway(a, 2.0));
        assert_eq!(sort(a, IP_REQ_TIMED_OUT, 2.0), Echo::Lost);
    }
    /// Só este computador: nada sai para a rede.
    #[test]
    fn pergunta_a_si_mesmo() {
        for ip in ["127.0.0.1", "::1"] {
            let r = real_echo(ip.parse().unwrap(), 64, 1000);
            assert!(matches!(r, Echo::There(ms) if ms < 500.0), "{ip} {r:?}");
        }
    }
    /// Pergunta de verdade a um endereço conhecido; mostra só quantos responderam.
    #[test]
    #[ignore]
    fn pergunta_la_fora() {
        let to: IpAddr = "1.1.1.1".parse().unwrap();
        eprintln!("resposta {}", matches!(real_echo(to, 128, 2000), Echo::There(_)));
        let v: Vec<_> = (1..=20).map(|t| real_echo(to, t, 1000)).collect();
        eprintln!("no meio {} no fim {}", v.iter().filter(|e| matches!(e, Echo::Midway(..))).count(), v.iter().filter(|e| matches!(e, Echo::There(_))).count());
        for (k, c) in KINDS {
            eprintln!("{k} {}", real_records("example.com", k, c).len());
        }
        eprintln!("txt {:?}", real_records("example.com", "TXT", DNS_TYPE_TEXT).first().map(|r| r.value.len()));
        eprintln!("ptr {:?}", real_records(&backwards(to), "PTR", DNS_TYPE_PTR).first().map(|r| r.value.clone()));
    }
}
