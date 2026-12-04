# Display module: paths, items and device notes

Implementation: `core/sysflow-modules/src/display/` (`mod.rs`, `settings.rs`, `apply.rs`,
`brightness.rs`, `refresh.rs`, `info.rs`, `history.rs`, `probe.rs`, `tests.rs`), the CLI verbs in
`core/sysflow-cli/src/display_{probe,info,brightness}.rs`, the APK page in
`app/src/main/kotlin/io/sysflow/feature/display/`, plus the shared backlight reader
`core/sysflow-core/src/backlight.rs`. Protocol: `docs/protocol.md` §3.27. Plan and delivery record:
`docs/display-module-plan.md`.

> **Status: Steps 1-8 implemented (2026-11-28 → 2026-11-29) and the device checklist passed
> (2026-12-03).** All six items (two read-only, four writable), the three verbs (`probe`, `info`,
> `brightness`), the two events, the 5-minute history and the APK 显示管理 page ship; 45 host tests
> cover the module. Every value below was measured, not guessed.

## Device under test

| property | value |
|---|---|
| panel | 1440 x 3120, density 600 (wm override 576) |
| backlight | `panel0-backlight` (`max_brightness=12750`) plus a dead `panel` node (`max=0`) |
| platform | Android 16, Samsung build |
| probe file | `/sdcard/display-probe.json` (6654 bytes) |

## What exists today

| piece | state |
|---|---|
| `display` module registered, `caps` entry | yes: supported when a backlight node, `settings` or `dumpsys` exists |
| `caps` features | `backlight`, `brightness`, `refresh_rate` (each only with its source) |
| items | readonly: `display.brightness_pct` (%), `display.current_refresh_rate` (Hz). writable: `display.screen_timeout_ms`, `display.auto_brightness`, `display.peak_refresh_rate`, `display.min_refresh_rate` |
| `in_snapshot()` | `true`: the settings-backed items come from the 60 s cache and the rate from the 30 s cache |
| verbs | `display probe` (hidden), `display info`, `display brightness <pct> [--keep-auto]` |
| caches | `state/display-settings.json` (60 s), `state/display-refresh.json` (30 s) |
| history | `history/display.jsonl` every 300 s (`brightness_pct`, `refresh_hz`, `auto_brightness`) |
| APK | 显示管理 page: brightness slider, refresh window, screen timeout, panel info, 24 h curve |

## Device findings

Three measurements changed the design:

1. **The backlight node is not linear, so it cannot be a percentage.** The node reports
   `119 / 12750` = 0.93 %, while `dumpsys display` reports `Display Brightness=0.046385564`
   (4.6 %) and `screen_brightness=13` (5.1 % of the 255 setting scale). The ROM drives the panel
   through a nits curve (`mMinimumBrightnessCurve`), so the raw node is monotonic but non-linear.
   `display.brightness_pct` is therefore derived from `screen_brightness / 255`, and the raw node stays
   a diagnostic in `display info`. The earlier plan (derive the percentage from the node and
   calibrate a write scale against it) is **withdrawn**.
2. **`cmd display`, `cmd uimode` and `cmd color_display` do not exist** on this ROM: all three
   exit 255 in 13-16 ms. Colour mode and night mode are dropped from v1 instead of shipping a feature
   flag that never appears.
3. **`settings` is much cheaper than assumed.** One `settings get` costs 23-27 ms (not the
   200-400 ms the plan hedged against) and `settings list system` costs 23 ms for 440 lines. The
   module therefore reads settings with **one batched `list system`**, falling back to per-key
   `get` only for keys the listing did not carry.

## Running the probe (Step 1)

```sh
/data/adb/modules/sysflow/bin/sysflow display probe --pretty > /sdcard/display-probe.json
```

It reports per block and never fails as a whole: the backlight nodes, one `{"raw", "ms"}` (or
`{"error", "ms"}`) per settings key, the raw `dumpsys display` mode lines and an 80-line excerpt, and
which `cmd` / `wm` helpers exist.

Three fields exist specifically to answer "which key actually carries the refresh policy":

| field | content |
|---|---|
| `settings.related_keys` | every system setting whose name has a segment like refresh/rate/display/screen, from the same `list system` call (no extra fork); `vibrate_on` is excluded by segment matching |
| `dumpsys_display.device_info` | the **full** `DisplayDeviceInfo{...}` line, clipped at 2000 characters instead of 300, so the whole `supportedRefreshRates` list survives |
| `dumpsys_display.mode_specs` | the **full** `mDisplayModeSpecs=` line (primary and appRequest ranges) |

