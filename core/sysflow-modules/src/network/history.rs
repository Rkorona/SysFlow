//! History sampling and link-change events (`state/network.json` baseline + interval deltas).
//!
//! The series follow `docs/protocol.md` §3.29: `rx_kb` / `tx_kb` are **differences of cumulative
//! counters**, and `tcp_established` is instantaneous. A counter that went backwards means a reboot
//! (or a driver reload), so the difference series start one point after the boot instead of writing
//! a fabricated `0` — the same rule the storage module follows.
//!
//! The interval is five minutes for the same reason it is there: a byte counter's difference over a
//! short interval is dominated by sampling noise, and a 5 min point still paints a usable day curve.
//!
//! The baseline file also carries the last seen `link`/default interface, which is what turns a
//! 5-minute sample into the `network_link_changed` event: the comparison is against the *stored*
//! value, so the event survives a daemon restart without repeating itself.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map};

use sysflow_core::event::{EventStore, NewSystemEvent};
use sysflow_core::module::Sample;
use sysflow_core::sysfs::Sysfs;

use super::route::Link;
use super::{counters, route, tcpsock};

pub const FILE_NAME: &str = "network.json";
/// Five minutes, matching every other module's history cadence.
pub const SAMPLE_INTERVAL_S: u64 = 300;
const STATE_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Baseline {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    ts: u64,
    #[serde(default)]
    boot_id: String,
    #[serde(default)]
    uptime_s: f64,
    #[serde(default)]
    counters: Option<counters::Counters>,
    /// Last reported `network.link`, so a change can be recognised without a second table read.
    #[serde(default)]
    link: String,
    /// Last reported `network.default_iface` (empty when there was no default route).
    #[serde(default)]
    default_iface: String,
}

impl Default for Baseline {
    fn default() -> Self {
        Baseline {
            version: 0,
            ts: 0,
            boot_id: String::new(),
            uptime_s: 0.0,
            counters: None,
            link: String::new(),
            default_iface: String::new(),
        }
    }
}

struct StateFile {
    path: PathBuf,
}

impl StateFile {
    fn new(state_dir: &Path) -> Self {
        StateFile {
            path: state_dir.join(FILE_NAME),
        }
    }

    fn load(&self) -> Baseline {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Temporary file + rename, so a killed daemon cannot leave a half-written baseline that would
    /// make the next sample look like a counter rollover.
    fn store(&self, baseline: &Baseline) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let Ok(body) = serde_json::to_string(baseline) else {
            return;
        };
        let tmp = self.path.with_extension("json.tmp");
        if std::fs::write(&tmp, body).is_ok() {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }
}

fn boot_id(fs: &Sysfs) -> String {
    fs.read_str("/proc/sys/kernel/random/boot_id")
        .unwrap_or_default()
}

fn uptime_seconds(fs: &Sysfs) -> f64 {
    fs.read_str("/proc/uptime")
        .ok()
        .and_then(|text| text.split_whitespace().next()?.parse().ok())
        .unwrap_or(0.0)
}

/// Produce one history sample for `state_dir`.
pub fn sample(fs: &Sysfs, state_dir: &Path, now_ts: u64, events: Option<&EventStore>) -> Sample {
    sample_with(
        state_dir,
        now_ts,
        counters::totals(fs),
        route::link(fs),
        tcpsock::established_count(fs),
        boot_id(fs),
        uptime_seconds(fs),
        events,
    )
}

/// The testable core: takes the already-read values instead of touching the filesystem, so the
/// interval, rollover and link-change rules can be exercised on the host.
#[allow(clippy::too_many_arguments)]
fn sample_with(
    state_dir: &Path,
    now_ts: u64,
    totals: Option<counters::Counters>,
    link: Option<Link>,
    established: Option<u64>,
    boot: String,
    uptime: f64,
    events: Option<&EventStore>,
) -> Sample {
    let file = StateFile::new(state_dir);
    let previous = file.load();

    let mut out = Map::new();
    if let Some(established) = established {
        out.insert("tcp_established".into(), json!(established));
    }

    let same_boot =
        previous.version == STATE_VERSION && !boot.is_empty() && boot == previous.boot_id;
    let regressed = match (previous.counters, totals) {
        (Some(old), Some(new)) => new.rx_bytes < old.rx_bytes || new.tx_bytes < old.tx_bytes,
        _ => false,
    };
    let interval_ok = previous.ts > 0 && now_ts > previous.ts && uptime >= previous.uptime_s;
    if same_boot && interval_ok && !regressed {
        if let (Some(old), Some(new)) = (previous.counters, totals) {
            let rx_bytes = new.rx_bytes.saturating_sub(old.rx_bytes);
            let tx_bytes = new.tx_bytes.saturating_sub(old.tx_bytes);
            out.insert("rx_kb".into(), json!(counters::kb(rx_bytes)));
            out.insert("tx_kb".into(), json!(counters::kb(tx_bytes)));
        }
    }

    let link_kind = link
        .as_ref()
        .map(|link| link.kind_str().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let iface = link
        .as_ref()
        .and_then(|link| link.iface.clone())
        .unwrap_or_default();

    // A change is reported from the stored value, not from a previous in-process read, so a daemon
    // restart cannot swallow one and cannot repeat one either.
    if previous.version == STATE_VERSION
        && (previous.link != link_kind || previous.default_iface != iface)
    {
        if let Some(events) = events {
            let before = if previous.link.is_empty() {
                "unknown"
            } else {
                previous.link.as_str()
            };
            let _ = events.emit(
                NewSystemEvent::new(
                    "network",
                    "network",
                    "network_link_changed",
                    "notice",
                    "Network link changed",
                )
                .message(format!("{before} -> {link_kind} ({iface})"))
                .metadata(json!({
                    "link_before": before,
                    "link_after": link_kind,
                    "iface_before": previous.default_iface,
                    "iface_after": iface,
                }))
                .dedupe("network.link", 30),
            );
        }
    }

    file.store(&Baseline {
        version: STATE_VERSION,
        ts: now_ts,
        boot_id: boot,
        uptime_s: uptime,
        counters: totals,
        link: link_kind,
        default_iface: iface,
    });
    out
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::network::ifaces::Kind;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sysflow-network-history-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("state")).unwrap();
        dir
    }

