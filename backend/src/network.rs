//! Finding the addresses a phone can reach, and refusing everyone else.

use std::{
    cmp::Reverse,
    net::{IpAddr, Ipv4Addr},
    process::Command,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    pub ip: Ipv4Addr,
    pub netmask: Ipv4Addr,
    pub wireless: bool,
    pub default_route: bool,
}

impl Interface {
    /// The user's private Tailscale network, which works from anywhere.
    pub fn is_tailscale(&self) -> bool {
        self.name.to_ascii_lowercase().starts_with("tailscale") && in_tailscale_range(self.ip)
    }

    fn contains(&self, ip: Ipv4Addr) -> bool {
        if self.is_tailscale() {
            // Its own netmask covers only this laptop.
            return in_tailscale_range(ip);
        }
        if !(ip.is_private() || ip.is_link_local()) {
            return false;
        }
        let mask = u32::from(self.netmask);
        mask != 0 && u32::from(ip) & mask == u32::from(self.ip) & mask
    }
}

/// 100.64.0.0/10. Mobile carriers use it too, so it proves nothing without the interface.
fn in_tailscale_range(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

/// Containers, VMs and VPNs: a phone on the hotspot can never reach these.
fn is_virtual(name: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "lo",
        "docker",
        "br-",
        "veth",
        "virbr",
        "vnet",
        "vmnet",
        "vboxnet",
        "tun",
        "tap",
        "wg",
        "tailscale",
        "zt",
        "podman",
        "cni",
        "flannel",
        "lxc",
        "lxd",
        "incus",
        "dummy",
        "waydroid",
    ];
    // Windows uses descriptive names, such as "vEthernet (WSL)".
    const WINDOWS: &[&str] = &[
        "vethernet",
        "virtualbox",
        "vmware",
        "loopback",
        "openvpn",
        "wireguard",
        "bluetooth",
    ];
    let lower = name.to_ascii_lowercase();
    PREFIXES.iter().any(|p| name.starts_with(p)) || WINDOWS.iter().any(|w| lower.contains(w))
}

/// Addresses a phone could use, best first: Wi-Fi, then whichever has the default route,
/// and Tailscale last.
pub fn interfaces(only: Option<&str>) -> Vec<Interface> {
    let mut found = system::interfaces().unwrap_or_else(|e| {
        tracing::warn!("cannot read the network interfaces: {e}");
        Vec::new()
    });
    found.retain(|i| match only {
        Some(only) => i.name == only,
        None => {
            i.is_tailscale() || !is_virtual(&i.name) && (i.ip.is_private() || i.ip.is_link_local())
        }
    });
    rank(&mut found);
    found
}

#[cfg(not(windows))]
mod system {
    use if_addrs::IfAddr;

    use super::{Interface, default_route_interfaces, is_wireless};

    pub fn interfaces() -> std::io::Result<Vec<Interface>> {
        let default_routes = default_route_interfaces();
        let found = if_addrs::get_if_addrs()?.into_iter();
        Ok(found
            .filter_map(|i| match i.addr {
                IfAddr::V4(v4) => Some(Interface {
                    ip: v4.ip,
                    netmask: v4.netmask,
                    wireless: is_wireless(&i.name),
                    default_route: default_routes.contains(&i.name),
                    name: i.name,
                }),
                IfAddr::V6(_) => None,
            })
            .collect())
    }
}

/// Asked directly, because Windows knows which adapters are Wi-Fi. Their names
/// depend on its language.
#[cfg(windows)]
mod system {
    use std::{io, net::Ipv4Addr};

