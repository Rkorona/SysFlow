//! P3 Step 8 — iptables/ip6tables firewall execution, verification, rollback and status.
//!
//! Pure rule generation and protection gates live in [`super::firewall`]. This module handles:
//! - resolving `iptables` / `ip6tables` binaries (stat-only in `probe()`, forks only in verbs/apply)
//! - atomic chain synchronization (`SYSFLOW_OUT` + single `OUTPUT` jump) with cold read-back
//! - full rollback to the previous rule snapshot on any error or silent kernel/stub no-op
//! - unconditional `firewall off` rescue path (§5.5)
//! - state persistence (`state/network-firewall.json`) and structured events (§6.2)

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use sysflow_core::cache;
use sysflow_core::error::{Error, Result};
use sysflow_core::event::{EventStore, NewSystemEvent};
use sysflow_core::sysfs::Sysfs;

use crate::process::packages::{self, Packages};

use super::firewall::{
    self, BlockedApp, ParsedRule, PendingRule, ProtectionContext, Rule, RulePlan, CHAIN_NAME,
};
use super::{
    ifaces, CommandRunner, FIREWALL_BLOCK_MOBILE, FIREWALL_BLOCK_WIFI, FIREWALL_ENABLED,
    IPTABLES_TIMEOUT,
};

pub const IPTABLES_BINARIES: &[&str] = &["/system/bin/iptables", "/system/xbin/iptables"];
pub const IP6TABLES_BINARIES: &[&str] = &["/system/bin/ip6tables", "/system/xbin/ip6tables"];

const STATE_FILE: &str = "network-firewall.json";
const FW_DEDUPE_WINDOW_S: u64 = 60;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingEntry {
    pub package: String,
    pub uid: u32,
    pub kind: String,
}

