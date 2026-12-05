//! `sysflow process stop|stop-all|oom|renice|sched|cpuset|freeze|unfreeze` — one-shot actions.
//!
//! The CLI only parses arguments; resolution, protection, identity re-checks and read-back all live
//! in `sysflow_modules::process::actions`, where they are covered by host tests.

use std::collections::HashSet;

use serde_json::Value;

use sysflow_core::error::{Error, Result};
use sysflow_core::registry::Registry;

use sysflow_modules::process::actions::{self, KillLevel, SelectionMode, StopAllOptions, Target};

pub fn stop(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let (target, user) = target_and_user(rest, "stop")?;
    let level = match flag(rest, "--level") {
        Some(value) => KillLevel::parse(value)?,
        None => KillLevel::Deep,
    };
    actions::stop_with_level(&reg.ctx().sysfs, &reg.ctx().data_dir, &target, user, level)
}

pub fn oom(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let args = positionals(rest);
    let target = parse_target(args.first(), "oom")?;
    let adjustment = parse_i64(args.get(1), "oom", "adjustment")?;
    actions::oom(&reg.ctx().sysfs, &reg.ctx().data_dir, &target, adjustment)
}

pub fn renice(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let args = positionals(rest);
    let target = parse_target(args.first(), "renice")?;
    let nice = parse_i64(args.get(1), "renice", "nice")?;
    actions::renice(&reg.ctx().sysfs, &reg.ctx().data_dir, &target, nice)
}

pub fn sched(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let args = positionals(rest);
    let target = parse_target(args.first(), "sched")?;
    let policy = args.get(1).ok_or_else(|| {
        Error::invalid_arg("process sched requires a policy (other|fifo|rr|batch|idle)")
    })?;
    let priority = args
        .get(2)
        .map(|value| parse_i64(Some(value), "sched", "priority"))
        .transpose()?;
    actions::sched(
        &reg.ctx().sysfs,
        &reg.ctx().data_dir,
        &target,
        policy,
        priority,
    )
}

pub fn cpuset(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let args = positionals(rest);
    let target = parse_target(args.first(), "cpuset")?;
    let group = args
        .get(1)
        .ok_or_else(|| Error::invalid_arg("process cpuset requires a group name"))?;
    actions::cpuset(&reg.ctx().sysfs, &reg.ctx().data_dir, &target, group)
}

pub fn freeze(reg: &Registry, rest: &[&str], frozen: bool) -> Result<Value> {
    let args = positionals(rest);
    let target = parse_target(args.first(), if frozen { "freeze" } else { "unfreeze" })?;
    actions::freeze(&reg.ctx().sysfs, &reg.ctx().data_dir, &target, frozen)
}

fn target_and_user(rest: &[&str], verb: &str) -> Result<(Target, Option<u32>)> {
    let args = positionals(rest);
    let target = parse_target(args.first(), verb)?;
    let user =
        match flag(rest, "--user") {
            Some(value) => Some(value.parse::<u32>().map_err(|_| {
                Error::invalid_arg(format!("--user expects a number, got {value:?}"))
            })?),
            None => None,
        };
    Ok((target, user))
}

fn parse_target(value: Option<&&str>, verb: &str) -> Result<Target> {
    let value = value
        .ok_or_else(|| Error::invalid_arg(format!("process {verb} requires a PID or package")))?;
    actions::parse_target(value)
}

fn parse_i64(value: Option<&&str>, verb: &str, what: &str) -> Result<i64> {
    let value =
        value.ok_or_else(|| Error::invalid_arg(format!("process {verb} requires a {what}")))?;
    value
        .parse::<i64>()
        .map_err(|_| Error::invalid_arg(format!("{what} must be an integer, got {value:?}")))
}

/// Positional arguments, skipping `--flag value` pairs (only `--user` exists today).
fn positionals<'a>(rest: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut skip_next = false;
    for arg in rest {
        if skip_next {
            skip_next = false;
            continue;
        }
        if matches!(*arg, "--user" | "--level" | "--mode" | "--packages") {
            skip_next = true;
            continue;
        }
        if arg.starts_with("--") {
            continue;
        }
        out.push(*arg);
    }
    out
}

fn flag<'a>(args: &[&'a str], name: &str) -> Option<&'a str> {
    let position = args.iter().position(|arg| *arg == name)?;
    args.get(position + 1).copied()
}

/// `process stop-all [--foreground] [--level soft|deep|killer] [--mode exclude|include] [--packages pkg1,pkg2]`
pub fn stop_all(reg: &Registry, rest: &[&str]) -> Result<Value> {
    let include_foreground = rest.contains(&"--foreground");
    let level = match flag(rest, "--level") {
        Some(value) => KillLevel::parse(value)?,
        None => KillLevel::Deep,
    };
    let mode = match flag(rest, "--mode") {
        Some(value) => SelectionMode::parse(value)?,
        None => SelectionMode::Exclude,
    };
    let filter_packages: HashSet<String> = flag(rest, "--packages")
        .map(|list| {
            list.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    actions::stop_all_with_options(
        &reg.ctx().sysfs,
        &reg.ctx().data_dir,
        &StopAllOptions {
            include_foreground,
            level,
            mode,
            filter_packages,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positionals_skip_options_and_their_values() {
        let args = ["com.example.app", "--user", "10", "--force"];
        assert_eq!(positionals(&args), vec!["com.example.app"]);
        let args = ["10123", "-5"];
        assert_eq!(positionals(&args), vec!["10123", "-5"]);
    }

    #[test]
    fn user_flag_is_read_next_to_the_target() {
        let args = ["com.example.app", "--user", "10"];
        assert_eq!(flag(&args, "--user"), Some("10"));
        assert_eq!(flag(&["com.example.app"], "--user"), None);
    }

    #[test]
    fn sched_positionals_accept_policy_and_optional_priority() {
        assert_eq!(
            positionals(&["10123", "fifo", "10"]),
            vec!["10123", "fifo", "10"]
        );
        assert_eq!(
            positionals(&["com.example.app", "other"]),
            vec!["com.example.app", "other"]
        );
    }
}
