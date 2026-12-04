//! Host tests for the network module.
//!
//! Everything runs against a fake root (`SYSFLOW_SYSFS_ROOT` in miniature) plus an injected command
//! runner, so no test starts a process and the parsers are exercised with the exact shapes a device
//! returns. The fixtures below are the reference device's tables, trimmed to the rows that matter.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

use std::collections::BTreeMap;

use sysflow_core::error::Error;
use sysflow_core::event::{EventFilter, EventStore};
use sysflow_core::module::{Caps, Module};
use sysflow_core::sysfs::Sysfs;

use super::*;

// ---- fixtures ---------------------------------------------------------------------------------

const DEV: &str = "Inter-|   Receive                                                |  Transmit\n \
                   face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    lo:     4000       8    0    0    0     0          0         0     4000       8    0    0    0     0       0          0\n wlan0:  1048576     100    0    0    0     0          0         0   209715      50    0    0    0     0       0          0\nrmnet_data0:  2048       2    0    0    0     0          0         0     1024       1    0    0    0     0       0          0\n";

const ROUTE: &str =
    "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
                     wlan0\t00000000\t0102A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
                     rmnet_data0\t00000000\t00000000\t0001\t0\t0\t700\t00000000\t0\t0\t0\n\
                     wlan0\t0002A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n";

const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 0402A8C0:C350 0101A8C0:01BB 01 00000000:00000000 02:00000064 00000000  10123        0 22222 2\n\
   1: 0402A8C0:C351 0101A8C0:01BB 06 00000000:00000000 02:00000064 00000000  10123        0 0 2\n\
   2: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 11111 1\n";

const TCP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 00000000000000000000000001000000:1F90 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 33333 1\n";

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sysflow-network-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A fake device: three interfaces, both routing tables, both socket tables and the helper binaries.
fn fixture(name: &str) -> (PathBuf, NetworkModule) {
    let root = temp(name);
    write(&root, "proc/net/dev", DEV);
    write(&root, "proc/net/route", ROUTE);
    write(&root, "proc/net/tcp", TCP);
    write(&root, "proc/net/tcp6", TCP6);
    write(&root, "proc/net/if_inet6", "");
    write(
        &root,
        "proc/net/wireless",
        "Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE\n \
         face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22\n \
         wlan0: 0000   56.  -54.  -89.       0      0      0      0      0        0\n",
    );
    write(&root, "sys/class/net/wlan0/operstate", "up\n");
    write(&root, "sys/class/net/wlan0/carrier", "1\n");
    write(&root, "sys/class/net/wlan0/mtu", "1500\n");
    write(&root, "sys/class/net/wlan0/address", "aa:bb:cc:dd:ee:ff\n");
    write(&root, "sys/class/net/wlan0/speed", "866\n");
    write(&root, "sys/class/net/rmnet_data0/operstate", "up\n");
    write(&root, "sys/class/net/rmnet_data0/carrier", "0\n");
    write(&root, "sys/class/net/rmnet_data0/mtu", "1500\n");
    write(&root, "sys/class/net/rmnet_data0/address", "");
    write(&root, "sys/class/net/rmnet_data0/speed", "-1\n");
    write(&root, "sys/class/net/lo/operstate", "unknown\n");
    write(&root, "sys/class/net/lo/carrier", "1\n");
    write(&root, "sys/class/net/lo/mtu", "65536\n");
    write(&root, "sys/class/net/lo/address", "00:00:00:00:00:00\n");
    write(&root, "system/bin/ip", "");
    write(&root, "system/bin/settings", "");
    write(&root, "system/bin/cmd", "");
    write(&root, "system/bin/dumpsys", "");
    write(&root, "system/bin/iptables", "");
    write(&root, "system/bin/ip6tables", "");
    let module = NetworkModule::with_state_dir(Sysfs::new(&root), root.join("state"));
    (root, module)
}

/// `ip -o addr show`, as a device that is on Wi-Fi prints it.
const IP_ADDR: &str = "1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever preferred_lft forever\n\
2: wlan0    inet 192.168.1.23/24 brd 192.168.1.255 scope global wlan0\\       valid_lft forever preferred_lft forever\n\
3: wlan0    inet6 fe80::1234:5678/64 scope link \\       valid_lft forever preferred_lft forever\n\
4: rmnet_data0    inet 10.12.34.56/30 scope global rmnet_data0\\       valid_lft forever preferred_lft forever\n";

/// `ip route get 1.1.1.1` on the fixture: the kernel would send traffic out of `wlan0`.
const IP_ROUTE_GET: &str =
    "1.1.1.1 via 192.168.1.1 dev wlan0 table wlan0 src 192.168.1.23 uid 0\n    cache mtu 1500 \n";

/// Records every argv it is asked to run, so a test can assert what was forked.
struct Runner {
    calls: RefCell<Vec<Vec<String>>>,
    ip: std::result::Result<String, String>,
}

impl Runner {
    fn new(ip: std::result::Result<String, String>) -> Self {
        Runner {
            calls: RefCell::new(Vec::new()),
            ip,
        }
    }

    fn run(
        &self,
        exe: &str,
        args: &[&str],
        _timeout: Duration,
    ) -> std::result::Result<String, Error> {
        let mut call = vec![exe.to_string()];
        call.extend(args.iter().map(|arg| arg.to_string()));
        self.calls.borrow_mut().push(call.clone());
        match args {
            // `ip route get` — the authoritative egress lookup (see `route::parse_egress`).
            ["route", "get", "1.1.1.1"] | ["ip", "route", "get", "1.1.1.1"] => match &self.ip {
                Ok(_) => Ok(IP_ROUTE_GET.to_string()),
                Err(_) => Err(Error::io("ip route get exited with 1".to_string())),
            },
            ["-o", "addr", "show"] | ["ip", "-o", "addr", "show"] => match &self.ip {
                Ok(text) => Ok(text.clone()),
                Err(error) => Err(Error::io(error.clone())),
            },
            // Enough of `iptables -V` / `-S` / owner help for the probe tests.
            ["-V"] => Ok("iptables v1.8.7 (legacy)\n".to_string()),
            ["-m", "owner", "--help"] => Ok("owner match options:\n\
                                             [!] --uid-owner userid\n"
                .to_string()),
            ["-S"] => Ok("-P INPUT ACCEPT\n\
                          -P OUTPUT ACCEPT\n\
                          -N fw_OUTPUT\n\
                          -A OUTPUT -j fw_OUTPUT\n"
                .to_string()),
            ["-S", "OUTPUT"] => Ok("-P OUTPUT ACCEPT\n-A OUTPUT -j fw_OUTPUT\n".to_string()),
            _ => Err(Error::io(format!("unexpected: {args:?}"))),
        }
    }

    fn called(&self) -> usize {
        self.calls.borrow().len()
    }
}

// ---- probe and schema -------------------------------------------------------------------------

#[test]
fn probe_reports_the_sources_it_found() {
    let (_root, module) = fixture("probe-caps");
    let caps: Caps = module.probe();
    assert!(caps.supported, "reason: {:?}", caps.reason);
    for feature in ["interfaces", "counters", "link", "sockets", "dns"] {
        assert!(
            caps.features.iter().any(|item| item == feature),
            "missing {feature}: {:?}",
            caps.features
        );
    }
}