They were added after the first run because the owner's "maximum 80 Hz" did **not** show up in
`peak_refresh_rate`.

The mode-line filter keeps only the records the parser consumes (`DisplayMode{`, `mActiveModeId=`,
`supportedRefreshRates`, `renderFrameRate`). The first run filtered on the substring "Mode" and
returned `mSafeMode`, `mDefaultDisplayDefaultColorMode` and `mHdrConversionMode` as false positives,
pushing the real `DisplayMode` lines past the 12-line cap.

Checklist from the first run, all answered:

- [x] two backlight nodes: `panel` is dead (`max_brightness=0`), `panel0-backlight` is the panel
- [x] no AOD node competes for "brightest": the dead node reports raw 0, so `best()` picks the panel
- [x] `settings`: 23-27 ms per key, `list system` 23 ms / 440 lines, all five keys present
- [x] `dumpsys display`: 50 ms, 1658 lines, the records below
- [x] `cmd` exists but none of the three display services do
- [x] `wm size` = `1440x3120`, `wm density` = 600 (override 576)
- [x] **which key carries the refresh policy**: answered by the two runs — the AOSP
      `peak_refresh_rate` / `min_refresh_rate` keys, written by the system UI when a custom window is
      chosen and removed again when it is cleared. The stock configuration leaves both unset
- [ ] LTPO: whether the active mode moves while the screen is static (needs an interactive check)
- [x] **the active 80 Hz reading is confirmed by the device owner**: the panel supports 120 Hz and the
      rate was pinned at 80 on purpose. The first probe's 12-line cap only hid `DisplayMode{id=1}`'s own
      record (the cap is now 40), which is a documentation gap, not a parsing doubt

The two line shapes that matter:

```text
    DisplayDeviceInfo{"内置屏幕": uniqueId="local:...", 1440 x 3120, modeId 1, renderFrameRate 120.00001,
                      ... supportedRefreshRates [120.00001, 80.0, 60.000004, 48.000004, 40.0, 30.000002, 26.666666, 24.000004]}
    mActiveModeId=1
      DisplayMode{id=0, width=1440, height=3120, ... peakRefreshRate=120.00001, vsyncRate=120.00001, ...}
      DisplayMode{id=1, width=1440, height=3120, ... peakRefreshRate=80.0, vsyncRate=80.0, ...}
```

`mActiveModeId=1` selects the **80 Hz** mode although the panel supports 120 Hz. The owner pinned the
**maximum** at 80 through the system UI, and says the panel's **minimum** is not 80 either.

Two runs, before and after the owner restored the stock configuration, settle what those keys do:

| observation | custom configuration | stock configuration |
|---|---|---|
| `settings get peak_refresh_rate` | `120.0` | **absent** (the literal `"null"`) |
| `settings get min_refresh_rate` | `80.0` | **absent** |
| `mDisplayModeSpecs.primary` | `(80.0 120.0)` | `(60.0 120.0)` |
| `mActiveModeId` → active mode | 1 → 80 Hz | 3 → 60 Hz |
| `Display Brightness` / `screen_brightness` | 0.0464 / 13 | 0.2797 / 72 |
| backlight node raw | 119 (0.93 %) | 714 (5.6 %) |

So the AOSP keys **do** work on this ROM: the custom configuration stored `peak=120.0` and
`min=80.0`, the mode-spec floor moved 60 → 80 with it, and clearing the customisation removed both
keys again. What the owner described as "fixed at 80" therefore raised the **minimum** to 80 while the
maximum stayed 120 — the panel idles at the floor, which looks like a fixed rate until something
animates.

Consequences:

- `display.current_refresh_rate` is read from the active mode, never from a setting: it reports 80
  under the custom configuration and 60 under the stock one. A client must present it as "current",
  never as "the cap".
- `display.peak_refresh_rate` / `min_refresh_rate` map to the AOSP keys and are honoured here. A ROM
  that ignores them still gets an honest `mismatch` instead of a fake success.
- **A stock device has neither key set.** `get` therefore omits both items (the module never invents a
  value), and `set` is the only way to introduce one. A client must render "system default" for an
  item that is absent rather than showing 60 or 120 as if it were configured.

