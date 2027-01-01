# Window lifecycle and menu bar

Window lifecycle ensures ChimeIn behaves like a resident macOS menu-bar voice input utility: closing the main window hides it without killing the dictation engine, reopening from the menu bar brings back the real `ChimeIn` window (never a blank white host window), and secondary surfaces (`Practice`, `Cross-App Setup`, and `ChimeIn Inline` IMK helper) operate cleanly.

## Sub-features

- `window-version` shows the full macOS app version prefixed with `v` at the bottom right of Settings in both languages.
- `window-menubar-identity` displays `ChimeIn` (never `__ChimeInHost__`) in the macOS menu bar and shows the G-M3 B status icon in the system tint.
- `window-language` switches the interface between Simplified Chinese, English and the system default immediately, preserving the active page, Practice editor and recording.
- `window-close-hide-reopen` hides the main window on close press while keeping the process alive, and restores the rendered `ChimeIn` window cleanly from the menu bar without any blank white window.
- `window-practice` opens the native AppKit Practice window for testing inline composition and dictation delivery locally.
- `window-cross-app-and-inline` opens the Cross-App Setup modal and verifies the nested `ChimeIn Inline.app` IMK helper server initializes cleanly.
- `window-navigation` opens each Settings tab directly and via secondary links.

## How to get to it (user POV)