#[test]
fn probe_only_advertises_data_saver_when_a_backend_exists() {
    let (root, module) = fixture("probe-saver");
    assert!(module.probe().features.iter().any(|f| f == "data_saver"));
    std::fs::remove_file(root.join("system/bin/cmd")).unwrap();
    std::fs::remove_file(root.join("system/bin/settings")).unwrap();
    assert!(!module.probe().features.iter().any(|f| f == "data_saver"));
}

#[test]
fn probe_only_advertises_dns_when_settings_exists() {
    let (root, module) = fixture("probe-no-settings");
    assert!(module.probe().features.iter().any(|f| f == "dns"));
    std::fs::remove_file(root.join("system/bin/settings")).unwrap();
    assert!(!module.probe().features.iter().any(|f| f == "dns"));
}

#[test]
fn an_empty_root_is_unsupported_rather_than_empty_values() {
    let root = temp("empty");
    let module = NetworkModule::new(Sysfs::new(&root));
    let caps = module.probe();
    assert!(!caps.supported);
    assert!(!module.schema().supported);
}

#[test]
fn schema_items_distinguish_phase_one_readonly_and_firewall_persisted() {
    let (_root, module) = fixture("schema");
    let schema = module.schema();
    assert!(schema.supported);
    let ids: Vec<&str> = schema.items.iter().map(|item| item.id.as_str()).collect();
    for id in [
        RX_KB,
        TX_KB,
        LINK,
        DEFAULT_IFACE,
        TCP_ESTABLISHED,
        FIREWALL_ENABLED,
        FIREWALL_BLOCK_WIFI,
        FIREWALL_BLOCK_MOBILE,
    ] {
        assert!(ids.contains(&id), "missing {id}");
    }
    for item in &schema.items {
        if item.id.starts_with("network.firewall.") {
            assert!(item.persist, "{} must be persisted", item.id);
            assert_eq!(item.ty, sysflow_core::schema::ItemType::Bool);
        } else {
            assert!(!item.persist, "{} must not be persisted", item.id);
            assert_eq!(item.ty, sysflow_core::schema::ItemType::Readonly);
        }
    }
    assert_eq!(schema.items[0].unit.as_deref(), Some("kB"));
}

// ---- collect ----------------------------------------------------------------------------------

#[test]
fn collect_reports_totals_without_loopback_and_the_default_route() {
    let (_root, module) = fixture("collect");
    let value = module.collect(None).unwrap();
    // wlan0 + rmnet_data0, loopback excluded.
    assert_eq!(value[RX_KB], json!(1024 + 2));
    assert_eq!(value[TX_KB], json!(204 + 1));
    assert_eq!(value[LINK], json!("wifi"));
    assert_eq!(value[DEFAULT_IFACE], json!("wlan0"));
    // One ESTABLISHED row in tcp, none in tcp6 (its only row is LISTEN).
    assert_eq!(value[TCP_ESTABLISHED], json!(1));
}

#[test]
fn collect_honours_a_key_subset() {
    let (_root, module) = fixture("collect-keys");
    let keys = vec![LINK.to_string()];
    let value = module.collect(Some(&keys)).unwrap();
    assert_eq!(value, json!({ LINK: "wifi" }));
}

#[test]
fn a_missing_table_omits_its_item_instead_of_reporting_zero() {
    let root = temp("partial");
    // Only the counter table exists: link and sockets have no source.
    write(&root, "proc/net/dev", DEV);
    let module = NetworkModule::new(Sysfs::new(&root));
    let value = module.collect(None).unwrap();
    assert!(value.get(RX_KB).is_some());
    assert!(value.get(LINK).is_none());
    assert!(value.get(DEFAULT_IFACE).is_none());
    assert!(value.get(TCP_ESTABLISHED).is_none());
}

#[test]
fn no_default_route_is_reported_as_none() {
    let root = temp("airplane");
    write(
        &root,
        "proc/net/route",
        "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n",
    );
    let module = NetworkModule::new(Sysfs::new(&root));
    let value = module.collect(None).unwrap();
    assert_eq!(value[LINK], json!("none"));
    assert!(
        value.get(DEFAULT_IFACE).is_none(),
        "no route means no interface, not an empty string"
    );
}

#[test]
fn empty_apply_is_rejected_with_invalid_arg() {
    let (_root, module) = fixture("apply");
    let err = module.apply(&serde_json::Map::new()).unwrap_err();
    assert_eq!(err.code, sysflow_core::error::ErrorCode::InvalidArg);
}

// ---- network interfaces -----------------------------------------------------------------------

