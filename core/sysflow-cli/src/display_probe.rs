//! `sysflow display probe` — hidden Step 1 diagnostic for the display module.
//!
//! Not part of the protocol, and deliberately not a `Module` verb: it is scaffolding for filling
//! `docs/modules/display.md` from measurements on a real device, and it may change or disappear once
//! the items land. See `docs/display-module-plan.md` Step 1.

use serde_json::Value;

use sysflow_core::error::Result;
use sysflow_core::registry::Registry;

pub fn run(reg: &Registry) -> Result<Value> {
    Ok(sysflow_modules::display::probe::run(&reg.ctx().sysfs))
}
