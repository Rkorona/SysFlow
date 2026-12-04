//! Network module — phase 1 telemetry.
//!
//! Scope (`docs/network-module-plan.md`): interfaces, their addresses, cumulative traffic, the link
//! kind, the established-socket count, history and the link-change event. Everything here is
//! read-only; Private DNS, Data Saver and the per-app firewall are phases 2 and 3.
//!
//! Two rules shape this module:
//!
//! * **`snapshot` only reads files.** `/proc/net/dev`, `/proc/net/route`, `/proc/net/tcp{,6}` and
//!   `/sys/class/net/*` are single reads, so [`NetworkModule::collect`] must not fork. Anything that
//!   needs `ip`, `settings`, `cmd` or `dumpsys` is a verb with its own on-disk cache (decision N1).
//! * **A missing source omits its item**, never reports `0`: "no counter" and "no traffic" are
//!   different facts, and a client that shows 0 B is claiming the second ([`collect`]).
//!
//! Items are `persist: false` throughout, so this module writes no `config.json` and takes part in
//! neither drift nor boot replay. History needs a baseline file (`state/network.json`), which is
//! module-private state, not a setting.

pub mod connections;
pub mod counters;
pub mod data_saver;
pub mod dns;
pub mod firewall;
pub mod history;
pub mod ifaces;
pub mod probe;
pub mod route;
pub mod tcpsock;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use sysflow_core::command;
use sysflow_core::error::{Error, Result};
use sysflow_core::event::EventStore;
use sysflow_core::module::{ApplyResult, Caps, Module, Sample};
use sysflow_core::schema::{ItemType, Risk, Schema, SchemaItem};
use sysflow_core::sysfs::Sysfs;

/// Device paths the module reads.
pub const CLASS_NET: &str = "/sys/class/net";
pub const PROC_DEV: &str = "/proc/net/dev";
pub const PROC_ROUTE: &str = "/proc/net/route";
pub const PROC_IPV6_ROUTE: &str = "/proc/net/ipv6_route";
pub const PROC_TCP: &str = "/proc/net/tcp";
pub const PROC_TCP6: &str = "/proc/net/tcp6";
pub const PROC_WIRELESS: &str = "/proc/net/wireless";
pub const PROC_IF_INET6: &str = "/proc/net/if_inet6";

/// Item ids (phase 1). All read-only, all `persist: false`.
pub const RX_KB: &str = "network.rx_kb";
pub const TX_KB: &str = "network.tx_kb";
pub const LINK: &str = "network.link";
pub const DEFAULT_IFACE: &str = "network.default_iface";
pub const TCP_ESTABLISHED: &str = "network.tcp_established";

/// Candidate locations of the `ip` helper (a toybox symlink on AOSP).
pub const IP_BINARIES: &[&str] = &["/system/bin/ip", "/system/xbin/ip", "/system/bin/toybox"];

/// `ip -o addr show` is the only fork `network interfaces` performs.
const IP_TIMEOUT: Duration = Duration::from_secs(2);

/// One external command: (resolved executable, argv, timeout) -> stdout.
pub type CommandRunner<'a> = dyn Fn(&str, &[&str], Duration) -> Result<String> + 'a;

/// The real runner, kept a plain function so it can be passed where a [`CommandRunner`] is expected.
pub fn command_runner(exe: &str, args: &[&str], timeout: Duration) -> Result<String> {
    command::run(exe, args, timeout)
}

pub struct NetworkModule {
    fs: Sysfs,
    /// Where the history baseline lives; `None` in unit tests that only drive the parsers.
    state_dir: Option<PathBuf>,
    /// Derived from `state_dir.parent()`, like the memory and display modules.
    events: Option<EventStore>,
}

impl NetworkModule {
    pub fn new(fs: Sysfs) -> Self {
        NetworkModule {
            fs,
            state_dir: None,
            events: None,
        }
    }

    /// Production constructor: `<data_dir>/state` for the baseline, which puts the event journal at
    /// `<data_dir>`.
    pub fn with_state_dir(fs: Sysfs, state_dir: impl Into<PathBuf>) -> Self {
        let state_dir = state_dir.into();
        let events = state_dir.parent().map(EventStore::new);
        NetworkModule {
            fs,
            state_dir: Some(state_dir),
            events,
        }
    }

    pub fn with_events(mut self, events: EventStore) -> Self {
        self.events = Some(events);
        self
    }

    pub fn fs(&self) -> &Sysfs {
        &self.fs
    }

    /// The `network interfaces` payload. A verb, not a snapshot item: it forks `ip` for the address
    /// list. Never cached — measured under 20 ms, and a cached address list would be a lie right
    /// after a network switch.
    pub fn interfaces(&self) -> Value {
        self.interfaces_with(&command_runner)
    }

    pub fn interfaces_with(&self, run: &CommandRunner<'_>) -> Value {
        interfaces_with(&self.fs, run)
    }