#[test]
fn interfaces_payloads_classify_count_and_resolve_addresses() {
    let (_root, module) = fixture("interfaces");
    let runner = Runner::new(Ok(IP_ADDR.to_string()));
    let value = module.interfaces_with(&|exe, args, timeout| runner.run(exe, args, timeout));
    assert_eq!(value["link"], "wifi");
    assert_eq!(value["default_iface"], "wlan0");
    assert!(value["elapsed_ms"].as_u64().is_some());
    // Two forks: the address list and the egress lookup. Both belong to the verb, never to
    // `snapshot`.
    assert_eq!(runner.called(), 2, "address list + egress");
    // The legacy main tables say Wi-Fi too, and the authoritative lookup agrees here.
    assert_eq!(value["egress"]["iface"], "wlan0");
    assert_eq!(value["egress"]["kind"], "wifi");

    let ifaces = value["ifaces"].as_array().unwrap();
    let names: Vec<&str> = ifaces
        .iter()
        .map(|iface| iface["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["lo", "rmnet_data0", "wlan0"]);

    let wlan = &ifaces[2];
    assert_eq!(wlan["kind"], "wifi");
    assert_eq!(wlan["up"], true);
    assert_eq!(wlan["carrier"], true);
    assert_eq!(wlan["mtu"], 1500);
    assert_eq!(wlan["speed_mbps"], 866);
    assert_eq!(wlan["rx_kb"], 1024);
    assert_eq!(
        wlan["addresses"],
        json!(["192.168.1.23/24", "fe80::1234:5678/64"])
    );

    let rmnet = &ifaces[1];
    assert_eq!(rmnet["kind"], "mobile");
    assert_eq!(rmnet["carrier"], false);
    assert!(
        rmnet.get("speed_mbps").is_none(),
        "a down link reports -1, which is not a speed"
    );
    // The interface has an empty `address` node, so no MAC is claimed.
    assert!(rmnet.get("mac").is_none());

    assert_eq!(ifaces[0]["kind"], "loopback");
}

#[test]
fn without_an_ip_binary_addresses_fall_back_to_ipv6_only() {
    let (root, _) = fixture("interfaces-fallback");
    std::fs::remove_file(root.join("system/bin/ip")).unwrap();
    write(
        &root,
        "proc/net/if_inet6",
        "00000000000000000000000001000000 01 80 10 80       lo\n\
         0000000000000000FFFF00000100007F 02 40 00 00  wlan0\n",
    );
    let module = NetworkModule::new(Sysfs::new(&root));
    let runner = Runner::new(Err("no ip".to_string()));
    let value = module.interfaces_with(&|exe, args, timeout| runner.run(exe, args, timeout));
    assert_eq!(runner.called(), 0, "no binary, no fork");
    let ifaces = value["ifaces"].as_array().unwrap();
    let wlan = ifaces
        .iter()
        .find(|iface| iface["name"] == "wlan0")
        .unwrap();
    assert_eq!(wlan["addresses"], json!(["::ffff:7f00:1/64"]));
}

#[test]
fn a_failing_ip_fork_falls_back_instead_of_failing_the_verb() {
    let (_root, module) = fixture("interfaces-ipfails");
    let runner = Runner::new(Err("ip exited with 1".to_string()));
    let value = module.interfaces_with(&|exe, args, timeout| runner.run(exe, args, timeout));
    assert_eq!(
        runner.called(),
        2,
        "both forks failed, neither aborts the verb"
    );
    assert!(
        value.get("egress").is_none(),
        "no route answer means no egress, not a guessed one"
    );
    let ifaces = value["ifaces"].as_array().unwrap();
    // /proc/net/if_inet6 is empty in the fixture, so no addresses are claimed at all.
    assert!(ifaces.iter().all(|iface| iface.get("addresses").is_none()));
}

#[test]
fn the_egress_parser_reads_the_kernels_answer() {
    // The real mobile-only answer (2026-12-04): the v4 egress is rmnet_data0, while the legacy v6
    // main table pointed at rmnet_data1 — two different interfaces for two families.
    assert_eq!(
        route::parse_egress(
            "1.1.1.1 via 10.119.14.60 dev rmnet_data0 table rmnet_data0 src 10.119.14.59 uid 0 \n    cache mtu 1400 \n"
        )
        .as_deref(),
        Some("rmnet_data0")
    );
    assert_eq!(
        route::parse_egress("1.1.1.1 dev wlan0 src 192.168.43.139 uid 0").as_deref(),
        Some("wlan0")
    );
    assert_eq!(route::parse_egress("unreachable 1.1.1.1"), None);
    assert_eq!(route::parse_egress(""), None);
    assert_eq!(route::parse_egress("1.1.1.1 dev"), None);
}

#[test]
fn ip_output_is_parsed_per_interface() {
    let parsed = parse_ip_addr(IP_ADDR);
    assert_eq!(
        parsed.get("wlan0").unwrap(),
        &vec![
            "192.168.1.23/24".to_string(),
            "fe80::1234:5678/64".to_string()
        ]
    );
    assert_eq!(
        parsed.get("rmnet_data0").unwrap(),
        &vec!["10.12.34.56/30".to_string()]
    );
    // A paired veth reports `name@ifindex`; the index is not part of the name.
    let paired = parse_ip_addr("5: veth0@if3    inet 10.0.0.1/32 scope global veth0\n");
    assert_eq!(
        paired.get("veth0").unwrap(),
        &vec!["10.0.0.1/32".to_string()]
    );
}

// ---- probe ------------------------------------------------------------------------------------

#[test]
fn probe_fills_every_block_and_answers_the_firewall_questions() {
    let (_root, module) = fixture("probe");
    let runner = Runner::new(Ok(IP_ADDR.to_string()));
    let value = probe::run_with(&module.fs, &|exe, args, timeout| {
        runner.run(exe, args, timeout)
    });

    assert_eq!(value["counters"]["supported"], true);
    assert_eq!(value["counters"]["totals"]["rx_kb"], 1026);
    assert_eq!(value["route"]["link"]["kind"], "wifi");
    assert_eq!(value["route"]["link"]["iface"], "wlan0");
    assert_eq!(value["sockets"]["established"], 1);
    assert_eq!(value["sockets"]["by_state"]["LISTEN"], 2);
    assert_eq!(value["interfaces"]["supported"], true);
    assert_eq!(value["wireless"]["supported"], true);
    assert_eq!(value["ip"]["available"], true);

    let firewall = &value["firewall"];
    assert_eq!(firewall["available"], true);
    assert_eq!(firewall["ipv6"], true);
    assert_eq!(
        firewall["owner_match"], true,
        "the help output mentions uid-owner"
    );
    assert_eq!(
        firewall["blocks"]["iptables"]["filter"]["excerpt"][3],
        "-A OUTPUT -j fw_OUTPUT"
    );
    // The probe also reports the P2 sources even though they are not implemented yet.
    assert_eq!(value["dns"]["available"], true);
    assert_eq!(value["netpolicy"]["available"], true);
    assert_eq!(
        value["netstats"]["available"], false,
        "the stub has no netstats"
    );
    assert!(value["notes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|note| note.as_str().unwrap().contains("dumpsys netstats failed")));
}

#[test]
fn a_rom_without_iptables_says_so_instead_of_pretending() {
    let (root, module) = fixture("probe-noiptables");
    std::fs::remove_file(root.join("system/bin/iptables")).unwrap();
    std::fs::remove_file(root.join("system/bin/ip6tables")).unwrap();
    let runner = Runner::new(Ok(IP_ADDR.to_string()));
    let value = probe::run_with(&module.fs, &|exe, args, timeout| {
        runner.run(exe, args, timeout)
    });
    assert_eq!(value["firewall"]["available"], false);
    assert!(value["notes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|note| note.as_str().unwrap().contains("firewall (P3)")));
}

#[test]
fn probe_never_fails_when_every_source_is_missing() {
    let root = temp("probe-bare");
    let fs = Sysfs::new(&root);
    let runner = Runner::new(Err("nothing".to_string()));
    let value = probe::run_with(&fs, &|exe, args, timeout| runner.run(exe, args, timeout));
    // Every block reports its own absence and the document is still valid JSON.
    assert_eq!(value["counters"]["supported"], false);
    assert_eq!(value["sockets"]["supported"], false);
    assert_eq!(value["firewall"]["available"], false);
    assert!(!value["notes"].as_array().unwrap().is_empty());
}

#[test]
fn socket_sample_keeps_the_inode_needed_to_find_the_owner_process() {
    let (_root, module) = fixture("probe-sockets");
    let runner = Runner::new(Ok(IP_ADDR.to_string()));
    let value = probe::run_with(&module.fs, &|exe, args, timeout| {
        runner.run(exe, args, timeout)
    });
    let sample: &Vec<Value> = value["sockets"]["sample"].as_array().unwrap();
    assert_eq!(sample[0]["inode"], 22222);
    assert_eq!(sample[0]["uid"], 10123);
    assert_eq!(sample[0]["state"], "ESTABLISHED");
}

// ---- private DNS (P2 step 4) -------------------------------------------------------------------

/// A `settings` stub: serves `get`/`put`/`delete global <key>` from an in-memory map, records every
/// argv and can be told to fail or silently ignore one key's write.
struct DnsSettings {
    calls: RefCell<Vec<Vec<String>>>,
    values: RefCell<BTreeMap<String, String>>,
    fail_put: Option<&'static str>,
    ignore_put: Option<&'static str>,
}

impl DnsSettings {
    fn new(pairs: &[(&str, &str)]) -> Self {
        DnsSettings {
            calls: RefCell::new(Vec::new()),
            values: RefCell::new(
                pairs
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
            ),
            fail_put: None,
            ignore_put: None,
        }
    }

    fn failing(key: &'static str) -> Self {
        let mut settings = DnsSettings::new(&[(dns::KEY_MODE, "off")]);
        settings.fail_put = Some(key);
        settings
    }

    fn ignoring(key: &'static str) -> Self {
        let mut settings = DnsSettings::new(&[(dns::KEY_MODE, "off")]);
        settings.ignore_put = Some(key);
        settings
    }

    fn run(
        &self,
        exe: &str,
        args: &[&str],
        _timeout: Duration,
    ) -> std::result::Result<String, Error> {
        let mut call = vec![exe.to_string()];
        call.extend(args.iter().map(|arg| arg.to_string()));
        self.calls.borrow_mut().push(call);
        match args {
            ["get", "global", key] => Ok(self
                .values
                .borrow()
                .get(*key)
                .cloned()
                .unwrap_or_else(|| "null".to_string())),
            ["put", "global", key, value] => {
                if self.fail_put == Some(*key) {
                    return Err(Error::io(format!("settings put {key} failed: exit 1")));
                }
                if self.ignore_put != Some(*key) {
                    self.values
                        .borrow_mut()
                        .insert(key.to_string(), value.to_string());
                }
                Ok(String::new())
            }
            ["delete", "global", key] => {
                self.values.borrow_mut().remove(*key);
                Ok(String::new())
            }
            _ => Err(Error::io(format!("unexpected: {args:?}"))),
        }
    }

    fn runner(
        &self,
    ) -> impl Fn(&str, &[&str], Duration) -> std::result::Result<String, Error> + '_ {
        move |exe, args, timeout| self.run(exe, args, timeout)
    }

    /// Only the writes, as `<key>=<value>` strings, in the order they were attempted.
    fn writes(&self) -> Vec<String> {
        self.calls
            .borrow()
            .iter()
            .filter_map(|call| match call.get(1).map(String::as_str) {
                Some("put") => Some(format!("{}={}", call[3], call[4])),
                Some("delete") => Some(format!("-{}", call[3])),
                _ => None,
            })
            .collect()
    }

    fn reads(&self) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|call| call.get(1).map(String::as_str) == Some("get"))
            .count()
    }
}

fn dns_events(store: &EventStore) -> Vec<sysflow_core::event::SystemEvent> {
    store
        .list(EventFilter {
            limit: 20,
            ascending: true,
            module: Some("network"),
            ..Default::default()
        })
        .expect("event list")
}

#[test]
fn dns_reads_the_mode_and_the_hostname() {
    let (_root, module) = fixture("dns-get");
    let settings = DnsSettings::new(&[
        (dns::KEY_MODE, "hostname"),
        (dns::KEY_SPECIFIER, "dns.example.com"),
    ]);
    let value = dns::run(&module.fs, None, &settings.runner()).unwrap();
    assert_eq!(value["mode"], json!("hostname"));
    assert_eq!(value["hostname"], json!("dns.example.com"));
    assert_eq!(value["source"], json!("settings"));
    assert_eq!(
        value["supported_modes"],
        json!(["off", "opportunistic", "hostname"])
    );
    assert_eq!(value["cached"], json!(false));
}

#[test]
fn dns_treats_the_literal_null_as_unset() {
    let (_root, module) = fixture("dns-null");
    let settings = DnsSettings::new(&[(dns::KEY_MODE, "null"), (dns::KEY_SPECIFIER, "")]);
    let value = dns::run(&module.fs, None, &settings.runner()).unwrap();
    assert_eq!(value["mode"], Value::Null);
    assert!(value.get("hostname").is_none());
}

#[test]
fn dns_get_answers_the_second_call_from_the_cache() {
    let (root, module) = fixture("dns-cache");
    let state = root.join("state");
    let settings = DnsSettings::new(&[(dns::KEY_MODE, "opportunistic")]);
    let run = settings.runner();
    let first = dns::run(&module.fs, Some(&state), &run).unwrap();
    assert_eq!(first["cached"], json!(false));
    let reads = settings.reads();
    let second = dns::run(&module.fs, Some(&state), &run).unwrap();
    assert_eq!(second["cached"], json!(true));
    assert_eq!(settings.reads(), reads, "a cached read must not fork");
}

#[test]
fn dns_set_writes_the_hostname_before_the_mode() {
    let (_root, module) = fixture("dns-set");
    let settings = DnsSettings::new(&[(dns::KEY_MODE, "off")]);
    let value = dns::set(
        &module.fs,
        None,
        None,
        &settings.runner(),
        "hostname",
        Some("dns.example.com"),
    )
    .unwrap();
    assert_eq!(
        settings.writes(),
        vec![
            "private_dns_specifier=dns.example.com".to_string(),
            "private_dns_mode=hostname".to_string(),
        ]
    );
    assert_eq!(value["mode"], json!("hostname"));
    assert_eq!(value["hostname"], json!("dns.example.com"));
    assert_eq!(value["mode_before"], json!("off"));
    assert!(value.get("mismatch").is_none());
}

#[test]
fn dns_set_rolls_the_hostname_back_when_the_mode_write_fails() {
    let (_root, module) = fixture("dns-rollback");
    let settings = DnsSettings::failing(dns::KEY_MODE);
    let error = dns::set(
        &module.fs,
        None,
        None,
        &settings.runner(),
        "hostname",
        Some("dns.example.com"),
    )
    .unwrap_err();
    assert!(error.to_string().contains("private_dns_mode"), "{error}");
    // The specifier was never set before, so rolling it back means deleting the key.
    assert_eq!(
        settings.writes(),
        vec![
            "private_dns_specifier=dns.example.com".to_string(),
            "private_dns_mode=hostname".to_string(),
            "-private_dns_specifier".to_string(),
        ]
    );
}

#[test]
fn dns_set_reports_a_mismatch_when_the_rom_ignores_the_write() {
    let (_root, module) = fixture("dns-ignored");
    let settings = DnsSettings::ignoring(dns::KEY_MODE);
    let value = dns::set(&module.fs, None, None, &settings.runner(), "hostname", None)
        .map(|_| ())
        .unwrap_err();
    assert!(value.to_string().contains("hostname"), "{value}");

    // With a hostname the write is legal but the ROM still reports `off`: mismatch, not success.
    let settings = DnsSettings::ignoring(dns::KEY_MODE);
    let value = dns::set(
        &module.fs,
        None,
        None,
        &settings.runner(),
        "hostname",
        Some("dns.example.com"),
    )
    .unwrap();
    assert_eq!(value["mode"], json!("off"));
    assert_eq!(value["mismatch"], json!(true));
}

#[test]
fn dns_rejects_bad_hostnames_before_writing_anything() {
    let (_root, module) = fixture("dns-invalid");
    let long = "a".repeat(dns::MAX_HOSTNAME + 1);
    for hostname in [
        "",
        "dns example.com",
        "dns/example",
        "dns.example.com:53",
        long.as_str(),
    ] {
        let settings = DnsSettings::new(&[(dns::KEY_MODE, "off")]);
        let error = dns::set(
            &module.fs,
            None,
            None,
            &settings.runner(),
            "hostname",
            Some(hostname),
        )
        .unwrap_err();
        assert_eq!(error.code.as_str(), "invalid_arg", "{hostname:?}");
        assert!(settings.calls.borrow().is_empty(), "{hostname:?} forked");
    }
}

#[test]
fn dns_rejects_a_hostname_with_a_non_hostname_mode() {
    let (_root, module) = fixture("dns-mode-hostname");
    let settings = DnsSettings::new(&[(dns::KEY_MODE, "off")]);
    let error = dns::set(
        &module.fs,
        None,
        None,
        &settings.runner(),
        "off",
        Some("dns.example.com"),
    )
    .unwrap_err();
    assert_eq!(error.code.as_str(), "invalid_arg");
    assert!(settings.calls.borrow().is_empty());
}

#[test]
fn dns_rejects_an_unknown_mode() {
    let (_root, module) = fixture("dns-mode-unknown");
    let settings = DnsSettings::new(&[(dns::KEY_MODE, "off")]);
    let error = dns::set(&module.fs, None, None, &settings.runner(), "auto", None).unwrap_err();
    assert_eq!(error.code.as_str(), "invalid_arg");
    assert!(settings.calls.borrow().is_empty());
}

#[test]
fn dns_emits_one_event_only_when_the_mode_actually_changes() {
    let (root, module) = fixture("dns-events");
    let journal = EventStore::new(&root);
    let settings = DnsSettings::new(&[(dns::KEY_MODE, "off")]);
    let run = settings.runner();

    dns::set(
        &module.fs,
        None,
        Some(&journal),
        &run,
        "hostname",
        Some("dns.example.com"),
    )
    .unwrap();
    let events = dns_events(&journal);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].event_type, "network_dns_changed");
    assert_eq!(events[0].severity, "notice");

    // Writing the same values again is not a change, so it must not produce a second event.
    dns::set(
        &module.fs,
        None,
        Some(&journal),
        &run,
        "hostname",
        Some("dns.example.com"),
    )
    .unwrap();
    assert_eq!(dns_events(&journal).len(), 1);
}

// ---- data saver (P2 step 5) --------------------------------------------------------------------

/// `cmd netpolicy` + `settings` stub. `restrict` is what the policy manager answers; `fail_set`,
/// `ignore_set` and `ignore_settings` inject the ways a ROM can misbehave.
struct SaverRunner {
    calls: RefCell<Vec<Vec<String>>>,
    restrict: RefCell<bool>,
    fail_set: bool,
    ignore_set: bool,
    ignore_settings: bool,
    setting: RefCell<Option<String>>,
}

impl SaverRunner {
    fn new(restrict: bool) -> Self {
        SaverRunner {
            calls: RefCell::new(Vec::new()),
            restrict: RefCell::new(restrict),
            fail_set: false,
            ignore_set: false,
            ignore_settings: false,
            setting: RefCell::new(None),
        }
    }

    fn failing_set() -> Self {
        SaverRunner {
            fail_set: true,
            ..SaverRunner::new(false)
        }
    }

    fn ignoring_set() -> Self {
        SaverRunner {
            ignore_set: true,
            ..SaverRunner::new(false)
        }
    }

    fn run(
        &self,
        exe: &str,
        args: &[&str],
        _timeout: Duration,
    ) -> std::result::Result<String, Error> {
        let mut call = vec![exe.to_string()];
        call.extend(args.iter().map(|arg| arg.to_string()));
        self.calls.borrow_mut().push(call);
        match args {
            ["netpolicy", "get", "restrict-background"] => {
                Ok(format!("Restrict background: {}\n", self.restrict.borrow()))
            }
            ["netpolicy", "set", "restrict-background", value] => {
                if self.fail_set {
                    return Err(Error::io("cmd netpolicy set failed: exit 1"));
                }
                if !self.ignore_set {
                    *self.restrict.borrow_mut() = *value == "true";
                }
                Ok(String::new())
            }
            ["get", "global", key] if *key == data_saver::KEY_DATA_SAVER => Ok(self
                .setting
                .borrow()
                .clone()
                .unwrap_or_else(|| "null".to_string())),
            ["put", "global", key, value] if *key == data_saver::KEY_DATA_SAVER => {
                if !self.ignore_settings {
                    *self.setting.borrow_mut() = Some(value.to_string());
                }
                Ok(String::new())
            }
            _ => Err(Error::io(format!("unexpected: {args:?}"))),
        }
    }

    fn runner(
        &self,
    ) -> impl Fn(&str, &[&str], Duration) -> std::result::Result<String, Error> + '_ {
        move |exe, args, timeout| self.run(exe, args, timeout)
    }

    fn verbs(&self) -> Vec<String> {
        self.calls
            .borrow()
            .iter()
            .map(|call| call[1..].join(" "))
            .collect()
    }
}

