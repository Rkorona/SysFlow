//! Persistent module-private state (`<data_dir>/state/app.json`) for the `app` module.
//!
//! Stores the 60 s inventory/disabled cache and the permanent user-protected package list (§6.3).
//! Never participates in `config.json`, `drift`, or `apply-boot` (decision A1).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use sysflow_core::cache;

pub const CACHE_TTL_SECS: u64 = 60;
const STATE_FILE: &str = "app.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CachedPackage {
    pub package: String,
    pub uid: u32,
    pub user: u32,
    pub apk_path: String,
    pub apk_kb: Option<u64>,
    pub system: bool,
    pub disabled: bool,
    pub version_code: Option<u64>,
    pub installer: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AutostartPackageStats {
    #[serde(default)]
    pub count: u64,
    #[serde(default)]
    pub total_count: u64,
    #[serde(default)]
    pub last_ts_ms: u64,
    #[serde(default)]
    pub by_type: BTreeMap<String, u64>,
    #[serde(default)]
    pub last_component: Option<String>,
}

impl AutostartPackageStats {
    pub fn top_type(&self) -> Option<&str> {
        self.by_type
            .iter()
            .max_by(|(ka, va), (kb, vb)| va.cmp(vb).then_with(|| kb.cmp(ka)))
            .map(|(k, _)| k.as_str())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AutostartState {
    #[serde(default)]
    pub day_key: u64,
    #[serde(default)]
    pub last_log_ts_ms: u64,
    #[serde(default)]
    pub last_log_pid: u32,
    #[serde(default)]
    pub last_poll_secs: u64,
    #[serde(default)]
    pub packages: BTreeMap<String, AutostartPackageStats>,
}

impl AutostartState {
    pub fn roll_day(&mut self, now_secs: u64) -> bool {
        let day = now_secs / 86_400;
        if self.day_key == 0 {
            self.day_key = day;
            return false;
        }
        if self.day_key != day {
            self.day_key = day;
            for stats in self.packages.values_mut() {
                stats.count = 0;
                stats.by_type.clear();
            }
            return true;
        }
        false
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppState {
    #[serde(default = "default_version")]
    pub v: u32,
    #[serde(default)]
    pub ts: u64,
    #[serde(default)]
    pub inventory: Vec<CachedPackage>,
    #[serde(default)]
    pub disabled: BTreeSet<String>,
    #[serde(default)]
    pub protected: BTreeSet<String>,
    #[serde(default)]
    pub list_ms: u64,
    #[serde(default)]
    pub autostart: AutostartState,
}

fn default_version() -> u32 {
    1
}

impl AppState {
    pub fn is_inventory_fresh(&self, user: u32) -> bool {
        if self.inventory.is_empty() {
            return false;
        }
        let now = cache::now_secs();
        now.saturating_sub(self.ts) < CACHE_TTL_SECS
            && self.inventory.first().is_some_and(|p| p.user == user)
    }

    pub fn invalidate_inventory(&mut self) {
        self.ts = 0;
        self.inventory.clear();
        self.disabled.clear();
    }
}

pub fn state_path(state_dir: &Path) -> PathBuf {
    state_dir.join(STATE_FILE)
}

pub fn load(state_dir: Option<&Path>) -> AppState {
    let Some(dir) = state_dir else {
        return AppState {
            v: 1,
            ..Default::default()
        };
    };
    let Ok(text) = std::fs::read_to_string(state_path(dir)) else {
        return AppState {
            v: 1,
            ..Default::default()
        };
    };
    serde_json::from_str(&text).unwrap_or(AppState {
        v: 1,
        ..Default::default()
    })
}

pub fn save(state_dir: Option<&Path>, state: &AppState) {
    let Some(dir) = state_dir else {
        return;
    };
    if let Ok(value) = serde_json::to_value(state) {
        cache::write(&state_path(dir), &value);
    }
}

pub fn protect(state_dir: Option<&Path>, package: &str, on: bool) -> BTreeSet<String> {
    let mut state = load(state_dir);
    if on {
        state.protected.insert(package.to_string());
    } else {
        state.protected.remove(package);
    }
    save(state_dir, &state);
    state.protected
}
