# Network module: paths, items and device notes

Implementation: `core/sysflow-modules/src/network/` (`mod.rs`, `counters.rs`, `route.rs`, `ifaces.rs`,
`tcpsock.rs`, `connections.rs`, `history.rs`, `dns.rs`, `data_saver.rs`, `probe.rs`, `tests.rs`). Protocol: `docs/protocol.md` §3.29.
Plan and delivery phases: `docs/network-module-plan.md`.

> **Status: phase 1 (telemetry) implemented 2026-11-30; phase 2 steps 4–5 (`network dns`,
> `network data-saver`) implemented 2026-12-03; phase 2 step 6 (`network connections`) implemented
> 2026-12-04. Host-tested (73 network unit tests). The first device
> probe ran on 2026-12-04 and is recorded below; one open item remains (see "Open items").**
> The read-only items, `network interfaces`, the hidden `network probe`, history and the
> link-change event ship, plus the Private DNS verb (read + transactional two-key write, 60 s
> cache, `mismatch` on a ROM that ignores it, `network_dns_changed` event), the Data Saver verb
> (`cmd netpolicy` first, the `data_saver_mode` settings fallback second, cold read-back,
> `network_data_saver_changed`), and `network connections` (bounded `/proc/<pid>/fd` inode-to-PID
> scan + package resolution). `network apps` is blocked on this ROM (`dumpsys netstats` has no
> per-UID byte table) and phase 3 (the per-app firewall) is designed and **not** implemented.
>
> The "Device findings" section is deliberately empty: it is filled from one `network probe` run on
> the reference device (Step 1 of the plan). Everything else below is either code-verified or marked
> as unmeasured.

## Device under test

| property | value |
|---|---|
| platform | Android 16, Samsung build (the display reference device; the probe does not record the model) |
| interfaces | 45 (`wlan0`, `p2p0`, `wifi-aware0`, `rmnet_data0..13`, `rmnet_ipa0`, `epdg0..13`, `dummy0`, `ifb0/1`, `gre0`, `gretap0`, `erspan0`, `sit0`, `ip6*`, `tunl0`, `lo`) |
| default route | IPv6 only: `rmnet_data1` metric 1024; the v4 main table had **no** default |
| probe file | `network-probe.json` (42 759 bytes, 2026-12-04) |

## Device findings (2026-12-04)

Measured, not assumed. Blocks the run could not settle are listed under "Open items".

1. **A modem exposes 45 interfaces, 39 of them noise.** `epdg0..13`, `gre0`, `gretap0`, `erspan0`,
   `sit0`, `ip6*`, `ifb0/1`, `dummy0` and most `rmnet_data*` are down with no address and no traffic.
   Only `dummy0`, `lo`, `rmnet_data0/1/8` and `rmnet_ipa0` are up. Prefix classification still holds
   (`rmnet*` → mobile, `wlan*`/`wifi-aware*` → wifi, `tun*` → vpn, `lo` → loopback, the rest →
   unknown), but the verb cannot list all 45 rows in a phone UI: the APK keeps the active ones and
   counts the rest.
2. **The default route here is IPv6-only.** `/proc/net/route` carried a single non-default row
   (`rmnet_data0`, mask `FCFFFFFF`); `/proc/net/ipv6_route` had the default (`rmnet_data1`, metric
   1024). The module's IPv6 fallback is therefore not theoretical — without it `network.link` would
   be `none` on this device while mobile data is up. `network.default_iface` = `rmnet_data1`.
3. **`iptables` is v1.8.11 (legacy), v4 and v6, no `nft`.** The filter table already holds 110 rules
   and the chains of every other owner on the device (`fw_*`, `bw_*`, `oem_*`, `tetherctrl_*`, `st_*`,
   `firewall_f`, plus third-party-looking `block_*`). `OUTPUT` already has seven jumps and no
   `SYSFLOW_OUT`. P3 must therefore add exactly one jump and never touch those chains.
4. **`-m owner` is available — the first probe lied about it.** `iptables -m owner --help` prints
   the generic usage first and the owner options at line ~70; the probe checked only its 20-line
   excerpt and reported `-m owner` unavailable. The fixed probe (full-stdout search) confirms it on
   both tables: `[!] --uid-owner userid[-userid]      Match local UID` (iptables 9 ms, ip6tables 8 ms).
   P3's core mechanism exists on this ROM.
5. **`dumpsys netstats` is cheap (19–22 ms, 363–383 lines, ~16 KB) but carries no per-UID bytes on
   this ROM.** The full dump (2026-12-04, `tmp/netstats.txt`) has `Active interfaces`, `Active UID
   interfaces` (counts only: `{uid=1000,package=android}=908`), an empty `Dev stats`, `Xt stats` per
   *network* (`st/rb/rp/tb/tp` per ident), BPF map contents and factory logs — no `UID stats`
   section. So `network apps` cannot be built from this dump; per §4.5 of the plan it reports
   `available:false` with that reason, and Step 6 starts with `network connections` (feasible: every
   `/proc/net/tcp{,6}` row has `uid` + `inode`).
