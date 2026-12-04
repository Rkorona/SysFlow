//! Data Saver (phase 2, Step 5).
//!
//! Like Private DNS this is a **verb**: the framework owns `restrict-background`, so replaying it at
//! boot would overwrite a choice the user made in system settings.
//!
//! Two backends, in that order:
//!
//! 1. `cmd netpolicy set restrict-background true|false` — the real Data Saver switch, which also
//!    covers the "unrestricted apps" list the framework keeps.
//! 2. `settings put global data_saver_mode enabled|disabled` — the fallback for ROMs without a
//!    working `netpolicy` service. Whether this key drives anything is exactly what the device probe
//!    measures (`network probe` reports both), so the verb reports which backend answered instead of
//!    pretending they are interchangeable.
//!
//! A write is only reported as applied after a **cold read-back**; a ROM that ignores it produces
//! `mismatch: true` and keeps its own value.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use sysflow_core::cache;
use sysflow_core::error::{Error, Result};
use sysflow_core::event::{EventStore, NewSystemEvent};
use sysflow_core::sysfs::Sysfs;

use super::{binary, CommandRunner};

/// Candidate locations of the framework `cmd` helper.
pub const CMD_BINARIES: &[&str] = &["/system/bin/cmd", "/system/xbin/cmd"];
/// Candidate locations of the framework's settings binary.
pub const SETTINGS_BINARIES: &[&str] = &["/system/bin/settings", "/system/xbin/settings"];

/// The settings key the fallback writes (AOSP name, pending device confirmation).
pub const KEY_DATA_SAVER: &str = "data_saver_mode";

/// One `cmd netpolicy get` is a Java round-trip, the settings key is a file-ish read; the cache only
/// has to cover the 5 s page poll.
pub const CACHE_TTL_SECS: u64 = 60;
const CACHE_FILE: &str = "network-data-saver.json";
const GET_TIMEOUT: Duration = Duration::from_secs(2);
const PUT_TIMEOUT: Duration = Duration::from_secs(3);

/// Which backend answered. Kept as the protocol string, so the client can explain the difference.
pub const SOURCE_CMD: &str = "cmd netpolicy";
pub const SOURCE_SETTINGS: &str = "settings";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// `None` when neither backend could be read: "unknown" is not "off".
    pub enabled: Option<bool>,
    pub source: Option<&'static str>,
}

