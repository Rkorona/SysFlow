//! Hidden Step 1 diagnostic for the network module.
//!
//! Not part of the protocol. It dumps what the device actually answers so the matrix in
//! `docs/modules/network.md` is filled from measurements instead of guesses, and it answers the
//! open questions of `docs/network-module-plan.md` §3.1 in one run:
//!
//! * which interfaces exist and how they are named,
//! * whether `iptables` / `ip6tables` / `nft` exist, their version, and whether `-m owner` loads,
//! * whether `netd` owns the filter table (a `SYSFLOW_OUT` jump / chain already present),
//! * how slow `dumpsys netstats` is (this decides whether `network apps` is feasible at all),
//! * whether `cmd netpolicy`, `cmd wifi` and the `private_dns_*` settings exist (P2 sources).
//!
//! Every block is failure tolerant: a missing binary or an unexpected OEM format only makes its own
//! block report the problem, never fails the whole probe. Command execution is injected
//! ([`run_with`]) so unit tests never start a process.

use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use sysflow_core::command;
use sysflow_core::sysfs::Sysfs;

use super::ifaces;
use super::route;
use super::tcpsock;
use super::{counters, CommandRunner};
use super::{
    CLASS_NET, IP_BINARIES, PROC_DEV, PROC_IPV6_ROUTE, PROC_ROUTE, PROC_TCP, PROC_TCP6,
    PROC_WIRELESS,
};

/// Small settings / `cmd` reads; anything slower than this is a pathological ROM.
const QUICK_TIMEOUT: Duration = Duration::from_secs(2);
/// `dumpsys netstats` is the big one. It is capped well below the 800 ms the plan budgets so the
/// measurement says "too slow" instead of hanging the probe.
const NETSTATS_TIMEOUT: Duration = Duration::from_secs(8);
/// Raw table excerpts are clipped: the probe exists to answer questions, not to copy the kernel.
const RAW_LINES: usize = 12;
const EXCERPT_LINES: usize = 20;
const EXCERPT_LINE_CHARS: usize = 200;
const RULE_LINES: usize = 40;

pub fn run(fs: &Sysfs) -> Value {
    run_with(fs, &|exe, args, timeout| command::run(exe, args, timeout))
}

/// Probe with an injected command runner (tests, and host runs).
pub fn run_with(fs: &Sysfs, run_command: &CommandRunner<'_>) -> Value {
    let mut notes: Vec<String> = Vec::new();
    let mut out = Map::new();

    out.insert("interfaces".into(), interfaces_block(fs, &mut notes));
    out.insert("counters".into(), counters_block(fs, &mut notes));
    out.insert("route".into(), route_block(fs, &mut notes));
    out.insert("sockets".into(), sockets_block(fs, &mut notes));
    out.insert(
        "wireless".into(),
        raw_file_block(fs, PROC_WIRELESS, &mut notes),
    );
    out.insert("ip".into(), ip_block(fs, run_command, &mut notes));
    out.insert("egress".into(), egress_block(fs, run_command, &mut notes));
    out.insert("dns".into(), dns_block(fs, run_command, &mut notes));
    out.insert(
        "netpolicy".into(),
        netpolicy_block(fs, run_command, &mut notes),
    );
    out.insert("wifi".into(), wifi_block(fs, run_command, &mut notes));
    out.insert(
        "netstats".into(),
        netstats_block(fs, run_command, &mut notes),
    );
    out.insert(
        "firewall".into(),
        firewall_block(fs, run_command, &mut notes),
    );
    out.insert("notes".into(), json!(notes));
    Value::Object(out)
}

fn interfaces_block(fs: &Sysfs, notes: &mut Vec<String>) -> Value {
    let list = ifaces::list(fs);
    if list.is_empty() {
        notes.push(format!("{CLASS_NET} is unreadable or empty"));
    }
    let rows = counters::read(fs).unwrap_or_default();
    let by_name = counters::by_name(&rows);
    json!({
        "supported": fs.exists(CLASS_NET),
        "entries": list.iter().map(|iface| {
            let mut value = iface.to_json();
            if let Some(counters) = by_name.get(&iface.name) {
                value["counters"] = counters.clone();
            }
            // The raw node value, so an unexpected `operstate` string can be read instead of guessed.
            value["operstate"] = json!(fs.read_str(&format!("{CLASS_NET}/{}/operstate", iface.name)).unwrap_or_default());
            value
        }).collect::<Vec<_>>(),
        "kinds": list.iter().map(|iface| json!({
            "name": iface.name,
            "kind": iface.kind.as_str(),
        })).collect::<Vec<_>>(),
    })
}

