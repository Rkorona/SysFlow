//! `app list` — package inventory with 60 s caching, filtering, search and sorting.
//!
//! Primary source: `cmd package list packages -f -U --user N` (22 ms on the reference device),
//! `cmd package list packages -d` (18 ms), `/data/system/packages.list` (for `versionCode` and
//! `installer`), and `stat` on each APK path for `apk_kb`. See `docs/app-manager-module-plan.md` §4.2.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use sysflow_core::cache;
use sysflow_core::error::{Error, Result};
use sysflow_core::sysfs::Sysfs;

use super::state::{self, CachedPackage};
use super::{binary, CommandRunner, CMD_BINARIES, PACKAGES_LIST, PM_BINARIES};

pub const DEFAULT_LIMIT: usize = 200;
pub const MAX_LIMIT: usize = 500;
const LIST_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    User,
    System,
    Disabled,
}

impl Filter {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "all" => Ok(Filter::All),
            "user" => Ok(Filter::User),
            "system" => Ok(Filter::System),
            "disabled" => Ok(Filter::Disabled),
            other => Err(Error::invalid_arg(format!(
                "invalid --filter {other:?} (expected all|user|system|disabled)"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    Name,
    Size,
    Updated,
    Autostart,
}

impl SortBy {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "name" => Ok(SortBy::Name),
            "size" => Ok(SortBy::Size),
            "updated" => Ok(SortBy::Updated),
            "autostart" => Ok(SortBy::Autostart),
            other => Err(Error::invalid_arg(format!(
                "invalid --sort {other:?} (expected name|size|updated|autostart)"
            ))),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ListOptions<'a> {
    pub query: Option<&'a str>,
    pub sort: SortBy,
    pub filter: Filter,
    pub user: u32,
    pub limit: usize,
    pub refresh: bool,
}

impl Default for ListOptions<'_> {
    fn default() -> Self {
        ListOptions {
            query: None,
            sort: SortBy::Name,
            filter: Filter::All,
            user: 0,
            limit: DEFAULT_LIMIT,
            refresh: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PackagesListMeta {
    pub uid: u32,
    pub data_dir: Option<String>,
    pub version_code: Option<u64>,
    pub installer: Option<String>,
}

/// Parse `/data/system/packages.list` into `package -> metadata`.
pub fn read_packages_list_meta(fs: &Sysfs) -> BTreeMap<String, PackagesListMeta> {
    let mut out = BTreeMap::new();
    let Ok(text) = fs.read_lossy(PACKAGES_LIST) else {
        return out;
    };
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 4 {
            continue;
        }
        let Ok(uid) = cols[1].parse::<u32>() else {
            continue;
        };
        let data_dir = (!cols[3].is_empty() && cols[3] != "null").then(|| cols[3].to_string());
        let version_code = cols.get(7).and_then(|v| v.parse::<u64>().ok());
        let installer = cols
            .get(9)
            .copied()
            .filter(|s| !s.is_empty() && *s != "null")
            .map(str::to_string);
        out.insert(
            cols[0].to_string(),
            PackagesListMeta {
                uid,
                data_dir,
                version_code,
                installer,
            },
        );
    }
    out
}

/// Parse `cmd package list packages -f -U --user N` lines:
/// `package:/data/app/~~.../base.apk=com.tencent.mm uid:10367`
pub fn parse_package_list_lines(text: &str) -> Vec<(String, String, Option<u32>)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("package:") else {
            continue;
        };
        let (path_and_pkg, uid) = match rest.rsplit_once(" uid:") {
            Some((left, uid_str)) => (left, uid_str.trim().parse::<u32>().ok()),
            None => (rest, None),
        };
        let Some((apk_path, pkg)) = path_and_pkg.rsplit_once('=') else {
            continue;
        };
        if pkg.is_empty() {
            continue;
        }
        out.push((pkg.to_string(), apk_path.to_string(), uid));
    }
    out
}

/// Parse `cmd package list packages -d` lines: `package:com.example.app`.
pub fn parse_disabled_lines(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("package:"))
        .map(str::trim)
        .filter(|pkg| !pkg.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn is_system_apk_path(path: &str) -> bool {
    path.starts_with("/system/")
        || path.starts_with("/system_ext/")
        || path.starts_with("/vendor/")
        || path.starts_with("/product/")
        || path.starts_with("/apex/")
}

pub fn run_with(
    fs: &Sysfs,
    state_dir: Option<&Path>,
    run: &CommandRunner<'_>,
    opts: &ListOptions<'_>,
) -> Result<Value> {
    let started = Instant::now();
    if opts.refresh {
        let _ = super::autostart::poll_and_record(fs, state_dir, None, run);
    }
    let mut app_state = state::load(state_dir);

    let (inventory, cached, fetch_ms) = if !opts.refresh && app_state.is_inventory_fresh(opts.user)
    {
        (app_state.inventory.clone(), true, 0)
    } else {
        let (fresh, disabled, ms) = fetch_inventory(fs, run, opts.user)?;
        app_state.v = 1;
        app_state.ts = cache::now_secs();
        app_state.inventory = fresh.clone();
        app_state.disabled = disabled;
        app_state.list_ms = ms;
        state::save(state_dir, &app_state);
        (fresh, false, ms)
    };

    let query_lower = opts
        .query
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(str::to_lowercase);
    let mut filtered: Vec<CachedPackage> = inventory
        .into_iter()
        .filter(|pkg| match opts.filter {
            Filter::All => true,
            Filter::User => !pkg.system,
            Filter::System => pkg.system,
            Filter::Disabled => pkg.disabled,
        })
        .filter(|pkg| {
            query_lower
                .as_ref()
                .is_none_or(|q| pkg.package.to_lowercase().contains(q))
        })
        .collect();

    let autostart_map = &app_state.autostart.packages;
    match opts.sort {
        SortBy::Name => filtered.sort_by(|a, b| a.package.cmp(&b.package)),
        SortBy::Size => filtered.sort_by(|a, b| {
            b.apk_kb
                .unwrap_or(0)
                .cmp(&a.apk_kb.unwrap_or(0))
                .then_with(|| a.package.cmp(&b.package))
        }),
        SortBy::Updated => filtered.sort_by(|a, b| {
            b.version_code
                .unwrap_or(0)
                .cmp(&a.version_code.unwrap_or(0))
                .then_with(|| a.package.cmp(&b.package))
        }),
        SortBy::Autostart => filtered.sort_by(|a, b| {
            let sa = autostart_map.get(&a.package);
            let sb = autostart_map.get(&b.package);
            let ca = sa.map_or(0, |s| s.count);
            let cb = sb.map_or(0, |s| s.count);
            let ta = sa.map_or(0, |s| s.total_count);
            let tb = sb.map_or(0, |s| s.total_count);
            let la = sa.map_or(0, |s| s.last_ts_ms);
            let lb = sb.map_or(0, |s| s.last_ts_ms);
            cb.cmp(&ca)
                .then_with(|| tb.cmp(&ta))
                .then_with(|| lb.cmp(&la))
                .then_with(|| a.package.cmp(&b.package))
        }),
    }

    let limit = opts.limit.clamp(1, MAX_LIMIT);
    let truncated = filtered.len() > limit;
    if truncated {
        filtered.truncate(limit);
    }

    let packages: Vec<Value> = filtered
        .iter()
        .map(|pkg| {
            let auto = autostart_map.get(&pkg.package);
            json!({
                "package": pkg.package,
                "uid": pkg.uid,
                "user": pkg.user,
                "version_code": pkg.version_code,
                "apk_path": pkg.apk_path,
                "apk_kb": pkg.apk_kb,
                "system": pkg.system,
                "disabled": pkg.disabled,
                "installer": pkg.installer,
                "autostart_count": auto.map_or(0, |s| s.count),
                "autostart_total": auto.map_or(0, |s| s.total_count),
                "autostart_last_ts_ms": auto.and_then(|s| (s.last_ts_ms > 0).then_some(s.last_ts_ms)),
                "autostart_top_type": auto.and_then(|s| s.top_type()),
            })
        })
        .collect();

    let elapsed_ms = if cached {
        started.elapsed().as_millis() as u64
    } else {
        fetch_ms.max(started.elapsed().as_millis() as u64)
    };

    Ok(json!({
        "available": true,
        "elapsed_ms": elapsed_ms,
        "cached": cached,
        "count": packages.len(),
        "truncated": truncated,
        "packages": packages,
    }))
}

fn fetch_inventory(
    fs: &Sysfs,
    run: &CommandRunner<'_>,
    user: u32,
) -> Result<(Vec<CachedPackage>, BTreeSet<String>, u64)> {
    let started = Instant::now();
    let user_str = user.to_string();

    let raw_list = run_pkg_cmd(
        fs,
        run,
        &["list", "packages", "-f", "-U", "--user", &user_str],
    )?;
    let raw_disabled =
        run_pkg_cmd(fs, run, &["list", "packages", "-d", "--user", &user_str]).unwrap_or_default();

    let disabled = parse_disabled_lines(&raw_disabled);
    let meta_map = read_packages_list_meta(fs);

    let mut out = Vec::new();
    for (pkg, apk_path, parsed_uid) in parse_package_list_lines(&raw_list) {
        let meta = meta_map.get(&pkg);
        let uid = parsed_uid.or_else(|| meta.map(|m| m.uid)).unwrap_or(0);
        let apk_kb = std::fs::metadata(fs.resolve(&apk_path))
            .ok()
            .map(|m| m.len() / 1024);
        out.push(CachedPackage {
            system: is_system_apk_path(&apk_path),
            disabled: disabled.contains(&pkg),
            version_code: meta.and_then(|m| m.version_code),
            installer: meta.and_then(|m| m.installer.clone()),
            package: pkg,
            uid,
            user,
            apk_path,
            apk_kb,
        });
    }

    Ok((out, disabled, started.elapsed().as_millis() as u64))
}

pub(crate) fn run_pkg_cmd(fs: &Sysfs, run: &CommandRunner<'_>, pm_args: &[&str]) -> Result<String> {
    if let Some(cmd) = binary(fs, CMD_BINARIES) {
        let mut args = Vec::with_capacity(pm_args.len() + 1);
        args.push("package");
        args.extend_from_slice(pm_args);
        if let Ok(out) = run(&fs.resolve(cmd).to_string_lossy(), &args, LIST_TIMEOUT) {
            return Ok(out);
        }
    }
    if let Some(pm) = binary(fs, PM_BINARIES) {
        return run(&fs.resolve(pm).to_string_lossy(), pm_args, LIST_TIMEOUT);
    }
    Err(Error::unsupported("neither cmd nor pm is available"))
}