    use windows_sys::Win32::{
        Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA, ERROR_SUCCESS},
        NetworkManagement::{
            IpHelper::{
                GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
                GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IF_TYPE_IEEE80211,
                IP_ADAPTER_ADDRESSES_LH,
            },
            Ndis::IfOperStatusUp,
        },
        Networking::WinSock::{AF_INET, SOCKADDR_IN},
    };

    use super::Interface;

    pub fn interfaces() -> io::Result<Vec<Interface>> {
        let mut bytes = 16 * 1024_u32;
        // The list can grow between two calls, so allow a few tries.
        for _ in 0..5 {
            // u64 gives the alignment the structures need.
            let mut buffer = vec![0_u64; bytes as usize / 8 + 1];
            let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
            // SAFETY: `first` points to at least `bytes` writable bytes.
            let result = unsafe {
                GetAdaptersAddresses(
                    u32::from(AF_INET),
                    GAA_FLAG_INCLUDE_GATEWAYS
                        | GAA_FLAG_SKIP_ANYCAST
                        | GAA_FLAG_SKIP_MULTICAST
                        | GAA_FLAG_SKIP_DNS_SERVER,
                    std::ptr::null(),
                    first,
                    &mut bytes,
                )
            };
            match result {
                // SAFETY: the call succeeded, and `buffer` outlives the reading.
                ERROR_SUCCESS => return Ok(unsafe { read(first) }),
                ERROR_NO_DATA => return Ok(Vec::new()),
                ERROR_BUFFER_OVERFLOW => {}
                error => return Err(io::Error::from_raw_os_error(error as i32)),
            }
        }
        Err(io::Error::other("the list of adapters keeps growing"))
    }

    /// # Safety
    /// `adapter` must be null or a list filled in by `GetAdaptersAddresses`.
    unsafe fn read(mut adapter: *const IP_ADAPTER_ADDRESSES_LH) -> Vec<Interface> {
        let mut found = Vec::new();
        // SAFETY: Windows ends every list and string in the structure with a zero.
        unsafe {
            while let Some(a) = adapter.as_ref() {
                adapter = a.Next;
                if a.OperStatus != IfOperStatusUp {
                    continue;
                }
                let length = (0..).take_while(|&i| *a.FriendlyName.add(i) != 0).count();
                let name = std::slice::from_raw_parts(a.FriendlyName, length);
                let name = String::from_utf16_lossy(name);
                let mut unicast = a.FirstUnicastAddress;
                while let Some(u) = unicast.as_ref() {
                    unicast = u.Next;
                    let Some(address) = u.Address.lpSockaddr.as_ref() else {
                        continue;
                    };
                    if address.sa_family != AF_INET {
                        continue;
                    }
                    let address = &*u.Address.lpSockaddr.cast::<SOCKADDR_IN>();
                    let ip = u32::from_be(address.sin_addr.S_un.S_addr);
                    let prefix = u32::from(u.OnLinkPrefixLength).min(32);
                    found.push(Interface {
                        name: name.clone(),
                        ip: Ipv4Addr::from(ip),
                        netmask: Ipv4Addr::from(u32::MAX.checked_shl(32 - prefix).unwrap_or(0)),
                        wireless: a.IfType == IF_TYPE_IEEE80211,
                        default_route: !a.FirstGatewayAddress.is_null(),
                    });
                }
            }
        }
        found
    }
}

fn rank(found: &mut [Interface]) {
    found.sort_by_key(|i| {
        (
            i.is_tailscale(),
            Reverse(i.wireless),
            Reverse(i.default_route),
            i.ip.is_link_local(),
            i.name.clone(),
        )
    });
}

#[cfg(not(windows))]
fn is_wireless(name: &str) -> bool {
    std::path::Path::new("/sys/class/net")
        .join(name)
        .join("wireless")
        .exists()
        || name.starts_with("wl")
}

#[cfg(not(windows))]
fn default_route_interfaces() -> Vec<String> {
    parse_default_routes(&std::fs::read_to_string("/proc/net/route").unwrap_or_default())
}

#[cfg(any(not(windows), test))]
fn parse_default_routes(table: &str) -> Vec<String> {
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let name = fields.next()?;
            (fields.next()? == "00000000").then(|| name.to_owned())
        })
        .collect()
}