fn counters_block(fs: &Sysfs, notes: &mut Vec<String>) -> Value {
    let Ok(text) = fs.read_str(PROC_DEV) else {
        notes.push(format!("{PROC_DEV} is unreadable: no traffic counters"));
        return json!({ "supported": false });
    };
    let rows = counters::parse_dev(&text);
    if rows.is_empty() {
        notes.push(format!("{PROC_DEV} parsed to zero rows"));
    }
    json!({
        "supported": true,
        "raw": excerpt(&text, RAW_LINES),
        "parsed": rows.iter().map(|row| json!({
            "name": row.name,
            "rx_kb": counters::kb(row.rx_bytes),
            "tx_kb": counters::kb(row.tx_bytes),
        })).collect::<Vec<_>>(),
        "totals": counters::totals_from(&rows).map(|totals| json!({
            "rx_kb": counters::kb(totals.rx_bytes),
            "tx_kb": counters::kb(totals.tx_bytes),
        })),
    })
}

fn route_block(fs: &Sysfs, notes: &mut Vec<String>) -> Value {
    let v4 = fs.read_str(PROC_ROUTE).ok();
    let v6 = fs.read_str(PROC_IPV6_ROUTE).ok();
    if v4.is_none() && v6.is_none() {
        notes.push("neither /proc/net/route nor /proc/net/ipv6_route is readable".to_string());
    }
    let link = route::link(fs);
    json!({
        "v4_supported": v4.is_some(),
        "v4_raw": v4.as_deref().map(|text| excerpt(text, RAW_LINES)),
        "v4_default": v4.as_deref().and_then(route::parse_v4).map(|route| json!({
            "iface": route.iface,
            "gateway": route.gateway,
            "metric": route.metric,
        })),
        "v6_supported": v6.is_some(),
        "v6_raw": v6.as_deref().map(|text| excerpt(text, RAW_LINES)),
        "v6_default": v6.as_deref().and_then(route::parse_v6).map(|route| json!({
            "iface": route.iface,
            "metric": route.metric,
        })),
        "link": link.as_ref().map(|link| json!({
            "kind": link.kind_str(),
            "iface": link.iface,
            "gateway": link.gateway,
        })),
    })
}

fn sockets_block(fs: &Sysfs, notes: &mut Vec<String>) -> Value {
    let Some(sockets) = tcpsock::read(fs) else {
        notes.push("/proc/net/tcp is unreadable: no socket counts".to_string());
        return json!({ "supported": false });
    };
    let mut by_state: Map<String, Value> = Map::new();
    for socket in &sockets {
        let name = socket.state_name().to_string();
        let entry = by_state.entry(name).or_insert_with(|| json!(0));
        if let Some(count) = entry.as_u64() {
            *entry = json!(count + 1);
        }
    }
    json!({
        "supported": true,
        "total": sockets.len(),
        "established": tcpsock::established(&sockets),
        "by_state": by_state,
        "sample": sockets.iter().take(EXCERPT_LINES).map(|socket| {
            let mut value = socket.to_json();
            value["uid"] = json!(socket.uid);
            value["inode"] = json!(socket.inode);
            value
        }).collect::<Vec<_>>(),
        "raw_v4": fs.read_str(PROC_TCP).ok().as_deref().map(|text| excerpt(text, 6)),
        "raw_v6": fs.read_str(PROC_TCP6).ok().as_deref().map(|text| excerpt(text, 6)),
    })
}

fn raw_file_block(fs: &Sysfs, path: &str, notes: &mut Vec<String>) -> Value {
    match fs.read_str(path) {
        Ok(text) => json!({ "supported": true, "excerpt": excerpt(&text, RAW_LINES) }),
        Err(_) => {
            notes.push(format!("{path} is unreadable"));
            json!({ "supported": false })
        }
    }
}

