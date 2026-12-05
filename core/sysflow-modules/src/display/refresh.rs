//! dumpsys display parsing for the display module (Step 3, read path).
//!
//! The parser is written against the dump actually seen on the target device (Samsung, Android 16,
//! 1440x3120). The lines that matter:
//!
//! ```text
//! mActiveModeId=1
//!     DisplayMode{id=0, width=1440, height=3120, xDpi=501.0411, yDpi=501.5696,
//!                 peakRefreshRate=120.00001, vsyncRate=120.00001, group=0}
//! DisplayDeviceInfo{"内置屏幕": uniqueId="local:...", 1440 x 3120, modeId 1,
//!                   renderFrameRate 120.00001, ... supportedRefreshRates [120.00001, 80.0, ...]}
//! Display Brightness=0.046385564
//! ```
//!
//! Every field is optional: an OEM dump that renames one must cost that one field, never the whole
//! response. The dump is 1658 lines / 50 ms on the reference device, so it is cached for 30 s.

use std::path::Path;
use std::time::Duration;

use serde_json::json;

use sysflow_core::cache;
use sysflow_core::error::Result;
use sysflow_core::sysfs::Sysfs;

use super::{binary, CommandRunner, DUMPSYS_BINARIES};

pub const CACHE_TTL_SECS: u64 = 4;
const DUMPSYS_TIMEOUT: Duration = Duration::from_secs(6);

/// What the display dump told us. Missing fields stay None.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Refresh {
    /// mActiveModeId — the DisplayMode the panel is running right now.
    pub active_mode_id: Option<i64>,
    /// Refresh rate of the active mode, in Hz.
    pub current_hz: Option<f64>,
    /// supportedRefreshRates, de-duplicated and descending. Empty when the dump carries none.
    pub rates: Vec<u32>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub density: Option<i64>,
    /// The framework's own 0..1 brightness fraction (Display Brightness=). Diagnostic only: the
    /// public percentage comes from the settings path, which is what the user can change.
    pub framework_brightness: Option<f64>,
}

impl Refresh {
    pub fn to_json(&self) -> serde_json::Value {
        json!({
            "active_mode_id": self.active_mode_id,
            "current_hz": self.current_hz,
            "rates": self.rates,
            "width": self.width,
            "height": self.height,
            "density": self.density,
            "framework_brightness": self.framework_brightness,
        })
    }

    pub fn from_json(value: &serde_json::Value) -> Option<Refresh> {
        let object = value.get("refresh")?.as_object()?;
        let number = |key: &str| object.get(key).and_then(|v| v.as_f64());
        let integer = |key: &str| object.get(key).and_then(|v| v.as_i64());
        Some(Refresh {
            active_mode_id: integer("active_mode_id"),
            current_hz: number("current_hz"),
            rates: object
                .get("rates")
                .and_then(|v| v.as_array())
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|value| value.as_u64().map(|n| n as u32))
                        .collect()
                })
                .unwrap_or_default(),
            width: integer("width"),
            height: integer("height"),
            density: integer("density"),
            framework_brightness: number("framework_brightness"),
        })
    }

    pub fn is_empty(&self) -> bool {
        *self == Refresh::default()
    }
}

/// Parse a dumpsys display dump.
pub fn parse(text: &str) -> Refresh {
    let mut out = Refresh::default();
    let mut modes: Vec<(i64, f64)> = Vec::new();
    let mut supported_modes: Vec<(i64, f64)> = Vec::new();
    let mut active_sf_hz: Option<f64> = None;
    let mut render_rate: Option<f64> = None;

    for line in text.lines() {
        if let Some(rest) = after(line, "mActiveModeId=") {
            out.active_mode_id = int_prefix(rest);
        }
        if let Some(rest) = after(line, "mActiveSfDisplayMode=DisplayMode{") {
            active_sf_hz = after(rest, "peakRefreshRate=")
                .and_then(float_prefix)
                .or_else(|| after(rest, "vsyncRate=").and_then(float_prefix));
        } else if let Some(rest) = after(line, "DisplayMode{") {
            let id = after(rest, "id=").and_then(int_prefix);
            let hz = after(rest, "peakRefreshRate=")
                .and_then(float_prefix)
                .or_else(|| after(rest, "vsyncRate=").and_then(float_prefix));
            if let (Some(id), Some(hz)) = (id, hz) {
                modes.push((id, hz));
            }
        }
        if let Some(rest) = after(line, "supportedModes [") {
            let parsed = parse_supported_modes(rest);
            if !parsed.is_empty() && supported_modes.is_empty() {
                supported_modes = parsed;
            }
        }
        if let Some(rest) = after(line, "supportedRefreshRates") {
            let rates = parse_rate_list(rest);
            if !rates.is_empty() {
                out.rates = rates;
            }
        }
        if let Some(rest) = after(line, "Display Brightness=") {
            out.framework_brightness = float_prefix(rest);
        }
        if let Some(rest) = after(line, "renderFrameRate ") {
            if render_rate.is_none() {
                render_rate = float_prefix(rest);
            }
        }
        if line.contains("DisplayDeviceInfo{") {
            if let Some((width, height)) = resolution(line) {
                out.width = Some(width);
                out.height = Some(height);
            }
        }
        if let Some(rest) = after(line, "densityDpi=") {
            out.density = int_prefix(rest);
        }
    }

    // `mActiveSfDisplayMode` is SurfaceFlinger's authoritative active mode, and `supportedModes`
    // uses the same 1-based id space as `mActiveModeId`. `mSfDisplayModes` (`DisplayMode{id=...}`)
    // is 0-based (`sfModeId`), so matching `mActiveModeId` against it directly is off by one when
    // `supportedModes` is present.
    out.current_hz = active_sf_hz
        .or_else(|| {
            out.active_mode_id.and_then(|active| {
                supported_modes
                    .iter()
                    .find(|(id, _)| *id == active)
                    .map(|(_, hz)| *hz)
            })
        })
        .or_else(|| {
            out.active_mode_id.and_then(|active| {
                modes
                    .iter()
                    .find(|(id, _)| *id == active)
                    .map(|(_, hz)| *hz)
            })
        })
        // A dump without a usable mActiveModeId still knows the modes; the first one is the base mode.
        .or_else(|| modes.first().map(|(_, hz)| *hz))
        .or(render_rate);

    if out.rates.is_empty() {
        out.rates = dedupe_descending(modes.iter().map(|(_, hz)| *hz).collect());
    }

    out
}

