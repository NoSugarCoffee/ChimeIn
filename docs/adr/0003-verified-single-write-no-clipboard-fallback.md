---
status: accepted
---

# ADR-0003: Verified Single Write With Safe Clipboard Fallback

ChimeIn inserts dictated text through capability-verified host delivery at most once per session without ever synthesizing `⌘V`, and automatically copies failed or unconfirmed non-secure transcripts to the local clipboard (`CurrentHostOnly`) while keeping a non-blocking 5-minute in-memory backup slot so users can immediately paste with `⌘V` instead of clicking the menu bar.

## Direct Delivery & Capability Rules

- **Generic capability routing (no per-app patches):** Select IMK inline (`Route::Inline`), Accessibility `AXSelectedText` (`Route::Direct`), multiline web/Electron `CGEvent` (`Route::Web`, segmenting `\n` with `Shift+Return` so chat/ProseMirror composers insert a soft line break without submitting), or `Route::Unicode` strictly from runtime Accessibility capabilities.
- **Tolerate Chromium/Electron `AXSelectedTextRanges` failures:** When `AXSelectedTextRange` succeeds and `AXSelectedTextRanges` returns a non-`Success` `AXError` (such as `-25200` `Failure`), keep the valid single caret instead of rejecting capture; still reject true multi-cursor selections or conflicting ranges.
- **Single-line vs. terminal safety:** Collapse `\n` runs to a single space for native single-line controls, reject dangerous control characters (`\0`, `\x1b`, `\t`, bare `\r`, `\u{7f}`, private-use keycodes) everywhere, and never send raw Return/Enter to terminals or single-line fields.
- **Permit window aligned with post-processing:** Local-only sessions keep the 5-second post-release write permit; sessions with an authorized LLM post-processing call (8-second HTTP timeout) use a 12-second write permit.

## Safe Auto-Copy Fallback & Strict Boundaries

When direct insertion does not complete for any non-secure reason—including non-editor focus, capture/target rejection, focus/click/key/input-source interruption, unsupported control characters, permit expiry, 60-second duration cap, or unconfirmed readback (`Uncertain`)—ChimeIn copies the final processed text to the local pasteboard with readback verification and keeps the 5-minute in-memory recovery slot as backup:

- **Non-editor focus (confirmed):** `Copied · Ready to paste` / `已复制，可直接粘贴`
- **Direct write did not occur:** `Not inserted · Copied (⌘V to paste)` / `未能直接写入，已复制到剪贴板（⌘V 粘贴）`
- **Write unconfirmed (`Uncertain`):** `Unconfirmed · Copied (check field before pasting)` / `写入未确认，已复制（粘贴前请核对输入框）`
- **Pasteboard write itself failed:** Retains the 5-minute menu-bar draft and displays `Copy failed · Draft kept for 5 min` / `复制失败 · 草稿保留 5 分钟`.
- **Never synthesize `⌘V`:** Automatic paste is strictly forbidden so ChimeIn never writes into the wrong window or duplicates text.

Auto-copy is strictly forbidden in exactly five boundaries:
1. **Secure Input / Password Field:** `IsSecureEventInputEnabled()`, `AXSecureTextField` (role or subrole), or `AXProtectedContent == true` blocks capture/delivery and never touches the clipboard.
2. **User Cancelled (`Esc`):** Never copies cancelled utterances.
3. **Empty / Whitespace-only (`SilentExit`):** Never touches the clipboard.
4. **Screen Lock / App Quit (`Key::Purge`):** Purges in-memory recovery slots without touching the clipboard.
5. **Direct Insertion Succeeded (`Receipt::Entered`):** Text is already in the target editor; the user's existing clipboard is preserved.

## Live Preview Arbitration

Live Preview separates revisable IMK pre-edit composition (`setMarkedText`, throttled to 150 ms for external ChimeIn input method hosts so web and Electron editors do not churn) from the single verified final commit (`insertText`). Without an active IMK lease—or if inline `Begin` fails before any marked text is written—live captions render only in the floating HUD. Final delivery uses the verified single-write non-inline route only after cancellation, target revalidation, and confirmation of a safe non-inline route; if no safe route exists, ChimeIn auto-copies the non-secure final text and keeps the 5-minute backup draft. Once marked text has been written to the host, mid-session invalidation never falls back to a second write route; it cancels, reports unconfirmed delivery with safe clipboard copy, or reports protected-input denial when secure input becomes active.

## Considered Options
- **Synthetic `⌘V` paste fallback:** Risks writing into the wrong window after focus switches or duplicating text when readback is delayed.
- **Draft-only menu-bar copy without auto-copy:** Protects the clipboard on failures, but forces users to click the menu bar whenever a host editor rejects direct insertion.
- **Verified single write + safe local auto-copy fallback without `⌘V` (chosen):** Inserts directly when verified, eliminates menu-bar click friction on non-secure failures, never synthesizes paste, and preserves all five security and hygiene boundaries.
