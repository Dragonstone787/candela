//! Whether Tailscale is on this PC, and the PC's addresses in the user's Tailscale
//! network: what "Tailscale" in Settings → Connections goes by (the listener is
//! `web/tailscale.rs`). Only read from the system: nothing is started or changed,
//! nothing is asked of Tailscale and nothing goes over the network.
//!
//! An address counts only when it is on Tailscale's own adapter **and** in
//! Tailscale's range: internet providers give out 100.64.0.0/10 too (carrier-grade
//! NAT), and listening there would open Candela to the provider's network.
//!
//! - **Windows:** installed with its service in the registry, or its adapter
//!   ("Tailscale", described as "Tailscale Tunnel"); the addresses from
//!   `GetAdaptersAddresses`.
//! - **Linux:** the interface `tailscale0`, or `tailscaled`'s socket or program.
//!   Without an interface of its own (`--tun=userspace-networking`, or another
//!   name) it counts as not connected.
//! - **macOS:** always "not installed". Tailscale's interface is one of the
//!   system's `utun` ones there, which other VPNs use too, so the first condition
//!   can't be checked for certain.

use std::net::IpAddr;

/// A network adapter, as far as the decision needs it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Adapter {
    /// What the system calls it ("Tailscale", `tailscale0`).
    pub name: String,
    /// What its driver calls it ("Tailscale Tunnel"); empty where there is none.
    pub description: String,
    pub up: bool,
    pub addresses: Vec<IpAddr>,
}

/// Tailscale on this PC.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub installed: bool,
    /// This PC's addresses in the Tailscale network, IPv4 first; empty while it isn't
    /// connected.
    pub addresses: Vec<IpAddr>,
}

/// Reads this PC's adapters and decides. Takes a few milliseconds.
pub fn find() -> Found {
    let (program, adapters) = imp::read();
    decide(program, &adapters)
}

/// This PC's network adapters, for the searches for lights that go out from each
/// of them (`netlights`). Nothing goes over the network.
pub fn adapters() -> Vec<Adapter> {
    imp::read().1
}

/// `program`: its service (Windows) or program (Linux) is there.
pub fn decide(program: bool, adapters: &[Adapter]) -> Found {
    let own: Vec<&Adapter> = adapters.iter().filter(|a| is_tailscales(a)).collect();
    let mut addresses: Vec<IpAddr> = Vec::new();
    for ip in own.iter().filter(|a| a.up).flat_map(|a| &a.addresses) {
        if in_range(ip) && !addresses.contains(ip) {
            addresses.push(*ip);
        }
    }
    addresses.sort_by_key(IpAddr::is_ipv6);
    Found { installed: program || !own.is_empty(), addresses }
}

/// Whether an adapter is Tailscale's own, by its name or its driver's.
fn is_tailscales(a: &Adapter) -> bool {
    [&a.name, &a.description].into_iter().any(|text| {
        let text = text.trim().to_ascii_lowercase();
        // "Tailscale", "Tailscale Tunnel", "Tailscale Tunnel #2", `tailscale0`.
        text.strip_prefix("tailscale").is_some_and(|rest| rest.is_empty() || rest == "0" || rest.starts_with(' '))
    })
}

/// Whether `ip` is in the ranges Tailscale gives its devices addresses from:
/// 100.64.0.0/10 and fd7a:115c:a1e0::/48.
fn in_range(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            a == 100 && (64..128).contains(&b)
        }
        IpAddr::V6(ip) => ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