/// A root with `cmd` and `settings`; `with_cmd(false)` drops `cmd netpolicy` from the picture.
fn saver_root(name: &str, with_cmd: bool) -> (PathBuf, NetworkModule) {
    let (root, module) = fixture(name);
    if !with_cmd {
        std::fs::remove_file(root.join("system/bin/cmd")).unwrap();
    }
    (root, module)
}

#[test]
fn data_saver_reads_the_policy_manager_first() {
    let (_root, module) = saver_root("saver-get", true);
    let runner = SaverRunner::new(true);
    let value = data_saver::run(&module.fs, None, &runner.runner()).unwrap();
    assert_eq!(value["enabled"], json!(true));
    assert_eq!(value["source"], json!("cmd netpolicy"));
    assert_eq!(value["cached"], json!(false));
}

#[test]
fn data_saver_falls_back_to_the_settings_key() {
    let (_root, module) = saver_root("saver-settings", false);
    let runner = SaverRunner::new(true);
    *runner.setting.borrow_mut() = Some("enabled".to_string());
    let value = data_saver::run(&module.fs, None, &runner.runner()).unwrap();
    assert_eq!(value["enabled"], json!(true));
    assert_eq!(value["source"], json!("settings"));
}

#[test]
fn data_saver_treats_a_missing_key_as_off() {
    let (_root, module) = saver_root("saver-unset", false);
    let runner = SaverRunner::new(true);
    let value = data_saver::run(&module.fs, None, &runner.runner()).unwrap();
    assert_eq!(value["enabled"], json!(false));
}

