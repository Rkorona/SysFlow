# SysFlow protocol v1

The module binary `sysflow` is the only writer of system state and config. The APK and
the WebUI only call this CLI and parse its JSON.

Binary path on device: `/data/adb/modules/sysflow/bin/sysflow`
Data directory: `/data/adb/sysflow/` (`config.json`, `log/`, `events/`, and module state). The Root module owns the event journal; the APK keeps a Room mirror for fast local display/query only.

## 1. Conventions

- Output is one JSON document on stdout. `--pretty` formats it for humans (global flag).
- Exit code: `0` ok, `1` the command failed (`ok:false`), `2` bad command line (also `ok:false`).
- Units are fixed by the protocol; modules normalise sysfs units:

| quantity | unit |
|---|---|
| frequency | kHz |
| temperature | 0.1 °C (integer, `420` = 42.0 °C) |
| voltage / current / power | mV / mA / mW |
| memory / storage sizes | kB |
| time | Unix seconds (timestamps), seconds (durations) |

- Item ids are `<module>.<name>` (`cpu.online`). Values for `bool_list` are arrays of `0`/`1`.
- Unknown JSON fields must be ignored by clients; new fields are only ever added.

## 2. Envelope

```json
{"v":1,"ok":true,"data":{}}
```

```json
{"v":1,"ok":false,"error":{"code":"unsupported","msg":"…"}}
```

`error.detail` (optional object) may carry extra context.

| code | meaning | UI behaviour |
|---|---|---|
| `unsupported` | device/kernel does not offer this | hide the feature |
| `permission` | no root / SELinux denied | guide to root / module status |
| `invalid_arg` | bad module, key or value | revert the control, show message |
| `busy` | resource or config lock in use | retry shortly |
| `io` | read/write failed | show message, link to log |
| `safe_mode` | tuning disabled by the safety state (safe mode or rescue marker); `msg` names the real cause | read-only banner + "exit safe mode" |

## 3. Commands

```text
sysflow version
sysflow caps
sysflow snapshot
sysflow check
sysflow info
sysflow <module> schema
sysflow <module> get [--keys a,b]
sysflow <module> set '<json>' [--persist]
sysflow <module> reset
sysflow cpu rebaseline
sysflow reset --all
sysflow history <module> [--since 24h] [--step 5m]
sysflow battery apps [--limit N] [--refresh]
sysflow battery health [--refresh]
sysflow wakelock held [--refresh]
sysflow wakelock apps [--limit N] [--refresh]
sysflow wakelock wakeup [--refresh]
sysflow mem apps [--limit N] [--refresh]
sysflow mem breakdown [--refresh]
sysflow mem probe
sysflow display probe
sysflow apply-boot [--no-delay]
sysflow boot-confirm
sysflow boot status | configure [--enabled true|false] [--delay <seconds>]
sysflow safe-mode status | clear
sysflow recovery status | restore | clear | clear-corrupt
sysflow daemon start | stop | status | configure [--enabled true|false] [--interval <2..120>]
sysflow daemon run
sysflow enforce
sysflow note <message>
sysflow event emit --module <id> --category <id> --type <id> --title <text> [--severity info|notice|warning|error|critical] [--message <text>] [--metadata <json>] [--dedupe-key <id>]
sysflow event list [--limit 100] [--after-ms <timestamp> --after-id <id>] [--before-ms <timestamp> --before-id <id>] [--ascending] [--module <id>] [--category <id>] [--severity <level>]
sysflow event prune [--retention-days 30] [--max-events 5000]
sysflow event clear --all
sysflow log [--tail 200]
```

`enforce` and `daemon run` are hidden commands (they are the daemon's own entry points, not user
operations), and `mem probe` is a hidden developer diagnostic whose output may change: it prints the
raw readings of every memory source plus the module's own include/hide decision, and is not part of
the stable contract. `display probe` is the same kind of scaffolding: it exists so the display path
matrix can be filled from a real device, and it will be dropped once the items land (§3.27).

The per-module *verbs* above (`battery apps|health`, `wakelock held|apps|wakeup`,
`mem apps|breakdown|probe`) are not schema items. Each one crosses into the Java system server or
walks `/proc`, so it is an explicit on-demand call with its own 60 s cache rather than something a
client can put in a 2 s snapshot poll.

Sections §3.27–§3.29 describe modules that were **designed before they were implemented**. Their
module ids, item ids, verbs and feature strings are frozen, so a client can be written against them,
but a client must treat every id that is not present in `caps` / `<module> schema` as `unsupported`.
§3.27 (display) ships all six items, the three verbs, events and the APK page, and passed device
acceptance on 2026-12-03; §3.29 (network) ships phase 1 (telemetry), `network dns` and
`network data-saver`; §3.28 (app
manager) ships nothing yet.

### 3.1 version

```json
{"v":1,"ok":true,"data":{"sysflow_version":"0.3.2","protocol":1,"config_version":1}}
```

`sysflow_version` is the crate version from `core/Cargo.toml` (currently `0.3.2`), while the module
package version comes from `module/module.prop` (currently `v0.3.3`) and is what the module manager
displays and installs. The two are deliberately independent version lines — the crate tracks the
CLI / protocol binary, the module package tracks the flashable zip — so they are not expected to
match, and a client must not derive one from the other.

### 3.2 info

`sysflow info` returns static platform/build properties used by the diagnostics screens. Missing
Android properties are empty strings; `kernel_release` is read from `uname -r`.

```json
{"soc_manufacturer":"Qualcomm","soc_model":"...","board_platform":"...",
 "hardware":"...","kernel_release":"...","android_release":"17",
 "device_model":"...","device_codename":"...","product_device":"...",
 "primary_abi":"arm64-v8a"}
```

### 3.3 caps

```json
{"v":1,"ok":true,"data":{
  "sysflow_version":"0.3.2","protocol":1,"safe_mode":false,
  "modules":{
    "cpu":{"supported":true,"features":["online","max_freq","min_freq","cur_freq","clusters",
           "time_in_state","load","governor","hw_range","gpu","walt","walt_guard","mem_boost",
           "screen_off","adaptive"]},
    "battery":{"supported":true,"features":["capacity","status","temp","voltage_now","current_now",
               "power_now","health","charge_full","charge_full_design","ac_online","usb_online"]},
    "wakelock":{"supported":true,"features":["kernel_sources","userspace_held","history","block"]},
    "mem":{"supported":true,"features":["meminfo","swap","swaps","psi","psi_full","zram",
           "zram_mm_stat","vmstat"]}
  }
}}
```

`sysflow_version` in this example is illustrative: at run time it is the crate version from
`core/Cargo.toml` at build time (§3.1), never a protocol constant.

`features` are free-form strings owned by each module, not a protocol enum: clients must treat an
unknown feature as "advertised by a newer module" and ignore it. The battery strings are the present
sysfs fields, so they double as "which readings this device can answer". `cpuset` is not a `caps`
feature — the cpuset items appear in `cpu schema` only when `/dev/cpuset` exists.

An unsupported module reports `"supported":false,"features":[],"reason":"…"`. The wakelock module
stays supported without debugfs (blocking does not need it), only losing `kernel_sources`,
`userspace_held` and `history`.

The APK calls `caps` first, checks `protocol`, then `snapshot`.

### 3.4 snapshot

One call for every supported module that opts into snapshots (`Module::in_snapshot()`; every current
module returns `true`, and a future module whose collection is expensive can opt out).

```json
{"v":1,"ok":true,"data":{
  "ts":1767000000,"safe_mode":false,
  "modules":{"cpu":{"cpu.online":[1,1,1,1,0,0,1,1]}},
  "settings":{"cpu":{"cpu.max_freq":{"4":1800000}}},
  "defaults":{"cpu":{"cpu.max_freq":{"4":2208000}}},
  "errors":{"battery":{"code":"io","msg":"…"}}
}}
```

- `modules` is the live read-back (`get`), `settings` is the persisted intent from `config.json`,
  `defaults` is the first-write default snapshot. Keeping them apart is what lets a client show
  "静态上限 1.98 GHz / 当前生效 1.80 GHz（动态封顶）" without a second call.
- A module that fails to collect is reported in `errors`; the others are still returned, and an
  unsupported module appears in neither.

### 3.5 schema

```json
{
  "module":"cpu","supported":true,
  "items":[
    {"id":"cpu.online","type":"bool_list","scope":"global","risk":"medium",
     "persist":true,"count":8,"locked":[0]},
    {"id":"cpu.max_freq","type":"int_enum","scope":"cluster","risk":"low",
     "persist":true,"options":[1804800,2208000,2419200],"unit":"kHz"}
  ]
}
```

For an unsupported module: `"supported":false,"items":[]` plus `"reason"`.

Item fields: `id`, `type`, `scope` (`global`|`cluster`|`cpu`|`app`), `risk`
(`low`|`medium`|`high`), `persist`, and optionally `count`, `locked`, `options`,
`min`/`max`/`step`, `max_len`, `unit`, `depends_on`, `title_key`.

| type | extra fields | value |
|---|---|---|
| `bool` | | `true`/`false` |
| `bool_list` | `count`, `locked[]` | array of 0/1 |
| `int_range` | `min`,`max`,`step`,`unit` | integer, `(v-min) % step == 0` |
| `int_enum` | `options[]`,`unit` | one of `options` |
| `enum` | `options[]` | string, one of `options` |
| `text` | `max_len` (optional) | non-empty printable string |
| `readonly` | `unit` | cannot be set |
| `action` | | trigger with `true` |

For `scope` other than `global` the value is an object keyed by cluster/cpu/app id:
`{"0":1804800,"4":2419200}`. `risk` tells the UI whether to confirm: `low` direct,
`medium` first-time notice, `high` confirm every time (and hidden unless experimental
features are on).

### 3.6 get

Returns a flat object of item id to value (readonly items included).

```json
{"v":1,"ok":true,"data":{"cpu.online":[1,1,1,1,0,0,1,1],"cpu.max_freq":{"0":1804800,"4":2419200}}}
```

### 3.7 set

The payload is a JSON object, a subset of the items. Every key is validated against the
schema (unknown key, readonly item, wrong type or out-of-range value → `invalid_arg`)
before anything is written. The reply is the **read-back** state, not an echo:

```json
{"v":1,"ok":true,"data":{
  "applied":{"mock.level":95},
  "requested":{"mock.level":100},
  "mismatch":["mock.level"]
}}
```

- `mismatch` lists items whose read-back does not satisfy the request (for object values the
  request must be a subset of the read-back). When dynamic capping (adaptive governor or screen-off)
  is active and live `scaling_max_freq` reflects the planned cap within the user's static ceiling,
  it is not reported as a `cpu.max_freq` mismatch. Clients format mismatch entries with detailed
  requested vs. readback values (e.g. `cpu.max_freq[6] 请求 1.98 GHz，读回 1.80 GHz`).
- When a requested cluster or policy does not exist, the module explicitly rejects the request with
  `invalid_arg: policy{id} does not exist` rather than silently skipping it.
- `--persist` stores each **requested** item in `config.json` after its read-back has been verified.
  Items in `mismatch` are normally excluded, except items where `persist_on_mismatch` is true
  (such as `cpu.max_freq`, `cpu.min_freq`, and `cpu.cpuset.*`), ensuring user static limits
  remain persisted even under temporary live capping or kernel drift. `apply-boot` re-applies
  the saved requests at boot.
- `--persist` is rejected with `invalid_arg` when the request names an item declared
  `persist: false`: such a value belongs to Android (a system setting), to the kernel (a transient
  state) or is a runtime trigger such as `cpu.screen_off_active`. SysFlow keeps no second copy,
  so there is nothing to replay at boot and drift repair must not fight the owner of the value.
  The same item without `--persist` still applies and is simply not remembered; a request that
  mixes both kinds is refused as a whole instead of persisting half of it.
- Before the first change to an item, its current value is saved as the default snapshot.
- `set` fails with `safe_mode` while safe mode is on. The out-of-band rescue marker does **not** block
  `set`: manual tuning stays available while automatic writes are paused (§3.13).

### 3.8 reset

`sysflow <module> reset` restores the default snapshot through the module (allowed in safe mode and
with the rescue marker present — manual recovery is never gated), then drops the module's persisted
settings.

```json
{"v":1,"ok":true,"data":{"restored":{"mock.level":50},"mismatch":[]}}
```

If some item could not be restored, it is listed in `mismatch` and the snapshot is kept so a
later reset can retry. A fully successful reset drops the snapshot, so the next write re-records it
from the device. `sysflow reset --all` returns `{"reset":{…},"errors":{…}}`.

### 3.8.1 cpu rebaseline

`sysflow cpu rebaseline` re-seeds the stored defaults for `cpu.min_freq` from the kernel's own
per-cluster hardware floor (`cpuinfo_min_freq`), which is the only baseline the device can honour
after a kernel or ROM update moved it. Only defaults change; live values are not written. The values
merge per cluster, clusters reporting an unreadable or non-positive floor are skipped, and read-only
items are rejected.

```json
{"v":1,"ok":true,"data":{"module":"cpu","defaults":{"cpu.min_freq":{"0":300000,"2":500000}}}}
```

### 3.9 history

```json
{"v":1,"ok":true,"data":{
  "module":"battery","step_s":300,"daemon_running":true,"points":2,
  "series":{"level":[[1767000000,83],[1767000300,82]]}
}}
```

Without `--step`, `step_s` is `max(60, since / 288)`; with the default `--since 24h` this is 300 s.
The modules' own sampling intervals (used by the daemon when writing samples) are 60 s for `battery`
and 300 s for `wakelock` and `mem`; see the retention paragraph below.

Timestamps are Unix seconds; missing points are `null`. `--since`/`--step` accept `90s`, `5m`,
`24h`, `7d`.

The enforcement daemon records one sample per module interval (`battery` every 60 s, `wakelock`
and `mem` every 300 s) into `<data_dir>/history/<module>.jsonl`, one JSON object per line:
`{"ts":<secs>,"v":{...}}`. Retention
is 30 days / 20 000 lines, applied on append; a truncated line from a power loss is dropped rather
than poisoning the file. Timestamps more than 5 minutes in the future are rejected so a clock jump
cannot pin every "latest value" query.

Each line may also carry the display state observed at sample time as a top-level `"screen"` field
(`1` interactive, `0` not; omitted when the daemon could not determine it). It is sampling context,
not a module metric, and `history` surfaces it as an extra `screen` series alongside the metrics so a
client can split battery drain by display state without a second query.

Downsampling keeps the **newest** sample of each `--step` bucket rather than averaging, so peaks
survive. `points` reports how many buckets were returned and `daemon_running` reports whether the
daemon that writes them is alive (a stopped daemon simply means the series stops growing).


### 3.10 Structured events (open-world protocol)

The event journal is owned by the Root module at `/data/adb/sysflow/events/`. Each event is an
immutable JSON record written atomically as its own file so concurrent producers (module daemon,
service shell, CLI and future modules) do not contend on a shared append-only file. The default
retention is 30 days and at most 5,000 records. `event list` returns newest first and supports
cursor-based incremental reads (`after-ms` + `after-id`) and optional open-string filters.

