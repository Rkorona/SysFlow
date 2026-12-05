//! Mutating package actions (`disable`, `enable`, `hide`, `unhide`, `clear-data`, `uninstall`,
//! `install-existing`) with protection-gate enforcement, post-write verification, cache
//! invalidation and `app_action` event emission (§4.2, §5, §6.1).

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use sysflow_core::error::{Error, Result};
use sysflow_core::event::{EventStore, NewSystemEvent};
use sysflow_core::sysfs::Sysfs;

use super::detail::{self, measure_du_kb};
use super::inventory::{parse_disabled_lines, read_packages_list_meta, run_pkg_cmd};
use super::protection::{self, is_package_name};
use super::state;
use super::{binary, CommandRunner, DUMPSYS_BINARIES};

const ACTION_TIMEOUT: Duration = Duration::from_secs(15);
const EVENT_DEDUPE_WINDOW_S: u64 = 5;

/// Shared execution context for mutating `app` actions.
pub struct ActionCtx<'a> {
    pub fs: &'a Sysfs,
    pub state_dir: Option<&'a Path>,
    pub events: Option<&'a EventStore>,
    pub run: &'a CommandRunner<'a>,
}

fn emit_action_event(
    events: Option<&EventStore>,
    op: &str,
    package: &str,
    severity: &str,
    title: &str,
    message: &str,
    metadata: Value,
) {
    let Some(store) = events else {
        return;
    };
    let _ = store.emit(NewSystemEvent {
        module: "app".to_string(),
        category: "action".to_string(),
        event_type: "app_action".to_string(),
        severity: severity.to_string(),
        title: title.to_string(),
        message: message.to_string(),
        metadata,
        dedupe_key: Some(format!("app.{op}.{package}")),
        dedupe_window_s: EVENT_DEDUPE_WINDOW_S,
    });
}

fn check_installed_and_protection(
    ctx: &ActionCtx<'_>,
    package: &str,
    user: u32,
    force: bool,
) -> Result<Option<String>> {
    if !is_package_name(package) {
        return Err(Error::invalid_arg(format!(
            "invalid package name: {package:?}"
        )));
    }
    let meta_map = read_packages_list_meta(ctx.fs);
    let meta = meta_map.get(package);
    let user_str = user.to_string();
    let has_path = run_pkg_cmd(ctx.fs, ctx.run, &["path", "--user", &user_str, package])
        .map(|s| s.lines().any(|l| l.trim().starts_with("package:")))
        .unwrap_or(false);
    if meta.is_none() && !has_path {
        return Err(Error::invalid_arg(format!(
            "package not installed: {package}"
        )));
    }

    let app_state = state::load(ctx.state_dir);
    let launcher = protection::resolve_launcher(ctx.fs, ctx.run);
    let ime = protection::resolve_ime(ctx.fs, ctx.run);
    let prot = protection::evaluate(
        package,
        meta.map(|m| m.uid),
        &app_state.protected,
        launcher.as_deref(),
        ime.as_deref(),
    );
    protection::enforce(&prot, package, force)?;
    Ok(meta.and_then(|m| m.data_dir.clone()))
}

fn is_disabled_for_user(ctx: &ActionCtx<'_>, package: &str, user: u32) -> bool {
    let user_str = user.to_string();
    run_pkg_cmd(
        ctx.fs,
        ctx.run,
        &["list", "packages", "-d", "--user", &user_str],
    )
    .map(|out| parse_disabled_lines(&out).contains(package))
    .unwrap_or(false)
}

fn is_present_for_user(ctx: &ActionCtx<'_>, package: &str, user: u32) -> bool {
    let user_str = user.to_string();
    run_pkg_cmd(
        ctx.fs,
        ctx.run,
        &["list", "packages", "--user", &user_str, package],
    )
    .map(|out| {
        out.lines()
            .filter_map(|l| l.trim().strip_prefix("package:"))
            .any(|p| p.trim() == package)
    })
    .unwrap_or(false)
}

fn is_hidden_for_user(ctx: &ActionCtx<'_>, package: &str, user: u32) -> bool {
    let Some(dumpsys) = binary(ctx.fs, DUMPSYS_BINARIES) else {
        return false;
    };
    let Ok(out) = (ctx.run)(
        &ctx.fs.resolve(dumpsys).to_string_lossy(),
        &["package", package],
        ACTION_TIMEOUT,
    ) else {
        return false;
    };
    detail::parse_dumpsys(&out, user).hidden
}

