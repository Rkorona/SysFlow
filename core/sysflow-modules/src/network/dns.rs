//! Private DNS (phase 2, Step 4).
//!
//! Private DNS is a **verb**, not an item: Android already persists `private_dns_mode` and
//! `private_dns_specifier`, so making SysFlow own them would mean `apply-boot` replaying a value the
//! system kept anyway and the drift loop fighting the user's own choice. The two settings are read
//! through the framework's `settings` binary and cached for 60 s, because the network page polls
//! every 5 s and each `settings get` is a fork.
//!
//! The write is a **two-key transaction**: mode `hostname` without a specifier is a broken resolver,
//! so the hostname goes first and is rolled back when the mode write fails. The read-back after the
//! writes is what decides `mismatch` — a ROM that silently ignores `private_dns_mode` must not look
//! like a successful change.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use sysflow_core::cache;
use sysflow_core::error::{Error, Result};
use sysflow_core::event::{EventStore, NewSystemEvent};
use sysflow_core::sysfs::Sysfs;

use super::{binary, CommandRunner};

/// Candidate locations of the framework's settings binary.
pub const SETTINGS_BINARIES: &[&str] = &["/system/bin/settings", "/system/xbin/settings"];

pub const KEY_MODE: &str = "private_dns_mode";
pub const KEY_SPECIFIER: &str = "private_dns_specifier";

/// The three modes Android understands. `hostname` additionally needs a specifier.
pub const MODES: &[&str] = &["off", "opportunistic", "hostname"];

/// Longest legal DNS name (`settings put global private_dns_specifier` is a hostname, not a URL).
pub const MAX_HOSTNAME: usize = 253;

/// One `settings get` is 23–27 ms on the reference device; the cache has to cover the 5 s page poll.
pub const CACHE_TTL_SECS: u64 = 60;
const CACHE_FILE: &str = "network-dns.json";
const GET_TIMEOUT: Duration = Duration::from_secs(2);
const PUT_TIMEOUT: Duration = Duration::from_secs(3);

/// The two settings that make up Private DNS. Both stay `None` when the ROM has them unset
/// (`settings get` then prints the literal `null`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub mode: Option<String>,
    pub specifier: Option<String>,
}

impl State {
    /// The provider hostname a user would see.
    ///
    /// Android keeps `private_dns_specifier` for **both** TLS modes: `hostname` uses it strictly and
    /// `opportunistic` ("Automatic") uses it as the provider to try opportunistically. The reference
    /// device proves the second case is real — `mode=opportunistic` with
    /// `private_dns_specifier=<provider>.dns.nextdns.io` — so reporting the specifier only for
    /// `hostname` would hide the provider the user actually configured. `off` ignores it.
    pub fn hostname(&self) -> Option<&str> {
        match self.mode.as_deref() {
            Some("hostname") | Some("opportunistic") => {
                self.specifier.as_deref().filter(|name| !name.is_empty())
            }
            _ => None,
        }
    }
}

/// Resolve the `settings` binary for this root, ready to pass to the runner.
fn resolve(fs: &Sysfs) -> Result<String> {
    let bin = binary(fs, SETTINGS_BINARIES).ok_or_else(|| {
        Error::unsupported("this ROM has no settings binary: Private DNS is read-only")
    })?;
    Ok(fs.resolve(bin).to_string_lossy().into_owned())
}

fn get_value(exe: &str, run: &CommandRunner<'_>, key: &str) -> Result<Option<String>> {
    let output = run(exe, &["get", "global", key], GET_TIMEOUT)?;
    Ok(normalize(&output))
}

/// `settings get` prints the literal `null` for an unset key; an empty line means the same thing.
fn normalize(output: &str) -> Option<String> {
    let value = output.trim();
    if value.is_empty() || value == "null" {
        None
    } else {
        Some(value.to_string())
    }
}

/// Cold read of both keys. Fails only when `settings` itself is unusable.
pub fn read(fs: &Sysfs, run: &CommandRunner<'_>) -> Result<State> {
    let exe = resolve(fs)?;
    Ok(State {
        mode: get_value(&exe, run, KEY_MODE)?,
        specifier: get_value(&exe, run, KEY_SPECIFIER)?,
    })
}