Both `event list` and `event clear --all` report `directory`, the events path the CLI resolved, so a
client can tell a path disagreement (APK and terminal using different data directories) apart from a
failed delete without guessing. `event clear --all` fails when a record cannot be removed rather than
reporting a partial count as success.

```json
{
  "id":"1795400000000-1234-1",
  "module":"battery",
  "category":"charging",
  "event_type":"charging_started",
  "severity":"notice",
  "title":"Charging started",
  "message":"USB power source connected",
  "timestamp_ms":1795400000000,
  "metadata":{"source":"usb","voltage_mv":9000}
}
```

`module`, `category` and `event_type` are identifiers, not enums registered by the APK. Any
current or future module may emit records through the generic `sysflow event emit` command or
through `sysflow_core::event::EventStore`; adding a module does not require changes to this
protocol, the APK model, or the Room schema. `metadata` accepts any JSON value and is preserved
verbatim by clients. Severity is one of `info`, `notice`, `warning`, `error`, or `critical`.

The module automatically emits generic `settings_applied` and `module_reset` events for persisted
module changes, plus core lifecycle/safety/daemon events. Service scripts may emit their own
records while the APK is closed. Producers should use a stable `--dedupe-key` for transition events
that might be observed repeatedly. Event emission errors are non-fatal to the system-management
operation that caused them.

The APK polls `event list` only while the dashboard is foregrounded, incrementally imports records
into `sysflow-events.db` (Room), and renders the Room `Flow`. Room is a display/query cache, never
the source of truth and never a monitor/producer. The local cache retains up to 5,000 events for
30 days; clearing the Room cache does not delete the Root module journal.

### 3.11 CPU extras (`cpu.*`)

The CPU module also owns the pieces the shell module had under one name. They are normal
schema items, so a client can hide or group them without a separate protocol:

| item | type / scope | meaning |
|---|---|---|
| `cpu.cluster_cur_freq` | readonly / cluster | `scaling_cur_freq` per policy |
| `cpu.cluster_hw_cur_freq` | readonly / cluster | hardware-reported `cpuinfo_cur_freq` per policy; fallback between time-in-state average and scaling frequency |
| `cpu.hw_min_freq` / `cpu.hw_max_freq` | readonly / cluster | advertised hardware range |
| `cpu.clusters` | readonly / global | policy → CPU-list topology |
| `cpu.cur_freq` | readonly / cpu | per-core `scaling_cur_freq` |
| `cpu.governor_table` | readonly / cluster | `scaling_available_governors` per policy |
| `cpu.freq_table` | readonly / cluster | available frequencies per policy. Clients must strictly use this per-cluster table instead of the schema options union. If missing or <2 entries, tuning for that cluster is disabled |
| `cpu.time_in_state` | readonly | `{policy: {kHz: ticks}}` from `stats/time_in_state`; a UI can difference two samples into a weighted average frequency |
| `cpu.stat` | readonly | `{policy: {busy, total}}` from `/proc/stat`, for load readings (difference two samples) |
| `cpu.usage_stat` | readonly | `{cpuN: {busy, total}, cpu: {busy, total}}` from `/proc/stat`; difference two samples for per-core and total CPU utilization |
| `cpu.temp` | readonly / global | CPU-labelled thermal zones, 0.1 °C |
| `cpu.thermal_sensors` / `cpu.thermal_sensors_all` | readonly | the CPU/GPU/SoC zones that feed adaptive control, and every valid zone |
| `cpu.cooling_devices` | readonly | `/sys/class/thermal/cooling_device*` type / cur / max state |
| `cpu.gpu_busy` | readonly | GPU busy percentage (KGSL `gpu_busy_percentage`, else `/sys/kernel/gpu`) |
| `cpu.gpu_info` | readonly | GPU devfreq detail: governor, available frequencies, current |
| `cpu.battery_temp` | readonly | battery temperature, 0.1 °C |
| `cpu.gpu_min_freq` / `cpu.gpu_max_freq` | `int_enum` global | GPU devfreq range in kHz |
| `cpu.gpu_governor` | `enum` global | GPU devfreq governor |
| `cpu.gpu_cur_freq` | readonly | current GPU frequency in kHz |
| `cpu.gpu_dcvs_boost` / `cpu.gpu_bus_boost` | `bool` global | optional KGSL extras |
| `cpu.walt.<key>` | `int_range` or `text`, cluster | the 12 WALT keys (`up_rate_limit_us`, `down_rate_limit_us`, `hispeed_freq`, `hispeed_load`, `hispeed_cond_freq`, `target_loads`, `boost`, `pl`, `rtg_boost_freq`, `adaptive_low_freq`, `adaptive_high_freq`, `adaptive_level_1`); each key is probed separately |
| `cpu.walt_guard` | `bool` global | lock the 7 guarded WALT nodes to `0444` |
| `cpu.ddr_boost_freq` / `cpu.llcc_boost_freq` | `int_enum` global | `bus_dcvs` boost frequency |
| `cpu.cpuset.<group>` | `bool_list` global | cores usable by a cpuset group |
| `cpu.screen_off` | `bool` global | enable the screen-off profile |
| `cpu.screen_off.max_freq` | `int_range` cluster (0 = no cap) | per-cluster cap while the screen is off; positive values are validated against that policy's hardware min/max and snapped down to a supported live frequency |
| `cpu.screen_off.freq_table` | readonly / cluster | raw `scaling_available_frequencies`; empty/one-entry tables tell the UI to generate SoCFlow-compatible 24-step choices |
| `cpu.screen_off.cores` | `bool_list` global | extra cores to keep offline while the screen is off |
| `cpu.screen_off_active` | `bool` global, not persisted | runtime switch; only the enforcement daemon sets it, from a confirmed display transition or a safety-gate rollback (§3.13) |
| `cpu.screen_off_saved_online` | readonly / global (`count` CPUs) | pre-screen-off online baseline while the profile is active; includes currently-offline cores so the UI can still edit selections safely |
| `cpu.adaptive` | `bool` global | enable the adaptive cap controller |
| `cpu.adaptive.*` | `bool` / `int_range` global | 4 strategy switches, 20 threshold/cap/hysteresis params (see `docs/modules/cpu.md`) |
| `cpu.adaptive_state` | readonly | last controller decision: adjustments, temperature, battery, per-policy tier/load |

`set` is applied on top of the module's persisted settings (the registry deep-merges the stored
config with the request). The CPU module uses that to enforce the persisted static max while the
adaptive cap or screen-off profile is active, without storing a dynamic value in `config.json`.
`cpu.screen_off_active` is deliberately not persisted: after a reboot the module starts awake and
normal settings apply. The **enforcement daemon** owns display transitions (§3.13) — `service.sh` has
no screen watcher, because a shell loop and the daemon would fight over the same flag and only one of
them can hold the two-consecutive-answers rule.

The module keeps transient state in `<data_dir>/state/cpu.json` and serializes concurrent applies
with `<data_dir>/state/cpu.lock`. Deleting both while no CLI is running is safe.

The module-owned enforcement daemon runs independently of the APK. At the configured interval
(default 10 seconds, range 2–120), it repairs drift in persisted settings and advances the adaptive
CPU controller even when no static setting has drifted — unless the safety gate is closed, in which
case those automatic writes pause while read-only sampling continues (§3.13). Each round it also
compares every module's `sample_interval()` and appends an overdue `sample()` to
`history/<module>.jsonl` (§3.9). Sampling is best-effort: a failing sample only logs and never
disturbs drift repair or the adaptive controller.

### 3.12 check

Read-only drift check for the enforcement loop. It compares every persisted module setting with the
live read-back and writes nothing:

```json
{"v":1,"ok":true,"data":{
  "clean":false,
  "drift":{"cpu":["cpu.governor","cpu.max_freq"]},
  "errors":{}
}}
```

A module whose `collect` fails is reported in `errors` and does not stop the others. Dynamic CPU
caps (adaptive / screen-off) are expected to make the live max lower than the persisted static max,
so those keys are not reported while the controller is active.

`check` is a read-only diagnostic and is deliberately **not** subject to the safety gate: it runs in
safe mode and with the rescue marker present, because it only compares persisted settings with live
read-back and writes nothing. It never advances daemon state or history sampling, and a config that
cannot be loaded surfaces as the normal `io` / `busy` error instead of a skipped result.

### 3.13 boot, recovery, daemon and safe mode

`boot status` reports the two boot-apply settings only:

```json
{"v":1,"ok":true,"data":{"enabled":true,"delay_s":30}}
```

`boot configure --enabled true|false --delay N` changes them and returns the same payload; `N` is
validated to `0..=300` seconds (`invalid_arg` above that). Safe-mode
state and the unconfirmed-boot count are deliberately **not** part of `boot status`; `safe-mode
status` answers those, so each fact has exactly one owner.

`recovery status` reports the isolation backup and the config-file health:

```json
{"v":1,"ok":true,"data":{"backup_modules":[],"boot_count":0,"has_backup":false,
 "has_corrupt_config":false,"safe_mode":false,"threshold":3}}
```

`threshold` is the safe-mode boot threshold as the boot logic uses it, i.e. normalised to at least 1
at config load (see `safe-mode status` below), not the raw hand-edited value.

`recovery restore` restores the backup to the active configuration but does not immediately write
sysfs; exit safe mode, remove any rescue marker, and reboot (or explicitly apply the settings) after
reviewing it.
`recovery clear` discards a valid backup; `recovery clear-corrupt` removes a malformed
`config.json.corrupt` left behind by a damaged file.

Config loading is part of the contract, because "the config cannot be read" has two different
answers:

- A **malformed** `config.json` (unparseable JSON) is *not* an error: the file is moved aside as
  `config.json.corrupt` and the command continues on defaults. There is no trustworthy persisted
  value to enforce anyway; `recovery status.has_corrupt_config` / `recovery clear-corrupt` expose and
  clear the leftover. This is a deliberate degradation, **not** a fail-safe block.
- A **hard load failure** — I/O error, a `version` newer than this binary, or a config lock
  timeout — is returned as `io` / `busy`. The daemon turns it into the fail-safe pause described in
  `safe-mode gate in the daemon` below; other commands surface the error.

`daemon status` reports `running`, `implemented`, `enabled`, `interval_s` and three optional display
fields (`screen`, `screen_age_s`, `screen_checked_at`):

```json
{"v":1,"ok":true,"data":{"running":false,"implemented":true,"enabled":true,"interval_s":10,"screen":"unknown","screen_age_s":null,"screen_checked_at":null}}
```

`running` is whether a live daemon process passed the PID + `/proc/<pid>/cmdline` check, and
`implemented` is always `true` on this binary — it exists so a client talking to an older module can
tell "not implemented" apart from "not running". `enabled` is the **client-facing permission to
enforce**, not a stored flag: it is true only while boot-time apply is enabled, the safety gate is
open (no safe mode and no rescue marker) and the daemon was not explicitly disabled (`no_enforce`).
It is not a liveness flag, so it can be `false` while `running` is `true`: an already-running daemon
pauses its automatic writes on the next tick (§ `safe-mode gate in the daemon`) instead of exiting.
The three display fields are **optional and backwards compatible**: older modules omit them entirely,
and a client must treat a missing value as `unknown` / `null`.

- `screen` is the daemon's most recent display detection: `"on"`, `"off"` or `"unknown"`. A missing
  or corrupt snapshot is reported as `"unknown"`.
- `screen_age_s` is the age in seconds of the last **successful framework answer**, computed at read
  time (`u64` or `null` when there has never been one). The timestamp is persisted, so the age keeps
  growing while detection is broken and after the daemon has stopped: a large value means "off and
  healthy" can no longer be trusted.
- `screen_checked_at` is the Unix second of the last detection poll (`u64` or `null` when none was
  recorded).

The daemon publishes these values to a runtime snapshot at `<data_dir>/daemon-screen.json`, flat
next to `daemon.pid` and `guard_interval`. It writes `{"screen", "checked_at", "success_at"}` via a
temp file plus `rename` (atomic, so a killed daemon never leaves a half-written file), throttled to
5 s and forced immediately on a state change. `daemon status` runs in a separate CLI process and
reads this file rather than querying the daemon directly.

`daemon configure --enabled true` starts automatic drift repair and adaptive sampling; `--enabled
false` stops it and records the opt-out as the `no_enforce` file (a file, not a config key, so the
guard can still be disabled when the config cannot even be read). `--enabled true` is refused when
boot-time apply is disabled (`invalid_arg`) or when the safety gate is closed (`safe_mode`); the
message names the real cause — "blocked while the rescue marker is active" vs "blocked while safe
mode is active" — while the code stays `safe_mode`, the protocol's "tuning refused by the safety
state" code. On success it removes the `no_enforce` file before starting the process. The interval
may be set with `--interval N` (2–120 s).

`daemon start` / `daemon stop` are lower-level lifecycle operations; normal users should use `daemon
configure` or the Settings screen. `daemon start` never spawns a process when automatic writes may not
run; it replies `{"running":false,"enabled":false,"reason":"…"}` with the first matching reason in
this order: `"boot_apply_disabled"` (boot-time apply is off), then `"disable_tuning"` (rescue marker)
or `"safe_mode"`, then `"disabled"` (the explicit `no_enforce` opt-out). This order differs from
`apply-boot`, which checks the rescue marker and safe mode before "boot apply disabled"; all four
replies mean the same thing to a client — do not start automatic writers — only `reason` differs.
Boot-time apply being disabled is not re-checked by a running daemon: it is enforced when the daemon
starts, so `boot configure --enabled false` takes effect from the next boot and does not stop an
already-running process.

The daemon also owns display transitions. Each round it reads `/sys/class/backlight/*/brightness` as
a cheap change detector and asks `dumpsys power` (3 s timeout) when **the raw brightness value
changed** — not merely when it crossed zero — when no backlight node exists, when the last decision is
older than 10 s, or while an "off" reading is waiting for confirmation. The framework answer wins,
because some devices keep a dim backlight for the always-on display while the framework is already
asleep; `unknown` is never a transition, and `mWakefulnessChanging` is not mistaken for a state
(`Display Power: state=ON/OFF` is the last-resort signal).

Turning the display **on** is applied immediately: releasing the caps can never hurt. Turning it
**off** requires two consecutive answers (at least 2 s apart), because a single stale `Dozing` at
wake-up must not cap the CPU while the user is looking at the screen. This is a hard-won invariant:
an earlier version cached the zero/non-zero backlight bucket, so one transient "off" at wake-up was
cached forever and the screen-off profile stayed applied until reboot.

