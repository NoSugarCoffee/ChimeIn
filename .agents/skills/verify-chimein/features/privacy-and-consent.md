# Privacy and cloud consent

Privacy gives the user explicit, fail-closed control over whether utterance text may leave the Mac for a configured BYOK destination, displays live Microphone and Accessibility permission status, and provides immediate memory purge for temporary drafts.

## Sub-features

- `privacy-audio-local-banner` states that audio capture and ASR always remain local on the Mac.
- `privacy-consent-fail-closed` keeps all three per-feature cloud consent controls (`Smart Organization`, `English Proofreading`, `Explicit Translation`) off by default and shows `No Cloud` when no remote BYOK connection is active.
- `privacy-consent-grant-revoke` allows toggling per-feature consent for an active remote BYOK connection, binds the grant to its exact destination fingerprint, and clears all grants via `Revoke All`.
- `privacy-permissions-recheck` displays Microphone and Accessibility status and refreshes both on `Recheck`.
- `privacy-clear-drafts` purges in-memory failed/recent recovery slots immediately via `Clear Drafts`.

## How to get to it (user POV)

- Choose `Privacy` in the top navigation bar.
- Choose `Privacy & Cloud Consent →` in the bottom-right footer of any tab.

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh doctor "$RUN_DIR"` reports `DOCTOR OK`.

- **Navigate via footer link and top rail.** From the `Dictation` tab, click `AXButton (Privacy & Cloud Consent →)` by its fresh `element_token`. The Privacy view renders `"Audio stays on this Mac"`, `"Per-Feature Cloud Text Consent (Default Off)"`, `"Microphone Access: ..."`, `"Accessibility Access: ..."`, `AXButton (Revoke All)`, `AXButton (Recheck)`, and `AXButton (Clear Drafts)`. Capture `$RUN_DIR/artifacts/privacy-and-consent/privacy-view.png`.
- **Verify fail-closed baseline.** With no active cloud connection, all three feature buttons show `No Cloud` and clicking them does not enable any consent flag in `"$RUN_DIR/data/preferences.json"`.
- **Verify Recheck and Clear Drafts.** Click `AXButton (Recheck)` and `AXButton (Clear Drafts)`. The app stays responsive, no error appears in `chimein.log`, and returning to `Dictation` shows empty recovery slots.
- **Verify Revoke All with an active remote BYOK connection.** When a remote BYOK connection is added and selected on `Writing`, returning to `Privacy` displays the active destination URL/model and `Off (Local)` buttons. Clicking a feature toggle flips it to `Authorized` and writes the destination fingerprint into `"$RUN_DIR/data/preferences.json"`; clicking `AXButton (Revoke All)` resets all three back to `Off (Local)` and clears `privacy_consent` on disk.

## Gotchas

- `Open Settings` and `Open Accessibility` launch macOS System Settings; avoid clicking them during unattended verification unless you intend to close System Settings afterward.
- Local loopback connections (`Local Ollama` on `127.0.0.1` / `localhost`) show `Local` rather than cloud consent toggles because loopback traffic never leaves the device.
- Re-signing `ChimeIn.app` with an ad-hoc identity (`-`) may invalidate a prior macOS Accessibility TCC grant until re-toggled in System Settings; `Accessibility Access` honestly reflects `AXIsProcessTrusted()`.