/// Read the display dump, cached for 30 s. A failing dump degrades to "no refresh-rate data" instead
/// of failing the module: the display page keeps working with the settings half.
pub fn read(fs: &Sysfs, cache_path: Option<&Path>, run: &CommandRunner<'_>) -> Result<Refresh> {
    if let Some(path) = cache_path {
        if let Some(cached) = cache::read_fresh(path, CACHE_TTL_SECS) {
            if let Some(refresh) = Refresh::from_json(&cached) {
                return Ok(refresh);
            }
        }
    }

    let Some(bin) = binary(fs, DUMPSYS_BINARIES) else {
        return Ok(Refresh::default());
    };
    let refresh = match run(
        &fs.resolve(bin).to_string_lossy(),
        &["display"],
        DUMPSYS_TIMEOUT,
    ) {
        Ok(text) => parse(&text),
        Err(_) => Refresh::default(),
    };

    if let Some(path) = cache_path {
        if !refresh.is_empty() {
            cache::write(
                path,
                &json!({ "generated_at": cache::now_secs(), "refresh": refresh.to_json() }),
            );
        }
    }
    Ok(refresh)
}

pub fn cache_path(state_dir: Option<&Path>) -> Option<std::path::PathBuf> {
    state_dir.map(|dir| dir.join("display-refresh.json"))
}

/// Text after the first occurrence of a marker.
fn after<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    text.find(marker).map(|index| &text[index + marker.len()..])
}

/// Leading integer of the text (no sign: every field parsed here is non-negative).
fn int_prefix(text: &str) -> Option<i64> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    text[..end].parse().ok()
}

/// Leading decimal number of the text, e.g. 120.00001 or 80.0.
fn float_prefix(text: &str) -> Option<f64> {
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    text[..end].trim_end_matches('.').parse().ok()
}

fn parse_supported_modes(rest: &str) -> Vec<(i64, f64)> {
    let Some(end) = rest.find("}]") else {
        return Vec::new();
    };
    let slice = &rest[..=end];
    let mut out = Vec::new();
    for entry in slice.split("},") {
        let id = after(entry, "id=").and_then(int_prefix);
        let fps = after(entry, "fps=").and_then(float_prefix);
        if let (Some(id), Some(fps)) = (id, fps) {
            out.push((id, fps));
        }
    }
    out
}

/// A bracketed rate list such as [120.00001, 80.0, ...] becomes [120, 80, ...].
fn parse_rate_list(text: &str) -> Vec<u32> {
    let Some(start) = text.find('[') else {
        return Vec::new();
    };
    let rest = &text[start + 1..];
    let end = rest.find(']').unwrap_or(rest.len());
    let rates: Vec<f64> = rest[..end]
        .split(',')
        .filter_map(|part| part.trim().parse::<f64>().ok())
        .collect();
    dedupe_descending(rates)
}

/// Round to whole Hz, drop nonsense, de-duplicate, sort descending.
///
/// Rounding is deliberate: the dump prints 60.000004 and 26.666666, and a picker of raw floats would
/// be unusable. The 26.7 Hz mode becomes 27 Hz, which is what the panel actually honours.
fn dedupe_descending(rates: Vec<f64>) -> Vec<u32> {
    let mut out: Vec<u32> = rates
        .into_iter()
        .filter(|hz| hz.is_finite() && *hz >= 1.0)
        .map(|hz| hz.round() as u32)
        .collect();
    out.sort_unstable_by(|a, b| b.cmp(a));
    out.dedup();
    out
}

/// The 1440 x 3120 component of the DisplayDeviceInfo line.
///
/// The same line also carries supportedHdrTypes=[4, 2, 3], so the split has to tolerate commas; a
/// resolution component never contains one, which is what makes the simple scan safe.
fn resolution(line: &str) -> Option<(i64, i64)> {
    for part in line.split(',') {
        let part = part.trim();
        let Some((left, right)) = part.split_once(" x ") else {
            continue;
        };
        let (Ok(width), Ok(height)) = (left.trim().parse::<i64>(), right.trim().parse::<i64>())
        else {
            continue;
        };
        if width > 0 && height > 0 {
            return Some((width, height));
        }
    }
    None
}