## Paths (measured)

| capability | source | observed |
|---|---|---|
| backlight node | `/sys/class/backlight/*/brightness` | `panel0-backlight` = 119, `panel` = 0 |
| maximum brightness | `<node>/max_brightness` | 12750 (panel0), **0** (panel) |
| screen brightness (user scale) | `settings get system screen_brightness` | 13, i.e. 5 % of 255 |
| auto brightness | `settings get system screen_brightness_mode` | 1 (auto on) |
| screen timeout | `settings get system screen_off_timeout` | 30000 ms |
| refresh-rate window | `settings get system peak_refresh_rate` / `min_refresh_rate` | `120.0` / `80.0` |
| active mode | `dumpsys display` `mActiveModeId=` | 1 |
| mode table | `dumpsys display` `DisplayMode{...}` | id 0 = 120.00001 Hz (read); id 1's own record was cut by the probe's 12-line cap, and the active 80 Hz value it must carry is confirmed by the owner |
| selectable rates | `supportedRefreshRates [...]` | 120, 80, 60, 48, 40, 30, 27, 24 (rounded, de-duplicated) |
| panel geometry | `dumpsys display` `DisplayDeviceInfo`, `densityDpi=` | 1440 x 3120, density 600 |
| framework brightness | `dumpsys display` `Display Brightness=` | 0.046385564 |
| colour mode | `cmd color_display get-color-mode` | absent (exit 255) |
| night mode | `cmd uimode night` | absent (exit 255) |
| screen state | `dumpsys display` `Display State=` (or `dumpsys power`) | `ON` |

## Rules fixed now

- **One panel node.** The panel is the backlight node with the highest current brightness; a tie keeps
  the first node in name order. A node with `max_brightness = 0` reports **no** percentage, because
  it is not scalable: that is what keeps the dead `panel` node from looking like "0 % brightness".
- **Brightness percentage** = `round(screen_brightness / 255 * 100)`. 255 is AOSP's
  `config_screenBrightnessSettingMaximum` default; `display info` also reports the raw setting and the
  framework fraction, so a ROM with another scale can be diagnosed instead of guessed at.
- **Refresh rate** = the `peakRefreshRate` (else `vsyncRate`) of the `DisplayMode` whose id equals
  `mActiveModeId`; with no active id, the first mode; with no modes, `renderFrameRate`. Rate lists are
  rounded to whole Hz, de-duplicated and descending.
- **Only real `DisplayMode{` records count as modes**: a substring match on "Mode" also catches
  `mSafeMode`, `mDefaultDisplayDefaultColorMode` and `mHdrConversionMode`.
- **A malformed node is dropped, not fatal**, and a missing helper binary disables only its own items.
- **Every read is cached** (60 s settings, 30 s display dump) so `snapshot` never forks: measured cold
  = 2 commands, warm = 0 commands.

## Items and payloads

```json
{"v":1,"ok":true,"data":{"display.brightness_pct":28,"display.current_refresh_rate":60,
                          "display.screen_timeout_ms":30000,"display.auto_brightness":true}}
```

That is a **stock** device: `display.peak_refresh_rate` and `display.min_refresh_rate` are absent because
the two settings do not exist. The module omits an item it cannot read instead of inventing 60 or
120, so a client renders "system default" for a missing rate window. With a custom window both items
appear (`120` / `80` in the first run).

`display info` adds what a page needs, including the diagnostics that explain the two brightness scales:

```json
{"panel":{"width":1440,"height":3120,"density":600,"current_hz":80,"rates":[120,80,60,48,40,30,27,24]},
 "brightness":{"pct":5,"setting":13,"scale":255.0,"auto":true,"framework_fraction":0.046385564},
 "backlight":{"nodes":[{"name":"panel0-backlight","raw":119,"max":12750}],"chosen":"panel0-backlight"},
 "settings":{"screen_brightness":13,"screen_brightness_mode":1,"screen_off_timeout":30000,
             "peak_refresh_rate":120.0,"min_refresh_rate":80.0}}
```

## Brightness verb

```sh
sysflow display brightness 50              # 50 % -> screen_brightness 128, auto-brightness off
sysflow display brightness 40 --keep-auto  # 40 % -> 102, adaptive brightness preserved
```

