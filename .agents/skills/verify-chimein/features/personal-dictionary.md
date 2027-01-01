# Personal dictionary

Personal dictionary lets a user add preferred spellings (names, product terms, acronyms) with optional aliases so dictation output normalizes casing and replaces misheard aliases strictly on word boundaries without corrupting unrelated longer words.

## Sub-features

- `dict-empty-state` shows guidance when no dictionary entries exist.
- `dict-add-modal` opens the native AppKit Dictionary Editor modal (`+ Add Term`), validates input, and adds an entry with aliases.
- `dict-persist` saves entries atomically to `dictionary.json` inside `CHIMEIN_DATA_DIR`.
- `dict-remove` deletes an entry from the UI and removes it from `dictionary.json`.
- `dict-apply-live` normalizes added terms during the Milestone 1.1 dictation text pipeline (and exposes the reversible original transcript).

## How to get to it (user POV)

- Choose `Dictionary` in the left navigation rail.
- Choose `+ Add Term` to open the native entry modal, fill `Preferred` and optional comma-separated `Aliases`, and choose `Add`.
- Choose `Remove` on an existing entry row to delete it.

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh doctor "$RUN_DIR"` reports `DOCTOR OK`.
- The disposable `CHIMEIN_DATA_DIR` starts with no `dictionary.json`.

- **Navigate to Dictionary tab.** Click `AXButton (Dictionary)` by its fresh `element_token`. `AXStaticText` shows `"Personal Dictionary (Word-Boundary Safe)"`, `AXButton (+ Add Term)`, and empty-state guidance. Capture `$RUN_DIR/artifacts/personal-dictionary/dict-empty.png`.
- **Open modal and add a term.** Click `AXButton (+ Add Term)`. Locate the native AppKit alert window via `cua-driver call list_windows "{\"pid\":$PID,\"session\":\"$SESSION\"}"`, read its fields via `get_window_state`, type `"Lisa"` into the first `AXTextField` (`Preferred`) and `"利斯"` into the second `AXTextField` (`Aliases`), then click `AXButton (Add)`.
- **Verify UI and disk persistence.** Re-read the main window via `get_window_state`. `"Lisa"` and `"Aliases:  利斯"` (with `AXButton (Remove)`) appear in the list. Capture `$RUN_DIR/artifacts/personal-dictionary/dict-added.png`. Read `"$RUN_DIR/data/dictionary.json"` and confirm the JSON entry has `"preferred": "Lisa"` and `"aliases": ["利斯"]`.
- **Remove entry and confirm persistence.** Click `AXButton (Remove)` on the `Lisa` row. The empty-state text returns, and `"$RUN_DIR/data/dictionary.json"` has `"entries": []`. Capture `$RUN_DIR/artifacts/personal-dictionary/dict-removed.png`.

- **Drive all case IDs.** Run `python3 "$VERIFY/scripts/cases.py" personal-dictionary` or select any ID above in the [case matrix](../cases.csv). Follow [fixture setup, evidence and teardown](../RUNBOOK.md) for **every** row of this feature, including failure paths.

## Gotchas

- The `+ Add Term` dialog is a modal `NSAlert`; always dismiss it (`Add` or `Cancel`) before sending actions to the main window.
- Entering an alias that collides with another entry's preferred spelling or alias displays an inline error notice in red instead of overwriting the existing entry.
- `cua-driver` `type_text` on an `AXTextField` inside an `NSAlert` may require clicking or focusing the target `AXTextField` first so text goes into the intended field (`Preferred` vs `Aliases`).
