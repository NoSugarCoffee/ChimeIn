---
status: accepted
---

# ADR-0003: Verified Single Write Without Silent Clipboard Fallback

ChimeIn inserts dictated text through capability-verified host delivery at most once per session, and keeps failed or uncertain transcripts in a non-blocking 5-minute in-memory recovery slot instead of silently copying to the clipboard or retrying via `⌘V`.

## Considered Options
- **Clipboard paste (`⌘V`) / copy-on-failure (common in dictation tools, including Google Eloquent):** Works across most apps initially, but silently overwrites whatever the user had in their clipboard and risks duplicate insertions when an editor's write confirmation is delayed.
- **Blocking confirmation modal on failure:** Protects the clipboard, but interrupts the user from immediately dictating the next sentence.
- **Target-verified single write + non-blocking recovery (chosen):** Preserves the user's clipboard, prevents wrong-window or duplicate commits after focus changes, and allows an immediate next utterance while keeping the failed draft accessible from the menu bar.

## Consequences
- Requires per-editor capability and readback verification on macOS (e.g., TextEdit, Chrome, Feishu) rather than a single blind paste shortcut.
- Users who want clipboard transfer on failure must explicitly click Copy (or opt into an explicit preference later).