fn ip_block(fs: &Sysfs, run_command: &CommandRunner<'_>, notes: &mut Vec<String>) -> Value {
    let Some(binary) = IP_BINARIES.iter().copied().find(|path| fs.exists(path)) else {
        notes.push(
            "no ip binary: `network interfaces` reports IPv6 addresses from /proc/net/if_inet6 only"
                .to_string(),
        );
        return json!({ "available": false });
    };
    let exe = executable(fs, binary);
    let args: Vec<&str> = if binary.ends_with("toybox") {
        vec!["ip", "-o", "addr", "show"]
    } else {
        vec!["-o", "addr", "show"]
    };
    let started = Instant::now();
    let result = run_command(&exe, &args, QUICK_TIMEOUT);
    let ms = started.elapsed().as_millis() as u64;
    match result {
        Ok(text) => json!({
            "available": true,
            "binary": binary,
            "ms": ms,
            "parsed": super::parse_ip_addr(&text).iter().map(|(iface, addresses)| json!({
                "iface": iface,
                "addresses": addresses,
            })).collect::<Vec<_>>(),
            "excerpt": excerpt(&text, EXCERPT_LINES),
        }),
        Err(error) => {
            notes.push(format!("ip -o addr show failed after {ms} ms: {error}"));
            json!({ "available": false, "binary": binary, "ms": ms, "error": error.to_string() })
        }
    }
}

/// Which interface a packet to a public address would really leave through.
///
/// The raw `ip route get` answers are kept next to the parsed value: on a multi-network device the
/// legacy `/proc` tables and the kernel's own lookup disagree, and the evidence is what settled it
/// on 2026-12-04 (see `docs/modules/network.md`).
fn egress_block(fs: &Sysfs, run_command: &CommandRunner<'_>, notes: &mut Vec<String>) -> Value {
    let Some(binary) = super::binary(fs, IP_BINARIES) else {
        notes.push("no ip binary: the egress lookup cannot run".to_string());
        return json!({ "available": false });
    };
    let exe = executable(fs, binary);
    let toybox = binary.ends_with("toybox");
    let mut v4: Vec<&str> = if toybox { vec!["ip"] } else { vec![] };
    v4.extend(["route", "get", "1.1.1.1"]);
    let mut v6: Vec<&str> = if toybox { vec!["ip", "-6"] } else { vec!["-6"] };
    v6.extend(["route", "get", "2606:4700:4700::1111"]);
    json!({
        "available": true,
        "v4": run_block(run_command, &exe, &v4, QUICK_TIMEOUT, 4),
        "v6": run_block(run_command, &exe, &v6, QUICK_TIMEOUT, 4),
        "egress": super::egress(fs, run_command),
    })
}

fn dns_block(fs: &Sysfs, run_command: &CommandRunner<'_>, notes: &mut Vec<String>) -> Value {
    let Some(settings) = super::binary(fs, &["/system/bin/settings", "/system/xbin/settings"])
    else {
        notes.push("no settings binary: Private DNS (P2) cannot be implemented".to_string());
        return json!({ "available": false });
    };
    let exe = executable(fs, settings);
    let mut reads = Map::new();
    for key in ["private_dns_mode", "private_dns_specifier"] {
        reads.insert(
            key.to_string(),
            timed(run_command, &exe, &["get", "global", key]),
        );
    }
    json!({ "available": true, "binary": settings, "reads": reads })
}

fn netpolicy_block(fs: &Sysfs, run_command: &CommandRunner<'_>, notes: &mut Vec<String>) -> Value {
    let mut out = Map::new();
    if let Some(cmd) = super::binary(fs, &["/system/bin/cmd", "/system/xbin/cmd"]) {
        let exe = executable(fs, cmd);
        out.insert(
            "restrict_background".into(),
            timed(
                run_command,
                &exe,
                &["netpolicy", "get", "restrict-background"],
            ),
        );
        out.insert(
            "netpolicy_help".into(),
            run_block(run_command, &exe, &["netpolicy", "help"], QUICK_TIMEOUT, 6),
        );
        out.insert("binary".into(), json!(cmd));
        out.insert("available".into(), json!(true));
    } else {
        notes.push("no cmd binary: Data Saver (P2) needs the settings fallback".to_string());
        out.insert("available".into(), json!(false));
    }
    if let Some(settings) = super::binary(fs, &["/system/bin/settings", "/system/xbin/settings"]) {
        let exe = executable(fs, settings);
        out.insert(
            "data_saver_setting".into(),
            timed(run_command, &exe, &["get", "global", "data_saver_mode"]),
        );
    }
    Value::Object(out)
}

