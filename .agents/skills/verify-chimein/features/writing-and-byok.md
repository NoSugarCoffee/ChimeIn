# Smart Organization and BYOK connections

Smart Organization leads with a compact **Text Engine** card and pairs each feature toggle (Smart Organization, English Proofreading keeping Chinese verbatim, and Translate on request with indented Target language) directly with its indented runtime status or inline per-feature cloud consent. Cloud BYOK connections (OpenRouter first-class preset, OpenAI, DeepSeek, Gemini, Custom OpenAI-Compatible, and Anthropic) live in **Models → Text Models · Cloud BYOK**, edited inline in NSH and backed by macOS Keychain while keeping cloud transmission fail-closed.

## Sub-features

- `writing-toggles` turns Smart Organization, English Proofreading, and Translate on request on/off and persists them to `preferences.json`.
- `writing-translate-target` selects `English`, `Simplified Chinese` or `Japanese` from `Target language`.
- `writing-add-connection` opens the inline NSH Cloud BYOK editor inside `Models` (with OpenRouter pre-selected, recommended low-latency model chips, free-form keyboard/clipboard input across all four fields, and no Ollama option), stores an API key in macOS Keychain (never in `connections.json`), and saves the connection profile.
- `writing-select-test-delete` selects a connection as active in `Models`, tests reachability with a fixed sample without granting cloud consent, and deletes both the connection and its Keychain entry.
- `writing-local-fallback` runs Smart Organization offline via ChimeIn's native local rules when no cloud connection is authorized.

## How to get to it (user POV)

- Choose `Smart Organization` in the left navigation rail for the `Text Engine` summary, feature toggles, and inline per-feature cloud text consent.
- Choose `Add Text Model →` / `Switch Model →` / `Configure` (or `Models` in the left navigation rail) to add, select, edit, test, or delete cloud BYOK connections under `Text Models · Cloud BYOK`.

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh doctor "$RUN_DIR"` reports `DOCTOR OK`.
- The disposable `CHIMEIN_DATA_DIR` starts with no saved connections.

- **Navigate to Smart Organization tab.** Click `AXButton (Smart Organization)` by its fresh `element_token`. Check `Text Engine`, `Local rules only`, `AXButton (Add Text Model →)`, `Formatting & Translation`, `Requires a cloud text model`, inline `Configure` links, and no disabled cloud switches. Capture `$RUN_DIR/artifacts/writing-and-byok/writing-initial.png`.
- **Toggle organization switches and choose a target.** Turn on `AXCheckBox (Smart Organization)` and select `Simplified Chinese` from `AXComboBox (Target language)`. Check switch value 1 and the selected language. Read `"$RUN_DIR/data/preferences.json"` and confirm `"smart_organization": true` and `"translation_target": "Simplified Chinese"`.
- **Add a connection via the inline Models editor.** Click `AXButton (Add Text Model →)` (or `AXButton (Models)` in the rail) and check `Text Models · Cloud BYOK`, `No cloud text models yet`, zero `Ollama` text, and `AXButton (Add Connection)`. Click `AXButton (Add Connection)`. Confirm the inline NSH editor shows `OpenRouter` pre-selected (`https://openrouter.ai/api/v1`, `google/gemini-2.5-flash`, recommended low-latency model chips, `sk-or-v1-...` placeholder), presets (`OpenRouter`, `OpenAI`, `DeepSeek`, `Gemini`, `Custom OpenAI-Compatible`), and `Protocol` (`OpenAI-Compatible` / `Anthropic Claude`). Test typing, `Cmd+A`, `Cmd+V`, Backspace, and `Tab` across `Connection name`, `Base URL`, `Model ID`, and masked `API Key`. For local-stub verification, enter A, the exact loopback URL from the [local stub](../RUNBOOK.md), and `cedar-1`, leave the key empty, and click `AXButton (Save)` (or `AXButton (Cancel)` to verify cancel leaves `connections.json` untouched). Return to `Smart Organization` and verify `Local loopback · Offline` with `Switch Model →` and zero redundant cloud switches.
- **Verify zero secret leakage on disk.** Read `"$RUN_DIR/data/connections.json"`. The saved connection profile contains `id`, `name`, `kind`, `base_url`, and `model`, and MUST NOT contain any API key field or secret value; meanwhile `"$RUN_DIR/data/preferences.json"` keeps all `privacy_consent` flags `false`.
- **Select, test, and delete connection.** The first added connection shows an `Active` checkmark under `Text Models · Cloud BYOK`. Open `Manage…` (`AXButton (Manage connection: A)`) and choose `Stop Using`, then reopen it and choose `Use`. Verify the checkmark disappears and returns. Reopen the menu for each action. Choose `Test` and require the named success and OK without altering cloud consent. Stop the stub, click Test again and require an error with unchanged consent. Choose `Delete` and verify the row disappears and `"$RUN_DIR/data/connections.json"` has `"connections": []`.
- **Proof.** Save AX snapshots and `$RUN_DIR/artifacts/writing-and-byok/writing-toggled.png` plus the read-only copy of `preferences.json` and `connections.json`.

- **Drive all case IDs.** Run `python3 "$VERIFY/scripts/cases.py" writing-and-byok` or select any ID above in the [case matrix](../cases.csv). Follow [fixture setup, evidence and teardown](../RUNBOOK.md) for **every** row of this feature, including failure paths.

## Gotchas

- `Add Connection` / `Edit…` lives under `Models → Text Models · Cloud BYOK` and expands inline inside the main window; no separate `NSAlert` window is opened.
- Use only the guest stub for live `Test` calls. The default OpenRouter endpoint is public—replace Base URL with the loopback stub before clicking `Test`, or run `llm::tests::m118_consent_gating_with_real_mock_http_server` for mock integration checks.
- Always delete any verification connection created with a dummy Keychain key during the test so no stray `com.chimein.macos.byok` Keychain item outlives the run.
