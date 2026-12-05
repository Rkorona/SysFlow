//! Protection gates for the `app` module (§5.1).
//!
//! Priority order:
//! 1. `uid < 10000` -> `platform uid` (hard block)
//! 2. Fixed denylist (`android`, `systemui`, `phone`, `io.sysflow`, ...) -> `system critical package`
//! 3. User-protected list (`state/app.json`) -> `user protected` (`--force` does NOT bypass)
//! 4. Current default launcher -> `current launcher` (`--force` bypasses)
//! 5. Current default IME -> `current ime` (`--force` bypasses)
//! 6. `com.android.settings` -> `settings app` (`--force` bypasses)

use std::collections::BTreeSet;

use serde_json::{json, Value};

use sysflow_core::error::{Error, Result};
use sysflow_core::sysfs::Sysfs;

use super::{binary, CommandRunner, CMD_BINARIES, FIXED_DENYLIST, PM_BINARIES, SETTINGS_BINARIES};

const GATE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectionInfo {
    pub protected: bool,
    pub reason: Option<&'static str>,
    pub needs_force: bool,
    pub bypassable: bool,
}

impl ProtectionInfo {
    pub fn to_json(&self) -> Value {
        json!({
            "protected": self.protected,
            "reason": self.reason,
            "needs_force": self.needs_force,
        })
    }
}

/// Evaluate protection status for `package` (with optional `uid`).
pub fn evaluate(
    package: &str,
    uid: Option<u32>,
    user_protected: &BTreeSet<String>,
    launcher: Option<&str>,
    ime: Option<&str>,
) -> ProtectionInfo {
    if uid.is_some_and(|u| u < 10_000) {
        return ProtectionInfo {
            protected: true,
            reason: Some("platform uid"),
            needs_force: false,
            bypassable: false,
        };
    }
    if FIXED_DENYLIST.contains(&package) {
        return ProtectionInfo {
            protected: true,
            reason: Some("system critical package"),
            needs_force: false,
            bypassable: false,
        };
    }
    if user_protected.contains(package) {
        return ProtectionInfo {
            protected: true,
            reason: Some("user protected"),
            needs_force: false,
            bypassable: false,
        };
    }
    if launcher.is_some_and(|l| l == package) {
        return ProtectionInfo {
            protected: true,
            reason: Some("current launcher"),
            needs_force: true,
            bypassable: true,
        };
    }
    if ime.is_some_and(|i| i == package) {
        return ProtectionInfo {
            protected: true,
            reason: Some("current ime"),
            needs_force: true,
            bypassable: true,
        };
    }
    if package == "com.android.settings" {
        return ProtectionInfo {
            protected: true,
            reason: Some("settings app"),
            needs_force: true,
            bypassable: true,
        };
    }
    ProtectionInfo {
        protected: false,
        reason: None,
        needs_force: false,
        bypassable: true,
    }
}

/// Enforce the protection gate before a mutating action.
pub fn enforce(info: &ProtectionInfo, package: &str, force: bool) -> Result<()> {
    if !info.protected {
        return Ok(());
    }
    if info.bypassable && force {
        return Ok(());
    }
    let reason = info.reason.unwrap_or("protected");
    Err(Error::invalid_arg(format!(
        "refusing to modify {package}: {reason}"
    )))
}

/// Validate a package name (prevents shell/arg injection).
pub fn is_package_name(package: &str) -> bool {
    if package.is_empty() || package.len() > 200 {
        return false;
    }
    let mut segments = 0;
    for segment in package.split('.') {
        if segment.is_empty() || segment.len() > 100 {
            return false;
        }
        if !segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return false;
        }
        segments += 1;
    }
    segments >= 2
}

/// Resolve current default launcher package (`HOME` intent).
pub fn resolve_launcher(fs: &Sysfs, run: &CommandRunner<'_>) -> Option<String> {
    let args = &[
        "package",
        "resolve-activity",
        "--brief",
        "-a",
        "android.intent.action.MAIN",
        "-c",
        "android.intent.category.HOME",
    ];
    let out = if let Some(cmd) = binary(fs, CMD_BINARIES) {
        run(&fs.resolve(cmd).to_string_lossy(), args, GATE_TIMEOUT).ok()
    } else if let Some(pm) = binary(fs, PM_BINARIES) {
        run(&fs.resolve(pm).to_string_lossy(), &args[1..], GATE_TIMEOUT).ok()
    } else {
        None
    }?;
    let last = out.lines().last()?.trim();
    let pkg = last.split('/').next()?;
    is_package_name(pkg).then(|| pkg.to_string())
}

/// Resolve current default input method package.
pub fn resolve_ime(fs: &Sysfs, run: &CommandRunner<'_>) -> Option<String> {
    let settings = binary(fs, SETTINGS_BINARIES)?;
    let out = run(
        &fs.resolve(settings).to_string_lossy(),
        &["get", "secure", "default_input_method"],
        GATE_TIMEOUT,
    )
    .ok()?;
    let trimmed = out.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return None;
    }
    let pkg = trimmed.split('/').next()?;
    is_package_name(pkg).then(|| pkg.to_string())
}
