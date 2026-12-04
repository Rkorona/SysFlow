//! Display module — six items, three verbs, events, history and the APK page.
//!
//! Where the work stands (docs/display-module-plan.md, docs/modules/display.md):
//!
//! - Step 1/2: capability detection and the hidden `display probe`.
//! - Step 3: `display.brightness_pct` and `display.current_refresh_rate`, the `display info` verb,
//!   and the two on-disk caches.
//! - Step 5/6: the four writable settings items (`apply`) and the `display brightness` verb.
//! - Step 7: the two `display_*_changed` events and the 300 s history sample.
//! - Step 8/9: the APK 显示管理 page and the device acceptance pass (2026-12-03).
//!
//! Both read paths fork a helper binary, so each goes through a small on-disk cache (60 s for
//! settings, 30 s for the display dump): a 2 s snapshot poll must not spawn anything on every tick.
//! Command execution is injected for the same reason it is in the probe — unit tests never start a
//! process.

pub mod apply;
pub mod brightness;
pub mod history;
pub mod info;
pub mod probe;
pub mod refresh;
pub mod settings;

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{json, Value};

use sysflow_core::backlight;
use sysflow_core::command;
use sysflow_core::error::Result;
use sysflow_core::event::{EventStore, NewSystemEvent};
use sysflow_core::module::{ApplyResult, Caps, Module, Sample};
use sysflow_core::schema::{ItemType, Schema, SchemaItem};
use sysflow_core::sysfs::Sysfs;

use crate::display::settings::Settings;

/// Candidate locations of the framework's settings binary.
pub const SETTINGS_BINARIES: &[&str] = &["/system/bin/settings", "/system/xbin/settings"];
/// Candidate locations of dumpsys.
pub const DUMPSYS_BINARIES: &[&str] = &["/system/bin/dumpsys", "/system/xbin/dumpsys"];

/// Item ids. Read-only, both of them: Step 4 adds the writable settings items.
pub const BRIGHTNESS_PCT: &str = "display.brightness_pct";
pub const CURRENT_REFRESH_RATE: &str = "display.current_refresh_rate";
/// Writable settings items (Step 4). All are `persist: false` — Android owns the value.
pub const SCREEN_TIMEOUT: &str = "display.screen_timeout_ms";
pub const AUTO_BRIGHTNESS: &str = "display.auto_brightness";
pub const PEAK_REFRESH_RATE: &str = "display.peak_refresh_rate";
pub const MIN_REFRESH_RATE: &str = "display.min_refresh_rate";

/// Screen-off choices, in ms. A ROM with a different current value keeps it visible through `get`;
/// only the offered values are writable.
pub const TIMEOUT_CHOICES: &[i64] = &[15_000, 30_000, 60_000, 120_000, 300_000, 600_000, 1_800_000];

/// Rate bounds. The panel's real modes come from `display info`; the framework clamps a value that
/// is not one of them, and the read-back reports what it actually took.
pub const RATE_MIN_HZ: i64 = 24;
pub const RATE_MAX_HZ: i64 = 240;

/// One external command: (resolved executable, argv, timeout) -> stdout.
pub type CommandRunner<'a> = dyn Fn(&str, &[&str], Duration) -> Result<String> + 'a;

/// The real runner. Kept as a plain function so it can be passed where a CommandRunner is expected.
pub fn command_runner(exe: &str, args: &[&str], timeout: Duration) -> Result<String> {
    command::run(exe, args, timeout)
}

pub struct DisplayModule {
    fs: Sysfs,
    /// Where the two caches live; None in unit tests that drive the parsers directly.
    state_dir: Option<PathBuf>,
    /// The module-owned event journal. Writes go through the module rather than the registry
    /// because every display item is `persist: false`: the generic `settings_applied` event only fires
    /// for persisted items, so a display change would otherwise be invisible in the event feed.
    events: Option<EventStore>,
}

impl DisplayModule {
    pub fn new(fs: Sysfs) -> Self {
        DisplayModule {
            fs,
            state_dir: None,
            events: None,
        }
    }

    pub fn with_state_dir(mut self, dir: PathBuf) -> Self {
        // The state directory lives at <data_dir>/state, so its parent is the data directory the
        // event journal lives in.
        self.events = dir.parent().map(EventStore::new);
        self.state_dir = Some(dir);
        self
    }

    pub fn with_events(mut self, events: EventStore) -> Self {
        self.events = Some(events);
        self
    }

