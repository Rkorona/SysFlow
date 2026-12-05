use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Map};

use sysflow_core::cache;
use sysflow_core::error::Result;
use sysflow_core::event::{EventFilter, EventStore};
use sysflow_core::module::Module;
use sysflow_core::sysfs::Sysfs;

use super::settings::{self, Settings};
use super::{probe, refresh, DisplayModule, BRIGHTNESS_PCT, CURRENT_REFRESH_RATE};

/// The settings the reference device reports, in the batched listing format.
const SETTINGS_LIST: &str = "accelerometer_rotation=0
screen_brightness=13
screen_brightness_mode=1
screen_off_timeout=30000
peak_refresh_rate=120.0
min_refresh_rate=80.0
vibrate_on=1";

/// A trimmed copy of the real dumpsys display output (1440x3120, Android 16, Samsung).
const DUMPSYS_DUMP: &str = r#"DISPLAY MANAGER (dumpsys display)
  mSafeMode=false
  mViewports=[DisplayViewport{type=INTERNAL, valid=true, isActive=true, displayId=0, uniqueId='local:4630947191136750483', physicalPort=147, orientation=0, densityDpi=600, xDpi=501.0411, yDpi=501.5696, logicalFrame=Rect(0, 0 - 1440, 3120), physicalFrame=Rect(0, 0 - 1440, 3120)}]
  mDefaultDisplayDefaultColorMode=0
  Display States: size=1
  Display Id=0
  Display State=ON
  Display Brightness=0.046385564
  Display SdrBrightness=0.046385564
  Display Devices: size=1
    DisplayDeviceInfo{"内置屏幕": uniqueId="local:4630947191136750483", 1440 x 3120, modeId 1, renderFrameRate 120.00001, hasArrSupport false, supportedRefreshRates [120.00001, 80.0, 60.000004, 48.000004, 40.0, 30.000002, 26.666666, 24.000004]}
    mDisplayModeSpecs={baseModeId=1 allowGroupSwitching=false primary=physical: (80.0 120.0)}
    mActiveModeId=1
    mDefaultModeId=1
    mUserPreferredModeId=1
    mSfDisplayModes=
      DisplayMode{id=0, width=1440, height=3120, xDpi=501.0411, yDpi=501.5696, peakRefreshRate=120.00001, vsyncRate=120.00001, supportedHdrTypes=[4, 2, 3], group=0}
      DisplayMode{id=1, width=1440, height=3120, xDpi=501.0411, yDpi=501.5696, peakRefreshRate=80.0, vsyncRate=80.0, supportedHdrTypes=[4, 2, 3], group=0}"#;