The resulting state drives `cpu.screen_off_active`, the `display` events, and the `screen` field
recorded with every history sample. Polling is 1 s while the display is off (or a confirmation is
pending) and 5 s while it is on, never slower than the guard interval; each transition is logged as
`screen transition state=… -> screen_off_active=…`. The daemon releases any active profile when it
**starts** (a stale `screen_off_active` in the CPU state file is re-applied by every later `apply`, so
a crash must not inherit it), when it **stops**, and when the safety gate pauses automatic writes
(§ `safe-mode gate in the daemon`); a stale cap is never left behind in any of those cases.
The Android screen-off controls are a secondary
page opened from the CPU screen; they are not a bottom-navigation destination. The watcher only runs
while the daemon does: a boot whose `apply-boot` failed leaves the screen-off profile inactive instead
of enforcing it without a supervisor.

#### safe-mode gate in the daemon

The daemon re-reads the config on **every** tick and evaluates the same gate as boot-time apply, in
this priority order: rescue marker → safe mode. The marker is tested *before* the config is read, so
it still works on a hard load failure (I/O error, newer version or lock timeout — see the config
loading note in this section; a malformed file is not a failure, it degrades to defaults, so the
daemon simply has no persisted settings to enforce on that tick). The gate is evaluated every tick
because the user can create the marker or enter safe mode while the daemon is already running.

While the gate is closed the daemon keeps its read-only work — display detection, the
`daemon-screen.json` snapshot and the per-module `sample()` / history sampling — but pauses every
automatic write: it applies no screen-off transitions and runs neither drift repair nor the adaptive
controller. It also rolls an already-applied screen-off profile back to the user's limits: that
release is a fixed recovery write, not tuning. It first tries the normal `set()` release; when `set()`
is refused (safe mode blocks it), the same fixed request is issued through the module write path
directly. The rollback is idempotent; later blocked ticks only retry it while the profile still reads
active.

Logging is edge-triggered: entering the block, leaving it, and changing the cause each write exactly
one line (`automatic writes paused: safe_mode …`, `automatic writes paused: disable_tuning …`,
`automatic writes resumed`). A config read **failure** — a hard load failure, not a malformed
file — is treated as blocked (fail safe: state that cannot be read must never be overwritten) and
is reported as `automatic writes paused: <error>`; normal enforcement resumes on the next tick whose
config reads successfully. Only the hidden `enforce` command and the daemon's own writes are gated;
read-only diagnostics such as `check` are deliberately exempt (§3.12). `enforce` replies
`{"skipped":"disable_tuning"}` or `{"skipped":"safe_mode"}` instead of applying anything (a config
load failure is an error reply, not a skip).

#### apply-boot, boot-confirm and safe mode

`service.sh` first runs the one-time legacy migration scripts (`migrate-legacy.sh` and
`migrate-legacy-doze.sh`) and only then calls `apply-boot`: they restore the value the old SoCFlow
module saved and stop its retired Doze worker. Those are recovery-class writes, so they run **before**
this gate and are intentionally not suppressed by safe mode or the rescue marker; they become no-ops
once their legacy state files are gone.

`apply-boot` (called by `service.sh`) runs its checks in this order — the order matters, because a
rescue marker must win over safe mode and safe mode must win over "boot apply disabled":

1. `disable_tuning` marker in the data dir or the module dir → `{"skipped":"disable_tuning"}`
   (boot counter untouched). This check runs **before** `config.json` is loaded: the marker exists
   for exactly the case where the config cannot be trusted, so a hard load failure (I/O error or a
   version newer than this binary) must not pre-empt the rescue path; a malformed file degrades to
   defaults and is not a failure (§ config loading above). `enforce` and the daemon gate
   short-circuit on the marker the same way.
2. Already in safe mode → `{"skipped":"safe_mode"}`.
3. `boot.enabled == false` → no ordinary replay and no unconfirmed-boot accounting: the
   independently configured WALT guard is still applied, and this runs *before* `safe.boot_count` is
   touched, so a boot with boot-apply disabled neither increments the counter nor can enter safe mode
   itself: `{"boot_disabled":true,"walt_guard":{<set result>}}`, or
   `{"skipped":"boot_disabled","walt_guard":"not_configured"}` when `cpu.walt_guard` was never
   persisted. The third shape, `{"skipped":"<reason>","walt_guard":"not_applied"}`, is a defensive
   branch: it only fires if the rescue marker or safe mode appears *between* steps 1–2 and this
   call, so the normal path makes it unreachable. When it does fire, `skipped` is the real current
   reason — `"disable_tuning"` or `"safe_mode"`, never the generic `"boot_disabled"` — so the wire
   never claims boot apply was disabled when it was not. All three shapes carry no `applied` /
   `errors` keys, so `service.sh` does not treat them as a successful ordinary apply.
4. Wait `boot.delay_s` (unless `--no-delay`).
5. If `safe.boot_count >= safe.threshold` (default 3; the loader normalises `threshold` to at least 1,
   because `0` would mean "every boot is unconfirmed" and a cleared safe mode would fall straight
   back into it) → enter safe mode, `{"skipped":"safe_mode"}`, and isolate the current
   `config.modules` into `recovery_backup`. Otherwise `boot_count += 1` and apply persisted settings.
6. Reply `{"applied":{<module>:<set result>},"errors":{<module>:{code,msg}}}`.

Before replaying persisted settings, `apply-boot` calls each supported module's reset hook, so
module-local transient state (forced WALT values, an active screen-off profile, adaptive counters,
settings applied without `--persist` last boot) cannot leak into the new boot.

`boot-confirm` sets `boot_count` to 0 (`service.sh` calls it 60 s after apply-boot).
`safe-mode status` → `{"safe_mode":false,"boot_count":0,"threshold":3,"rescue_marker":false}`;
`safe-mode clear` leaves safe mode and resets the counter (same reply). `threshold` is reported as
the boot logic uses it, i.e. after the config loader normalises a hand-edited `0` to `1` (`0` would
mean every boot is unconfirmed, so a cleared safe mode would re-enter it on the very next boot);
`recovery status` reports the same normalised value. `rescue_marker` is independent of the persisted
flag, so `safe_mode:false` never hides an active marker: the marker wins over safe mode in both
`apply-boot` and the daemon gate, `set` is refused only by safe mode (manual tuning stays possible
with the marker), and `reset` works in both states.

### 3.14 note and log

`note <message>` appends a non-empty message (up to 1024 characters) at INFO level and returns
`{"logged":true}`. This preserves SoCFlow's service/UI event annotation command.

`log` → `{"lines":["<unix> LEVEL message", …]}`. `--tail N` controls how many recent lines are
returned (default 200).

### 3.15 Battery module (`battery.*`)

The battery module is **read-only**: every item is `readonly`, so `set` on any of them fails with
`invalid_arg` (`"battery.capacity is read-only"`). It never writes a node and therefore never
participates in the enforcement, boot-apply or safe-mode recovery paths. Charge-limit nodes
(`charge_control_limit`, `input_suspend`, …) are vendor-specific and high risk; they are
intentionally not exposed yet.

Source: the first readable node among `/sys/class/power_supply/{battery,Battery,bms}`. Charger state
comes from `/sys/class/power_supply/{ac,AC}/online` and `/sys/class/power_supply/{usb,USB}/online`.

| item | type | unit | meaning |
|---|---|---|---|
| `battery.capacity` | readonly | `%` | state of charge |
| `battery.status` | readonly | | raw kernel status: `Charging`, `Discharging`, `Full`, `Not charging`, `Unknown` |
| `battery.charging` | readonly | | derived boolean: true for `Charging` and `Full` |
| `battery.temp` | readonly | `0.1C` | `temp`, same convention as `cpu.battery_temp` |
| `battery.voltage` | readonly | `mV` | normalised from `voltage_now` |
| `battery.current` | readonly | `mA` | normalised from `current_now`; sign preserved as the kernel reports it |
| `battery.power` | readonly | `mW` | `voltage × current / 1000`, falling back to `power_now` |
| `battery.health` | readonly | | raw kernel health string (`Good`, `Overheat`, …) |
| `battery.health_percent` | readonly | `%` | `charge_full / charge_full_design`, clamped to 0–100 |
| `battery.cycle_count` | readonly | | charge cycles |
| `battery.charge_full` / `battery.charge_full_design` | readonly | `mAh` | normalised from `µAh` where needed |
| `battery.ac_online` / `battery.usb_online` | readonly | | charger `online` flags |
| `battery.wireless_online` | readonly | | wireless-charging `online` flag (vendor node names probed) |
| `battery.charge_mah` | readonly | `mAh` | coulomb counter (`charge_counter`); measured charge, not inferred |
| `battery.usb_type` | readonly | | negotiated mode from `usb/type`: `USB_PD`, `USB_DCP`, `USB_HCDP`, … |
| `battery.input_current_limit` | readonly | `mA` | negotiated input current ceiling |
| `battery.fast_charging` | readonly | | derived: charging and either ≥12 W or ≥2 400 mA |

**Unit normalisation.** Kernels disagree per vendor: `voltage_now` is µV on most devices and mV on
some, and the same split exists for current (µA/mA), charge (µAh/mAh) and power (µW/mW). The module
decides by magnitude (voltage > 100 000 → µV, current > 10 000 → µA, charge > 100 000 → µAh,
power > 1 000 000 → µW) and always emits the protocol unit. Clients must never re-scale a value.

**Absent fields are omitted, not `null`.** A device without a temperature sensor simply has no
`battery.temp` key, and `battery.ac_online` only appears when an AC node exists. Clients should
render a missing item as "not available" rather than zero.

Battery events are emitted by `module/service.sh`'s `battery_loop` (charging started/stopped, fully
charged, low battery, over-temperature) with dedupe keys, and the module records a 60 s `history`
series (§3.9). Clients never infer these from dashboard snapshots.

### 3.16 Battery per-app attribution (`battery apps`)

```json
{"v":1,"ok":true,"data":{
  "available":true,"cached":false,"generated_at":1795427726,
  "capacity_mah":5000.0,"computed_drain_percent":0.782,"actual_drain_percent":0.782,
  "total_mah":41.9,"count":706,
  "entries":[
    {"uid":"0","numeric_uid":0,"name":"内核 / root","packages":[],"power_mah":12.8,"share":0.3058},
    {"uid":"u0a404","numeric_uid":10404,"name":"com.android.chrome","packages":["com.android.chrome"],
     "power_mah":0.5,"share":0.0127}
  ]
}}
```

`sysflow <module> apps` is a **verb, not a schema item**: it is battery-specific and expensive. It
runs `dumpsys batterystats --charged`, reads only the `Estimated power use (mAh)` section, and stops
the dump as soon as that section ends (the rest is megabytes; `dumpsys` then aborts with a broken
pipe on stderr, which is expected and discarded). A wall-clock watchdog kills a wedged dump after
8 s.

Flags: `--limit N` (0 = all rows, default 0) and `--refresh` (bypass the 60 s cache).

**Semantics the client must respect**

| field | meaning |
|---|---|
| `uid` | BatteryStats' own label: `1000` for system UIDs, `u0a404` for app UIDs |
| `numeric_uid` | Resolved UID (`u0a404` → 10404). `null` when it cannot be derived |
| `name` | Friendly name: AID label, else first package, else `UID <n>` — never `null` |
| `packages` | Package names sharing the UID (a shared UID can map to several) |
| `power_mah` | Estimate for this UID, in mAh |
| `share` | 0..1 fraction of `total_mah`; the robust metric |

**Attribution is per UID, not per process.** Every process of an app folds into one row;
`system_server` and friends appear under Android's shared system UIDs; kernel work appears as UID 0.

