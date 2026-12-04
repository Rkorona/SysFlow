//! Default route detection — which interface currently carries the device's traffic.
//!
//! `/proc/net/route` (IPv4) is the primary source: one read, no fork, and it is the table Android's
//! own connectivity service also consults. `/proc/net/ipv6_route` is only a fallback for the rare
//! v6-only setup, because the two tables disagree often enough that mixing them would produce an
//! unstable `link` value.
//!
//! The interface **name** is all the module needs: the link kind (`wifi` / `mobile` / …) is derived
//! from it by [`super::ifaces::kind_of`], never by asking `dumpsys connectivity`.

use std::fmt;

use sysflow_core::sysfs::Sysfs;

use super::ifaces::{self, Kind};
use super::{PROC_IPV6_ROUTE, PROC_ROUTE};

/// `RTF_UP`: the route is usable. A default route without it is a leftover.
const RTF_UP: u64 = 0x0001;

/// One default route as the kernel reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultRoute {
    pub iface: String,
    pub gateway: Option<String>,
    /// Kernel metric; the lowest metric wins when several tables claim a default.
    pub metric: u64,
}

/// What `network.link` / `network.default_iface` report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// `None` in airplane mode (or any state with no default route).
    pub iface: Option<String>,
    /// The interface's [`Kind`], or [`Kind::Unknown`] when the name is not classifiable.
    pub kind: Kind,
    pub gateway: Option<String>,
}

/// The interface an `ip route get` answer would send a packet out of.
///
/// Android resolves routes by fwmark and `ip rule`, and the legacy `/proc/net/route` main table is
/// **not** authoritative once two networks are up (measured 2026-12-04: Wi-Fi connected, cellular
/// still up, main table pointing at the cellular interface). `ip route get` runs exactly the lookup
/// an app's socket does, so it is the only honest answer to "which link is current".
pub fn parse_egress(text: &str) -> Option<String> {
    let fields: Vec<&str> = text.split_whitespace().collect();
    let position = fields.iter().position(|field| *field == "dev")?;
    let iface = fields.get(position + 1)?.trim_end_matches(':');
    if iface.is_empty() || iface.starts_with('(') {
        return None;
    }
    Some(iface.to_string())
}

impl Link {
    /// No default route: airplane mode, or a device with no network at all.
    pub fn none() -> Self {
        Link {
            iface: None,
            kind: Kind::None,
            gateway: None,
        }
    }

    /// The value of `network.link`: one of the protocol's six strings, never a seventh.
    pub fn kind_str(&self) -> &'static str {
        self.kind.public_str()
    }
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.iface {
            Some(iface) => write!(f, "{} via {iface}", self.kind.as_str()),
            None => f.write_str(self.kind.as_str()),
        }
    }
}

/// Decode the little-endian hex IPv4 the kernel prints (`0102A8C0` -> `192.168.2.1`).
///
/// The octets are stored low byte first, so the hex string is the address reversed in 4-byte groups.
pub fn ipv4_from_hex(hex: &str) -> Option<String> {
    if hex.len() != 8 {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    let bytes = value.to_le_bytes();
    Some(format!(
        "{}.{}.{}.{}",
        bytes[0], bytes[1], bytes[2], bytes[3]
    ))
}

/// `/proc/net/route` — pick the lowest-metric default route that is up.
///
/// Several defaults exist on a phone with Wi-Fi and mobile data both connected; the kernel prefers
/// the lowest metric, and that is the interface the traffic really leaves through.
pub fn parse_v4(text: &str) -> Option<DefaultRoute> {
    let mut best: Option<DefaultRoute> = None;
    for line in text.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 8 {
            continue;
        }
        // Destination 0.0.0.0 with mask 0.0.0.0 is the default route.
        if fields[1] != "00000000" || fields[7] != "00000000" {
            continue;
        }
        let flags = u64::from_str_radix(fields[3], 16).unwrap_or(0);
        if flags & RTF_UP == 0 {
            continue;
        }
        let metric = fields[6].parse::<u64>().unwrap_or(0);
        let candidate = DefaultRoute {
            iface: fields[0].to_string(),
            gateway: ipv4_from_hex(fields[2]).filter(|gateway| gateway != "0.0.0.0"),
            metric,
        };
        let better = best
            .as_ref()
            .map(|current| candidate.metric < current.metric)
            .unwrap_or(true);
        if better {
            best = Some(candidate);
        }
    }
    best
}

