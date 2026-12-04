//! P3 Step 7 — pure firewall rule engine and protection gates.
//!
//! No kernel writes happen here: [`build_plan`] turns `(blocked, ifaces, protection)` into a
//! validated [`RulePlan`] whose [`Rule`]s render straight to `iptables`/`ip6tables` arguments, and
//! [`parse_chain_rules`] parses `iptables -S SYSFLOW_OUT` back for Step 8's read-back and drift
//! checks. See `docs/network-module-plan.md` §5 and Step 7.

use std::collections::BTreeSet;

use sysflow_core::error::{Error, Result};

use super::ifaces::{Iface, Kind};

/// Dedicated chain in the `filter` table. SysFlow never touches `netd`'s own chains.
pub const CHAIN_NAME: &str = "SYSFLOW_OUT";
pub const TARGET_REJECT: &str = "REJECT";

/// App UIDs live in `10000..=99999` (§5.4); anything below `10000` is system/kernel.
pub const MIN_APP_UID: u32 = 10_000;
pub const MAX_APP_UID: u32 = 99_999;

/// Packages that can never be blocked: blocking SysFlow itself or core framework/telephony UI
/// can lock the user out of recovery.
pub const FIXED_DENYLIST: &[&str] = &[
    "io.sysflow",
    "android",
    "com.android.systemui",
    "com.android.phone",
    "com.android.server.telecom",
    "com.android.settings",
    "com.android.providers.telephony",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirewallBackend {
    Iptables { ipv6: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockedApp {
    pub package: String,
    pub uid: u32,
    pub block_wifi: bool,
    pub block_mobile: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProtectionContext {
    pub user_protected: BTreeSet<String>,
    pub default_launcher: Option<String>,
    pub default_ime: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rule {
    pub uid: u32,
    pub package: String,
    /// `None` = block all interfaces (`-j REJECT`); `Some(iface)` = `-o <iface> -j REJECT`.
    pub iface: Option<String>,
    pub target: &'static str,
}

impl Rule {
    /// Arguments for `iptables` / `ip6tables` (`-A SYSFLOW_OUT ...`).
    pub fn to_args(&self) -> Vec<String> {
        let mut args = vec![
            "-A".to_string(),
            CHAIN_NAME.to_string(),
            "-m".to_string(),
            "owner".to_string(),
            "--uid-owner".to_string(),
            self.uid.to_string(),
        ];
        if let Some(iface) = &self.iface {
            args.push("-o".to_string());
            args.push(iface.clone());
        }
        args.push("-j".to_string());
        args.push(self.target.to_string());
        args
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingRule {
    pub package: String,
    pub uid: u32,
    /// `"wifi"` or `"mobile"`.
    pub kind: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulePlan {
    pub rules: Vec<Rule>,
    pub pending: Vec<PendingRule>,
    pub iface_hash: String,
}

/// Validate a package name (dotted ASCII segments) without shelling out.
pub fn is_package_name(package: &str) -> bool {
    if package.is_empty() || package.len() > 200 {
        return false;
    }
    let mut segments = 0;
    for segment in package.split('.') {
        if segment.is_empty() || segment.len() > 100 {
            return false;
        }
        if !segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return false;
        }
        segments += 1;
    }
    segments >= 2
}

/// Validate an interface name against `^[a-z0-9_.-]+$` (§5.4).
pub fn is_valid_iface_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-'))
}

/// Check every protection gate for a single target (§5.4).
pub fn validate_target(package: &str, uid: u32, protection: &ProtectionContext) -> Result<()> {
    if !is_package_name(package) {
        return Err(Error::invalid_arg(format!(
            "invalid package name: {package:?}"
        )));
    }
    if !(MIN_APP_UID..=MAX_APP_UID).contains(&uid) {
        return Err(Error::invalid_arg(format!(
            "refusing to block {package}: uid {uid} is outside {MIN_APP_UID}..={MAX_APP_UID}"
        )));
    }
    if FIXED_DENYLIST.contains(&package) {
        return Err(Error::invalid_arg(format!(
            "refusing to block protected system package: {package}"
        )));
    }
    if protection.default_launcher.as_deref() == Some(package) {
        return Err(Error::invalid_arg(format!(
            "refusing to block default launcher: {package}"
        )));
    }
    if protection.default_ime.as_deref() == Some(package) {
        return Err(Error::invalid_arg(format!(
            "refusing to block default input method: {package}"
        )));
    }
    if protection.user_protected.contains(package) {
        return Err(Error::invalid_arg(format!(
            "refusing to block user-protected package: {package}"
        )));
    }
    Ok(())
}

/// Pure rule-generation engine: `(blocked, ifaces, protection) -> RulePlan`.
///
/// Any protection-gate violation fails the whole plan before any kernel call can happen (§5.4).
/// When an app blocks only Wi-Fi or only mobile and that interface family is currently absent, the
/// entry is recorded in `pending` so drift can materialize it once the interface appears (§5.3).
pub fn build_plan(
    blocked: &[BlockedApp],
    ifaces: &[Iface],
    protection: &ProtectionContext,
) -> Result<RulePlan> {
    let mut wifi_ifaces = Vec::new();
    let mut mobile_ifaces = Vec::new();
    for iface in ifaces {
        if !is_valid_iface_name(&iface.name) {
            continue;
        }
        match iface.kind {
            Kind::Wifi => wifi_ifaces.push(iface.name.clone()),
            Kind::Mobile => mobile_ifaces.push(iface.name.clone()),
            _ => {}
        }
    }
    wifi_ifaces.sort();
    wifi_ifaces.dedup();
    mobile_ifaces.sort();
    mobile_ifaces.dedup();

    let iface_hash = format!(
        "wifi={};mobile={}",
        wifi_ifaces.join(","),
        mobile_ifaces.join(",")
    );

    let mut ordered: Vec<&BlockedApp> = blocked
        .iter()
        .filter(|app| app.block_wifi || app.block_mobile)
        .collect();
    ordered.sort_by(|a, b| a.uid.cmp(&b.uid).then_with(|| a.package.cmp(&b.package)));

    // Validate every target first so a bad entry never produces a partial plan.
    for app in &ordered {
        validate_target(&app.package, app.uid, protection)?;
    }

    let mut rules = Vec::new();
    let mut pending = Vec::new();
    let mut seen_keys: BTreeSet<(u32, Option<String>)> = BTreeSet::new();

    let mut push_rule = |uid: u32, package: &str, iface: Option<String>| {
        if seen_keys.insert((uid, iface.clone())) {
            rules.push(Rule {
                uid,
                package: package.to_string(),
                iface,
                target: TARGET_REJECT,
            });
        }
    };

    for app in ordered {
        if app.block_wifi && app.block_mobile {
            push_rule(app.uid, &app.package, None);
            continue;
        }
        if app.block_wifi {
            if wifi_ifaces.is_empty() {
                pending.push(PendingRule {
                    package: app.package.clone(),
                    uid: app.uid,
                    kind: "wifi",
                });
            } else {
                for iface in &wifi_ifaces {
                    push_rule(app.uid, &app.package, Some(iface.clone()));
                }
            }
        }
        if app.block_mobile {
            if mobile_ifaces.is_empty() {
                pending.push(PendingRule {
                    package: app.package.clone(),
                    uid: app.uid,
                    kind: "mobile",
                });
            } else {
                for iface in &mobile_ifaces {
                    push_rule(app.uid, &app.package, Some(iface.clone()));
                }
            }
        }
    }

    Ok(RulePlan {
        rules,
        pending,
        iface_hash,
    })
}

/// One rule parsed back from `iptables -S SYSFLOW_OUT`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedRule {
    pub uid: u32,
    pub iface: Option<String>,
    pub target: String,
}

/// Parse `iptables -S SYSFLOW_OUT` output into `(uid, iface, target)` entries.
pub fn parse_chain_rules(stdout: &str) -> Vec<ParsedRule> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.first().copied() != Some("-A") || tokens.get(1).copied() != Some(CHAIN_NAME) {
            continue;
        }
        let Some(uid) = flag_value(&tokens, "--uid-owner").and_then(|v| v.parse::<u32>().ok())
        else {
            continue;
        };
        let iface = flag_value(&tokens, "-o").map(str::to_string);
        let target = flag_value(&tokens, "-j")
            .unwrap_or(TARGET_REJECT)
            .to_string();
        out.push(ParsedRule { uid, iface, target });
    }
    out
}

fn flag_value<'a>(tokens: &[&'a str], flag: &str) -> Option<&'a str> {
    let pos = tokens.iter().position(|t| *t == flag)?;
    tokens.get(pos + 1).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iface(name: &str, kind: Kind) -> Iface {
        Iface {
            name: name.to_string(),
            kind,
            up: true,
            carrier: Some(true),
            mtu: Some(1500),
            mac: None,
            speed_mbps: None,
        }
    }

    #[test]
    fn generates_wifi_only_mobile_only_and_full_block_rules() {
        let ifaces = vec![
            iface("wlan0", Kind::Wifi),
            iface("rmnet_data0", Kind::Mobile),
            iface("rmnet_data1", Kind::Mobile),
            iface("lo", Kind::Loopback),
        ];
        let blocked = vec![
            BlockedApp {
                package: "com.wifi.only".into(),
                uid: 10123,
                block_wifi: true,
                block_mobile: false,
            },
            BlockedApp {
                package: "com.mobile.only".into(),
                uid: 10124,
                block_wifi: false,
                block_mobile: true,
            },
            BlockedApp {
                package: "com.both.blocked".into(),
                uid: 10125,
                block_wifi: true,
                block_mobile: true,
            },
            BlockedApp {
                package: "com.none.blocked".into(),
                uid: 10126,
                block_wifi: false,
                block_mobile: false,
            },
        ];

        let plan = build_plan(&blocked, &ifaces, &ProtectionContext::default()).unwrap();
        assert!(plan.pending.is_empty());
        assert_eq!(plan.iface_hash, "wifi=wlan0;mobile=rmnet_data0,rmnet_data1");
        assert_eq!(plan.rules.len(), 4);

        assert_eq!(
            plan.rules[0].to_args(),
            vec![
                "-A",
                "SYSFLOW_OUT",
                "-m",
                "owner",
                "--uid-owner",
                "10123",
                "-o",
                "wlan0",
                "-j",
                "REJECT"
            ]
        );
        assert_eq!(
            plan.rules[1].to_args(),
            vec![
                "-A",
                "SYSFLOW_OUT",
                "-m",
                "owner",
                "--uid-owner",
                "10124",
                "-o",
                "rmnet_data0",
                "-j",
                "REJECT"
            ]
        );
        assert_eq!(
            plan.rules[2].to_args(),
            vec![
                "-A",
                "SYSFLOW_OUT",
                "-m",
                "owner",
                "--uid-owner",
                "10124",
                "-o",
                "rmnet_data1",
                "-j",
                "REJECT"
            ]
        );
        assert_eq!(
            plan.rules[3].to_args(),
            vec![
                "-A",
                "SYSFLOW_OUT",
                "-m",
                "owner",
                "--uid-owner",
                "10125",
                "-j",
                "REJECT"
            ]
        );
    }

    #[test]
    fn missing_interface_family_becomes_pending() {
        let ifaces = vec![iface("wlan0", Kind::Wifi)];
        let blocked = vec![BlockedApp {
            package: "com.mobile.only".into(),
            uid: 10124,
            block_wifi: false,
            block_mobile: true,
        }];

        let plan = build_plan(&blocked, &ifaces, &ProtectionContext::default()).unwrap();
        assert!(plan.rules.is_empty());
        assert_eq!(
            plan.pending,
            vec![PendingRule {
                package: "com.mobile.only".into(),
                uid: 10124,
                kind: "mobile",
            }]
        );
    }

    #[test]
    fn protection_gates_reject_system_uids_denylist_and_user_protected() {
        let ifaces = vec![iface("wlan0", Kind::Wifi)];
        let mut protection = ProtectionContext {
            default_launcher: Some("com.sec.android.app.launcher".into()),
            default_ime: Some("com.google.android.inputmethod.latin".into()),
            ..Default::default()
        };
        protection.user_protected.insert("com.bank.app".into());

        for (pkg, uid) in [
            ("com.android.shell", 2000),
            ("io.sysflow", 10200),
            ("com.android.systemui", 10050),
            ("com.sec.android.app.launcher", 10060),
            ("com.google.android.inputmethod.latin", 10070),
            ("com.bank.app", 10080),
            ("bad_pkg", 10090),
        ] {
            let err = build_plan(
                &[BlockedApp {
                    package: pkg.into(),
                    uid,
                    block_wifi: true,
                    block_mobile: false,
                }],
                &ifaces,
                &protection,
            )
            .unwrap_err();
            assert_eq!(err.code, sysflow_core::error::ErrorCode::InvalidArg);
        }
    }

    #[test]
    fn parses_iptables_chain_rules_back() {
        let output = "-N SYSFLOW_OUT\n\
            -A SYSFLOW_OUT -m owner --uid-owner 10123 -o wlan0 -j REJECT\n\
            -A SYSFLOW_OUT -m owner --uid-owner 10125 -j REJECT\n";
        let parsed = parse_chain_rules(output);
        assert_eq!(
            parsed,
            vec![
                ParsedRule {
                    uid: 10123,
                    iface: Some("wlan0".into()),
                    target: "REJECT".into(),
                },
                ParsedRule {
                    uid: 10125,
                    iface: None,
                    target: "REJECT".into(),
                },
            ]
        );
    }
}