fn invalidate_cache(state_dir: Option<&Path>) {
    let mut app_state = state::load(state_dir);
    app_state.invalidate_inventory();
    state::save(state_dir, &app_state);
}

/// `sysflow app disable <pkg>` (`disable = true`) or `sysflow app enable <pkg>` (`disable = false`).
pub fn set_disabled(
    ctx: &ActionCtx<'_>,
    package: &str,
    user: u32,
    disable: bool,
    force: bool,
) -> Result<Value> {
    let op = if disable { "disable" } else { "enable" };
    if disable {
        check_installed_and_protection(ctx, package, user, force)?;
    } else if !is_package_name(package) {
        return Err(Error::invalid_arg(format!(
            "invalid package name: {package:?}"
        )));
    }

    let before = is_disabled_for_user(ctx, package, user);
    if before == disable {
        return Ok(json!({
            "package": package,
            "user": user,
            "op": op,
            "before": before,
            "after": before,
            "verified": true,
            "forced": force,
            "ms": 0,
        }));
    }

    let started = Instant::now();
    let user_str = user.to_string();
    let cmd_args = if disable {
        vec!["disable-user", "--user", &user_str, package]
    } else {
        vec!["enable", "--user", &user_str, package]
    };

    if let Err(err) = run_pkg_cmd(ctx.fs, ctx.run, &cmd_args) {
        emit_action_event(
            ctx.events,
            op,
            package,
            "error",
            &format!("应用{}失败", if disable { "冻结" } else { "启用" }),
            &format!("{package}: {err}"),
            json!({ "op": op, "package": package, "user": user, "reason": err.to_string() }),
        );
        return Err(err);
    }

    invalidate_cache(ctx.state_dir);
    let after = is_disabled_for_user(ctx, package, user);
    let verified = after == disable;
    let ms = started.elapsed().as_millis() as u64;
    let severity = if !verified || force {
        "warning"
    } else {
        "notice"
    };

    emit_action_event(
        ctx.events,
        op,
        package,
        severity,
        &format!("应用已{}", if disable { "冻结" } else { "启用" }),
        package,
        json!({
            "op": op,
            "package": package,
            "user": user,
            "before": before,
            "after": after,
            "verified": verified,
            "forced": force,
        }),
    );

    Ok(json!({
        "package": package,
        "user": user,
        "op": op,
        "before": before,
        "after": after,
        "verified": verified,
        "forced": force,
        "ms": ms,
    }))
}

/// `sysflow app hide <pkg>` / `sysflow app unhide <pkg>`.
pub fn set_hidden(
    ctx: &ActionCtx<'_>,
    package: &str,
    user: u32,
    hide: bool,
    force: bool,
) -> Result<Value> {
    let op = if hide { "hide" } else { "unhide" };
    if hide {
        check_installed_and_protection(ctx, package, user, force)?;
    } else if !is_package_name(package) {
        return Err(Error::invalid_arg(format!(
            "invalid package name: {package:?}"
        )));
    }

    let before = is_hidden_for_user(ctx, package, user);
    let started = Instant::now();
    let user_str = user.to_string();
    let sub = if hide { "hide" } else { "unhide" };

    if let Err(err) = run_pkg_cmd(ctx.fs, ctx.run, &[sub, "--user", &user_str, package]) {
        emit_action_event(
            ctx.events,
            op,
            package,
            "error",
            &format!("应用{}失败", if hide { "隐藏" } else { "取消隐藏" }),
            &format!("{package}: {err}"),
            json!({ "op": op, "package": package, "user": user, "reason": err.to_string() }),
        );
        return Err(err);
    }

    invalidate_cache(ctx.state_dir);
    let after = is_hidden_for_user(ctx, package, user);
    let verified = after == hide;
    let ms = started.elapsed().as_millis() as u64;

    emit_action_event(
        ctx.events,
        op,
        package,
        if verified { "notice" } else { "warning" },
        &format!("应用已{}", if hide { "隐藏" } else { "恢复显示" }),
        package,
        json!({
            "op": op,
            "package": package,
            "user": user,
            "before": before,
            "after": after,
            "verified": verified,
            "forced": force,
        }),
    );

    Ok(json!({
        "package": package,
        "user": user,
        "op": op,
        "before": before,
        "after": after,
        "verified": verified,
        "forced": force,
        "ms": ms,
    }))
}