fn wifi_block(fs: &Sysfs, run_command: &CommandRunner<'_>, notes: &mut Vec<String>) -> Value {
    let Some(cmd) = super::binary(fs, &["/system/bin/cmd", "/system/xbin/cmd"]) else {
        notes.push("no cmd binary: Wi-Fi status has no source".to_string());
        return json!({ "available": false });
    };
    let exe = executable(fs, cmd);
    let started = Instant::now();
    let result = run_command(&exe, &["wifi", "status"], QUICK_TIMEOUT);
    let ms = started.elapsed().as_millis() as u64;
    match result {
        Ok(text) => json!({
            "available": true,
            "ms": ms,
            "excerpt": excerpt(&text, EXCERPT_LINES),
        }),
        Err(error) => {
            notes.push(format!("cmd wifi status failed after {ms} ms: {error}"));
            json!({ "available": false, "ms": ms, "error": error.to_string() })
        }
    }
}

fn netstats_block(fs: &Sysfs, run_command: &CommandRunner<'_>, notes: &mut Vec<String>) -> Value {
    let Some(dumpsys) = super::binary(fs, &["/system/bin/dumpsys", "/system/xbin/dumpsys"]) else {
        notes.push("no dumpsys binary: `network apps` (P2) is unavailable".to_string());
        return json!({ "available": false });
    };
    let exe = executable(fs, dumpsys);
    let started = Instant::now();
    let result = run_command(&exe, &["netstats"], NETSTATS_TIMEOUT);
    let ms = started.elapsed().as_millis() as u64;
    match result {
        Ok(text) => {
            // The plan budgets 800 ms for the whole parse. Measure, do not assume.
            if ms > 800 {
                notes.push(format!(
                    "dumpsys netstats took {ms} ms (> 800 ms): `network apps` needs the protobuf \
                     directory or a longer cache"
                ));
            }
            // `network apps` (Step 6) needs the per-UID rows, and they sit far below the header
            // this excerpt keeps; sample them here so the format is known before that code exists.
            let uid_lines: Vec<String> = text
                .lines()
                .filter(|line| line.contains("uid="))
                .take(5)
                .map(clip)
                .collect();
            if uid_lines.is_empty() {
                notes.push(
                    "dumpsys netstats prints no `uid=` rows: `network apps` needs another source"
                        .to_string(),
                );
            }
            json!({
                "available": true,
                "ms": ms,
                "lines": text.lines().count(),
                "bytes": text.len(),
                "excerpt": excerpt(&text, EXCERPT_LINES),
                "uid_lines": uid_lines,
            })
        }
        Err(error) => {
            notes.push(format!("dumpsys netstats failed after {ms} ms: {error}"));
            json!({ "available": false, "ms": ms, "error": error.to_string() })
        }
    }
}

