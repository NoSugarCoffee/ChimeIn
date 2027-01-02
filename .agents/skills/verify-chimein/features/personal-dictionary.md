# Personal dictionary

Personal dictionary lets a user add preferred spellings (names, product terms, acronyms) with optional aliases so dictation output normalizes casing and replaces misheard aliases strictly on word boundaries without corrupting unrelated longer words. The same Dictionary page also lets the user import a local Rime Pinyin dictionary or restore the bundled Apache-2.0 slim dictionary, and review corrections suggested from local post-dictation edits before they enter the dictionary.

## Sub-features

- `dict-empty-state` shows guidance when no dictionary entries exist.
- `dict-add-modal` opens the native AppKit Dictionary Editor modal (`Add Term`), validates input, and adds an entry with aliases.
- `dict-persist` saves entries atomically to `dictionary.json` inside `CHIMEIN_DATA_DIR`.
- `dict-remove` deletes an entry from the UI and removes it from `dictionary.json`.
- `dict-apply-live` normalizes added terms during the Milestone 1.1 dictation text pipeline (and exposes the reversible original transcript).
- `dict-developer` enables or disables the local pack without mutating personal entries.
- `dict-import` previews a UTF-8 file, skips duplicates, conflicts and invalid rows, then cancels or saves new terms together.
- `dict-rime-status` shows the active Pinyin typing dictionary and keeps `Restore default` disabled while the bundled Apache-2.0 slim dictionary is active.
- `dict-rime-import` validates a local `.dict.yaml`, `.schema.yaml`, or Rime directory, stores it under `CHIMEIN_DATA_DIR/rime/user/`, and reports success or a bilingual failure without replacing the bundled dictionary files.
- `dict-rime-restore` clears a successful user import and returns to the bundled Apache-2.0 slim dictionary.
- `dict-edit-learn-switch` shows `Learn from post-dictation edits` on by default, persists the off state, and keeps older profiles that omit the key enabled.
- `dict-edit-learn-review` shows `Suggested from edits` only when pending pairs exist, and hides that group when the queue is empty.
- `dict-edit-learn-accept` adds a suggested pair to `dictionary.json` and removes it from `edit_suggestions.json`.
- `dict-edit-learn-dismiss` dismisses one pair or clears the queue and suppresses those pairs while they remain in the retained dismissal history of 200 pairs.
- `dict-typing-habit-threshold` counts a non-default ChimeIn commit only while `Learn from post-dictation edits` is on, and shows the pair under `Suggested from edits` only after the third local count of that spelling and page-0 candidate. An already open Dictionary page shows that pair without leaving the tab.
- `dict-voice-alias-pinyin` keeps a voice alias from replacing the normal pinyin candidate for that alias.

## How to get to it (user POV)

