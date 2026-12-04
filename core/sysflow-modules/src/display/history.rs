//! History sampling for the display module.
//!
//! The daemon owns the file: this returns a `Sample` and the registry appends it to
//! `history/display.jsonl` (30 days / 20 000 lines, the same caps as every other module).
//!
//! Five minutes is deliberate. The refresh rate is read from `dumpsys display` (50 ms on the
//! reference device), so a shorter cadence would spend more time in the shell than it is worth, and
//! the curve only has to show "did the panel spend the evening at 60 or at 120".
//!
//! Both reads go through the on-disk caches, so a sample usually costs nothing at all.

use std::path::Path;

use serde_json::{Map, Value};

use sysflow_core::module::Sample;
use sysflow_core::sysfs::Sysfs;

use super::{refresh, settings, CommandRunner};

pub const SAMPLE_INTERVAL_S: u64 = 300;

/// One history sample. Missing values are omitted, never written as 0.
pub fn sample(fs: &Sysfs, state_dir: &Path, run: &CommandRunner<'_>) -> Sample {
    let mut out = Map::new();

    let settings = settings::read(fs, settings::cache_path(Some(state_dir)).as_deref(), run)
        .unwrap_or_default();
    if let Some(pct) = settings.brightness_pct() {
        out.insert("brightness_pct".to_string(), Value::from(pct));
    }
    if let Some(auto) = settings.auto_brightness() {
        out.insert("auto_brightness".to_string(), Value::from(u8::from(auto)));
    }

    let refresh =
        refresh::read(fs, refresh::cache_path(Some(state_dir)).as_deref(), run).unwrap_or_default();
    if let Some(hz) = refresh.current_hz {
        out.insert("refresh_hz".to_string(), Value::from(hz.round() as u64));
    }

    out
}