**The numbers are estimates, and the absolute scale is unreliable on some ROMs.** The dump labels
the section "(mAh)" but prints thousandths, so `power_mah` divides by 1000 (a 5000 mAh battery cannot
have consumed 42 000 mAh; dividing by 1000 matches the reported drain percentage). Even so, devices
with a missing or vendor-locked power profile produce per-component currents that are plainly wrong
— one observed device reports ~2 % for the screen over six days of screen-on time. The **shares**
stay meaningful (every component's per-UID values sum exactly to the printed global values), which
is why `share` is the primary metric and clients must label the block as an estimate.

Results are cached at `<data_dir>/state/battery_apps.json` for 60 s and returned with
`"cached":true`; the payload is otherwise identical.

### 3.17 Battery health / cycle count (`battery health`)

```json
{"v":1,"ok":true,"data":{
  "cycle_count":681,"cycle_source":"Samsung 电池 EFS",
  "health_percent":93,"health_source":"Samsung BSOH",
  "cached":false,"generated_at":1795429665
}}
```

Cycle count is the one battery value vendors love to hide. `snapshot` only reads sysfs (cheap enough
for a 2 s poll), so it can miss devices entirely. This verb adds the fallbacks and caches the answer
for 60 s; `--refresh` bypasses the cache. `cycle_count` is `null` with `cycle_source` `null` when no
source yields a plausible value.

Sources, in priority order:

| source | how |
|---|---|
| `sysfs 循环计数寄存器` | `<power_supply>/cycle_count`, then `battery_cycle`, `batt_cycle`, `batt_soc_cycle`, `fg_cycle`, `cycle` |
| `内核电源驱动 uevent` | `POWER_SUPPLY_CYCLE_COUNT` / `POWER_SUPPLY_BATTERY_CYCLE` / `POWER_SUPPLY_FG_CYCLE` in `<node>/uevent` |
| `Samsung 电池 EFS` | `dumpsys batteryproperties` → `mSavedBatteryUsage` (hundredths of a cycle, so `68142` → 681) |
| `Health HAL` | `dumpsys health` (Android 14+), scanned for a labelled cycle count. The format is not contractual, so this is the last fallback and only reads a labelled integer |

Health, in priority order — **vendor calibration before any derived ratio**:

| # | source | how |
|---|---|---|
| 1 | `厂商 SOH` | `POWER_SUPPLY_SOH` / `POWER_SUPPLY_HEALTH_PERCENT` in `<node>/uevent`, else Samsung `mSavedBatteryBsoh` |
| 2 | `BatteryStats 学习容量` | `dumpsys batterystats` → `Estimated battery capacity` / `learned battery capacity` ÷ `charge_full_design` |
| 3 | `sysfs 容量比` | `<node>/charge_full ÷ charge_full_design` |

The order matters. `charge_full` mirrors the design capacity on many Samsung devices, so the ratio
reports a flat 100 % while the calibrated value says 99 %. A derived ratio is a fallback, never the
answer when a measured source exists.

Levels 2 and 3 exist because `dumpsys batteryproperties` was removed in recent One UI builds, which
killed the Samsung EFS path. Level 2 costs a full `batterystats` dump, so it only runs when level 1
missed and the whole verb is cached for 60 s. Values outside 1..9999 cycles, or outside 20..105 % health, are
rejected as placeholder data — drivers commonly report `0`.

`soh` and `count` nodes are deliberately **not** read as cycle counts: they carry health or unrelated
counters, and treating them as cycles would report fiction.

### 3.18 Wakelock module (`wakelock.*`)

The module has two halves. The **read** half (`kernel_sources`, `ranked`, `summary`) is telemetry and
never writes. The **write** half (`wakelock.blocked`) blocks an app's wake locks through AppOps; it is
`risk: medium`, persisted, replayed at boot and drift-checked by the daemon. Kernel wakeup-source
blocking is intentionally not offered: the kernel exposes no portable writable interface for a
wakeup-source *name* (the `/sys/.../power/wakeup` files are device wakeups, and mapping names to them
is guesswork).

Sources, in probe order:

| path | layout | units |
|---|---|---|
| `/sys/kernel/debug/wakeup_sources` | 9 counters after the name (`active_count`, `event_count`, `wakeup_count`, `expire_count`, `active_since`, `total_time`, `max_time`, `last_change`, `prevent_suspend_time`) | milliseconds |
| `/proc/wakelocks` | legacy 8 counters (no `event_count`; `active_count`, `expire_count`, `wakeup_count`, …) | nanoseconds |

Neither readable → the module stays **supported** (blocking does not need debugfs) but loses the
`kernel_sources` / `history` features, `summary.available` is `false`, the kernel items are empty, and
`summary.reason` carries the underlying error (e.g. `"/sys/kernel/debug/wakeup_sources: No such file
or directory"`) so the client can explain it instead of guessing.

**debugfs is mounted on demand.** Android does not mount `/sys/kernel/debug` by default on recent
releases, so when the table is missing the module runs `mount -t debugfs debugfs /sys/kernel/debug`
once: on Android only (host builds never mount), at most once per hour *on failure* (a successful
mount is never rate-limited, because it may only be visible inside the process's mount namespace), and
only when `/sys/kernel/debug` exists as a directory. The mount is read-only by nature, idempotent, and
disappears on reboot; reading uses a lossy UTF-8 conversion so one malformed byte in a source name
cannot be reported as "unsupported".

| item | type | content |
|---|---|---|
| `wakelock.kernel_sources` | readonly list | up to 24 sources, active first then by accumulated time: `name`, `category`, `active`, `active_count`, `event_count`, `wakeup_count`, `expire_count`, `active_since_ms`, `total_ms`, `max_ms`, `prevent_suspend_ms` |
| `wakelock.ranked` | readonly list | the 24 h window, largest first, at most 15: `name`, `category`, `awake_ms`, `share` (of measured wake time, 0–1), `wakeups` (increments in the same window), `events` (`0` when the table has no event counter) |
| `wakelock.summary` | readonly object | `available`, `known`, `active`, `window_s`, `window_reason`, `since_boot_s`, `updated_s`, `measured_ms`, `total_wakeups`, `ranking_available`, and `reason` (only when `available` is false) |
| `wakelock.protected` | readonly list | packages the module refuses to block; the module is the authority, clients mirror it instead of keeping a copy |
| `wakelock.blocked` | `bool`, scope `app`, risk `medium`, persisted | object keyed by package: `true` = this app's `WAKE_LOCK` op is `ignore` |
| `wakelock.exempt` | `bool`, scope `app`, risk `low`, persisted | user whitelist: `true` = never block this app. Configuration only, so clients read the persisted intent from `snapshot.settings` |

**`category` is a driver family, not an app.** Kernel wakeup sources are named after drivers
(`rmnet_ipa%d`, `hal_bluetooth_lock`, `alarmtimer.0.auto`), and the kernel cannot say which app caused
a wakeup — one packet send lights up the whole network path. `category` is a stable, language-neutral
identifier so clients can group the raw names into something readable:

`system` (PowerManager), `bluetooth`, `nfc`, `network` (rmnet/IPA/WLAN), `timer` (alarm/rtc/hrtimer),
`touch` (TSP/Wacom), `display`, `power` (battery/charger), `audio`, `camera`, `sensor`, `storage`,
`usb`, `accessory` (covers/hall), `subsystem` (smp2p/glink/modem), `serial` (UART/QUP/I2C) and
`other`. Clients own the display strings and must fall back to a generic label for unknown values.
Per-**app** wake-lock time is a different view: §3.20 (`wakelock apps`).

**`wakelock.blocked` semantics.** It is one item whose value is a map, which is how an app-scoped
item is shaped (§3.4): `{"com.example.app": true, "com.other.app": false}`. Only the packages named in
the request are touched; `applied` reports the read-back from `cmd appops query-op WAKE_LOCK ignore`,
so a ROM that silently keeps the old mode shows up as a `mismatch` rather than as success.

- **Opt-in reads.** Answering it costs a binder call, so it is **never part of `snapshot`**: ask for it
  with `get --keys wakelock.blocked` (or read the persisted intent from `snapshot.settings`).
- **Protected apps.** Blocking is refused with `invalid_arg` for: `android`, `com.android.systemui`,
  `com.android.phone`, `com.android.server.telecom`, the AOSP/Google dialers and SMS apps,
  `com.android.settings` and `io.sysflow`. Unblocking them is allowed; `reset` skips them so a system
  default the module did not set is never flipped. The list is published as `wakelock.protected`.
- **User whitelist.** `wakelock.exempt: {pkg: true}` means "never block this app". Exempting implies
  releasing an existing block (the implied `blocked: false` is part of `applied`, so it persists);
  `sanitize_boot` drops stored blocks for exempt apps and `drift` releases one that appears later.
  The protection decision is per entry, so a request may release a protected app while blocking
  another.
- **Release writes AppOps `default`, never `allow`.** `allow` would leave a permanent explicit grant
  that overrides the app's manifest and any OEM policy — that changes the app instead of restoring it.
- **All-or-nothing.** The request is validated first (package-name shape, protection list), then
  written; if one write fails the already-written packages are rolled back to their previous mode.
- **Persistence and boot.** `--persist` stores the map in `config.modules.wakelock`; `apply-boot`
  replays it after dropping packages that were uninstalled or became protected/exempt. The daemon's
  `drift()` compares the persisted map with `query-op` and re-applies on mismatch. Persistence is
  per entry: if one package is rejected, the packages that did apply are still stored.
- **Reset.** `reset` releases exactly the packages this module persisted as blocked — not "everything
  that is ignored". A rule the user set through another tool (or an OEM default) survives, because
  the module cannot see the intent behind it and must not revert what it never set. `reset` with no
  persisted settings does nothing.
- **A failed rollback is reported.** If a write fails and undoing an earlier write also fails, the
  error names the packages that need manual repair instead of pretending everything was undone.

**How the window works.** Kernel counters are monotonic since boot, so a ranking needs a stored
baseline: `<data_dir>/state/wakelock.json` holds `baseline_ts`, one baseline map, the last observed
map and the reason the window started. The daemon's 300 s `sample()` advances it (the ranking is
read-only between samples, so a 2 s `snapshot` poll costs one small file read).

- **A window older than 24 h** rolls forward to the previous observation instead of discarding the
  data (`window_reason = "rollover"`).
- **A reboot restarts the window** (`window_reason = "reboot"`). Counters are since-boot, so a
  baseline from a previous boot would clamp every delta to zero for the rest of the window — and the
  page would explain that as "the device was idle". Detection order: the kernel boot id
  (`/proc/sys/kernel/random/boot_id`) first, system uptime second (a wall-clock jump is not a
  reboot), and a widespread counter regression only when neither is readable. `window_s` is capped by
  the current uptime, so it never claims 24 h for a window that is three minutes old.
- **Counters that moved backwards** clamp to zero rather than producing a negative duration.
- **A fresh install** has no ranking until the second sample (`window_reason = "fresh"`).
- **`share`** is relative to `measured_ms`, the sum over *every* source with an increment — not to
  wall-clock 24 h and not to the truncated top-15 the client displays.
- **Tracking is bounded**: the stored window keeps at most 512 sources, pruned to the ones still
  present, so driver churn cannot grow the state file without limit.
- **State is versioned**: a v1 file (milliseconds only) still loads; the next sample writes v2 with
  the wakeup/event counters that feed `wakeups`.

### 3.19 Userspace wake locks (`wakelock held`)

```json
{"v":1,"ok":true,"data":{
  "available":true,"count":2,"cached":false,"generated_at":1795452252,
  "held":[
    {"kind":"PARTIAL_WAKE_LOCK","tag":"AudioMix","held_ms":62000,
     "uid":1041,"pid":1234,"package":"com.android.systemui","owner":"com.android.systemui"},
    {"kind":"PARTIAL_WAKE_LOCK","tag":"*vibrator*","held_ms":39,
     "uid":1000,"pid":14922,"package":null,"owner":"Android 系统"}
  ]
}}
```

`sysflow wakelock held [--refresh]` parses the `Wake Locks:` block of `dumpsys power`, sorted by
`held_ms` descending.

- **Attribution layouts differ.** AOSP prints `(uid=1041, pid=1234, pkg=com.android.systemui)`;
  Samsung prints space-separated pairs with a nested work source and no `pkg=`
  (`(uid=1041 isFrozen=false ws=WorkSource{ chains=WorkChain{(10390), (1041)}} lock=…)`). Parsing
  scans to the *matching* close parenthesis and accepts comma or whitespace separators, so the nested
  braces cannot cut the attribution short.
- **`package` is nullable and actionable.** `owner` is the display label: the package when the UID
  maps to exactly one, otherwise the AID name (`Android 系统`) or `UID <n>`. A shared UID is never
  turned into one of its packages, because blocking one app for a UID others share would be a wrong
  action. It is a **verb, not a schema item**, because the call crosses into the Java
system server (8 s timeout) and must never sit in `snapshot`. Results are cached for 60 s under
`<data_dir>/state/wakelock_held.json`; `--refresh` bypasses the cache. When `dumpsys` fails the
command returns the usual `io` error rather than an empty list, so a SELinux denial is not reported as
"no wake locks".

### 3.20 Per-app wake-lock time (`wakelock apps`)

```json
{"v":1,"ok":true,"data":{
  "available":true,"cached":false,"generated_at":1795452252,"total_ms":145000,
  "entries":[
    {"uid":"u0a346","numeric_uid":10346,"name":"com.example.worker",
     "packages":["com.example.worker"],"total_ms":30108,"count":5,"share":0.207,
     "tags":[{"tag":"*job*e//SessionWorker/@eM_ADDR/...","total_ms":28608,"count":3}]}
  ]
}}
```

`sysflow wakelock apps [--limit N] [--refresh]` answers "which app accumulated the most wake-lock
time since the last charge", from the `All partial wake locks:` section of
`dumpsys batterystats --charged`. It complements `wakelock held` (who holds a lock right now) and
`wakelock.ranked` (which kernel wakeup source kept the device awake).

- **Streamed, then stopped.** The section sits hundreds of lines into a 4 000+ line dump, so the
  reader feeds lines to `WakeLockScanner` and kills the child as soon as the section ends.
- **Row shape.** `Wake lock <uid> <tag>: <duration> (<n> times) max=… actual=… realtime`. A tag may
  itself contain colons (`*alarm*:android.intent.action…`), so the tag/duration split is the first
  `": "` that is followed by a digit, not the first colon on the line.
- **Aggregation.** Rows are grouped by UID (all tags of one app sum together); `tags` keeps the
  three longest tags for context. `share` is relative to `total_ms`, which always covers **every**
  measured row — `--limit` only trims the displayed entries.
- **Labels.** UID → package names come from `cmd package list packages -U`, with the AID table
  (`Android 系统`, `电话服务`, …) as the fallback, and `UID <n>` as the last resort. A row is never
  labelled `null`.
- **Cost.** One `dumpsys` call behind a 60 s cache, so it is a verb and never part of `snapshot`. A
  dump without the section (some builds) returns `available: false` with a reason instead of an
  empty list.

### 3.21 Last wakeup (`wakelock wakeup`)

```json
{"v":1,"ok":true,"data":{
  "available":true,"reason":"1234","age_ms":62000,
  "generated_at":1795452252,"cached":false
}}
```

`sysflow wakelock wakeup [--refresh]` answers "what woke the device last". Same cost as
`wakelock held` — one `dumpsys power` behind a 60 s cache — so it is a verb, never a snapshot item.

- **Build variance is expected.** AOSP prints `Last wakeup reason: …`, vendor builds print
  `mLastWakeupReason=…`, and several print neither. `available: false` plus `note` means "this ROM
  does not report it" — never "nothing woke the device", which would be a different (and false)
  answer.
- **`age_ms` is optional.** A printed `(802127 ms ago)` next to `mLastWakeTime` is used as-is
  (Samsung); otherwise it is derived from `mLastWakeupUptimeMs` against `/proc/uptime`, and dropped
  when the value is missing or inconsistent (a negative age is worse than no age).
- **Key matching is case-insensitive and covers vendor spellings.** Samsung prints
  `mLastWakeUpReason:` (capital "Up"), which lowercases to the same key as `mLastWakeupReason`.
- **`reason` is raw.** Kernel reason codes are vendor-specific, so the module does not translate
  them; clients show the string as-is.

### 3.22 Memory module (`mem.*`)

> **Status: implemented — telemetry (M3a) and tunables (M3b).** Steps 0–8 are done; only the
> deferred zRAM reconfiguration (Step 9) and device acceptance remain. Ids, units and shapes are frozen and confirmed against a device probe
> (`docs/modules/mem.md`); `snapshot` and `get` return every item below that the device offers, and
> `set` accepts the two tunables. Device timings and the event-noise thresholds are still the
> unverified part.

The memory module has two halves. **Telemetry** (`readonly` items, M3a) never writes a node and takes
no part in enforcement, boot-apply or safe-mode recovery. **Tunables** (`swappiness`,
`vfs_cache_pressure`, M3b) go through the same `apply` / `drift` / `sanitize_boot` / `persist` path
as the CPU module. Both halves are shipped: `schema` advertises the tunables only when the telemetry
they modulate is readable, so an unsupported device never shows half a page.

#### Tunables (`mem.swappiness`, `mem.vfs_cache_pressure`)

Only two knobs, both plain `/proc/sys/vm` integers, both `int_range` / `low` / `persist`.

| item | range | note |
|---|---|---|
| `mem.swappiness` | `0..=100`, or `0..=200` from kernel 5.8 | the ceiling is read from `/proc/sys/kernel/osrelease`, never assumed |
| `mem.vfs_cache_pressure` | `1..=1000` | `0` means "never reclaim dentries", so it is not offered |

`dirty_*` and `min_free_kbytes` are deliberately absent: the first is byte-configured and already
tuned on real ROMs, the second is a watermark whose wrong value causes the OOM it is meant to avoid.

- **Validate before writing.** A request is checked in full before the first write, so a rejected
  request never leaves the device half-applied.
- **Read back.** `applied` is the kernel's answer, not the request; `mismatch` lists what it refused.
- **Drift is repaired, but not forever.** When the persisted value and the live value disagree, the
  daemon writes it back. Every tick that still finds the item wrong counts as one repair attempt
  (asking twice inside one tick does not count twice, and it does not matter whether the value went
  back in between or never did). After **3 attempts on the same item within 30 minutes** SysFlow stops and
  leaves it alone for **6 hours**, emitting `mem_setting_contested` (category `settings`) once, with
  `{item, live, window_s, suppress_s}` in `metadata`. Losing a fight silently is worse than saying so.
- **Boot replay is sanitised.** A persisted value this kernel cannot accept (different kernel, edited
  config) is dropped at boot instead of failing the whole module.

Sources: `/proc/meminfo`, `/proc/pressure/memory`, `/proc/swaps`, `/sys/block/zram*/`. Item ids are
`mem.<name>`; zRAM items are `mem.zram.<name>` and PSI items are `mem.psi.<name>`.

| item | type | unit | meaning |
|---|---|---|---|
| `mem.total` / `mem.available` / `mem.free` / `mem.cached` | readonly | `kB` | `MemTotal` / `MemAvailable` / `MemFree` / `Cached` |
| `mem.anon` / `mem.shmem` / `mem.slab` | readonly | `kB` | `AnonPages` / `Shmem` / `Slab` (`Cached` already contains `Shmem`; clients must not add them) |
| `mem.dirty` | readonly | `kB` | `Dirty` + `Writeback` |
| `mem.swap_total` / `mem.swap_free` | readonly | `kB` | `SwapTotal` / `SwapFree` |
| `mem.swap.zram_kb` / `mem.swap.other_kb` | readonly | `kB` | `/proc/swaps` **used** space, split by device name (`zram*` vs everything else); a readable table with no swap gives `0`/`0`, a missing file omits both |
| `mem.psi.some_avg10` / `some_avg60` / `some_avg300` | readonly | `0.01%` | integer, `123` = 1.23 % |
| `mem.psi.full_avg10` / `full_avg60` / `full_avg300` | readonly | `0.01%` | integer |
| `mem.zram.count` | readonly | | number of `zram*` devices |
| `mem.zram.disksize` / `orig` / `compr` / `mem_used` | readonly | `kB` | summed over all zram devices; `mm_stat` bytes are divided by 1024 |
| `mem.zram.ratio` | readonly | `%` | integer percentage, `round(100 × sum(orig) / sum(compr))` from the summed byte totals (`295` = 2.95×), never an average of per-device ratios; omitted when `sum(compr)` is 0 |
| `mem.zram.writeback` | readonly | — | `1` when a zram device has a backing store (`backing_dev`), `0` otherwise. With writeback on, pages can live on flash, so `orig`/`ratio` no longer describe all swap traffic |
| `mem.kernel_stack` / `mem.page_tables` / `mem.percpu` | readonly | `kB` | kernel memory outside `Slab`; these fill part of the composition bar |
| `mem.vmalloc_used` | readonly | `kB` | vmalloc address space in use |
| `mem.gpu` | readonly | `kB` | `GpuTotal` where the kernel reports it (on S25 it equals kgsl `page_alloc` exactly) |
| `mem.mglru` | readonly | — | `1` when multi-generational LRU is enabled (`/sys/kernel/mm/lru_gen/enabled` non-zero), `0` when the switch exists and is off; absent on kernels without it. MGLRU dilutes what `swappiness` can promise, so clients should say so before offering the slider |
| `mem.vendor.rbin` / `mem.vendor.cma` / `mem.vendor.dmaheap` | readonly | `kB` | vendor **pool** sizes (`RbinTotal`, `CmaTotal`, `DmaHeapPool`). They are pools, not proven usage: clients must draw them as their own segment, apart from the measured items |

The composition items (`mem.kernel_stack` … `mem.vendor.*`) are optional: each appears only when
`/proc/meminfo` reports the field, so a kernel without it simply has fewer items.

**Absent fields are omitted, not `null` and not `0`.** A kernel without PSI has no `mem.psi.*` keys; a
device without zRAM has no `mem.zram.*` keys. Clients render a missing item as "not available" and
hide the section. `unsupported` is returned for the whole module only when `/proc/meminfo` itself is
unreadable.

**Units are final.** `mem.psi.*` is an integer in hundredths of a percent so low pressure keeps its
precision; clients must not re-scale. Sizes are `kB` as in §1.

**Cumulative counters are not exposed.** PSI `total` and `/proc/vmstat` counters are only useful as
differences, so they are consumed inside the module for `history` (below) and never appear in
`snapshot` or `get`.

#### History series

`sysflow history mem` follows §3.9. One sample per **300 s**. Series keys carry no
`mem.` prefix, like `battery`'s `level`.

| series | unit | derivation |
|---|---|---|
| `available_kb` | `kB` | `MemAvailable`, instantaneous |
| `swap_used_kb` | `kB` | `SwapTotal - SwapFree`, instantaneous |
| `zram_compr_kb` | `kB` | zRAM `compr`, instantaneous |
| `psi_some_pct` / `psi_full_pct` | `0.01%` | `Δtotal ÷ elapsed µs` over the sample interval |
| `pgscan_direct` | pages | interval difference |
| `allocstall` | count | interval difference, summed over zones |
| `swap_in_kb` / `swap_out_kb` | `kB` | `Δpswpin / Δpswpout × page size` |
| `refault` | pages | interval difference of `workingset_refault*` |
| `oom_kill` | count | interval difference (kernel OOM only) |

- **Averages, not peaks.** A difference keeps the *total* stall time of the interval but reports its
  *average* intensity. A 2 s `full` stall inside 300 s shows up as ~0.67 %, not as the 2 s burst
  it was. Clients must describe the series as "stall time in this interval", never as a peak.
- **Real elapsed time.** Rates divide by the measured time since the previous sample, not by 300 s,
  and that time is taken from the boot clock (`/proc/uptime`) so a wall-clock resync cannot distort
  it; the wall clock is only the fallback when `/proc/uptime` is unavailable.
  An interval longer than three nominal intervals (device was asleep) is still recorded but never
  raises events.
- **No sample after a rebaseline.** After a reboot (boot id change, uptime or counter regression) the
  first difference point is **omitted** (a gap in the series), not recorded as `0`.
- Counter names differ between kernels (`workingset_refault` vs `workingset_refault_file`/`_anon`);
  a counter that cannot be found removes its series rather than reporting `0`.
- A series whose *input* is unavailable is omitted rather than guessed: `zram_compr_kb` needs a zram
  device, and `swap_in_kb` / `swap_out_kb` need the kernel page size (`AT_PAGESZ`), which is read from
  the auxiliary vector because arm64 ships both 4 kB and 16 kB kernels.

#### Events

Emitted by the module's own sampling (no shell loop, no client inference), with the usual dedupe
keys (`docs/event-system.md`). Category is `pressure` for all of them.

| `event_type` | severity | trigger | dedupe |
|---|---|---|---|
| `mem_pressure_high` | `warning` | `psi_full_pct` at or above `3.00 %` for **3 consecutive** samples (15 min) | key `mem.pressure.high`, 6 h window |
| `mem_pressure_recovered` | `info` | below `1.00 %` for **3 consecutive** samples, only after a `high` | key `mem.pressure.recovered`, 6 h window |
| `mem_oom_kill` | `notice` | `oom_kill` difference > 0 | key `mem.oom_kill`, 6 h window |

A sample inside the dead band between the two thresholds resets both runs: "three consecutive" means
three in a row, not three eventually. A reboot ends the episode — neither `high` nor `recovered` is
reported across it — and a sample whose interval exceeds three nominal intervals (15 min) is recorded
but raises no event, because an average over a long sleep says nothing about the last five minutes.

The thresholds are **placeholders**, kept as constants in the module: they were chosen as ≈ 6× the
device's long-run mean (`0.52 %` on S25) and will be replaced once a quiet-window measurement exists.

`metadata` carries `available_kb`, `psi_full_pct`, `psi_full_avg60` and `swap_used_kb`; `mem_oom_kill`
adds `count` (kills since the previous sample). The display
state is not known to the module — `history` records it per sample instead (§3.9). `mem_pressure_high`
also tries to attach `last_low_memory_exit` (`package`, `timestamp`, `package_uid`, `rss`) parsed from
`dumpsys activity exit-info` — the record with the **newest timestamp**, not the last one in the dump
(the dump is grouped per package, so its order is not chronological); that is the only place a sample shells out, it happens only when the
event fires, and a failure simply omits the field.
`/proc/vmstat`'s `oom_kill` counts **kernel** OOM only; Android's `lmkd` kills are not guaranteed to
appear in it, so `mem_oom_kill` never claims "an app was killed".

### 3.23 Memory per-app ranking (`mem apps`)

```json
{"v":1,"ok":true,"data":{
  "available":true,"cached":false,"generated_at":1795452252,
  "limit":3,"total_pss_kb":1050000,"skipped":1,"pss_for_top_n_only":true,
  "entries":[
    {"uid":"u0a346","numeric_uid":10346,"name":"com.example.app",
     "packages":["com.example.app"],"pss_kb":480000,"swap_pss_kb":96000,"procs":2,"share":0.457}
  ]
}}
```

`sysflow mem apps [--limit N] [--refresh]` answers "which app holds the most memory right now". It
is a verb and never part of `snapshot`: it opens one `/proc/<pid>` entry per process.

- **Two-stage ranking.** Processes are ranked by `VmRSS`; only the top `limit` are read from
  `smaps_rollup` for `Pss` and `SwapPss`. `limit` defaults to 30 and is clamped to 1..100.
- **Estimates.** A process below the cut contributes its `VmRSS` instead of `Pss`, and the response
  sets `pss_for_top_n_only: true` so a client can present those numbers as approximate. It is
  `false` only when every ranked process was measured.
- **Aggregation** is per UID: all processes of an app sum together. `procs` is how many processes
  that UID had, and `share` is `pss_kb / total_pss_kb` rounded to three decimals.
- **Labels**: the package name from `/data/system/packages.list` (falling back to
  `cmd package list packages -U`), then the AID table, then `UID <n>`; never `null`. A UID carrying
  a user prefix (work profile, secure folder) is matched on `uid % 100000` and labelled
  `package (user N)`.
- **`uid`** is the short form (`u0a346`), the inverse of `battery apps`' `resolve_uid`;
  `numeric_uid` is the real UID.
- **Unreadable processes are skipped** and counted in `skipped`. Kernel threads have no `VmRSS` and
  are not counted, otherwise the number would be dominated by them.
- **Cost.** The ranking is cached for 60 s under `state/mem_apps.json`, keyed by `limit` because the
  PSS cut-off moves with it; the UID→package map has its own ten-minute cache
  (`state/mem_packages.json`). Measured on a five-process host tree at 5 ms cold / 8 ms served from
  cache; a device with several hundred processes is dominated by the `smaps_rollup` reads for the top
  N.

### 3.24 Memory breakdown (`mem breakdown`)

```json
{"v":1,"ok":true,"data":{
  "available":true,"cached":false,"generated_at":1795605540,
  "system_pss_kb":2100000,"user_pss_kb":2600000,"total_pss_kb":4700000,
  "processes":523,"measured":519,"estimated":3,"skipped":1
}}
```

`sysflow mem breakdown [--refresh]` splits the app-visible memory between **system** and **user**
applications. It is a verb, never a `snapshot` item: unlike `mem apps` (top-N by RSS) it measures PSS
for **every** process, because a split computed from a truncated list would be wrong in whichever
direction the cut fell. Expect a few hundred milliseconds; results are cached 60 s.

- **Classification is by UID**, the only classification the kernel gives for free: `uid < 10 000` is
  the platform (`system_server`, `surfaceflinger`, native daemons), `uid >= 10 000` is an app —
  including work-profile copies, whose UID carries a user prefix.
- **`estimated`** counts processes whose `smaps_rollup` could not be read (old kernel, SELinux): their
  `VmRSS` is used instead so the sum stays complete. **`skipped`** counts processes that disappeared
  between listing and reading.
- **These numbers do not add up to "used memory"** and must not be presented as if they did: PSS
  counts shared pages fractionally per process, and kernel / GPU / vendor pools are not app memory.
  Clients show this as its own layer, next to the physical composition rather than inside it.

### 3.25 Process module (`process ...`)

> **Status: implemented and verified on the S25 (v0.2.3, 2026-11-26).** The read-only verbs, the
> protection gate and the one-shot actions (`stop`, `oom`, `renice`, `sched`, `cpuset`,
> `freeze`/`unfreeze`) are covered by host tests against a fake `/proc` and were exercised on the
> device with read-back (`docs/modules/process.md`). Still open there: the optional cross-checks and
> the `am freeze` fallback (the cgroup leaf exists on the reference device).

The module id is `process` (not `proc`). It is **verb-only**: no schema items, excluded from
`snapshot` (`in_snapshot == false`), no `apply` / `drift` / boot replay, no history sampling. The
only writes are one-shot actions on a running process; none of them touch `config.json`.

#### `process list`

```sh
sysflow process list [--limit N] [--sort cpu|rss|name|pid] [--filter all|user|system]
                     [--query TEXT] [--sample-ms 500] [--no-foreground]
```

```json
{"v":1,"ok":true,"data":{
  "available":true,"generated_at":1795605540,"sample_ms":500,"clock_ticks":100,
  "total":742,"returned":2,"truncated":true,"skipped":2,
  "cpuset_groups":["top-app","foreground","background"],
  "foreground":{"available":true,"source":"dumpsys","package":"com.android.settings","pid":8123,
                "user":0,"cached":false,"disabled":false},
  "processes":[
    {"pid":8123,"ppid":701,"uid":10123,"user":0,"app_id":10123,
     "package":"com.android.settings","name":"com.android.settings",
     "cmdline":"com.android.settings","state":"S","threads":42,
     "rss_kb":182344,"cpu_pct":12.5,"cpu_ticks":63,
     "oom_score_adj":0,"frozen":false,"cgroup":"/uid_10123/pid_8123",
     "foreground":true,"system":false,"protected":false,
     "protected_reason":null}
  ]}}
```

- **Two passes.** The first pass reads `/proc/<pid>/{stat,status,cmdline,oom_score_adj,cgroup}`; after
  `sample_ms` the second pass re-reads **only `stat`** for the CPU delta. A process that vanished, or
  whose `starttime` changed (PID reuse), gets `cpu_pct:null` and `cpu_ticks:null`.
- **`cpu_pct` is per-core** (one decimal, 0–100 × cores; a process busy on four cores may read 400).
- `uid` / `user` / `app_id`: `app_id = uid % 100000`, `user = uid / 100000`. `package` is `null` when
  no package owns the UID (kernel threads, native daemons); `name` falls back to `Name:` then `pid N`.
- `foreground` is true for **every process of the foreground package**; the top-level
  `foreground.pid` is the resumed activity's process. `cached` says the 5 s lookup cache answered,
  `disabled` says `--no-foreground` skipped the lookup. With `--no-foreground` (or a failed
  `dumpsys`) `available` is `false` and `source` is `"none"`.
- `protected_reason` is present only when `protected` is true (`pid ≤ 2 is the kernel`,
  `kernel thread`, `uid < 10000 (platform)`, `system critical package`, `sysflow itself`). Clients
  show it next to a disabled action instead of guessing why.
- `package` is the process's **own** package when its `cmdline` is one. Platform UIDs
  (`uid < 10000`) and isolated sandbox UIDs report `null` rather than an arbitrary first package
  from the UID map; a remote process (`pkg:service`) reports its base package from the map.
- `name` strips the directory of an absolute `cmdline` (`/system/bin/netd` → `netd`); the full path
  remains in `cmdline`.
- `limit` defaults to 50 and is clamped to 1..200. Sorting is applied **before** truncation; `truncated`
  says more rows exist. `--filter` takes `all`, `user` (`uid >= 10000`), `system` (`uid < 10000`) or
  `protected` (every process the protection gate refuses: `pid ≤ 2`, kernel threads, platform UIDs,
  the denylist, SysFlow itself); `query` is a case-insensitive substring of package or name.
  `skipped` counts processes that could not be read (exit mid-scan, SELinux).
- The result is **not cached**; only the foreground lookup (5 s) and the UID→package map (10 min) are.
- `cpuset_groups` lists the existing `/dev/cpuset/<group>` directories that have a `tasks` node. It is
  the option list for `process cpuset`; when empty, the cpuset action must not be offered.
- `frozen` is present when a cgroup freezer reports state: v2 `cgroup.freeze` / `cgroup.events`
  (`frozen 1` covers parent-inherited freezes), else v1 `/dev/freezer/<path>/freezer.state`. It is
  omitted when neither mechanism exists.
- `stoppable` is the `stop-all` budget: how many running app packages the protection gate would
  accept right now (unprotected, with a package, minus the foreground package). It is counted over
  **every** process, independent of `--filter` / `--query` / `limit`, so clients can show it on the
  unfiltered list too.

#### `process get <pid>`

```json
{"v":1,"ok":true,"data":{
  "available":true,"pid":8123,"ppid":701,"uid":10123,"user":0,"app_id":10123,
  "package":"com.android.settings","packages":["com.android.settings"],
  "name":"com.android.settings","cmdline":["com.android.settings"],
  "state":"S","threads":42,"rss_kb":182344,"pss_kb":96400,"swap_pss_kb":0,
  "cpu_pct":12.5,"cpu_ticks":63,"sample_ms":500,
  "oom_score_adj":0,"nice":0,"rt_priority":0,"policy":0,"policy_name":"SCHED_OTHER",
  "cgroup":"/uid_10123/pid_8123","cpuset":"top-app","frozen":false,"start_time_ticks":123456789,
  "foreground":true,"system":false,"protected":false,"protected_reason":null,
  "clock_ticks":100}}
```

- `get` accepts a **PID only**; package lookup goes through `list --query`. A process that exits while
  being read returns `invalid_arg` with `detail.gone:true` instead of a half-filled object.
- `pss_kb` / `swap_pss_kb` come from one `smaps_rollup` read and are omitted when unreadable (the row
  keeps `rss_kb`). `nice` / `rt_priority` / `policy` are the scheduler fields from `/proc/<pid>/stat`;
  `policy_name` is the kernel name for `policy` (`SCHED_OTHER` / `SCHED_FIFO` / `SCHED_RR` /
  `SCHED_BATCH` / `SCHED_IDLE`, `SCHED_DEADLINE` if the kernel reports it). `frozen` follows the same
  rules as in `list`.
- `cpu_pct` here uses a fixed **200 ms** window (`sample_ms`) so opening a detail page does not pay
  the full list window; a process that exits or is recycled during it reports `null`.

#### `process stop <pid|package> [--user N]`

```json
{"v":1,"ok":true,"data":{
  "package":"com.example.app","user":0,
  "pids_before":[23123,23124],"pids_after":[],"verified":true,"already_stopped":false}}
```

A PID target is resolved to its package first: `am` has no stable per-PID force-stop. The package is
validated (`[A-Za-z0-9._]+`) and passed as an **argument**, never through a shell. The command then
polls for up to 2 s; `verified:false` means `am` returned success but processes survive. A package with
no running process skips `am` and reports `already_stopped:true`.

#### `process oom <pid|package> <adjustment>`

```json
{"v":1,"ok":true,"data":{
  "target":"com.example.app","adjustment":-1000,
  "targets":[{"pid":23123,"before":0,"applied":-1000,"verified":true}]}}
```

Range `-1000..=1000`. `oom_score_adj` is written per PID and read back; a package expands to all its
processes and is rejected **as a whole** if any expanded PID is protected. High risk, not persisted;
ActivityManager may reset it on the next state change.

#### `process renice <pid|package> <nice>`

```json
{"v":1,"ok":true,"data":{
  "target":"com.example.app","nice":-5,
  "targets":[{"pid":23123,"before":0,"applied":-5,"verified":true}]}}
```

Range `-20..=19`. Uses `setpriority(2)` first and reads `nice` back from `/proc/<pid>/stat`; when the
syscall fails it falls back to toybox `renice`, whose `-n` is an **increment** (`-n target − current`
on toybox 0.8.13). When neither path is available the verb returns `unsupported`.

#### `process sched <pid|package> <policy> [priority]` (experimental)

```json
{"v":1,"ok":true,"data":{
  "target":"com.example.app","policy":"SCHED_RR","policy_id":2,"priority":25,
  "persisted":false,
  "targets":[{"pid":23123,"before":"SCHED_OTHER (0)","applied":"SCHED_RR (25)",
              "verified":true,"mechanism":"sched_setscheduler"}],
  "note":"Scheduling policy is one-shot and may be reset by ActivityManager"}}
```

`policy` accepts `other` (0), `fifo` (1), `rr` (2), `batch` (3) and `idle` (5), or the numeric value.
Realtime policies (`fifo`, `rr`) require `priority` in `1..=99`; the others require `0` (the default).
Each PID is set with `sched_setscheduler(2)` and read back from `/proc/<pid>/stat`; `applied` is
`"<POLICY> (<priority>)"`. A PID that vanished or was reused is reported per target with
`mechanism:"gone"`; a refused syscall with `mechanism:"failed"` and `error`. If no PID could be
changed the verb fails with the first mapped error (`permission` for `EACCES` / `EPERM`, else `io`).
High risk, hidden behind the experimental section, not persisted.

#### `process stop-all [--foreground]`

```json
{"v":1,"ok":true,"data":{
  "stopped":["com.example.game","com.example.notes"],"packages":2,
  "skipped_protected":1,"skipped_unreadable":0,"skipped_foreground":"io.sysflow",
  "failed":[],"pids_after":[],"verified":true,"elapsed_ms":1812}}
```

One-shot force-stop of **every stoppable app package**: a package qualifies when it owns a running
process, that process passes the protection gate, and (by default) it is not the foreground package.
Protected processes are never part of the selection — kernel and platform processes have no package
to stop, and the denylist / SysFlow itself are refused outright — so "all" can never stop systemui,
telecom or SysFlow. Each package runs `am force-stop --user <user> <package>` exactly like
`process stop`; `--foreground` adds the foreground package back. All `am` calls run first, then one
shared verification window (2 s) covers every targeted PID: `pids_after` lists survivors (a PID that
still exists with the same start time), `verified` says all of them are gone, and `failed` carries
the packages whose `am` call errored (excluded from verification). `skipped_protected` counts
processes **with a package** the gate refused; kernel threads and platform processes have no package
and are skipped silently. Emits one `process_action` event with `action:"stop_all"`,
`target:"stop-all"`, the package / stopped / skipped counts and `verified`. High risk, behind the
experimental section in the APK; the CLI exposes it directly.

#### `process cpuset <pid|package> <group>` (experimental)

```json
{"v":1,"ok":true,"data":{
  "group":"restricted","persisted":false,
  "targets":[{"pid":23123,"before":"top-app","applied":"restricted","verified":true}],
  "note":"ActivityManager may move the process back on its next state change"}}
```

Advertised when a `/dev/cpuset/<group>/tasks` node exists; writability is verified immediately before
the first write, because a cheap `probe()` cannot prove what SELinux will allow later. Moves each PID
of the target
into an **existing** group; never creates or deletes groups. One-shot and not persisted.

#### `process freeze <pid|package>` / `process unfreeze <pid|package>` (experimental)

```json
{"v":1,"ok":true,"data":{
  "frozen":true,"mechanism":"cgroup-v2",
  "targets":[{"pid":23123,"before":0,"applied":1,"verified":true}]}}
```

Mechanism is probed: the cgroup v2 leaf `cgroup.freeze` first, then the cgroup v1
`/dev/freezer/<path>/freezer.state`, then `am freeze` / `am unfreeze`; if none exists the feature is
not advertised. `mechanism` names the path used (`cgroup-v2`, `cgroup-v1`, `am`). The
`cgroup.*` path is verified by reading the switch back; the `am` fallback can only trust the command's
exit status, so its targets carry `"verified": null` plus a `note` rather than a guessed `true`. High
risk, hidden behind the experimental section, not persisted (a reboot thaws everything).

#### Protection and errors

Protected targets are rejected with:

```json
{"v":1,"ok":false,"error":{
  "code":"invalid_arg","msg":"uid 1000 (system) is protected",
  "detail":{"protected":true,"reason":"uid < 10000"}}}
```

The check order is: `pid ≤ 2` → kernel thread → `uid < 10000` → package denylist → SysFlow itself
(§3.25 〈保护名单〉). Protection is evaluated against the **current** process
state, and a package action whose expansion contains any protected PID is rejected without writing
anything. A vanished target is `invalid_arg` with `detail.gone:true`; an out-of-range value is
`invalid_arg` with `detail.range:[min,max]`.

#### Structured audit events

Every action that reaches the write stage emits one `process_action` event (`category: "action"`,
producer `process`) to the module-owned journal (`docs/event-system.md`). Validation failures and
protected targets return before any event is written. Severity is `info` when the read-back confirmed
every PID, `warning` when some PID survived or could not be verified. `metadata` always carries
`action`, `target` and `verified`, plus the action's own fields: `user` and
`pids_before` / `pids_after` for `stop`; `adjustment` for `oom`; `nice` for `renice`; `policy` /
`priority` for `sched`; `group` for `cpuset`; `frozen` / `mechanism` for `freeze` / `unfreeze`.
`applied` is included where a value is written, and `pids` wherever a package expanded. Event-store
failures are ignored so they never fail the action.

#### `caps` features

Free-form strings owned by the module: `list`, `foreground`, `stop`, `stop_all`, `oom_score_adj`,
`renice`, `sched`, `cpuset`, `freeze`. Clients must treat an absent feature as "hide the control",
exactly as for other modules. `supported:false` with a `reason` hides the whole module.

### 3.26 Storage module (`storage.*`)

> **Status: implemented on the host (Steps 0–5); device acceptance pending.** The items, the two
> queue tunables and the `io` / `usage` / `trim` verbs are covered by host tests against a fake
> `/sys` and `/proc`; the device matrix in `docs/modules/storage.md` is filled by running
> `sysflow storage probe` on the phone.

The module id is `storage`. Unlike the process module it participates in `snapshot`: capacity and
boot-cumulative I/O counters are cheap reads. Throughput needs an interval and is therefore a verb
and a history series, never a snapshot item.

#### Items

| item | type | unit | meaning |
|---|---|---|---|
| `storage.data.total_kb` / `used_kb` / `free_kb` / `avail_kb` | readonly | kB | `statvfs` on `/data`: `used = total − free`; `avail` is what a non-root writer can use |
| `storage.data.used_pct` | readonly | % | integer percentage, `used / total` |
| `storage.sdcard.*` | readonly | kB / % | only when `/storage/emulated/0` is a **different** device than `/data` (normally it is not) |
| `storage.device.name` | readonly | — | sysfs block name of the physical device behind `/data` (e.g. `sda`) |
| `storage.device.size_kb` | readonly | kB | whole-device size (`/sys/block/<dev>/size` × 512) |
| `storage.device.model` | readonly | — | `device/model`, when the kernel exposes it |
| `storage.device.rotational` | readonly | — | `queue/rotational == 1` |
| `storage.device.health_pct` | readonly | % | remaining write-endurance estimate from a JEDEC `life_time` / `life_time_estimation` counter (`0x01..0x0a` = 10 %…100 % used, `0x0b` = exhausted). Omitted when the vendor exposes no counter in that format |
| `storage.scheduler` | enum / low / persist | — | current I/O scheduler; options are the kernel's own list |
| `storage.read_ahead_kb` | int_enum / low / persist | kB | `queue/read_ahead_kb`; offered values are 128…4096, plus the current value if it is outside that set |
| `storage.io.read_kb` / `write_kb` | readonly | kB | sectors × 512 bytes, cumulative since boot |
| `storage.io.read_ios` / `write_ios` | readonly | — | completed requests since boot |

Both tunables apply to the **physical** device behind the mount (`dm-5 → sda` through
`/sys/block/dm-5/slaves/`), because device-mapper nodes have no queue scheduler. A missing physical
device makes the module report `unsupported` rather than writing to the wrong node.

- **Validation before writing.** A value outside the kernel's option list is `invalid_arg` and
  nothing is written. The two items are written in dependency order and rolled back if the second
  write fails.
- **Read back.** `applied` is the kernel's answer; `mismatch` lists refused keys.
- **Drift is repaired** through the normal daemon loop; a value the ROM keeps resetting follows the
  same back-off policy as the other modules.
- **Boot replay is sanitised**: a scheduler removed by a kernel update or a read-ahead outside the
  offered set is dropped instead of failing the whole module.

#### `storage io`

```sh
sysflow storage io [--interval-ms 1000]
```

```json
{"v":1,"ok":true,"data":{
  "device":"sda","model":"Samsung UFS","scheduler":"mq-deadline","interval_ms":1000,
  "read_kb":2048,"write_kb":512,"read_iops":12.0,"write_iops":3.0,"util_pct":4.5,
  "total_read_kb":10000,"total_write_kb":4000}}
```

- Two readings of `/proc/diskstats` separated by `interval_ms` (clamped to 300..5000); rates divide
  by the **measured** elapsed time.
- `util_pct` is `Δ(io_ms) / elapsed`, clamped to 100. `read_kb` / `write_kb` are for the interval;
  `total_*` are cumulative since boot.
- A counter that went backwards is saturated to zero (device reset), never reported negative.

#### `storage usage`

```sh
sysflow storage usage [--path /data] [--limit 20] [--budget-ms 3000]
```

```json
{"v":1,"ok":true,"data":{
  "path":"/data","partial":false,"elapsed_ms":412,"denied":0,"visited":18342,
  "limit":20,"total_kb":5242880,
  "entries":[{"name":"media","path":"/data/media","kb":3145728,"files":12034,"dirs":412}]}}
```

- Walks the top-level entries of `path`, each with its recursive size, and sorts by allocated bytes
  (`st_blocks × 512`, not apparent size).
- `path` is usually `/data` (the whole data partition, so top-level entries are `app`, `data`,
  `media`, `system`, …) or `/storage/emulated/0` (the user-visible internal storage: `DCIM`,
  `Download`, `Android`, …). These are two views of the **same** blocks — `/storage/emulated/0` is
  `/data/media/0` — so their totals must never be added together.
- **Root mode.** `--path /` is special: `/` is the read-only rootfs, so entries that are mounts
  (`/data`, `/system`, `/cache`, `/efs`, …) are reported as their filesystem **used/total** instead
  of being walked (walking `/data` would defeat the time budget), while rootfs files and directories
  are walked normally. Every entry carries `kind`: `dir`, `file`, `mount`, `pseudo` (`proc`, `sys`,
  `dev`), `view` (`/storage`, `/mnt`, `/apex`) or `symlink`. `mount` entries also carry
  `total_kb`, `used_pct`, `device` and `fstype`, and `kb` is their used space; `pseudo`/`view`/
  `symlink` entries have `kb: 0` and are not counted. The response sets `"mode":"root"`.
- **Time-bounded**: stops at the budget and reports `partial:true`; `visited` says how far it got.
- **Symlinks are never followed and other filesystems are not crossed**, so `/data/media` (and bind
  mounts) cannot be counted twice. Unreadable entries increment `denied` instead of failing.
- `limit` is clamped to 1..100. This is the heaviest verb in SysFlow; the APK only runs it on an
  explicit tap.

#### `storage partitions`

```sh
sysflow storage partitions
```

```json
{"v":1,"ok":true,"data":{"available":true,"partitions":[
  {"mount":"/data","device":"/dev/block/dm-5","fstype":"f2fs",
   "total_kb":243000000,"used_kb":198000000,"free_kb":45000000,"avail_kb":44000000,"used_pct":81},
  {"mount":"/system","device":"/dev/block/dm-2","fstype":"erofs",
   "total_kb":4200000,"used_kb":4100000,"free_kb":100000,"avail_kb":100000,"used_pct":97}]}}
```

- The honest **whole-device** view: every real mount with its `statvfs` numbers, heaviest first.
- Pseudo filesystems (`proc`, `sysfs`, `tmpfs`, `cgroup*`, …) and duplicate views (`/storage/*`,
  `/mnt/*`, which expose the same blocks as `/data`) are filtered out, so rows can be added without
  double counting.
- This is **not** a directory walk of `/`: the rootfs holds only the init files, while the space
  lives on the mounts listed here. Use `storage usage` for a tree under one mount.

#### `storage trim`

```sh
sysflow storage trim [--path /data]
```

```json
{"v":1,"ok":true,"data":{
  "path":"/data","binary":"/system/bin/fstrim",
  "trimmed_bytes":131072,"output":"/data: 131072 bytes trimmed","ms":840}}
```

- Runs `fstrim -v <path>` once. Only `/data` (or `/storage/emulated/0`) is accepted, so a typo cannot
  trim an arbitrary mount.
- Not persisted, not part of drift, never replayed at boot. `unsupported` when the ROM has no
  `fstrim` binary.

#### `caps` features

Free-form strings owned by the module: `data`, `sdcard`, `io`, `scheduler`, `read_ahead`, `trim`,
`usage`. Clients hide the corresponding control when a feature is absent.

#### History and events

`storage` samples every **300 s** into `history/storage.jsonl`:

| series | unit | source |
|---|---|---|
| `used_kb` / `free_kb` | kB | `statvfs` on every sample |
| `used_pct` | % | derived from the two above |
| `read_kb` / `write_kb` | kB | `Δ` of `/proc/diskstats` sectors × 512, divided by the measured interval |
| `io_util_pct` | % | `Δ(io_ms) / Δt` |

The first sample after a boot (or after a counter regression) omits the delta series rather than
writing `0`. Events: `storage_low_space` (warning, category `space`) when `/data` crosses **90 %**
used, and `storage_space_recovered` (info) when it falls to **85 %** or below; both are deduped and
hysteretic so a bar hovering at the line does not emit every five minutes.

### 3.27 Display module (`display.*`) — implemented and device-accepted

> **Status: implemented (2026-11-28 → 2026-11-29), measured on two device runs (Samsung,
> Android 16, 1440x3120) and accepted on the device (2026-12-03).** Six items (two read-only, four
> writable), the `display` verbs (`probe`, `info`, `brightness`), the two events and the 5-minute
> history all ship, and the APK has a 显示管理 page. Design: `docs/display-module-plan.md`;
> measurements and the acceptance record: `docs/modules/display.md`.

The module id is `display`, the id the daemon already uses for its screen-transition events, so
existing `display` events keep their meaning. It participates in `snapshot`, and both read paths are
answered from on-disk caches so a 2 s poll does not fork: measured cold 2 commands (one
`settings list system` + one `dumpsys display`), warm 0 commands.

#### Implemented now: `display probe`

Hidden developer diagnostic, not part of the stable contract (§3). It dumps the backlight nodes, times
each `settings get` the module will need, shows the raw `dumpsys display` mode lines, and records
which `cmd` services and `wm` exist, so the device matrix is filled from measurements instead of
guesses:

```json
{"v":1,"ok":true,"data":{
  "backlight":{"nodes":[{"name":"panel0-backlight","raw":812,"max":2047,"pct":40}],
               "chosen":"panel0-backlight","pct":40},
  "settings":{"supported":false,"reads":{}},
  "dumpsys_display":{"ok":false,"error":"dumpsys not found"},
  "cmd":{"available":false},
  "wm":{"available":false},
  "notes":["no settings binary: the settings-backed items cannot land on this ROM"]}}
```

Every block is failure tolerant: a missing binary or an unexpected OEM format only makes its own block
report the problem and add a `notes` entry, never fails the probe. `settings` reports one
`{"raw": …, "ms": …}` (or `{"error": …, "ms": …}`) per key, plus the timing of the batched
`settings list system` alternative, because whether five forks fit the 30 s cache is decided from
those numbers.

It also carries the three fields that identify which setting actually holds the refresh policy
(`settings.related_keys` — every refresh/rate/display/screen key, from the same listing;
`dumpsys_display.device_info` and `.mode_specs` — those two lines unclipped to 2000 characters). They
were added because the reference device's "maximum 80 Hz" choice does not appear in
`peak_refresh_rate`, so the effective key has to be measured rather than assumed.

#### Items

| item | type | persist | meaning |
|---|---|---|---|
| `display.brightness_pct` | readonly | — | brightness the user sees: `round(screen_brightness / 255 * 100)`, 0..100 |
| `display.current_refresh_rate` | readonly | — | Hz of the mode `mActiveModeId` points at |
| `display.screen_timeout_ms` | int_enum | **false** | 15 s … 30 min, written to `screen_off_timeout` |
| `display.auto_brightness` | bool | **false** | written to `screen_brightness_mode` (1 = auto) |
| `display.peak_refresh_rate` | int_range | **false** | 24..240 Hz, written to `peak_refresh_rate` |
| `display.min_refresh_rate` | int_range | **false** | 24..240 Hz, written to `min_refresh_rate` |

**Why `brightness_pct` comes from settings and not from the backlight node.** On the reference device
the node reports `119 / 12750` (0.9 %) while the framework reports `Display Brightness=0.0464` and
`screen_brightness=13` (~5 % of 255). The panel is driven through a vendor nits curve
(`mMinimumBrightnessCurve`), so the raw node is monotonic but **not linear** and must not be shown as
a percentage. The raw nodes stay available in `display info` for diagnostics.

**Writing.** `get` answers for every item the schema offers, including the current value of
the four writable ones, so a client can draw a control without a second call. `set` validates, writes
`settings put system <key> <value>`, then reads the value back **without** the settings cache and answers
with the read-back (never an echo). `--persist` is rejected (§3.7): Android owns these values, so SysFlow
keeps no copy, replays nothing at boot and never repairs drift on them.

- Refresh rates are floats in the settings database (`120.0`) and integers in the item; the read-back is
  compared numerically, so a request for 120 is satisfied by `120.0`.
- **A stock device has neither key set**: `settings get` answers the literal string `"null"`,
  which the module treats as "absent" and omits from `get`. Two device runs show the keys appearing
  (`120.0` / `80.0`, mode-spec floor 80) and disappearing (floor 60) together with the customisation, so
  the AOSP meaning holds on that ROM; a ROM that ignores them still surfaces a `mismatch` instead of a
  fake success. `display probe` reports `settings.related_keys`, the full `DisplayDeviceInfo` and
  `mDisplayModeSpecs` lines so the same question can be answered on another device.
- `min_refresh_rate` may not exceed `peak_refresh_rate`, judged against the requested value or the
  current one when only one side changes; the write order is peak then min so the floor never
  transiently exceeds the ceiling.
- A failed write rolls the already-written keys back to their previous raw values. A key that was
  unset before cannot be restored and is left alone.

`display.color_mode` / `night_mode` are **not part of the module**: `cmd display`, `cmd uimode` and
`cmd color_display` do not exist on the measured ROM (all three exit 255), so there would be nothing
honest to expose.

Verbs: `display probe` (hidden), `display info`, `display brightness <pct> [--keep-auto]`.
Planned: `display state`.

#### `display brightness <pct> [--keep-auto]`

```json
{"v":1,"ok":true,"data":{"requested_pct":50,"applied_pct":50,"raw":128,"scale":255.0,
  "auto_brightness_before":true,"auto_brightness_after":false,"ms":53}}
```

A verb, not an item: brightness is the knob of the moment, and persisting it would make the daemon
fight the user every time they touch the system slider. Consequences:

- `pct` is 1..100; 0 is rejected because the framework reads it as "panel off".
- The value written is `round(pct * 255 / 100)` on the `screen_brightness` scale, and the answer carries
  the **read-back** percentage, not the request. A ROM that clamps reports `"mismatch": true`.
- While auto-brightness is on, the verb switches to manual first, exactly like dragging the system
  slider does; `--keep-auto` preserves the adaptive mode. If the brightness write then fails, the
  automatic mode is restored.
- Nothing is persisted and nothing is replayed at boot.
- The percentage comes from the settings scale, **never** from the backlight node: on the reference
  device the node reads 0.9 % while the framework reports 4.6 % (the panel runs through a vendor nits
  curve).

`display info` returns the page's detail document: panel geometry (`width`/`height`/`density` from
`dumpsys display`), `rates` (de-duplicated, descending, whole Hz), `current_hz`, the raw
backlight nodes with the chosen one, and a `brightness` object carrying `pct`, the raw
`setting`, the `scale` (255), `auto` and the framework's own `framework_fraction` for diagnosis.