#[test]
fn data_saver_set_verifies_with_a_cold_read() {
    let (_root, module) = saver_root("saver-set", true);
    let runner = SaverRunner::new(true);
    let value = data_saver::set(&module.fs, None, None, &runner.runner(), false).unwrap();
    assert_eq!(value["enabled"], json!(false));
    assert_eq!(value["before"], json!(true));
    assert_eq!(value["source"], json!("cmd netpolicy"));
    assert!(value.get("mismatch").is_none());
    assert_eq!(
        runner.verbs(),
        vec![
            "netpolicy get restrict-background",
            "netpolicy set restrict-background false",
            "netpolicy get restrict-background",
        ]
    );
}

#[test]
fn data_saver_set_falls_back_when_the_policy_manager_ignores_it() {
    let (_root, module) = saver_root("saver-fallback", true);
    let runner = SaverRunner::ignoring_set();
    let value = data_saver::set(&module.fs, None, None, &runner.runner(), true).unwrap();
    assert_eq!(value["enabled"], json!(true), "{value}");
    assert_eq!(value["source"], json!("settings"));
    assert!(value.get("cmd_error").is_some(), "{value}");
}

#[test]
fn data_saver_set_reports_a_mismatch_when_both_backends_ignore_it() {
    let (_root, module) = saver_root("saver-mismatch", true);
    let mut runner = SaverRunner::ignoring_set();
    runner.ignore_settings = true;
    let value = data_saver::set(&module.fs, None, None, &runner.runner(), true).unwrap();
    assert_eq!(value["enabled"], json!(false));
    assert_eq!(value["mismatch"], json!(true));
}

