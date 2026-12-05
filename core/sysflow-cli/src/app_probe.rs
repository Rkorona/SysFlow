//! `sysflow app probe` — Step 1 capability and command-output probe for the `app` module.

use serde_json::Value;

use sysflow_core::error::Result;
use sysflow_core::registry::Registry;

use sysflow_modules::app::{self, probe};

pub fn run(reg: &Registry) -> Result<Value> {
    let ctx = reg.ctx();
    Ok(probe::run_with(&ctx.sysfs, &app::command_runner))
}