    fn link(kind: Kind, iface: &str) -> Option<Link> {
        Some(Link {
            iface: Some(iface.to_string()),
            kind,
            gateway: None,
        })
    }

    fn counters(rx_bytes: u64, tx_bytes: u64) -> Option<counters::Counters> {
        Some(counters::Counters { rx_bytes, tx_bytes })
    }

    #[test]
    fn first_sample_has_no_delta_series_but_keeps_the_instantaneous_one() {
        let root = temp("first");
        let sample = sample_with(
            &root.join("state"),
            1_000,
            counters(4_000_000, 2_000_000),
            link(Kind::Wifi, "wlan0"),
            Some(7),
            "boot-a".into(),
            1_000.0,
            None,
        );
        assert_eq!(sample["tcp_established"], 7);
        assert!(!sample.contains_key("rx_kb"), "no baseline, no delta");
        assert!(!sample.contains_key("tx_kb"));
        assert!(root.join("state/network.json").exists());
    }

    #[test]
    fn second_sample_reports_the_traffic_between_the_two_points() {
        let root = temp("second");
        let state_dir = root.join("state");
        let _ = sample_with(
            &state_dir,
            1_000,
            counters(1_048_576, 262_144),
            link(Kind::Wifi, "wlan0"),
            Some(7),
            "boot-a".into(),
            1_000.0,
            None,
        );
        let sample = sample_with(
            &state_dir,
            1_300,
            counters(2_097_152, 524_288),
            link(Kind::Wifi, "wlan0"),
            Some(9),
            "boot-a".into(),
            1_300.0,
            None,
        );
        assert_eq!(sample["rx_kb"], 1024);
        assert_eq!(sample["tx_kb"], 256);
        assert_eq!(sample["tcp_established"], 9);
    }

    #[test]
    fn a_reboot_skips_the_delta_series() {
        let root = temp("reboot");
        let state_dir = root.join("state");
        let _ = sample_with(
            &state_dir,
            1_000,
            counters(10_000_000, 10_000_000),
            link(Kind::Wifi, "wlan0"),
            None,
            "boot-a".into(),
            1_000.0,
            None,
        );
        let sample = sample_with(
            &state_dir,
            1_300,
            counters(20_000_000, 20_000_000),
            link(Kind::Wifi, "wlan0"),
            None,
            "boot-b".into(),
            1_300.0,
            None,
        );
        assert!(!sample.contains_key("rx_kb"), "a reboot is a gap, not 0");
        assert!(!sample.contains_key("tx_kb"));
    }

    #[test]
    fn a_counter_rollover_is_treated_like_a_reboot() {
        let root = temp("rollover");
        let state_dir = root.join("state");
        let _ = sample_with(
            &state_dir,
            1_000,
            counters(9_000_000, 9_000_000),
            link(Kind::Wifi, "wlan0"),
            None,
            "boot-a".into(),
            1_000.0,
            None,
        );
        let sample = sample_with(
            &state_dir,
            1_300,
            counters(100, 100),
            link(Kind::Wifi, "wlan0"),
            None,
            "boot-a".into(),
            1_300.0,
            None,
        );
        assert!(!sample.contains_key("rx_kb"));
    }

    #[test]
    fn the_link_event_fires_once_per_transition() {
        let root = temp("link-event");
        let state_dir = root.join("state");
        let events = EventStore::new(&root);
        // First sample only records the baseline: no event for "we learned the link".
        let _ = sample_with(
            &state_dir,
            1_000,
            None,
            link(Kind::Wifi, "wlan0"),
            None,
            "boot-a".into(),
            1_000.0,
            Some(&events),
        );
        assert!(events.list(Default::default()).unwrap().is_empty());

        let _ = sample_with(
            &state_dir,
            1_300,
            None,
            link(Kind::Mobile, "rmnet_data0"),
            None,
            "boot-a".into(),
            1_300.0,
            Some(&events),
        );
        let recorded = events.list(Default::default()).unwrap();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].event_type, "network_link_changed");
        assert_eq!(recorded[0].metadata["link_after"], "mobile");
        assert_eq!(recorded[0].metadata["iface_after"], "rmnet_data0");

        // The same link again is not a change.
        let _ = sample_with(
            &state_dir,
            1_600,
            None,
            link(Kind::Mobile, "rmnet_data0"),
            None,
            "boot-a".into(),
            1_600.0,
            Some(&events),
        );
        assert_eq!(events.list(Default::default()).unwrap().len(), 1);
    }

    #[test]
    fn losing_the_default_route_reports_none() {
        let root = temp("airplane");
        let state_dir = root.join("state");
        let events = EventStore::new(&root);
        let _ = sample_with(
            &state_dir,
            1_000,
            None,
            link(Kind::Wifi, "wlan0"),
            None,
            "boot-a".into(),
            1_000.0,
            Some(&events),
        );
        let _ = sample_with(
            &state_dir,
            1_300,
            None,
            Some(Link::none()),
            None,
            "boot-a".into(),
            1_300.0,
            Some(&events),
        );
        let recorded = events.list(Default::default()).unwrap();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].metadata["link_after"], "none");
        assert_eq!(recorded[0].metadata["iface_after"], "");
    }
}