#[test]
fn data_saver_set_survives_a_failing_policy_manager() {
    let (_root, module) = saver_root("saver-fail", true);
    let runner = SaverRunner::failing_set();
    let value = data_saver::set(&module.fs, None, None, &runner.runner(), true).unwrap();
    assert_eq!(value["source"], json!("settings"));
    assert_eq!(value["enabled"], json!(true));
}

#[test]
fn data_saver_get_answers_the_second_call_from_the_cache() {
    let (root, module) = saver_root("saver-cache", true);
    let state = root.join("state");
    let runner = SaverRunner::new(true);
    let run = runner.runner();
    data_saver::run(&module.fs, Some(&state), &run).unwrap();
    let forks = runner.verbs().len();
    let second = data_saver::run(&module.fs, Some(&state), &run).unwrap();
    assert_eq!(second["cached"], json!(true));
    assert_eq!(runner.verbs().len(), forks, "a cached read must not fork");
}

#[test]
fn data_saver_emits_one_event_only_when_the_switch_changes() {
    let (root, module) = saver_root("saver-events", true);
    let journal = EventStore::new(&root);
    let runner = SaverRunner::new(true);
    let run = runner.runner();

    data_saver::set(&module.fs, None, Some(&journal), &run, false).unwrap();
    let events: Vec<_> = journal
        .list(EventFilter {
            limit: 20,
            ascending: true,
            module: Some("network"),
            ..Default::default()
        })
        .unwrap()
        .into_iter()
        .filter(|event| event.event_type == "network_data_saver_changed")
        .collect();
    assert_eq!(events.len(), 1, "{events:?}");

    // Already off: the write is a no-op and must not be repeated as an event.
    data_saver::set(&module.fs, None, Some(&journal), &run, false).unwrap();
    let events: Vec<_> = journal
        .list(EventFilter {
            limit: 20,
            ascending: true,
            module: Some("network"),
            ..Default::default()
        })
        .unwrap()
        .into_iter()
        .filter(|event| event.event_type == "network_data_saver_changed")
        .collect();
    assert_eq!(events.len(), 1);
}

// ---- probe: findings from the reference run (2026-12-04) ---------------------------------------

/// A runner whose `-m owner --help` prints the generic usage first and the owner options at the
/// very end — exactly what iptables 1.8.11 does. The probe used to search only the 20-line excerpt
/// and therefore reported `-m owner` as unavailable on a device where it works.
struct LongHelpRunner;

impl LongHelpRunner {
    fn run(
        &self,
        _exe: &str,
        args: &[&str],
        _timeout: Duration,
    ) -> std::result::Result<String, Error> {
        match args {
            ["-m", "owner", "--help"] => {
                let mut text = String::from("iptables v1.8.11 (legacy)\n\nUsage: ...\n");
                for _ in 0..40 {
                    text.push_str("  --append  -A chain\n");
                }
                text.push_str("owner match options:\n[!] --uid-owner userid\n");
                Ok(text)
            }
            ["-V"] | ["-S"] | ["-S", "OUTPUT"] => Ok(String::new()),
            _ => Err(Error::io(format!("unexpected: {args:?}"))),
        }
    }
}

#[test]
fn owner_match_is_detected_beyond_the_excerpt_window() {
    let (_root, module) = fixture("probe-owner-long");
    let runner = LongHelpRunner;
    let value = probe::run_with(&module.fs, &|exe, args, timeout| {
        runner.run(exe, args, timeout)
    });
    assert_eq!(value["firewall"]["owner_match"], json!(true));
    assert_eq!(
        value["firewall"]["blocks"]["iptables"]["owner_match"]["found"],
        json!(true)
    );
    let notes: Vec<&str> = value["notes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        !notes.iter().any(|note| note.contains("uid-owner")),
        "{notes:?}"
    );
}

