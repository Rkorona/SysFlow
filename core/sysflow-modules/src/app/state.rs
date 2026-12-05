//! Persistent module-private state (`<data_dir>/state/app.json`) for the `app` module.
//!
//! Stores the 60 s inventory/disabled cache and the permanent user-protected package list (§6.3).
//! Never participates in `config.json`, `drift`, or `apply-boot` (decision A1).

use std::collections::BTreeSet;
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
