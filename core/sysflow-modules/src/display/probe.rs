//! Hidden Step 1 diagnostic for the display module.
//!
//! Not part of the protocol. It dumps what the device actually answers — backlight nodes, the
//! timing of every `settings get` the module will need, the raw `dumpsys display` mode lines and
//! which `cmd` services exist — so the matrix in `docs/modules/display.md` is filled from measurements
//! instead of guesses.
//!
//! Every block is failure tolerant: a missing binary or an unexpected OEM format only makes its own
//! block report the problem, never fails the whole probe.
//!
//! Command execution is injected ([`run_with`]) rather than called directly, mirroring
//! `ScreenWatcher::with_power_source`. Forking a shell from a unit test is both slow and flaky under
//! load, and the interesting part of this file — the parsing and the failure envelope — needs no
//! process at all.

use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use sysflow_core::backlight;
use sysflow_core::command;
use sysflow_core::sysfs::Sysfs;

use super::binary;
use super::CommandRunner;
use super::{DUMPSYS_BINARIES, SETTINGS_BINARIES};

/// The settings the module will read once Step 4 lands. Timing each one here decides whether the
/// 30 s cache is enough or a batched `settings list system` is needed.
const SETTINGS_KEYS: &[&str] = &[
    "screen_off_timeout",
    "screen_brightness",
    "screen_brightness_mode",
    "peak_refresh_rate",
    "min_refresh_rate",
];

/// Settings keys are small reads; anything slower than this is a pathological ROM.
const SETTINGS_TIMEOUT: Duration = Duration::from_secs(2);
/// `dumpsys display` is the big one; 5 s is generous on a healthy device.
const DUMPSYS_TIMEOUT: Duration = Duration::from_secs(5);
const EXCERPT_LINES: usize = 80;
const EXCERPT_LINE_CHARS: usize = 300;
/// Enough for every mode a panel offers (the reference device has at least two, and the first run
/// capped at 12 lines cut the list off before the active mode's own record).
const MODE_LINES: usize = 40;
/// Cap for the refresh/display/screen settings dump; 440 system keys exist, a few dozen match.
const RELATED_KEYS: usize = 40;

pub fn run(fs: &Sysfs) -> Value {
    run_with(fs, &|exe, args, timeout| command::run(exe, args, timeout))
}

/// Probe with an injected command runner (tests, and the daemon's host-mode checks).
pub fn run_with(fs: &Sysfs, run_command: &CommandRunner<'_>) -> Value {
    let nodes = backlight::list(fs);
    let chosen = backlight::best(fs);
    let mut notes: Vec<String> = Vec::new();

    let mut out = Map::new();
    out.insert(
        "backlight".into(),
        json!({
            "nodes": nodes
                .iter()
                .map(|node| {
                    json!({
                        "name": node.name,
                        "raw": node.raw,
                        "max": node.max,
                        "pct": node.pct(),
                    })
                })
                .collect::<Vec<_>>(),
            "chosen": chosen.as_ref().map(|node| node.name.clone()),
            "pct": chosen.as_ref().and_then(|node| node.pct()),
        }),
    );
    if nodes.is_empty() {
        notes.push("no readable /sys/class/backlight/*/brightness node".to_string());
    }

    out.insert(
        "settings".into(),
        settings_block(fs, binary(fs, SETTINGS_BINARIES), &mut notes, run_command),
    );
    out.insert(
        "dumpsys_display".into(),
        dumpsys_block(fs, binary(fs, DUMPSYS_BINARIES), &mut notes, run_command),
    );
    out.insert("cmd".into(), cmd_block(fs, run_command, &mut notes));
    out.insert("wm".into(), wm_block(fs, run_command));
    out.insert("notes".into(), json!(notes));
    Value::Object(out)
}

