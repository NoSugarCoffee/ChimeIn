---
status: accepted
---

# ADR-0001: Native macOS Shell Over Electron and Tauri WebView

ChimeIn's macOS client uses a native shell (**Rust + NSH + AppKit via objc2**) rather than Electron or a Tauri WebView UI.

## Considered Options
- **Electron (e.g., OpenWhispr):** Fast web iteration, but heavy resident memory footprint and indirect OS integration for non-activating floating panels, focus observation, and InputMethodKit.
- **Tauri WebView (e.g., Handy upstream UI):** Smaller than Electron, but still couples UI rendering to a WebView lifecycle and `AppHandle` orchestration when an input utility needs sub-frame, focus-safe native HUD panels.
- **Native Rust + NSH + AppKit via objc2 (chosen):** Direct AppKit access for non-activating overlays, Accessibility / InputMethodKit bridges, crisp macOS ergonomics, and Rust core state management without WebView overhead.

## Consequences
- UI work requires native Rust/NSH/AppKit discipline rather than HTML/CSS.
- Desktop UI code is not shared with mobile—acceptable because mobile requires native keyboard extensions regardless ([ADR-0004](0004-contracts-first-no-premature-cross-platform-sdk.md)).
