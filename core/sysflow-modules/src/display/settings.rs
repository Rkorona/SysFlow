//! The `settings`-backed half of the display module (Step 3, read path).
//!
//! Measured on the target device (1440x3120, 600 dpi, Android 16): one `settings list system` costs
//! **23 ms for 440 lines**, while five separate `settings get` calls cost ~120 ms in total. The
//! batched read therefore wins, and the per-key form is kept only as a fallback for keys the listing
//! did not carry.
//!
//! Brightness needs a word of explanation. On this device the sysfs backlight node reports
//! `119 / 12750` (0.9 %) while the framework reports `Display Brightness=0.0464` (~4.6 %) and
//! `screen_brightness=13` (~5 % of the 255 setting scale). The panel is driven through a
//! vendor nits curve (`mMinimumBrightnessCurve`), so the raw node is monotonic but not linear and
//! **must not** be shown to a user as a percentage. `display.brightness_pct` is therefore derived from
//! the framework setting (the scale every Android ROM exposes), and the raw node stays a diagnostic
//! in `display info`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

use sysflow_core::cache;
use sysflow_core::error::{Error, Result};
use sysflow_core::sysfs::Sysfs;

use super::{binary, CommandRunner, SETTINGS_BINARIES};

/// Settings are cheap but not free (23 ms); the cache only has to cover a 2 s snapshot poll.
pub const CACHE_TTL_SECS: u64 = 60;
const LIST_TIMEOUT: Duration = Duration::from_secs(4);
const GET_TIMEOUT: Duration = Duration::from_secs(2);
const PUT_TIMEOUT: Duration = Duration::from_secs(3);

pub const KEY_BRIGHTNESS: &str = "screen_brightness";
pub const KEY_BRIGHTNESS_MODE: &str = "screen_brightness_mode";
pub const KEY_TIMEOUT: &str = "screen_off_timeout";
pub const KEY_PEAK: &str = "peak_refresh_rate";
pub const KEY_MIN: &str = "min_refresh_rate";

/// The scale `screen_brightness` is expressed in: AOSP's
/// `config_screenBrightnessSettingMaximum` default (255). A ROM that uses another scale makes the
/// percentage slightly off while staying monotonic, which is why `display info` also reports the raw
/// setting and the framework's own 0..1 fraction.
pub const BRIGHTNESS_SCALE: f64 = 255.0;

/// The `settings` values this module reads. Missing keys stay `None` instead of becoming 0: a ROM
/// without `peak_refresh_rate` must not look like "peak is 0 Hz".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub brightness: Option<i64>,
    pub brightness_mode: Option<i64>,
    pub timeout_ms: Option<i64>,
    pub peak_hz: Option<f64>,
    pub min_hz: Option<f64>,
}

impl Settings {
    /// Brightness as the user thinks of it: the framework setting scaled to 0..100.
    pub fn brightness_pct(&self) -> Option<u8> {
        let raw = self.brightness?;
        let pct = (raw as f64 * 100.0 / BRIGHTNESS_SCALE).round();
        Some(pct.clamp(0.0, 100.0) as u8)
    }

    /// `screen_brightness_mode == 1` means the framework is adapting the panel itself.
    pub fn auto_brightness(&self) -> Option<bool> {
        self.brightness_mode.map(|mode| mode == 1)
    }

    fn set(&mut self, key: &str, value: &str) {
        let value = value.trim();
        // Measured on the reference device: `settings get` answers the literal string "null" for a key
        // that does not exist (peak/min are unset on a stock configuration), and some ROMs answer with
        // an empty string. Neither is a value, and letting them through would turn "unset" into a
        // parse failure that looks like a malformed setting.
        if value.is_empty() || value == "null" {
            return;
        }
        match key {
            KEY_BRIGHTNESS => self.brightness = value.parse().ok(),
            KEY_BRIGHTNESS_MODE => self.brightness_mode = value.parse().ok(),
            KEY_TIMEOUT => self.timeout_ms = value.parse().ok(),
            KEY_PEAK => self.peak_hz = value.trim().parse().ok(),
            KEY_MIN => self.min_hz = value.trim().parse().ok(),
            _ => {}
        }
    }

