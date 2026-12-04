//! `sysflow network interfaces` — the interface list with state, counters and addresses.
//!
//! A verb rather than a `snapshot` item: resolving addresses forks `ip` once, while the snapshot
//! items must stay pure file reads (`docs/network-module-plan.md`, decision N1). See
//! `docs/protocol.md` §3.29.

use serde_json::Value;

use sysflow_core::error::Result;
use sysflow_core::registry::Registry;

pub fn run(reg: &Registry) -> Result<Value> {
    let ctx = reg.ctx();
    Ok(sysflow_modules::network::interfaces_with(
        &ctx.sysfs,
        &sysflow_modules::network::command_runner,
    ))
}