/// Only this machine, hosts directly on a physical local network and the user's own
/// Tailscale network may connect. Containers, other VPNs, routed networks and the
/// internet are refused.
pub fn peer_allowed(peer: IpAddr, interfaces: &[Interface]) -> bool {
    match peer.to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || interfaces.iter().any(|i| i.contains(ip)),
        IpAddr::V6(ip) => ip.is_loopback(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Firewall {
    Open,
    /// The command that opens the port.
    Blocked(String),
    Unknown,
}

/// How to open the port by hand when the firewall cannot be read.
pub fn open_port_command(port: u16) -> String {
    if cfg!(windows) {
        format!(
            "netsh advfirewall firewall add rule name=remcon dir=in action=allow protocol=TCP localport={port}"
        )
    } else {
        format!("sudo ufw allow {port}/tcp")
    }
}

fn run(program: &str, args: &[&str]) -> Option<(bool, String)> {
    Command::new(program).args(args).output().ok().map(|o| {
        (
            o.status.success(),
            String::from_utf8_lossy(&o.stdout).trim().to_owned(),
        )
    })
}

pub(crate) fn service_active(unit: &str) -> bool {
    matches!(
        run("systemctl", &["is-active", "--quiet", unit]),
        Some((true, _))
    )
}

/// The firewalld zone that decides about this interface.
pub(crate) fn firewalld_zone(interface: &str) -> String {
    run(
        "firewall-cmd",
        &[&format!("--get-zone-of-interface={interface}")],
    )
    .filter(|(ok, zone)| *ok && !zone.is_empty())
    .or_else(|| run("firewall-cmd", &["--get-default-zone"]))
    .map(|(_, zone)| zone)
    .filter(|zone| !zone.is_empty())
    .unwrap_or_else(|| "public".to_owned())
}

/// Check the common firewalls without needing root.
pub fn firewall(port: u16, interface: &str) -> Firewall {
    #[cfg(windows)]
    if crate::setup::rule_exists() {
        return Firewall::Open;
    }
    if cfg!(windows) {
        // Windows asks by itself the first time a program listens.
        return Firewall::Unknown;
    }
    if service_active("firewalld") {
        let zone_arg = format!("--zone={}", firewalld_zone(interface));
        return match run(
            "firewall-cmd",
            &[&zone_arg, &format!("--query-port={port}/tcp")],
        ) {
            Some((true, _)) => Firewall::Open,
            Some((false, answer)) if answer == "no" => Firewall::Blocked(format!(
                "sudo firewall-cmd --permanent {zone_arg} --add-port={port}/tcp && sudo firewall-cmd --reload"
            )),
            _ => Firewall::Unknown,
        };
    }
    // Reading ufw's and other rules needs root, so we cannot tell whether it is open.
    if ["ufw", "nftables", "iptables"]
        .into_iter()
        .any(service_active)
    {
        return Firewall::Unknown;
    }
    Firewall::Open
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interface(name: &str, ip: &str, mask: &str, wireless: bool, route: bool) -> Interface {
        Interface {
            name: name.into(),
            ip: ip.parse().unwrap(),
            netmask: mask.parse().unwrap(),
            wireless,
            default_route: route,
        }
    }

    #[test]
    fn hotspot_wifi_wins_over_ethernet() {
        let mut list = vec![
            interface("eno1", "192.168.1.5", "255.255.255.0", false, true),
            interface("wlan0", "192.168.43.10", "255.255.255.0", true, false),
        ];
        rank(&mut list);
        assert_eq!(list[0].name, "wlan0");
    }

    #[test]
    fn virtual_interfaces_are_recognised() {
        for name in [
            "lo",
            "docker0",
            "br-14e3404e66fc",
            "veth060473f",
            "virbr0",
            "tun0",
            "vEthernet (WSL)",
            "VMware Network Adapter VMnet8",
        ] {
            assert!(is_virtual(name), "{name}");
        }
        for name in [
            "wlan0", "wlp2s0", "eno1", "enp3s0", "usb0", "Wi-Fi", "Ethernet",
        ] {
            assert!(!is_virtual(name), "{name}");
        }
    }

    #[test]
    fn only_on_link_peers_are_allowed() {
        // The hotspot subnet here sits inside Docker's default range.
        let list = [interface(
            "wlan0",
            "172.17.90.20",
            "255.255.255.0",
            true,
            true,
        )];
        let ok = |ip: &str| peer_allowed(ip.parse().unwrap(), &list);
        assert!(ok("172.17.90.1") && ok("127.0.0.1") && ok("::ffff:172.17.90.1"));
        assert!(!ok("172.17.0.2"), "container");
        assert!(!ok("8.8.8.8") && !ok("192.168.1.2") && !ok("2001:db8::1"));
    }

    #[test]
    fn tailscale_is_allowed_only_through_its_own_interface() {
        let wifi = interface("wlan0", "192.168.43.10", "255.255.255.0", true, true);
        let all = "255.255.255.255";
        let tailscale = interface("tailscale0", "100.101.102.103", all, false, false);
        let peer = "100.70.1.2".parse().unwrap();
        let mut both = [tailscale.clone(), wifi.clone()];
        assert!(peer_allowed(peer, &both));
        assert!(peer_allowed("192.168.43.1".parse().unwrap(), &both));
        for stranger in ["100.128.0.1", "100.63.0.1", "8.8.8.8", "10.0.0.1"] {
            assert!(
                !peer_allowed(stranger.parse().unwrap(), &both),
                "{stranger}"
            );
        }
        rank(&mut both);
        assert_eq!(both[0].name, "wlan0", "the local network is faster");

        // Mobile carriers hand out the same range.
        let carrier = interface("wwan0", "100.80.0.5", "255.192.0.0", false, true);
        assert!(!peer_allowed(peer, &[wifi, carrier]));
        let fake = interface("tailscale0", "10.0.0.5", "255.255.255.0", false, false);
        assert!(!fake.is_tailscale());
        assert!(interface("Tailscale", "100.101.102.103", all, false, false).is_tailscale());
    }

    #[test]
    fn default_route_parsing() {
        let table = "Iface\tDestination\tGateway\nwlan0\t00000000\t4F5311AC\nwlan0\t005311AC\t0\n";
        assert_eq!(parse_default_routes(table), ["wlan0"]);
    }
}
