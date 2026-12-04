//! The brightness verb (Step 6).
//!
//! Brightness is a **verb**, not an item: it is the knob of the moment, not a policy. Persisting it
//! would make the daemon fight the user every time they touch the system slider, and the framework
//! already owns the value.
//!
//! Two measurements shape this file:
//!
//! - the write and the read-back both go through `settings`. The backlight node is not linear
//!   (119/12750 = 0.9 % while the framework reported 4.6 %), so a raw node can never be converted to
//!   a user-facing percentage. The earlier plan to calibrate a write scale against the node is
//!   withdrawn.
//! - `screen_brightness` is expressed on a 0..255 scale
//!   (`config_screenBrightnessSettingMaximum`), which matches the framework's own fraction on the
//!   reference device (72/255 = 28.2 % vs 27.97 %).
//!
//! Dragging the system slider while auto-brightness is on switches the system to manual, so this
//! verb does the same by default; `--keep-auto` preserves the adaptive mode.

use std::path::Path;
use std::time::Instant;

use serde_json::{json, Value};

use sysflow_core::error::{Error, Result};
use sysflow_core::event::{EventStore, NewSystemEvent};
use sysflow_core::sysfs::Sysfs;

use super::settings::{self, BRIGHTNESS_SCALE};
use super::{emit, CommandRunner};

pub fn run(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    events: Option<&EventStore>,
    run: &CommandRunner<'_>,
    pct: u8,
    keep_auto: bool,
) -> Result<Value> {
    if !(1..=100).contains(&pct) {
        return Err(Error::invalid_arg(format!(
            "brightness: {pct} % is outside 1..=100 (0 would switch the panel off)"
        )));
    }
    let started = Instant::now();
    let before = settings::read_cold(fs, run).unwrap_or_default();
    let auto_before = before.auto_brightness();

    // Same gesture as the system slider: touching it while adaptive brightness is on takes over.
    let turned_manual = !keep_auto && auto_before == Some(true);
    if turned_manual {
        settings::put(fs, settings::KEY_BRIGHTNESS_MODE, "0", run)?;
    }

    let raw_target = raw_for_pct(pct);
    if let Err(error) = settings::put(fs, settings::KEY_BRIGHTNESS, &raw_target.to_string(), run) {
        // Do not leave the panel in manual mode if the brightness write failed.
        if turned_manual {
            let _ = settings::put(fs, settings::KEY_BRIGHTNESS_MODE, "1", run);
        }
        return Err(error);
    }

    let after = settings::read_cold(fs, run).unwrap_or_default();
    settings::invalidate(state_dir);

    // Taking over from the adaptive mode is a mode change the feed should explain, not a silent
    // side effect of moving a slider.
    if auto_before == Some(true) && after.auto_brightness() == Some(false) {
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
                "automatic brightness on -> off after setting {pct} %"
            ))
            .metadata(json!({
                "auto_before": true,
                "auto_after": false,
                "source": "display.brightness",
                "pct": pct,
            }))
            .dedupe("display.auto_brightness", 30),
        );
    }

    let applied_pct = after.brightness_pct();
    let mismatch = applied_pct.is_some_and(|applied| applied != pct);

    let mut out = serde_json::Map::new();
    out.insert("requested_pct".into(), json!(pct));
    if let Some(applied) = applied_pct {
        out.insert("applied_pct".into(), json!(applied));
    }
    if let Some(raw) = after.brightness {
        out.insert("raw".into(), json!(raw));
    }
    out.insert("scale".into(), json!(BRIGHTNESS_SCALE));
    if let Some(auto) = auto_before {
        out.insert("auto_brightness_before".into(), json!(auto));
    }
    if let Some(auto) = after.auto_brightness() {
        out.insert("auto_brightness_after".into(), json!(auto));
    }
    if mismatch {
        out.insert("mismatch".into(), json!(true));
    }
    out.insert("ms".into(), json!(started.elapsed().as_millis() as u64));
    Ok(Value::Object(out))
}

/// A percentage on the 255 setting scale, never 0 (that reads as "off" to the framework).
pub fn raw_for_pct(pct: u8) -> i64 {
    let raw = ((pct as f64) * BRIGHTNESS_SCALE / 100.0).round() as i64;
    raw.clamp(1, BRIGHTNESS_SCALE as i64)
}