/// P3 feasibility: does an `iptables` exist that can match a uid, and does the filter table already
/// contain state `netd` manages?
fn firewall_block(fs: &Sysfs, run_command: &CommandRunner<'_>, notes: &mut Vec<String>) -> Value {
    let candidates = [
        ("iptables", "/system/bin/iptables"),
        ("ip6tables", "/system/bin/ip6tables"),
        ("nft", "/system/bin/nft"),
    ];
    let found: Vec<(&str, &str)> = candidates
        .iter()
        .copied()
        .filter(|(_, path)| fs.exists(path))
        .collect();
    if found.is_empty() {
        notes.push(
            "no iptables/ip6tables/nft: the firewall (P3) cannot be implemented on this ROM"
                .to_string(),
        );
        return json!({ "available": false, "binaries": [] });
    }

    let mut blocks = Map::new();
    for (name, path) in &found {
        let mut block = Map::new();
        let exe = executable(fs, path);
        block.insert("binary".into(), json!(path));
        block.insert("version".into(), timed(run_command, &exe, &["-V"]));
        // `-m owner --help` is the only way to prove the owner match loads without writing a rule:
        // a dry-run insert would change the table we are inspecting.
        block.insert(
            "owner_match".into(),
            run_grep(run_command, &exe, &["-m", "owner", "--help"], "uid-owner"),
        );
        // The filter table as it is *now*: shows netd's own chains and any pre-existing jump.
        block.insert(
            "filter".into(),
            run_block(run_command, &exe, &["-S"], QUICK_TIMEOUT, RULE_LINES),
        );
        if *name == "iptables" {
            block.insert(
                "output".into(),
                run_block(
                    run_command,
                    &exe,
                    &["-S", "OUTPUT"],
                    QUICK_TIMEOUT,
                    RULE_LINES,
                ),
            );
        }
        blocks.insert((*name).to_string(), Value::Object(block));
    }

    // The answer comes from `found`, which is computed over the *full* stdout: `iptables -m owner
    // --help` prints "owner match options" after the generic usage (73 lines on the reference
    // device), so checking the clipped excerpt produced a false "unavailable" there.
    let owner = blocks
        .get("iptables")
        .and_then(|block| block.get("owner_match"))
        .and_then(|match_block| match_block.get("found"))
        .and_then(Value::as_bool);
    if owner == Some(false) {
        notes.push(
            "iptables exists but `-m owner --help` never mentions uid-owner: -m owner is unavailable"
                .to_string(),
        );
    }
    json!({
        "available": true,
        "ipv6": blocks.contains_key("ip6tables"),
        "owner_match": owner,
        "binaries": found.iter().map(|(name, path)| json!({ "name": name, "path": path })).collect::<Vec<_>>(),
        "blocks": Value::Object(blocks),
    })
}

/// Run a command and report whether its **full** stdout contains `needle`, with the matching line
/// as evidence. The excerpt is still clipped for the report; the decision never uses it.
fn run_grep(run_command: &CommandRunner<'_>, exe: &str, args: &[&str], needle: &str) -> Value {
    let started = Instant::now();
    let result = run_command(exe, args, QUICK_TIMEOUT);
    let ms = started.elapsed().as_millis() as u64;
    match result {
        Ok(text) => {
            let line = text.lines().find(|line| line.contains(needle)).map(clip);
            json!({
                "ok": true,
                "ms": ms,
                "lines": text.lines().count(),
                "needle": needle,
                "found": line.is_some(),
                "line": line,
                "excerpt": excerpt(&text, EXCERPT_LINES),
            })
        }
        Err(error) => json!({
            "ok": false,
            "ms": ms,
            "needle": needle,
            "found": false,
            "error": error.to_string(),
        }),
    }
}

/// Run a command and keep the head of its stdout: for the runs where the text itself is the answer.
fn run_block(
    run_command: &CommandRunner<'_>,
    exe: &str,
    args: &[&str],
    timeout: Duration,
    excerpt_lines: usize,
) -> Value {
    let started = Instant::now();
    let result = run_command(exe, args, timeout);
    let ms = started.elapsed().as_millis() as u64;
    match result {
        Ok(text) => json!({
            "ok": true,
            "ms": ms,
            "lines": text.lines().count(),
            "excerpt": excerpt(&text, excerpt_lines.max(1)),
        }),
        Err(error) => json!({ "ok": false, "ms": ms, "error": error.to_string() }),
    }
}

/// The common case: the default timeout, and an excerpt the size of a short listing.
fn timed(run_command: &CommandRunner<'_>, exe: &str, args: &[&str]) -> Value {
    run_block(run_command, exe, args, QUICK_TIMEOUT, EXCERPT_LINES)
}

/// Resolve a device path against the (possibly fake) root so host runs use their own stubs.
fn executable(fs: &Sysfs, path: &str) -> String {
    fs.resolve(path).to_string_lossy().into_owned()
}

/// First `max` lines, each clipped, so one giant table cannot bloat the probe file.
fn excerpt(text: &str, max: usize) -> Vec<String> {
    text.lines().take(max).map(clip).collect()
}

fn clip(line: &str) -> String {
    let trimmed = line.trim_end();
    if trimmed.chars().count() <= EXCERPT_LINE_CHARS {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(EXCERPT_LINE_CHARS).collect();
    out.push_str("...");
    out
}