/// Read that treats "settings is unusable" as "nothing known", for write paths that only need a
/// rollback target.
fn read_quiet(fs: &Sysfs, run: &CommandRunner<'_>) -> State {
    read(fs, run).unwrap_or_default()
}

fn cache_path(state_dir: Option<&Path>) -> Option<PathBuf> {
    state_dir.map(|dir| dir.join(CACHE_FILE))
}

fn state_from_json(value: &Value) -> State {
    State {
        mode: value
            .get("mode")
            .and_then(Value::as_str)
            .map(str::to_string),
        specifier: value
            .get("specifier")
            .and_then(Value::as_str)
            .map(str::to_string),
    }
}

fn to_json(state: &State) -> Value {
    json!({
        "generated_at": cache::now_secs(),
        "mode": state.mode,
        "specifier": state.specifier,
    })
}

/// Cached read: (state, whether the cache answered). A stale or corrupt cache simply re-reads.
pub fn read_cached(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    run: &CommandRunner<'_>,
) -> Result<(State, bool)> {
    if let Some(path) = cache_path(state_dir) {
        if let Some(value) = cache::read_fresh(&path, CACHE_TTL_SECS) {
            return Ok((state_from_json(&value), true));
        }
    }
    let state = read(fs, run)?;
    if let Some(path) = cache_path(state_dir) {
        cache::write(&path, &to_json(&state));
    }
    Ok((state, false))
}

/// Drop the cached value so the next read sees what was just written.
pub fn invalidate(state_dir: Option<&Path>) {
    if let Some(path) = cache_path(state_dir) {
        let _ = std::fs::remove_file(path);
    }
}

fn put(exe: &str, run: &CommandRunner<'_>, key: &str, value: &str) -> Result<()> {
    run(exe, &["put", "global", key, value], PUT_TIMEOUT).map(|_| ())
}

fn delete(exe: &str, run: &CommandRunner<'_>, key: &str) -> Result<()> {
    run(exe, &["delete", "global", key], PUT_TIMEOUT).map(|_| ())
}

/// Put the previous value back (or delete the key when it was unset before the write).
fn restore(exe: &str, run: &CommandRunner<'_>, key: &str, previous: Option<&str>) -> Result<()> {
    match previous {
        Some(value) => put(exe, run, key, value),
        None => delete(exe, run, key),
    }
}

/// `network dns`: the current mode, the hostname and the modes this Android version understands.
pub fn run(fs: &Sysfs, state_dir: Option<&Path>, run: &CommandRunner<'_>) -> Result<Value> {
    let started = Instant::now();
    let (state, cached) = read_cached(fs, state_dir, run)?;
    Ok(payload(&state, cached, started))
}

fn payload(state: &State, cached: bool, started: Instant) -> Value {
    let mut out = Map::new();
    out.insert("mode".into(), json!(state.mode));
    if let Some(name) = state.hostname() {
        out.insert("hostname".into(), json!(name));
    }
    out.insert("supported_modes".into(), json!(MODES));
    out.insert("source".into(), json!("settings"));
    out.insert("cached".into(), json!(cached));
    out.insert("ms".into(), json!(started.elapsed().as_millis() as u64));
    Value::Object(out)
}

/// A specifier must be a bare DNS name: no scheme, no slash, no spaces, no trailing dot surprises.
pub fn validate_hostname(hostname: &str) -> Result<&str> {
    if hostname.is_empty() {
        return Err(Error::invalid_arg("dns: --hostname must not be empty"));
    }
    if hostname.len() > MAX_HOSTNAME {
        return Err(Error::invalid_arg(format!(
            "dns: --hostname is {} bytes, over the {MAX_HOSTNAME}-byte DNS name limit",
            hostname.len()
        )));
    }
    if hostname
        .chars()
        .any(|ch| ch.is_whitespace() || ch == '/' || ch == ':')
    {
        return Err(Error::invalid_arg(format!(
            "dns: --hostname {hostname:?} must be a bare DNS name (no spaces, '/' or ':')"
        )));
    }
    Ok(hostname)
}