fn temp(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "sysflow-display-{}-{name}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &Path, rel: &str, body: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

fn backlight_node(root: &Path, name: &str, raw: &str, max: &str) {
    write(
        root,
        &format!("sys/class/backlight/{name}/brightness"),
        &format!("{raw}\n"),
    );
    write(
        root,
        &format!("sys/class/backlight/{name}/max_brightness"),
        &format!("{max}\n"),
    );
}

fn module(root: &Path) -> DisplayModule {
    DisplayModule::new(Sysfs::new(root))
}

/// The real thing: settings answers the batched listing, dumpsys answers the display dump.
fn device_runner(_exe: &str, args: &[&str], _timeout: Duration) -> Result<String> {
    match args.first().copied() {
        Some("list") => Ok(SETTINGS_LIST.to_string()),
        Some("get") => Ok(String::new()),
        Some("display") => Ok(DUMPSYS_DUMP.to_string()),
        other => Err(sysflow_core::Error::io(format!(
            "unexpected command: {other:?} {args:?}"
        ))),
    }
}

#[test]
fn probe_is_unsupported_without_a_single_source() {
    let root = temp("bare");
    let module = module(&root);
    assert!(!module.probe().supported);
    assert!(!module.schema().supported);

    let never = |_: &str, _: &[&str], _: Duration| -> Result<String> {
        panic!("a device with no source must not run anything");
    };
    assert_eq!(module.collect_with(None, &never).unwrap(), json!({}));
}

#[test]
fn probe_advertises_a_feature_only_with_its_source() {
    let root = temp("sources");
    backlight_node(&root, "panel0", "800", "2047");
    write(&root, "system/bin/settings", "");
    write(&root, "system/bin/dumpsys", "");
    let caps = module(&root).probe();
    assert!(caps.supported);
    assert_eq!(
        caps.features,
        vec![
            "backlight".to_string(),
            "brightness".to_string(),
            "brightness_set".to_string(),
            "screen_timeout".to_string(),
            "auto_brightness".to_string(),
            "refresh_rate".to_string(),
            "refresh_rate_set".to_string(),
        ]
    );

    let only_settings = temp("settings-only");
    write(&only_settings, "system/bin/settings", "");
    // Without a display dump the panel's mode list is unknown, so the writable refresh window and
    // the current rate are not advertised.
    assert_eq!(
        module(&only_settings).probe().features,
        vec![
            "brightness".to_string(),
            "brightness_set".to_string(),
            "screen_timeout".to_string(),
            "auto_brightness".to_string(),
        ]
    );
}

#[test]
fn schema_lists_the_two_read_only_items_it_can_read() {
    let root = temp("schema");
    write(&root, "system/bin/settings", "");
    write(&root, "system/bin/dumpsys", "");
    let module = module(&root);
    let schema = module.schema();
    assert!(schema.supported);
    let ids: Vec<&str> = schema.items.iter().map(|item| item.id.as_str()).collect();
    assert!(ids.contains(&BRIGHTNESS_PCT));
    assert!(ids.contains(&CURRENT_REFRESH_RATE));
    assert_eq!(
        ids.len(),
        6,
        "two read-only items plus the four writable ones: {ids:?}"
    );
    assert!(module.in_snapshot());
}

#[test]
fn collect_reads_both_items_through_the_runner() {
    let root = temp("collect");
    write(&root, "system/bin/settings", "");
    write(&root, "system/bin/dumpsys", "");
    let module = module(&root);

    let value = module.collect_with(None, &device_runner).unwrap();
    // 13 / 255 -> 5 %: the framework setting, not the non-linear backlight node.
    assert_eq!(value[BRIGHTNESS_PCT], 5);
    // mActiveModeId=1 selects the 80 Hz mode, even though the panel peaks at 120.
    assert_eq!(value[CURRENT_REFRESH_RATE], 80);

    let subset = module
        .collect_with(Some(&[BRIGHTNESS_PCT.to_string()]), &device_runner)
        .unwrap();
    assert_eq!(subset.as_object().unwrap().len(), 1);
    assert!(subset.get(CURRENT_REFRESH_RATE).is_none());
}

#[test]
fn collect_omits_values_it_could_not_read() {
    let root = temp("partial");
    write(&root, "system/bin/settings", "");
    let module = module(&root);
    // The runner fails for everything: no item, and no error either.
    let broken = |_: &str, _: &[&str], _: Duration| -> Result<String> {
        Err(sysflow_core::Error::io("helper crashed"))
    };
    assert_eq!(module.collect_with(None, &broken).unwrap(), json!({}));
}

#[test]
fn collect_serves_from_cache_without_running_a_command() {
    let root = temp("cache");
    let state = root.join("state");
    write(&root, "system/bin/settings", "");
    write(&root, "system/bin/dumpsys", "");

    let settings = Settings {
        brightness: Some(255),
        brightness_mode: Some(0),
        timeout_ms: Some(60000),
        peak_hz: Some(120.0),
        min_hz: Some(60.0),
    };
    cache::write(
        &settings::cache_path(Some(&state)).unwrap(),
        &json!({ "generated_at": cache::now_secs(), "settings": settings.to_json() }),
    );
    cache::write(
        &refresh::cache_path(Some(&state)).unwrap(),
        &json!({ "generated_at": cache::now_secs(), "refresh": json!({
            "current_hz": 120.0,
            "rates": [120, 80, 60],
        }) }),
    );

    let module = DisplayModule::new(Sysfs::new(&root)).with_state_dir(state);
    let never = |_: &str, _: &[&str], _: Duration| -> Result<String> {
        panic!("a fresh cache must not fork");
    };
    let value = module.collect_with(None, &never).unwrap();
    assert_eq!(value[BRIGHTNESS_PCT], 100);
    assert_eq!(value[CURRENT_REFRESH_RATE], 120);
}

#[test]
fn stale_cache_is_ignored() {
    let root = temp("stale");
    let state = root.join("state");
    write(&root, "system/bin/settings", "");
    let settings = Settings {
        brightness: Some(26),
        ..Settings::default()
    };
    cache::write(
        &settings::cache_path(Some(&state)).unwrap(),
        &json!({
            "generated_at": cache::now_secs().saturating_sub(settings::CACHE_TTL_SECS * 2),
            "settings": settings.to_json(),
        }),
    );
    let module = DisplayModule::new(Sysfs::new(&root)).with_state_dir(state);
    let broken = |_: &str, _: &[&str], _: Duration| -> Result<String> {
        Err(sysflow_core::Error::io("helper crashed"))
    };
    assert!(module.settings_with(&broken).brightness.is_none());
}

#[test]
fn settings_listing_is_parsed_and_percentages_follow_the_255_scale() {
    let parsed = settings::parse_list(SETTINGS_LIST);
    assert_eq!(parsed.brightness, Some(13));
    assert_eq!(parsed.brightness_mode, Some(1));
    assert_eq!(parsed.timeout_ms, Some(30000));
    assert_eq!(parsed.peak_hz, Some(120.0));
    assert_eq!(parsed.min_hz, Some(80.0));
    assert_eq!(parsed.auto_brightness(), Some(true));
    assert_eq!(parsed.brightness_pct(), Some(5));

    let full = Settings {
        brightness: Some(255),
        ..Settings::default()
    };
    assert_eq!(full.brightness_pct(), Some(100));
    let dark = Settings {
        brightness: Some(0),
        ..Settings::default()
    };
    assert_eq!(dark.brightness_pct(), Some(0));
    assert_eq!(Settings::default().brightness_pct(), None);
    assert_eq!(Settings::default().auto_brightness(), None);
}

#[test]
fn the_reference_dump_parses_into_modes_and_geometry() {
    let parsed = refresh::parse(DUMPSYS_DUMP);
    assert_eq!(parsed.active_mode_id, Some(1));
    assert_eq!(parsed.current_hz, Some(80.0));
    assert_eq!(parsed.rates, vec![120, 80, 60, 48, 40, 30, 27, 24]);
    assert_eq!(parsed.width, Some(1440));
    assert_eq!(parsed.height, Some(3120));
    assert_eq!(parsed.density, Some(600));
    assert_eq!(parsed.framework_brightness, Some(0.046385564));
}

#[test]
fn a_dump_without_an_active_mode_falls_back_to_the_first_mode() {
    let dump = "    mSfDisplayModes=
      DisplayMode{id=0, width=1080, height=2400, peakRefreshRate=90.0, vsyncRate=90.0, group=0}";
    let parsed = refresh::parse(dump);
    assert_eq!(parsed.active_mode_id, None);
    assert_eq!(parsed.current_hz, Some(90.0));
    assert_eq!(parsed.rates, vec![90]);
}

#[test]
fn mode_specs_and_colour_mode_lines_are_not_mistaken_for_display_modes() {
    let parsed = refresh::parse(DUMPSYS_DUMP);
    // mDefaultDisplayDefaultColorMode, mSafeMode and mDisplayModeSpecs all contain "Mode" but are
    // not DisplayMode records; a false positive would invent a refresh rate.
    assert_eq!(parsed.current_hz, Some(80.0));
    assert_eq!(parsed.rates.len(), 8);
}

#[test]
fn an_empty_dump_is_empty_not_a_guess() {
    let parsed = refresh::parse("");
    assert!(parsed.is_empty());
    assert_eq!(parsed.current_hz, None);
    assert!(parsed.rates.is_empty());
}

#[test]
fn the_probe_reads_backlight_nodes_and_picks_the_brightest() {
    let root = temp("verb-backlight");
    backlight_node(&root, "a-aod", "12", "2047");
    backlight_node(&root, "b-panel", "812", "2047");

    let never = |_: &str, _: &[&str], _: Duration| -> Result<String> {
        panic!("no binary exists in this fixture");
    };
    let value = probe::run_with(&Sysfs::new(&root), &never);
    assert_eq!(value["backlight"]["chosen"], "b-panel");
    assert_eq!(value["backlight"]["pct"], 40);
    assert_eq!(value["backlight"]["nodes"][1]["name"], "b-panel");
}

#[test]
fn the_probe_reads_every_settings_key_with_its_timing() {
    let root = temp("probe-settings");
    write(&root, "system/bin/settings", "");
    // The probe times each key with its own get, so it needs a runner that answers them.
    let runner = |_exe: &str, args: &[&str], _timeout: Duration| -> Result<String> {
        match args.first().copied() {
            Some("get") => Ok(match args.get(2).copied() {
                Some("screen_off_timeout") => "30000".to_string(),
                Some("screen_brightness_mode") => "1".to_string(),
                Some("screen_brightness") => "13".to_string(),
                _ => String::new(),
            }),
            Some("list") => Ok(SETTINGS_LIST.to_string()),
            _ => Ok(String::new()),
        }
    };
    let value = probe::run_with(&Sysfs::new(&root), &runner);
    let settings = &value["settings"];
    assert_eq!(settings["supported"], true);
    assert_eq!(settings["reads"]["screen_off_timeout"]["raw"], "30000");
    assert_eq!(settings["reads"]["screen_brightness_mode"]["raw"], "1");
    assert!(settings["reads"]["screen_off_timeout"]["ms"].is_u64());
    assert_eq!(settings["list_system"]["ok"], true);
    assert_eq!(settings["list_system"]["lines"], 7);
}

#[test]
fn one_failing_settings_read_does_not_sink_the_block() {
    let root = temp("probe-settings-error");
    write(&root, "system/bin/settings", "");
    let runner = |_exe: &str, args: &[&str], _timeout: Duration| -> Result<String> {
        if args.first().copied() == Some("get") && args.get(2).copied() == Some("screen_brightness")
        {
            return Err(sysflow_core::Error::io("settings crashed"));
        }
        Ok(String::new())
    };

    let value = probe::run_with(&Sysfs::new(&root), &runner);
    let reads = &value["settings"]["reads"];
    assert!(
        reads["screen_brightness"]["error"]
            .as_str()
            .unwrap_or_default()
            .contains("settings crashed"),
        "{reads}"
    );
    assert_eq!(reads["screen_off_timeout"]["raw"], "");
}

#[test]
fn the_probe_reports_the_mode_lines_it_will_parse() {
    let root = temp("probe-modes");
    write(&root, "system/bin/dumpsys", "");
    let value = probe::run_with(&Sysfs::new(&root), &device_runner);
    let dumpsys = &value["dumpsys_display"];
    assert_eq!(dumpsys["ok"], true);
    let mode_lines = dumpsys["mode_lines"].as_array().unwrap();
    assert!(
        mode_lines.iter().any(|line| line
            .as_str()
            .unwrap_or_default()
            .contains("mActiveModeId=1")),
        "{mode_lines:?}"
    );
    assert!(
        mode_lines.iter().any(|line| line
            .as_str()
            .unwrap_or_default()
            .contains("DisplayMode{id=1")),
        "{mode_lines:?}"
    );
}

#[test]
fn a_missing_dumpsys_is_recorded_not_fatal() {
    let root = temp("probe-nodumpsys");
    let never = |_: &str, _: &[&str], _: Duration| -> Result<String> {
        panic!("no binary exists in this fixture");
    };
    let value = probe::run_with(&Sysfs::new(&root), &never);
    assert_eq!(value["dumpsys_display"]["ok"], false);
    let notes = value["notes"].as_array().unwrap();
    assert!(
        notes
            .iter()
            .any(|note| note.as_str().unwrap_or_default().contains("dumpsys")),
        "{notes:?}"
    );
}

#[test]
fn long_dumpsys_lines_are_clipped_on_a_character_boundary() {
    let root = temp("probe-clip");
    write(&root, "system/bin/dumpsys", "");
    let long = format!("{} {}", "x".repeat(310), "y".repeat(310));
    let value = probe::run_with(&Sysfs::new(&root), &dumpsys_runner(&long));
    let excerpt = value["dumpsys_display"]["excerpt"][0].as_str().unwrap();
    assert!(excerpt.chars().count() <= 303);
}

#[test]
fn info_reports_panel_brightness_and_raw_nodes() {
    let root = temp("info");
    backlight_node(&root, "panel0-backlight", "119", "12750");
    write(&root, "system/bin/settings", "");
    write(&root, "system/bin/dumpsys", "");

    let value = super::info::run(&Sysfs::new(&root), None, &device_runner);
    assert_eq!(value["panel"]["width"], 1440);
    assert_eq!(value["panel"]["height"], 3120);
    assert_eq!(value["panel"]["density"], 600);
    assert_eq!(value["panel"]["current_hz"], 80);
    assert_eq!(value["brightness"]["pct"], 5);
    assert_eq!(value["brightness"]["setting"], 13);
    assert_eq!(value["brightness"]["auto"], true);
    // The raw node disagrees with the framework on this device (nits curve); both are reported.
    assert_eq!(value["backlight"]["nodes"][0]["raw"], 119);
    assert_eq!(value["backlight"]["nodes"][0]["max"], 12750);
    assert_eq!(value["backlight"]["chosen"], "panel0-backlight");
}

fn dumpsys_runner(text: &str) -> impl Fn(&str, &[&str], Duration) -> Result<String> + '_ {
    move |_exe, _args, _timeout| Ok(text.to_string())
}

