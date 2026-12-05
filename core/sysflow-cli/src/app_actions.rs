//! CLI verbs for mutating `app` actions and APK/list export (§4.2).

use std::path::Path;

use serde_json::Value;

use sysflow_core::error::{Error, Result};
use sysflow_core::event::EventStore;
use sysflow_core::registry::Registry;

use sysflow_modules::app::{
    self,
    actions::{self, ActionCtx},
    export,
};

pub fn set_disabled(reg: &Registry, rest: &[&str], disable: bool) -> Result<Value> {
    let package =
        positional(rest, &["--user"]).ok_or_else(|| Error::invalid_arg("requires <package>"))?;
    let user = parse_user(rest)?;
    let force = rest.contains(&"--force");
    let ctx = reg.ctx();
    let state = ctx.data_dir.join("state");
    let events = EventStore::new(&ctx.data_dir);
    let act = ActionCtx {
        fs: &ctx.sysfs,
        state_dir: Some(&state),
        events: Some(&events),
        run: &app::command_runner,
    };
    actions::set_disabled(&act, package, user, disable, force)
}

pub fn set_hidden(reg: &Registry, rest: &[&str], hide: bool) -> Result<Value> {
    let package =
        positional(rest, &["--user"]).ok_or_else(|| Error::invalid_arg("requires <package>"))?;
    let user = parse_user(rest)?;
    let force = rest.contains(&"--force");
    let ctx = reg.ctx();
    let state = ctx.data_dir.join("state");
    let events = EventStore::new(&ctx.data_dir);
    let act = ActionCtx {
        fs: &ctx.sysfs,
        state_dir: Some(&state),
        events: Some(&events),
        run: &app::command_runner,
    };
    actions::set_hidden(&act, package, user, hide, force)
}

pub fn clear_data(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let package =
        positional(rest, &["--user"]).ok_or_else(|| Error::invalid_arg("requires <package>"))?;
    let user = parse_user(rest)?;
    let yes = rest.contains(&"--yes");
    let force = rest.contains(&"--force");
    let ctx = reg.ctx();
    let state = ctx.data_dir.join("state");
    let events = EventStore::new(&ctx.data_dir);
    let act = ActionCtx {
        fs: &ctx.sysfs,
        state_dir: Some(&state),
        events: Some(&events),
        run: &app::command_runner,
    };
    actions::clear_data(&act, package, user, yes, force)
}

pub fn uninstall(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let package =
        positional(rest, &["--user"]).ok_or_else(|| Error::invalid_arg("requires <package>"))?;
    let user = parse_user(rest)?;
    let yes = rest.contains(&"--yes");
    let keep_data = rest.contains(&"--keep-data");
    let force = rest.contains(&"--force");
    let ctx = reg.ctx();
    let state = ctx.data_dir.join("state");
    let events = EventStore::new(&ctx.data_dir);
    let act = ActionCtx {
        fs: &ctx.sysfs,
        state_dir: Some(&state),
        events: Some(&events),
        run: &app::command_runner,
    };
    actions::uninstall(&act, package, user, yes, keep_data, force)
}

pub fn install_existing(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let package =
        positional(rest, &["--user"]).ok_or_else(|| Error::invalid_arg("requires <package>"))?;
    let user = parse_user(rest)?;
    let ctx = reg.ctx();
    let state = ctx.data_dir.join("state");
    let events = EventStore::new(&ctx.data_dir);
    let act = ActionCtx {
        fs: &ctx.sysfs,
        state_dir: Some(&state),
        events: Some(&events),
        run: &app::command_runner,
    };
    actions::install_existing(&act, package, user)
}

pub fn export_apk(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let package = positional(rest, &["--dest"])
        .ok_or_else(|| Error::invalid_arg("export-apk requires <package>"))?;
    let dest = flag_value(rest, "--dest").map(Path::new);
    let ctx = reg.ctx();
    export::export_apk(&ctx.sysfs, &app::command_runner, package, dest)
}

pub fn export_list(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let user = parse_user(rest)?;
    let dest = flag_value(rest, "--dest").map(Path::new);
    let ctx = reg.ctx();
    export::export_list(&ctx.sysfs, &app::command_runner, dest, user)
}

pub fn apply_list(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let file = positional(rest, &["--user"])
        .ok_or_else(|| Error::invalid_arg("apply-list requires <file>"))?;
    let user = parse_user(rest)?;
    let yes = rest.contains(&"--yes");
    let safe_blocked = reg
        .safe_status()
        .ok()
        .and_then(|v| v["safe_mode"].as_bool())
        .unwrap_or(false);
    let ctx = reg.ctx();
    let state = ctx.data_dir.join("state");
    let events = EventStore::new(&ctx.data_dir);
    let act = ActionCtx {
        fs: &ctx.sysfs,
        state_dir: Some(&state),
        events: Some(&events),
        run: &app::command_runner,
    };
    export::apply_list(&act, safe_blocked, Path::new(file), user, yes)
}

fn parse_user(args: &[&str]) -> Result<u32> {
    match flag_value(args, "--user") {
        Some(raw) => raw
            .parse::<u32>()
            .map_err(|_| Error::invalid_arg(format!("invalid --user: {raw:?}"))),
        None => Ok(0),
    }
}

fn positional<'a>(args: &[&'a str], value_flags: &[&str]) -> Option<&'a str> {
    let mut skip = false;
    for arg in args {
        if skip {
            skip = false;
            continue;
        }
        if value_flags.contains(arg) {
            skip = true;
            continue;
        }
        if !arg.starts_with('-') {
            return Some(*arg);
        }
    }
    None
}

fn flag_value<'a>(args: &[&'a str], flag: &str) -> Option<&'a str> {
    let pos = args.iter().position(|a| *a == flag)?;
    args.get(pos + 1).copied()
}