    /// Read the read-only items, optionally a subset.
    pub fn collect_with(&self, keys: Option<&[String]>) -> Result<Value> {
        let mut out = Map::new();

        if let Some(totals) = counters::totals(&self.fs) {
            out.insert(RX_KB.to_string(), json!(counters::kb(totals.rx_bytes)));
            out.insert(TX_KB.to_string(), json!(counters::kb(totals.tx_bytes)));
        }
        if let Some(link) = route::link(&self.fs) {
            out.insert(LINK.to_string(), json!(link.kind_str()));
            if let Some(iface) = link.iface {
                out.insert(DEFAULT_IFACE.to_string(), json!(iface));
            }
        }
        if let Some(established) = tcpsock::established_count(&self.fs) {
            out.insert(TCP_ESTABLISHED.to_string(), json!(established));
        }

        if let Some(keys) = keys {
            out.retain(|key, _| keys.iter().any(|wanted| wanted == key));
        }
        Ok(Value::Object(out))
    }
}

/// Build the `network interfaces` payload from a sysfs root and a command runner.
pub fn interfaces_with(fs: &Sysfs, run: &CommandRunner<'_>) -> Value {
    let started = Instant::now();
    let rows = counters::read(fs).unwrap_or_default();
    let totals = counters::totals_from(&rows);
    let by_iface: BTreeMap<&str, &counters::DevCounters> =
        rows.iter().map(|row| (row.name.as_str(), row)).collect();
    let addresses = addresses(fs, run);
    let link = route::link(fs);

    let ifaces: Vec<Value> = ifaces::list(fs)
        .into_iter()
        .map(|iface| {
            let mut value = iface.to_json();
            if let Some(row) = by_iface.get(iface.name.as_str()) {
                value["rx_kb"] = json!(counters::kb(row.rx_bytes));
                value["tx_kb"] = json!(counters::kb(row.tx_bytes));
            }
            if let Some(list) = addresses.get(&iface.name) {
                value["addresses"] = json!(list);
            }
            value
        })
        .collect();

    let mut out = json!({
        "elapsed_ms": 0,
        "ifaces": ifaces,
    });
    if let Some(totals) = totals {
        out["rx_kb"] = json!(counters::kb(totals.rx_bytes));
        out["tx_kb"] = json!(counters::kb(totals.tx_bytes));
    }
    // The legacy main tables first (free), then the authoritative answer: `link`/`default_iface`
    // describe the main tables, `egress` describes where a packet really leaves.
    match &link {
        Some(link) => {
            out["link"] = json!(link.kind_str());
            if let Some(iface) = &link.iface {
                out["default_iface"] = json!(iface);
            }
        }
        // Neither routing table is readable: the link is not "none", it is unknown.
        None => out["link"] = json!("unknown"),
    }
    if let Some(iface) = egress(fs, run) {
        out["egress"] = json!({
            "iface": iface,
            "kind": ifaces::kind_of(&iface).public_str(),
        });
    }
    out["elapsed_ms"] = json!(started.elapsed().as_millis() as u64);
    out
}

/// First existing candidate, as the device path (not the resolved one).
pub fn binary<'a>(fs: &Sysfs, candidates: &[&'a str]) -> Option<&'a str> {
    candidates.iter().copied().find(|path| fs.exists(path))
}

/// Egress interface for a public destination, via `ip route get`.
///
/// Costs one fork, so it belongs to verbs (`network interfaces`, `network probe`) and never to
/// `snapshot`: the 2 s poll must stay fork-free. The answer is what the kernel would actually do,
/// which the legacy `/proc` tables cannot promise on a multi-network Android (see
/// [`route::parse_egress`]).
pub fn egress(fs: &Sysfs, run: &CommandRunner<'_>) -> Option<String> {
    let binary = binary(fs, IP_BINARIES)?;
    let exe = fs.resolve(binary).to_string_lossy().into_owned();
    // A toybox multicall binary needs its own name as argv[0]; the plain `ip` symlink does not.
    let args: Vec<&str> = if binary.ends_with("toybox") {
        vec!["ip", "route", "get", "1.1.1.1"]
    } else {
        vec!["route", "get", "1.1.1.1"]
    };
    let text = run(&exe, &args, IP_TIMEOUT).ok()?;
    route::parse_egress(&text)
}

/// Interface -> `addr/prefix` list.
///
/// `ip -o addr show` is preferred because it reports both families in one fork. Without it (or when
/// it fails) the module falls back to `/proc/net/if_inet6`, which covers IPv6 only — better than
/// reporting no address at all on a ROM without a usable `ip`.
pub fn addresses(fs: &Sysfs, run: &CommandRunner<'_>) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if let Some(binary) = binary(fs, IP_BINARIES) {
        let exe = fs.resolve(binary).to_string_lossy().into_owned();
        // A toybox multicall binary needs its own name as argv[0]; the plain `ip` symlink does not.
        let args: Vec<&str> = if binary.ends_with("toybox") {
            vec!["ip", "-o", "addr", "show"]
        } else {
            vec!["-o", "addr", "show"]
        };
        if let Ok(text) = run(&exe, &args, IP_TIMEOUT) {
            let parsed = parse_ip_addr(&text);
            if !parsed.is_empty() {
                return parsed;
            }
        }
    }
    for (iface, address) in ifaces::ipv6_addresses(fs) {
        out.entry(iface).or_default().push(address);
    }
    out
}

