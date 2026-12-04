//! `sysflow network probe` — hidden Step 1 diagnostic for the network module.
//!
//! Not part of the protocol: it answers the open questions of `docs/network-module-plan.md` §3.1
//! (interface naming, the iptables backend and whether `-m owner` loads, how expensive
//! `dumpsys netstats` is, which P2 sources exist) so `docs/modules/network.md` is filled from
//! measurements instead of guesses.

use serde_json::Value;

use sysflow_core::error::Result;
use sysflow_core::registry::Registry;

pub fn run(reg: &Registry) -> Result<Value> {
    Ok(sysflow_modules::network::probe::run(&reg.ctx().sysfs))
}
