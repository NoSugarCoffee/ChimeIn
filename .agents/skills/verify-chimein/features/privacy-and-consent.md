# Privacy and cloud consent

Privacy gives the user explicit, fail-closed control over whether utterance text may leave the Mac for a configured BYOK destination, displays live Microphone and Accessibility permission status, and provides immediate memory purge for temporary drafts.

## Sub-features

- `privacy-audio-local-banner` states that audio capture and ASR always remain local on the Mac.
- `privacy-consent-fail-closed` keeps all three per-feature cloud consent controls (`Smart Organization`, `English Proofreading`, `Translate on request`) off by default and disables the switches when no remote BYOK connection is active.
- `privacy-consent-grant-revoke` allows toggling per-feature consent for an active remote BYOK connection, binds the grant to its exact destination fingerprint, and clears all grants via `Revoke All`.
- `privacy-permissions-recheck` refreshes both system permissions and shows the latest check even when neither value changes.
- `privacy-clear-drafts` purges in-memory failed/recent recovery slots immediately via `Clear Drafts`.

## How to get to it (user POV)

- Choose `Privacy` in the left navigation rail.
- Choose `Privacy and Cloud Consent` in the footer of any other tab.

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh doctor "$RUN_DIR"` reports `DOCTOR OK`.

- **Navigate via footer link and left rail.** From the `Dictation` tab, click `AXButton (Privacy and Cloud Consent)` by its fresh `element_token`. The Privacy view renders `"Audio stays on this Mac"`, `"Cloud text consent · Off by default"`, `"Microphone Access"`, `"Accessibility Access"`, `AXButton (Revoke All)`, `AXButton (Recheck Permissions)`, and `AXButton (Clear Drafts)`. Capture `$RUN_DIR/artifacts/privacy-and-consent/privacy-view.png`.
- **Verify fail-closed baseline.** With no active cloud connection, all three `AXCheckBox` switches are disabled with value 0. Verify the reason and no consent flags in `"$RUN_DIR/data/preferences.json"`.
- **Check unchanged permissions.** Save the two access rows and a copy of `$RUN_DIR/data/preferences.json`. Run `cua-driver call click "{\"pid\":$PID,\"window_id\":$WID,\"session\":\"$SESSION\",\"element_token\":\"$TOKEN\"}"` with the fresh `AXButton (Recheck Permissions)` token. Within six seconds, read `get_window_state` again. With both rows still `Granted`, expect `Just checked · Both permissions granted`. With missing access, expect guidance for System Settings, first dictation or an administrator. Unknown access must show `Check incomplete` and a retry hint. No prompt, Settings window, recording or preference change is expected.
- **Repeat and expire.** Click again with a fresh token before the notice clears. Expect `(2)` and the latest result. Six seconds after the last press only the notice clears. Both rows remain. Save AX text and window captures for `initial`, `result`, `repeat`, and `expired` under `$RUN_DIR/artifacts/privacy-and-consent/` using `verify-chimein.sh capture "$RUN_DIR" "$WID" "$OUT"`. Compare the preferences with the saved copy. In a dedicated interactive session, Tab to `Recheck Permissions` and press Space to verify the same response. Repeat in `CHIMEIN_LANG=zh-Hans` with `重新检查权限` and expect `刚刚检查` for known results.
- **Check a changed grant.** When a tester has independently changed a grant, press `Recheck Permissions` and compare both rows and the notice against the new state. Save before and after AX text and screenshots. Never reset TCC for this recipe. If real transitions are unavailable, report them as skipped and run `(cd apps/macos && source ./toolchain.sh && cargo test --locked --release --bin chimein permissions::tests)` for simulated grants, denials, failures and repeat checks.
- **Verify Clear Drafts.** First establish both populated slots and a visible original in the Dual fixture (U212). Click `AXButton (Clear Drafts)`. The app stays responsive, no error appears in `chimein.log`, and returning to `Dictation` shows empty recovery slots.
- **Verify Revoke All with an active remote BYOK connection.** With the offline Remote fixture on `Writing` and all grants revoked, returning to `Privacy` displays the active destination URL/model and enabled switches with AX value 0. In three independent runs click each feature from all-off. Check the other two remain off. Clicking the selected feature changes its AX value to 1 and writes the destination fingerprint into `"$RUN_DIR/data/preferences.json"`; clicking `AXButton (Revoke All)` resets all three to value 0 and clears `privacy_consent` on disk.

- **Drive all case IDs.** Run `python3 "$VERIFY/scripts/cases.py" privacy-and-consent` or select any ID above in the [case matrix](../cases.csv). Follow [fixture setup, evidence and teardown](../RUNBOOK.md) for **every** row of this feature, including failure paths.

## Gotchas

- `Open Settings` and `Open Accessibility` launch macOS System Settings; avoid clicking them during unattended verification unless you intend to close System Settings afterward.
- Local loopback connections (`Local Ollama` on `127.0.0.1` / `localhost`) show a loopback explanation and disabled consent switches because loopback traffic never leaves the device.
- Re-signing `ChimeIn.app` with an ad-hoc identity (`-`) may invalidate a prior macOS Accessibility TCC grant until re-toggled in System Settings; `Accessibility Access` honestly reflects `AXIsProcessTrusted()`.
