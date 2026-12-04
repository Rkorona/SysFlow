# Network module: paths, items and device notes

Implementation: `core/sysflow-modules/src/network/` (`mod.rs`, `counters.rs`, `route.rs`, `ifaces.rs`,
`tcpsock.rs`, `history.rs`, `dns.rs`, `probe.rs`, `tests.rs`). Protocol: `docs/protocol.md` §3.29.
Plan and delivery phases: `docs/network-module-plan.md`.

> **Status: phase 1 (telemetry) implemented 2026-11-30; phase 2 steps 4–5 (`network dns`,
> `network data-saver`) implemented 2026-12-03. Host-tested (62 network unit tests); the device
> matrix is still pending.**
> The read-only items, `network interfaces`, the hidden `network probe`, history and the
> link-change event ship, plus the Private DNS verb (read + transactional two-key write, 60 s
> cache, `mismatch` on a ROM that ignores it, `network_dns_changed` event) and the Data Saver verb
> (`cmd netpolicy` first, the `data_saver_mode` settings fallback second, cold read-back,
> `network_data_saver_changed`). The rest of phase 2 (per-UID traffic, connection list) and phase 3
> (the per-app firewall) are designed and **not** implemented.
>
> The "Device findings" section is deliberately empty: it is filled from one `network probe` run on
> the reference device (Step 1 of the plan). Everything else below is either code-verified or marked
> as unmeasured.

## Device under test

| property | value |
|---|---|
| platform | _pending probe run_ |
| probe file | `/sdcard/network-probe.json` (not yet collected) |

## What exists today

| piece | state |
|---|---|
| `network` module registered, `caps` entry | yes: supported when `/sys/class/net` or `/proc/net/dev` is readable |
| `caps` features | `interfaces`, `counters`, `link`, `sockets`, `dns`, `data_saver` (each only with its source) |
| items | readonly: `network.rx_kb`, `network.tx_kb`, `network.link`, `network.default_iface`, `network.tcp_established` |
| `in_snapshot()` | `true`: three file reads, no fork |
| verbs | `network interfaces`, `network dns` (+ `set`), `network data-saver` (+ `set on|off`), `network probe` (hidden) |
| writable items | **none**: `set` is refused by the schema (`read-only`); Private DNS is a verb |
| `config.json` | never written; no drift, no boot replay, no persisted settings |
| module state | `state/network.json` (history baseline + last seen link), `state/network-dns.json` and `state/network-data-saver.json` (60 s verb caches) |
| history | `history/network.jsonl` every 300 s (`rx_kb`, `tx_kb`, `tcp_established`) |
| events | `network_link_changed`, `network_dns_changed` (notice), `network_data_saver_changed` (info) |
| APK | 网络 page: link + interfaces + counters + a 24 h traffic curve + a Private DNS card (mode chips, hostname field) + a Data Saver switch (backend label, mismatch note) |

## Data sources

Everything in phase 1 is a single file read. The verb-only sources (P2/P3) are listed for
completeness and are **not** wired yet - the probe reports whether they exist, which is what decides
whether that phase is feasible on a given ROM.

| capability | source | fallback | when it fails |
|---|---|---|---|
| interface list | `/sys/class/net/<if>/{operstate,carrier,mtu,address,speed}` | - | that field is omitted |
| cumulative traffic | `/proc/net/dev` columns 1 and 9 | - | `rx_kb`/`tx_kb` omitted, `counters` feature gone |
| default route / link | `/proc/net/route` (destination + mask `00000000`) | `/proc/net/ipv6_route` | `link: "none"` when the table is readable, item omitted when it is not |
| addresses | `ip -o addr show` (toybox) | `/proc/net/if_inet6` (IPv6 only) | no addresses for that interface |
| established sockets | `/proc/net/tcp`, `/proc/net/tcp6` (state `01`) | - | item omitted |
| Private DNS | `settings get/put global private_dns_mode`, `... private_dns_specifier` | - | verb returns `unsupported`; `dns` feature absent |
| Data Saver | `cmd netpolicy get|set restrict-background` | `settings get|put global data_saver_mode` | verb returns `unsupported`; `data_saver` feature absent |
| _P2/P3 remaining (probe only)_ | `cmd wifi status`, `dumpsys netstats`, `iptables`/`ip6tables`/`nft` | see plan §3 | the probe's `notes` records it |

## Rules fixed now

- **`kB` is 1024 bytes.** Same unit as `storage.*`, so page-level numbers cannot disagree.
- **Loopback is excluded from the totals** but keeps its own row in `network interfaces`.
- **A missing source omits its item.** Nothing is ever reported as `0` to look complete: "no
  counter" and "no traffic" are different facts.