6. **`cmd netpolicy` works and prints a different wording than assumed:**
   `Restrict background status: disabled`. `cmd netpolicy help` exits 255 (no help subcommand), so
   the verb must not depend on it. The `data_saver_mode` settings fallback read `null` (never set).
   The tolerant `parse_bool` already handles `disabled`/`enabled`, and now has a test for this exact
   string.
7. **Private DNS on this device is `opportunistic` with a provider specifier**
   (`private_dns_specifier=<provider>.dns.nextdns.io`, both reads 23–25 ms). Android's "Automatic"
   mode carries the specifier too, so the module now reports `hostname` for `opportunistic` as well
   and `network dns set --mode opportunistic --hostname …` is accepted.
8. **Wi-Fi, second run:** connected to `WIFI-8205` (RSSI −39, 144 Mbps, `192.168.43.139`), `wlan0`
   up with carrier, and **cellular stays up next to it** (`rmnet_data1`, `rmnet_data8`). The
   `cmd wifi status` text is parseable (`Wifi is connected to "<SSID>"` plus a `WifiInfo:` line with
   SSID/BSSID/RSSI/link speed), 24 ms. Per-interface blocking therefore has to name the interface
   (`-o wlan0` / `-o rmnet*`); "mobile is gone while Wi-Fi is up" is false.
9. **The legacy main tables are not the current link.** Measured both ways: with Wi-Fi connected the
   v4 main table held only `wlan0`'s subnet route while the v6 main table still had `rmnet_data1` as
   default; mobile-only, the v6 main table again named `rmnet_data1` while the kernel sent v4 traffic
   out of **`rmnet_data0`** (`ip route get 1.1.1.1` → `dev rmnet_data0 src 10.119.14.59`). `ip rule`
   on this ROM is mark-based (`15040`/`16000`/`17000`/`22040` per uid/mark, ending at `32000
   unreachable`) with **no `main` lookup at all**, so `/proc/net/route{,6}` cannot be authoritative.
   Decision: the items stay the cheap fork-free main-table view (documented in §3.29), and
   `network interfaces` gained `egress` — `ip route get 1.1.1.1` parsed to `{iface, kind}` — as the
   authoritative answer. Confirmed with Wi-Fi connected on 2026-12-04: `ip route get 1.1.1.1` →
   `dev wlan0 … src 192.168.43.139`, while both main tables still had no Wi-Fi default; `ip rule`
   gained the matching `wlan0` tables and per-uid `lookup wlan0` rules. The v6 lookup answered
   nothing over that Wi-Fi (no IPv6 path), which is why the verb reports the v4 egress and the probe
   records both. The probe run in `tmp/` predates the `egress` block, so the raw route dump is the
   evidence; a later run records it automatically.
10. **Sockets are readable and cheap**: 114–173 rows, 72–107 `ESTABLISHED`, with `uid` and `inode`
    in every row — enough for `network connections` (Step 6) to map inode → pid → package.
11. **`ip -o addr show` works** (`/system/bin/ip`, 11 ms, 4 interfaces with addresses), so
    `network interfaces` does not fall back to `/proc/net/if_inet6` on this ROM.

## Open items (second probe run)

- [x] re-run `network probe` with **Wi-Fi connected** — done 2026-12-04 (findings §8–§9)
- [x] confirm `firewall.owner_match` is now `true` and the matched line contains `uid-owner` — done
- [x] settle the **egress** source for `network.link` / `network.default_iface` — done:
      `network interfaces.egress` from `ip route get` (findings §9)
- [x] `dumpsys netstats`: does the dump carry per-UID byte counters? — no; `network apps` stays
      `available:false`, Step 6 continues with `network connections` (findings §5)
- [x] confirm the Wi-Fi egress — `ip route get 1.1.1.1` → `wlan0` (findings §9); the probe's own
      `egress` block lands on the next run of the rebuilt binary
- [x] whether `netd` flushes the filter table on a network switch (needs `iptables -S` before/after a
      Wi-Fi ↔ mobile switch) — **confirmed 2026-12-04**: `netd` does **not** flush `filter` or
      remove unknown user chains; both v4 and v6 `SYSFLOW_TEST` chains and their
      `-m owner --uid-owner 99999 -j RETURN` rules survived a switch intact. P3 is cleared to
      proceed with `SYSFLOW_OUT` + `iptables -C` drift check as designed.

## What exists today