- Choose `Dictionary` in the left navigation rail.
- **Personal Terms ({n})** sits prominently on top: choose `Add Term` to open the native entry modal, fill `Preferred` and optional comma-separated `Aliases`, choose `Add`, or choose `Remove` on an existing entry row. Choose `Import Terms…` to preview UTF-8 text or TSV and choose `Cancel` or `Import new terms`.
- When pending suggestions exist, **Suggestions ({n})** appears right below Personal Terms with `Add to Dictionary`, `Dismiss`, and `Clear Suggestions`.
- Under **Dictionary Options**, toggle `AXCheckBox (Built-in Developer Terms)` and `AXCheckBox (Suggest Terms From Edits)`.
- At the bottom of the Dictionary page, read **Pinyin Typing Dictionary**, choose `Import Rime Dictionary…` to pick a local `.dict.yaml` or `.schema.yaml` file or directory, or choose `Restore Built-in Dictionary` after a custom import.
- Open Dictionary, then commit a non-default ChimeIn candidate three times outside a password field while `Learn from post-dictation edits` is on. The first commit leaves the suggestion list unchanged. The open Dictionary page shows the queued pair after the third commit, and choosing `Add` stores it.

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh doctor "$RUN_DIR"` reports `DOCTOR OK`.
- The disposable `CHIMEIN_DATA_DIR` starts with no `dictionary.json` and no `rime/user/import.json`.

- **Navigate to Dictionary tab.** Click `AXButton (Dictionary)` by its fresh `element_token`. `AXStaticText` shows `"Personal terms"`, `AXButton (Add Term)`, UTF-8 guidance, `"Pinyin Typing Dictionary"`, `"Built-in Apache-2.0 slim dictionary"`, `AXButton (Import Rime dictionary…)`, and a disabled `AXButton (Restore default)`. Capture `$RUN_DIR/artifacts/personal-dictionary/dict-empty.png`.
- **Open modal and add a term.** Click `AXButton (Add Term)`. Locate the native AppKit alert window via `cua-driver call list_windows "{\"pid\":$PID,\"session\":\"$SESSION\"}"`, read its fields via `get_window_state`, type `"Lisa"` into the first `AXTextField` (`Preferred`) and `"利斯"` into the second `AXTextField` (`Aliases`), then click `AXButton (Add)`.
- **Verify UI and disk persistence.** Re-read the main window via `get_window_state`. `"Lisa"` and `"Aliases: 利斯"` (with `AXButton (Remove)`) appear in the list. Capture `$RUN_DIR/artifacts/personal-dictionary/dict-added.png`. Read `"$RUN_DIR/data/dictionary.json"` and confirm the JSON entry has `"preferred": "Lisa"` and `"aliases": ["利斯"]`.
- **Remove entry and confirm persistence.** Click `AXButton (Remove)` on the `Lisa` row. The personal count returns to zero, and `"$RUN_DIR/data/dictionary.json"` has `"entries": []`. Capture `$RUN_DIR/artifacts/personal-dictionary/dict-removed.png`.

- **Toggle and restart.** Turn on `Developer terms`, verify `developer_enabled: true` and unchanged `entries` on disk, reopen the same isolated profile and verify AX value 1. Turn it off and verify value 0. Repeat in Chinese (`开发术语`) and at narrow width. Save screenshots and AX trees under `artifacts/personal-dictionary/`.
- **Import.** Use `printf 'One\tFirst\nOne\nTwo\tFirst\nBad\ta,b\textra\n' > "$RUN_DIR/terms.tsv"`. Choose it in the file panel. Expect one new, one duplicate, one conflicting and one invalid row. Cancel and compare the saved bytes. Repeat, confirm and check only One was added. Reimport the same file and verify the confirmation button is disabled. Test the bundled TSV in a fresh dictionary and verify 40 new rows across pages.
- **Final text and privacy.** In `apps/macos`, run `bash -c 'source ./toolchain.sh && cargo test --locked --release --bin chimein llm::dictionary_tests'`. Check the real pipeline submission off/on/off, both providers' loopback request bodies and denied or revoked requests. These tests stop before host delivery. For live verification, use the same locally synthesized sample containing `克劳德代码` and `Google Cloud Code` in a disposable bundle. Compare the final practice result before and after enabling the pack against the original transcript. A streaming preview alone cannot establish a pass.

- **Import a local Rime dictionary.** Write a tiny dictionary to `"$RUN_DIR/user_custom.dict.yaml"` with header `name: user_custom` and entries `你好	ni hao` plus `赛博铁头	sai bo tie tou`. Choose `Import Rime dictionary…` and select that file. Expect a success notice, status `Custom Rime dictionary · user_custom`, enabled `Restore default`, files under `"$RUN_DIR/data/rime/user/"`, and no change to the bundled `pinyin_simp.dict.yaml`. Canceling the open panel leaves the bundled status unchanged. Selecting a corrupt `.dict.yaml` shows a failure notice and keeps the currently active dictionary. Separately import a `.schema.yaml` file and a directory that contains the dictionary files. After a successful import, corrupt the active files under `"$RUN_DIR/data/rime/user/"` and relaunch so the bundled dictionary becomes active.
- **Restore the default dictionary.** After a successful import, choose `Restore default`. Status returns to `Built-in Apache-2.0 slim dictionary`, `Restore default` disables again, and `"$RUN_DIR/data/rime/user/"` is removed. Personal terms in `dictionary.json` stay unchanged.
- **Edit-learning switch.** On a clean profile, open Dictionary and confirm `AXCheckBox (Learn from post-dictation edits)` is on and `preferences.json` either omits the key or has `learn_from_post_dictation_edits: true`. Turn it off, relaunch the same isolated profile, and confirm the switch stays off and the saved key is false. Confirm the page does not show `Suggested from edits` when `edit_suggestions.json` is absent.
- **Review, add, and dismiss suggestions.** Preseed a valid pending fixture in `"$RUN_DIR/data/edit_suggestions.json"` before launching the app, or relaunch after writing it, for example `{"schema_version":2,"pending":[{"wrong":"科瑟","right":"Cursor","seen_count":2,"updated_at":0}],"observed":[],"dismissed":[]}`. Two quiescent live edits of the same valid pair in a disposable editor (or one exact ASCII case/spacing proper-noun fix such as `chime in → ChimeIn`) produce the same queue; sent/cleared placeholders, active IME preedit, single-character fragments, and phonetically unrelated semantic rewrites are ignored, and legacy v1 invalid entries are cleaned on load without being added to `dismissed`. Expect `Suggested from edits` with the `wrong → right` row. Choose `Add` and confirm `dictionary.json` contains the preferred spelling and the suggestion file no longer lists that pair. For D028, first create two verified cross-app insertion and edit pairs so both suggestions are live, dismiss one pair and repeat that verified edit, then clear the remaining queue and repeat the other verified edit. After those checks, store 201 distinct dismissed pairs, relaunch, and repeat the oldest dismissed pair as a verified edit. Only the newest 200 dismissed pairs stay suppressed, so that oldest pair can be suggested again.
- **Drive all case IDs.** Run `python3 "$VERIFY/scripts/cases.py" personal-dictionary` or select any ID above in the [case matrix](../cases.csv). Follow [fixture setup, evidence and teardown](../RUNBOOK.md) for **every** row of this feature, including failure paths.

## Gotchas

- The `Add Term` dialog is a modal `NSAlert`; always dismiss it (`Add` or `Cancel`) before sending actions to the main window.
- Entering an alias that collides with another entry's preferred spelling or alias displays an inline validation error instead of overwriting the existing entry.
- `cua-driver` `type_text` on an `AXTextField` inside an `NSAlert` may require clicking or focusing the target `AXTextField` first so text goes into the intended field (`Preferred` vs `Aliases`).
- `Import…` opens a file-only panel for personal terms. `Import Rime dictionary…` is a separate panel that can choose a `.dict.yaml` / `.schema.yaml` file or a directory. Do not use one button for the other import path.
- A failed replacement import must leave the currently active dictionary unchanged; a corrupt active import must fall back to the bundled Apache-2.0 dictionary, and neither path may write into the packaged helper `Resources/rime/` directory.
- While `Learn from post-dictation edits` is on, the first non-default Inline commit of a fresh spelling and page-0 pair stays in `typing_habits.json` and does not appear as a suggestion. A pair already counted twice queues the suggestion on the next commit. Turning that switch off, or using secure input, writes neither the habit file nor the suggestion queue. Raw Enter commits are not habits.
- Do not treat a suggestion as learned until `Add` persists it. An ASCII or Chinese numeral rewrite such as `12` to `13` or `十二` to `十三`, a recognized day-name rewrite such as `周二` to `周三`, a password field, or an unreadable host value must leave both `dictionary.json` and the suggestion queue unchanged. Dismissal suppresses a pair only while it remains in the latest 200 dismissed pairs.
- Never copy a host field's full text into logs or proof files. Proof may quote only the suggested pair and the isolated `edit_suggestions.json` record.