use std::cell::RefCell;
use std::collections::BTreeMap;

use super::apply;
use super::brightness;
use super::history;
use super::{AUTO_BRIGHTNESS, MIN_REFRESH_RATE, PEAK_REFRESH_RATE, SCREEN_TIMEOUT};

/// An in-memory stand-in for the framework settings store, so the write path can be tested without a
/// device and without a process.
struct Store {
    values: RefCell<BTreeMap<String, String>>,
    fail_on: RefCell<Option<String>>,
    /// Accept the write but keep the old value: what a ROM that ignores a key looks like.
    ignore_puts: RefCell<bool>,
}

impl Store {
    fn new(pairs: &[(&str, &str)]) -> Self {
        Store {
            values: RefCell::new(
                pairs
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
            ),
            fail_on: RefCell::new(None),
            ignore_puts: RefCell::new(false),
        }
    }

    fn get(&self, key: &str) -> Option<String> {
        self.values.borrow().get(key).cloned()
    }

    fn runner(&self) -> impl Fn(&str, &[&str], Duration) -> Result<String> + '_ {
        move |_exe, args, _timeout| match args.first().copied() {
            Some("put") => {
                let key = args.get(2).copied().unwrap_or_default().to_string();
                if self.fail_on.borrow().as_deref() == Some(key.as_str()) {
                    return Err(sysflow_core::Error::io("settings refused the write"));
                }
                if *self.ignore_puts.borrow() {
                    return Ok(String::new());
                }
                let value = args.get(3).copied().unwrap_or_default().to_string();
                self.values.borrow_mut().insert(key, value);
                Ok(String::new())
            }
            Some("get") => {
                let key = args.get(2).copied().unwrap_or_default();
                Ok(self.get(key).unwrap_or_default())
            }
            Some("list") => {
                let values = self.values.borrow();
                Ok(values
                    .iter()
                    .map(|(key, value)| format!("{key}={value}"))
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            other => Err(sysflow_core::Error::io(format!(
                "unexpected command: {other:?} {args:?}"
            ))),
        }
    }
}

fn writable_root() -> PathBuf {
    let root = temp("writable");
    write(&root, "system/bin/settings", "");
    root
}

#[test]
fn schema_offers_the_four_writable_items() {
    let root = temp("writable-schema");
    write(&root, "system/bin/settings", "");
    write(&root, "system/bin/dumpsys", "");
    let schema = module(&root).schema();
    let ids: Vec<&str> = schema.items.iter().map(|item| item.id.as_str()).collect();
    for id in [
        SCREEN_TIMEOUT,
        AUTO_BRIGHTNESS,
        PEAK_REFRESH_RATE,
        MIN_REFRESH_RATE,
    ] {
        assert!(ids.contains(&id), "missing {id} in {ids:?}");
    }
    let timeout = schema
        .items
        .iter()
        .find(|i| i.id == SCREEN_TIMEOUT)
        .unwrap();
    assert_eq!(timeout.options.as_ref().unwrap().len(), 7);
    assert!(!timeout.persist, "Android owns the value");
    let peak = schema
        .items
        .iter()
        .find(|i| i.id == PEAK_REFRESH_RATE)
        .unwrap();
    assert_eq!(peak.min, Some(24));
    assert_eq!(peak.max, Some(240));
}

#[test]
fn apply_writes_the_timeout_and_reads_it_back() {
    let root = writable_root();
    let store = Store::new(&[("screen_off_timeout", "30000")]);
    let mut req = Map::new();
    req.insert(SCREEN_TIMEOUT.to_string(), json!(60000));

    let result = apply::run(&Sysfs::new(&root), None, None, &store.runner(), &req).unwrap();
    assert_eq!(result.applied[SCREEN_TIMEOUT], 60000);
    assert!(result.mismatch.is_empty(), "{:?}", result.mismatch);
    assert_eq!(store.get("screen_off_timeout").as_deref(), Some("60000"));
}

#[test]
fn apply_writes_auto_brightness_as_one_and_zero() {
    let root = writable_root();
    let store = Store::new(&[("screen_brightness_mode", "1")]);

    let mut off = Map::new();
    off.insert(AUTO_BRIGHTNESS.to_string(), json!(false));
    let result = apply::run(&Sysfs::new(&root), None, None, &store.runner(), &off).unwrap();
    assert_eq!(result.applied[AUTO_BRIGHTNESS], false);
    assert_eq!(store.get("screen_brightness_mode").as_deref(), Some("0"));

    let mut on = Map::new();
    on.insert(AUTO_BRIGHTNESS.to_string(), json!(true));
    let result = apply::run(&Sysfs::new(&root), None, None, &store.runner(), &on).unwrap();
    assert_eq!(result.applied[AUTO_BRIGHTNESS], true);
    assert_eq!(store.get("screen_brightness_mode").as_deref(), Some("1"));
}

#[test]
fn refresh_rates_are_compared_numerically_after_the_read_back() {
    // The ROM stores floats; the item is an integer, so "120.0" must satisfy a request for 120.
    let root = writable_root();
    let store = Store::new(&[("peak_refresh_rate", "120.0"), ("min_refresh_rate", "80.0")]);

    let mut req = Map::new();
    req.insert(PEAK_REFRESH_RATE.to_string(), json!(90));
    let result = apply::run(&Sysfs::new(&root), None, None, &store.runner(), &req).unwrap();
    assert_eq!(result.applied[PEAK_REFRESH_RATE], 90);
    assert!(result.mismatch.is_empty(), "{:?}", result.mismatch);

    let mut unchanged = Map::new();
    unchanged.insert(PEAK_REFRESH_RATE.to_string(), json!(120));
    let result = apply::run(&Sysfs::new(&root), None, None, &store.runner(), &unchanged).unwrap();
    assert_eq!(result.applied[PEAK_REFRESH_RATE], 120);
    assert!(result.mismatch.is_empty());
}

#[test]
fn a_floor_above_the_ceiling_is_rejected_before_any_write() {
    let root = writable_root();
    let store = Store::new(&[("peak_refresh_rate", "60.0"), ("min_refresh_rate", "24.0")]);

    let mut req = Map::new();
    req.insert(MIN_REFRESH_RATE.to_string(), json!(80));
    let error = apply::run(&Sysfs::new(&root), None, None, &store.runner(), &req).unwrap_err();
    assert_eq!(error.code, sysflow_core::ErrorCode::InvalidArg);
    assert_eq!(
        store.get("min_refresh_rate").as_deref(),
        Some("24.0"),
        "nothing written"
    );

    let mut both = Map::new();
    both.insert(PEAK_REFRESH_RATE.to_string(), json!(60));
    both.insert(MIN_REFRESH_RATE.to_string(), json!(120));
    let error = apply::run(&Sysfs::new(&root), None, None, &store.runner(), &both).unwrap_err();
    assert_eq!(error.code, sysflow_core::ErrorCode::InvalidArg);
}

#[test]
fn a_failed_second_write_rolls_the_first_one_back() {
    let root = writable_root();
    let store = Store::new(&[
        ("screen_off_timeout", "30000"),
        ("peak_refresh_rate", "120.0"),
        ("min_refresh_rate", "80.0"),
    ]);
    *store.fail_on.borrow_mut() = Some("peak_refresh_rate".to_string());

    let mut req = Map::new();
    req.insert(SCREEN_TIMEOUT.to_string(), json!(60000));
    req.insert(PEAK_REFRESH_RATE.to_string(), json!(90));

    let error = apply::run(&Sysfs::new(&root), None, None, &store.runner(), &req).unwrap_err();
    assert_eq!(error.code, sysflow_core::ErrorCode::Io);
    assert_eq!(
        store.get("screen_off_timeout").as_deref(),
        Some("30000"),
        "the timeout that was already written must be restored"
    );
}

#[test]
fn a_write_invalidates_the_settings_cache() {
    let root = writable_root();
    let state = root.join("state");
    let store = Store::new(&[("screen_off_timeout", "30000")]);
    let cache = settings::cache_path(Some(&state)).unwrap();
    cache::write(
        &cache,
        &json!({ "generated_at": cache::now_secs(), "settings": {"screen_off_timeout": 30000} }),
    );

    let mut req = Map::new();
    req.insert(SCREEN_TIMEOUT.to_string(), json!(60000));
    apply::run(
        &Sysfs::new(&root),
        Some(&state),
        None,
        &store.runner(),
        &req,
    )
    .unwrap();
    assert!(
        !cache.exists(),
        "the stale cache must be dropped after a write"
    );
}

#[test]
fn get_reports_the_current_value_of_every_item() {
    let root = temp("collect-all");
    write(&root, "system/bin/settings", "");
    write(&root, "system/bin/dumpsys", "");
    let module = module(&root);

    let value = module.collect_with(None, &device_runner).unwrap();
    assert_eq!(value[BRIGHTNESS_PCT], 5);
    assert_eq!(value[CURRENT_REFRESH_RATE], 80);
    // A control needs the value it is supposed to show, not just the read-only telemetry.
    assert_eq!(value[SCREEN_TIMEOUT], 30000);
    assert_eq!(value[AUTO_BRIGHTNESS], true);
    assert_eq!(value[PEAK_REFRESH_RATE], 120);
    assert_eq!(value[MIN_REFRESH_RATE], 80);
}

#[test]
fn the_probe_lists_the_settings_that_can_carry_the_refresh_policy() {
    let root = temp("probe-related");
    write(&root, "system/bin/settings", "");
    let value = probe::run_with(&Sysfs::new(&root), &device_runner);
    let related = value["settings"]["related_keys"].as_array().unwrap();

    let joined = related
        .iter()
        .map(|line| line.as_str().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(joined.contains("peak_refresh_rate=120.0"), "{joined}");
    assert!(joined.contains("min_refresh_rate=80.0"), "{joined}");
    assert!(joined.contains("screen_brightness=13"), "{joined}");
    // Segment matching: "vibrate_on" contains "rate" but is not a refresh key.
    assert!(!joined.contains("vibrate_on"), "{joined}");
    assert!(!joined.contains("accelerometer_rotation"), "{joined}");
}

#[test]
fn the_probe_reports_the_two_lines_that_decide_the_panel() {
    let root = temp("probe-lines");
    write(&root, "system/bin/dumpsys", "");
    let value = probe::run_with(&Sysfs::new(&root), &device_runner);

    let device_info = value["dumpsys_display"]["device_info"].as_str().unwrap();
    assert!(device_info.contains("DisplayDeviceInfo{"), "{device_info}");
    assert!(
        device_info.contains("supportedRefreshRates"),
        "{device_info}"
    );
    assert!(device_info.contains("modeId 1"), "{device_info}");

    let mode_specs = value["dumpsys_display"]["mode_specs"].as_str().unwrap();
    assert!(mode_specs.contains("mDisplayModeSpecs="), "{mode_specs}");
    assert!(mode_specs.contains("primary=physical"), "{mode_specs}");
}

#[test]
fn long_device_info_lines_are_clipped_far_later_than_the_excerpt() {
    let root = temp("probe-long-line");
    write(&root, "system/bin/dumpsys", "");
    let long = format!("    DisplayDeviceInfo{{{}}}", "x".repeat(3000));
    let value = probe::run_with(&Sysfs::new(&root), &dumpsys_runner(&long));
    let device_info = value["dumpsys_display"]["device_info"].as_str().unwrap();
    assert_eq!(
        device_info.chars().count(),
        2003,
        "2000 characters plus ..."
    );
}

#[test]
fn the_literal_null_setting_is_treated_as_unset() {
    // Measured: "settings get system peak_refresh_rate" answers "null" on a stock configuration.
    let parsed = settings::parse_list(
        "screen_brightness=72\npeak_refresh_rate=null\nmin_refresh_rate=null\nscreen_off_timeout=",
    );
    assert_eq!(parsed.brightness, Some(72));
    assert_eq!(parsed.peak_hz, None, "null is not a refresh rate");
    assert_eq!(parsed.min_hz, None);
    assert_eq!(parsed.timeout_ms, None, "an empty value is not a timeout");
    assert_eq!(parsed.brightness_pct(), Some(28));
}

#[test]
fn the_stock_configuration_reports_a_60_hz_floor_and_no_explicit_window() {
    // Second device run: system defaults restored. peak/min are unset, the mode specs fall back to
    // (60.0 120.0), and the panel idles at mode 3 = 60 Hz.
    let dump = "    DisplayDeviceInfo{\"内置屏幕\": uniqueId=\"local:1\", 1440 x 3120, modeId 3, renderFrameRate 60.000004, supportedRefreshRates [120.00001, 80.0, 60.000004, 48.000004, 40.0, 30.000002, 26.666666, 24.000004]}
    mDisplayModeSpecs={baseModeId=1 allowGroupSwitching=false primary=physical: (60.0 120.0) render:  (60.0 120.0)}
    mActiveModeId=3
      DisplayMode{id=0, width=1440, height=3120, peakRefreshRate=120.00001, vsyncRate=120.00001, group=0}
      DisplayMode{id=3, width=1440, height=3120, peakRefreshRate=60.000004, vsyncRate=60.000004, group=0}";
    let parsed = refresh::parse(dump);
    assert_eq!(parsed.active_mode_id, Some(3));
    assert_eq!(parsed.current_hz, Some(60.000004));
    assert_eq!(parsed.width, Some(1440));
    assert_eq!(parsed.rates.first(), Some(&120));
}

#[test]
fn brightness_writes_the_255_scale_and_reports_the_read_back() {
    let root = writable_root();
    let store = Store::new(&[("screen_brightness", "72"), ("screen_brightness_mode", "0")]);

    let value =
        brightness::run(&Sysfs::new(&root), None, None, &store.runner(), 50, false).unwrap();
    assert_eq!(
        store.get("screen_brightness").as_deref(),
        Some("128"),
        "50 % of 255"
    );
    assert_eq!(value["requested_pct"], 50);
    assert_eq!(value["applied_pct"], 50);
    assert_eq!(value["raw"], 128);
    assert!(value.get("mismatch").is_none());
}

#[test]
fn brightness_covers_both_ends_without_writing_zero() {
    let root = writable_root();
    let store = Store::new(&[("screen_brightness", "72"), ("screen_brightness_mode", "0")]);

    let one = brightness::run(&Sysfs::new(&root), None, None, &store.runner(), 1, false).unwrap();
    assert_eq!(store.get("screen_brightness").as_deref(), Some("3"));
    assert_eq!(one["applied_pct"], 1);

    let full =
        brightness::run(&Sysfs::new(&root), None, None, &store.runner(), 100, false).unwrap();
    assert_eq!(store.get("screen_brightness").as_deref(), Some("255"));
    assert_eq!(full["applied_pct"], 100);
}

#[test]
fn brightness_leaves_automatic_mode_like_the_system_slider_does() {
    let root = writable_root();
    let store = Store::new(&[("screen_brightness", "72"), ("screen_brightness_mode", "1")]);

    let value =
        brightness::run(&Sysfs::new(&root), None, None, &store.runner(), 40, false).unwrap();
    assert_eq!(store.get("screen_brightness_mode").as_deref(), Some("0"));
    assert_eq!(value["auto_brightness_before"], true);
    assert_eq!(value["auto_brightness_after"], false);
}

#[test]
fn keep_auto_preserves_automatic_mode() {
    let root = writable_root();
    let store = Store::new(&[("screen_brightness", "72"), ("screen_brightness_mode", "1")]);

    let value = brightness::run(&Sysfs::new(&root), None, None, &store.runner(), 40, true).unwrap();
    assert_eq!(store.get("screen_brightness_mode").as_deref(), Some("1"));
    assert_eq!(value["auto_brightness_after"], true);
}

#[test]
fn brightness_outside_one_to_a_hundred_is_rejected_before_any_write() {
    let root = writable_root();
    let store = Store::new(&[("screen_brightness", "72"), ("screen_brightness_mode", "0")]);

    for pct in [0_u8, 101] {
        let error = brightness::run(&Sysfs::new(&root), None, None, &store.runner(), pct, false)
            .unwrap_err();
        assert_eq!(error.code, sysflow_core::ErrorCode::InvalidArg);
    }
    assert_eq!(
        store.get("screen_brightness").as_deref(),
        Some("72"),
        "nothing written"
    );
}

#[test]
fn a_failed_brightness_write_restores_automatic_mode() {
    let root = writable_root();
    let store = Store::new(&[("screen_brightness", "72"), ("screen_brightness_mode", "1")]);
    *store.fail_on.borrow_mut() = Some("screen_brightness".to_string());

    let error =
        brightness::run(&Sysfs::new(&root), None, None, &store.runner(), 40, false).unwrap_err();
    assert_eq!(error.code, sysflow_core::ErrorCode::Io);
    assert_eq!(
        store.get("screen_brightness_mode").as_deref(),
        Some("1"),
        "auto-brightness must not be left switched off by a failed write"
    );
}

#[test]
fn brightness_invalidates_the_settings_cache() {
    let root = writable_root();
    let state = root.join("state");
    let store = Store::new(&[("screen_brightness", "72"), ("screen_brightness_mode", "0")]);
    let cache = settings::cache_path(Some(&state)).unwrap();
    cache::write(
        &cache,
        &json!({ "generated_at": cache::now_secs(), "settings": {"screen_brightness": 72} }),
    );

    brightness::run(
        &Sysfs::new(&root),
        Some(&state),
        None,
        &store.runner(),
        40,
        false,
    )
    .unwrap();
    assert!(!cache.exists());
}

fn display_events(store: &EventStore) -> Vec<sysflow_core::event::SystemEvent> {
    store
        .list(EventFilter {
            limit: 20,
            ascending: true,
            module: Some("display"),
            ..Default::default()
        })
        .expect("event list")
}

#[test]
fn changing_the_refresh_window_emits_one_event_with_both_sides() {
    let root = writable_root();
    let store = Store::new(&[("peak_refresh_rate", "120.0"), ("min_refresh_rate", "80.0")]);
    let journal = EventStore::new(&root);

    let mut req = Map::new();
    req.insert(PEAK_REFRESH_RATE.to_string(), json!(90));
    apply::run(
        &Sysfs::new(&root),
        None,
        Some(&journal),
        &store.runner(),
        &req,
    )
    .unwrap();

    let events = display_events(&journal);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].event_type, "display_refresh_rate_changed");
    assert_eq!(events[0].category, "power");
    assert_eq!(events[0].severity, "notice");
    let metadata = events[0].metadata.as_object().expect("metadata object");
    assert_eq!(metadata["peak_before"], 120);
    assert_eq!(metadata["peak_after"], 90);
    assert_eq!(metadata["min_before"], 80);
}

