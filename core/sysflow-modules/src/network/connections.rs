//! `network connections` — active TCP/TCPv6 connections with PID and package attribution.
//!
//! Reads `/proc/net/tcp` and `/proc/net/tcp6`, keeps only `ESTABLISHED` rows (other states are
//! counted), and walks `/proc/<pid>/fd` under a strict time budget to map socket inodes back to
//! their owning PID. See `docs/network-module-plan.md` §4.2 and Step 6.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use sysflow_core::error::{Error, Result};
use sysflow_core::sysfs::Sysfs;

use crate::process::packages::{self, Packages};

use super::tcpsock::{self, Socket};

pub const DEFAULT_LIMIT: usize = 50;
pub const DEFAULT_BUDGET_MS: u64 = 1200;

/// Build the `network connections` payload.
///
/// `limit == 0` disables the row cap; `budget_ms` bounds the `/proc/<pid>/fd` scan so a busy
/// device never stalls the UI (returning `partial: true` when the budget runs out).
pub fn run(fs: &Sysfs, data_dir: Option<&Path>, limit: usize, budget_ms: u64) -> Result<Value> {
    let started = Instant::now();
    let sockets = tcpsock::read(fs).ok_or_else(|| {
        Error::unsupported("neither /proc/net/tcp nor /proc/net/tcp6 is readable")
    })?;

    let mut established: Vec<Socket> = Vec::new();
    let mut other_sockets: usize = 0;
    for socket in sockets {
        if socket.state == tcpsock::STATE_ESTABLISHED {
            established.push(socket);
        } else {
            other_sockets += 1;
        }
    }

    let total_established = established.len();
    if limit > 0 && established.len() > limit {
        established.truncate(limit);
    }

    let wanted: BTreeSet<u64> = established
        .iter()
        .filter_map(|socket| socket.inode)
        .filter(|inode| *inode > 0)
        .collect();

    let budget = Duration::from_millis(budget_ms);
    let (inode_pids, partial) = if wanted.is_empty() {
        (BTreeMap::new(), false)
    } else {
        scan_proc_fds(fs, &wanted, started, budget)
    };

    let packages = match data_dir {
        Some(dir) if !established.is_empty() => packages::read(fs, dir),
        _ => Packages::default(),
    };

    let connections: Vec<Value> = established
        .iter()
        .map(|socket| {
            let pid = socket
                .inode
                .and_then(|inode| inode_pids.get(&inode).copied());
            let package = socket
                .uid
                .and_then(|uid| packages.primary(uid))
                .map(str::to_string);
            json!({
                "proto": socket.proto,
                "local": socket.local,
                "remote": socket.remote,
                "state": socket.state_name(),
                "uid": socket.uid,
                "package": package,
                "pid": pid,
            })
        })
        .collect();

    Ok(json!({
        "partial": partial,
        "elapsed_ms": started.elapsed().as_millis() as u64,
        "limit": limit,
        "total_established": total_established,
        "other_sockets": other_sockets,
        "connections": connections,
    }))
}

/// Walk `/proc/<pid>/fd` symlinks until every wanted socket inode is found or `budget` expires.
fn scan_proc_fds(
    fs: &Sysfs,
    wanted: &BTreeSet<u64>,
    started: Instant,
    budget: Duration,
) -> (BTreeMap<u64, u32>, bool) {
    let mut found = BTreeMap::new();
    let mut remaining = wanted.clone();
    let mut partial = false;

    let proc_root = fs.resolve("/proc");
    let Ok(entries) = fs::read_dir(&proc_root) else {
        return (found, false);
    };

    let mut pids: Vec<u32> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .collect();
    pids.sort_unstable();

    for pid in pids {
        if remaining.is_empty() {
            break;
        }
        if started.elapsed() >= budget {
            partial = true;
            break;
        }

        let fd_dir = proc_root.join(pid.to_string()).join("fd");
        let Ok(fds) = fs::read_dir(&fd_dir) else {
            continue;
        };
        for fd in fds.flatten() {
            let Ok(target) = fs::read_link(fd.path()) else {
                continue;
            };
            let Some(inode) = parse_socket_inode(&target.to_string_lossy()) else {
                continue;
            };
            if remaining.remove(&inode) {
                found.insert(inode, pid);
                if remaining.is_empty() {
                    break;
                }
            }
        }
    }

    (found, partial)
}

/// Parse `socket:[12345]` from a `/proc/<pid>/fd/<n>` symlink target.
pub fn parse_socket_inode(target: &str) -> Option<u64> {
    let inner = target.strip_prefix("socket:[")?.strip_suffix(']')?;
    inner.parse::<u64>().ok()
}
