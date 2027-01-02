# Permissions, privacy and cloud consent

System permissions live inside **Dictation → Permissions & Other Apps** (folded when both Microphone and Accessibility are Granted, auto-expanded when missing or opened via `--show-permissions` / `SHOW_PERMISSIONS`), while fail-closed per-feature cloud consent confirmation, active-grants summary, and one-click `Revoke All Cloud Access` live inside **Text Processing**.

## Sub-features

- `privacy-audio-local-banner` states that audio capture, ASR, and personal dictionary always remain local on the Mac.
- `privacy-consent-fail-closed` keeps all cloud-capable features off by default in `Text Processing`, requires explicit single-switch per-feature confirmation bound to the active destination's fingerprint (`kind|normalized_base_url|model`), and hides `Revoke All Cloud Access` when zero cloud features are authorized.
- `privacy-consent-grant-revoke` commits new grants atomically to disk before publishing them, blocks in-memory sending immediately on revocation (persisting a fail-closed marker if disk writes fail), revokes all grants on destination change or via `Revoke All Cloud Access`, and propagates real Keychain delete errors.
- `privacy-permissions-recheck` refreshes both system permissions in `Dictation → Permissions & Other Apps` with unified `Granted` / `已授权` labels and `Open System Settings` links.
- `privacy-clear-drafts` checks automatic clearing of both in-memory recovery slots on lock.

## How to get to it (user POV)

- Open `Dictation` in the left navigation rail and expand `Permissions & Other Apps` (or launch with `--show-permissions` / send `SHOW_PERMISSIONS`) for Microphone and Accessibility status, `Open System Settings`, `Add ChimeIn…`, local-audio badge, and `Recheck`.
- Open `Text Processing` in the left navigation rail to inspect `Features Allowed to Send Text`, confirm per-feature cloud sharing, or click `Revoke All Cloud Access`.

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh doctor "$RUN_DIR"` reports `DOCTOR OK`.

- **Inspect Permissions & Other Apps in Dictation.** On `Dictation`, verify `Permissions & Other Apps` folds to `Granted` when both permissions are granted (click `AXButton (Show)` to expand) and auto-expands when either is missing or when launched with `--show-permissions`. Verify unified `Granted` / `已授权` labels, `AXButton (Open System Settings (Microphone))`, `AXButton (Open System Settings (Accessibility))`, `AXButton (Add ChimeIn…)`, `Audio stays on this Mac`, and `AXButton (Recheck)`. Capture `$RUN_DIR/artifacts/privacy-and-consent/permissions-view.png`.
- **Check unchanged permissions and recheck.** Click `AXButton (Recheck)`. Within six seconds, expect `Just checked · Both permissions granted` (or missing-permission guidance). Click again before expiry and expect `(2)`. Repeat in `CHIMEIN_LANG=zh-Hans` with `重新检查` and expect `刚刚检查` and unified `已授权` / `打开系统设置` for both Microphone and Accessibility.
- **Verify fail-closed single-switch confirmation and Revoke All.** Open `Text Processing` with an active remote BYOK connection. Verify zero resident `Allow sending text to cloud` switches exist and all cloud features start off. Click each feature switch independently, confirm via the in-window confirmation card (`Allow and Turn On`), check `Features Allowed to Send Text` and `"$RUN_DIR/data/preferences.json"`, and click `AXButton (Revoke All Cloud Access)` to reset all grants while keeping Local Clean Up Speech intact if it was on.
- **Verify automatic draft clearing.** Establish both populated slots and a visible original in the Dual fixture (U212). Lock and unlock the disposable guest and verify both recovery slots are cleared.

- **Drive all case IDs.** Run `python3 "$VERIFY/scripts/cases.py" privacy-and-consent` or select any ID above in the [case matrix](../cases.csv). Follow [fixture setup, evidence and teardown](../RUNBOOK.md) for **every** row of this feature, including failure paths.

## Gotchas

- `Open System Settings (Microphone)` and `Open System Settings (Accessibility)` launch macOS System Settings; avoid clicking them during unattended verification unless you intend to close System Settings afterward.
- Any HTTP loopback connection (`127.0.0.1` / `localhost` / `[::1]`) is treated as `Local Loopback` without cloud confirmation cards because loopback traffic never leaves the device.
- Re-signing `ChimeIn.app` with an ad-hoc identity (`-`) may invalidate a prior macOS Accessibility TCC grant until re-toggled in System Settings; `Accessibility` honestly reflects `AXIsProcessTrusted()`.
