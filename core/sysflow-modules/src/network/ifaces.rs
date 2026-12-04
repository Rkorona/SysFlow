//! `/sys/class/net` — the interface list, its state and its classification.
//!
//! Classification is by **name prefix only**. Android has no stable per-interface type API that works
//! without a binder call, and the naming conventions below are what the platform and every vendor
//! HAL follow in practice (`docs/network-module-plan.md` §4.2). A name that matches nothing is
//! reported as `unknown` instead of being guessed at.
//!
//! Every field is optional: a driver that does not expose `speed` (or a Wi-Fi interface that reports
//! `-1` because it is down) must leave the key out rather than claim a value.

use serde::Serialize;
use serde_json::{json, Value};

use sysflow_core::sysfs::Sysfs;

use super::CLASS_NET;

/// Interface kinds. `None` is reserved for "there is no link at all" and is never returned by
/// [`kind_of`]; `Loopback` only ever comes from `lo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    None,
    Wifi,
    Mobile,
    Ethernet,
    Vpn,
    Loopback,
    Unknown,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::None => "none",
            Kind::Wifi => "wifi",
            Kind::Mobile => "mobile",
            Kind::Ethernet => "ethernet",
            Kind::Vpn => "vpn",
            Kind::Loopback => "loopback",
            Kind::Unknown => "unknown",
        }
    }

    /// The kinds `network.link` may report: the values a client renders. A default route through
    /// `lo` (a broken setup, but possible) is reported as `unknown` rather than inventing a seventh
    /// public value.
    pub fn public_str(self) -> &'static str {
        match self {
            Kind::Loopback => Kind::Unknown.as_str(),
            other => other.as_str(),
        }
    }
}

/// Classify an interface by name.
///
/// Order matters: `rmnet_data0` must be recognised before the generic `unknown` fallback, while the
/// `vpn` prefixes are checked last because `ppp0` is also the classic mobile-data name on some old
/// Qualcomm stacks — those report `rmnet*`/`ccmni*` today, so the modern reading wins.
pub fn kind_of(name: &str) -> Kind {
    let name = name.to_ascii_lowercase();
    if name == "lo" || name.starts_with("lo:") {
        return Kind::Loopback;
    }
    const MOBILE: &[&str] = &["rmnet", "ccmni", "pdp", "wwan", "seth"];
    const VPN: &[&str] = &["tun", "ppp", "wg", "ipsec"];
    if name.starts_with("wlan") || name.starts_with("wifi") {
        Kind::Wifi
    } else if MOBILE.iter().any(|prefix| name.starts_with(prefix)) {
        Kind::Mobile
    } else if name.starts_with("eth") {
        Kind::Ethernet
    } else if VPN.iter().any(|prefix| name.starts_with(prefix)) {
        Kind::Vpn
    } else {
        Kind::Unknown
    }
}

/// One interface as `/sys/class/net/<name>` describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Iface {
    pub name: String,
    pub kind: Kind,
    /// `operstate` is up (or `unknown`, which is what loopback and several virtual drivers report).
    pub up: bool,
    /// The carrier flag, when the driver exposes it: "is there a cable/association".
    pub carrier: Option<bool>,
    pub mtu: Option<u64>,
    pub mac: Option<String>,
    /// Link speed in Mbit/s. The kernel answers `-1` (or an error) when the link is down.
    pub speed_mbps: Option<i64>,
}

impl Iface {
    fn base(&self) -> String {
        format!("{CLASS_NET}/{}", self.name)
    }

    pub fn to_json(&self) -> Value {
        let mut out = json!({
            "name": self.name,
            "kind": self.kind.as_str(),
            "up": self.up,
        });
        if let Some(carrier) = self.carrier {
            out["carrier"] = json!(carrier);
        }
        if let Some(mtu) = self.mtu {
            out["mtu"] = json!(mtu);
        }
        if let Some(mac) = &self.mac {
            out["mac"] = json!(mac);
        }
        if let Some(speed) = self.speed_mbps {
            out["speed_mbps"] = json!(speed);
        }
        out
    }

