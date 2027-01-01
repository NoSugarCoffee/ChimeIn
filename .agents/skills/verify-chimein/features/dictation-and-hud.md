# Dictation and floating voice HUD

Dictation lets a user capture Chinese-English mixed speech locally on Apple Silicon Metal, observe live or wave feedback in the floating `ChimeIn HUD` capsule above the Dock, and recover or copy results from non-blocking slots without overwriting the clipboard.

## Sub-features

- `dictation-sample-wave` runs the bundled mixed Chinese-English sample through Qwen3-ASR 0.6B and renders the 7-bar floating Wave HUD capsule.
- `dictation-sample-live` enables Live Preview (auto-switching to Nemotron 3.5 Streaming 0.6B) and renders live streaming captions in the floating `ChimeIn HUD` capsule.
- `dictation-cross-app` inserts once in the original editor and keeps a draft if insertion is blocked or cannot be confirmed.
- `dictation-recovery-slot` populates the 60-second Sample transcript or Most Recent Result slot with `Copy` and `Dismiss` actions while leaving next dictation unblocked.
- `dictation-model-switch` switches between Qwen3-ASR 0.6B (Batch) and Nemotron 3.5 Streaming directly from the Speech to text ⇄ card.
- `dictation-cli-probes` proves real Metal batch (`--probe --batch`) and streaming (`--probe`) transcription on the bundled sample.
- `dictation-device` cycles input devices and handles disconnections and sleep.
- `dictation-record` starts and stops real recording, including cancellation and deadlines.
- `dictation-bindings` records, tests, rejects and clears Hold and Toggle bindings independently.
- `dictation-display` keeps the HUD readable and accessible across displays and motion settings.

## How to get to it (user POV)