/// Parse `ip -o addr show`.
///
/// One line per address:
/// `2: wlan0    inet 192.168.1.23/24 brd 192.168.1.255 scope global wlan0\  valid_lft …`
pub fn parse_ip_addr(text: &str) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 4 {
            continue;
        }
        // Trailing colon on the index field, and `veth0@if3` for a paired device.
        let iface = fields[1].split('@').next().unwrap_or(fields[1]);
        let iface = iface.trim_end_matches(':');
        let Some(position) = fields
            .iter()
            .position(|field| *field == "inet" || *field == "inet6")
        else {
            continue;
        };
        let Some(address) = fields.get(position + 1) else {
            continue;
        };
        out.entry(iface.to_string())
            .or_default()
            .push((*address).to_string());
    }
    out
}

impl Module for NetworkModule {
    fn id(&self) -> &'static str {
        "network"
    }

    /// `stat` only: `caps` runs on every call, so this must not fork or read a whole table.
    fn probe(&self) -> Caps {
        let interfaces = self.fs.exists(CLASS_NET);
        let counters = self.fs.exists(PROC_DEV);
        if !interfaces && !counters {
            return Caps::unsupported("neither /sys/class/net nor /proc/net/dev is readable");
        }
        let mut features = Vec::new();
        if interfaces {
            features.push("interfaces");
        }
        if counters {
            features.push("counters");
        }
        if self.fs.exists(PROC_ROUTE) || self.fs.exists(PROC_IPV6_ROUTE) {
            features.push("link");
        }
        if self.fs.exists(PROC_TCP) || self.fs.exists(PROC_TCP6) {
            features.push("sockets");
        }
        // Private DNS needs `settings` (P2 Step 4). `stat` only: `caps` must not fork.
        if binary(&self.fs, dns::SETTINGS_BINARIES).is_some() {
            features.push("dns");
        }
        // Data Saver has two backends (P2 Step 5): `cmd netpolicy`, or the settings fallback.
        if binary(&self.fs, data_saver::CMD_BINARIES).is_some()
            || binary(&self.fs, data_saver::SETTINGS_BINARIES).is_some()
        {
            features.push("data_saver");
        }
        Caps::supported(&features)
    }

    fn schema(&self) -> Schema {
        let caps = self.probe();
        let mut items = Vec::new();
        if caps.supported {
            let has = |feature: &str| caps.features.iter().any(|f| f == feature);
            if has("counters") {
                items.push(
                    SchemaItem::new(RX_KB, ItemType::Readonly)
                        .unit("kB")
                        .risk(Risk::Low),
                );
                items.push(
                    SchemaItem::new(TX_KB, ItemType::Readonly)
                        .unit("kB")
                        .risk(Risk::Low),
                );
            }
            if has("link") {
                items.push(SchemaItem::new(LINK, ItemType::Readonly).risk(Risk::Low));
                items.push(SchemaItem::new(DEFAULT_IFACE, ItemType::Readonly).risk(Risk::Low));
            }
            if has("sockets") {
                items.push(SchemaItem::new(TCP_ESTABLISHED, ItemType::Readonly).risk(Risk::Low));
            }
        }
        Schema {
            module: "network".to_string(),
            supported: caps.supported,
            items,
        }
    }

    fn collect(&self, keys: Option<&[String]>) -> Result<Value> {
        self.collect_with(keys)
    }

    fn apply(&self, _req: &Map<String, Value>) -> Result<ApplyResult> {
        // Phase 1 is read-only. `set` is refused by `Schema::validate_request` before it reaches
        // here, and `apply-boot` skips a module with no persisted settings, so this is a guard
        // against a future caller rather than a reachable path today.
        Err(Error::unsupported(
            "the network module has no writable items yet (Private DNS and Data Saver arrive in phase 2)",
        ))
    }

    fn in_snapshot(&self) -> bool {
        true
    }

    fn sample(&self) -> Option<Result<Sample>> {
        let state_dir = self.state_dir.as_deref()?;
        Some(Ok(history::sample(
            &self.fs,
            state_dir,
            sysflow_core::history::now_secs(),
            self.events.as_ref(),
        )))
    }

    /// Five minutes: the traffic curve is a difference of cumulative counters, and the baseline file
    /// keeps it exact across an irregular interval.
    fn sample_interval(&self) -> Option<Duration> {
        self.state_dir
            .as_ref()
            .map(|_| Duration::from_secs(history::SAMPLE_INTERVAL_S))
    }
}

#[cfg(test)]
mod tests;