    /// First existing candidate, as the device path (not the resolved one).
    pub fn binary(&self, candidates: &[&'static str]) -> Option<&'static str> {
        binary(&self.fs, candidates)
    }

    pub fn has_backlight(&self) -> bool {
        !backlight::list(&self.fs).is_empty()
    }

    pub fn settings_with(&self, run: &CommandRunner<'_>) -> Settings {
        settings::read(
            &self.fs,
            settings::cache_path(self.state_dir.as_deref()).as_deref(),
            run,
        )
        .unwrap_or_default()
    }

    pub fn refresh_with(&self, run: &CommandRunner<'_>) -> refresh::Refresh {
        refresh::read(
            &self.fs,
            refresh::cache_path(self.state_dir.as_deref()).as_deref(),
            run,
        )
        .unwrap_or_default()
    }

    /// Read the items, optionally a subset. A missing value is omitted, never reported as zero.
    pub fn collect_with(&self, keys: Option<&[String]>, run: &CommandRunner<'_>) -> Result<Value> {
        let mut out = serde_json::Map::new();

        let settings = self.settings_with(run);
        if let Some(pct) = settings.brightness_pct() {
            out.insert(BRIGHTNESS_PCT.to_string(), json!(pct));
        }
        // The writable items report their current value here too: `get` answers for every item the
        // schema offers, exactly like the other modules, and the UI needs the current value before
        // it can draw a control.
        if let Some(ms) = settings.timeout_ms {
            out.insert(SCREEN_TIMEOUT.to_string(), json!(ms));
        }
        if let Some(auto) = settings.auto_brightness() {
            out.insert(AUTO_BRIGHTNESS.to_string(), json!(auto));
        }
        if let Some(hz) = settings.peak_hz {
            out.insert(PEAK_REFRESH_RATE.to_string(), json!(hz.round() as i64));
        }
        if let Some(hz) = settings.min_hz {
            out.insert(MIN_REFRESH_RATE.to_string(), json!(hz.round() as i64));
        }

        let refresh = self.refresh_with(run);
        if let Some(hz) = refresh.current_hz {
            out.insert(CURRENT_REFRESH_RATE.to_string(), json!(hz.round() as u64));
        }

        if let Some(keys) = keys {
            out.retain(|key, _| keys.iter().any(|wanted| wanted == key));
        }
        Ok(Value::Object(out))
    }
}

/// First existing candidate of the list, as the device path (not the resolved one).
pub fn binary(fs: &Sysfs, candidates: &[&'static str]) -> Option<&'static str> {
    candidates.iter().copied().find(|path| fs.exists(path))
}

/// Emit an event when a journal was configured. A failure to record never fails the write that
/// triggered it: the user's change already happened, and losing an audit line is not a reason to
/// report the change as failed.
pub(crate) fn emit(events: Option<&EventStore>, event: NewSystemEvent) {
    if let Some(events) = events {
        let _ = events.emit(event);
    }
}

impl Module for DisplayModule {
    fn id(&self) -> &'static str {
        "display"
    }

    fn probe(&self) -> Caps {
        let backlight = self.has_backlight();
        let settings = self.binary(SETTINGS_BINARIES).is_some();
        let dumpsys = self.binary(DUMPSYS_BINARIES).is_some();
        if !backlight && !settings && !dumpsys {
            return Caps::unsupported("no backlight node, settings binary or dumpsys binary");
        }
        let mut features = Vec::new();
        if backlight {
            features.push("backlight");
        }
        if settings {
            features.push("brightness");
            features.push("brightness_set");
            features.push("screen_timeout");
            features.push("auto_brightness");
        }
        if dumpsys {
            features.push("refresh_rate");
        }
        if settings && dumpsys {
            // The writable window needs the panel's mode list, which comes from the dump.
            features.push("refresh_rate_set");
        }
        Caps::supported(&features)
    }

    fn schema(&self) -> Schema {
        let mut items = Vec::new();
        if self.binary(SETTINGS_BINARIES).is_some() {
            items.push(
                SchemaItem::new(BRIGHTNESS_PCT, ItemType::Readonly)
                    .unit("%")
                    .risk(sysflow_core::schema::Risk::Low),
            );
        }
        if self.binary(DUMPSYS_BINARIES).is_some() {
            items.push(
                SchemaItem::new(CURRENT_REFRESH_RATE, ItemType::Readonly)
                    .unit("Hz")
                    .risk(sysflow_core::schema::Risk::Low),
            );
        }
        if self.binary(SETTINGS_BINARIES).is_some() {
            items.push(
                SchemaItem::new(SCREEN_TIMEOUT, ItemType::IntEnum)
                    .options(TIMEOUT_CHOICES.iter().map(|ms| json!(ms)).collect())
                    .unit("ms")
                    .risk(sysflow_core::schema::Risk::Low),
            );
            items.push(
                SchemaItem::new(AUTO_BRIGHTNESS, ItemType::Bool)
                    .risk(sysflow_core::schema::Risk::Low),
            );
            items.push(
                SchemaItem::new(PEAK_REFRESH_RATE, ItemType::IntRange)
                    .range(RATE_MIN_HZ, RATE_MAX_HZ, 1)
                    .unit("Hz")
                    .risk(sysflow_core::schema::Risk::Low),
            );
            items.push(
                SchemaItem::new(MIN_REFRESH_RATE, ItemType::IntRange)
                    .range(RATE_MIN_HZ, RATE_MAX_HZ, 1)
                    .unit("Hz")
                    .risk(sysflow_core::schema::Risk::Low),
            );
        }
        Schema {
            module: "display".to_string(),
            supported: self.probe().supported,
            items,
        }
    }

    fn collect(&self, keys: Option<&[String]>) -> Result<Value> {
        self.collect_with(keys, &command_runner)
    }

    /// Writes go through the settings helper and are verified by a cold read-back.
    fn apply(&self, req: &serde_json::Map<String, Value>) -> Result<ApplyResult> {
        apply::run(
            &self.fs,
            self.state_dir.as_deref(),
            self.events.as_ref(),
            &command_runner,
            req,
        )
    }

    fn in_snapshot(&self) -> bool {
        true
    }

    fn sample(&self) -> Option<Result<Sample>> {
        let state_dir = self.state_dir.as_deref()?;
        Some(Ok(history::sample(&self.fs, state_dir, &command_runner)))
    }

    /// Five minutes: the curve only has to show which rate the panel settled on, and both reads are
    /// cache-backed.
    fn sample_interval(&self) -> Option<Duration> {
        self.state_dir
            .as_ref()
            .map(|_| Duration::from_secs(history::SAMPLE_INTERVAL_S))
    }
}

#[cfg(test)]
mod tests;
