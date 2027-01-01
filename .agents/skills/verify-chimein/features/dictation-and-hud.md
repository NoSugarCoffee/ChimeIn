# Dictation and floating voice HUD

Dictation lets a user capture Chinese-English mixed speech locally on Apple Silicon Metal, observe live or wave feedback in the floating `ChimeIn HUD` capsule above the Dock, and recover or copy results from non-blocking slots without overwriting the clipboard.

## Sub-features

- `dictation-sample-wave` runs the bundled mixed Chinese-English sample through Qwen3-ASR 0.6B and renders the 7-bar floating Wave HUD capsule.
- `dictation-sample-live` enables Live Preview (auto-switching to Nemotron 3.5 Streaming 0.6B) and renders live streaming captions in the floating `ChimeIn HUD` capsule.
- `dictation-cross-app` inserts once in the original editor and keeps a draft if insertion is blocked or cannot be confirmed.
- `dictation-recovery-slot` populates the 60-second Most Recent Result slot with `Copy` and `Dismiss` actions while leaving next dictation unblocked.
- `dictation-model-switch` switches between Qwen3-ASR 0.6B (Batch) and Nemotron 3.5 Streaming directly from the Speech (ASR) card.
- `dictation-cli-probes` proves real Metal batch (`--probe --batch`) and streaming (`--probe`) transcription on the bundled sample.

## How to get to it (user POV)

- Open the `Dictation` tab in the main `ChimeIn` window and choose `Try Sample` or `Start Dictation`.
- Toggle `Live Preview` (`Off` / `On`) or choose the `Speech (ASR) · Local` card on the `Dictation` tab.
- Hold the configured Hold-to-Speak shortcut (or tap the Hands-Free shortcut) in any macOS app or inside `Practice`.
- Trigger `Start Dictation` from the `ChimeIn` menu bar status icon.
- Run `ChimeIn --probe --batch` or `ChimeIn --probe` from a terminal.

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh launch "$RUN_DIR"` and `verify-chimein.sh doctor "$RUN_DIR"` both succeeded with `PID`, `WINDOW_ID`, and `SESSION`.
- Both Qwen3-ASR 0.6B and Nemotron 3.5 Streaming 0.6B weights are present in the shared local HuggingFace cache (`--check-catalog` shows `OK` for both).

- **Inspect baseline Dictation tab.** Read the main window state. Run `cua-driver call get_window_state "{\"pid\":$PID,\"window_id\":$WID,\"session\":\"$SESSION\",\"include_screenshot\":false,\"max_elements\":120}"`. `AXStaticText = "Ready"`, `AXButton (Try Sample)`, and `AXButton (Speech (ASR) · Local Qwen3-ASR 0.6B (Batch) ⇄)` appear.
- **Run Wave sample and capture HUD.** Click `AXButton (Try Sample)` by its fresh `element_token` via `cua-driver call click`, then immediately run `.agents/skills/verify-chimein/scripts/verify-chimein.sh hud-capture "$RUN_DIR" "$RUN_DIR/artifacts/dictation-and-hud/hud-wave.png" 6`. The helper prints `HUD_CAPTURED ... layer=25` and the image shows the rounded Material 3 pill with 7 waveform bars (cobalt blue + acoustic teal center).
- **Verify batch transcript result.** Wait ~9 s for the 8.3 s sample to finalize, then re-read `get_window_state`. `AXStaticText` shows `"今天先不要发布这个版本，等Lisa确认一下API，明天再决定要不要上线。"` and `AXButton (Copy)` / `AXButton (Dismiss)` become active. Capture `$RUN_DIR/artifacts/dictation-and-hud/dictation-after-wave.png`.
- **Dismiss recent result.** Click `AXButton (Dismiss)` by its fresh `element_token`. The empty placeholder `"Hold your shortcut and speak naturally in Chinese or English."` returns.
- **Enable Live Preview and capture Live HUD.** Click the Live Preview toggle `AXButton (Off)`. Wait until `AXStaticText = "Ready"` returns and the ASR card reads `Nemotron 3.5 Streaming ⇄`. Click `AXButton (Try Sample)` and run `.agents/skills/verify-chimein/scripts/verify-chimein.sh hud-capture "$RUN_DIR" "$RUN_DIR/artifacts/dictation-and-hud/hud-live.png" 6`. The HUD image shows the Live Preview pill with unclipped `"Listening…"` or streaming Chinese captions and 3 compact animated bars.
- **Cross-check persisted preference.** Read `"$RUN_DIR/data/preferences.json"`. It contains `"selected_model_id": "nemotron-3.5-streaming-0.6b"` and `"live_preview": true`.
- **Run isolated native checks.** Run `./apps/macos/test-native.sh` to check the offscreen practice editor, shortcut handling, guarded delivery fixtures, private pasteboard, disposable Keychain and input method protocol. These checks do not exercise a physical shortcut or a real external editor.
- **Check external delivery.** In a disposable editor with a configured shortcut, dictate one mixed-language line. Use `cua-driver call get_window_state "{\"pid\":$EDITOR_PID,\"window_id\":$EDITOR_WID,\"session\":\"$SESSION\",\"include_screenshot\":false}"` and `verify-chimein.sh capture "$RUN_DIR" "$EDITOR_WID" "$RUN_DIR/artifacts/dictation-and-hud/editor.png"` before and after. Compare the actual buffer with the expected single insertion. Repeat with a custom editor or a terminal running an isolated byte recorder directly. Never target a shell. If the host cannot confirm the write, expect `Check original field` and one recoverable draft.
- **Interrupt delivery.** Switch to a second empty scratch field before finalization. Check both fields remain unchanged and the failed draft is available. A password field must receive nothing.
- **Run Metal CLI probes.** Run `.agents/skills/verify-chimein/scripts/verify-chimein.sh cli "$RUN_DIR" --probe --batch` and `... --probe`, saving outputs to `$RUN_DIR/artifacts/dictation-and-hud/probes.log`. Both exit `0` with `backend=MTL0` and non-empty `Done { text: ... }`.

## Gotchas

- `Try Sample` plays an 8.3-second bundled WAV in real time; do not click `ToggleLivePreview` or switch models while `active` is true (those controls are disabled during an active session).
- Live physical microphone speech via `Start Dictation` or global hotkeys cannot be fully asserted without a spoken audio input device in unattended runs; report that entry point explicitly as `verified-unreachable` if no live speech source is attached rather than treating `Try Sample` as a microphone proof.
- The `ChimeIn HUD` window is click-through (`pointer_events: none`) and lives at `WindowLevel::AboveDock` (layer 25); use `verify-chimein.sh hud-capture` rather than `cua-driver` element clicks to capture it.
