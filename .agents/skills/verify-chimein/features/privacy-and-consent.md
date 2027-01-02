# Permissions, privacy and cloud consent

Permissions & Privacy displays live Microphone and Accessibility permission status, states ChimeIn's local-first boundary, and offers a read-only cloud authorization overview plus one-click `Revoke All Cloud Authorizations`, while per-feature cloud consent toggles live directly inline in **Smart Organization**.

## Sub-features

- `privacy-audio-local-banner` states that audio capture, ASR, and personal dictionary always remain local on the Mac.
- `privacy-consent-fail-closed` keeps all three inline per-feature cloud consent controls (`Cloud consent: Smart Organization`, `Cloud consent: English Proofreading`, `Cloud consent: Translate on request`) off by default in `Smart Organization` when a remote BYOK connection is active, and hides cloud consent toggles cleanly (showing `Local loopback · Offline` for loopback test/legacy endpoints, or `Local rules only` / `Requires a cloud text model` when unconfigured) when no remote cloud connection is active.
- `privacy-consent-grant-revoke` allows toggling per-feature consent inline in `Smart Organization` for an active remote BYOK connection, binds the grant to its exact destination fingerprint, shows read-only status in `Permissions & Privacy`, and clears all grants via `Revoke All Cloud Authorizations`.
- `privacy-permissions-recheck` refreshes both system permissions and shows the latest check even when neither value changes.
- `privacy-clear-drafts` checks automatic clearing of both in-memory recovery slots on lock.

## How to get to it (user POV)

- Choose `Permissions & Privacy` in the left navigation rail for system permissions, local-first boundary summary, cloud authorization overview, and one-click `Revoke All Cloud Authorizations`.
- Choose `Smart Organization` in the left navigation rail (or click `Open Smart Organization` from `Permissions & Privacy`) to inspect or toggle the three inline per-feature cloud consent switches.

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh doctor "$RUN_DIR"` reports `DOCTOR OK`.

- **Navigate via the left rail.** From the `Voice Input` tab, click `AXButton (Permissions & Privacy)` by its fresh `element_token`. The view renders `"System permissions"` with `AXButton (Recheck Permissions)`, `"Microphone Access"`, `"Accessibility Access"`, `"Local-first boundary"` (`"Audio stays on this Mac"`, `"Your personal dictionary stays local"`), and `"Cloud text authorization overview"` with `AXButton (Open Smart Organization)` and `AXButton (Revoke All Cloud Authorizations)`. Verify there is no `Temporary content` group or `Clear Drafts` button. Capture `$RUN_DIR/artifacts/privacy-and-consent/privacy-view.png`.
- **Verify fail-closed baseline.** Click `AXButton (Open Smart Organization)` (or `AXButton (Smart Organization)` in the rail). With no active cloud connection, no cloud consent switches are shown (`Local rules only` / `Requires a cloud text model` with inline `Configure` links, or `Local loopback · Offline` for loopback test/legacy endpoints) and `"$RUN_DIR/data/preferences.json"` keeps all `privacy_consent` flags `false`.
- **Check unchanged permissions.** In `Permissions & Privacy`, save the two access rows and a copy of `$RUN_DIR/data/preferences.json`. Run `cua-driver call click "{\"pid\":$PID,\"window_id\":$WID,\"session\":\"$SESSION\",\"element_token\":\"$TOKEN\"}"` with the fresh `AXButton (Recheck Permissions)` token. Within six seconds, read `get_window_state` again. With both rows still `Granted`, expect `Just checked · Both permissions granted`. With missing access, expect guidance for System Settings, first dictation or an administrator. Unknown access must show `Check incomplete` and a retry hint. No prompt, Settings window, recording or preference change is expected.
- **Repeat and expire.** Click again with a fresh token before the notice clears. Expect `(2)` and the latest result. Six seconds after the last press only the notice clears. Both rows remain. Save AX text and window captures for `initial`, `result`, `repeat`, and `expired` under `$RUN_DIR/artifacts/privacy-and-consent/` using `verify-chimein.sh capture "$RUN_DIR" "$WID" "$OUT"`. Compare the preferences with the saved copy. In a dedicated interactive session, Tab to `Recheck Permissions` and press Space to verify the same response. Repeat in `CHIMEIN_LANG=zh-Hans` with `重新检查权限` and expect `刚刚检查` for known results.
- **Check a changed grant.** When a tester has independently changed a grant, press `Recheck Permissions` and compare both rows and the notice against the new state. Save before and after AX text and screenshots. Never reset TCC for this recipe. If real transitions are unavailable, report them as skipped and run `(cd apps/macos && source ./toolchain.sh && cargo test --locked --release --bin chimein permissions::tests)` for simulated grants, denials, failures and repeat checks.
- **Verify automatic draft clearing.** First establish both populated slots and a visible original in the Dual fixture (U212). Lock and unlock the disposable guest. The app stays responsive, no error appears in `chimein.log`, and returning to `Voice Input` shows empty recovery slots.
- **Verify inline consent and Revoke All with an active remote BYOK connection.** With the offline Remote fixture configured in `Models` and all grants revoked, opening `Smart Organization` displays the active destination URL/model and enabled `Cloud consent: ...` switches with AX value 0. In three independent runs click each consent switch from all-off. Check the other two remain off. Clicking the selected feature changes its AX value to 1 and writes the destination fingerprint into `"$RUN_DIR/data/preferences.json"`; returning to `Permissions & Privacy` shows the authorized feature in the overview, and clicking `AXButton (Revoke All Cloud Authorizations)` resets all three to value 0 and clears `privacy_consent` on disk.

- **Drive all case IDs.** Run `python3 "$VERIFY/scripts/cases.py" privacy-and-consent` or select any ID above in the [case matrix](../cases.csv). Follow [fixture setup, evidence and teardown](../RUNBOOK.md) for **every** row of this feature, including failure paths.

## Gotchas

- `Open Settings` and `Open Accessibility` launch macOS System Settings; avoid clicking them during unattended verification unless you intend to close System Settings afterward.
- Any HTTP loopback connection (`127.0.0.1` / `localhost` / `[::1]`), regardless of provider kind, shows `Local loopback · Offline` in `Smart Organization` without redundant cloud consent switches because loopback traffic never leaves the device.
- Re-signing `ChimeIn.app` with an ad-hoc identity (`-`) may invalidate a prior macOS Accessibility TCC grant until re-toggled in System Settings; `Accessibility Access` honestly reflects `AXIsProcessTrusted()`.
