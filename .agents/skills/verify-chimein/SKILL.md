---
name: verify-chimein
description: "Drive and verify the real ChimeIn macOS desktop app (NSH + AppKit UI, floating Voice HUD, native modals, Keychain BYOK, IMK helper, and Metal ASR CLI probes) in an isolated disposable data directory using cua-driver and verify-chimein.sh. Use whenever verifying ChimeIn features, running end-to-end checks, or proving bugfixes."
---

# Verify ChimeIn

For iPhone dictation, keyboard insertion, host restrictions and controls, follow the [iOS verification guide](../../../apps/ios/README.md#verification). The six macOS chapters below cover the desktop shell.

Scripted end-to-end verification skill for the ChimeIn macOS application (`apps/macos/out/ChimeIn.app`) and its local Metal ASR / IMK runtime. Every run isolates state via `CHIMEIN_DATA_DIR` so the user's live `~/Library/Application Support/com.chimein.macos/` profile is never modified, while still reusing verified local HuggingFace model weights (`~/.cache/huggingface/hub/`).

Read the [feature map index](./features/README.md) and [isolation and proof procedure](./RUNBOOK.md) first. Use a disposable guest. The data override does not isolate Keychain, input methods, permissions, clipboard or system shortcuts.

From the repository root, select a chapter, sub-feature or exact case. The output is a drive plan. Execute each fixture, action and assertion, then capture proof and clean up.

```bash
VERIFY=.agents/skills/verify-chimein
python3 "$VERIFY/scripts/cases.py" dictation-and-hud
python3 "$VERIFY/scripts/cases.py" dictation-model-switch
python3 "$VERIFY/scripts/cases.py" U043
```

Use the [case matrix](cases.csv) for state and failure branches beyond the chapter walkthroughs. Never infer execution from catalog validation. For the missing-model fixture only, use `launch` and `doctor` with `--window-only` as described in the runbook.

## Launch

Ensure the release bundle exists (or rebuild after code changes):

```bash
(cd apps/macos && ./package.sh)
```

Start an isolated verification run with `verify-chimein.sh launch`:

```bash
RUN_DIR="/tmp/chimein-verify-$(date +%Y%m%d-%H%M%S)-$$"
.agents/skills/verify-chimein/scripts/verify-chimein.sh launch "$RUN_DIR"
```

What `launch` does:
1. Creates a disposable data directory at `"$RUN_DIR/data"` and proof artifact directory at `"$RUN_DIR/artifacts"`.
2. Ensures the signed `cua-driver` daemon (`/Applications/CuaDriver.app/Contents/MacOS/cua-driver`) is running (never restarts an already-running daemon).
3. Starts `apps/macos/out/ChimeIn.app/Contents/MacOS/chimein --background` with `CHIMEIN_DATA_DIR="$RUN_DIR/data"` and `CHIMEIN_LANG=en` (use `CHIMEIN_LANG=zh-Hans` for a Chinese system fallback. A saved interface language takes precedence until Follow System is selected).
4. Records the exact spawned PID in `"$RUN_DIR/chimein.pid"`, the session label in `"$RUN_DIR/session.txt"`, and stdout/stderr in `"$RUN_DIR/chimein.log"`.
5. Waits until `"$RUN_DIR/chimein.log"` emits `chimein: loaded model=` AND `cua-driver call list_windows` reports a `ChimeIn` window for that exact PID.

Ready means both the Metal ASR worker is loaded (`loaded model=`) and the `ChimeIn` accessibility window is live — not merely that the PID exists.

If `launch` fails partway, run `cleanup "$RUN_DIR"` before retrying so no process is stranded.

## Doctor

Run this read-only health check before the first drive and after any surprising failure:

```bash
.agents/skills/verify-chimein/scripts/verify-chimein.sh doctor "$RUN_DIR"
```

`doctor` verifies (exit `0` only if all pass):
- `cua-driver` daemon is running and `capture_ready: true`.
- The PID recorded in `"$RUN_DIR/chimein.pid"` is alive and its executable matches `apps/macos/out/ChimeIn.app/Contents/MacOS/chimein`.
- `"$RUN_DIR/chimein.log"` contains `chimein: loaded model=` and no panic/crash lines.
- `cua-driver call list_windows` returns the `ChimeIn` main window (`window_id`) owned by that exact PID, and `get_window_state` returns non-empty accessibility elements (with `AXButton (Dictation)` etc.).
- Outputs `PID=<pid>`, `WINDOW_ID=<wid>`, `SESSION=<session>`, and `DATA_DIR=<dir>` for downstream drive commands.

Refuse to drive any `ChimeIn` process whose PID is not in `"$RUN_DIR/chimein.pid"`.

## Drive

Drive the live GUI through `cua-driver` using accessibility element tokens (`element_token`, e.g. `"s00000001:2"`) from fresh `get_window_state` reads — never hard-coded pixel coordinates unless targeting a pure Canvas surface.

1. Read the current window state and element tokens:
   ```bash
   cua-driver call get_window_state "{\"pid\":$PID,\"window_id\":$WID,\"session\":\"$SESSION\",\"include_screenshot\":false,\"max_elements\":120}"
   ```
2. Act on a control by its returned `element_token` (prefer `press` / `click` with `element_token`):
   ```bash
   cua-driver call click "{\"pid\":$PID,\"window_id\":$WID,\"session\":\"$SESSION\",\"element_token\":\"<token>\"}"
   ```
   Or batch multiple known steps with `run_steps`:
   ```bash
   cua-driver call run_steps "{\"session\":\"$SESSION\",\"steps\":[{\"tool\":\"click\",\"args\":{\"pid\":$PID,\"window_id\":$WID,\"element_token\":\"<token>\"}}],\"observe\":{\"pid\":$PID,\"window_id\":$WID,\"include_screenshot\":false}}"
   ```
3. Known stable English AX labels (`CHIMEIN_LANG=en`):
   - Left navigation rail (4 tabs): `AXButton (Dictation)`, `AXButton (Text Processing)`, `AXButton (Dictionary)`, `AXButton (Speech Models)`
   - Dictation tab: `Shortcuts & Microphone` (including `Try Dictation` → `Start` / `Finish`), `Permissions & Other Apps` (folded when both Microphone & Accessibility are `Granted`, auto-expanded when missing or via `--show-permissions` / `SHOW_PERMISSIONS`, with `Recheck`, `Open System Settings (Microphone)`, `Open System Settings (Accessibility)`, and `Add ChimeIn…`), `Recognition & Format` (`Speech Model` menu with `Manage Speech Models…`, `Live Preview` switch, `Auto-space Chinese, English, and numbers` switch, `Omit Final Period` switch), and collapsible `Dictation Help` (`Finish Setup` / `Show Help` / `Hide Help`, `Play Sample`, `Practice`).
   - Text Processing tab: top `Text Service & Cloud Access` card with `Add Connection…` (opens inline NSH cloud BYOK editor with OpenRouter first-class preset, OpenAI, DeepSeek, Gemini, Custom OpenAI-Compatible, `Protocol` menu, recommended model chips, destination-change revocation preview, `Save` and `Cancel`), `Text Service` picker (`None` or saved connections), saved connection rows with `Manage…` (`Use`/`Stop Using`, `Edit…`, `Test`, `Delete`), `Features Allowed to Send Text` summary, and `Revoke All Cloud Access` (shown only when ≥ 1 cloud feature is authorized). Below it: `Auto Polish` (`Clean Up Speech` with Local Rules / `Use Cloud…` / `Use Local Rules`, and `Proofread English`) and `Voice Commands` (`Translate on Request` + `Target language` menu: English / Simplified Chinese / Japanese). Turning on any cloud feature opens an in-window single-switch confirmation card (`Cancel`, optional `Turn On Locally` for Clean Up Speech, and `Allow and Turn On`).
   - Dictionary tab: `Personal Terms ({n})` prominent on top (`Import Terms…`, `Add Term`, per-entry `Remove`, `Previous` / `Next`, `Cancel` / `Import new terms`), `Suggestions ({n})` when pending (`Add to Dictionary`, `Dismiss`, `Clear Suggestions`), `Dictionary Options` (`Built-in Developer Terms`, `Suggest Terms From Edits`), and `Pinyin Typing Dictionary` (`Import Rime Dictionary…`, `Restore Built-in Dictionary`).
   - Speech Models tab: dedicated to the five curated local speech models (`Qwen3-ASR 0.6B`, `Qwen3-ASR 1.7B`, `SenseVoice Small`, `Parakeet TDT 0.6B v2`, `Nemotron 3.5 Streaming 0.6B`) split into `Installed` and `Available to Download` with `Quality`, `Speed`, on-disk `Size`, `Use Model` / `Active`, `Download` / `Redownload` / `Retry Download` / `Cancel` / `Retry Load`, and managed-only `Uninstall` (`Uninstall <model>` → inline confirmation card with `Cancel` and `Confirm Uninstall`).
   - Read switches as `AXCheckBox` (`AXSwitch`, value 0/1), selection menus as `AXComboBox`. Use the rail to return to Dictation.
   - Native IMK input source menu (`茶米输入法` / `ChimeIn` in the macOS Input Sources menu; no standalone `NSStatusBar` item and no Dock icon). Verify [live language switching](./features/window-and-menubar.md) under `语言 / Language` with both languages and Follow System, and localized Settings/Practice window titles (`茶米输入法` / `ChimeIn`).
4. Shortcut buttons under Dictation start with `Push to talk:` and `Hands-free dictation:`. Capture and clear them [inline](./features/dictation-and-hud.md) in the main window. `Add Connection…` / `Edit…` under Text Processing opens the inline NSH cloud BYOK editor directly inside the main window. Native AppKit windows (`Add Term`, `Practice`) open as separate windows under the same `$PID`. Discover their `window_id` with `cua-driver call list_windows "{\"pid\":$PID,\"session\":\"$SESSION\"}"`, then fill fields and click `Add` / `Cancel` via `element_token`.
5. Run CLI runtime probes (model catalog SHA-256, Metal Qwen3-ASR / Nemotron transcription, 20-cycle stress test, IMK server smoke check) via the helper:
   ```bash
   .agents/skills/verify-chimein/scripts/verify-chimein.sh cli "$RUN_DIR" --check-catalog
   .agents/skills/verify-chimein/scripts/verify-chimein.sh cli "$RUN_DIR" --probe --batch
   .agents/skills/verify-chimein/scripts/verify-chimein.sh cli "$RUN_DIR" --probe
   ```

## Evidence

Save every proof artifact under `"$RUN_DIR/artifacts/<case-id>/"`:
- **GUI proof:** save both the AX tree snapshot (`<step>.ax.txt` or `.json`) and a real window screenshot (`<step>.png`) captured via `.agents/skills/verify-chimein/scripts/verify-chimein.sh capture "$RUN_DIR" <window_id> <out.png>`. Always visually inspect screenshots with `read_file` to confirm zero blank/white screens or clipped text.
- **Floating HUD proof:** capture the live `ChimeIn HUD` overlay window (layer 25) during sample playback using `.agents/skills/verify-chimein/scripts/verify-chimein.sh hud-capture "$RUN_DIR" <out.png>`.
- **Persistence / side-effect proof:** after any mutation (preferences, personal dictionary, edit suggestions, typing habits, BYOK connection, cloud consent), inspect the on-disk JSON file under `"$RUN_DIR/data/"` (`preferences.json`, `dictionary.json`, `edit_suggestions.json`, `typing_habits.json`, `connections.json`) and save a read-only copy or excerpt to `"$RUN_DIR/artifacts/<case-id>/"`.
- **CLI proof:** save the exact command, stdout, stderr, and exit code into `"$RUN_DIR/artifacts/<case-id>/<probe>.log"`.

Proof standards:
- Drive real user paths (UI buttons, native modals, real Metal probes), never internal state setters.
- Capture both the action and the resulting state (and side effects on disk or HUD).
- Never claim a path is verified if it was skipped or blocked (for example, live microphone capture in a headless/unattended run must be reported explicitly as unreachable rather than inferred from `--probe`).

## Cleanup

Tear down ONLY what this verification run created:

```bash
.agents/skills/verify-chimein/scripts/verify-chimein.sh cleanup "$RUN_DIR"
```

What `cleanup` does:
1. Ends the named `cua-driver` session recorded in `"$RUN_DIR/session.txt"` (never calls `cua-driver stop` on a shared daemon).
2. Terminates ONLY the exact PID in `"$RUN_DIR/chimein.pid"` (SIGTERM, then SIGKILL if still alive after 3 s) — never runs `pkill` by process name.
3. Removes disposable `"$RUN_DIR/data"` and `"$RUN_DIR/chimein.pid"`.
4. **Preserves `"$RUN_DIR/artifacts/"` and `"$RUN_DIR/chimein.log"`** so every proof artifact survives teardown. Always verify `ls -la "$RUN_DIR/artifacts"` after cleanup.

## Helpers

Executable script: [`.agents/skills/verify-chimein/scripts/verify-chimein.sh`](./scripts/verify-chimein.sh)

| Subcommand | Purpose |
| --- | --- |
| `verify-chimein.sh launch <run_dir>` | Create isolated `CHIMEIN_DATA_DIR`, ensure `cua-driver` daemon, launch `ChimeIn.app --background`, wait for `loaded model=` + AX window |
| `verify-chimein.sh doctor <run_dir>` | Read-only health check of daemon, owned PID, loaded model log, and live AX window; prints `PID`, `WINDOW_ID`, `SESSION`, `DATA_DIR` |
| `verify-chimein.sh capture <run_dir> <window_id> <out.png>` | Capture a crisp window screenshot (`screencapture -x -l <window_id>`) into `<run_dir>/artifacts/...` |
| `verify-chimein.sh hud-capture <run_dir> <out.png> [timeout_s]` | Poll the owned PID's live `ChimeIn HUD` overlay window (layer > 0) and capture its screenshot + geometry |
| `verify-chimein.sh cli <run_dir> <args...>` | Run `ChimeIn` CLI flags (`--check-catalog`, `--probe`, `--probe --batch`, `--cycles`) with `CHIMEIN_DATA_DIR="$run_dir/data"` |
| `verify-chimein.sh verify-inline <run_dir>` | Run packaged `ChimeInIME --verify-server` with `CHIMEIN_DATA_DIR="$run_dir/data"` |
| `verify-chimein.sh cleanup <run_dir>` | End `cua-driver` session, terminate ONLY owned PID, delete disposable `data/`, keep `artifacts/` and `chimein.log` |