- Click the red close button on the `ChimeIn` main window to hide it to the menu bar.
- Click the `ChimeIn` icon in the macOS menu bar and choose `Open ChimeIn Settings…`.
- Open the ChimeIn status item and choose `语言 / Language` → `简体中文`, `English` or `Follow System` / `跟随系统`.
- Choose `Practice` during setup or choose `Show Help` under `Dictation Help` after setup. `Cross-App Setup` stays on Voice Input. Navigate via the five tab buttons (`Voice Input`, `Smart Organization`, `Dictionary`, `Models`, `Permissions & Privacy`) or the `Speech model` menu, `Add Text Model →` / `Switch Model →` / `Configure`, and `Open Smart Organization`. Use the `Voice Input` rail button to return.
- Run `ChimeIn Inline.app/Contents/MacOS/ChimeInInline --verify-server` from a terminal.

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh doctor "$RUN_DIR"` reports `DOCTOR OK`.

- **Check the Settings footer.** In separate `CHIMEIN_LANG=en` and `CHIMEIN_LANG=zh-Hans` runs, capture each Settings page at 700 and 560 pt wide and at 480 × 420 pt with `verify-chimein.sh capture "$RUN_DIR" "$WID" "$RUN_DIR/artifacts/window-and-menubar/footer-$PAGE-$CHIMEIN_LANG-$WIDTH.png"`. Compare `verify-chimein.sh cli "$RUN_DIR" --version` with `ChimeIn <package.version>` from `apps/macos/Cargo.toml`. Require exactly one readable `v<package.version>` in the footer and AX static text, including any prerelease suffix. Check for five unclipped navigation labels and no milestone or build number. Verify that the version alone sits at the bottom right, aligned with the panels’ right edge. Scroll the page and check that the footer stays fixed without covering content. Tab and Shift-Tab must skip it.
- **Verify menu bar identity.** Inspect `get_window_state` on the main window. The application menu bar item reads `AXMenuBarItem "ChimeIn"` (never `"__ChimeInHost__"`) and the status item `AXMenuBarItem [help="ChimeIn"]` is present. Capture the status item on light and dark menu bars. At 18 pt, check for an open C, three separate bars (shortest on the left, tallest in the middle), transparent margins and no dot, colored tile or clipping.
- **Check the language menu.** Start with a fresh `CHIMEIN_LANG=en` run. Save `cp "$RUN_DIR/data/preferences.json" "$RUN_DIR/artifacts/before.json"`. Use `cua-driver call get_window_state "{\"pid\":$PID,\"window_id\":$WID,\"session\":\"$SESSION\",\"include_screenshot\":false}"` and fresh AX tokens for each action. Open the owned status item → `语言 / Language`. Require exactly one checkmark on `Follow System`, plus enabled `简体中文` and `English` items. Inspect AX names and checkmark values on each reopen.
- **Switch while editing.** Enter `Lisa API 123` in Practice, select part of it and leave the window open. Select `Permissions & Privacy` in Settings. Choose `简体中文`, reopen the menu and check `打开 ChimeIn 设置…`, `退出 ChimeIn`, `跟随系统` and the check on `简体中文`. Expect `权限与隐私`, `重新检查权限`, the Chinese app Edit menu and `ChimeIn · 听写练习` without changing page, editor contents or selection. Choose `English` → `简体中文` twice. Check the same surfaces and translated AX labels in each language. Capture both windows via `verify-chimein.sh capture "$RUN_DIR" "$WID" "$RUN_DIR/artifacts/window-and-menubar/$STEP.png"` with fresh IDs. Inspect both languages for clipping at 700 × 620 and at a narrower width.
- **Check active dictation.** On `Voice Input`, if setup is finished, open `Dictation Help` and choose `Show Help` first; then choose `Play Sample`, change language during playback and capture the HUD with `verify-chimein.sh hud-capture "$RUN_DIR" "$RUN_DIR/artifacts/window-and-menubar/sample.png"`. Check that Cancel remains available until completion, progress copy follows the language and recovery retains the original text. Never request microphone access for this check.
- **Verify persistence.** Leave Chinese selected. Close Settings, switch to English while hidden and reopen via `Open ChimeIn Settings…`. Confirm the same tab in English, then select Chinese again. Run `jq .ui_language "$RUN_DIR/data/preferences.json"` and expect `"zh-Hans"`. Compare `jq -S 'del(.ui_language)' "$RUN_DIR/data/preferences.json"` with the same command on `before.json`. Require identical model, microphone, shortcut, translation and privacy values. Quit only the owned app, verify its PID exited, then rerun `CHIMEIN_LANG=en verify-chimein.sh launch "$RUN_DIR"` and doctor without cleanup. Expect Chinese and its checkmark despite the English fallback. Select `跟随系统` and confirm English returns and the field disappears. Repeat with English saved and a Chinese fallback.
- **Force a failed save.** With an idle disposable profile only, run `mkdir "$RUN_DIR/data/preferences.json.tmp"`, choose a different language and reopen the status menu. Require `Could not save language` or `无法保存语言设置`, unchanged JSON and the previous language and checkmark. Run `rmdir "$RUN_DIR/data/preferences.json.tmp"` and retry successfully. Run `./apps/macos/test-native.sh` for the isolated AppKit action and checkmark regression when a foreground menu would interfere with the user.
- **Open and verify Practice window.** On the `Voice Input` tab, click `AXButton (Practice)` during setup. For N036–N038, reproduce the save failure by creating a directory at `preferences.json.tmp` before Finish Setup. Require a visible error and an unchanged file, remove the empty directory and retry. After `Finish Setup`, verify the saved completion bit and restart. Confirm the status menu has no Practice item in either language and `Voice Input` shows neither Practice nor Play Sample. Expand `Dictation Help` and open Practice. Verify this leaves preferences unchanged. Repeat with an older profile where `onboarding_completed` is false and no pending marker exists. Run `cua-driver call list_windows "{\"pid\":$PID,\"session\":\"$SESSION\"}"` — a second window (`ChimeIn · Practice` / `ChimeIn · 听写练习`) appears under the same `$PID`. Capture its screenshot to `$RUN_DIR/artifacts/window-and-menubar/practice.png` and close the Practice window cleanly.
- **Close main window and confirm process stays alive.** Click the main window's close button (`AXButton` close control) via `cua-driver`. Confirm `kill -0 "$PID"` still exits `0` (app stayed alive in the menu bar) and `list_windows` no longer shows the main window on screen.
- **Reopen from menu bar and prove no white screen.** Click `AXMenuBarItem [help="ChimeIn"]`, verify the menu alone opens, then choose `Open ChimeIn Settings…`, wait 0.5 s, and run `verify-chimein.sh doctor "$RUN_DIR"` + `verify-chimein.sh capture "$RUN_DIR" "$WID" "$RUN_DIR/artifacts/window-and-menubar/reopened.png"`. Visually inspect `reopened.png` to confirm the full Material 3 `ChimeIn` UI is rendered (zero blank white 700×620 host window).
- **Verify nested IMK helper.** Run `.agents/skills/verify-chimein/scripts/verify-chimein.sh verify-inline "$RUN_DIR"` and save stdout to `$RUN_DIR/artifacts/window-and-menubar/inline-server.log`. Exit code is `0` and stdout prints `ChimeInInline IMKServer initialized; ChimeInInputController loaded`.

- **Drive all case IDs.** Run `python3 "$VERIFY/scripts/cases.py" window-and-menubar` or select any ID above in the [case matrix](../cases.csv). Follow [fixture setup, evidence and teardown](../RUNBOOK.md) for **every** row of this feature, including failure paths.

## Gotchas

- Pressing the menu bar status item (`AXMenuBarItem [help="ChimeIn"]`) may momentarily activate ChimeIn in the foreground; keep cleanup safe and never stop a shared `cua-driver` daemon.
- `Cross-App Setup` opens an `NSAlert` modal; dismiss it with `Done` or `Cancel` before continuing, and do not click `Install ChimeIn Inline` during isolated verification runs unless you intend to touch `~/Library/Input Methods/`.
- If `Practice` is left open when quitting, `verify-chimein.sh cleanup "$RUN_DIR"` terminates the owned `$PID` cleanly.
