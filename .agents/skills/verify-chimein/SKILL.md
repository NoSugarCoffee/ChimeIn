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
- `cua-driver call list_windows` returns the `ChimeIn` main window (`window_id`) owned by that exact PID, and `get_window_state` returns non-empty accessibility elements (with `AXButton (Voice Input)` etc.).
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
   - Left navigation rail: `AXButton (Voice Input)`, `AXButton (Smart Organization)`, `AXButton (Dictionary)`, `AXButton (Models)`, `AXButton (Permissions & Privacy)`
   - Voice Input tab: `Shortcuts & Microphone`, `Speech Recognition`, and `Test & Cross-App`. The Microphone row shows the resolved device, or `Fell back to system default · <device>` after the preferred input disappears. `Try dictation` → `Start` / `Finish` under `Test & Cross-App` uses the microphone and shows the level meter only while recording. Idle Voice Input keeps capture closed. Use `Play Sample` or `Practice` during setup or under `Show Help` for the bundled recording. Other controls: `Cross-App Setup`, `Copy`, `Dismiss`, `Live Preview` switch (default On for a clean Qwen3-ASR 0.6B profile), `Auto-space Chinese, English, and numbers` switch (default On), `Omit trailing period` switch (default Off), `Microphone` and `Speech model` menus, plus `Download Speech Model`, `View Download` or `Choose Speech Model` before readiness. The last speech menu item is `Compare and Download Models…`.
   - Smart Organization tab: top `Text Engine` card (`Switch Model →` or `Add Text Model →`), followed by `Formatting & Translation` pairing `Smart Organization` / `English Proofreading` / `Translate on request` (with indented `Target language` menu: English / Simplified Chinese / Japanese) directly with indented runtime/consent sub-rows (`Allow sending text to cloud` switches with AX names `Cloud consent: Smart Organization`, `Cloud consent: English Proofreading`, `Cloud consent: Translate on request` when a cloud BYOK connection is active; `Local loopback · Offline` for loopback test/legacy endpoints; or `Local rules only` / `Requires a cloud text model` + `Configure` when unconfigured) and one unboxed privacy footnote
   - Dictionary tab: `Add Term`, per-entry `Remove`, `Developer terms` switch, `Learn from post-dictation edits` switch (default On), `Import…`, `Previous` / `Next`, `Cancel` and `Import new terms`, plus `Import Rime dictionary…` and `Restore default` under `Pinyin Typing Dictionary`. When pending edit suggestions exist outside import review, the page also shows `Suggested from edits` with `Add`, `Dismiss`, and `Clear suggestions`.
   - Models tab: unified **Speech Models** (`Speech Models · On this Mac` and, while any remain not-installed or corrupted, `Speech Models · Available to download`) covering the five curated models (`Qwen3-ASR 0.6B`, `Qwen3-ASR 1.7B`, `SenseVoice Small`, `Parakeet TDT 0.6B v2`, `Nemotron 3.5 Streaming 0.6B`) with `Quality`, `Speed`, and on-disk `Size` readouts, `Use Model` or a noninteractive `Active` checkmark, `Download` / `Redownload` / `Retry Download` / `Cancel` / `Retry Load`, managed-only `Uninstall` (AX name `Uninstall <model>`, opening an inline confirmation card with `Cancel` and `Confirm Uninstall`); followed by **Text Models · Cloud BYOK** with `Add Connection` (opens the inline NSH cloud BYOK editor with OpenRouter first-class preset, OpenAI, DeepSeek, Gemini, and Custom OpenAI-Compatible presets, one-click recommended model chips, `Connection name` / `Base URL` / `Model ID` / masked `API Key` inputs, `Protocol` menu for OpenAI-Compatible or Anthropic Claude, `Save` and `Cancel`) and `Manage…` (AX name `Manage connection: <name>`) offering `Use` or `Stop Using`, `Edit…`, `Test` and `Delete`
   - Permissions & Privacy tab: `Recheck Permissions` under `System permissions`, `Open Settings`, `Open Accessibility`, `Local-first boundary` (`Audio stays on this Mac`), and `Cloud text authorization overview` with `Open Smart Organization` and `Revoke All Cloud Authorizations`
   - Read switches as `AXCheckBox` (`AXSwitch`, value 0/1), selection menus as `AXComboBox`. Use the rail to return to Voice Input.
   - Menu bar status item: `AXMenuBarItem [help="ChimeIn"]`. Verify [live language switching](./features/window-and-menubar.md) under `语言 / Language` with both languages and Follow System.
4. Shortcut buttons under Dictation start with `Push to talk:` and `Hands-free dictation:`. Capture and clear them [inline](./features/dictation-and-hud.md) in the main window. `Add Connection` / `Edit…` under Models opens the inline NSH cloud BYOK editor directly inside the main window. Native AppKit windows (`Add Term`, `Practice`, `Cross-App Setup`) open as separate windows under the same `$PID`. Discover their `window_id` with `cua-driver call list_windows "{\"pid\":$PID,\"session\":\"$SESSION\"}"`, then fill fields and click `Add` / `Cancel` via `element_token`.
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