`caps` features, each tied to the source that can honour it:

| feature | appears when |
|---|---|
| `backlight` | a readable backlight node exists |
| `brightness` | a `settings` binary exists |
| `brightness_set` | a `settings` binary exists (the brightness verb) |
| `screen_timeout` | a `settings` binary exists |
| `auto_brightness` | a `settings` binary exists |
| `refresh_rate` | a `dumpsys` binary exists |
| `refresh_rate_set` | both `settings` and `dumpsys` exist (the writable window needs the mode list) |

The module is `supported` as soon as any of the three sources exists. `info` is not a feature: the
`display info` verb is always available when the module is, and its payload omits whatever the device
did not answer.

#### Events

Because every item is `persist: false`, the registry's generic `settings_applied` path never fires for
this module. The module writes its own events instead, **after the read-back**, so a ROM that ignored
the write produces no event at all:

| category | event_type | severity | emitted when | metadata | dedupe |
|---|---|---|---|---|---|
| `power` | `display_refresh_rate_changed` | notice | the peak or min rate actually changed | `peak_before`, `peak_after`, `min_before`, `min_after` | `display.refresh`, 30 s |
| `power` | `display_brightness_mode_changed` | info | automatic brightness actually changed | `auto_before`, `auto_after`, `source` (`display.auto_brightness` or `display.brightness`, plus `pct` for the verb) | `display.auto_brightness`, 30 s |