#[test]
fn a_rom_that_ignores_the_write_produces_no_event() {
    let root = writable_root();
    let store = Store::new(&[("peak_refresh_rate", "120.0")]);
    *store.ignore_puts.borrow_mut() = true;
    let journal = EventStore::new(&root);

    let mut req = Map::new();
    req.insert(PEAK_REFRESH_RATE.to_string(), json!(90));
    let result = apply::run(
        &Sysfs::new(&root),
        None,
        Some(&journal),
        &store.runner(),
        &req,
    )
    .unwrap();

    assert_eq!(result.mismatch, vec![PEAK_REFRESH_RATE.to_string()]);
    assert!(
        display_events(&journal).is_empty(),
        "an ignored write is not a change and must not be reported as one"
    );
}

#[test]
fn changing_automatic_brightness_emits_a_mode_event() {
    let root = writable_root();
    let store = Store::new(&[("screen_brightness_mode", "1")]);
    let journal = EventStore::new(&root);

    let mut req = Map::new();
    req.insert(AUTO_BRIGHTNESS.to_string(), json!(false));
    apply::run(
        &Sysfs::new(&root),
        None,
        Some(&journal),
        &store.runner(),
        &req,
    )
    .unwrap();

    let events = display_events(&journal);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].event_type, "display_brightness_mode_changed");
    assert_eq!(events[0].metadata["auto_before"], true);
    assert_eq!(events[0].metadata["auto_after"], false);
}

