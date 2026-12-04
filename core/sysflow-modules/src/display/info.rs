//! The `display info` verb: panel geometry, the raw backlight nodes, the current modes and the
//! settings snapshot in one read-only document.
//!
//! It is a verb rather than a snapshot section because it forks both helpers (settings and dumpsys);
//! the items in `collect` are the cached subset.

use std::path::Path;

use serde_json::{json, Map, Value};

use sysflow_core::backlight;
use sysflow_core::sysfs::Sysfs;

use super::refresh;
use super::settings::{self, BRIGHTNESS_SCALE};
use super::CommandRunner;

/// Build the `display info` payload.
pub fn run(fs: &Sysfs, state_dir: Option<&Path>, run: &CommandRunner<'_>) -> Value {
    let settings =
        settings::read(fs, settings::cache_path(state_dir).as_deref(), run).unwrap_or_default();
    let refresh =
        refresh::read(fs, refresh::cache_path(state_dir).as_deref(), run).unwrap_or_default();
    let nodes = backlight::list(fs);
    let chosen = backlight::best(fs);

    let mut panel = Map::new();
    if let Some(width) = refresh.width {
        panel.insert("width".into(), json!(width));
    }
    if let Some(height) = refresh.height {
        panel.insert("height".into(), json!(height));
    }
    if let Some(density) = refresh.density {
        panel.insert("density".into(), json!(density));
    }
    if let Some(hz) = refresh.current_hz {
        panel.insert("current_hz".into(), json!(hz.round() as u64));
    }
    if !refresh.rates.is_empty() {
        panel.insert("rates".into(), json!(refresh.rates));
    }

    let mut brightness = Map::new();
    if let Some(pct) = settings.brightness_pct() {
        brightness.insert("pct".into(), json!(pct));
    }
    if let Some(setting) = settings.brightness {
        brightness.insert("setting".into(), json!(setting));
    }
    brightness.insert("scale".into(), json!(BRIGHTNESS_SCALE));
    if let Some(auto) = settings.auto_brightness() {
        brightness.insert("auto".into(), json!(auto));
    }
    if let Some(fraction) = refresh.framework_brightness {
        // Diagnostic: the framework's own 0..1 fraction. On the reference device it disagrees with
        // the backlight node because the panel runs through a vendor nits curve.
        brightness.insert("framework_fraction".into(), json!(fraction));
    }

    let mut out = Map::new();
    out.insert("panel".into(), Value::Object(panel));
    out.insert("brightness".into(), Value::Object(brightness));
    out.insert(
        "backlight".into(),
        json!({
            "nodes": nodes
                .iter()
                .map(|node| json!({ "name": node.name, "raw": node.raw, "max": node.max }))
                .collect::<Vec<_>>(),
            "chosen": chosen.as_ref().map(|node| node.name.clone()),
        }),
    );
    out.insert("settings".into(), settings.to_json());
    Value::Object(out)
}
