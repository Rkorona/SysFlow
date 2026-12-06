//! Background auto-start tracking via `logcat -b events -v epoch -d -s am_proc_start`.
//!
//! Incrementally ingests `am_proc_start` records into `app.json` (`AutostartState`), excludes
//! foreground `activity` launches, and emits `excessive_autostart` events into `EventStore`
//! when a non-protected package crosses `EXCESSIVE_AUTOSTART_THRESHOLD` in the current day.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};

use sysflow_core::cache;
use sysflow_core::error::{Error, Result};
use sysflow_core::event::{EventStore, NewSystemEvent};
use sysflow_core::sysfs::Sysfs;

use super::state::{self, AutostartPackageStats};
use super::{binary, CommandRunner, FIXED_DENYLIST};

pub const LOGCAT_BINARIES: &[&str] = &["/system/bin/logcat", "/system/xbin/logcat"];
const LOGCAT_TIMEOUT: Duration = Duration::from_secs(4);
pub const EXCESSIVE_AUTOSTART_THRESHOLD: u64 = 10;
pub const EXCESSIVE_AUTOSTART_DEDUPE_S: u64 = 6 * 3_600;
pub const DEFAULT_AUTOSTART_LIMIT: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcStartRecord {
    pub ts_ms: u64,
    pub pid: u32,
    pub uid: u32,
    pub package: String,
    pub process_name: String,
    pub hosting_type: String,
    pub hosting_name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PollSummary {
    pub parsed_records: usize,
    pub new_background_starts: u64,
    pub active_packages: usize,
    pub top_count: u64,
}

/// Parse `logcat -b events -v epoch -d -s am_proc_start` output.
///
/// Expected line shape:
/// `1733486400.123  1234  5678 I am_proc_start: [0,12345,10367,com.tencent.mm,broadcast,{com.tencent.mm/com.tencent.mm.booter.NotifyReceiver}]`
pub fn parse_am_proc_start_lines(text: &str) -> Vec<ProcStartRecord> {
    let mut out = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || !line.contains("am_proc_start") {
            continue;
        }
        let Some(marker_idx) = line.find("am_proc_start:") else {
            continue;
        };
        let prefix = line[..marker_idx].trim();
        let payload = line[marker_idx + "am_proc_start:".len()..].trim();
        let Some(inner) = payload.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
            continue;
        };

        let cols: Vec<&str> = inner.splitn(6, ',').collect();
        if cols.len() < 6 {
            continue;
        }
        let Ok(pid) = cols[1].trim().parse::<u32>() else {
            continue;
        };
        let Ok(uid) = cols[2].trim().parse::<u32>() else {
            continue;
        };
        let process_name = cols[3].trim().to_string();
        let hosting_type = cols[4].trim().to_ascii_lowercase();
        let hosting_name = cols[5].trim().to_string();

        let Some(package) = extract_package(&process_name, &hosting_name) else {
            continue;
        };
        let ts_ms = parse_epoch_ts_ms(prefix).unwrap_or(0);

        out.push(ProcStartRecord {
            ts_ms,
            pid,
            uid,
            package,
            process_name,
            hosting_type,
            hosting_name,
        });
    }
    out
}

/// Returns `true` for background/passive process starts (broadcast, service, job, content provider,
/// restart, etc.) and `false` for foreground activity launches.
pub fn is_background_start(hosting_type: &str) -> bool {
    let normalized = hosting_type.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return false;
    }
    !normalized.contains("activity")
}

fn parse_epoch_ts_ms(prefix: &str) -> Option<u64> {
    let first_token = prefix.split_whitespace().next()?;
    let (secs_str, frac_str) = match first_token.split_once('.') {
        Some((s, f)) => (s, f),
        None => (first_token, "0"),
    };
    let secs = secs_str.parse::<u64>().ok()?;
    let ms_part = if frac_str.len() >= 3 {
        frac_str[..3].parse::<u64>().ok()?
    } else {
        let mut padded = frac_str.to_string();
        while padded.len() < 3 {
            padded.push('0');
        }
        padded.parse::<u64>().ok()?
    };
    Some(secs.saturating_mul(1_000).saturating_add(ms_part))
}

