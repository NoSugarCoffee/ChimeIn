# Text Processing and BYOK connections

Text Processing consolidates **Text Service & Cloud Access** (BYOK connection management, active destination picker, authorized features list, and `Revoke All Cloud Access`), **Auto Polish** (`Clean Up Speech` with Local Rules / Cloud, `Proofread English`), and **Voice Commands** (`Translate on Request` + `Target language`) in one pane with zero cross-tab jumps and single-switch explicit per-feature consent confirmation.

## Sub-features

- `writing-toggles` turns Clean Up Speech, Proofread English, and Translate on Request on/off via single controlled switches (opening an explicit confirmation card for cloud features) and persists them atomically to `preferences.json`.
- `writing-translate-target` selects `English`, `Simplified Chinese` or `Japanese` from `Target language`.
- `writing-add-connection` opens the inline NSH Cloud BYOK editor inside `Text Processing` (with OpenRouter pre-selected, recommended low-latency model chips, free-form keyboard/clipboard input across all four fields, destination-change revocation preview, and no Ollama option), stores an API key in macOS Keychain (never in `connections.json`), and saves the connection profile.
- `writing-select-test-delete` selects a connection as active in `Text Processing`, tests reachability with a fixed sample without altering cloud consent, and deletes both the connection and its Keychain entry (propagating real Keychain delete errors with a retry action).
- `writing-local-fallback` runs Clean Up Speech offline via ChimeIn's native local rules when no cloud connection is authorized, and lets Local Clean Up coexist cleanly with Cloud Proofread English.

## How to get to it (user POV)

- Choose `Text Processing` in the left navigation rail for `Text Service & Cloud Access`, `Add Connection…`, saved connection `Manage…` actions, `Revoke All Cloud Access`, `Auto Polish`, and `Voice Commands`.

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh doctor "$RUN_DIR"` reports `DOCTOR OK`.
- The disposable `CHIMEIN_DATA_DIR` starts with no saved connections.

- **Navigate to Text Processing tab.** Click `AXButton (Text Processing)` by its fresh `element_token`. Check `Text Service & Cloud Access`, `No Text Service Selected`, `AXButton (Add Connection…)`, `Auto Polish`, `Voice Commands`, `AXCheckBox (Clean Up Speech)`, disabled `AXCheckBox (Proofread English)` / `AXCheckBox (Translate on Request)`, zero resident `Allow sending text to cloud` switches, and no `Revoke All Cloud Access` button when zero grants exist. Capture `$RUN_DIR/artifacts/writing-and-byok/writing-initial.png`.
- **Toggle Local Clean Up and choose a target.** Turn on `AXCheckBox (Clean Up Speech)` (enables Local Rules immediately with no cloud dialog) and select `Simplified Chinese` from `AXComboBox (Target language)`. Read `"$RUN_DIR/data/preferences.json"` and confirm `"smart_organization": true` and `"translation_target": "Simplified Chinese"`.
- **Add a connection via the inline Text Processing editor.** Click `AXButton (Add Connection…)` directly inside `Text Processing` (zero tab jumps). Confirm the inline NSH editor shows `OpenRouter` pre-selected (`https://openrouter.ai/api/v1`, `google/gemini-3.8-flash`, recommended low-latency model chips, `sk-or-v1-...` placeholder), presets (`OpenRouter`, `OpenAI`, `DeepSeek`, `Gemini`, `Custom OpenAI-Compatible`), and `Protocol` (`OpenAI-Compatible` / `Anthropic Claude`). Test typing, `Cmd+A`, `Cmd+V`, Backspace, and `Tab` across `Connection name`, `Base URL`, `Model ID`, and masked `API Key`. For local-stub verification, enter A, the exact loopback URL from the [local stub](../RUNBOOK.md), and `cedar-1`, leave the key empty, and click `AXButton (Save)` (or `AXButton (Cancel)` to verify cancel leaves `connections.json` untouched).
- **Verify single-switch confirmation on a remote endpoint.** Save a remote BYOK endpoint (e.g., `https://example.invalid/v1`), then click `AXCheckBox (Translate on Request)`. Confirm the switch stays off while the in-window confirmation card shows API Format, normalized Base URL, Model, Target Language, `翻译一下` / `translate this`, and audio/dictionary-on-Mac guarantee, with `Cancel` and `Allow and Turn On`. Press `Cancel` or `Esc` and verify the switch remains off and `preferences.json` stays unchanged. Click `AXCheckBox (Translate on Request)` again and press `Allow and Turn On`; verify the switch turns on, `Features Allowed to Send Text` lists `Translate on Request`, and `AXButton (Revoke All Cloud Access)` appears.
- **Verify zero secret leakage on disk.** Read `"$RUN_DIR/data/connections.json"`. The saved connection profile contains `id`, `name`, `kind`, `base_url`, and `model`, and MUST NOT contain any API key field or secret value.
- **Select, test, and delete connection.** Open `Manage…` (`AXButton (Manage connection: A)`) and exercise `Stop Using`, `Use`, `Test` (fixed sample; `"Access unchanged"`), and `Delete`. Verify deleting removes the row and revokes dependent cloud consent.
- **Proof.** Save AX snapshots and `$RUN_DIR/artifacts/writing-and-byok/writing-toggled.png` plus the read-only copy of `preferences.json` and `connections.json`.

- **Drive all case IDs.** Run `python3 "$VERIFY/scripts/cases.py" writing-and-byok` or select any ID above in the [case matrix](../cases.csv). Follow [fixture setup, evidence and teardown](../RUNBOOK.md) for **every** row of this feature, including failure paths.

## Gotchas

- `Add Connection…` / `Edit…` lives directly under `Text Processing → Text Service & Cloud Access` and expands inline inside the main window; no separate `NSAlert` window is opened and no cross-tab jump occurs.
- Use only the guest stub for live `Test` calls. The default OpenRouter endpoint is public—replace Base URL with the loopback stub before clicking `Test`, or run `llm::tests::m118_consent_gating_with_real_mock_http_server` and `llm::tests::all_eight_feature_consent_combinations_respect_exact_task_boundaries` for mock integration checks.
- Always delete any verification connection created with a dummy Keychain key during the test so no stray `com.chimein.macos.byok` Keychain item outlives the run.
