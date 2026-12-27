//! Por onde o celular chega a este computador.
use std::net::{IpAddr, Ipv4Addr};
use windows::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub ip: Ipv4Addr,
    pub name: String,
}
/// Só a rede de casa ou do trabalho; nunca um endereço da internet.
pub fn near(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(i) => i.is_private() || i.is_link_local() || i.is_loopback(),
        IpAddr::V6(_) => false,
    }
}
/// Wi-Fi e cabo que levam a um roteador, o preferido do Windows primeiro. Túneis de VPN ficam de fora.
pub fn ways() -> Vec<Way> {
    if cfg!(debug_assertions) {
        return vec![Way { ip: Ipv4Addr::LOCALHOST, name: "Wi-Fi".into() }];
    }
    unsafe {
        let mut n = 32768u32;
        let mut b = vec![0u64; n as usize / 8];
        let mut r = 0;
        for _ in 0..3 {
            r = GetAdaptersAddresses(AF_INET.0 as u32, GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER, None, Some(b.as_mut_ptr() as _), &mut n);
            if r != ERROR_BUFFER_OVERFLOW.0 {
                break;
            }
            b.resize(n as usize / 8 + 1, 0);
        }
        let mut v = vec![];
        let mut p = b.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while let Some(a) = (r == 0).then(|| p.as_ref()).flatten() {
            p = a.Next;
            let real = a.IfType == IF_TYPE_IEEE80211 || a.IfType == IF_TYPE_ETHERNET_CSMACD;
            if a.OperStatus != IfOperStatusUp || !real || a.FirstGatewayAddress.is_null() {
                continue;
            }
            for u in std::iter::successors(a.FirstUnicastAddress.as_ref(), |u| u.Next.as_ref()) {
                let s = u.Address.lpSockaddr;
                if s.is_null() || (*s).sa_family != AF_INET {
                    continue;
                }
                let ip = Ipv4Addr::from(u32::from_be((*(s as *const SOCKADDR_IN)).sin_addr.S_un.S_addr));
                if near(ip.into()) {
                    v.push((a.Ipv4Metric, Way { ip, name: a.FriendlyName.to_string().unwrap_or_default() }));
                }
            }
        }
        v.sort_by_key(|x| x.0);
        v.into_iter().map(|x| x.1).collect()
    }
}