impl From<&PendingRule> for PendingEntry {
    fn from(value: &PendingRule) -> Self {
        PendingEntry {
            package: value.package.clone(),
            uid: value.uid,
            kind: value.kind.to_string(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FirewallState {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub block_wifi: BTreeMap<String, bool>,
    #[serde(default)]
    pub block_mobile: BTreeMap<String, bool>,
    #[serde(default)]
    pub protected: BTreeSet<String>,
    #[serde(default)]
    pub iface_hash: String,
    #[serde(default)]
    pub last_sync_ms: Option<u64>,
    #[serde(default)]
    pub pending: Vec<PendingEntry>,
}

/// Stat-only check for `NetworkModule::probe()`.
pub fn has_iptables(fs: &Sysfs) -> bool {
    super::binary(fs, IPTABLES_BINARIES).is_some()
}

#[derive(Debug, Clone)]
pub struct FirewallBins {
    pub v4: String,
    pub v6: Option<String>,
}

pub fn resolve_bins(fs: &Sysfs) -> Result<FirewallBins> {
    let v4 = super::binary(fs, IPTABLES_BINARIES)
        .ok_or_else(|| Error::unsupported("iptables binary not found"))?;
    let v4_resolved = fs.resolve(v4).to_string_lossy().into_owned();
    let v6 =
        super::binary(fs, IP6TABLES_BINARIES).map(|p| fs.resolve(p).to_string_lossy().into_owned());
    Ok(FirewallBins {
        v4: v4_resolved,
        v6,
    })
}

fn state_path(state_dir: &Path) -> PathBuf {
    state_dir.join(STATE_FILE)
}

pub fn load_state(state_dir: Option<&Path>) -> FirewallState {
    let Some(dir) = state_dir else {
        return FirewallState::default();
    };
    let path = state_path(dir);
    let Ok(text) = std::fs::read_to_string(path) else {
        return FirewallState::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_state(state_dir: Option<&Path>, state: &FirewallState) {
    let Some(dir) = state_dir else {
        return;
    };
    if let Ok(value) = serde_json::to_value(state) {
        cache::write(&state_path(dir), &value);
    }
}

pub fn clear_state(state_dir: Option<&Path>) {
    let Some(dir) = state_dir else {
        return;
    };
    let _ = std::fs::remove_file(state_path(dir));
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn emit_event(
    events: Option<&EventStore>,
    event_type: &str,
    severity: &str,
    title: &str,
    message: &str,
    metadata: Value,
    dedupe_key: Option<&str>,
) {
    let Some(store) = events else {
        return;
    };
    let _ = store.emit(NewSystemEvent {
        module: "network".to_string(),
        category: "network".to_string(),
        event_type: event_type.to_string(),
        severity: severity.to_string(),
        title: title.to_string(),
        message: message.to_string(),
        metadata,
        dedupe_key: dedupe_key.map(str::to_string),
        dedupe_window_s: if dedupe_key.is_some() {
            FW_DEDUPE_WINDOW_S
        } else {
            0
        },
    });
}

/// Snapshot of a single table's `SYSFLOW_OUT` state before we mutate it, used for rollback.
#[derive(Debug, Clone)]
struct TableSnapshot {
    had_chain: bool,
    had_jump: bool,
    rules: Vec<ParsedRule>,
}

fn snapshot_table(exe: &str, run: &CommandRunner<'_>) -> TableSnapshot {
    let had_jump = run(exe, &["-C", "OUTPUT", "-j", CHAIN_NAME], IPTABLES_TIMEOUT).is_ok();
    match run(exe, &["-S", CHAIN_NAME], IPTABLES_TIMEOUT) {
        Ok(out) => TableSnapshot {
            had_chain: true,
            had_jump,
            rules: firewall::parse_chain_rules(&out),
        },
        Err(_) => TableSnapshot {
            had_chain: false,
            had_jump,
            rules: Vec::new(),
        },
    }
}

fn ensure_chain_and_apply(exe: &str, run: &CommandRunner<'_>, rules: &[Rule]) -> Result<()> {
    // Create chain if `-S SYSFLOW_OUT` fails; ignore "Chain already exists".
    if run(exe, &["-S", CHAIN_NAME], IPTABLES_TIMEOUT).is_err() {
        if let Err(err) = run(exe, &["-N", CHAIN_NAME], IPTABLES_TIMEOUT) {
            let msg = err.to_string();
            if !msg.contains("already exists") {
                return Err(err);
            }
        }
    }

    run(exe, &["-F", CHAIN_NAME], IPTABLES_TIMEOUT)?;

    for rule in rules {
        let owned = rule.to_args();
        let argv: Vec<&str> = owned.iter().map(String::as_str).collect();
        run(exe, &argv, IPTABLES_TIMEOUT)?;
    }

    if run(exe, &["-C", "OUTPUT", "-j", CHAIN_NAME], IPTABLES_TIMEOUT).is_err() {
        run(exe, &["-A", "OUTPUT", "-j", CHAIN_NAME], IPTABLES_TIMEOUT)?;
    }

    // Cold read-back verification: a stub or broken kernel that returns 0 without applying rules
    // must be caught as a failure, not silently accepted (§9.1).
    let readback_out = run(exe, &["-S", CHAIN_NAME], IPTABLES_TIMEOUT)?;
    let actual = firewall::parse_chain_rules(&readback_out);
    if !rules_match(rules, &actual) {
        return Err(Error::io(format!(
            "firewall read-back mismatch on {exe}: expected {} rule(s), got {}",
            rules.len(),
            actual.len()
        )));
    }
    run(exe, &["-C", "OUTPUT", "-j", CHAIN_NAME], IPTABLES_TIMEOUT)?;
    Ok(())
}

fn rules_match(expected: &[Rule], actual: &[ParsedRule]) -> bool {
    if expected.len() != actual.len() {
        return false;
    }
    expected.iter().all(|want| {
        actual
            .iter()
            .any(|got| got.uid == want.uid && got.iface == want.iface && got.target == want.target)
    })
}

fn restore_table(exe: &str, run: &CommandRunner<'_>, snap: &TableSnapshot) -> Result<()> {
    if !snap.had_chain {
        disable_single_table(exe, run);
        return Ok(());
    }
    run(exe, &["-F", CHAIN_NAME], IPTABLES_TIMEOUT)?;
    for rule in &snap.rules {
        let mut owned = vec![
            "-A".to_string(),
            CHAIN_NAME.to_string(),
            "-m".to_string(),
            "owner".to_string(),
            "--uid-owner".to_string(),
            rule.uid.to_string(),
        ];
        if let Some(iface) = &rule.iface {
            owned.push("-o".to_string());
            owned.push(iface.clone());
        }
        owned.push("-j".to_string());
        owned.push(rule.target.clone());
        let argv: Vec<&str> = owned.iter().map(String::as_str).collect();
        run(exe, &argv, IPTABLES_TIMEOUT)?;
    }
    if snap.had_jump {
        if run(exe, &["-C", "OUTPUT", "-j", CHAIN_NAME], IPTABLES_TIMEOUT).is_err() {
            run(exe, &["-A", "OUTPUT", "-j", CHAIN_NAME], IPTABLES_TIMEOUT)?;
        }
    } else {
        remove_jumps(exe, run);
    }
    Ok(())
}

fn remove_jumps(exe: &str, run: &CommandRunner<'_>) {
    for _ in 0..8 {
        if run(exe, &["-C", "OUTPUT", "-j", CHAIN_NAME], IPTABLES_TIMEOUT).is_err() {
            break;
        }
        if run(exe, &["-D", "OUTPUT", "-j", CHAIN_NAME], IPTABLES_TIMEOUT).is_err() {
            break;
        }
    }
}

fn disable_single_table(exe: &str, run: &CommandRunner<'_>) {
    remove_jumps(exe, run);
    let _ = run(exe, &["-F", CHAIN_NAME], IPTABLES_TIMEOUT);
    let _ = run(exe, &["-X", CHAIN_NAME], IPTABLES_TIMEOUT);
}

fn resolve_packages(fs: &Sysfs, state_dir: Option<&Path>) -> Packages {
    match state_dir.and_then(|dir| dir.parent()) {
        Some(data_dir) => packages::read(fs, data_dir),
        None => match fs.read_lossy("/data/system/packages.list") {
            Ok(text) => Packages::from_packages_list(&text),
            Err(_) => Packages::default(),
        },
    }
}

/// Build `BlockedApp` entries from `(block_wifi, block_mobile)` maps, resolving UIDs from
/// `packages.list` (and rejecting unknown packages so typos fail loudly).
fn build_blocked_apps(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    block_wifi: &BTreeMap<String, bool>,
    block_mobile: &BTreeMap<String, bool>,
) -> Result<Vec<BlockedApp>> {
    let mut pkgs: BTreeSet<&str> = BTreeSet::new();
    for (pkg, on) in block_wifi {
        if *on {
            pkgs.insert(pkg.as_str());
        }
    }
    for (pkg, on) in block_mobile {
        if *on {
            pkgs.insert(pkg.as_str());
        }
    }
    if pkgs.is_empty() {
        return Ok(Vec::new());
    }

    let packages = resolve_packages(fs, state_dir);
    let mut out = Vec::with_capacity(pkgs.len());
    for pkg in pkgs {
        let uid = packages
            .uid_of(pkg)
            .ok_or_else(|| Error::invalid_arg(format!("unknown or uninstalled package: {pkg}")))?;
        out.push(BlockedApp {
            package: pkg.to_string(),
            uid,
            block_wifi: block_wifi.get(pkg).copied().unwrap_or(false),
            block_mobile: block_mobile.get(pkg).copied().unwrap_or(false),
        });
    }
    Ok(out)
}

/// Synchronize the kernel firewall (`iptables` + optional `ip6tables`) to match `desired`.
///
/// If `!desired.enabled` or no app is blocked, all SysFlow chains/jumps are removed (§4.1, §5.5).
/// Otherwise, rules are validated in memory first; any execution or read-back failure rolls back
/// to the previous kernel rules (or disables the firewall if rollback itself fails, §5.4).
pub fn sync_with(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    events: Option<&EventStore>,
    run: &CommandRunner<'_>,
    desired: &FirewallState,
) -> Result<Value> {
    let started = Instant::now();
    let prev_state = load_state(state_dir);

    let has_any_block =
        desired.block_wifi.values().any(|&v| v) || desired.block_mobile.values().any(|&v| v);

    if !desired.enabled || !has_any_block {
        let mut next = desired.clone();
        next.enabled = false;
        next.pending.clear();
        next.iface_hash = current_iface_hash(fs);
        next.last_sync_ms = Some(now_ms());

        if let Ok(bins) = resolve_bins(fs) {
            disable_single_table(&bins.v4, run);
            if let Some(v6) = &bins.v6 {
                disable_single_table(v6, run);
            }
        }
        save_state(state_dir, &next);

        if prev_state.enabled {
            emit_event(
                events,
                "network_firewall_disabled",
                "notice",
                "应用防火墙已关闭",
                "已清空 SYSFLOW_OUT 规则链并移除 OUTPUT 跳转。",
                json!({ "reason": if !desired.enabled { "disabled" } else { "empty_rules" } }),
                Some("network.fw.off"),
            );
        }
        return status_with(fs, state_dir, run);
    }

    let bins = resolve_bins(fs)?;
    let blocked_apps =
        build_blocked_apps(fs, state_dir, &desired.block_wifi, &desired.block_mobile)?;
    let protection = ProtectionContext {
        user_protected: desired.protected.clone(),
        default_launcher: None,
        default_ime: None,
    };
    let iface_list = ifaces::list(fs);
    let plan: RulePlan = firewall::build_plan(&blocked_apps, &iface_list, &protection)?;

    let snap_v4 = snapshot_table(&bins.v4, run);
    let snap_v6 = bins.v6.as_deref().map(|v6| snapshot_table(v6, run));

    let apply_res = (|| -> Result<()> {
        ensure_chain_and_apply(&bins.v4, run, &plan.rules)?;
        if let Some(v6) = &bins.v6 {
            ensure_chain_and_apply(v6, run, &plan.rules)?;
        }
        Ok(())
    })();

    if let Err(err) = apply_res {
        let rb_v4 = restore_table(&bins.v4, run, &snap_v4);
        let rb_v6 = match (&bins.v6, &snap_v6) {
            (Some(v6), Some(snap)) => restore_table(v6, run, snap),
            _ => Ok(()),
        };
        if rb_v4.is_err() || rb_v6.is_err() {
            disable_single_table(&bins.v4, run);
            if let Some(v6) = &bins.v6 {
                disable_single_table(v6, run);
            }
        }
        emit_event(
            events,
            "network_firewall_failed",
            "error",
            "应用防火墙同步失败",
            &format!("规则同步失败并已回滚：{err}"),
            json!({ "error": err.to_string(), "rule_count": plan.rules.len() }),
            None,
        );
        return Err(err);
    }

    let next = FirewallState {
        enabled: true,
        block_wifi: desired.block_wifi.clone(),
        block_mobile: desired.block_mobile.clone(),
        protected: desired.protected.clone(),
        iface_hash: plan.iface_hash.clone(),
        last_sync_ms: Some(now_ms()),
        pending: plan.pending.iter().map(PendingEntry::from).collect(),
    };
    save_state(state_dir, &next);

    emit_event(
        events,
        "network_firewall_applied",
        "warning",
        "应用防火墙规则已同步",
        &format!("已同步 {} 条内核防火墙规则。", plan.rules.len()),
        json!({
            "rules": plan.rules.len(),
            "pending": next.pending.len(),
            "ipv6": bins.v6.is_some(),
        }),
        Some("network.fw.sync"),
    );

    let mut st = status_with(fs, state_dir, run)?;
    st["ms"] = json!(started.elapsed().as_millis() as u64);
    Ok(st)
}

/// Unconditional `sysflow network firewall off` (§5.5). Never checks safe mode or state.
pub fn off_with(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    events: Option<&EventStore>,
    run: &CommandRunner<'_>,
) -> Result<Value> {
    let started = Instant::now();
    let bins = resolve_bins(fs)?;

    disable_single_table(&bins.v4, run);
    if let Some(v6) = &bins.v6 {
        disable_single_table(v6, run);
    }

    let mut state = load_state(state_dir);
    let was_enabled = state.enabled;
    state.enabled = false;
    state.pending.clear();
    state.last_sync_ms = Some(now_ms());
    save_state(state_dir, &state);

    if was_enabled {
        emit_event(
            events,
            "network_firewall_disabled",
            "notice",
            "应用防火墙已关闭",
            "已通过应急/手动关闭清空规则链。",
            json!({ "manual": true }),
            Some("network.fw.off"),
        );
    }

    Ok(json!({
        "enabled": false,
        "flushed": [CHAIN_NAME],
        "jump_removed": true,
        "ms": started.elapsed().as_millis() as u64,
    }))
}

/// Read live firewall status (`network firewall status`).
pub fn status_with(fs: &Sysfs, state_dir: Option<&Path>, run: &CommandRunner<'_>) -> Result<Value> {
    let bins = resolve_bins(fs)?;
    let state = load_state(state_dir);

    let jump_v4 = run(
        &bins.v4,
        &["-C", "OUTPUT", "-j", CHAIN_NAME],
        IPTABLES_TIMEOUT,
    )
    .is_ok();
    let rules_v4 = run(&bins.v4, &["-S", CHAIN_NAME], IPTABLES_TIMEOUT)
        .map(|out| firewall::parse_chain_rules(&out))
        .unwrap_or_default();

    let (jump_v6, rules_v6) = match &bins.v6 {
        Some(v6) => {
            let j = run(v6, &["-C", "OUTPUT", "-j", CHAIN_NAME], IPTABLES_TIMEOUT).is_ok();
            let r = run(v6, &["-S", CHAIN_NAME], IPTABLES_TIMEOUT)
                .map(|out| firewall::parse_chain_rules(&out))
                .unwrap_or_default();
            (j, r)
        }
        None => (true, Vec::new()),
    };

    let jump_installed = jump_v4 && (bins.v6.is_none() || jump_v6);
    let expected = expected_rule_count(fs, state_dir, &state);
    let synced = if state.enabled {
        jump_installed
            && rules_v4.len() == expected
            && (bins.v6.is_none() || rules_v6.len() == expected)
            && state.iface_hash == current_iface_hash(fs)
    } else {
        !jump_v4 && rules_v4.is_empty() && (bins.v6.is_none() || (!jump_v6 && rules_v6.is_empty()))
    };

    let wifi_pkgs: Vec<&str> = state
        .block_wifi
        .iter()
        .filter(|(_, on)| **on)
        .map(|(pkg, _)| pkg.as_str())
        .collect();
    let mobile_pkgs: Vec<&str> = state
        .block_mobile
        .iter()
        .filter(|(_, on)| **on)
        .map(|(pkg, _)| pkg.as_str())
        .collect();

    Ok(json!({
        "enabled": state.enabled,
        "backend": "iptables",
        "ipv6": bins.v6.is_some(),
        "chains": [CHAIN_NAME],
        "jump_installed": jump_installed,
        "rules": {
            "v4": rules_v4.len(),
            "v6": rules_v6.len(),
            "expected": expected,
        },
        "blocked": {
            "wifi": wifi_pkgs,
            "mobile": mobile_pkgs,
        },
        "pending": state.pending,
        "last_sync_ms": state.last_sync_ms,
        "synced": synced,
    }))
}

/// Force rebuild from the saved firewall state (`network firewall resync`).
pub fn resync_with(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    events: Option<&EventStore>,
    run: &CommandRunner<'_>,
) -> Result<Value> {
    let state = load_state(state_dir);
    sync_with(fs, state_dir, events, run, &state)
}

/// Compute `iface_hash` for current `/sys/class/net` interfaces without forking.
pub fn current_iface_hash(fs: &Sysfs) -> String {
    let iface_list = ifaces::list(fs);
    firewall::build_plan(&[], &iface_list, &ProtectionContext::default())
        .map(|p| p.iface_hash)
        .unwrap_or_default()
}

fn expected_rule_count(fs: &Sysfs, state_dir: Option<&Path>, state: &FirewallState) -> usize {
    if !state.enabled {
        return 0;
    }
    let Ok(apps) = build_blocked_apps(fs, state_dir, &state.block_wifi, &state.block_mobile) else {
        return 0;
    };
    let iface_list = ifaces::list(fs);
    firewall::build_plan(
        &apps,
        &iface_list,
        &ProtectionContext {
            user_protected: state.protected.clone(),
            ..Default::default()
        },
    )
    .map(|p| p.rules.len())
    .unwrap_or(0)
}

/// Reverse-parse live kernel rules (`iptables -S SYSFLOW_OUT` + `-C OUTPUT -j SYSFLOW_OUT`)
/// into schema items (`network.firewall.enabled`, `block_wifi`, `block_mobile`).
///
/// Only called when `keys` explicitly asks for firewall items — never during `snapshot()`.
pub fn collect_firewall_items(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    run: &CommandRunner<'_>,
    keys: &[String],
) -> Result<serde_json::Map<String, Value>> {
    let mut out = serde_json::Map::new();
    let wants = |k: &str| keys.iter().any(|wanted| wanted == k);
    if !wants(FIREWALL_ENABLED) && !wants(FIREWALL_BLOCK_WIFI) && !wants(FIREWALL_BLOCK_MOBILE) {
        return Ok(out);
    }

    let bins = resolve_bins(fs)?;
    let jump_v4 = run(
        &bins.v4,
        &["-C", "OUTPUT", "-j", CHAIN_NAME],
        IPTABLES_TIMEOUT,
    )
    .is_ok();
    let rules_v4 = run(&bins.v4, &["-S", CHAIN_NAME], IPTABLES_TIMEOUT)
        .map(|text| firewall::parse_chain_rules(&text))
        .unwrap_or_default();

    let enabled = jump_v4 && !rules_v4.is_empty();
    if wants(FIREWALL_ENABLED) {
        out.insert(FIREWALL_ENABLED.to_string(), json!(enabled));
    }

    if wants(FIREWALL_BLOCK_WIFI) || wants(FIREWALL_BLOCK_MOBILE) {
        let packages = resolve_packages(fs, state_dir);
        let mut wifi_map = serde_json::Map::new();
        let mut mobile_map = serde_json::Map::new();

        for rule in &rules_v4 {
            let Some(names) = packages.names(rule.uid) else {
                continue;
            };
            let (is_wifi, is_mobile) = match rule.iface.as_deref() {
                None => (true, true),
                Some(name) => match ifaces::kind_of(name) {
                    ifaces::Kind::Wifi => (true, false),
                    ifaces::Kind::Mobile => (false, true),
                    _ => (false, false),
                },
            };
            for pkg in names {
                if is_wifi {
                    wifi_map.insert(pkg.clone(), json!(true));
                }
                if is_mobile {
                    mobile_map.insert(pkg.clone(), json!(true));
                }
            }
        }

        if wants(FIREWALL_BLOCK_WIFI) {
            out.insert(FIREWALL_BLOCK_WIFI.to_string(), Value::Object(wifi_map));
        }
        if wants(FIREWALL_BLOCK_MOBILE) {
            out.insert(FIREWALL_BLOCK_MOBILE.to_string(), Value::Object(mobile_map));
        }
    }

    Ok(out)
}

/// Lightweight drift check for `NetworkModule::drift()`:
/// - Checks whether `jump_installed`, rule counts, or `iface_hash` no longer match the persisted
///   firewall configuration.
pub fn has_drifted(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    enabled: bool,
    block_wifi: &BTreeMap<String, bool>,
    block_mobile: &BTreeMap<String, bool>,
    run: &CommandRunner<'_>,
) -> bool {
    let Ok(bins) = resolve_bins(fs) else {
        return false;
    };
    let state = load_state(state_dir);

    let has_blocks = block_wifi.values().any(|&v| v) || block_mobile.values().any(|&v| v);
    if !enabled || !has_blocks {
        let jump_v4 = run(
            &bins.v4,
            &["-C", "OUTPUT", "-j", CHAIN_NAME],
            IPTABLES_TIMEOUT,
        )
        .is_ok();
        let jump_v6 = bins.v6.as_deref().is_some_and(|v6| {
            run(v6, &["-C", "OUTPUT", "-j", CHAIN_NAME], IPTABLES_TIMEOUT).is_ok()
        });
        return jump_v4 || jump_v6;
    }

    if state.iface_hash != current_iface_hash(fs) {
        return true;
    }

    let Ok(apps) = build_blocked_apps(fs, state_dir, block_wifi, block_mobile) else {
        return true;
    };
    let iface_list = ifaces::list(fs);
    let Ok(plan) = firewall::build_plan(
        &apps,
        &iface_list,
        &ProtectionContext {
            user_protected: state.protected.clone(),
            ..Default::default()
        },
    ) else {
        return true;
    };

    let v4_ok = run(
        &bins.v4,
        &["-C", "OUTPUT", "-j", CHAIN_NAME],
        IPTABLES_TIMEOUT,
    )
    .is_ok()
        && run(&bins.v4, &["-S", CHAIN_NAME], IPTABLES_TIMEOUT)
            .map(|out| rules_match(&plan.rules, &firewall::parse_chain_rules(&out)))
            .unwrap_or(false);
    if !v4_ok {
        return true;
    }

    if let Some(v6) = &bins.v6 {
        let v6_ok = run(v6, &["-C", "OUTPUT", "-j", CHAIN_NAME], IPTABLES_TIMEOUT).is_ok()
            && run(v6, &["-S", CHAIN_NAME], IPTABLES_TIMEOUT)
                .map(|out| rules_match(&plan.rules, &firewall::parse_chain_rules(&out)))
                .unwrap_or(false);
        if !v6_ok {
            return true;
        }
    }

    false
}
