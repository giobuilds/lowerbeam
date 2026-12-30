//! This computer on its networks.

use std::net::IpAddr;

/// This computer's addresses on its networks. Asked of the system itself:
/// `hostname -I` lists them on most distributions, and Arch's has no `-I`.
pub fn lan_addresses() -> Vec<String> {
    let mut out = Vec::new();
    let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: on success `first` heads a list that is ours until it is freed below.
    if unsafe { libc::getifaddrs(&mut first) } != 0 {
        return out;
    }
    // SAFETY: the links end in null, and an address of family AF_INET is a sockaddr_in.
    unsafe {
        let mut next = first.cast_const();
        while let Some(one) = next.as_ref() {
            next = one.ifa_next;
            let up = one.ifa_flags & libc::IFF_UP as libc::c_uint != 0;
            if !up || !one.ifa_addr.as_ref().is_some_and(|addr| i32::from(addr.sa_family) == libc::AF_INET) {
                continue;
            }
            let address = one.ifa_addr.cast::<libc::sockaddr_in>().read_unaligned();
            let ip = std::net::Ipv4Addr::from(address.sin_addr.s_addr.to_ne_bytes());
            if !ip.is_loopback() {
                out.push(ip.to_string());
            }
        }
        libc::freeifaddrs(first);
    }
    out
}

/// Every address this computer has, of both families, with how many of its
/// first bits are the network's.
pub fn own_networks() -> Vec<(IpAddr, u32)> {
    let mut out = Vec::new();
    let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: on success `first` heads a list that is ours until it is freed below.
    if unsafe { libc::getifaddrs(&mut first) } != 0 {
        return out;
    }
    // SAFETY: the links end in null.
    unsafe {
        let mut next = first.cast_const();
        while let Some(one) = next.as_ref() {
            next = one.ifa_next;
            if let Some(ip) = ip_at(one.ifa_addr) {
                let ones = match ip_at(one.ifa_netmask) {
                    Some(IpAddr::V4(mask)) => mask.to_bits().leading_ones(),
                    Some(IpAddr::V6(mask)) => mask.to_bits().leading_ones(),
                    None => 0,
                };
                out.push((ip, ones));
            }
        }
        libc::freeifaddrs(first);
    }
    out
}

/// # Safety
/// `addr` is null or a socket address as long as its family says.
unsafe fn ip_at(addr: *const libc::sockaddr) -> Option<IpAddr> {
    match i32::from(addr.as_ref()?.sa_family) {
        libc::AF_INET => Some(IpAddr::from(addr.cast::<libc::sockaddr_in>().read_unaligned().sin_addr.s_addr.to_ne_bytes())),
        libc::AF_INET6 => Some(IpAddr::from(addr.cast::<libc::sockaddr_in6>().read_unaligned().sin6_addr.s6_addr)),
        _ => None,
    }
}