/// `sysflow app clear-data <pkg> --yes [--force]`.
pub fn clear_data(
    ctx: &ActionCtx<'_>,
    package: &str,
    user: u32,
    yes: bool,
    force: bool,
) -> Result<Value> {
    if !yes {
        return Err(Error::invalid_arg("clear_data requires --yes"));
    }
    let data_dir = check_installed_and_protection(ctx, package, user, force)?;
    let before_kb = data_dir
        .as_deref()
        .and_then(|d| measure_du_kb(ctx.fs, d, ctx.run));

    let started = Instant::now();
    let user_str = user.to_string();
    if let Err(err) = run_pkg_cmd(ctx.fs, ctx.run, &["clear", "--user", &user_str, package]) {
        emit_action_event(
            ctx.events,
            "clear_data",
            package,
            "error",
            "清除应用数据失败",
            &format!("{package}: {err}"),
            json!({ "op": "clear_data", "package": package, "user": user, "reason": err.to_string() }),
        );
        return Err(err);
    }

    let after_kb = data_dir
        .as_deref()
        .and_then(|d| measure_du_kb(ctx.fs, d, ctx.run));
    let ms = started.elapsed().as_millis() as u64;

    emit_action_event(
        ctx.events,
        "clear_data",
        package,
        "warning",
        "已清除应用数据",
        package,
        json!({
            "op": "clear_data",
            "package": package,
            "user": user,
            "before": { "data_kb": before_kb },
            "after": { "data_kb": after_kb },
            "verified": true,
            "forced": force,
        }),
    );

    Ok(json!({
        "package": package,
        "user": user,
        "op": "clear_data",
        "before": { "data_kb": before_kb },
        "after": { "data_kb": after_kb },
        "verified": true,
        "forced": force,
        "ms": ms,
    }))
}

/// `sysflow app uninstall <pkg> --yes [--keep-data] [--force]`.
pub fn uninstall(
    ctx: &ActionCtx<'_>,
    package: &str,
    user: u32,
    yes: bool,
    keep_data: bool,
    force: bool,
) -> Result<Value> {
    if !yes {
        return Err(Error::invalid_arg("uninstall requires --yes"));
    }
    check_installed_and_protection(ctx, package, user, force)?;

    let started = Instant::now();
    let user_str = user.to_string();
    let mut args = vec!["uninstall", "--user", &user_str];
    if keep_data {
        args.push("-k");
    }
    args.push(package);

    if let Err(err) = run_pkg_cmd(ctx.fs, ctx.run, &args) {
        emit_action_event(
            ctx.events,
            "uninstall",
            package,
            "error",
            "卸载应用失败",
            &format!("{package}: {err}"),
            json!({ "op": "uninstall", "package": package, "user": user, "reason": err.to_string() }),
        );
        return Err(err);
    }

    invalidate_cache(ctx.state_dir);
    let still_present = is_present_for_user(ctx, package, user);
    let verified = !still_present;
    let ms = started.elapsed().as_millis() as u64;

    emit_action_event(
        ctx.events,
        "uninstall",
        package,
        "warning",
        "已卸载应用",
        package,
        json!({
            "op": "uninstall",
            "package": package,
            "user": user,
            "data_kept": keep_data,
            "verified": verified,
            "forced": force,
        }),
    );

    Ok(json!({
        "package": package,
        "user": user,
        "op": "uninstall",
        "data_kept": keep_data,
        "verified": verified,
        "forced": force,
        "ms": ms,
    }))
}

/// `sysflow app install-existing <pkg>`.
pub fn install_existing(ctx: &ActionCtx<'_>, package: &str, user: u32) -> Result<Value> {
    if !is_package_name(package) {
        return Err(Error::invalid_arg(format!(
            "invalid package name: {package:?}"
        )));
    }
    let started = Instant::now();
    let user_str = user.to_string();

    if let Err(err) = run_pkg_cmd(
        ctx.fs,
        ctx.run,
        &["install-existing", "--user", &user_str, package],
    ) {
        emit_action_event(
            ctx.events,
            "install_existing",
            package,
            "error",
            "恢复应用失败",
            &format!("{package}: {err}"),
            json!({ "op": "install_existing", "package": package, "user": user, "reason": err.to_string() }),
        );
        return Err(err);
    }

    invalidate_cache(ctx.state_dir);
    let verified = is_present_for_user(ctx, package, user);
    let ms = started.elapsed().as_millis() as u64;

    emit_action_event(
        ctx.events,
        "install_existing",
        package,
        if verified { "notice" } else { "warning" },
        "已恢复应用",
        package,
        json!({
            "op": "install_existing",
            "package": package,
            "user": user,
            "verified": verified,
        }),
    );

    Ok(json!({
        "package": package,
        "user": user,
        "op": "install_existing",
        "verified": verified,
        "ms": ms,
    }))
}
