# Window lifecycle and menu bar

Window lifecycle ensures ChimeIn behaves like a resident macOS menu-bar voice input utility: closing the main window hides it without killing the dictation engine, reopening from the menu bar brings back the real `ChimeIn` window (never a blank white host window), and secondary surfaces (`Practice`, `Cross-App Setup`, and `ChimeIn Inline` IMK helper) operate cleanly.

## Sub-features

- `window-milestone` shows one `Milestone 1.1` badge beside ChimeIn in Settings in both languages.
- `window-menubar-identity` displays `ChimeIn` (never `__ChimeInHost__`) in the macOS menu bar and installs the Balanced Arch Chime status bar icon.
- `window-close-hide-reopen` hides the main window on close press while keeping the process alive, and restores the rendered `ChimeIn` window cleanly from the menu bar without any blank white window.
- `window-practice` opens the native AppKit Practice window for testing inline composition and dictation delivery locally.
- `window-cross-app-and-inline` opens the Cross-App Setup modal and verifies the nested `ChimeIn Inline.app` IMK helper server initializes cleanly.

## How to get to it (user POV)

- Click the red close button on the `ChimeIn` main window to hide it to the menu bar.
- Click the `ChimeIn` icon in the macOS menu bar and choose `Open ChimeIn Settings…` (or `Open Practice Window`).
- Choose `Practice` or `Cross-App Setup` on the `Dictation` tab.
- Run `ChimeIn Inline.app/Contents/MacOS/ChimeInInline --verify-server` from a terminal.

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh doctor "$RUN_DIR"` reports `DOCTOR OK`.

- **Check the Settings header.** In separate `CHIMEIN_LANG=en` and `CHIMEIN_LANG=zh-Hans` runs, capture the main window at 700 and 560 pt wide with `verify-chimein.sh capture "$RUN_DIR" "$WID" "$RUN_DIR/artifacts/window-and-menubar/header-$CHIMEIN_LANG-$WIDTH.png"`. Inspect each screenshot and AX tree for one readable `Milestone 1.1` badge beside ChimeIn and five unclipped navigation buttons. Compare `verify-chimein.sh cli "$RUN_DIR" --version` with the macOS package version. Only the CLI reports SemVer here.
- **Verify menu bar identity.** Inspect `get_window_state` on the main window. The application menu bar item reads `AXMenuBarItem "ChimeIn"` (never `"__ChimeInHost__"`) and the status item `AXMenuBarItem [help="ChimeIn"]` is present.
- **Open and verify Practice window.** On the `Dictation` tab, click `AXButton (Practice)`. Run `cua-driver call list_windows "{\"pid\":$PID,\"session\":\"$SESSION\"}"` — a second window (`Practice` / `练习输入框`) appears under the same `$PID`. Capture its screenshot to `$RUN_DIR/artifacts/window-and-menubar/practice.png` and close the Practice window cleanly.
- **Close main window and confirm process stays alive.** Click the main window's close button (`AXButton` close control) via `cua-driver`. Confirm `kill -0 "$PID"` still exits `0` (app stayed alive in the menu bar) and `list_windows` no longer shows the main window on screen.
- **Reopen from menu bar and prove no white screen.** Click `AXMenuBarItem [help="ChimeIn"]` (or invoke `Open ChimeIn Settings…`), wait 0.5 s, and run `verify-chimein.sh doctor "$RUN_DIR"` + `verify-chimein.sh capture "$RUN_DIR" "$WID" "$RUN_DIR/artifacts/window-and-menubar/reopened.png"`. Visually inspect `reopened.png` to confirm the full Material 3 `ChimeIn` UI is rendered (zero blank white 700×620 host window).
- **Verify nested IMK helper.** Run `.agents/skills/verify-chimein/scripts/verify-chimein.sh verify-inline "$RUN_DIR"` and save stdout to `$RUN_DIR/artifacts/window-and-menubar/inline-server.log`. Exit code is `0` and stdout prints `ChimeInInline IMKServer initialized; ChimeInInputController loaded`.

## Gotchas

- Pressing the menu bar status item (`AXMenuBarItem [help="ChimeIn"]`) may momentarily activate ChimeIn in the foreground; keep cleanup safe and never stop a shared `cua-driver` daemon.
- `Cross-App Setup` opens an `NSAlert` modal; dismiss it with `Done` or `Cancel` before continuing, and do not click `Install ChimeIn Inline` during isolated verification runs unless you intend to touch `~/Library/Input Methods/`.
- If `Practice` is left open when quitting, `verify-chimein.sh cleanup "$RUN_DIR"` terminates the owned `$PID` cleanly.
