//! This computer on its networks.

use std::net::IpAddr;

/// This computer's addresses on its networks. The ones that lead somewhere come
/// first: Windows also has networks of its own, for virtual machines.
pub fn lan_addresses() -> Vec<String> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_DNS_SERVER | GAA_FLAG_SKIP_MULTICAST;
    let mut room = 16 * 1024u32;
    // It says how much room it wants, and that can grow before it is asked again.
    for _ in 0..3 {
        // In u64s, so that the list begins where such a structure may.
        let mut list = vec![0u64; room.div_ceil(8) as usize];
        let first = list.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `first` points at `room` bytes that are ours.
        match unsafe { GetAdaptersAddresses(AF_INET.0 as u32, flags, None, Some(first), &mut room) } {
            0 => {}
            // ERROR_BUFFER_OVERFLOW
            111 => continue,
            _ => return Vec::new(),
        }
        let (mut leading, mut own) = (Vec::new(), Vec::new());
        // SAFETY: the call filled a list whose links end in null and stay inside
        // `list`, and it was asked for IPv4 addresses alone.
        unsafe {
            let mut next = first.cast_const();
            while let Some(adapter) = next.as_ref() {
                let mut address = adapter.FirstUnicastAddress.cast_const();
                while let Some(one) = address.as_ref() {
                    if let Some(socket) = one.Address.lpSockaddr.cast::<SOCKADDR_IN>().as_ref() {
                        let ip = std::net::Ipv4Addr::from(socket.sin_addr.S_un.S_addr.to_ne_bytes());
                        if adapter.OperStatus == IfOperStatusUp && !ip.is_loopback() && !ip.is_link_local() {
                            if adapter.FirstGatewayAddress.is_null() { &mut own } else { &mut leading }.push(ip.to_string());
                        }
                    }
                    address = one.Next;
                }
                next = adapter.Next;
            }
        }
        leading.append(&mut own);
        return leading;
    }
    Vec::new()
}

/// Every address this computer has, of both families, with how many of its
/// first bits are the network's.
pub fn own_networks() -> Vec<(IpAddr, u32)> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6};
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_DNS_SERVER | GAA_FLAG_SKIP_MULTICAST;
    let mut room = 16 * 1024u32;
    // It says how much room it wants, and that can grow before it is asked again.
    for _ in 0..3 {
        // In u64s, so that the list begins where such a structure may.
        let mut list = vec![0u64; room.div_ceil(8) as usize];
        let first = list.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `first` points at `room` bytes that are ours.
        match unsafe { GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(first), &mut room) } {
            0 => {}
            // ERROR_BUFFER_OVERFLOW
            111 => continue,
            _ => return Vec::new(),
        }
        let mut own = Vec::new();
        // SAFETY: the call filled a list whose links end in null and stay inside
        // `list`, and an address is of the kind its family says.
        unsafe {
            let mut next = first.cast_const();
            while let Some(adapter) = next.as_ref() {
                let mut address = adapter.FirstUnicastAddress.cast_const();
                while let Some(one) = address.as_ref() {
                    let socket = one.Address.lpSockaddr;
                    let ip = match socket.as_ref().map(|socket| socket.sa_family) {
                        Some(AF_INET) => Some(IpAddr::from(socket.cast::<SOCKADDR_IN>().read_unaligned().sin_addr.S_un.S_addr.to_ne_bytes())),
                        Some(AF_INET6) => Some(IpAddr::from(socket.cast::<SOCKADDR_IN6>().read_unaligned().sin6_addr.u.Byte)),
                        _ => None,
                    };
                    own.extend(ip.map(|ip| (ip, u32::from(one.OnLinkPrefixLength))));
                    address = one.Next;
                }
                next = adapter.Next;
            }
        }
        return own;
    }
    Vec::new()
}