    /// Absolute path of this interface inside the (possibly fake) root.
    pub fn path(&self, fs: &Sysfs) -> String {
        fs.resolve(&self.base()).to_string_lossy().into_owned()
    }
}

/// Read one interface, tolerating every missing node.
fn read_one(fs: &Sysfs, name: &str) -> Iface {
    let base = format!("{CLASS_NET}/{name}");
    let operstate = fs
        .read_str(&format!("{base}/operstate"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let carrier = fs
        .read_str(&format!("{base}/carrier"))
        .ok()
        .and_then(|value| match value.trim() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        });
    // `down` and `dormant` mean "not carrying traffic"; `unknown` is what loopback and some virtual
    // drivers report permanently, so treating it as down would hide `lo` and every VPN tun.
    let up = match operstate.as_str() {
        "up" | "unknown" => true,
        "" => carrier.unwrap_or(false),
        _ => false,
    };
    let mtu = fs
        .read_str(&format!("{base}/mtu"))
        .ok()
        .and_then(|v| v.parse().ok());
    let mac = fs
        .read_str(&format!("{base}/address"))
        .ok()
        .filter(|value| !value.is_empty());
    let speed_mbps = fs
        .read_str(&format!("{base}/speed"))
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|speed| *speed > 0);
    Iface {
        name: name.to_string(),
        kind: kind_of(name),
        up,
        carrier,
        mtu,
        mac,
        speed_mbps,
    }
}

/// Every interface under `/sys/class/net`, in name order (`Sysfs::list_dir` sorts).
pub fn list(fs: &Sysfs) -> Vec<Iface> {
    let Ok(names) = fs.list_dir(CLASS_NET) else {
        return Vec::new();
    };
    names
        .iter()
        .filter(|name| !name.is_empty())
        .map(|name| read_one(fs, name))
        .collect()
}

/// The interface's addresses as `addr/prefix` strings, read without forking.
///
/// Only IPv6 is available here (`/proc/net/if_inet6`); the IPv4 half comes from `ip -o addr show`
/// in [`super::addresses`]. Line format:
/// `<32 hex digits> <index> <prefix len> <scope> <flags> <interface>`.
pub fn ipv6_addresses(fs: &Sysfs) -> Vec<(String, String)> {
    let Ok(text) = fs.read_str("/proc/net/if_inet6") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 6 {
            continue;
        }
        let (Some(address), Some(prefix)) = (
            super::tcpsock::format_v6(fields[0]),
            u8::from_str_radix(fields[2], 16).ok(),
        ) else {
            continue;
        };
        out.push((fields[5].to_string(), format!("{address}/{prefix}")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_classify_the_known_families() {
        assert_eq!(kind_of("wlan0"), Kind::Wifi);
        assert_eq!(kind_of("wifi0"), Kind::Wifi);
        assert_eq!(kind_of("rmnet_data0"), Kind::Mobile);
        assert_eq!(kind_of("rmnet_ipa0"), Kind::Mobile);
        assert_eq!(kind_of("ccmni0"), Kind::Mobile);
        assert_eq!(kind_of("pdp0"), Kind::Mobile);
        assert_eq!(kind_of("wwan0"), Kind::Mobile);
        assert_eq!(kind_of("eth0"), Kind::Ethernet);
        assert_eq!(kind_of("tun0"), Kind::Vpn);
        assert_eq!(kind_of("ppp0"), Kind::Vpn);
        assert_eq!(kind_of("wg0"), Kind::Vpn);
        assert_eq!(kind_of("lo"), Kind::Loopback);
        assert_eq!(kind_of("dummy0"), Kind::Unknown);
        assert_eq!(kind_of("sit0"), Kind::Unknown);
    }

    #[test]
    fn only_public_kinds_reach_the_link_item() {
        let public = ["none", "wifi", "mobile", "ethernet", "vpn", "unknown"];
        for kind in [
            Kind::None,
            Kind::Wifi,
            Kind::Mobile,
            Kind::Ethernet,
            Kind::Vpn,
            Kind::Loopback,
            Kind::Unknown,
        ] {
            assert!(
                public.contains(&kind.public_str()),
                "{} is not a protocol value",
                kind.public_str()
            );
        }
    }
}