fn extract_package(process_name: &str, hosting_name: &str) -> Option<String> {
    let trimmed_host = hosting_name
        .trim()
        .trim_start_matches('{')
        .trim_end_matches('}');
    if let Some((pkg_part, _)) = trimmed_host.split_once('/') {
        let pkg = pkg_part.trim();
        if is_plausible_pkg(pkg) {
            return Some(pkg.to_string());
        }
    }
    let base_proc = process_name
        .split(':')
        .next()
        .unwrap_or(process_name)
        .trim();
    if is_plausible_pkg(base_proc) {
        return Some(base_proc.to_string());
    }
    None
}

fn is_plausible_pkg(s: &str) -> bool {
    !s.is_empty()
        && s.contains('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_newer_than_watermark(rec: &ProcStartRecord, last_ts_ms: u64, last_pid: u32) -> bool {
    if last_ts_ms == 0 {
        return true;
    }
    if rec.ts_ms > 0 {
        rec.ts_ms > last_ts_ms || (rec.ts_ms == last_ts_ms && rec.pid > last_pid)
    } else {
        rec.pid != last_pid
    }
}

pub fn poll_and_record(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    events: Option<&EventStore>,
    run: &CommandRunner<'_>,
) -> Result<PollSummary> {
    let Some(logcat) = binary(fs, LOGCAT_BINARIES) else {
        return Err(Error::unsupported("logcat binary not found"));
    };
    let raw = run(
        &fs.resolve(logcat).to_string_lossy(),
        &["-b", "events", "-v", "epoch", "-d", "-s", "am_proc_start"],
        LOGCAT_TIMEOUT,
    )?;
    let records = parse_am_proc_start_lines(&raw);
    let now_secs = cache::now_secs();
    Ok(ingest_records(state_dir, events, &records, now_secs))
}

pub fn ingest_records(
    state_dir: Option<&Path>,
    events: Option<&EventStore>,
    records: &[ProcStartRecord],
    now_secs: u64,
) -> PollSummary {
    let mut app_state = state::load(state_dir);
    let day_rolled = app_state.autostart.roll_day(now_secs);
    let prev_ts_ms = app_state.autostart.last_log_ts_ms;
    let prev_pid = app_state.autostart.last_log_pid;

    let mut max_ts_ms = prev_ts_ms;
    let mut max_pid = prev_pid;
    let mut new_bg = 0u64;
    let mut touched = BTreeSet::new();

    for rec in records {
        if !is_newer_than_watermark(rec, prev_ts_ms, prev_pid) {
            continue;
        }
        if rec.ts_ms > max_ts_ms {
            max_ts_ms = rec.ts_ms;
            max_pid = rec.pid;
        } else if rec.ts_ms == max_ts_ms && rec.pid > max_pid {
            max_pid = rec.pid;
        }

        if !is_background_start(&rec.hosting_type) {
            continue;
        }

        let entry = app_state
            .autostart
            .packages
            .entry(rec.package.clone())
            .or_default();
        entry.count = entry.count.saturating_add(1);
        entry.total_count = entry.total_count.saturating_add(1);
        let effective_ts = if rec.ts_ms > 0 {
            rec.ts_ms
        } else {
            now_secs.saturating_mul(1_000)
        };
        if effective_ts >= entry.last_ts_ms {
            entry.last_ts_ms = effective_ts;
            if !rec.hosting_name.is_empty() {
                entry.last_component = Some(
                    rec.hosting_name
                        .trim_start_matches('{')
                        .trim_end_matches('}')
                        .to_string(),
                );
            }
        }
        *entry.by_type.entry(rec.hosting_type.clone()).or_insert(0) += 1;
        new_bg = new_bg.saturating_add(1);
        touched.insert(rec.package.clone());
    }

    if day_rolled || new_bg > 0 || max_ts_ms != prev_ts_ms || max_pid != prev_pid {
        app_state.autostart.last_log_ts_ms = max_ts_ms;
        app_state.autostart.last_log_pid = max_pid;
        app_state.autostart.last_poll_secs = now_secs;
        state::save(state_dir, &app_state);
    }

    if let Some(store) = events {
        for pkg in &touched {
            if FIXED_DENYLIST.contains(&pkg.as_str()) || app_state.protected.contains(pkg) {
                continue;
            }
            let Some(stats) = app_state.autostart.packages.get(pkg) else {
                continue;
            };
            if stats.count < EXCESSIVE_AUTOSTART_THRESHOLD {
                continue;
            }
            let top_type = stats.top_type().unwrap_or("background");
            let _ = store.emit(
                NewSystemEvent::new(
                    "app",
                    "lifecycle",
                    "excessive_autostart",
                    "warning",
                    "app auto-started frequently in background",
                )
                .message(format!(
                    "{pkg} background-started {} times today (top: {top_type})",
                    stats.count
                ))
                .metadata(json!({
                    "package": pkg,
                    "count": stats.count,
                    "total_count": stats.total_count,
                    "top_type": top_type,
                    "by_type": stats.by_type,
                    "last_component": stats.last_component,
                }))
                .dedupe(
                    format!("app.autostart.{pkg}"),
                    EXCESSIVE_AUTOSTART_DEDUPE_S,
                ),
            );
        }
    }

    let active_packages = app_state
        .autostart
        .packages
        .values()
        .filter(|s| s.count > 0)
        .count();
    let top_count = app_state
        .autostart
        .packages
        .values()
        .map(|s| s.count)
        .max()
        .unwrap_or(0);

    PollSummary {
        parsed_records: records.len(),
        new_background_starts: new_bg,
        active_packages,
        top_count,
    }
}

pub fn stats_to_json(stats: &AutostartPackageStats) -> Value {
    json!({
        "count": stats.count,
        "total_count": stats.total_count,
        "last_ts_ms": (stats.last_ts_ms > 0).then_some(stats.last_ts_ms),
        "top_type": stats.top_type(),
        "by_type": stats.by_type,
        "last_component": stats.last_component,
    })
}

pub fn list_with(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    events: Option<&EventStore>,
    run: &CommandRunner<'_>,
    limit: usize,
    refresh: bool,
    reset: bool,
) -> Result<Value> {
    if reset {
        let mut app_state = state::load(state_dir);
        app_state.autostart = Default::default();
        state::save(state_dir, &app_state);
        return Ok(json!({
            "reset": true,
            "count": 0,
            "packages": [],
        }));
    }

    if refresh {
        let _ = poll_and_record(fs, state_dir, events, run);
    }

    let app_state = state::load(state_dir);
    let mut rows: Vec<(&String, &AutostartPackageStats)> = app_state
        .autostart
        .packages
        .iter()
        .filter(|(_, s)| s.count > 0 || s.total_count > 0)
        .collect();

    rows.sort_by(|(pa, sa), (pb, sb)| {
        sb.count
            .cmp(&sa.count)
            .then_with(|| sb.total_count.cmp(&sa.total_count))
            .then_with(|| sb.last_ts_ms.cmp(&sa.last_ts_ms))
            .then_with(|| pa.cmp(pb))
    });

    let clamped = limit.clamp(1, 500);
    let truncated = rows.len() > clamped;
    rows.truncate(clamped);

    let packages: Vec<Value> = rows
        .into_iter()
        .map(|(pkg, stats)| {
            json!({
                "package": pkg,
                "count": stats.count,
                "total_count": stats.total_count,
                "last_ts_ms": (stats.last_ts_ms > 0).then_some(stats.last_ts_ms),
                "top_type": stats.top_type(),
                "by_type": stats.by_type,
                "last_component": stats.last_component,
            })
        })
        .collect();

    Ok(json!({
        "available": binary(fs, LOGCAT_BINARIES).is_some(),
        "day_key": app_state.autostart.day_key,
        "last_poll_secs": app_state.autostart.last_poll_secs,
        "count": packages.len(),
        "truncated": truncated,
        "packages": packages,
    }))
}