Moving the brightness slider through `display brightness` while adaptive brightness is on counts as a
mode change and is reported with `source: "display.brightness"`; `--keep-auto` reports nothing because no
mode changed. A `mismatch` from `set` still surfaces as `runtime_state_mismatch` through the generic
path. `display_color_mode_changed` is dropped with the colour mode itself.

#### History

`display` samples every **300 s** into `history/display.jsonl`:

| series | unit | source |
|---|---|---|
| `brightness_pct` | % | `settings screen_brightness` / 255 |
| `refresh_hz` | Hz | the active `DisplayMode` of the last display dump |
| `auto_brightness` | 0/1 | `settings screen_brightness_mode` |

Missing values are omitted, never written as 0. Both reads are cache-backed, so a sample normally
costs no fork at all; the first sample after a cache expiry pays one `settings list system` and one
`dumpsys display`.

### 3.28 App manager module (`app ...`) — designed, not implemented

> **Status: designed 2026-11-28, not implemented.** Design: `docs/app-manager-module-plan.md`.

The module has **no schema items**, like the process module (§3.25): every operation is a one-shot
verb on a package, and the module is excluded from `snapshot`. Nothing is written to
`config.json` — `pm disable-user`, `pm hide` and `uninstall --user N` are persisted by
PackageManager itself, so replaying them at boot would fight the user. The only module state is
`state/app.json` (inventory cache, user protection list, export defaults).