    /// Keys the batched listing did not provide, in the order they are fetched as a fallback.
    fn missing(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.brightness.is_none() {
            out.push(KEY_BRIGHTNESS);
        }
        if self.brightness_mode.is_none() {
            out.push(KEY_BRIGHTNESS_MODE);
        }
        if self.timeout_ms.is_none() {
            out.push(KEY_TIMEOUT);
        }
        if self.peak_hz.is_none() {
            out.push(KEY_PEAK);
        }
        if self.min_hz.is_none() {
            out.push(KEY_MIN);
        }
        out
    }

    pub fn to_json(&self) -> Value {
        let mut out = serde_json::Map::new();
        if let Some(value) = self.brightness {
            out.insert(KEY_BRIGHTNESS.into(), json!(value));
        }
        if let Some(value) = self.brightness_mode {
            out.insert(KEY_BRIGHTNESS_MODE.into(), json!(value));
        }
        if let Some(value) = self.timeout_ms {
            out.insert(KEY_TIMEOUT.into(), json!(value));
        }
        if let Some(value) = self.peak_hz {
            out.insert(KEY_PEAK.into(), json!(value));
        }
        if let Some(value) = self.min_hz {
            out.insert(KEY_MIN.into(), json!(value));
        }
        Value::Object(out)
    }

    pub fn from_json(value: &Value) -> Option<Settings> {
        let object = value.get("settings")?.as_object()?;
        let mut out = Settings::default();
        for (key, value) in object {
            match value {
                Value::Number(number) => out.set(key, &number.to_string()),
                Value::String(text) => out.set(key, text),
                _ => {}
            }
        }
        Some(out)
    }
}

/// Parse the `key=value` output of `settings list system`.
pub fn parse_list(text: &str) -> Settings {
    let mut out = Settings::default();
    for line in text.lines() {
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };
        out.set(key.trim(), value);
    }
    out
}

/// Read the display settings, preferring the batched listing and caching the result.
///
/// A missing `settings` binary is not an error: the module simply reports no settings-backed items.
pub fn read(fs: &Sysfs, cache_path: Option<&Path>, run: &CommandRunner<'_>) -> Result<Settings> {
    if let Some(path) = cache_path {
        if let Some(cached) = cache::read_fresh(path, CACHE_TTL_SECS) {
            if let Some(settings) = Settings::from_json(&cached) {
                return Ok(settings);
            }
        }
    }

    let settings = read_cold(fs, run)?;

    if let Some(path) = cache_path {
        if settings != Settings::default() {
            cache::write(
                path,
                &json!({ "generated_at": cache::now_secs(), "settings": settings.to_json() }),
            );
        }
    }
    Ok(settings)
}

/// Read the settings **without** consulting or refreshing the cache.
///
/// The write path uses this. Answering a write from a cache would let a rejected value look
/// successful, which is exactly what the read-back contract exists to prevent.
pub fn read_cold(fs: &Sysfs, run: &CommandRunner<'_>) -> Result<Settings> {
    let Some(bin) = binary(fs, SETTINGS_BINARIES) else {
        return Ok(Settings::default());
    };
    let exe = fs.resolve(bin).to_string_lossy().into_owned();

    let mut settings = match run(&exe, &["list", "system"], LIST_TIMEOUT) {
        Ok(text) => parse_list(&text),
        Err(_) => Settings::default(),
    };

    for key in settings.missing() {
        if let Ok(text) = run(&exe, &["get", "system", key], GET_TIMEOUT) {
            settings.set(key, &text);
        }
    }
    Ok(settings)
}

/// Write one system setting: `settings put system <key> <value>`.
pub fn put(fs: &Sysfs, key: &str, value: &str, run: &CommandRunner<'_>) -> Result<()> {
    let Some(bin) = binary(fs, SETTINGS_BINARIES) else {
        return Err(Error::unsupported("this ROM has no settings binary"));
    };
    run(
        &fs.resolve(bin).to_string_lossy(),
        &["put", "system", key, value],
        PUT_TIMEOUT,
    )
    .map(|_| ())
}

/// Drop the cached settings so the next snapshot poll sees what was just written.
pub fn invalidate(state_dir: Option<&Path>) {
    if let Some(path) = cache_path(state_dir) {
        let _ = std::fs::remove_file(path);
    }
}

/// Cache path for a state directory; `None` when the module has no writable state directory (unit tests
/// that drive the parser directly).
pub fn cache_path(state_dir: Option<&Path>) -> Option<PathBuf> {
    state_dir.map(|dir| dir.join("display-settings.json"))
}
