//! A rede de casa: as placas deste computador, quanto passa por elas e quem mais está ligado.
use crate::probe::{called, TEST};
use smooth_base::tr;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use windows::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::*;
use windows::Win32::Networking::WinSock::*;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Card {
    pub name: String,
    pub wifi: bool,
    pub ip: Option<Ipv4Addr>,
    pub prefix: u8,
    pub six: String,
    pub gate: Option<Ipv4Addr>,
    pub dns: String,
    pub mac: String,
    pub mbps: u64,
    /// Bytes que já entraram e saíram, desde que a placa ligou.
    pub got: u64,
    pub sent: u64,
}
fn mac(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}
unsafe fn ip(a: &SOCKET_ADDRESS) -> Option<IpAddr> {
    let s = a.lpSockaddr.as_ref()?;
    match s.sa_family {
        AF_INET => Some(IpAddr::V4(Ipv4Addr::from((*(a.lpSockaddr as *const SOCKADDR_IN)).sin_addr.S_un.S_addr.to_ne_bytes()))),
        AF_INET6 => Some(IpAddr::V6((*(a.lpSockaddr as *const SOCKADDR_IN6)).sin6_addr.u.Byte.into())),
        _ => None,
    }
}
/// As placas ligadas que levam a algum lugar. `turn` só serve para inventar o movimento dos testes.
pub fn cards(turn: u64) -> Vec<Card> {
    if TEST {
        let wave = |k: u64| (0..turn).map(|i| 180_000 + (i * k % 23) * 61_000 + if i % 17 < 5 { 2_600_000 } else { 0 }).sum::<u64>();
        return vec![Card { name: "Ethernet".into(), wifi: false, ip: Some(Ipv4Addr::new(192, 0, 2, 15)), prefix: 24, six: "2001:db8::15".into(), gate: Some(Ipv4Addr::new(192, 0, 2, 1)), dns: "192.0.2.1, 198.51.100.7".into(), mac: "00:00:5E:00:53:01".into(), mbps: 1000, got: 3_812_000_000 + wave(7), sent: 412_000_000 + wave(5) / 9 }];
    }
    unsafe {
        let mut n = 16 * 1024u32;
        let mut b: Vec<u64> = vec![];
        let mut r = ERROR_BUFFER_OVERFLOW.0;
        for _ in 0..4 {
            b.resize(n as usize / 8 + 1, 0);
            r = GetAdaptersAddresses(AF_UNSPEC.0 as u32, GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST, None, Some(b.as_mut_ptr() as _), &mut n);
            if r != ERROR_BUFFER_OVERFLOW.0 {
                break;
            }
        }
        let mut v = vec![];
        let mut p = b.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while let Some(a) = (r == 0).then(|| p.as_ref()).flatten() {
            p = a.Next;
            if a.OperStatus != IfOperStatusUp || a.IfType == IF_TYPE_SOFTWARE_LOOPBACK || a.FirstGatewayAddress.is_null() {
                continue;
            }
            let mut c = Card { name: a.FriendlyName.to_string().unwrap_or_default(), wifi: a.IfType == IF_TYPE_IEEE80211, mac: mac(&a.PhysicalAddress[..(a.PhysicalAddressLength as usize).min(8)]), mbps: if a.ReceiveLinkSpeed == u64::MAX { 0 } else { a.ReceiveLinkSpeed / 1_000_000 }, ..Default::default() };
            for u in std::iter::successors(a.FirstUnicastAddress.as_ref(), |u| u.Next.as_ref()) {
                match ip(&u.Address) {
                    Some(IpAddr::V4(i)) if c.ip.is_none() => (c.ip, c.prefix) = (Some(i), u.OnLinkPrefixLength),
                    Some(IpAddr::V6(i)) if c.six.is_empty() && i.segments()[0] & 0xffc0 != 0xfe80 => c.six = i.to_string(),
                    _ => {}
                }
            }
            c.gate = std::iter::successors(a.FirstGatewayAddress.as_ref(), |u| u.Next.as_ref()).find_map(|u| match ip(&u.Address) {
                Some(IpAddr::V4(i)) => Some(i),
                _ => None,
            });
            c.dns = std::iter::successors(a.FirstDnsServerAddress.as_ref(), |u| u.Next.as_ref()).filter_map(|u| ip(&u.Address)).map(|i| i.to_string()).collect::<Vec<_>>().join(", ");
            let mut row = MIB_IF_ROW2 { InterfaceLuid: a.Luid, ..Default::default() };
            if GetIfEntry2(&mut row).0 == 0 {
                (c.got, c.sent) = (row.InOctets, row.OutOctets);
            }
            v.push(c);
        }
        v
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Peer {
    pub ip: Ipv4Addr,
    pub mac: String,
    pub name: Option<String>,
    /// O aparelho sorteia o endereço físico, como fazem os celulares.
    pub hidden: bool,
}
/// Um endereço físico sorteado tem esta marca no primeiro número.
fn hidden(mac: &[u8]) -> bool {
    mac.first().is_some_and(|b| b & 2 != 0)
}
/// Quem perguntar: só dentro de uma rede particular, e no máximo os 254 vizinhos mais próximos.
pub fn around(me: Ipv4Addr, prefix: u8) -> Result<Vec<Ipv4Addr>, String> {
    if !me.is_private() && !TEST {
        return Err(tr!("Só procuro numa rede particular, como a de casa").into());
    }
    let bits = 32 - prefix.clamp(24, 30) as u32;
    let base = u32::from(me) & !((1u32 << bits) - 1);
    Ok((1..(1u32 << bits) - 1).map(|i| Ipv4Addr::from(base + i)).collect())
}
fn knock(ip: Ipv4Addr) -> Option<[u8; 6]> {
    if TEST {
        std::thread::sleep(std::time::Duration::from_millis(12));
        return match ip.octets()[3] {
            1 => Some([0, 0, 0x5e, 0, 0x53, 0xa1]),
            15 => Some([0, 0, 0x5e, 0, 0x53, 1]),
            22 => Some([0x02, 0, 0x5e, 0, 0x53, 0x22]),
            40 => Some([0, 0, 0x5e, 0, 0x53, 0x40]),
            57 => Some([0x06, 0, 0x5e, 0, 0x53, 0x57]),
            _ => None,
        };
    }
    let (mut b, mut n) = ([0u64; 1], 8u32);
    let r = unsafe { SendARP(u32::from_ne_bytes(ip.octets()), 0, b.as_mut_ptr() as _, &mut n) };
    let v = b[0].to_ne_bytes();
    (r == 0 && n >= 6 && v[..6] != [0; 6]).then(|| v[..6].try_into().unwrap())
}
/// Bate em cada endereço da lista, vários ao mesmo tempo. `step` conta os que já foram.
pub fn sweep(all: Vec<Ipv4Addr>, stop: Arc<AtomicBool>, found: impl Fn(Peer) + Send + Sync + 'static, step: impl Fn(usize) + Send + Sync + 'static) {
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    std::thread::scope(|s| {
        for _ in 0..32 {
            s.spawn(|| {
                while let Some(ip) = all.get(next.fetch_add(1, Ordering::Relaxed)).filter(|_| !stop.load(Ordering::Relaxed)) {
                    if let Some(m) = knock(*ip) {
                        // Primeiro aparece; o nome pode demorar.
                        let mut p = Peer { ip: *ip, mac: mac(&m), name: None, hidden: hidden(&m) };
                        found(p.clone());
                        p.name = if TEST { [(1, "roteador.casa"), (15, "Computador"), (40, "Impressora")].iter().find(|x| x.0 == ip.octets()[3]).map(|x| x.1.into()) } else { called(IpAddr::V4(*ip)) };
                        if p.name.is_some() {
                            found(p);
                        }
                    }
                    step(done.fetch_add(1, Ordering::Relaxed) + 1);
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn so_os_vizinhos() {
        let v = around(Ipv4Addr::new(192, 168, 0, 15), 24).unwrap();
        assert_eq!((v.len(), v[0], v[253]), (254, Ipv4Addr::new(192, 168, 0, 1), Ipv4Addr::new(192, 168, 0, 254)));
        // Uma rede enorme não é varrida inteira, e uma pequena não passa do seu fim.
        assert_eq!(around(Ipv4Addr::new(10, 1, 2, 3), 8).unwrap().len(), 254);
        assert_eq!(around(Ipv4Addr::new(192, 168, 0, 130), 25).unwrap()[0], Ipv4Addr::new(192, 168, 0, 129));
        assert_eq!(around(Ipv4Addr::new(192, 168, 0, 130), 30).unwrap(), vec![Ipv4Addr::new(192, 168, 0, 129), Ipv4Addr::new(192, 168, 0, 130)]);
    }
    #[test]
    fn endereco_sorteado() {
        assert!(hidden(&[0x02]) && hidden(&[0xda]) && !hidden(&[0x00]) && !hidden(&[0x3c]) && !hidden(&[]));
        assert_eq!(mac(&[0, 0, 0x5e, 0, 0x53, 1]), "00:00:5E:00:53:01");
    }
}
