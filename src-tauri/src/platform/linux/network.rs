//! This computer on its networks.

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