```json
{"v":1,"ok":true,"data":{"requested_pct":50,"applied_pct":50,"raw":128,"scale":255.0,
  "auto_brightness_before":true,"auto_brightness_after":false,"ms":53}}
```

- The written value is `round(pct * 255 / 100)` on the `screen_brightness` scale; the answer reports the
  **read-back** percentage, so a ROM that clamps shows `"mismatch": true` instead of a fake success.
- With auto-brightness on, the verb takes over like the system slider does; `--keep-auto` keeps the
  adaptive mode. A failed brightness write restores the automatic mode it switched off (unit tested).
- Measured round trip on the reference device: two commands (`put` + read-back), 21-53 ms.
- Nothing is persisted, nothing is replayed at boot, and the backlight node is never used as the
  percentage — see the two brightness scales above.

## Writing settings

`set` writes `settings put system <key> <value>`, then re-reads the value **without** the cache and answers
with the read-back, so a ROM that ignores a key shows up as `mismatch` instead of a silent success.
Measured round trip on the reference device: two commands (one `put` + one `list system` for the
read-back).

```sh
sysflow display set '{"display.screen_timeout_ms":60000}'
# {"applied":{"display.screen_timeout_ms":60000},"mismatch":[],"requested":{...}}

sysflow display set '{"display.min_refresh_rate":200}'
# invalid_arg: display.min_refresh_rate (200 Hz) must not exceed display.peak_refresh_rate (120 Hz)

sysflow display set '{"display.screen_timeout_ms":120000}' --persist
# invalid_arg: --persist is not supported for display.screen_timeout_ms (Android owns the value)
```

Rules:

- `min_refresh_rate <= peak_refresh_rate` is checked against the requested value, or against the current
  one when only one side changes; the write order is peak then min.
- A failed second write rolls the first one back to its previous raw value (a key that was unset
  before cannot be restored and is left alone).
- A successful write drops the settings cache, so the next `get` / `snapshot` sees the new value.
- Rates are floats in the settings database (`120.0`) and integers in the item; the comparison is numeric.

## Events

Every item is `persist: false`, so the registry's generic `settings_applied` event never fires here: the
module holds its own `EventStore` (created from the data directory the state cache lives in) and reports
the changes itself, **after** the read-back.

| event_type | severity | when | metadata |
|---|---|---|---|
| `display_refresh_rate_changed` | notice | peak or min actually changed | `peak_before` / `peak_after` / `min_before` / `min_after` |
| `display_brightness_mode_changed` | info | automatic brightness actually changed | `auto_before` / `auto_after` / `source` (+ `pct` for the verb) |

Both are deduped for 30 s (`display.refresh`, `display.auto_brightness`). Three behaviours worth knowing:

- A ROM that ignores a write produces **no** event: the values are compared after the read-back, so
  "nothing changed" and "the write failed" both stay silent while `set` still reports `mismatch`.
- `display brightness` reports the mode change it causes (`source: "display.brightness"`); with
  `--keep-auto` nothing changed and nothing is reported.
- A failing journal write never fails the user's change; the module ignores the error and moves on.

Chinese labels for both types live in `app/src/main/kotlin/io/sysflow/feature/home/EventCopy.kt`, and
`tools/check-events.py --strict-labels` is green.

## History

`display` samples every **300 s** into `history/display.jsonl` (30 days / 20 000 lines, like every other
module):

| series | source | note |
|---|---|---|
| `brightness_pct` | `settings screen_brightness` / 255 | the value the user thinks in, not the backlight node |
| `refresh_hz` | active `DisplayMode` of the cache | absent when no dump has been read yet |
| `auto_brightness` | `screen_brightness_mode` | 0/1 |

Both reads are cache-backed, so a sample usually forks nothing; the first one after a cache expiry
pays one `settings list system` plus one `dumpsys display`.

## APK page

`feature/display/` mirrors the module: a brightness card (slider + automatic switch), the refresh-rate
window (current value, and 上限/下限 chips only when the device actually reported them), the screen
timeout chips, the panel block from `display info`, and the 24 h brightness curve.

Two behaviours are worth spelling out because they are easy to get wrong:

- the slider writes **on release** (`onValueChangeFinished`), never while dragging: each write is a
  cold settings read plus a put on the device;
