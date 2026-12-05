//! `sysflow app probe` — Step 1 hardware/ROM capability probe for the `app` module.
//!
//! Measures `pm` / `cmd package` / `dumpsys package` / `du` / `packages.list` shapes and timings
//! on the target device without mutating any package state. See `docs/app-manager-module-plan.md`
//! §3.1 and §4.2.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use sysflow_core::sysfs::Sysfs;

use super::{
    binary, CommandRunner, CMD_BINARIES, DUMPSYS_BINARIES, DU_BINARIES, FIXED_DENYLIST,
    PACKAGES_LIST, PM_BINARIES, SETTINGS_BINARIES,
};

const PROBE_TIMEOUT: Duration = Duration::from_secs(6);
const SAMPLE_PKG: &str = "com.android.settings";
const EXCERPT_LINES: usize = 25;

pub fn run_with(fs: &Sysfs, run: &CommandRunner<'_>) -> Value {
    let pm = binary(fs, PM_BINARIES);
    let cmd = binary(fs, CMD_BINARIES);
    let dumpsys = binary(fs, DUMPSYS_BINARIES);
    let settings = binary(fs, SETTINGS_BINARIES);
    let du = binary(fs, DU_BINARIES);

    let mut notes = Vec::new();

    let (packages_list_path, packages_list_lines, packages_list_sample, sample_data_dir) =
        match fs.read_lossy(PACKAGES_LIST) {
            Ok(text) => {
                let lines: Vec<&str> = text.lines().collect();
                let sample: Vec<String> = lines.iter().take(5).map(|s| s.to_string()).collect();
                let data_dir = lines
                    .iter()
                    .find_map(|line| {
                        let cols: Vec<&str> = line.split_whitespace().collect();
                        if cols.first().copied() == Some(SAMPLE_PKG) {
                            cols.get(3).map(|s| (*s).to_string())
                        } else {
                            None
                        }
                    })
                    .or_else(|| {
                        lines
                            .first()
                            .and_then(|line| line.split_whitespace().nth(3).map(str::to_string))
                    });
                (Some(PACKAGES_LIST), Some(lines.len()), sample, data_dir)
            }
            Err(err) => {
                notes.push(format!("{PACKAGES_LIST}: {err}"));
                (None, None, Vec::new(), None)
            }
        };

    // 1. Package list (`cmd package list packages -f -U --user 0`, fallback `pm list packages -f -U`)
    let (list_ms, list_sample, list_count, list_source) = probe_list(fs, cmd, pm, run, &mut notes);

    // 2. Disabled packages (`cmd package list packages -d`, fallback `pm list packages -d`)
    let (disabled_ms, disabled_sample) = probe_disabled(fs, cmd, pm, run, &mut notes);

    // 3. Detail (`dumpsys package com.android.settings`)
    let (detail_ms, detail_sample) = probe_detail(fs, dumpsys, run, &mut notes);

    // 4. `pm path com.android.settings`
    let (path_ms, path_sample) = probe_pm_path(fs, pm, cmd, run, &mut notes);

    // 5. `du -s <dataDir>`
    let (du_ms, du_sample) = probe_du(fs, du, sample_data_dir.as_deref(), run, &mut notes);

    // 6. Default launcher & IME (dynamic protection gates)
    let launcher = probe_launcher(fs, cmd, pm, run, &mut notes);
    let ime = probe_ime(fs, settings, run, &mut notes);

    // 7. Subcommand support via `pm help` / `cmd package help`
    let help_text = read_pm_help(fs, cmd, pm, run);
    let supports = json!({
        "hide": help_text.as_deref().is_some_and(|t| t.contains("hide")),
        "suspend": help_text.as_deref().is_some_and(|t| t.contains("suspend")),
        "uninstall_user": help_text.as_deref().is_some_and(|t| t.contains("uninstall")),
        "install_existing": help_text.as_deref().is_some_and(|t| t.contains("install-existing")),
    });

    json!({
        "pm": pm,
        "cmd": cmd,
        "dumpsys": dumpsys,
        "du": du,
        "packages_list": packages_list_path,
        "packages_list_lines": packages_list_lines,
        "packages_list_sample": packages_list_sample,
        "list_source": list_source,
        "list_ms": list_ms,
        "list_count": list_count,
        "list_sample": list_sample,
        "disabled_ms": disabled_ms,
        "disabled_sample": disabled_sample,
        "detail_ms": detail_ms,
        "detail_sample": detail_sample,
        "path_ms": path_ms,
        "path_sample": path_sample,
        "du_ms": du_ms,
        "du_target": sample_data_dir,
        "du_sample": du_sample,
        "launcher": launcher,
        "ime": ime,
        "supports": supports,
        "denylist": FIXED_DENYLIST,
        "notes": notes,
    })
}