#[cfg(windows)]
mod imp {
    use super::Adapter;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
        IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS};

    const SERVICE: &str = r"SYSTEM\CurrentControlSet\Services\Tailscale";

    pub fn read() -> (bool, Vec<Adapter>) {
        let service = crate::system::win::has_key(windows::Win32::System::Registry::HKEY_LOCAL_MACHINE, SERVICE);
        (service, adapters())
    }

    /// Every adapter; none when Windows doesn't say.
    fn adapters() -> Vec<Adapter> {
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        // 16 KB, as Microsoft advises, in `u64`s: the structures' alignment.
        let mut buf = vec![0u64; 2048];
        // An adapter may appear between two calls.
        for _ in 0..4 {
            let mut size = u32::try_from(buf.len() * 8).unwrap_or(u32::MAX);
            let first = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
            // SAFETY: `first` is valid for `size` bytes and aligned for the structures.
            match unsafe { GetAdaptersAddresses(u32::from(AF_UNSPEC), flags, std::ptr::null(), first, &mut size) } {
                // SAFETY: on success the buffer holds the list, which `buf` outlives.
                ERROR_SUCCESS => return unsafe { list(first) },
                ERROR_BUFFER_OVERFLOW => buf = vec![0u64; (size as usize).div_ceil(8) + 512],
                // Also "no adapter at all" (ERROR_NO_DATA).
                _ => return Vec::new(),
            }
        }
        Vec::new()
    }

    /// # Safety
    /// `at` is null or the first of a list `GetAdaptersAddresses` wrote, still there.
    unsafe fn list(mut at: *const IP_ADAPTER_ADDRESSES_LH) -> Vec<Adapter> {
        let mut found = Vec::new();
        // SAFETY: the pointers of the list are null or point into its buffer.
        while let Some(a) = unsafe { at.as_ref() } {
            let mut addresses = Vec::new();
            let mut next = a.FirstUnicastAddress.cast_const();
            // SAFETY: as above.
            while let Some(u) = unsafe { next.as_ref() } {
                // SAFETY: as above; the address has the length it says.
                addresses.extend(unsafe { ip(&u.Address) });
                next = u.Next;
            }
            found.push(Adapter {
                // SAFETY: zero-terminated strings in the same buffer, or null.
                name: unsafe { text(a.FriendlyName) },
                // SAFETY: as above.
                description: unsafe { text(a.Description) },
                up: a.OperStatus == IfOperStatusUp,
                addresses,
            });
            at = a.Next;
        }
        found
    }

    /// # Safety
    /// `a` points to a socket address of the length it says, or is null.
    unsafe fn ip(a: &SOCKET_ADDRESS) -> Option<IpAddr> {
        let len = usize::try_from(a.iSockaddrLength).ok()?;
        if a.lpSockaddr.is_null() || len < 2 {
            return None;
        }
        // SAFETY: not null, and at least the family is there.
        match unsafe { (*a.lpSockaddr).sa_family } {
            AF_INET if len >= size_of::<SOCKADDR_IN>() => {
                // SAFETY: the family and the length say it is one; any bytes are a valid one.
                let v4 = unsafe { a.lpSockaddr.cast::<SOCKADDR_IN>().read_unaligned() };
                // SAFETY: every member of the union is the same four bytes, in network order.
                Some(Ipv4Addr::from(unsafe { v4.sin_addr.S_un.S_addr }.to_ne_bytes()).into())
            }
            AF_INET6 if len >= size_of::<SOCKADDR_IN6>() => {
                // SAFETY: as above.
                let v6 = unsafe { a.lpSockaddr.cast::<SOCKADDR_IN6>().read_unaligned() };
                // SAFETY: every member of the union is the same sixteen bytes.
                Some(Ipv6Addr::from(unsafe { v6.sin6_addr.u.Byte }).into())
            }
            _ => None,
        }
    }

    /// # Safety
    /// `p` is null or a zero-terminated string.
    unsafe fn text(p: *const u16) -> String {
        if p.is_null() {
            return String::new();
        }
        // SAFETY: zero-terminated, so every element up to the end is there.
        let len = (0..).take_while(|&i| unsafe { *p.add(i) } != 0).count();
        // SAFETY: as just counted.
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, len) })
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::Adapter;
    use std::collections::BTreeMap;
    use std::ffi::CStr;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::path::Path;

    /// `tailscaled`'s socket, and where the packages put the programs.
    const PROGRAM: [&str; 5] = [
        "/run/tailscale/tailscaled.sock",
        "/usr/bin/tailscale",
        "/usr/sbin/tailscaled",
        "/usr/local/bin/tailscale",
        "/run/current-system/sw/bin/tailscale",
    ];

    pub fn read() -> (bool, Vec<Adapter>) {
        (PROGRAM.iter().any(|p| Path::new(p).exists()), adapters())
    }

    fn adapters() -> Vec<Adapter> {
        let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
        // SAFETY: `first` receives a list, freed below.
        if unsafe { libc::getifaddrs(&mut first) } != 0 {
            return Vec::new();
        }
        let mut found: BTreeMap<String, Adapter> = BTreeMap::new();
        let mut at = first.cast_const();
        // SAFETY: the list's pointers are null or valid until it is freed.
        while let Some(a) = unsafe { at.as_ref() } {
            // SAFETY: every entry has its interface's name, zero-terminated.
            let name = unsafe { CStr::from_ptr(a.ifa_name) }.to_string_lossy().into_owned();
            let adapter = found.entry(name.clone()).or_insert_with(|| Adapter { name, ..Default::default() });
            adapter.up |= a.ifa_flags & libc::IFF_UP as u32 != 0;
            // SAFETY: null or an address of the family it says.
            adapter.addresses.extend(unsafe { ip(a.ifa_addr) });
            at = a.ifa_next;
        }
        // SAFETY: the list `getifaddrs` made, not used after this.
        unsafe { libc::freeifaddrs(first) };
        found.into_values().collect()
    }

    /// # Safety
    /// `a` is null or a socket address of the family it says.
    unsafe fn ip(a: *const libc::sockaddr) -> Option<IpAddr> {
        // SAFETY: null or valid.
        match i32::from(unsafe { a.as_ref() }?.sa_family) {
            libc::AF_INET => {
                // SAFETY: the family says it is one.
                let v4 = unsafe { a.cast::<libc::sockaddr_in>().read_unaligned() };
                Some(Ipv4Addr::from(v4.sin_addr.s_addr.to_ne_bytes()).into())
            }
            libc::AF_INET6 => {
                // SAFETY: the family says it is one.
                let v6 = unsafe { a.cast::<libc::sockaddr_in6>().read_unaligned() };
                Some(Ipv6Addr::from(v6.sin6_addr.s6_addr).into())
            }
            _ => None,
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    pub fn read() -> (bool, Vec<super::Adapter>) {
        (false, Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(name: &str, description: &str, addresses: &[&str]) -> Adapter {
        Adapter {
            name: name.into(),
            description: description.into(),
            up: true,
            addresses: addresses.iter().map(|a| a.parse().unwrap()).collect(),
        }
    }

    fn ips(list: &[&str]) -> Vec<IpAddr> {
        list.iter().map(|a| a.parse().unwrap()).collect()
    }

    #[test]
    fn its_adapter_and_its_range_are_both_needed() {
        // An internet provider's address in the same range, on another adapter.
        let cgnat = adapter("Ethernet", "Intel(R) Ethernet Controller I226-V", &["100.72.1.2"]);
        assert_eq!(decide(false, std::slice::from_ref(&cgnat)), Found::default());
        assert_eq!(decide(true, std::slice::from_ref(&cgnat)), Found { installed: true, addresses: vec![] });
        // Tailscale's adapter, with an address Windows gave it while it isn't connected.
        let idle = adapter("Tailscale", "Tailscale Tunnel", &["169.254.83.107", "fe80::1"]);
        assert_eq!(decide(true, &[cgnat.clone(), idle]), Found { installed: true, addresses: vec![] });
        // Both: IPv4 comes first, whatever the order.
        let own = adapter("Tailscale", "Tailscale Tunnel", &["fd7a:115c:a1e0::1:2", "fe80::1", "100.101.102.103"]);
        assert_eq!(
            decide(false, &[cgnat, own.clone()]),
            Found { installed: true, addresses: ips(&["100.101.102.103", "fd7a:115c:a1e0::1:2"]) }
        );
        // Down, its addresses don't count.
        assert_eq!(decide(true, &[Adapter { up: false, ..own }]), Found { installed: true, addresses: vec![] });
    }

    #[test]
    fn its_adapter_is_known_by_name_or_description() {
        for (name, description) in [
            ("Tailscale", ""),
            ("tailscale0", ""),
            ("VPN of mine", "Tailscale Tunnel"),
            ("Ethernet 7", "Tailscale Tunnel #2"),
        ] {
            assert!(is_tailscales(&adapter(name, description, &[])), "{name} / {description}");
        }
        for (name, description) in [
            ("Ethernet", "Realtek"),
            ("tailscaled-lab", ""),
            ("tailscale01", ""),
            ("My Tailscale", "WireGuard Tunnel"),
            ("ZeroTier One", "ZeroTier Virtual Port"),
            ("", ""),
        ] {
            assert!(!is_tailscales(&adapter(name, description, &[])), "{name} / {description}");
        }
    }

    #[test]
    fn the_ranges_end_where_tailscales_do() {
        for ip in ips(&["100.64.0.0", "100.127.255.255", "fd7a:115c:a1e0::", "fd7a:115c:a1e0:ffff::1"]) {
            assert!(in_range(&ip), "{ip}");
        }
        for ip in ips(&["100.63.255.255", "100.128.0.0", "192.168.1.20", "127.0.0.1", "0.0.0.0", "::", "::1", "fd7a:115c:a1e1::1", "fd00::1"]) {
            assert!(!in_range(&ip), "{ip}");
        }
    }

    /// Only reads, on whatever PC runs the tests: whatever it finds is in range.
    #[test]
    fn reading_this_pc_works() {
        let found = find();
        assert!(found.addresses.iter().all(in_range));
        assert!(found.installed || found.addresses.is_empty());
    }
}
