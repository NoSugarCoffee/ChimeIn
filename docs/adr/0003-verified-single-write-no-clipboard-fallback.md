---
status: accepted
---

# ADR-0003: Verified Single Write Without Silent Clipboard Fallback

ChimeIn inserts dictated text through capability-verified host delivery at most once per session, and keeps failed or uncertain transcripts in a non-blocking 5-minute in-memory recovery slot instead of silently copying to the clipboard or retrying via `⌘V`.

A macOS shortcut activated without an editor may have the local clipboard as its sole destination. Accessibility must confirm absent focus or a recognized non-text control at activation and through finalization. Check the clipboard generation, consume the session permit once and confirm readback before reporting success. Never synthesize Paste. An unsupported target, failed write or missing receipt cannot select this destination.

Live Preview separates revisable IMK pre-edit composition (`setMarkedText`, throttled to 150 ms for external `ChimeIn Inline` hosts so web and Electron editors do not churn) from the single verified final commit (`insertText`). Without an active IMK lease—or if inline `Begin` fails before any marked text is written—live captions render only in the floating HUD and final delivery uses the verified single-write non-inline route. Once marked text has been written to the host, mid-session invalidation never falls back to a second write route; it cancels or reports `Uncertain` with a 5-minute draft.

## Considered Options
- **Clipboard paste (`⌘V`) / copy-on-failure (common in dictation tools, including Google Eloquent):** Works across most apps initially, but silently overwrites whatever the user had in their clipboard and risks duplicate insertions when an editor's write confirmation is delayed.
- **Blocking confirmation modal on failure:** Protects the clipboard, but interrupts the user from immediately dictating the next sentence.
- **Target-verified single write + non-blocking recovery (chosen):** Preserves the clipboard during editor delivery, prevents wrong-window or duplicate commits after focus changes, and allows an immediate next utterance while keeping the failed draft accessible from the menu bar.

## Consequences
- Requires per-editor capability and readback verification on macOS (e.g., TextEdit, Chrome, Feishu) rather than a single blind paste shortcut.
- Users who want clipboard transfer on failure must explicitly click Copy.
