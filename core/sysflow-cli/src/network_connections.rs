//! `sysflow network connections [--limit N] [--budget-ms M]` — active TCP connections.
//!
//! Reads `/proc/net/tcp{,6}` and maps `ESTABLISHED` socket inodes back to `/proc/<pid>/fd` under
//! a time budget. See `docs/network-module-plan.md` §4.2 and `network/connections.rs`.

use serde_json::Value;

use sysflow_core::error::{Error, Result};
use sysflow_core::registry::Registry;

use sysflow_modules::network::connections;

pub fn run(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let limit = match value_after(rest, "--limit") {
        Some(raw) => raw
            .parse::<usize>()
            .map_err(|_| Error::invalid_arg(format!("invalid --limit: {raw:?}")))?,
        None => connections::DEFAULT_LIMIT,
    };
    let budget_ms = match value_after(rest, "--budget-ms") {
        Some(raw) => raw
            .parse::<u64>()
            .map_err(|_| Error::invalid_arg(format!("invalid --budget-ms: {raw:?}")))?,
        None => connections::DEFAULT_BUDGET_MS,
    };

    let ctx = reg.ctx();
    connections::run(&ctx.sysfs, Some(&ctx.data_dir), limit, budget_ms)
}

fn value_after<'a>(args: &[&'a str], flag: &str) -> Option<&'a str> {
    let pos = args.iter().position(|arg| *arg == flag)?;
    args.get(pos + 1).copied()
}
