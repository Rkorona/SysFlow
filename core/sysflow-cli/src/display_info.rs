//! `sysflow display info` — panel geometry, raw backlight nodes, current modes and settings.
//!
//! A verb rather than a snapshot section: it forks both helpers, while the `snapshot` items are the
//! cached subset. See `docs/protocol.md` §3.27.

use serde_json::Value;

use sysflow_core::error::Result;
use sysflow_core::registry::Registry;

pub fn run(reg: &Registry) -> Result<Value> {
    let ctx = reg.ctx();
    Ok(sysflow_modules::display::info::run(
        &ctx.sysfs,
        Some(&ctx.data_dir.join("state")),
        &sysflow_modules::display::command_runner,
    ))
}
