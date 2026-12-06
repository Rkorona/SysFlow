//! `app get <package>` and `app permissions <package>` — detailed package inspection.
//!
//! Reads `pm path <pkg>`, `dumpsys package <pkg>` (204 ms on the reference device),
//! `/data/system/packages.list` (`dataDir` -> `du -s`), and evaluates protection gates (§5.1).

use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};

use sysflow_core::error::{Error, Result};
use sysflow_core::sysfs::Sysfs;

use super::inventory::{read_packages_list_meta, run_pkg_cmd};
use super::protection::{self, is_package_name};
use super::state;
use super::{binary, CommandRunner, DUMPSYS_BINARIES, DU_BINARIES};

const DUMPSYS_TIMEOUT: Duration = Duration::from_secs(6);
const DU_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Default)]
pub struct ParsedDump {
    pub version: Option<String>,
    pub version_code: Option<u64>,
    pub target_sdk: Option<u32>,
    pub min_sdk: Option<u32>,
    pub installer: Option<String>,
    pub first_install: Option<String>,
    pub last_update: Option<String>,
    pub system: bool,
    pub debuggable: bool,
    pub installed: Option<bool>,
    pub hidden: bool,
    pub suspended: bool,
    pub stopped: bool,
    pub disabled: bool,
    pub requested_permissions: Vec<String>,
    pub granted_runtime: Vec<String>,
    pub denied_runtime: Vec<String>,
}

/// Parse `dumpsys package <pkg>` output for the target `user`.
pub fn parse_dumpsys(text: &str, user: u32) -> ParsedDump {
    let mut out = ParsedDump::default();
    let user_prefix = format!("User {user}:");
    let mut section: Option<&str> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        if line == "requested permissions:" {
            section = Some("requested");
            continue;
        }
        if line == "runtime permissions:" {
            section = Some("runtime");
            continue;
        }
        if line.ends_with(':') && !line.starts_with("android.") {
            section = None;
        }

        match section {
            Some("requested") => {
                if let Some(perm) = line.split(':').next() {
                    let perm = perm.trim();
                    if perm.contains('.') {
                        out.requested_permissions.push(perm.to_string());
                    }
                }
                continue;
            }
            Some("runtime") => {
                if let Some((perm, rest)) = line.split_once(':') {
                    let perm = perm.trim().to_string();
                    if rest.contains("granted=true") {
                        out.granted_runtime.push(perm);
                    } else if rest.contains("granted=false") {
                        out.denied_runtime.push(perm);
                    }
                }
                continue;
            }
            _ => {}
        }

        if line.starts_with("versionCode=") {
            out.version_code = after_u64(line, "versionCode=");
            out.min_sdk = after_u64(line, "minSdk=").map(|v| v as u32);
            out.target_sdk = after_u64(line, "targetSdk=").map(|v| v as u32);
        } else if let Some(v) = line.strip_prefix("versionName=") {
            let v = v.trim();
            if !v.is_empty() && v != "null" {
                out.version = Some(v.to_string());
            }
        } else if let Some(v) = line.strip_prefix("installerPackageName=") {
            let v = v.trim();
            if !v.is_empty() && v != "null" {
                out.installer = Some(v.to_string());
            }
        } else if let Some(v) = line.strip_prefix("firstInstallTime=") {
            out.first_install = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("lastUpdateTime=") {
            out.last_update = Some(v.trim().to_string());
        } else if line.starts_with("pkgFlags=") {
            out.system = line.contains("SYSTEM");
            out.debuggable = line.contains("DEBUGGABLE");
        } else if line.starts_with(&user_prefix) {
            if let Some(v) = after_token(line, "installed=") {
                out.installed = Some(v == "true");
            }
            if let Some(v) = after_token(line, "hidden=") {
                out.hidden = v == "true";
            }
            if let Some(v) = after_token(line, "suspended=") {
                out.suspended = v == "true";
            }
            if let Some(v) = after_token(line, "stopped=") {
                out.stopped = v == "true";
            }
            if let Some(v) = after_token(line, "enabled=") {
                // In PackageManager, 0 = DEFAULT, 1 = ENABLED; >= 2 = DISABLED / DISABLED_USER.
                if let Ok(code) = v.parse::<u32>() {
                    out.disabled = code >= 2;
                }
            }
        }
    }

    out
}