Verbs: `app probe` (hidden), `app list`, `app get`, `app disable|enable`,
`app hide|unhide`, `app clear-data --yes`, `app uninstall --yes [--keep-data]`,
`app install-existing`, `app export-apk`, `app export-list`, `app apply-list --yes`,
`app protect|unprotect|protected`, `app permissions`.

Protection gate, in this order: platform UID (`uid < 10000`), fixed denylist, the user's protection
list (refused even with `--force`), current launcher, current IME, Settings (`--force` required for
the last three), and any package that would expand to a protected UID.

`caps` features: `list`, `detail`, `disable`, `hide`, `clear_data`,
`uninstall`, `install_existing`, `export_apk`, `protection`.

Events: `app_action` (action/notice, warning for `clear_data` and `uninstall`),
`app_list_applied` (action/info).

### 3.29 Network module (`network.*`) — telemetry, Private DNS and Data Saver implemented

> **Status: phase 1 implemented 2026-11-30; phase 2 steps 4–5 (`network dns`, `network data-saver`)
> implemented 2026-12-03.** Plan: `docs/network-module-plan.md`. Measurements, host fixtures and the
> open device questions: `docs/modules/network.md`. The rest of phase 2 (per-UID traffic ranking,
> connection list) and phase 3 (the per-app iptables firewall) are designed and not implemented;
> their ids are listed at the end of this section and must stay `unsupported` until `caps` reports
> their features.

Phase 1 is **read-only**. Every item below is `readonly` and `persist: false`, so the module writes
no `config.json`, takes part in neither `drift` nor boot replay, and its `reset` only drops the
module's own `state/network.json`.

