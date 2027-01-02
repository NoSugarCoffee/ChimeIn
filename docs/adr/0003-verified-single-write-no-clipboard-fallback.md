---
status: accepted
---

# ADR-0003: Verified Single Write Without Silent Clipboard Fallback

ChimeIn inserts dictated text through capability-verified host delivery at most once per session, and keeps failed or uncertain transcripts in a non-blocking 5-minute in-memory recovery slot instead of silently copying to the clipboard or retrying via `⌘V`.

A macOS shortcut activated without an editor may have the local clipboard as its sole destination. Accessibility must confirm absent focus, or a focused control that is not an editor, at activation and through finalization. The desktop, web areas, message lists, read-only text and other non-editable surfaces qualify. Standard text roles, secure fields, explicitly editable hosts and writable web areas stay editors. Read-only character counts, collapsed selections and settable flags that Chromium reports on buttons or layout groups are not editor evidence. Destination identity is the process, focused accessibility elements, input source and document; a changing window title does not void the destination. The same rule applies when ChimeIn itself is frontmost and the practice field is not focused. Check the clipboard generation, consume the session permit once and confirm readback before reporting success. Never synthesize Paste. An unsupported target, failed write or missing receipt cannot select this destination.

Live Preview separates revisable IMK pre-edit composition (`setMarkedText`, throttled to 150 ms for external ChimeIn input method hosts so web and Electron editors do not churn) from the single verified final commit (`insertText`). Without an active IMK lease—or if inline `Begin` fails before any marked text is written—live captions render only in the floating HUD. Final delivery uses the verified single-write non-inline route only after cancellation, target revalidation, and confirmation of a safe non-inline route; if the field still holds marked text, focus changed, or no safe route exists, ChimeIn retains a 5-minute draft instead. Once marked text has been written to the host, mid-session invalidation never falls back to a second write route. It cancels, reports `Uncertain` with a 5-minute draft, or reports protected-input denial when Accessibility becomes unavailable.

## Considered Options
- **Clipboard paste (`⌘V`) / copy-on-failure (common in dictation tools, including Google Eloquent):** Works across most apps initially, but silently overwrites whatever the user had in their clipboard and risks duplicate insertions when an editor's write confirmation is delayed.
- **Blocking confirmation modal on failure:** Protects the clipboard, but interrupts the user from immediately dictating the next sentence.
- **Target-verified single write + non-blocking recovery (chosen):** Preserves the clipboard during editor delivery, prevents wrong-window or duplicate commits after focus changes, and allows an immediate next utterance while keeping the failed draft accessible from the menu bar.

## Consequences
- Requires per-editor capability and readback verification on macOS (e.g., TextEdit, Chrome, Feishu) rather than a single blind paste shortcut.
- Users who want clipboard transfer on failure must explicitly click Copy.