/// `network dns set --mode <mode> [--hostname H]`.
pub fn set(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    events: Option<&EventStore>,
    run: &CommandRunner<'_>,
    mode: &str,
    hostname: Option<&str>,
) -> Result<Value> {
    if !MODES.contains(&mode) {
        return Err(Error::invalid_arg(format!(
            "dns: unknown mode {mode:?}, expected one of {MODES:?}"
        )));
    }
    // `hostname` requires a specifier; `opportunistic` accepts one (the "Automatic" provider);
    // `off` has nothing to resolve with, so a hostname there is a user mistake.
    let hostname = match mode {
        "hostname" => {
            let name = hostname
                .ok_or_else(|| Error::invalid_arg("dns set --mode hostname requires --hostname"))?;
            Some(validate_hostname(name)?)
        }
        "opportunistic" => hostname.map(validate_hostname).transpose()?,
        _ => {
            if hostname.is_some() {
                return Err(Error::invalid_arg(
                    "--hostname only applies to --mode hostname or opportunistic",
                ));
            }
            None
        }
    };

    let started = Instant::now();
    let exe = resolve(fs)?;
    let before = read_quiet(fs, run);

    // Hostname first: `mode=hostname` with an empty specifier is a resolver that cannot resolve.
    let mut written: Vec<(&'static str, Option<String>)> = Vec::new();
    if let Some(name) = hostname {
        if let Err(error) = put(&exe, run, KEY_SPECIFIER, name) {
            rollback(&exe, run, &written);
            invalidate(state_dir);
            return Err(error);
        }
        written.push((KEY_SPECIFIER, before.specifier.clone()));
    }
    if let Err(error) = put(&exe, run, KEY_MODE, mode) {
        rollback(&exe, run, &written);
        invalidate(state_dir);
        return Err(error);
    }
    written.push((KEY_MODE, before.mode.clone()));

    // Cold read: the cache would happily "confirm" the value it still holds.
    let after = read(fs, run).unwrap_or_default();
    invalidate(state_dir);

    let hostname_ok = match hostname {
        Some(name) => after.specifier.as_deref() == Some(name),
        None => true,
    };
    let mismatch = after.mode.as_deref() != Some(mode) || !hostname_ok;

    if before.mode != after.mode || before.specifier != after.specifier {
        emit(events, &before, &after, mode);
    }

    let mut out = Map::new();
    out.insert("mode".into(), json!(after.mode));
    if let Some(name) = after.hostname() {
        out.insert("hostname".into(), json!(name));
    }
    out.insert("supported_modes".into(), json!(MODES));
    out.insert("source".into(), json!("settings"));
    out.insert("mode_before".into(), json!(before.mode));
    if let Some(name) = before.hostname() {
        out.insert("hostname_before".into(), json!(name));
    }
    if mismatch {
        out.insert("mismatch".into(), json!(true));
    }
    out.insert("ms".into(), json!(started.elapsed().as_millis() as u64));
    Ok(Value::Object(out))
}

fn rollback(exe: &str, run: &CommandRunner<'_>, written: &[(&'static str, Option<String>)]) {
    for (key, previous) in written.iter().rev() {
        let _ = restore(exe, run, key, previous.as_deref());
    }
}

/// One event per real transition. A write the ROM ignored produces no event at all.
fn emit(events: Option<&EventStore>, before: &State, after: &State, requested: &str) {
    let Some(events) = events else {
        return;
    };
    let _ = events.emit(
        NewSystemEvent::new(
            "network",
            "network",
            "network_dns_changed",
            "notice",
            "Private DNS changed",
        )
        .message(format!(
            "private DNS {} -> {}",
            describe(before),
            describe(after)
        ))
        .metadata(json!({
            "mode_before": before.mode,
            "mode_after": after.mode,
            "hostname_before": before.hostname(),
            "hostname_after": after.hostname(),
            "requested": requested,
            "source": "network.dns",
        }))
        .dedupe("network.dns", 30),
    );
}

fn describe(state: &State) -> String {
    match (state.mode.as_deref(), state.hostname()) {
        (Some("hostname"), Some(name)) => format!("hostname ({name})"),
        (Some(mode), _) => mode.to_string(),
        (None, _) => "unset".to_string(),
    }
}