- **`link` comes from the interface name**, never from `dumpsys connectivity`. Prefix table:
  `wlan*`/`wifi*` → `wifi`; `rmnet*`/`ccmni*`/`pdp*`/`wwan*`/`seth*` → `mobile`; `eth*` →
  `ethernet`; `tun*`/`ppp*`/`wg*`/`ipsec*` → `vpn`; `lo` → `loopback`; anything else → `unknown`.
  A default route through `lo` is reported as `unknown` so `network.link` never grows a seventh
  value.
- **The lowest-metric default route wins**, and a route counts only with `RTF_UP` set: a phone with
  Wi-Fi and mobile data connected has two defaults and the kernel only uses one.
- **IPv6 routing is a fallback, never merged.** Mixing both tables produced an unstable `link` on a
  device whose v6 default and v4 default disagree, and the v4 table is what Android's own
  connectivity service follows.
- **The link event compares against the stored baseline**, so a daemon restart cannot swallow or
  repeat a change, and the first sample after an install only records the baseline.
- **Counter regressions are treated like a reboot**: the difference series skip one point instead of
  writing a fabricated `0`. Every module that uses cumulative counters does this.

## Items and payloads

```json
{"v":1,"ok":true,"data":{"network.rx_kb":1048576,"network.tx_kb":209715,
  "network.link":"wifi","network.default_iface":"wlan0","network.tcp_established":12}}
```

An item is present only when it could be read. A device in airplane mode reports `network.link:
"none"` and no `network.default_iface`; a device whose `/proc/net/tcp` is hidden reports no
`network.tcp_established` at all.

`network interfaces` (verb, one `ip` fork, never cached):

```json
{"v":1,"ok":true,"data":{"elapsed_ms":9,"link":"wifi","default_iface":"wlan0",
  "rx_kb":1048576,"tx_kb":209715,
  "ifaces":[
   {"name":"lo","kind":"loopback","up":true,"carrier":true,"mtu":65536,"rx_kb":3,"tx_kb":3},
   {"name":"rmnet_data0","kind":"mobile","up":true,"carrier":false,"mtu":1500,
    "rx_kb":2048,"tx_kb":1024,"addresses":["10.12.34.56/30"]},
   {"name":"wlan0","kind":"wifi","up":true,"carrier":true,"mtu":1500,"mac":"aa:bb:cc:dd:ee:ff",
    "speed_mbps":866,"rx_kb":1048576,"tx_kb":209715,
    "addresses":["192.168.1.23/24","fe80::1/64"]}]}}
```

- `speed_mbps` is dropped for a down link (the kernel answers `-1`), `mac` is dropped for an empty
  node. A randomised Wi-Fi MAC is reported exactly as the kernel prints it.
- `up` treats `operstate: unknown` as up, because loopback and several virtual drivers report that
  permanently; `carrier` carries the driver's own answer separately.

## History

`network` samples every **300 s** into `history/network.jsonl`:

| series | unit | derivation |
|---|---|---|
| `rx_kb` / `tx_kb` | kB | difference of the cumulative counters over the measured interval |
| `tcp_established` | - | instantaneous count |

`rx_kb` / `tx_kb` are **traffic per interval**, not a rate: a 5 min point of 102 400 is 100 MiB moved
in those five minutes. A client that wants kB/s divides by the interval. The first sample after a
boot (or after a counter regression) omits both series instead of writing `0`.

## Events

| event_type | category | severity | when | metadata | dedupe |
|---|---|---|---|---|---|
| `network_link_changed` | `network` | notice | default route or link kind changed | `link_before`, `link_after`, `iface_before`, `iface_after` | `network.link`, 30 s |

Emitted by the module's own sampling, from the stored baseline. Chinese label for the event type
lives in `app/src/main/kotlin/io/sysflow/feature/home/EventCopy.kt`
(`network_link_changed` → 网络连接已切换), and `python3 tools/check-events.py --check` is green.

## Running the probe (Step 1)

```sh
/data/adb/modules/sysflow/bin/sysflow network probe --pretty > /sdcard/network-probe.json
```

It reports twelve blocks and never fails as a whole; each block reports its own absence. What each
one answers:

| block | question it answers |
|---|---|
| `interfaces` | interface naming (`wlan0` / `rmnet_data0` / `ccmni0` / `pdp0` / `eth0` / `tun0`), raw `operstate`, per-interface counters |
| `counters` | `/proc/net/dev` shape, and whether any row fails to parse |
| `route` | both routing tables raw, and which default the module would pick |
| `sockets` | per-state socket counts and the rows with `uid` + `inode` (P2 needs both to name a connection's owner) |
| `wireless` | `/proc/net/wireless` (RSSI candidates, since `cmd wifi status` may be absent) |
| `ip` | whether a usable `ip` exists and how long `ip -o addr show` takes |
| `dns` | `private_dns_mode` / `private_dns_specifier` (P2 source) |
| `netpolicy` | `cmd netpolicy` + the `data_saver_mode` setting fallback (P2 source) |
| `wifi` | `cmd wifi status` (P2 source for SSID/RSSI) |
| `netstats` | `dumpsys netstats` duration, line count and size - this decides whether `network apps` is feasible within 800 ms |
| `firewall` | `iptables`/`ip6tables`/`nft` presence, `iptables -V`, whether `-m owner` loads, and the **current** filter table (does `netd` already own it?) |
| `notes` | everything that failed, in one list |

### Open questions to fill in

Each is answered by one block above; tick it off as the probe output is read.

- [ ] interface naming, and whether Wi-Fi / mobile can be told apart by name alone
- [ ] `iptables` present, version, legacy vs nft, and whether `-m owner` loads
- [ ] `ip6tables` present; is IPv6 enabled by default
- [ ] does `netd` flush the whole filter table on a network switch, or only its own chains
- [ ] `dumpsys netstats` cost and output size (the 800 ms budget)
- [ ] `cmd netpolicy` exists and what `get restrict-background` prints
- [ ] is there a `nettop` / `ss` / `netstat` (decides the connection list)
- [ ] does toybox ship `ip`
- [ ] does the cellular interface still exist while Wi-Fi is connected (decides per-interface blocking)

## Measured costs

Host measurements only; the device column is filled after the probe run.

| path | target | host | device |
|---|---|---|---|
| `probe()` (every `caps` / `snapshot` poll) | < 5 ms | `stat` of 4 paths | _pending_ |
| `collect()` in `snapshot` | < 3 ms | 3 small file reads | _pending_ |
| `network interfaces` | < 20 ms | 1 fork + 3 reads | _pending_ |
| `network probe` end to end | < 5 s | - | _pending_ (11 forks + 3 dumpsys/cmd) |

## Degradation reasons

| condition | symptom |
|---|---|
| no `/sys/class/net` and no `/proc/net/dev` | module `unsupported` |
| `/proc/net/dev` unreadable | no `counters` feature, both `*_kb` items omitted |
| no routing table readable | no `link` feature; `network interfaces` reports `link: "unknown"` |
| table readable but no default route | `link: "none"`, `network.default_iface` omitted |
| `/proc/net/tcp{,6}` unreadable | no `sockets` feature, `network.tcp_established` omitted |
| no `ip` binary / `ip` fails | IPv6-only addresses from `/proc/net/if_inet6` |
| `/proc/net/if_inet6` missing too | interfaces reported without an `addresses` key |
| `speed` node answers `-1` | `speed_mbps` omitted for that interface |
| counter regression (counter reset, driver reload) | one history point without the difference series |

## Host test tree

`network/tests.rs` builds a fake root with `proc/net/{dev,route,tcp,tcp6,wireless,if_inet6}`,
`sys/class/net/{lo,wlan0,rmnet_data0}/*` and empty `system/bin/{ip,settings,cmd,dumpsys,iptables,
ip6tables}` markers, plus a runner that records every argv and answers `ip -o addr show`,
`iptables -V|-S|-m owner --help`. Nothing starts a process.

Coverage:

- `/proc/net/dev`: both counter halves, loopback exclusion, malformed and short rows, the
  "only loopback" case.
- `/proc/net/route`: lowest-metric default, a default without a gateway, non-default and down
  routes, the IPv6 fallback, empty table → `none`.
- interface classification: every prefix family plus `unknown`, and that only the six protocol
  strings can ever reach `network.link`.
- `/proc/net/tcp{,6}`: endpoints, uid, inode, state filtering, header/broken rows, IPv6
  decompression (including "single zero group is not compressed").
- `collect`: totals, key filtering, per-table omission, airplane mode, and that `apply` is refused.
- `network interfaces`: exactly one fork, per-interface counters, address resolution, the
  `veth0@if3` form, the no-`ip` fallback and the failing-`ip` fallback.
- probe: all blocks filled, the `owner_match` inference, a ROM without iptables, and a root with
  nothing at all (still valid JSON).
- history: first sample has no deltas, second reports the interval traffic, reboot and counter
  rollover skip the deltas, the link event fires once per transition, and losing the default route
  reports `none`.

## Next steps

1. **Step 1 on the device** (this file's open questions) - run the probe and fill the matrix.
2. **Phase 2**: `network dns`, `network data-saver`, `network apps` (netstats), `network
   connections` (inode → `/proc/*/fd`). The probe already measures the sources those depend on.
3. **Phase 3** only after the `netd` coexistence question is answered on real hardware.