fn settings_block(
    fs: &Sysfs,
    binary: Option<&str>,
    notes: &mut Vec<String>,
    run_command: &CommandRunner<'_>,
) -> Value {
    let Some(binary) = binary else {
        notes.push("no settings binary: the settings-backed items cannot land on this ROM".into());
        return json!({ "supported": false, "reads": {} });
    };
    let exe = executable(fs, binary);
    let mut reads = Map::new();
    for key in SETTINGS_KEYS {
        let started = Instant::now();
        let result = run_command(&exe, &["get", "system", key], SETTINGS_TIMEOUT);
        let ms = started.elapsed().as_millis() as u64;
        reads.insert(
            (*key).to_string(),
            match result {
                Ok(text) => json!({ "raw": text.trim(), "ms": ms }),
                Err(error) => json!({ "error": error.to_string(), "ms": ms }),
            },
        );
    }

    // The batched alternative when five forks turn out to be too slow: one process, every key. Its
    // text is also where the effective refresh/display keys are found: on the reference ROM the
    // owner pinned the maximum to 80 Hz while peak_refresh_rate still read 120.0, so the key that
    // actually carries that choice has to be discovered from the full listing, not assumed.
    let started = Instant::now();
    let list = run_command(&exe, &["list", "system"], DUMPSYS_TIMEOUT);
    let list_ms = started.elapsed().as_millis() as u64;
    let (list, related) = match list {
        Ok(text) => (
            json!({ "ok": true, "lines": text.lines().count(), "ms": list_ms }),
            related_keys(&text),
        ),
        Err(error) => (
            json!({ "ok": false, "ms": list_ms, "error": error.to_string() }),
            Vec::new(),
        ),
    };

    json!({
        "binary": binary,
        "supported": true,
        "reads": reads,
        "list_system": list,
        "related_keys": related,
    })
}

fn dumpsys_block(
    fs: &Sysfs,
    binary: Option<&str>,
    notes: &mut Vec<String>,
    run_command: &CommandRunner<'_>,
) -> Value {
    let Some(binary) = binary else {
        notes.push("no dumpsys binary: refresh-rate detection is unavailable".into());
        return json!({ "ok": false, "error": "dumpsys not found" });
    };
    let started = Instant::now();
    match run_command(&executable(fs, binary), &["display"], DUMPSYS_TIMEOUT) {
        Ok(text) => {
            let ms = started.elapsed().as_millis() as u64;
            let lines: Vec<&str> = text.lines().collect();
            // Only the records the parser actually consumes. A loose "Mode" match would also hit
            // mSafeMode, mDefaultDisplayDefaultColorMode and mHdrConversionMode, hiding the real
            // DisplayMode lines behind false positives (that is exactly what happened on the first
            // device run).
            let mode_lines: Vec<String> = lines
                .iter()
                .filter(|line| {
                    line.contains("DisplayMode{")
                        || line.contains("mActiveModeId=")
                        || line.contains("supportedRefreshRates")
                        || line.contains("renderFrameRate ")
                })
                .take(MODE_LINES)
                .map(|line| clip(line))
                .collect();
            if mode_lines.is_empty() {
                notes.push(
                    "dumpsys display printed no Mode / mActiveModeId line: the refresh-rate parser                      would need another source"
                        .to_string(),
                );
            }
            // The two lines that decide what the panel can do. They are clipped far later than
            // the generic excerpt because everything after the first 300 characters (the full
            // supportedRefreshRates list, the per-mode spec) is the point of asking for them.
            let device_info = lines
                .iter()
                .find(|line| line.contains("DisplayDeviceInfo{"))
                .map(|line| clip_long(line, 2000));
            let mode_specs = lines
                .iter()
                .find(|line| line.contains("mDisplayModeSpecs="))
                .map(|line| clip_long(line, 2000));
            json!({
                "ok": true,
                "ms": ms,
                "lines": lines.len(),
                "mode_lines": mode_lines,
                "device_info": device_info,
                "mode_specs": mode_specs,
                "excerpt": lines
                    .iter()
                    .take(EXCERPT_LINES)
                    .map(|line| clip(line))
                    .collect::<Vec<_>>(),
            })
        }
        Err(error) => {
            let ms = started.elapsed().as_millis() as u64;
            notes.push(format!("dumpsys display failed after {ms} ms: {error}"));
            json!({ "ok": false, "ms": ms, "error": error.to_string() })
        }
    }
}

