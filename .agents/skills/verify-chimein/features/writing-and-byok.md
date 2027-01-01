# Smart Organization and BYOK connections

Smart Organization leads with a compact **Text Engine** card and pairs each feature toggle (Smart Organization, English Proofreading keeping Chinese verbatim, and Translate on request with indented Target language) directly with its indented runtime status or inline per-feature cloud consent. BYOK (OpenAI-Compatible / Anthropic) and local Ollama LLM connections live in **Models → Text Models · BYOK / Ollama**, backed by macOS Keychain while keeping cloud transmission fail-closed.

## Sub-features

- `writing-toggles` turns Smart Organization, English Proofreading, and Translate on request on/off and persists them to `preferences.json`.
- `writing-translate-target` selects `English`, `Simplified Chinese` or `Japanese` from `Target language`.
- `writing-add-connection` opens the native AppKit Connection Editor modal from `Models`, stores an API key in macOS Keychain (never in `connections.json`), and saves the connection profile.
- `writing-select-test-delete` selects a connection as active in `Models`, tests reachability with a fixed sample without granting cloud consent, and deletes both the connection and its Keychain entry.
- `writing-local-fallback` runs Smart Organization offline via local rules when no cloud connection is authorized.

## How to get to it (user POV)

- Choose `Smart Organization` in the left navigation rail for the `Text Engine` summary, feature toggles, and inline per-feature cloud text consent.
- Choose `Add Text Model →` / `Switch Model →` / `Configure` (or `Models` in the left navigation rail) to add, select, edit, test, or delete BYOK / Ollama connections under `Text Models · BYOK / Ollama`.

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh doctor "$RUN_DIR"` reports `DOCTOR OK`.
- The disposable `CHIMEIN_DATA_DIR` starts with no saved connections.

- **Navigate to Smart Organization tab.** Click `AXButton (Smart Organization)` by its fresh `element_token`. Check `Text Engine`, `Local rules only`, `AXButton (Add Text Model →)`, `Formatting & Translation`, `Requires a text model`, inline `Configure` links, and no disabled cloud switches. Capture `$RUN_DIR/artifacts/writing-and-byok/writing-initial.png`.
- **Toggle organization switches and choose a target.** Turn on `AXCheckBox (Smart Organization)` and select `Simplified Chinese` from `AXComboBox (Target language)`. Check switch value 1 and the selected language. Read `"$RUN_DIR/data/preferences.json"` and confirm `"smart_organization": true` and `"translation_target": "Simplified Chinese"`.
- **Add a local loopback connection via Models modal.** Click `AXButton (Add Text Model →)` (or `AXButton (Models)` in the rail) and check `Text Models · BYOK / Ollama`, `No text model connections yet`, and `AXButton (Add Connection)`. Click `AXButton (Add Connection)`. Run `cua-driver call list_windows "{\"pid\":$PID,\"session\":\"$SESSION\"}"` to find the native AppKit modal window (`NSAlert`), choose Local Ollama, enter A, the exact loopback URL from the [local stub](../RUNBOOK.md) and cedar-1, leave the key empty, and click `AXButton (Save)` (or `AXButton (Cancel)` to verify cancel leaves `connections.json` untouched). Return to `Smart Organization` and verify `Local model · Offline` with `Switch Model →` and zero redundant cloud switches.
- **Verify zero secret leakage on disk.** Read `"$RUN_DIR/data/connections.json"`. The saved connection profile contains `id`, `name`, `kind`, `base_url`, and `model`, and MUST NOT contain any API key field or secret value; meanwhile `"$RUN_DIR/data/preferences.json"` keeps all `privacy_consent` flags `false`.
- **Select, test, and delete connection.** The first added connection shows an `Active` checkmark under `Text Models · BYOK / Ollama`. Open `Manage…` (`AXButton (Manage connection: A)`) and choose `Stop Using`, then reopen it and choose `Use`. Verify the checkmark disappears and returns. Reopen the menu for each action. Choose `Test` and require the named success and OK without altering cloud consent. Stop the stub, click Test again and require an error with unchanged consent. Choose `Delete` and verify the row disappears and `"$RUN_DIR/data/connections.json"` has `"connections": []`.
- **Proof.** Save AX snapshots and `$RUN_DIR/artifacts/writing-and-byok/writing-toggled.png` plus the read-only copy of `preferences.json` and `connections.json`.

- **Drive all case IDs.** Run `python3 "$VERIFY/scripts/cases.py" writing-and-byok` or select any ID above in the [case matrix](../cases.csv). Follow [fixture setup, evidence and teardown](../RUNBOOK.md) for **every** row of this feature, including failure paths.

## Gotchas

- `Add Connection` lives under `Models → Text Models · BYOK / Ollama` and opens a native AppKit `NSAlert` modal running `alert.runModal()`, which blocks the main window until `Save` or `Cancel` is clicked; always query `list_windows` for the modal window ID and dismiss it cleanly before returning to main-window clicks.
- Use only the guest stub. The default endpoint is public. Change it before saving. Run `llm::tests::m118_consent_gating_with_real_mock_http_server` separately for the mock integration checks.
- Always delete any verification connection created with a dummy Keychain key during the test so no stray `com.chimein.macos.byok` Keychain item outlives the run.