| item | type | scope | risk | persist | unit | meaning |
|---|---|---|---|---|---|---|
| `network.rx_kb` / `network.tx_kb` | readonly | global | low | false | kB | cumulative receive/transmit bytes over non-loopback interfaces |
| `network.link` | readonly | global | low | false | — | `wifi`/`mobile`/`ethernet`/`vpn`/`none`/`unknown` |
| `network.default_iface` | readonly | global | low | false | — | interface holding the lowest-metric default route |
| `network.tcp_established` | readonly | global | low | false | — | `ESTABLISHED` rows of `/proc/net/tcp{,6}` |

```json
{"v":1,"ok":true,"data":{"network.rx_kb":1048576,"network.tx_kb":209715,
  "network.link":"wifi","network.default_iface":"wlan0","network.tcp_established":12}}
```

- **`kB` is 1024 bytes**, the same unit `storage.*` uses, so two numbers on one page never disagree
  about what a "kB" is. Loopback (`lo`) is excluded: local traffic is not network usage.
- **A missing source omits its item; it is never reported as `0`.** "No counter" and "no traffic"
  are different facts, and a client that shows 0 B would be claiming the second one.
- **`link: "none"` means "no default route"** (airplane mode, or no network at all) and is only
  reported when at least one routing table was readable. When neither `/proc/net/route` nor
  `/proc/net/ipv6_route` can be read the item is omitted instead, and `network interfaces` reports
  `"link": "unknown"`.
- `network.default_iface` is **omitted** whenever there is no default route: an empty string would
  look like an interface named "".
- `link` is derived from the default interface's **name** (`wlan*`/`wifi*` → `wifi`,
  `rmnet*`/`ccmni*`/`pdp*`/`wwan*`/`seth*` → `mobile`, `eth*` → `ethernet`, `tun*`/`ppp*`/`wg*`/
  `ipsec*` → `vpn`, anything else → `unknown`). No `dumpsys` call is involved, so the value is
  available in a 2 s snapshot poll; a name the table does not cover is reported as `unknown` rather
  than guessed at.
- **`network.link` and `network.default_iface` are the legacy main-table view.** Android selects the
  real route by fwmark/`ip rule`, so once two networks are up (Wi-Fi next to cellular) the main
  tables can name the wrong interface — measured on the reference device on 2026-12-04, where the v6
  main table pointed at the cellular link. A client that must show the *current* link uses the
  `egress` field of `network interfaces`; the items stay as the cheap, fork-free approximation used
  by `snapshot` and history.
- `snapshot` touches exactly three files and forks nothing: `/proc/net/dev`, `/proc/net/route`
  (`/proc/net/ipv6_route` only when the v4 table has no default) and `/proc/net/tcp{,6}`.

#### `network interfaces`

A verb, not a snapshot item: it resolves addresses with one `ip -o addr show` fork. Never cached —
an address list is wrong the moment the device changes network, and the call is cheap.

```json
{"v":1,"ok":true,"data":{"elapsed_ms":9,"link":"wifi","default_iface":"wlan0",
  "egress":{"iface":"wlan0","kind":"wifi"},
  "rx_kb":1048576,"tx_kb":209715,
  "ifaces":[
   {"name":"wlan0","kind":"wifi","up":true,"carrier":true,"mtu":1500,"mac":"aa:bb:cc:dd:ee:ff",
    "speed_mbps":866,"rx_kb":1048576,"tx_kb":209715,
    "addresses":["192.168.1.23/24","fe80::1/64"]},
   {"name":"rmnet_data0","kind":"mobile","up":true,"carrier":false,"mtu":1500,
    "rx_kb":0,"tx_kb":0,"addresses":["10.12.34.56/30"]}]}}
```

- `kind` follows the same prefix table as `network.link`, plus `loopback` for `lo`.
- `up` is `operstate` `up` (or `unknown`, which is what loopback and several virtual drivers report
  permanently); `carrier` is the driver's own flag when it exposes one.
- `speed_mbps` is omitted when the kernel answers `-1` or an error (a down link has no speed), `mac`
  is omitted when the node is empty. A Wi-Fi MAC is often randomised on Android 10+; it is reported
  as the kernel says it, and a client must not interpret it.
- `addresses` come from `ip -o addr show` (both families). Without a usable `ip` binary the verb
  falls back to `/proc/net/if_inet6`, which covers IPv6 only, rather than reporting no address.
- `egress` is the kernel's own answer to "where would a packet to the internet leave?" (`ip route get
  1.1.1.1`, `dev <iface>` parsed, kind by the same prefix table). It costs a second fork inside this
  verb and is the authoritative current link; `link`/`default_iface` above remain the main-table
  view. Omitting `egress` means the lookup failed — never a guessed interface. An IPv6-only network
  can answer a different interface than the v4 lookup, which is why the verb reports the v4 lookup
  and the probe records both.
- A missing counter row leaves `rx_kb`/`tx_kb` out for that interface; the top-level totals are
  omitted when no row parsed at all.

#### `network dns` / `network dns set --mode off|opportunistic|hostname [--hostname H]`

Private DNS is a **verb**, not an item: Android already persists `private_dns_mode` and
`private_dns_specifier`, so replaying them at boot would overwrite a user choice the system kept
anyway. Present only when `caps` reports the `dns` feature (a `settings` binary exists).

```json
{"v":1,"ok":true,"data":{"mode":"hostname","hostname":"dns.example.com",
 "supported_modes":["off","opportunistic","hostname"],"source":"settings","cached":false,"ms":54}}
```

- The read path is two `settings get global` calls (~25 ms each) behind a **60 s** cache
  (`state/network-dns.json`), because the network page polls every 5 s.
- `mode` is `null` when the ROM has the key unset (`settings get` prints the literal `null`).
  `hostname` is reported in `hostname` **and** `opportunistic` mode: Android's "Automatic" mode keeps
  the provider in `private_dns_specifier` too (the reference device runs `opportunistic` with a
  NextDNS specifier). `off` ignores the specifier, so it is not reported there.
- `network dns set` writes `private_dns_specifier` **first** and `private_dns_mode` second: a mode of
  `hostname` without a specifier is a resolver that cannot resolve. If the second write fails, the
  specifier is restored (or the key deleted when it was unset before).
- `--hostname` is required for `--mode hostname`, accepted for `--mode opportunistic` (the
  "Automatic" provider) and rejected for `off`; it must be a bare DNS name (1–253 bytes, no
  whitespace, `/` or `:`), validated **before** any write.
- The read-back after the writes is cold (the cache is dropped first). A ROM that ignores the write
  reports `"mismatch": true` and keeps its own value; it is not treated as success.
- Each real transition emits `network_dns_changed` (below); a write the ROM ignored emits nothing.

#### `network data-saver` / `network data-saver set on|off`

The framework's "restrict background" switch. A verb for the same reason as Private DNS: Android
persists it, so SysFlow never replays or drift-repairs it. Present only when `caps` reports the
`data_saver` feature (a `cmd` or a `settings` binary exists).

```json
{"v":1,"ok":true,"data":{"enabled":true,"source":"cmd netpolicy","before":false,"ms":90}}
```

- Two backends, tried in this order: `cmd netpolicy set|get restrict-background true|false` (the real
  policy switch, which also owns the "unrestricted apps" list), then the fallback
  `settings put|get global data_saver_mode enabled|disabled`. `source` says which one answered;
  whether the fallback key drives anything on a given ROM is what `network probe` measures.
- `cmd_error` is present when the policy service failed or ignored the write and the fallback had to
  answer — that is the explanation, not an error.
- `enabled` is **omitted** when neither backend can be read: "unknown" is not "off".
- The read path is cached for **60 s** (`state/network-data-saver.json`); a write drops the cache.
- The write is verified by a cold read-back (a `cmd netpolicy set` exit code is not evidence).
  `mismatch: true` means the ROM kept its own value.
- `before` is omitted when the previous state could not be read. A real transition emits
  `network_data_saver_changed`; a no-op write emits nothing.

#### History and events

`network` samples every **300 s** into `history/network.jsonl`:

| series | unit | derivation |
|---|---|---|
| `rx_kb` / `tx_kb` | kB | difference of the cumulative byte counters over the measured interval |
| `tcp_established` | — | instantaneous count |

- `rx_kb` / `tx_kb` are the **traffic moved during that interval** (not a per-second rate), so a
  5 min point of 102 400 means 100 MiB moved in those five minutes. A client that wants a rate
  divides by the interval.
- The first sample after a boot, and any sample whose counters went backwards, **omits** the
  difference series instead of writing `0` — the same rule as `storage` (§3.26).
- Sampling runs in the daemon and needs no client; `history network` reads what it recorded.

| category | event_type | severity | emitted when | metadata | dedupe |
|---|---|---|---|---|---|
| `network` | `network_link_changed` | notice | the default route or the link kind changed | `link_before`, `link_after`, `iface_before`, `iface_after` | `network.link`, 30 s |
| `network` | `network_dns_changed` | notice | the Private DNS mode or hostname changed | `mode_before`, `mode_after`, `hostname_before`, `hostname_after` | `network.dns`, 30 s |
| `network` | `network_data_saver_changed` | info | the Data Saver switch moved | `enabled_before`, `enabled_after`, `source` | `network.data_saver`, 30 s |

The comparison is against the **stored** baseline, so a daemon restart neither swallows a change nor
repeats one. The first sample after an install only records the baseline: learning the current link
is not a change.

#### Reserved for phases 2 and 3 (not implemented)

| item | type | scope | risk | persist |
|---|---|---|---|---|
| `network.tcp_congestion_control` | enum | global | low | **true** |
| `network.firewall.enabled` | bool | global | **high** | **true** |
| `network.firewall.block_wifi` | bool | app | **high** | **true** |
| `network.firewall.block_mobile` | bool | app | **high** | **true** |

Those four are ordinary persisted settings because the kernel drops iptables rules and sysctl values
on reboot, so they must be replayed by `apply-boot` and repaired by the daemon's drift loop. Private
DNS and Data Saver will stay **verbs**, because Android already persists them — the same reasoning
that makes the display items `persist: false` (§3.27).

Verbs reserved for later phases: `network connections`, `network apps`,
`network firewall status|off|resync`. Features reserved: `apps`, `firewall`, `tcp_tuning`.
Events reserved: `network_firewall_applied`, `network_firewall_failed`,
`network_firewall_disabled`.

`caps` features shipping today: `interfaces`, `counters`, `link`, `sockets`, `dns`, `data_saver`.
The module is `supported` when `/sys/class/net` or `/proc/net/dev` is readable.

## 4. Generated client types

`core/sysflow-types` is the Rust source of truth for the wire model. Regenerate the client model
instead of editing it by hand:

```sh
tools/gen-types.sh
# writes app/src/main/kotlin/io/sysflow/core/model/Protocol.kt
```

The generator (`cargo run -p sysflow-types -- --ts <file> --kotlin <file>`) still supports a
TypeScript target, but no TypeScript model is generated today: the module WebUI is plain JS over the
JSON envelope (`docs/webui-console.md` covers why), so `gen-types.sh` passes `--kotlin` only.

Kotlin uses kotlinx.serialization with `@SerialName` and leaves module payloads
(`snapshot.modules`, `settings`, `defaults`) as `JsonObject`, because each module has its own dynamic
items. `Envelope<T>` / `ProtocolError` are shared by every response.

Generated types today: `ErrorCode`, `ItemType`, `Scope`, `Risk`, `ProtocolError`, `Caps`,
`CapsData`, `SchemaItem`, `Schema`, `ApplyResult`, `SnapshotData`, `CheckData`, `VersionData`,
`SafeStatus`, `HistoryData` (including the `points` field from §3.9), `DaemonStatus` (with the optional
`screen`, `screen_age_s` and `screen_checked_at` fields). Two known gaps: the generated `DaemonStatus`
still omits `enabled` and `interval_s` — the CLI also returns those — and there is no `BootStatus`
type, so `boot status` is still parsed as `JsonObject`.

## 5. Compatibility

### Compatibility policy

`protocol` is an integer bumped only for **incompatible** changes. Additive changes — a new optional
field, item, verb, feature string or event type — never bump it: clients must ignore unknown JSON
fields and treat a missing new field as absent/`null` (§1), so a module can be upgraded alone and an
older APK keeps working. That additive-only rule is what keeps the strict check below rare.

The APK compares `version.protocol` with its own generated `PROTOCOL_VERSION` for **exact equality**
(`SysFlowClient.verifyProtocol`) and refuses to talk to the module when they differ. There is no
`MIN_SYSFLOW_PROTOCOL` and no "older vs newer" split: the single message names both versions and asks
the user to update the module *or* the app (`协议版本不匹配：模块 1，应用 2。请更新模块或应用。`). The
module WebUI applies the same equality rule against `caps.protocol`, so a mismatch also stops the
rescue console. The mock module (`SYSFLOW_MOCK=1`) runs inside the same binary and always reports the
same protocol, so host runs cannot mask a mismatch.

**Why fail closed.** A mismatch means the two ends disagree about what the wire means, and the caller
runs as root: guessing across an incompatible change could write the wrong sysfs value, replay a
profile the module no longer understands, or misread a safety state. Exact equality is the only check
that can be verified without knowing which fields changed, and it turns a silent misinterpretation
into a visible, actionable error. There is deliberately no compatibility shim, no automatic downgrade
and no best-effort mode: either both ends speak protocol N, or the client refuses to act.

### Bumping `protocol` (checklist)

Bump `protocol` only when an existing field, item or verb changes meaning or is removed — never for an
addition (see above). One bump must update every copy of the constant in the same change:

1. `core/sysflow-core/src/envelope.rs` — `pub const PROTOCOL_VERSION` (runtime truth, also the
   envelope `v`).
2. `core/sysflow-types/src/main.rs` — the generator's Kotlin and TypeScript output literals. They are
   deliberately not derived from `envelope.rs` (`sysflow-types` has no core dependency), so a bump
   that only edits the constant would leave `Protocol.kt` stale.
3. `module/webroot/app.js` — the rescue console's own copy of the constant.
4. Run `tools/gen-types.sh` and commit the regenerated `app/.../Protocol.kt` (CI diffs it).
5. `docs/protocol.md` — every `{"v":N}` envelope and `"protocol":N` example in this file.
6. Release the module and the APK together, and say so in both release notes: the other side must be
   updated too, because a mismatch is a hard error rather than a warning.

`tools/check-protocol.sh` fails when these copies disagree, so a half-finished bump cannot merge
unnoticed; it only reads a few files (no build), so CI can run it next to `tools/check-version.sh`.

## 6. Environment overrides (tests and host runs)

| variable | default | purpose |
|---|---|---|
| `SYSFLOW_DATA_DIR` | `/data/adb/sysflow` | config, log, history, `state/cpu.json` |
| `SYSFLOW_MODULE_DIR` | `/data/adb/modules/sysflow` | rescue marker lookup |
| `SYSFLOW_STORAGE_DATA_PATH` | `/data` | mount path the storage module reports on (host tests use a temp dir) |
| `SYSFLOW_SYSFS_ROOT` | `/` | fake sysfs/procfs tree |
| `SYSFLOW_MOCK` | unset | `1` registers the mock module |
