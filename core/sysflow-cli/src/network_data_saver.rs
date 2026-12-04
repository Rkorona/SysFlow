//! sysflow network data-saver [set on|off].
//!
//! A verb, not a persisted item: the framework owns `restrict-background`, so SysFlow never replays
//! it. See docs/protocol.md §3.29 and `network/data_saver.rs`.

use serde_json::Value;

use sysflow_core::error::{Error, Result};
use sysflow_core::event::EventStore;
use sysflow_core::registry::Registry;

use sysflow_modules::network;

pub fn run(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let ctx = reg.ctx();
    let state = ctx.data_dir.join("state");

    if rest.first().copied() != Some("set") {
        return network::data_saver::run(&ctx.sysfs, Some(&state), &network::command_runner);
    }

    let value = rest
        .get(1)
        .copied()
        .ok_or_else(|| Error::invalid_arg("data-saver set requires on|off"))?;
    let on = match value {
        "on" | "true" | "1" => true,
        "off" | "false" | "0" => false,
        other => {
            return Err(Error::invalid_arg(format!(
                "data-saver set: {other:?} is not on|off"
            )))
        }
    };
    let events = EventStore::new(&ctx.data_dir);
    network::data_saver::set(
        &ctx.sysfs,
        Some(&state),
        Some(&events),
        &network::command_runner,
        on,
    )
}