#[test]
fn the_brightness_verb_reports_taking_over_automatic_mode() {
    let root = writable_root();
    let store = Store::new(&[("screen_brightness", "72"), ("screen_brightness_mode", "1")]);
    let journal = EventStore::new(&root);

    brightness::run(
        &Sysfs::new(&root),
        None,
        Some(&journal),
        &store.runner(),
        40,
        false,
    )
    .unwrap();

    let events = display_events(&journal);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].event_type, "display_brightness_mode_changed");
    assert_eq!(events[0].metadata["source"], "display.brightness");
    assert_eq!(events[0].metadata["pct"], 40);

    // --keep-auto leaves the mode alone, so it must not claim a mode change.
    let journal = EventStore::new(&root.join("second"));
    brightness::run(
        &Sysfs::new(&root),
        None,
        Some(&journal),
        &store.runner(),
        30,
        true,
    )
    .unwrap();
    assert!(display_events(&journal).is_empty());
}

#[test]
fn a_sample_carries_brightness_refresh_and_auto_state() {
    let root = temp("history");
    write(&root, "system/bin/settings", "");
    write(&root, "system/bin/dumpsys", "");
    let state = root.join("state");

    let sample = history::sample(&Sysfs::new(&root), &state, &device_runner);
    // SETTINGS_LIST: screen_brightness=13 -> 5 %, mode=1, DUMPSYS_DUMP: mActiveModeId=1 -> 80 Hz.
    assert_eq!(sample["brightness_pct"], 5);
    assert_eq!(sample["auto_brightness"], 1);
    assert_eq!(sample["refresh_hz"], 80);
}