pub fn get_with(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    run: &CommandRunner<'_>,
    package: &str,
    user: u32,
) -> Result<Value> {
    if !is_package_name(package) {
        return Err(Error::invalid_arg(format!(
            "invalid package name: {package:?}"
        )));
    }

    let user_str = user.to_string();
    let paths_out = run_pkg_cmd(fs, run, &["path", "--user", &user_str, package])
        .or_else(|_| run_pkg_cmd(fs, run, &["path", package]))
        .unwrap_or_default();
    let apk_paths: Vec<String> = paths_out
        .lines()
        .filter_map(|line| line.trim().strip_prefix("package:"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();

    let meta_map = read_packages_list_meta(fs);
    let meta = meta_map.get(package);
    if apk_paths.is_empty() && meta.is_none() {
        return Err(Error::invalid_arg(format!(
            "package not installed: {package}"
        )));
    }

    let dump_text = binary(fs, DUMPSYS_BINARIES)
        .and_then(|bin| {
            run(
                &fs.resolve(bin).to_string_lossy(),
                &["package", package],
                DUMPSYS_TIMEOUT,
            )
            .ok()
        })
        .unwrap_or_default();
    let dump = parse_dumpsys(&dump_text, user);
    if dump.installed == Some(false) && apk_paths.is_empty() {
        return Err(Error::invalid_arg(format!(
            "package not installed for user {user}: {package}"
        )));
    }

    let apk_path = apk_paths.first().cloned();
    let splits: Vec<String> = apk_paths
        .iter()
        .skip(1)
        .filter_map(|p| {
            Path::new(p)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .collect();

    let apk_kb: Option<u64> = if apk_paths.is_empty() {
        None
    } else {
        let total: u64 = apk_paths
            .iter()
            .filter_map(|p| std::fs::metadata(fs.resolve(p)).ok().map(|m| m.len()))
            .sum();
        Some(total / 1024)
    };

    let data_dir = meta.and_then(|m| m.data_dir.as_deref());
    let data_kb = data_dir.and_then(|dir| measure_du_kb(fs, dir, run));
    let uid = meta.map(|m| m.uid);

    let app_state = state::load(state_dir);
    let roles = protection::resolve_roles(fs, run);
    let prot = protection::evaluate_roles(package, uid, &app_state.protected, &roles);
    let autostart = app_state
        .autostart
        .packages
        .get(package)
        .map(super::autostart::stats_to_json)
        .unwrap_or_else(|| {
            json!({
                "count": 0,
                "total_count": 0,
                "last_ts_ms": null,
                "top_type": null,
                "by_type": {},
                "last_component": null,
            })
        });

    Ok(json!({
        "package": package,
        "uid": uid,
        "user": user,
        "version": dump.version,
        "version_code": dump.version_code.or_else(|| meta.and_then(|m| m.version_code)),
        "target_sdk": dump.target_sdk,
        "min_sdk": dump.min_sdk,
        "installer": dump.installer.or_else(|| meta.and_then(|m| m.installer.clone())),
        "first_install": dump.first_install,
        "last_update": dump.last_update,
        "apk_path": apk_path,
        "splits": splits,
        "data_dir": data_dir,
        "apk_kb": apk_kb,
        "data_kb": data_kb,
        "system": dump.system,
        "disabled": dump.disabled,
        "hidden": dump.hidden,
        "suspended": dump.suspended,
        "stopped": dump.stopped,
        "debuggable": dump.debuggable,
        "protection": prot.to_json(),
        "autostart": autostart,
        "permissions": {
            "granted": dump.granted_runtime,
            "denied": dump.denied_runtime,
            "requested": dump.requested_permissions,
        }
    }))
}

pub fn permissions_with(fs: &Sysfs, run: &CommandRunner<'_>, package: &str) -> Result<Value> {
    if !is_package_name(package) {
        return Err(Error::invalid_arg(format!(
            "invalid package name: {package:?}"
        )));
    }
    let dumpsys = binary(fs, DUMPSYS_BINARIES)
        .ok_or_else(|| Error::unsupported("dumpsys binary not found"))?;
    let text = run(
        &fs.resolve(dumpsys).to_string_lossy(),
        &["package", package],
        DUMPSYS_TIMEOUT,
    )?;
    let dump = parse_dumpsys(&text, 0);

    let mut list = Vec::new();
    for perm in &dump.granted_runtime {
        list.push(json!({ "name": perm, "granted": true, "runtime": true }));
    }
    for perm in &dump.denied_runtime {
        list.push(json!({ "name": perm, "granted": false, "runtime": true }));
    }
    for perm in &dump.requested_permissions {
        if !dump.granted_runtime.contains(perm) && !dump.denied_runtime.contains(perm) {
            list.push(json!({ "name": perm, "granted": true, "runtime": false }));
        }
    }

    Ok(json!({
        "package": package,
        "permissions": list,
    }))
}

pub fn measure_du_kb(fs: &Sysfs, dir: &str, run: &CommandRunner<'_>) -> Option<u64> {
    let bin = binary(fs, DU_BINARIES)?;
    let args: Vec<&str> = if bin.ends_with("toybox") {
        vec!["du", "-s", dir]
    } else {
        vec!["-s", dir]
    };
    let out = run(&fs.resolve(bin).to_string_lossy(), &args, DU_TIMEOUT).ok()?;
    out.split_whitespace().next()?.parse::<u64>().ok()
}

fn after_token<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let idx = line.find(key)?;
    let rest = &line[idx + key.len()..];
    Some(rest.split_whitespace().next().unwrap_or(rest))
}

fn after_u64(line: &str, key: &str) -> Option<u64> {
    after_token(line, key)?.parse::<u64>().ok()
}