fn resolve(fs: &Sysfs, candidates: &[&'static str]) -> Option<String> {
    binary(fs, candidates).map(|path| fs.resolve(path).to_string_lossy().into_owned())
}

/// `Restrict background: true`, `restrict-background=true`, `true` — the three shapes seen in the
/// wild. Anything else yields `None` rather than a guessed default.
pub fn parse_bool(text: &str) -> Option<bool> {
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    for line in &lines {
        let lower = line.to_ascii_lowercase();
        // A multi-line answer is a labelled report ("Restrict background: true"); only the labelled
        // line may decide. A single-line answer is the value itself.
        if lines.len() > 1 && !lower.contains("restrict") {
            continue;
        }
        for token in lower.split(|ch: char| !ch.is_ascii_alphanumeric()) {
            match token {
                "true" | "enabled" | "on" | "1" => return Some(true),
                "false" | "disabled" | "off" | "0" => return Some(false),
                _ => {}
            }
        }
    }
    None
}

/// `cmd netpolicy get restrict-background`, when the service and the command both exist.
fn read_cmd(cmd: &str, run: &CommandRunner<'_>) -> Result<bool> {
    let output = run(
        cmd,
        &["netpolicy", "get", "restrict-background"],
        GET_TIMEOUT,
    )?;
    parse_bool(&output).ok_or_else(|| {
        Error::unsupported(format!(
            "cmd netpolicy get returned an unrecognised answer: {:?}",
            output.trim()
        ))
    })
}

/// The settings fallback. Absent key (`null`) means "never set", which for Data Saver means off.
fn read_settings(settings: &str, run: &CommandRunner<'_>) -> Result<bool> {
    let output = run(settings, &["get", "global", KEY_DATA_SAVER], GET_TIMEOUT)?;
    let value = output.trim();
    if value.is_empty() || value == "null" {
        return Ok(false);
    }
    parse_bool(value).ok_or_else(|| {
        Error::unsupported(format!(
            "settings {KEY_DATA_SAVER} is not a Data Saver state: {value:?}"
        ))
    })
}

/// Cold read: `cmd netpolicy` first, the settings key when that service is missing or silent.
pub fn read(fs: &Sysfs, run: &CommandRunner<'_>) -> Result<State> {
    if let Some(cmd) = resolve(fs, CMD_BINARIES) {
        if let Ok(enabled) = read_cmd(&cmd, run) {
            return Ok(State {
                enabled: Some(enabled),
                source: Some(SOURCE_CMD),
            });
        }
    }
    if let Some(settings) = resolve(fs, SETTINGS_BINARIES) {
        return Ok(State {
            enabled: Some(read_settings(&settings, run)?),
            source: Some(SOURCE_SETTINGS),
        });
    }
    Err(Error::unsupported(
        "no cmd and no settings binary: Data Saver cannot be read on this ROM",
    ))
}

fn read_quiet(fs: &Sysfs, run: &CommandRunner<'_>) -> State {
    read(fs, run).unwrap_or_default()
}

fn cache_path(state_dir: Option<&Path>) -> Option<PathBuf> {
    state_dir.map(|dir| dir.join(CACHE_FILE))
}

pub fn read_cached(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    run: &CommandRunner<'_>,
) -> Result<(State, bool)> {
    if let Some(path) = cache_path(state_dir) {
        if let Some(value) = cache::read_fresh(&path, CACHE_TTL_SECS) {
            let state = State {
                enabled: value.get("enabled").and_then(Value::as_bool),
                source: value.get("source").and_then(Value::as_str).and_then(
                    |source| match source {
                        SOURCE_CMD => Some(SOURCE_CMD),
                        SOURCE_SETTINGS => Some(SOURCE_SETTINGS),
                        _ => None,
                    },
                ),
            };
            return Ok((state, true));
        }
    }
    let state = read(fs, run)?;
    if let Some(path) = cache_path(state_dir) {
        cache::write(
            &path,
            &json!({
                "generated_at": cache::now_secs(),
                "enabled": state.enabled,
                "source": state.source,
            }),
        );
    }
    Ok((state, false))
}

pub fn invalidate(state_dir: Option<&Path>) {
    if let Some(path) = cache_path(state_dir) {
        let _ = std::fs::remove_file(path);
    }
}

/// `network data-saver`: the current switch plus which backend answered.
pub fn run(fs: &Sysfs, state_dir: Option<&Path>, run: &CommandRunner<'_>) -> Result<Value> {
    let started = Instant::now();
    let (state, cached) = read_cached(fs, state_dir, run)?;
    let mut out = Map::new();
    if let Some(enabled) = state.enabled {
        out.insert("enabled".into(), json!(enabled));
    }
    if let Some(source) = state.source {
        out.insert("source".into(), json!(source));
    }
    out.insert("cached".into(), json!(cached));
    out.insert("ms".into(), json!(started.elapsed().as_millis() as u64));
    Ok(Value::Object(out))
}

/// `network data-saver set on|off`.
pub fn set(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    events: Option<&EventStore>,
    run: &CommandRunner<'_>,
    on: bool,
) -> Result<Value> {
    let started = Instant::now();
    let before = read_quiet(fs, run);
    let flag = if on { "true" } else { "false" };

    let mut cmd_error: Option<String> = None;
    let mut applied: Option<(bool, &'static str)> = None;

    if let Some(cmd) = resolve(fs, CMD_BINARIES) {
        match run(
            &cmd,
            &["netpolicy", "set", "restrict-background", flag],
            PUT_TIMEOUT,
        ) {
            Ok(_) => {
                // `cmd netpolicy set` exits 0 even when the policy manager ignores it, so the only
                // trustworthy answer is a fresh read.
                if read_cmd(&cmd, run).is_ok_and(|now| now == on) {
                    applied = Some((on, SOURCE_CMD));
                } else {
                    cmd_error = Some("cmd netpolicy kept its previous value".to_string());
                }
            }
            Err(error) => cmd_error = Some(error.to_string()),
        }
    }

    if applied.is_none() {
        let settings = resolve(fs, SETTINGS_BINARIES).ok_or_else(|| {
            Error::unsupported(format!(
                "no usable Data Saver backend{}",
                cmd_error
                    .as_deref()
                    .map(|error| format!(": {error}"))
                    .unwrap_or_default()
            ))
        })?;
        let value = if on { "enabled" } else { "disabled" };
        run(
            &settings,
            &["put", "global", KEY_DATA_SAVER, value],
            PUT_TIMEOUT,
        )?;
        let now = read_settings(&settings, run).unwrap_or(!on);
        applied = Some((now, SOURCE_SETTINGS));
    }

    let (read_back, source) = applied.expect("one backend always assigns a value");
    invalidate(state_dir);

    let mismatch = read_back != on;
    if before.enabled.is_some() && before.enabled != Some(read_back) {
        emit(events, before.enabled, read_back, source);
    }

    let mut out = Map::new();
    out.insert("enabled".into(), json!(read_back));
    out.insert("source".into(), json!(source));
    if let Some(previous) = before.enabled {
        out.insert("before".into(), json!(previous));
    }
    if mismatch {
        out.insert("mismatch".into(), json!(true));
    }
    if let Some(error) = cmd_error {
        // Only interesting when the fallback had to answer; it explains why the source is settings.
        out.insert("cmd_error".into(), json!(error));
    }
    out.insert("ms".into(), json!(started.elapsed().as_millis() as u64));
    Ok(Value::Object(out))
}

fn emit(events: Option<&EventStore>, before: Option<bool>, after: bool, source: &'static str) {
    let Some(events) = events else {
        return;
    };
    let _ = events.emit(
        NewSystemEvent::new(
            "network",
            "network",
            "network_data_saver_changed",
            "info",
            "Data Saver changed",
        )
        .message(format!(
            "Data Saver {} -> {}",
            before.map(on_off).unwrap_or("unknown"),
            on_off(after)
        ))
        .metadata(json!({
            "enabled_before": before,
            "enabled_after": after,
            "source": source,
        }))
        .dedupe("network.data_saver", 30),
    );
}

fn on_off(value: bool) -> &'static str {
    if value {
        "on"
    } else {
        "off"
    }
}
