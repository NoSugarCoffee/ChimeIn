# ChimeIn verification map

For iPhone dictation, keyboard insertion, host restrictions and controls, follow the [iOS verification guide](../../../../apps/ios/README.md#verification). The six macOS chapters below cover the desktop shell.

This directory is the maintained source for verifying the user-facing behavior of ChimeIn on macOS. Read this index before driving the app, then follow the matching feature file as the recipe.

## Case selection

Use the [matrix](../cases.csv) and [runbook](../RUNBOOK.md) with each chapter. Each ID specifies a fixture, trigger, observable result and related gate. Run `python3 "$VERIFY/scripts/cases.py" window-and-menubar` for a whole chapter. Drive every row before claiming chapter coverage. Skip with a reason when prerequisites are unavailable. A file check, protocol test or AX transition has a narrower scope than the full case.

- U001–U223 cover control and state combinations, including secondary entry points and disabled states. Keep these IDs stable across UI migrations.
- R001–R073 cover behavioral outcomes such as receipt loss and data retention. C001–C008 are CLI branches. N001–N038 cover language, app version, permission feedback, Keychain error dismissal, cross-chat risks, the left rail, model-dependent first use and setup persistence.
- S001–S006 cover shortcut persistence failure, key repeat during editing, narrow bilingual controls, typing with a solo modifier, multi-modifier combo recording and `CGEventTap` key/repeat suppression.
- P001–P012 cover shortcut copy without an editor, clipboard ownership changes, interruptions, each browser and Electron read-only web area and message list, password refusal, editor insertion that leaves the clipboard intact, copy while ChimeIn itself is frontmost on a non-editor control outside the practice field, a Finder list, and insertion into a focused ChimeIn settings or dictionary editor outside the practice field.
- D001–D030 cover developer terms, import review, pagination, persistence, vocabulary isolation, local Rime dictionary import with restore, post-dictation edit-learning suggestions, and repeated ChimeIn habit suggestions.
- I001–I004 cover unified `ChimeIn` Chinese/English `librime` typing, lone `Shift` toggle, non-activating `NSPanel` candidate panel, single-owner Pinyin-vs-voice arbitration, and `Begin`-failure HUD fallback.
- Q001–Q005 cover `Qwen3-ASR 0.6B` incremental Live Preview (`qwen_live_preview` on for a clean profile, a saved off choice stays off, a preferences file that omits `qwen_live_preview` stays off after launch and reload, local prefix revisions, 150 ms delivery-layer preview coalescing, Metal `--probe --model qwen3-asr-0.6b --live`, and 20-cycle cancel/finish stability with no Preview after cancellation).
- A single gesture can supply proof for multiple assertions. Preserve each result separately. Run `python3 scripts/check-verify-skill.py` and `python3 -B scripts/test-verify-skill.py` when editing the catalog.

## Baseline preconditions

- Build the release bundle with `(cd apps/macos && ./package.sh)` so `apps/macos/out/ChimeIn.app` is up to date and codesign-verified.
- Verify the pinned local ASR weights exist in the shared HuggingFace cache (`verify-chimein.sh cli "$RUN_DIR" --check-catalog`).
- Launch ChimeIn in an isolated disposable data directory via `.agents/skills/verify-chimein/scripts/verify-chimein.sh launch "$RUN_DIR"` (sets `CHIMEIN_DATA_DIR="$RUN_DIR/data"` and `CHIMEIN_LANG=en`).
- Run `.agents/skills/verify-chimein/scripts/verify-chimein.sh doctor "$RUN_DIR"` and confirm `DOCTOR OK`, owned `PID`, `WINDOW_ID`, `SESSION`, and `ELEMENTS >= 5`.
- Never drive a `ChimeIn` instance that was not started by this verification run.

## Driving conventions

- Start every recipe from a verified `doctor` state unless its fixture specifies a CLI probe or window-only launch. The fixture takes precedence over the normal cached-model precondition.
- Prefer accessibility element tokens (`element_token`) from `cua-driver call get_window_state` over pixel coordinates.
- Treat every command and quoted accessible name as literal (`CHIMEIN_LANG=en` for reproducible English labels).
- Drive GUI actions with `cua-driver call click` / `type_text` / `run_steps` using the run's named `session`.
- Drive CLI probes through `verify-chimein.sh cli "$RUN_DIR" ...` so every probe inherits `CHIMEIN_DATA_DIR="$RUN_DIR/data"`.
- Clean up test mutations or disposable state with `verify-chimein.sh cleanup "$RUN_DIR"`. Never delete `"$RUN_DIR/artifacts/"` during cleanup.

## Proof and skip reporting

- Capture the user action and the resulting state, not only the final screen.
- UI proof includes an accessibility tree snapshot (`.ax.txt` / `.json`) and a real window screenshot (`.png`) visually inspected for non-blank rendering and unclipped text.
- Floating overlay proof includes a live capture of the `ChimeIn HUD` window (`layer > 0`) via `verify-chimein.sh hud-capture`.
- Mutation proof includes a read-only second view of the persisted file in `"$RUN_DIR/data/"` (`preferences.json`, `dictionary.json`, `connections.json`).
- CLI proof includes the command, stdout, stderr, and exit code.
- Report any unreachable path (such as live physical microphone speech in an unattended run, or TCC grants absent on a clean CI host) with the attempted command and the unmet precondition; never report a skipped path as verified through a substitute path.

## Feature entry contract

Each feature file starts with an H1 title and one paragraph describing the user-visible behavior. It then uses exactly four H2 sections in this order:

1. `Sub-features` lists short IDs with one line for each behavior.
2. `How to get to it (user POV)` lists every user entry point.
3. `Driving it with verify-chimein & cua-driver` starts with `Preconditions:` and uses labeled bullets that pair each user action with an exact command and observable result.
4. `Gotchas` lists traps that can waste or invalidate a verification run.

Keep implementation details out of the map. Name only user paths, stable handles, required state, commands, and observable proof.

## Features

- [Dictation and floating voice HUD](./dictation-and-hud.md) covers shortcut editing, microphone selection, Try Dictation, collapsible Permissions & Other Apps, physical capture, cross-chat safety, sample playback, live preview vs wave HUD capsule, non-blocking recovery slots, model switching from the Dictation tab, and Metal ASR CLI probes.
- [Text Processing and BYOK connections](./writing-and-byok.md) covers Text Service & Cloud Access (inline NSH BYOK editor with OpenRouter first-class preset + Keychain, `Manage…`, active authorized features, and `Revoke All Cloud Access`), Auto Polish (`Clean Up Speech` with Local Rules / Cloud, `Proofread English`), Voice Commands (`Translate on Request` + `Target language`), single-switch explicit per-feature confirmation, and offline local-rules fallback.
- [Personal dictionary](./personal-dictionary.md) covers Personal Terms prominent on top, reviewed imports, pagination, adding preferred spellings and aliases via native modal, word-boundary replacement and casing normalization, alias collision protection, removal, disk persistence, Suggestions, Dictionary Options (`Built-in Developer Terms`, `Suggest Terms From Edits`), and Pinyin Typing Dictionary (`Import Rime Dictionary…`, `Restore Built-in Dictionary`).
- [Speech Models and catalog](./models-and-catalog.md) covers the dedicated Speech Models tab: the five curated local speech models (`Qwen3-ASR 0.6B`, `Qwen3-ASR 1.7B`, `SenseVoice Small`, `Parakeet TDT 0.6B v2`, `Nemotron 3.5 Streaming 0.6B`) split into `Installed` and `Available to Download` with Quality/Speed/Size metrics, shared cache reuse, acquisition, cancellation, ownership-safe confirmed `Uninstall`, active model switching, and SHA-256 catalog verification.
- [Permissions, privacy and cloud consent](./privacy-and-consent.md) covers collapsible `Permissions & Other Apps` in `Dictation` (`--show-permissions` / `SHOW_PERMISSIONS`, unified `Granted` / `已授权`, `Open System Settings` links, `Recheck`), local-first boundary transparency, fail-closed single-switch per-feature cloud confirmation and `Revoke All Cloud Access` in `Text Processing`, destination fingerprint binding, atomic grant/revocation persistence, Keychain delete error propagation, and automatic draft purge on lock.
- [Window lifecycle and menu bar](./window-and-menubar.md) covers live interface language changes and persistence via the native IMK input source menu (`茶米输入法` / `ChimeIn`), localized Settings/Practice window titles, `ActivationPolicy::Accessory` single-instance `flock` lock (`app_data_dir()/chimein.lock`), four-pane left-rail navigation, closing the main window without surfacing a blank host window, reopening cleanly, Practice through setup or Dictation Help, `Add ChimeIn…` input source registration, and `ChimeIn` IMK server verification.
