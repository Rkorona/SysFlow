//! sysflow display brightness <pct> [--keep-auto].
//!
//! A verb, not a persisted item: see docs/protocol.md section 3.27 and the module doc comment.

use serde_json::Value;

use sysflow_core::error::{Error, Result};
use sysflow_core::event::EventStore;
use sysflow_core::registry::Registry;

pub fn run(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let keep_auto = rest.contains(&"--keep-auto");
    let raw = rest
        .iter()
        .find(|arg| !arg.starts_with("--"))
        .ok_or_else(|| Error::invalid_arg("brightness requires a percentage (1..100)"))?;
    let pct: u8 = raw
        .parse()
        .map_err(|_| Error::invalid_arg(format!("brightness: {raw:?} is not a percentage")))?;

    let ctx = reg.ctx();
    let events = EventStore::new(&ctx.data_dir);
    sysflow_modules::display::brightness::run(
        &ctx.sysfs,
        Some(&ctx.data_dir.join("state")),
        Some(&events),
        &sysflow_modules::display::command_runner,
        pct,
        keep_auto,
    )
}
