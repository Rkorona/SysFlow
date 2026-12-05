//! App manager module (`app`, protocol §3.28) — verb-only package management.
//!
//! Like `process`, `app` has no schema items, never enters `snapshot()`, never samples history,
//! and never participates in `config.json` / `drift` / `apply-boot` (decision A1 in
//! `docs/app-manager-module-plan.md`): PackageManager itself persists disable/hide/uninstall state.
//!
//! Step 2 ships `AppModule` registration (`caps`, empty `schema`) and the hidden `app probe`
//! diagnostic so the target ROM's `pm` / `cmd package` / `dumpsys package` / `du` matrix can be
//! measured on hardware before Step 3+ verbs are wired.

pub mod actions;
pub mod detail;
pub mod export;
pub mod inventory;
pub mod probe;
pub mod protection;
pub mod state;

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Map, Value};

use sysflow_core::command;
use sysflow_core::error::{Error, Result};
use sysflow_core::module::{ApplyResult, Caps, Module};
use sysflow_core::schema::Schema;
use sysflow_core::sysfs::Sysfs;

pub const PACKAGES_LIST: &str = "/data/system/packages.list";
pub const PM_BINARIES: &[&str] = &["/system/bin/pm", "/system/xbin/pm"];
pub const CMD_BINARIES: &[&str] = &["/system/bin/cmd", "/system/xbin/cmd"];
pub const DUMPSYS_BINARIES: &[&str] = &["/system/bin/dumpsys", "/system/xbin/dumpsys"];
pub const SETTINGS_BINARIES: &[&str] = &["/system/bin/settings", "/system/xbin/settings"];
pub const DU_BINARIES: &[&str] = &["/system/bin/du", "/system/xbin/du", "/system/bin/toybox"];

/// Fixed denylist (§5.1) — critical packages that cannot be disabled/hidden/uninstalled without
/// risking a soft-brick or locking the user out of recovery.
pub const FIXED_DENYLIST: &[&str] = &[
    "android",
    "com.android.systemui",
    "com.android.phone",
    "com.android.telecom",
    "com.android.packageinstaller",
    "com.android.permissioncontroller",
    "io.sysflow",
];

/// One external command: (resolved executable, argv, timeout) -> stdout.
pub type CommandRunner<'a> = dyn Fn(&str, &[&str], Duration) -> Result<String> + 'a;

pub fn command_runner(exe: &str, args: &[&str], timeout: Duration) -> Result<String> {
    command::run(exe, args, timeout)
}

pub fn binary<'a>(fs: &Sysfs, candidates: &[&'a str]) -> Option<&'a str> {
    candidates.iter().copied().find(|path| fs.exists(path))
}

pub struct AppModule {
    fs: Sysfs,
    state_dir: Option<PathBuf>,
}

impl AppModule {
    pub fn new(fs: Sysfs) -> Self {
        AppModule {
            fs,
            state_dir: None,
        }
    }

    pub fn with_state_dir(fs: Sysfs, state_dir: impl Into<PathBuf>) -> Self {
        AppModule {
            fs,
            state_dir: Some(state_dir.into()),
        }
    }

    pub fn fs(&self) -> &Sysfs {
        &self.fs
    }

    pub fn state_dir(&self) -> Option<&PathBuf> {
        self.state_dir.as_ref()
    }
}

impl Module for AppModule {
    fn id(&self) -> &'static str {
        "app"
    }

    /// `stat` only: `caps` runs on every call, so `probe()` must never fork.
    fn probe(&self) -> Caps {
        let has_pm = binary(&self.fs, PM_BINARIES).is_some();
        let has_cmd = binary(&self.fs, CMD_BINARIES).is_some();
        let has_packages_list = self.fs.exists(PACKAGES_LIST);
        if !has_packages_list && !has_pm && !has_cmd {
            return Caps::unsupported("neither /data/system/packages.list nor pm/cmd is available");
        }

        let mut features = Vec::new();
        if has_pm || has_cmd {
            features.push("list");
        }
        if binary(&self.fs, DUMPSYS_BINARIES).is_some() {
            features.push("detail");
        }
        if has_pm {
            features.push("disable");
            features.push("clear_data");
            features.push("uninstall");
            features.push("export_apk");
        }
        features.push("protection");
        Caps::supported(&features)
    }

    fn schema(&self) -> Schema {
        Schema {
            module: "app".to_string(),
            supported: self.probe().supported,
            items: Vec::new(),
        }
    }

    fn collect(&self, _keys: Option<&[String]>) -> Result<Value> {
        Ok(Value::Object(Map::new()))
    }

    fn apply(&self, _req: &Map<String, Value>) -> Result<ApplyResult> {
        Err(Error::unsupported(
            "the app module is verb-only and has no writable schema items",
        ))
    }

    fn in_snapshot(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests;