fn cmd_block(fs: &Sysfs, run_command: &CommandRunner<'_>, notes: &mut Vec<String>) -> Value {
    let Some(cmd) = binary(fs, &["/system/bin/cmd", "/system/xbin/cmd"]) else {
        notes.push("no cmd binary: colour and night mode cannot be offered".into());
        return json!({ "available": false });
    };
    let exe = executable(fs, cmd);
    let mut services = Map::new();
    for service in ["display", "uimode", "color_display"] {
        let started = Instant::now();
        let result = run_command(&exe, &[service, "help"], SETTINGS_TIMEOUT);
        let ms = started.elapsed().as_millis() as u64;
        services.insert(
            service.to_string(),
            match result {
                Ok(text) => json!({
                    "ok": true,
                    "ms": ms,
                    "first_lines": text.lines().take(6).map(clip).collect::<Vec<_>>(),
                }),
                Err(error) => json!({ "ok": false, "ms": ms, "error": error.to_string() }),
            },
        );
    }
    if services.values().all(|value| value["ok"] != true) {
        notes.push(
            "cmd exists but display/uimode/color_display are absent: colour and night mode are \
             unavailable on this ROM"
                .to_string(),
        );
    }
    json!({ "binary": cmd, "available": true, "services": services })
}

fn wm_block(fs: &Sysfs, run_command: &CommandRunner<'_>) -> Value {
    let Some(wm) = binary(fs, &["/system/bin/wm", "/system/xbin/wm"]) else {
        return json!({ "available": false });
    };
    let exe = executable(fs, wm);
    let mut output = Map::new();
    for (name, args) in [("size", vec!["size"]), ("density", vec!["density"])] {
        match run_command(&exe, &args, SETTINGS_TIMEOUT) {
            Ok(text) => output.insert(name.to_string(), json!(clip(&text))),
            Err(error) => output.insert(name.to_string(), json!({ "error": error.to_string() })),
        };
    }
    json!({ "binary": wm, "available": true, "output": output })
}

/// Resolve a device path against the (possibly fake) sysfs root so host tests run their own stubs.
fn executable(fs: &Sysfs, path: &str) -> String {
    fs.resolve(path).to_string_lossy().into_owned()
}

/// The system settings whose name has a segment like refresh/rate/display/screen.
///
/// Segment matching keeps `vibrate_on` out (it contains "rate" but not as a word), while
/// `peak_refresh_rate`, `screen_brightness` and any vendor `display_*` key are kept.
fn related_keys(listing: &str) -> Vec<String> {
    const SEGMENTS: &[&str] = &["refresh", "rate", "rates", "display", "screen"];
    listing
        .lines()
        .filter(|line| {
            let key = line.split('=').next().unwrap_or_default();
            key.split('_').any(|part| SEGMENTS.contains(&part))
        })
        .take(RELATED_KEYS)
        .map(|line| clip_long(line, 200))
        .collect()
}

/// Like [`clip`] with a caller-chosen bound, for the few lines whose tail is the interesting part.
fn clip_long(line: &str, max: usize) -> String {
    let trimmed = line.trim_end();
    if trimmed.chars().count() <= max {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max).collect();
    out.push_str("...");
    out
}

/// Keep one line readable in a JSON document: trailing whitespace gone, long lines truncated on a
/// character boundary so multi-byte OEM text cannot panic.
fn clip(line: &str) -> String {
    let trimmed = line.trim_end();
    if trimmed.chars().count() <= EXCERPT_LINE_CHARS {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(EXCERPT_LINE_CHARS).collect();
    out.push_str("...");
    out
}
