//! sysflow network dns [set --mode off|opportunistic|hostname [--hostname H]].
//!
//! A verb, not a persisted item: Android already keeps `private_dns_mode` and
//! `private_dns_specifier`, so replaying them would make SysFlow fight the system.
//! See docs/protocol.md §3.29 and `network/dns.rs`.

use serde_json::Value;

use sysflow_core::error::{Error, Result};
use sysflow_core::event::EventStore;
use sysflow_core::registry::Registry;

use sysflow_modules::network;

pub fn run(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let ctx = reg.ctx();
    let state = ctx.data_dir.join("state");

    if rest.first().copied() != Some("set") {
        return network::dns::run(&ctx.sysfs, Some(&state), &network::command_runner);
    }

    let mode = value_after(rest, "--mode")
        .ok_or_else(|| Error::invalid_arg("dns set requires --mode off|opportunistic|hostname"))?;
    let hostname = value_after(rest, "--hostname");
    let events = EventStore::new(&ctx.data_dir);
    network::dns::set(
        &ctx.sysfs,
        Some(&state),
        Some(&events),
        &network::command_runner,
        mode,
        hostname,
    )
}

fn value_after<'a>(args: &[&'a str], flag: &str) -> Option<&'a str> {
    let pos = args.iter().position(|arg| *arg == flag)?;
    args.get(pos + 1).copied()
}
