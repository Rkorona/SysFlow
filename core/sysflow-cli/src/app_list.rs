//! `sysflow app list [--query Q] [--sort name|size|updated] [--filter all|user|system|disabled] [--user N] [--limit N] [--refresh]`

use serde_json::Value;

use sysflow_core::error::{Error, Result};
use sysflow_core::registry::Registry;

use sysflow_modules::app::{
    self,
    inventory::{self, Filter, ListOptions, SortBy},
};

pub fn run(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let query = flag_value(rest, "--query");
    let sort = match flag_value(rest, "--sort") {
        Some(raw) => SortBy::parse(raw)?,
        None => SortBy::Name,
    };
    let filter = match flag_value(rest, "--filter") {
        Some(raw) => Filter::parse(raw)?,
        None => Filter::All,
    };
    let user = match flag_value(rest, "--user") {
        Some(raw) => raw
            .parse::<u32>()
            .map_err(|_| Error::invalid_arg(format!("invalid --user: {raw:?}")))?,
        None => 0,
    };
    let limit = match flag_value(rest, "--limit") {
        Some(raw) => raw
            .parse::<usize>()
            .map_err(|_| Error::invalid_arg(format!("invalid --limit: {raw:?}")))?,
        None => inventory::DEFAULT_LIMIT,
    };
    let refresh = rest.contains(&"--refresh");

    let ctx = reg.ctx();
    let state = ctx.data_dir.join("state");
    inventory::run_with(
        &ctx.sysfs,
        Some(&state),
        &app::command_runner,
        &ListOptions {
            query,
            sort,
            filter,
            user,
            limit,
            refresh,
        },
    )
}

fn flag_value<'a>(args: &[&'a str], flag: &str) -> Option<&'a str> {
    let pos = args.iter().position(|a| *a == flag)?;
    args.get(pos + 1).copied()
}