#[test]
fn a_sample_omits_what_the_device_did_not_answer() {
    let root = temp("history-empty");
    let never = |_: &str, _: &[&str], _: Duration| -> Result<String> {
        panic!("no binary exists in this fixture");
    };
    let sample = history::sample(&Sysfs::new(&root), &root.join("state"), &never);
    assert!(sample.is_empty(), "{sample:?}");
}

#[test]
fn active_sf_display_mode_and_supported_modes_avoid_one_based_mode_id_offset() {
    // Real Android 16 dump: `mActiveModeId=9` is 1-based (`supportedModes` id=9 -> 80 Hz, sfModeId=8),
    // while `mSfDisplayModes` `DisplayMode{id=9}` is 0-based (60 Hz). Both `mActiveSfDisplayMode`
    // and `supportedModes` must resolve to 80 Hz rather than 60 Hz.
    let dump = "  DisplayDeviceInfo{\"内置屏幕\": uniqueId=\"local:1\", 1080 x 2340, modeId 9, renderFrameRate 80.0, supportedModes [{id=8, parentModeId=-1, sfModeId=7, width=1080, height=2340, fps=120.00001}, {id=9, parentModeId=-1, sfModeId=8, width=1080, height=2340, fps=80.0}, {id=10, parentModeId=-1, sfModeId=9, width=1080, height=2340, fps=60.000004}]}\n\
      mActiveModeId=9\n\
      DisplayMode{id=8, width=1080, height=2340, peakRefreshRate=80.0, vsyncRate=80.0, group=7}\n\
      DisplayMode{id=9, width=1080, height=2340, peakRefreshRate=60.000004, vsyncRate=60.000004, group=7}\n\
      mActiveSfDisplayMode=DisplayMode{id=8, width=1080, height=2340, peakRefreshRate=80.0, vsyncRate=80.0, group=7}";
    let parsed = refresh::parse(dump);
    assert_eq!(parsed.current_hz, Some(80.0));

    // Even without `mActiveSfDisplayMode`, `supportedModes` resolves 1-based `mActiveModeId=9` to 80 Hz.
    let without_sf_active = dump
        .lines()
        .filter(|line| !line.contains("mActiveSfDisplayMode"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(refresh::parse(&without_sf_active).current_hz, Some(80.0));
}