fn exec(
    fs: &Sysfs,
    bin: &str,
    args: &[&str],
    run: &CommandRunner<'_>,
) -> std::result::Result<(u64, String), String> {
    let exe = fs.resolve(bin).to_string_lossy().into_owned();
    let started = Instant::now();
    match run(&exe, args, PROBE_TIMEOUT) {
        Ok(out) => Ok((started.elapsed().as_millis() as u64, out)),
        Err(err) => Err(err.to_string()),
    }
}

fn probe_list(
    fs: &Sysfs,
    cmd: Option<&str>,
    pm: Option<&str>,
    run: &CommandRunner<'_>,
    notes: &mut Vec<String>,
) -> (
    Option<u64>,
    Vec<String>,
    Option<usize>,
    Option<&'static str>,
) {
    if let Some(c) = cmd {
        match exec(
            fs,
            c,
            &["package", "list", "packages", "-f", "-U", "--user", "0"],
            run,
        ) {
            Ok((ms, out)) => {
                let lines: Vec<&str> = out.lines().filter(|l| !l.trim().is_empty()).collect();
                let sample = lines.iter().take(5).map(|s| (*s).to_string()).collect();
                return (Some(ms), sample, Some(lines.len()), Some("cmd package"));
            }
            Err(err) => notes.push(format!("cmd package list: {err}")),
        }
    }
    if let Some(p) = pm {
        match exec(fs, p, &["list", "packages", "-f", "-U", "--user", "0"], run) {
            Ok((ms, out)) => {
                let lines: Vec<&str> = out.lines().filter(|l| !l.trim().is_empty()).collect();
                let sample = lines.iter().take(5).map(|s| (*s).to_string()).collect();
                return (Some(ms), sample, Some(lines.len()), Some("pm"));
            }
            Err(err) => notes.push(format!("pm list: {err}")),
        }
    }
    (None, Vec::new(), None, None)
}

fn probe_disabled(
    fs: &Sysfs,
    cmd: Option<&str>,
    pm: Option<&str>,
    run: &CommandRunner<'_>,
    notes: &mut Vec<String>,
) -> (Option<u64>, Vec<String>) {
    if let Some(c) = cmd {
        match exec(fs, c, &["package", "list", "packages", "-d"], run) {
            Ok((ms, out)) => {
                let sample = out
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .take(10)
                    .map(str::to_string)
                    .collect();
                return (Some(ms), sample);
            }
            Err(err) => notes.push(format!("cmd package list -d: {err}")),
        }
    }
    if let Some(p) = pm {
        match exec(fs, p, &["list", "packages", "-d"], run) {
            Ok((ms, out)) => {
                let sample = out
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .take(10)
                    .map(str::to_string)
                    .collect();
                return (Some(ms), sample);
            }
            Err(err) => notes.push(format!("pm list -d: {err}")),
        }
    }
    (None, Vec::new())
}

fn probe_detail(
    fs: &Sysfs,
    dumpsys: Option<&str>,
    run: &CommandRunner<'_>,
    notes: &mut Vec<String>,
) -> (Option<u64>, Vec<String>) {
    let Some(d) = dumpsys else {
        return (None, Vec::new());
    };
    match exec(fs, d, &["package", SAMPLE_PKG], run) {
        Ok((ms, out)) => {
            let sample = out
                .lines()
                .filter(|line| {
                    let t = line.trim();
                    t.starts_with("versionCode=")
                        || t.starts_with("versionName=")
                        || t.starts_with("targetSdk=")
                        || t.starts_with("minSdk=")
                        || t.starts_with("installerPackageName=")
                        || t.starts_with("firstInstallTime=")
                        || t.starts_with("lastUpdateTime=")
                        || t.starts_with("pkgFlags=")
                        || t.starts_with("User 0:")
                })
                .take(EXCERPT_LINES)
                .map(|s| s.trim().to_string())
                .collect();
            (Some(ms), sample)
        }
        Err(err) => {
            notes.push(format!("dumpsys package: {err}"));
            (None, Vec::new())
        }
    }
}