/// `/proc/net/ipv6_route` — fallback for a v6-only default.
///
/// Columns: destination (32 hex), destination prefix length (2 hex), source, source prefix,
/// next hop (32 hex), metric (8 hex), refcount, use, flags, interface.
pub fn parse_v6(text: &str) -> Option<DefaultRoute> {
    let mut best: Option<DefaultRoute> = None;
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 {
            continue;
        }
        let default = fields[0].chars().all(|c| c == '0') && fields[1] == "00";
        if !default {
            continue;
        }
        let flags = u64::from_str_radix(fields[8], 16).unwrap_or(0);
        if flags & RTF_UP == 0 {
            continue;
        }
        let iface = fields[9];
        if iface.is_empty() || iface == "lo" {
            continue;
        }
        let metric = u64::from_str_radix(fields[5], 16).unwrap_or(0);
        let candidate = DefaultRoute {
            iface: iface.to_string(),
            gateway: None,
            metric,
        };
        let better = best
            .as_ref()
            .map(|current| candidate.metric < current.metric)
            .unwrap_or(true);
        if better {
            best = Some(candidate);
        }
    }
    best
}

/// The default route, IPv4 first and IPv6 only as a fallback.
pub fn default_route(fs: &Sysfs) -> Option<DefaultRoute> {
    if let Ok(text) = fs.read_str(PROC_ROUTE) {
        if let Some(route) = parse_v4(&text) {
            return Some(route);
        }
    }
    let text = fs.read_str(PROC_IPV6_ROUTE).ok()?;
    parse_v6(&text)
}

/// The `network.link` view of the device.
///
/// `None` means "this kernel exposes neither routing table", which is different from an *empty*
/// table: the first must omit the item, the second reports `none` (airplane mode).
pub fn link(fs: &Sysfs) -> Option<Link> {
    let v4 = fs.read_str(PROC_ROUTE).ok();
    let v6 = fs.read_str(PROC_IPV6_ROUTE).ok();
    if v4.is_none() && v6.is_none() {
        return None;
    }
    let route = v4
        .as_deref()
        .and_then(parse_v4)
        .or_else(|| v6.as_deref().and_then(parse_v6));
    Some(match route {
        Some(route) => Link {
            // A default route through `lo` is a broken setup, not a link type a user knows: report
            // it as `unknown` instead of adding a seventh value to the protocol.
            kind: match ifaces::kind_of(&route.iface) {
                Kind::Loopback => Kind::Unknown,
                kind => kind,
            },
            iface: Some(route.iface),
            gateway: route.gateway,
        },
        None => Link::none(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const V4: &str =
        "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
                      wlan0\t00000000\t0102A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
                      rmnet_data0\t00000000\t00000000\t0001\t0\t0\t0\t00000000\t0\t0\t0\n\
                      wlan0\t0002A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n";

    #[test]
    fn lowest_metric_default_wins() {
        let route = parse_v4(V4).unwrap();
        assert_eq!(route.iface, "rmnet_data0");
        assert_eq!(route.metric, 0);
    }

    #[test]
    fn a_default_without_a_gateway_still_counts() {
        let text = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n\
                    rmnet_data0\t00000000\t00000000\t0001\t0\t0\t0\t00000000\n";
        let route = parse_v4(text).unwrap();
        assert_eq!(route.iface, "rmnet_data0");
        assert_eq!(route.gateway, None, "0.0.0.0 is not a gateway");
    }

    #[test]
    fn non_default_and_down_routes_are_ignored() {
        let only_specific = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n\
                             wlan0\t0002A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\n";
        assert!(parse_v4(only_specific).is_none());
        let down_default = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n\
                            wlan0\t00000000\t0102A8C0\t0000\t0\t0\t0\t00000000\n";
        assert!(parse_v4(down_default).is_none(), "RTF_UP is required");
    }

    #[test]
    fn ipv4_hex_is_decoded_little_endian() {
        assert_eq!(ipv4_from_hex("0102A8C0").as_deref(), Some("192.168.2.1"));
        assert_eq!(ipv4_from_hex("0100007F").as_deref(), Some("127.0.0.1"));
        assert_eq!(ipv4_from_hex("zzzz"), None);
    }

    #[test]
    fn ipv6_fallback_finds_the_default_route() {
        let text = "00000000000000000000000000000000 00 00000000000000000000000000000000 00 \
                    00000000000000000000000000000000 00000400 00000001 00000000 00000003 rmnet_data0\n\
                    00000000000000000000000000000000 00 00000000000000000000000000000000 00 \
                    00000000000000000000000000000000 00000001 00000001 00000000 00000001 wlan0\n";
        let route = parse_v6(text).unwrap();
        assert_eq!(route.iface, "wlan0", "the lower metric must win");
    }

    #[test]
    fn empty_tables_mean_no_link_not_an_unknown_one() {
        let header = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n";
        let link = parse_v4(header)
            .map(|route| route.iface)
            .unwrap_or_else(|| Link::none().kind_str().to_string());
        assert_eq!(link, "none");
    }
}
