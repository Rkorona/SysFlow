//! `sysflow app protect <pkg>` / `unprotect <pkg>` / `protected`

use serde_json::{json, Value};

use sysflow_core::error::{Error, Result};
use sysflow_core::registry::Registry;

use sysflow_modules::app::{protection, state};

pub fn run_protect(reg: &Registry, rest: &[&str], on: bool) -> Result<Value> {
    let package = rest
        .iter()
        .copied()
        .find(|a| !a.starts_with('-'))
        .ok_or_else(|| Error::invalid_arg("requires <package>"))?;
    if !protection::is_package_name(package) {
        return Err(Error::invalid_arg(format!(
            "invalid package name: {package:?}"
        )));
    }
    let state_dir = reg.ctx().data_dir.join("state");
    let list = state::protect(Some(&state_dir), package, on);
    Ok(json!({
        "package": package,
        "protected": on,
        "list": list,
    }))
}

pub fn run_list(reg: &Registry) -> Result<Value> {
    let state_dir = reg.ctx().data_dir.join("state");
    let loaded = state::load(Some(&state_dir));
    Ok(json!({
        "list": loaded.protected,
    }))
}