#[test]
fn netstats_keeps_a_sample_of_per_uid_rows() {
    let (_root, module) = fixture("probe-netstats-uid");
    let runner = |_exe: &str, args: &[&str], _timeout: Duration| match args {
        ["netstats"] => Ok("Active interfaces:\n  iface=rmnet_data0\nUID stats:\n  \
             st=1732000000000 rb=1024 rp=8 tb=2048 tp=16 uid=10123 set=DEFAULT|\n  \
             st=1732000000000 rb=0 rp=0 tb=0 tp=0 uid=1000 set=FOREGROUND|\n"
            .to_string()),
        _ => Err(Error::io(format!("unexpected: {args:?}"))),
    };
    let value = probe::run_with(&module.fs, &runner);
    let rows = value["netstats"]["uid_lines"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{value}");
    assert!(rows[0].as_str().unwrap().contains("uid=10123"), "{value}");
}

#[test]
fn data_saver_reads_the_actual_netpolicy_wording() {
    let (_root, module) = saver_root("saver-wording", true);
    let runner = |_exe: &str, args: &[&str], _timeout: Duration| match args {
        ["netpolicy", "get", "restrict-background"] => {
            Ok("Restrict background status: disabled\n".to_string())
        }
        _ => Err(Error::io(format!("unexpected: {args:?}"))),
    };
    let value = data_saver::run(&module.fs, None, &runner).unwrap();
    assert_eq!(value["enabled"], json!(false));
    assert_eq!(value["source"], json!("cmd netpolicy"));
}

#[test]
fn dns_reports_the_provider_of_an_opportunistic_mode() {
    // Reference device: mode=opportunistic with a NextDNS specifier — the "Automatic" provider must
    // not be hidden just because the mode is not `hostname`.
    let (_root, module) = fixture("dns-opportunistic");
    let settings = DnsSettings::new(&[
        (dns::KEY_MODE, "opportunistic"),
        (dns::KEY_SPECIFIER, "b6b267.dns.nextdns.io"),
    ]);
    let value = dns::run(&module.fs, None, &settings.runner()).unwrap();
    assert_eq!(value["mode"], json!("opportunistic"));
    assert_eq!(value["hostname"], json!("b6b267.dns.nextdns.io"));
}

#[test]
fn dns_set_accepts_a_provider_for_the_opportunistic_mode() {
    let (_root, module) = fixture("dns-set-opportunistic");
    let settings = DnsSettings::new(&[(dns::KEY_MODE, "off")]);
    let value = dns::set(
        &module.fs,
        None,
        None,
        &settings.runner(),
        "opportunistic",
        Some("b6b267.dns.nextdns.io"),
    )
    .unwrap();
    assert_eq!(value["mode"], json!("opportunistic"));
    assert_eq!(value["hostname"], json!("b6b267.dns.nextdns.io"));
    assert_eq!(
        settings.writes(),
        vec![
            "private_dns_specifier=b6b267.dns.nextdns.io".to_string(),
            "private_dns_mode=opportunistic".to_string(),
        ]
    );
}

#[test]
fn parse_socket_inode_handles_valid_and_invalid_targets() {
    assert_eq!(
        connections::parse_socket_inode("socket:[22222]"),
        Some(22222)
    );
    assert_eq!(connections::parse_socket_inode("pipe:[123]"), None);
    assert_eq!(connections::parse_socket_inode("socket:[abc]"), None);
    assert_eq!(connections::parse_socket_inode("/dev/null"), None);
}

#[cfg(unix)]
#[test]
fn connections_maps_socket_inodes_to_pids_and_packages() {
    use std::os::unix::fs::symlink;

    let (root, module) = fixture("connections-map");
    let data_dir = root.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();

    // Add one ESTABLISHED IPv6 socket alongside the existing v4 ESTABLISHED socket.
    write(
        &root,
        "proc/net/tcp6",
        "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
         0: 00000000000000000000000001000000:1F90 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 33333 1\n\
         1: 00000000000000000000000001000000:C352 00000000000000000000000001000000:01BB 01 00000000:00000000 00:00000000 00000000  1000        0 44444 1\n",
    );

    // Package list maps uid 10123 -> com.example.app.
    write(
        &root,
        "data/system/packages.list",
        "com.example.app 10123 0 /data/user/0/com.example.app default:targetSdkVersion=35 none 0 0\n",
    );

    let fd_dir = root.join("proc/8123/fd");
    std::fs::create_dir_all(&fd_dir).unwrap();
    symlink("socket:[22222]", fd_dir.join("14")).unwrap();
    symlink("/dev/null", fd_dir.join("15")).unwrap();

    let value = connections::run(&module.fs, Some(&data_dir), 50, 1200).unwrap();
    assert_eq!(value["partial"], json!(false));
    assert_eq!(value["limit"], json!(50));
    assert_eq!(value["total_established"], json!(2));
    assert_eq!(value["other_sockets"], json!(3));

    let rows = value["connections"].as_array().unwrap();
    assert_eq!(rows.len(), 2);

    assert_eq!(rows[0]["proto"], json!("tcp"));
    assert_eq!(rows[0]["state"], json!("ESTABLISHED"));
    assert_eq!(rows[0]["uid"], json!(10123));
    assert_eq!(rows[0]["package"], json!("com.example.app"));
    assert_eq!(rows[0]["pid"], json!(8123));

    assert_eq!(rows[1]["proto"], json!("tcp6"));
    assert_eq!(rows[1]["uid"], json!(1000));
    assert!(rows[1]["package"].is_null());
    assert!(rows[1]["pid"].is_null());
}

#[test]
fn connections_respects_limit() {
    let (root, module) = fixture("connections-limit");
    write(
        &root,
        "proc/net/tcp6",
        "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
         0: 00000000000000000000000001000000:C352 00000000000000000000000001000000:01BB 01 00000000:00000000 00:00000000 00000000  1000        0 44444 1\n",
    );
    let value = connections::run(&module.fs, None, 1, 1200).unwrap();
    assert_eq!(value["limit"], json!(1));
    assert_eq!(value["total_established"], json!(2));
    assert_eq!(value["connections"].as_array().unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
fn connections_marks_partial_when_budget_is_exhausted() {
    use std::os::unix::fs::symlink;

    let (root, module) = fixture("connections-budget");
    let fd_dir = root.join("proc/8123/fd");
    std::fs::create_dir_all(&fd_dir).unwrap();
    symlink("socket:[22222]", fd_dir.join("14")).unwrap();

    let value = connections::run(&module.fs, None, 50, 0).unwrap();
    assert_eq!(value["partial"], json!(true));
    assert!(value["connections"][0]["pid"].is_null());
}

#[test]
fn connections_fails_unsupported_when_proc_tcp_is_missing() {
    let dir = temp("connections-missing");
    let fs = Sysfs::new(dir);
    let err = connections::run(&fs, None, 50, 1200).unwrap_err();
    assert_eq!(err.code, sysflow_core::error::ErrorCode::Unsupported);
}

// ---- P3 Step 8: firewall execution, rollback, drift & off ------------------------------------

#[derive(Default)]
struct TableState {
    has_chain: bool,
    has_jump: bool,
    rules: Vec<String>,
}

struct IptablesStub {
    v4: RefCell<TableState>,
    v6: RefCell<TableState>,
    fail_on_uid: RefCell<Option<String>>,
    silent_noop: RefCell<bool>,
}

impl IptablesStub {
    fn new() -> Self {
        IptablesStub {
            v4: RefCell::new(TableState::default()),
            v6: RefCell::new(TableState::default()),
            fail_on_uid: RefCell::new(None),
            silent_noop: RefCell::new(false),
        }
    }

    fn simulate_netd_flush(&self) {
        self.v4.borrow_mut().has_jump = false;
        self.v4.borrow_mut().rules.clear();
    }

    fn runner(&self) -> impl Fn(&str, &[&str], Duration) -> sysflow_core::Result<String> + '_ {
        move |exe, args, _timeout| {
            let mut table = if exe.ends_with("ip6tables") {
                self.v6.borrow_mut()
            } else {
                self.v4.borrow_mut()
            };

            match args {
                ["-S", chain] => {
                    if !table.has_chain {
                        return Err(Error::io("iptables: No chain/target/match by that name."));
                    }
                    let mut out = format!("-N {chain}\n");
                    for rule in &table.rules {
                        out.push_str(rule);
                        out.push('\n');
                    }
                    Ok(out)
                }
                ["-N", _chain] => {
                    if table.has_chain {
                        return Err(Error::io("iptables: Chain already exists."));
                    }
                    table.has_chain = true;
                    Ok(String::new())
                }
                ["-F", _chain] => {
                    if !table.has_chain {
                        return Err(Error::io("iptables: No chain/target/match by that name."));
                    }
                    table.rules.clear();
                    Ok(String::new())
                }
                ["-X", _chain] => {
                    if !table.has_chain {
                        return Err(Error::io("iptables: No chain/target/match by that name."));
                    }
                    table.has_chain = false;
                    table.rules.clear();
                    Ok(String::new())
                }
                ["-C", "OUTPUT", "-j", _chain] => {
                    if table.has_jump {
                        Ok(String::new())
                    } else {
                        Err(Error::io(
                            "iptables: Bad rule (does a matching rule exist in that chain?).",
                        ))
                    }
                }
                ["-A", "OUTPUT", "-j", _chain] => {
                    table.has_jump = true;
                    Ok(String::new())
                }
                ["-D", "OUTPUT", "-j", _chain] => {
                    if table.has_jump {
                        table.has_jump = false;
                        Ok(String::new())
                    } else {
                        Err(Error::io("iptables: Bad rule"))
                    }
                }
                ["-A", chain, ..] if *chain == firewall::CHAIN_NAME => {
                    if let Some(bad_uid) = self.fail_on_uid.borrow().as_deref() {
                        if args.contains(&bad_uid) {
                            return Err(Error::io("iptables: simulated kernel failure"));
                        }
                    }
                    if !*self.silent_noop.borrow() {
                        table.rules.push(args.join(" "));
                    }
                    Ok(String::new())
                }
                _ => Err(Error::io(format!("unexpected iptables args: {args:?}"))),
            }
        }
    }
}

fn firewall_fixture(name: &str) -> (PathBuf, PathBuf, NetworkModule) {
    let (root, _module) = fixture(name);
    let data_dir = root.join("data");
    let state_dir = data_dir.join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    write(
        &root,
        "data/system/packages.list",
        "com.wifi.only 10123 0 /data/user/0/com.wifi.only default:targetSdkVersion=35 none 0 0\n\
         com.mobile.only 10124 0 /data/user/0/com.mobile.only default:targetSdkVersion=35 none 0 0\n",
    );
    let module = NetworkModule::with_state_dir(Sysfs::new(&root), &state_dir);
    (root, data_dir, module)
}

#[test]
fn firewall_apply_syncs_v4_v6_reads_back_from_kernel_and_emits_event() {
    let (_root, data_dir, module) = firewall_fixture("fw-apply");
    let stub = IptablesStub::new();

    let mut req = serde_json::Map::new();
    req.insert(FIREWALL_ENABLED.into(), json!(true));
    req.insert(FIREWALL_BLOCK_WIFI.into(), json!({ "com.wifi.only": true }));
    req.insert(
        FIREWALL_BLOCK_MOBILE.into(),
        json!({ "com.mobile.only": true }),
    );

    let applied = module.apply_with(&req, &stub.runner()).unwrap();
    assert!(applied.mismatch.is_empty());
    assert_eq!(applied.applied[FIREWALL_ENABLED], json!(true));
    assert_eq!(
        applied.applied[FIREWALL_BLOCK_WIFI],
        json!({ "com.wifi.only": true })
    );
    assert_eq!(
        applied.applied[FIREWALL_BLOCK_MOBILE],
        json!({ "com.mobile.only": true })
    );

    let status =
        firewall_exec::status_with(&module.fs, Some(&data_dir.join("state")), &stub.runner())
            .unwrap();
    assert_eq!(status["enabled"], json!(true));
    assert_eq!(status["synced"], json!(true));
    assert_eq!(status["jump_installed"], json!(true));
    assert_eq!(status["rules"]["v4"], json!(2));
    assert_eq!(status["rules"]["v6"], json!(2));

    let events = EventStore::new(&data_dir)
        .list(EventFilter {
            module: Some("network"),
            limit: 10,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type, "network_firewall_applied");
}

#[test]
fn firewall_failure_rolls_back_to_previous_rules_and_emits_error_event() {
    let (_root, data_dir, module) = firewall_fixture("fw-rollback");
    let stub = IptablesStub::new();

    // First apply a valid rule set.
    let mut initial = serde_json::Map::new();
    initial.insert(FIREWALL_ENABLED.into(), json!(true));
    initial.insert(FIREWALL_BLOCK_WIFI.into(), json!({ "com.wifi.only": true }));
    module.apply_with(&initial, &stub.runner()).unwrap();

    // Next apply fails on uid 10124 during append: must roll back to the 1 existing rule (10123).
    *stub.fail_on_uid.borrow_mut() = Some("10124".to_string());
    let mut second = serde_json::Map::new();
    second.insert(FIREWALL_ENABLED.into(), json!(true));
    second.insert(
        FIREWALL_BLOCK_MOBILE.into(),
        json!({ "com.mobile.only": true }),
    );
    assert!(module.apply_with(&second, &stub.runner()).is_err());

    *stub.fail_on_uid.borrow_mut() = None;
    assert_eq!(stub.v4.borrow().rules.len(), 1);
    assert!(stub.v4.borrow().rules[0].contains("10123"));

    let events = EventStore::new(&data_dir)
        .list(EventFilter {
            module: Some("network"),
            limit: 10,
            ..Default::default()
        })
        .unwrap();
    assert!(events
        .iter()
        .any(|e| e.event_type == "network_firewall_failed"));
}

#[test]
fn firewall_silent_noop_is_caught_by_readback_and_rolled_back() {
    let (_root, _data_dir, module) = firewall_fixture("fw-silent-noop");
    let stub = IptablesStub::new();
    *stub.silent_noop.borrow_mut() = true;

    let mut req = serde_json::Map::new();
    req.insert(FIREWALL_ENABLED.into(), json!(true));
    req.insert(FIREWALL_BLOCK_WIFI.into(), json!({ "com.wifi.only": true }));
    let err = module.apply_with(&req, &stub.runner()).unwrap_err();
    assert!(err.to_string().contains("read-back mismatch"));
    assert!(!stub.v4.borrow().has_chain);
    assert!(!stub.v4.borrow().has_jump);
}

#[test]
fn firewall_drift_detects_netd_flush_and_resync_restores_rules() {
    let (_root, data_dir, module) = firewall_fixture("fw-drift");
    let stub = IptablesStub::new();

    let mut req = serde_json::Map::new();
    req.insert(FIREWALL_ENABLED.into(), json!(true));
    req.insert(FIREWALL_BLOCK_WIFI.into(), json!({ "com.wifi.only": true }));
    module.apply_with(&req, &stub.runner()).unwrap();

    assert!(module.drift_with(&req, &stub.runner()).unwrap().is_empty());

    // Simulate external flush of jump/rules.
    stub.simulate_netd_flush();
    let drifted = module.drift_with(&req, &stub.runner()).unwrap();
    assert!(!drifted.is_empty());

    let resynced = firewall_exec::resync_with(
        &module.fs,
        Some(&data_dir.join("state")),
        None,
        &stub.runner(),
    )
    .unwrap();
    assert_eq!(resynced["synced"], json!(true));
    assert_eq!(resynced["rules"]["v4"], json!(1));
}

#[test]
fn firewall_off_always_succeeds_even_when_already_empty() {
    let (_root, data_dir, module) = firewall_fixture("fw-off");
    let stub = IptablesStub::new();

    let off = firewall_exec::off_with(
        &module.fs,
        Some(&data_dir.join("state")),
        None,
        &stub.runner(),
    )
    .unwrap();
    assert_eq!(off["enabled"], json!(false));
    assert_eq!(off["jump_removed"], json!(true));
}

#[test]
fn firewall_unblocking_app_reads_back_false_without_mismatch_and_clears_drift() {
    let (_root, data_dir, module) = firewall_fixture("fw-unblock");
    let stub = IptablesStub::new();

    // Block com.mobile.only.
    let mut block_req = serde_json::Map::new();
    block_req.insert(FIREWALL_ENABLED.into(), json!(true));
    block_req.insert(
        FIREWALL_BLOCK_MOBILE.into(),
        json!({ "com.mobile.only": true }),
    );
    let first = module.apply_with(&block_req, &stub.runner()).unwrap();
    assert!(first.mismatch.is_empty());

    // Now unblock com.mobile.only via `false`: must read back `false` with zero mismatch so
    // `config.json` updates and daemon `drift` does not re-block the app.
    let mut unblock_req = serde_json::Map::new();
    unblock_req.insert(
        FIREWALL_BLOCK_MOBILE.into(),
        json!({ "com.mobile.only": false }),
    );
    let second = module.apply_with(&unblock_req, &stub.runner()).unwrap();
    assert!(second.mismatch.is_empty());
    assert_eq!(
        second.applied[FIREWALL_BLOCK_MOBILE],
        json!({ "com.mobile.only": false })
    );

    let mut persisted = block_req.clone();
    persisted.insert(
        FIREWALL_BLOCK_MOBILE.into(),
        json!({ "com.mobile.only": false }),
    );
    assert!(module
        .drift_with(&persisted, &stub.runner())
        .unwrap()
        .is_empty());
    assert!(!stub.v4.borrow().has_jump);

    let status =
        firewall_exec::status_with(&module.fs, Some(&data_dir.join("state")), &stub.runner())
            .unwrap();
    assert_eq!(status["enabled"], json!(false));
}