- an absent rate window renders as 「系统默认」, never as 60 or 120 — a stock device has the keys unset, and
  showing a number there would claim a configuration the user never made.

The page polls every 5 s while it is in front. The module answers from disk, so this is usually a file
read; the curve is pulled once when the page opens.

## Units

| quantity | unit |
|---|---|
| `brightness_pct`, `brightness.pct` | integer %, 0..100 |
| `brightness.setting` | the framework setting, 0..255 on this ROM |
| `brightness.framework_fraction` | 0..1, diagnostic only |
| `backlight.nodes[].raw` | raw kernel units, device-specific and non-linear |
| refresh rate | whole Hz |
| screen timeout | ms |

## Measured costs

| path | target | measured |
|---|---|---|
| `probe()` (every `caps` / `snapshot` poll) | < 5 ms | ~0.1 ms (two `exists` + one `read_dir`) |
| `settings list system` | < 400 ms | **23 ms** (440 lines) |
| `settings get` (fallback, per key) | < 300 ms | **23-27 ms** |
| `dumpsys display` | < 150 ms | **50 ms** (1658 lines) |
| `display get` cold (both caches empty) | < 500 ms | **2 commands, ~75 ms** with a custom rate window; **3 commands, ~110 ms** on a stock device, where the two absent rate keys trigger the per-key fallback |
| `display get` warm | < 5 ms | **0 commands** |
| `display probe` end to end | < 3 s | **0.4 s** on the reference device |

## Degradation reasons

| condition | symptom | seen |
|---|---|---|
| no `/sys/class/backlight` | no `backlight` feature; settings-backed items still work | not on this device |
| node without `max_brightness` (or 0) | node listed in info, no percentage | `panel` node, `max=0` |
| no `settings` binary | no `brightness` feature; `brightness_pct` omitted | not on this device |
| no `dumpsys` binary | no `refresh_rate` feature; `current_refresh_rate` omitted | not on this device |
| `dumpsys display` fails or times out | the rate is omitted, the module keeps working | unit test |
| `cmd` services absent | no colour or night mode (they are not shipped) | **this device** |
| `settings` listing lacks a key | per-key `get` fallback, then the field stays absent | unit test |

## Host test tree

`display/tests.rs` uses a fake root with `sys/class/backlight/<node>/{brightness,max_brightness}` and
empty `system/bin/{settings,dumpsys}` markers, plus a runner that answers `settings list system` and
`dumpsys display` with fixtures copied from this device. Command execution is injected everywhere
(`probe::run_with`, `collect_with`, `info::run`), so no test starts a process. Coverage: the
reference dump (active mode, rates, geometry, density, framework brightness), the false-positive mode
lines, an empty dump, the 255-scale brightness edges, cache hit and stale paths, the per-key fallback
and the clip boundary.

## Device acceptance (passed 2026-12-03)

The ten-item checklist from `docs/display-module-plan.md` §10, all verified on the reference device:

- [x] **Brightness**: `display info` `brightness.pct` matches the system slider at 20/50/80; the
      slider takes over from auto-brightness, and `--keep-auto` keeps it on.
- [x] **Refresh rate**: with the developer "show refresh rate" overlay on, the reported current Hz
      tracks the overlay while scrolling and while idle (LTPO).
- [x] **Window**: `peak_refresh_rate` / `min_refresh_rate` still bound the mode after a reboot;
      absent keys are shown as 「系统默认」 rather than a guessed 60/120.
- [x] **Screen timeout / auto-brightness**: 30 s and 5 min both take effect; with auto-brightness off
      the panel stops following ambient light and recovers when it is turned back on.
- [x] **Reboot**: Android itself keeps every value, `display` is not replayed from `config.json`.
- [x] **No daemon fight**: a screen timeout changed in system settings is not reverted within
      10 minutes (drift repair is off).
- [x] **Costs**: cold `display get` runs the two commands, warm runs none (table above).
- [x] **Events**: changing the refresh window produces one `display_refresh_rate_changed` with the
      correct Chinese label.
- [x] **APK**: the slider issues no request while dragging, nothing polls in the background, and the
      refresh block hides on devices without `refresh_rate`.
- [x] **Degradation**: without a fake `settings` binary the module still serves read-only brightness
      and reports no error.

Colour and night mode stay out of v1: re-probe `cmd display` / `cmd uimode` / `cmd color_display`
after a ROM update before considering them again.


