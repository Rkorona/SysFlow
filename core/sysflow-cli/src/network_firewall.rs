//! `sysflow network firewall status|off|resync` — P3 firewall inspection and rescue verbs.
//!
//! Rules themselves are configured via `sysflow network set '{"network.firewall.*": ...}' --persist`
//! so they participate in boot replay and drift repair. `off` is unconditional (§5.5).

use serde_json::Value;

use sysflow_core::error::{Error, Result};
use sysflow_core::event::EventStore;
use sysflow_core::registry::Registry;

use sysflow_modules::network::{self, firewall_exec};

pub fn run(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let ctx = reg.ctx();
    let state = ctx.data_dir.join("state");
    let events = EventStore::new(&ctx.data_dir);

    match rest.first().copied() {
        None | Some("status") => {
            firewall_exec::status_with(&ctx.sysfs, Some(&state), &network::command_runner)
        }
        Some("off") => firewall_exec::off_with(
            &ctx.sysfs,
            Some(&state),
            Some(&events),
            &network::command_runner,
        ),
        Some("resync") => firewall_exec::resync_with(
            &ctx.sysfs,
            Some(&state),
            Some(&events),
            &network::command_runner,
        ),
        Some(other) => Err(Error::invalid_arg(format!(
            "unknown firewall subcommand: {other} (expected status, off, or resync)"
        ))),
    }
}
