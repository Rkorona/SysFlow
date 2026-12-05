# Development plan and progress

Living record of what ships, what is in flight and what comes next. Per-module design, measurements
and acceptance records live in the per-module documents linked below; this file only keeps the
order and the state.

> History: the original 1300-line plan (stages 0–6, protocol rationale, APK/TUI notes) was removed in
> commit `1ac64b2`; its still-relevant decisions were already folded into `docs/protocol.md` and the
> per-module documents. This file was re-created on 2026-12-03 as the short progress record that
> `README.md` links to.

## Current progress

| module | protocol | state | next |
| --- | --- | --- | --- |
| CPU + daemon + events + WebUI | §3.x | ✅ implemented | optional regression items |
| Battery | §3.11 | ✅ implemented | — |
| Wakelock | §3.20 | ✅ implemented (hardening P0–P3 done) | — |
| Memory | §3.24 | ✅ Step 0–8; Step 9 (zRAM resize) parked | — |
| Process | §3.25 | ✅ implemented, device-verified | optional cross-check items |
| Storage | §3.26 | 🚧 Step 0–5 host-complete | `storage probe` on device + acceptance |
| Display / refresh rate | §3.27 | ✅ implemented, **device-accepted 2026-12-03** | — |
| Network | §3.29 | 🚧 P1/P2 (`dns`, `data-saver`, `connections`) + P3 Step 7–9 host-complete | 真机 P3 防火墙验收（§10 #9–17） |
| App manager | §3.28 | 🚧 Step 0–3 (`app probe/list/get/permissions/protect`) host-complete; device `app probe` done 2026-12-05 | Step 4 (`disable/enable/hide/clear-data/uninstall`) |
| Polish / release | — | ⬜ | Tile/presets, i18n, v1.0.0 |

## Delivery order (decided 2026-12-03)

1. **Network — finish P1, then P2.** P1 (telemetry) is shipped and the first device probe ran
   (2026-12-04), so `docs/modules/network.md` now carries measurements; two items still need a
   re-run with Wi-Fi connected. Close those first,
   then P2 in plan order: `network dns` (Step 4 ✅) → `network data-saver` (Step 5 ✅) → `network apps` /
   `network connections` (Step 6). P3 (per-app firewall) is re-evaluated after P2 ships.
2. **App manager** — design is finished (`docs/app-manager-module-plan.md`, §3.28), no code yet.
   Starts only after network P2 so the two verb-heavy modules do not touch the protocol at once.
3. **Polish / release** — Tile, presets, i18n, large-screen, CI, v1.0.0.

Rationale: network is half-shipped and its device matrix is a known gap; leaving it unverified while
starting a 10-person-day module from scratch would stack two open fronts.

## Conventions that still apply

- Protocol ids are frozen before implementation (reserved sections §3.27–§3.29), additive changes
  never bump `protocol` (`docs/protocol.md` §5).
- Declared settings are `persist: true` only when the kernel/OS forgets them across reboot; values
  Android already persists stay verbs or `persist: false` items.
- Every module ships: `probe` (hidden, Step 1), caps features that only appear with a real source,
  read-back + `mismatch` on writes, host fake-root tests with an injected command runner, and a
  device matrix in `docs/modules/<module>.md`.
