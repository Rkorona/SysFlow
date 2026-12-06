//! `sysflow app autostart [--limit N] [--refresh] [--reset]`

use serde_json::Value;

use sysflow_core::error::{Error, Result};
use sysflow_core::event::EventStore;
use sysflow_core::registry::Registry;

use sysflow_modules::app::{self, autostart};

pub fn run(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let limit = match flag_value(rest, "--limit") {
        Some(raw) => raw
            .parse::<usize>()
            .map_err(|_| Error::invalid_arg(format!("invalid --limit: {raw:?}")))?,
        None => autostart::DEFAULT_AUTOSTART_LIMIT,
    };
    let refresh = rest.contains(&"--refresh");
    let reset = rest.contains(&"--reset");

    let ctx = reg.ctx();
    let state = ctx.data_dir.join("state");
    let events = EventStore::new(&ctx.data_dir);
    autostart::list_with(
        &ctx.sysfs,
        Some(&state),
        Some(&events),
        &app::command_runner,
        limit,
        refresh,
        reset,
    )
}

fn flag_value<'a>(args: &[&'a str], flag: &str) -> Option<&'a str> {
    let pos = args.iter().position(|a| *a == flag)?;
    args.get(pos + 1).copied()
}