| piece | state |
|---|---|
| `network` module registered, `caps` entry | yes: supported when `/sys/class/net` or `/proc/net/dev` is readable |
| `caps` features | `interfaces`, `counters`, `link`, `sockets`, `dns`, `data_saver` (each only with its source) |
| items | readonly: `network.rx_kb`, `network.tx_kb`, `network.link`, `network.default_iface`, `network.tcp_established` |
| `in_snapshot()` | `true`: three file reads, no fork |
| verbs | `network interfaces`, `network dns` (+ `set`), `network data-saver` (+ `set on|off`), `network connections` (`--limit`, `--budget-ms`), `network probe` (hidden) |
| writable items | **none**: `set` is refused by the schema (`read-only`); Private DNS is a verb |
| `config.json` | never written; no drift, no boot replay, no persisted settings |
| module state | `state/network.json` (history baseline + last seen link), `state/network-dns.json` and `state/network-data-saver.json` (60 s verb caches) |
| history | `history/network.jsonl` every 300 s (`rx_kb`, `tx_kb`, `tcp_established`) |
| events | `network_link_changed`, `network_dns_changed` (notice), `network_data_saver_changed` (info) |
| APK | 网络 page: link + interfaces + counters + a 24 h traffic curve + a Private DNS card (mode chips, hostname field) + a Data Saver switch (backend label, mismatch note) + 活动连接 sub-screen |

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

It reports thirteen blocks and never fails as a whole; each block reports its own absence. What each
one answers:

| block | question it answers |
|---|---|
| `interfaces` | interface naming (`wlan0` / `rmnet_data0` / `ccmni0` / `pdp0` / `eth0` / `tun0`), raw `operstate`, per-interface counters |
| `counters` | `/proc/net/dev` shape, and whether any row fails to parse |
| `route` | both routing tables raw, and which default the module would pick |
| `sockets` | per-state socket counts and the rows with `uid` + `inode` (P2 needs both to name a connection's owner) |
| `wireless` | `/proc/net/wireless` (RSSI candidates, since `cmd wifi status` may be absent) |
| `ip` | whether a usable `ip` exists and how long `ip -o addr show` takes |
| `egress` | `ip route get` for a v4 and a v6 public address, plus the parsed egress interface (the authoritative current link, findings §9) |
| `dns` | `private_dns_mode` / `private_dns_specifier` (P2 source) |
| `netpolicy` | `cmd netpolicy` + the `data_saver_mode` setting fallback (P2 source) |
| `wifi` | `cmd wifi status` (P2 source for SSID/RSSI) |
| `netstats` | `dumpsys netstats` duration, line count and size - this decides whether `network apps` is feasible within 800 ms |
| `firewall` | `iptables`/`ip6tables`/`nft` presence, `iptables -V`, whether `-m owner` loads, and the **current** filter table (does `netd` already own it?) |
| `notes` | everything that failed, in one list |

### Open questions to fill in

Each is answered by one block above; tick it off as the probe output is read.

- [x] interface naming, and whether Wi-Fi / mobile can be told apart by name alone — yes, by prefix;
      45 interfaces, only 6 active (see findings §1)
- [x] `iptables` present, version, legacy vs nft, and whether `-m owner` loads — v1.8.11 legacy, v4+v6,
      owner match pending one re-run with the fixed probe (findings §4)
- [x] `ip6tables` present; is IPv6 enabled by default — yes, and the default route here was IPv6-only
      (findings §2)
- [x] does `netd` flush the whole filter table on a network switch, or only its own chains —
      only its own chains; custom chain + `-m owner` rule survived v4 and v6 switches intact (2026-12-04)
- [x] `dumpsys netstats` cost and output size — 19 ms / 363 lines / 15.7 KB (findings §5)
- [x] `cmd netpolicy` exists and what `get restrict-background` prints — `Restrict background status:
      disabled` (findings §6)
- [x] is there a `nettop` / `ss` / `netstat` — not needed: `/proc/net/tcp{,6}` carries uid + inode
      (findings §9)
- [x] does toybox ship `ip` — `/system/bin/ip` works, 11 ms (findings §10)
- [ ] does the cellular interface still exist while Wi-Fi is connected (decides per-interface blocking)

## Measured costs

Host measurements only; the device column is filled after the probe run.

| path | target | host | device (2026-12-04) |
|---|---|---|---|
| `probe()` (every `caps` / `snapshot` poll) | < 5 ms | `stat` of 4 paths | not timed (stat only) |
| `collect()` in `snapshot` | < 3 ms | 3 small file reads | not timed (file reads only) |
| `network interfaces` | < 30 ms | 2 forks + 3 reads | `ip -o addr show` 11 ms + `ip route get` |
| `iptables -S` (probe) | < 100 ms | stub | 10 ms (110 rules) |
| `settings get global private_dns_*` | < 300 ms | stub | 23–25 ms per key |
| `cmd netpolicy get restrict-background` | < 300 ms | stub | 14 ms |
| `dumpsys netstats` | < 800 ms | stub | 19 ms (363 lines, 15.7 KB) |
| `network probe` end to end | < 5 s | - | ~0.3 s (11 forks incl. dumpsys/netstats) |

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
