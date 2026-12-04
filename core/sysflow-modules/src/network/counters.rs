//! `/proc/net/dev` — cumulative bytes per interface.
//!
//! The table is a single read with no fork, so it is the one source the 2 s `snapshot` may touch
//! (`docs/network-module-plan.md`, decision N1). Only two of the sixteen columns are used: received
//! bytes (the first) and transmitted bytes (the ninth, i.e. the first of the transmit half).
//!
//! `kB` in this module means 1024 bytes, the same unit the storage module reports, so the two
//! traffic/capacity numbers on one page cannot disagree about what a "kB" is.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use sysflow_core::error::Result;
use sysflow_core::sysfs::Sysfs;

use super::PROC_DEV;

/// Byte counters of every non-loopback interface, added up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counters {
    #[serde(default)]
    pub rx_bytes: u64,
    #[serde(default)]
    pub tx_bytes: u64,
}

/// One `/proc/net/dev` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevCounters {
    pub name: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

/// Bytes to the module's `kB` (1024 bytes).
pub fn kb(bytes: u64) -> u64 {
    bytes / 1024
}

/// Parse the table.
///
/// A malformed row is **skipped**, not fatal: a vendor kernel that adds a column must not take the
/// whole module down, and a missing interface is visible on its own. Rows are kept in file order.
pub fn parse_dev(text: &str) -> Vec<DevCounters> {
    let mut out = Vec::new();
    for line in text.lines() {
        // The two header lines have no colon, so they fall out here as well.
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let fields: Vec<&str> = rest.split_whitespace().collect();
        // 8 receive counters then 8 transmit counters; the transmit half starts at index 8.
        if fields.len() < 9 {
            continue;
        }
        let (Ok(rx_bytes), Ok(tx_bytes)) = (fields[0].parse::<u64>(), fields[8].parse::<u64>())
        else {
            continue;
        };
        out.push(DevCounters {
            name: name.to_string(),
            rx_bytes,
            tx_bytes,
        });
    }
    out
}

/// `lo` is the only interface the kernel always names this way, and loopback traffic is never
/// "network usage" for a user.
fn is_loopback(name: &str) -> bool {
    name == "lo"
}

/// Sum the table, excluding loopback. `None` when the kernel reports no usable row at all: an empty
/// total is indistinguishable from "no traffic", and the caller must be able to tell them apart.
pub fn totals_from(rows: &[DevCounters]) -> Option<Counters> {
    let mut total = Counters::default();
    let mut seen = false;
    for row in rows.iter().filter(|row| !is_loopback(&row.name)) {
        total.rx_bytes = total.rx_bytes.saturating_add(row.rx_bytes);
        total.tx_bytes = total.tx_bytes.saturating_add(row.tx_bytes);
        seen = true;
    }
    seen.then_some(total)
}

pub fn read(fs: &Sysfs) -> Result<Vec<DevCounters>> {
    Ok(parse_dev(&fs.read_str(PROC_DEV)?))
}

/// Totals for the read-only items and the history baseline.
pub fn totals(fs: &Sysfs) -> Option<Counters> {
    let rows = read(fs).ok()?;
    totals_from(&rows)
}

/// Per-interface counters as the `network interfaces` payload wants them.
pub fn by_name(rows: &[DevCounters]) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    for row in rows {
        out.insert(
            row.name.clone(),
            serde_json::json!({
                "rx_kb": kb(row.rx_bytes),
                "tx_kb": kb(row.tx_bytes),
            }),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real header, so the parser is exercised against the shape it will meet.
    const TABLE: &str = "Inter-|   Receive                                                |  Transmit\n \
                         face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    lo:     1000       8    0    0    0     0          0         0     1000       8    0    0    0     0       0          0\n wlan0:  1048576     100    0    0    0     0          0         0   209715      50    0    0    0     0       0          0\nrmnet_data0:    0       0    0    0    0     0          0         0        0       0    0    0    0     0       0          0\n";

    #[test]
    fn parses_both_counter_halves() {
        let rows = parse_dev(TABLE);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].name, "wlan0");
        assert_eq!(rows[1].rx_bytes, 1_048_576);
        assert_eq!(rows[1].tx_bytes, 209_715);
    }

    #[test]
    fn totals_skip_loopback() {
        let total = totals_from(&parse_dev(TABLE)).unwrap();
        assert_eq!(total.rx_bytes, 1_048_576);
        assert_eq!(total.tx_bytes, 209_715);
    }

    #[test]
    fn a_table_with_only_loopback_has_no_total() {
        let only_lo = "  lo: 1000 8 0 0 0 0 0 0 1000 8 0 0 0 0 0 0\n";
        assert_eq!(totals_from(&parse_dev(only_lo)), None);
    }

    #[test]
    fn malformed_rows_are_skipped_not_fatal() {
        let text = " wlan0: 10 1 0 0 0 0 0 0 20 1 0 0 0 0 0 0\n \
                    broken-line-without-colon\n \
                    short: 1 2 3\n \
                    wlan1: notanumber 1 0 0 0 0 0 0 2 1 0 0 0 0 0 0\n \
                    wlan2: 5 1 0 0 0 0 0 0 6 1 0 0 0 0 0 0\n";
        let rows = parse_dev(text);
        assert_eq!(
            rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(),
            vec!["wlan0", "wlan2"]
        );
    }

    #[test]
    fn kb_is_binary() {
        assert_eq!(kb(2048), 2);
        assert_eq!(kb(1023), 0);
    }
}
