//! The writable half of the display module (Step 4).
//!
//! Every item here is `persist: false`: Android owns the value, so SysFlow never replays it at boot
//! and the daemon never repairs drift on it. The contract is the usual one — validate, write, read
//! back cold, report what the ROM actually says.
//!
//! Two details come straight from the device measurements:
//!
//! - the refresh-rate settings are floats on disk (`120.0`), so a requested integer is written as an
//!   integer and compared numerically after the read-back;
//! - the read-back must bypass the settings cache, otherwise a rejected write would be "confirmed"
//!   by the value the cache still holds.

use std::path::Path;

use serde_json::{json, Map, Value};

use sysflow_core::error::{Error, Result};
use sysflow_core::event::{EventStore, NewSystemEvent};
use sysflow_core::module::ApplyResult;
use sysflow_core::sysfs::Sysfs;

use super::settings::{self, Settings};
use super::{
    emit, CommandRunner, AUTO_BRIGHTNESS, MIN_REFRESH_RATE, PEAK_REFRESH_RATE, SCREEN_TIMEOUT,
};

/// Apply a validated request and return the read-back state.
pub fn run(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    events: Option<&EventStore>,
    run: &CommandRunner<'_>,
    req: &Map<String, Value>,
) -> Result<ApplyResult> {
    let before = settings::read_cold(fs, run).unwrap_or_default();

    let mut requested = Map::new();
    let mut writes: Vec<(&'static str, String)> = Vec::new();

    if let Some(value) = req.get(SCREEN_TIMEOUT) {
        let ms = value.as_i64().ok_or_else(|| {
            Error::invalid_arg(format!(
                "{SCREEN_TIMEOUT}: expected an integer number of ms"
            ))
        })?;
        requested.insert(SCREEN_TIMEOUT.to_string(), json!(ms));
        writes.push((settings::KEY_TIMEOUT, ms.to_string()));
    }

    if let Some(value) = req.get(AUTO_BRIGHTNESS) {
        let on = value
            .as_bool()
            .ok_or_else(|| Error::invalid_arg(format!("{AUTO_BRIGHTNESS}: expected true/false")))?;
        requested.insert(AUTO_BRIGHTNESS.to_string(), json!(on));
        writes.push((
            settings::KEY_BRIGHTNESS_MODE,
            if on { "1" } else { "0" }.to_string(),
        ));
    }

    let peak = rate(req, PEAK_REFRESH_RATE)?;
    let min = rate(req, MIN_REFRESH_RATE)?;

    // Compare against the requested value, or the current one when only one side is being changed.
    let effective_peak = peak.or_else(|| before.peak_hz.map(|hz| hz.round() as i64));
    let effective_min = min.or_else(|| before.min_hz.map(|hz| hz.round() as i64));
    if let (Some(peak_hz), Some(min_hz)) = (effective_peak, effective_min) {
        if min_hz > peak_hz {
            return Err(Error::invalid_arg(format!(
                "{MIN_REFRESH_RATE} ({min_hz} Hz) must not exceed {PEAK_REFRESH_RATE} ({peak_hz} Hz)"
            )));
        }
    }

    // Peak before min: raising the floor first would briefly exceed the old ceiling.
    if let Some(hz) = peak {
        requested.insert(PEAK_REFRESH_RATE.to_string(), json!(hz));
        writes.push((settings::KEY_PEAK, hz.to_string()));
    }
    if let Some(hz) = min {
        requested.insert(MIN_REFRESH_RATE.to_string(), json!(hz));
        writes.push((settings::KEY_MIN, hz.to_string()));
    }

    let mut done: Vec<(&'static str, Option<String>)> = Vec::new();
    for (key, value) in &writes {
        let previous = previous_raw(&before, key);
        if let Err(error) = settings::put(fs, key, value, run) {
            rollback(fs, run, &done);
            return Err(error);
        }
        done.push((key, previous));
    }

    let after = settings::read_cold(fs, run).unwrap_or_default();
    let mut applied = Map::new();
    if requested.contains_key(SCREEN_TIMEOUT) {
        if let Some(ms) = after.timeout_ms {
            applied.insert(SCREEN_TIMEOUT.to_string(), json!(ms));
        }
    }
    if requested.contains_key(AUTO_BRIGHTNESS) {
        if let Some(on) = after.auto_brightness() {
            applied.insert(AUTO_BRIGHTNESS.to_string(), json!(on));
        }
    }
    if requested.contains_key(PEAK_REFRESH_RATE) {
        if let Some(hz) = after.peak_hz {
            applied.insert(PEAK_REFRESH_RATE.to_string(), json!(hz.round() as i64));
        }
    }
    if requested.contains_key(MIN_REFRESH_RATE) {
        if let Some(hz) = after.min_hz {
            applied.insert(MIN_REFRESH_RATE.to_string(), json!(hz.round() as i64));
        }
    }

    // The next snapshot poll must not answer from a cache that predates this write.
    settings::invalidate(state_dir);

    report(events, &before, &after, &requested);

    Ok(ApplyResult::from_readback(&requested, applied))
}

/// Record what changed, once, with the old and new value.
///
/// The registry cannot do this for us: every display item is `persist: false`, so a successful set
/// produces no `settings_applied` event. Values are compared after the read-back, so a ROM that
/// ignored the write produces no event at all.
fn report(
    events: Option<&EventStore>,
    before: &Settings,
    after: &Settings,
    requested: &Map<String, Value>,
) {
    if requested.contains_key(PEAK_REFRESH_RATE) || requested.contains_key(MIN_REFRESH_RATE) {
        let peak_before = before.peak_hz.map(|hz| hz.round() as i64);
        let peak_after = after.peak_hz.map(|hz| hz.round() as i64);
        let min_before = before.min_hz.map(|hz| hz.round() as i64);
        let min_after = after.min_hz.map(|hz| hz.round() as i64);
        if peak_before != peak_after || min_before != min_after {
            emit(
                events,
                NewSystemEvent::new(
                    "display",
                    "power",
                    "display_refresh_rate_changed",
                    "notice",
                    "Display refresh window changed",
                )
                .message(format!(
                    "peak {} -> {} Hz, min {} -> {} Hz",
                    hz_text(peak_before),
                    hz_text(peak_after),
                    hz_text(min_before),
                    hz_text(min_after),
                ))
                .metadata(json!({
                    "peak_before": peak_before,
                    "peak_after": peak_after,
                    "min_before": min_before,
                    "min_after": min_after,
                }))
                .dedupe("display.refresh", 30),
            );
        }
    }

    if requested.contains_key(AUTO_BRIGHTNESS) {
        let auto_before = before.auto_brightness();
        let auto_after = after.auto_brightness();
        if auto_before != auto_after {
            emit(
                events,
                NewSystemEvent::new(
                    "display",
                    "power",
                    "display_brightness_mode_changed",
                    "info",
                    "Automatic brightness changed",
                )
                .message(format!(
                    "automatic brightness {} -> {}",
                    auto_text(auto_before),
                    auto_text(auto_after),
                ))
                .metadata(json!({
                    "auto_before": auto_before,
                    "auto_after": auto_after,
                    "source": AUTO_BRIGHTNESS,
                }))
                .dedupe("display.auto_brightness", 30),
            );
        }
    }
}

fn hz_text(hz: Option<i64>) -> String {
    hz.map_or_else(|| "unset".to_string(), |hz| format!("{hz}"))
}

fn auto_text(auto: Option<bool>) -> String {
    auto.map_or_else(
        || "unknown".to_string(),
        |on| if on { "on" } else { "off" }.to_string(),
    )
}

fn rate(req: &Map<String, Value>, id: &str) -> Result<Option<i64>> {
    match req.get(id) {
        None => Ok(None),
        Some(value) => value
            .as_i64()
            .map(Some)
            .ok_or_else(|| Error::invalid_arg(format!("{id}: expected a whole number of Hz"))),
    }
}

/// The value a settings key had before this request, for rollback. None means "was unset", which
/// cannot be restored by writing a value back.
fn previous_raw(before: &Settings, key: &str) -> Option<String> {
    match key {
        k if k == settings::KEY_TIMEOUT => before.timeout_ms.map(|ms| ms.to_string()),
        k if k == settings::KEY_BRIGHTNESS_MODE => {
            before.brightness_mode.map(|mode| mode.to_string())
        }
        k if k == settings::KEY_PEAK => before.peak_hz.map(|hz| hz.to_string()),
        k if k == settings::KEY_MIN => before.min_hz.map(|hz| hz.to_string()),
        _ => None,
    }
}

/// Best effort: put back what was already written. A failure here cannot be reported usefully on top
/// of the original error, so it is swallowed — the read-back in the response would show it anyway.
fn rollback(fs: &Sysfs, run: &CommandRunner<'_>, done: &[(&'static str, Option<String>)]) {
    for (key, previous) in done.iter().rev() {
        if let Some(value) = previous {
            let _ = settings::put(fs, key, value, run);
        }
    }
}
