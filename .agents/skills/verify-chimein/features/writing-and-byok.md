# Writing tools and BYOK connections

Writing tools let a user toggle Smart Organization, English Grammar Proofreading, and Explicit Translation (with target language cycling), and manage BYOK (OpenAI-Compatible / Anthropic) or local Ollama LLM connections backed by macOS Keychain while keeping cloud transmission fail-closed.

## Sub-features

- `writing-toggles` turns Smart Organization, English Grammar Proofreading, and Explicit Translation on/off and persists them to `preferences.json`.
- `writing-translate-target` cycles the translation target (`English` -> `Simplified Chinese` -> `Japanese` -> `English`).
- `writing-add-connection` opens the native AppKit Connection Editor modal, stores an API key in macOS Keychain (never in `connections.json`), and saves the connection profile.
- `writing-select-test-delete` selects a connection as active, tests reachability with a fixed sample without granting cloud consent, and deletes both the connection and its Keychain entry.
- `writing-local-fallback` runs Smart Organization offline via local rules when no cloud connection is authorized.

## How to get to it (user POV)

- Choose `Writing` in the top navigation bar.
- Choose the `Text (LLM)` routing card on the `Dictation` tab (navigates directly to `Writing`).

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh doctor "$RUN_DIR"` reports `DOCTOR OK`.
- The disposable `CHIMEIN_DATA_DIR` starts with no saved connections.

- **Navigate to Writing tab.** Click `AXButton (Writing)` by its fresh `element_token`. `AXStaticText` shows `"Writing Tools (Text-only editing — never executes agent actions)"`, `"Connections (BYOK / Local LLM)"`, and `AXButton (+ Add Connection)`. Capture `$RUN_DIR/artifacts/writing-and-byok/writing-initial.png`.
- **Toggle Writing switches & cycle target.** Click the Smart Organization `AXButton (Off)` toggle and the translation target pill `AXButton (English)`. The Smart Organization button flips to `On` and the target pill cycles to `Simplified Chinese`. Read `"$RUN_DIR/data/preferences.json"` and confirm `"smart_organization": true` and `"translation_target": "Simplified Chinese"`.
- **Add a local loopback connection via modal.** Click `AXButton (+ Add Connection)`. Run `cua-driver call list_windows "{\"pid\":$PID,\"session\":\"$SESSION\"}"` to find the native AppKit modal window (`NSAlert`), fill Name / Base URL / Model if needed (or accept defaults / set a loopback mock endpoint), and click `AXButton (Save)` (or `AXButton (Cancel)` to verify cancel leaves `connections.json` untouched).
- **Verify zero secret leakage on disk.** Read `"$RUN_DIR/data/connections.json"`. The saved connection profile contains `id`, `name`, `kind`, `base_url`, and `model`, and MUST NOT contain any API key field or secret value; meanwhile `"$RUN_DIR/data/preferences.json"` keeps all `privacy_consent` flags `false`.
- **Select, test, and delete connection.** The first added connection is automatically selected (`AXButton (Selected)`). Clicking `AXButton (Selected)` deselects it (`AXButton (Use)`); clicking `AXButton (Use)` selects it again (`AXButton (Selected)`). Click `AXButton (Test)` -> status text reports reachability or error without altering cloud consent. Click `AXButton (Delete)` -> connection card disappears and `"$RUN_DIR/data/connections.json"` has `"connections": []`.
- **Proof.** Save AX snapshots and `$RUN_DIR/artifacts/writing-and-byok/writing-toggled.png` plus the read-only copy of `preferences.json` and `connections.json`.

## Gotchas

- `+ Add Connection` opens a native AppKit `NSAlert` modal running `alert.runModal()`, which blocks the main window until `Save` or `Cancel` is clicked; always query `list_windows` for the modal window ID and dismiss it cleanly before returning to main-window clicks.
- Clicking `Test` on a remote URL requires live network access and a valid key; for deterministic offline verification, point a local loopback mock HTTP server (or `Local Ollama` at `http://127.0.0.1:<port>`) or verify the mock-server integration test `llm::tests::m118_consent_gating_with_real_mock_http_server`.
- Always delete any verification connection created with a dummy Keychain key during the test so no stray `com.chimein.macos.byok` Keychain item outlives the run.