- Open the `Dictation` tab in the main `ChimeIn` window and choose `Try Sample` or `Start Dictation`.
- Toggle `Live Preview` (`Off` / `On`) or choose the `Speech to text ⇄` card on the `Dictation` tab.
- Select the current shortcut or Set shortcut… next to Hold to speak or Toggle dictation. Release the keys to save in place. Use the adjacent × to clear one binding. Choose Microphone to cycle devices. Hold the configured shortcut or tap the hands-free shortcut in the guest scratch editor or Practice.
- Trigger `Start Dictation` from the `ChimeIn` menu bar status icon. Inspect each recovery slot in both Settings and the menu.
- Run `ChimeIn --probe --batch` or `ChimeIn --probe` from a terminal.

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh launch "$RUN_DIR"` and `verify-chimein.sh doctor "$RUN_DIR"` both succeeded with `PID`, `WINDOW_ID`, and `SESSION`.
- Both Qwen3-ASR 0.6B and Nemotron 3.5 Streaming 0.6B weights are present in the shared local HuggingFace cache (`--check-catalog` shows `OK` for both).

- **Edit shortcuts inline (U049–U071, S001–S004).** Inspect the two AX buttons beginning with `Hold to speak:` and `Toggle dictation:`. Activate one by token or keyboard. The same window shows `Press keys…`. Check the candidate while held, release in both orders and inspect the file before and after release. Re-select the same keycap to test a saved gesture without audio. No new window, HUD, permission prompt or text insertion may appear. Esc, Tab, leaving Dictation or losing the key window cancels editing. Compare both saved values after rejection, cancellation, failed writes, clearing and restart. Inspect labels, focus rings and inline feedback in both languages at 480 pt width. Record synthetic event results separately from the physical Voice fixture in U074.
- **First-use smoke.** In a fresh guest with Qwen cached, run `python3 apps/macos/tests/first_dictation.py` separately. It drives both Back buttons, the rail and a local sample. Inspect the AX artifact and collect screenshots separately. In U021 and N031 require real recognition, independent of the static Example and Cleaned labels.
- **Inspect baseline Dictation tab.** Read the main window state. Run `cua-driver call get_window_state "{\"pid\":$PID,\"window_id\":$WID,\"session\":\"$SESSION\",\"include_screenshot\":false,\"max_elements\":120}"`. `AXStaticText = "Ready"`, `AXButton (Try Sample)`, and a button starting with `Speech to text ⇄ Qwen3-ASR 0.6B · Ready` appear.
- **Run Wave sample and capture HUD.** Click `AXButton (Try Sample)` by its fresh `element_token` via `cua-driver call click`, then immediately run `.agents/skills/verify-chimein/scripts/verify-chimein.sh hud-capture "$RUN_DIR" "$RUN_DIR/artifacts/dictation-and-hud/hud-wave.png" 6`. The helper prints `HUD_CAPTURED ... layer=25` and the image shows the rounded Material 3 pill with 7 waveform bars (cobalt blue + acoustic teal center).
- **Verify batch transcript result.** Wait ~9 s for the 8.3 s sample to finalize, then re-read `get_window_state`. `AXStaticText` shows `"今天先不要发布这个版本，等Lisa确认一下API，明天再决定要不要上线。"` and `AXButton (Copy)` / `AXButton (Dismiss)` become active. Capture `$RUN_DIR/artifacts/dictation-and-hud/dictation-after-wave.png`.
- **Dismiss recent result.** Click `AXButton (Dismiss)` by its fresh `element_token`. The Sample transcript card disappears. Example and Cleaned text remain visible.
- **Enable Live Preview and capture Live HUD.** Click the Live Preview toggle `AXButton (Off)`. Wait until `AXStaticText = "Ready"` returns and the Speech tile contains `Nemotron 3.5 Streaming · Ready`. Click `AXButton (Try Sample)` and run `.agents/skills/verify-chimein/scripts/verify-chimein.sh hud-capture "$RUN_DIR" "$RUN_DIR/artifacts/dictation-and-hud/hud-live.png" 6`. The HUD image shows the Live Preview pill with unclipped streaming captions before release (Listening alone is insufficient) and 3 compact animated bars.
- **Cross-check persisted preference on successful activation.** Read `"$RUN_DIR/data/preferences.json"`. It contains `"selected_model_id": "nemotron-3.5-streaming-0.6b"` and `"live_preview": true`.
- **Failed activation (R071).** In a fresh isolated run with working Qwen, create a disposable zero-filled file of exactly 751094240 bytes at `$RUN_DIR/data/models/nemotron-3.5-streaming-0.6b/nemotron-3.5-asr-streaming-0.6b-Q8_0.gguf` before launch. Use exclusive creation and leave shared weights untouched. Click Live Preview `Off`. Wait for the load error in `chimein.log`. Capture the switch failure, Qwen Ready and `Off` together. Verify the saved ID is still Qwen and `live_preview` is false. Try Sample must still show the wave HUD.
- **Run isolated native checks.** Run `./apps/macos/test-native.sh` to check the offscreen practice editor, shortcut handling, guarded delivery fixtures, private pasteboard, disposable Keychain and input method protocol. These checks do not exercise a physical shortcut or a real external editor.
- **Check microphone readiness (U074, U078).** Use the Voice fixture on an approved device. Launch with `CHIMEIN_TRACE_TIMING=1 "$V" launch "$RUN_DIR"` and run doctor. Compare a solo modifier Hold, a Hold chord and a Toggle chord with preview off and on. Capture the HUD and menu during delayed device startup. Expect Preparing… until the first valid buffer, then waveform or live feedback. Release during startup and expect a retry notice if no samples arrived. Cancel and retry with a different synthetic first word. Require only the new phrase in the scratch field. Try a shortcut during model loading and require loading feedback without recording.
- **Check held shortcuts (U074–U076).** In the Voice fixture, use a nonconflicting Hold chord. Compare a short hold and a hold long enough for system repeat. Verify one final at the original caret in each run. In separate runs type another key, change modifiers before another repeat, or switch fields and return. Require no late insertion, intact manual edits and a recoverable draft. A repeat after release or from another hold must invalidate the old target. Capture only the rejection category and synthetic field state.
- **Check external delivery.** In a disposable editor with a configured shortcut, dictate one mixed-language line. Use `cua-driver call get_window_state "{\"pid\":$EDITOR_PID,\"window_id\":$EDITOR_WID,\"session\":\"$SESSION\",\"include_screenshot\":false}"` and `verify-chimein.sh capture "$RUN_DIR" "$EDITOR_WID" "$RUN_DIR/artifacts/dictation-and-hud/editor.png"` before and after. Compare the actual buffer with the expected single insertion. Repeat with the offline canvas fixture. Keep terminal event checks in the fake host only. If the host cannot confirm the write, expect `Check original field` and one recoverable draft.
- **Interrupt delivery.** Switch to a second empty scratch field before finalization. Check both fields remain unchanged and the failed draft is available. A password field must receive nothing.
- **Run Metal CLI probes.** Run `.agents/skills/verify-chimein/scripts/verify-chimein.sh cli "$RUN_DIR" --probe --batch` and `... --probe`, saving outputs to `$RUN_DIR/artifacts/dictation-and-hud/probes.log`. Both exit `0` with `backend=MTL0` and non-empty `Done { text: ... }`.

- **Distinguish early and active cancellation (C005, C006).** Run `"$V" cli "$RUN_DIR" --probe --cancel` and require Cancelled without Ready, Preview or Done. Then run `CHIMEIN_TRACE_TIMING=1 "$V" cli "$RUN_DIR" --cycles`. Require 20 rounds, each with one Ready in under four seconds. Confirm ten cancellations and ten nonempty finals. For each round compare `ready_ms` with total `elapsed_ms`. No round may count a pre-frame cancellation as a successful active cancellation.
- **Drive all case IDs.** Run `python3 "$VERIFY/scripts/cases.py" dictation-and-hud` or select any ID above in the [case matrix](../cases.csv). Follow [fixture setup, evidence and teardown](../RUNBOOK.md) for **every** row of this feature, including failure paths.

## Gotchas

- Time onset from both key down and accepted trigger. A solo modifier Hold arms after 250 ms and a solo modifier Toggle fires on release. Neither opens the mic on key down. Repeat the synthetic phrase at 0, 50, 100, 250 and 500 ms, after launch, after idle and in two consecutive sessions. Compare first words with an offline reference. Use the guest timing log and physical observations together. The first resampled buffer includes device and framing delay. A paint request alone cannot prove display time. See the [runbook](../RUNBOOK.md) for device-free checks.

- Selecting Nemotron alone leaves Live Preview off. With preview on, Nemotron supplies both partials and the final transcript. For R038, time multiple HUD frames from Try Sample and compare with the first `Preview` and `Finishing` timestamps from a separate `--probe` run. The CLI alone cannot prove visible captions.
- `Try Sample` plays an 8.3-second bundled WAV in real time; for the happy path wait until idle before switching Live Preview or models (those controls are disabled during an active session).
- Live physical microphone speech via `Start Dictation` or global hotkeys cannot be fully asserted without a spoken audio input device in unattended runs; report that entry point explicitly as `verified-unreachable` if no live speech source is attached rather than treating `Try Sample` as a microphone proof.
- The `ChimeIn HUD` window is click-through (`pointer_events: none`) and lives at `WindowLevel::AboveDock` (layer 25); use `verify-chimein.sh hud-capture` rather than `cua-driver` element clicks to capture it.
