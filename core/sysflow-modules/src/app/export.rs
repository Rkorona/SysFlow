//! APK export (`export-apk`) and frozen-list backup/restore (`export-list`, `apply-list`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use sysflow_core::error::{from_io, Error, Result};
use sysflow_core::event::NewSystemEvent;
use sysflow_core::sysfs::Sysfs;

use super::actions::{self, ActionCtx};
use super::inventory::{parse_disabled_lines, run_pkg_cmd};
use super::protection::is_package_name;
use super::CommandRunner;

const DEFAULT_EXPORT_ROOT: &str = "/sdcard/Download/SysFlow/apps";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrozenListFile {
    pub v: u32,
    pub created_ms: u64,
    #[serde(default)]
    pub packages: Vec<String>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// `sysflow app export-apk <package> [--dest <dir>]`.
pub fn export_apk(
    fs: &Sysfs,
    run: &CommandRunner<'_>,
    package: &str,
    dest_dir: Option<&Path>,
) -> Result<Value> {
    if !is_package_name(package) {
        return Err(Error::invalid_arg(format!(
            "invalid package name: {package:?}"
        )));
    }
    let started = Instant::now();
    let paths_out = run_pkg_cmd(fs, run, &["path", package])?;
    let src_paths: Vec<String> = paths_out
        .lines()
        .filter_map(|line| line.trim().strip_prefix("package:"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if src_paths.is_empty() {
        return Err(Error::invalid_arg(format!(
            "package not installed: {package}"
        )));
    }

    let dest = dest_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_EXPORT_ROOT).join(package));
    fs::create_dir_all(&dest).map_err(|e| from_io(&e, &dest.display().to_string()))?;

    let mut files = Vec::with_capacity(src_paths.len());
    for raw_src in &src_paths {
        let resolved_src = fs.resolve(raw_src);
        let name = Path::new(raw_src)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "base.apk".to_string());
        let dst_file = dest.join(&name);
        let bytes = fs::copy(&resolved_src, &dst_file)
            .map_err(|e| from_io(&e, &dst_file.display().to_string()))?;
        files.push(json!({ "name": name, "bytes": bytes }));
    }

    Ok(json!({
        "package": package,
        "dest": dest.display().to_string(),
        "files": files,
        "ms": started.elapsed().as_millis() as u64,
    }))
}

/// `sysflow app export-list [--dest <file>] [--user N]`.
pub fn export_list(
    fs: &Sysfs,
    run: &CommandRunner<'_>,
    dest_file: Option<&Path>,
    user: u32,
) -> Result<Value> {
    let user_str = user.to_string();
    let raw_disabled = run_pkg_cmd(fs, run, &["list", "packages", "-d", "--user", &user_str])?;
    let packages: Vec<String> = parse_disabled_lines(&raw_disabled).into_iter().collect();

    let dest = dest_file
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_EXPORT_ROOT).join("frozen.json"));
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| from_io(&e, &parent.display().to_string()))?;
    }

    let doc = FrozenListFile {
        v: 1,
        created_ms: now_ms(),
        packages: packages.clone(),
    };
    let text = serde_json::to_string_pretty(&doc)?;
    fs::write(&dest, text).map_err(|e| from_io(&e, &dest.display().to_string()))?;

    Ok(json!({
        "dest": dest.display().to_string(),
        "count": packages.len(),
        "packages": packages,
    }))
}

/// `sysflow app apply-list <file> --yes [--user N]`.
pub fn apply_list(
    ctx: &ActionCtx<'_>,
    safe_mode: bool,
    file: &Path,
    user: u32,
    yes: bool,
) -> Result<Value> {
    if safe_mode {
        return Err(Error::safe_mode(
            "app apply-list is blocked while safe mode is active",
        ));
    }
    if !yes {
        return Err(Error::invalid_arg("apply-list requires --yes"));
    }

    let text = fs::read_to_string(file).map_err(|e| from_io(&e, &file.display().to_string()))?;
    let list: FrozenListFile = serde_json::from_str(&text)?;
    if list.v != 1 {
        return Err(Error::invalid_arg(format!(
            "unsupported frozen list version: {}",
            list.v
        )));
    }

    let mut applied = Vec::new();
    let mut skipped = Vec::new();
    let mut failed = Vec::new();

    for pkg in &list.packages {
        match actions::set_disabled(ctx, pkg, user, true, false) {
            Ok(res) => {
                if res["before"] == json!(true) {
                    skipped.push(json!({ "package": pkg, "reason": "already disabled" }));
                } else {
                    applied.push(pkg.clone());
                }
            }
            Err(err) => {
                failed.push(json!({ "package": pkg, "reason": err.to_string() }));
            }
        }
    }

    if let Some(store) = ctx.events {
        let _ = store.emit(NewSystemEvent {
            module: "app".to_string(),
            category: "action".to_string(),
            event_type: "app_list_applied".to_string(),
            severity: "info".to_string(),
            title: "已批量应用冻结清单".to_string(),
            message: format!(
                "生效 {} 个，跳过 {} 个，失败 {} 个",
                applied.len(),
                skipped.len(),
                failed.len()
            ),
            metadata: json!({
                "applied": applied.len(),
                "skipped": skipped.len(),
                "failed": failed.len(),
            }),
            dedupe_key: None,
            dedupe_window_s: 0,
        });
    }

    Ok(json!({
        "applied": applied,
        "skipped": skipped,
        "failed": failed,
    }))
}
