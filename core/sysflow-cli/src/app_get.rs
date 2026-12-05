//! `sysflow app get <package> [--user N]` and `sysflow app permissions <package>`

use serde_json::Value;

use sysflow_core::error::{Error, Result};
use sysflow_core::registry::Registry;

use sysflow_modules::app::{self, detail};

pub fn run_get(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let package =
        positional(rest).ok_or_else(|| Error::invalid_arg("app get requires <package>"))?;
    let user = match flag_value(rest, "--user") {
        Some(raw) => raw
            .parse::<u32>()
            .map_err(|_| Error::invalid_arg(format!("invalid --user: {raw:?}")))?,
        None => 0,
    };
    let ctx = reg.ctx();
    let state = ctx.data_dir.join("state");
    detail::get_with(
        &ctx.sysfs,
        Some(&state),
        &app::command_runner,
        package,
        user,
    )
}

pub fn run_permissions(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let package =
        positional(rest).ok_or_else(|| Error::invalid_arg("app permissions requires <package>"))?;
    let ctx = reg.ctx();
    detail::permissions_with(&ctx.sysfs, &app::command_runner, package)
}

fn positional<'a>(args: &[&'a str]) -> Option<&'a str> {
    let mut skip = false;
    for arg in args {
        if skip {
            skip = false;
            continue;
        }
        if *arg == "--user" {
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