fn probe_pm_path(
    fs: &Sysfs,
    pm: Option<&str>,
    cmd: Option<&str>,
    run: &CommandRunner<'_>,
    notes: &mut Vec<String>,
) -> (Option<u64>, Vec<String>) {
    if let Some(p) = pm {
        match exec(fs, p, &["path", SAMPLE_PKG], run) {
            Ok((ms, out)) => {
                return (Some(ms), out.lines().map(str::to_string).collect());
            }
            Err(err) => notes.push(format!("pm path: {err}")),
        }
    }
    if let Some(c) = cmd {
        match exec(fs, c, &["package", "path", SAMPLE_PKG], run) {
            Ok((ms, out)) => {
                return (Some(ms), out.lines().map(str::to_string).collect());
            }
            Err(err) => notes.push(format!("cmd package path: {err}")),
        }
    }
    (None, Vec::new())
}

fn probe_du(
    fs: &Sysfs,
    du: Option<&str>,
    target: Option<&str>,
    run: &CommandRunner<'_>,
    notes: &mut Vec<String>,
) -> (Option<u64>, Option<String>) {
    let (Some(bin), Some(dir)) = (du, target) else {
        return (None, None);
    };
    let args: Vec<&str> = if bin.ends_with("toybox") {
        vec!["du", "-s", dir]
    } else {
        vec!["-s", dir]
    };
    match exec(fs, bin, &args, run) {
        Ok((ms, out)) => (Some(ms), out.lines().next().map(str::to_string)),
        Err(err) => {
            notes.push(format!("du -s: {err}"));
            (None, None)
        }
    }
}

fn probe_launcher(
    fs: &Sysfs,
    cmd: Option<&str>,
    pm: Option<&str>,
    run: &CommandRunner<'_>,
    notes: &mut Vec<String>,
) -> Option<String> {
    let args = &[
        "package",
        "resolve-activity",
        "--brief",
        "-a",
        "android.intent.action.MAIN",
        "-c",
        "android.intent.category.HOME",
    ];
    if let Some(c) = cmd {
        match exec(fs, c, args, run) {
            Ok((_, out)) => return out.lines().last().map(|s| s.trim().to_string()),
            Err(err) => notes.push(format!("resolve-activity HOME: {err}")),
        }
    }
    if let Some(p) = pm {
        if let Ok((_, out)) = exec(fs, p, &args[1..], run) {
            return out.lines().last().map(|s| s.trim().to_string());
        }
    }
    None
}

fn probe_ime(
    fs: &Sysfs,
    settings: Option<&str>,
    run: &CommandRunner<'_>,
    notes: &mut Vec<String>,
) -> Option<String> {
    let s = settings?;
    match exec(fs, s, &["get", "secure", "default_input_method"], run) {
        Ok((_, out)) => {
            let trimmed = out.trim();
            (!trimmed.is_empty() && trimmed != "null").then(|| trimmed.to_string())
        }
        Err(err) => {
            notes.push(format!("default_input_method: {err}"));
            None
        }
    }
}

fn read_pm_help(
    fs: &Sysfs,
    cmd: Option<&str>,
    pm: Option<&str>,
    run: &CommandRunner<'_>,
) -> Option<String> {
    if let Some(c) = cmd {
        if let Ok((_, out)) = exec(fs, c, &["package", "help"], run) {
            if !out.is_empty() {
                return Some(out);
            }
        }
    }
    if let Some(p) = pm {
        if let Ok((_, out)) = exec(fs, p, &["help"], run) {
            if !out.is_empty() {
                return Some(out);
            }
        }
    }
    None
}
