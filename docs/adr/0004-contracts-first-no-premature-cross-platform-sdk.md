---
status: accepted
---

# ADR-0004: Contracts First, No Premature Cross-Platform SDK

ChimeIn keeps native platform shells per OS and shares data contracts, personal lexicon schemas, and cross-platform test cases first, rather than building a unified cross-platform UI or runtime SDK upfront.

## Considered Options
- **Single cross-platform framework / shared runtime SDK from day one:** Appears DRY, but macOS (child-process supervisor + Accessibility/IMK), iOS (sandboxed Keyboard Extension + Companion App IPC), and Android (`InputMethodService`) have fundamentally incompatible OS lifecycles. Premature abstraction creates shallow pass-through wrappers.
- **Adopt an existing 3-platform open-source codebase (e.g., MSIME or OpenWhispr):** MSIME is `GPL-3.0-only` with iOS lexicon distribution constraints; OpenWhispr couples desktop to Electron and uses an Android floating overlay rather than a Pinyin-friendly IME.
- **Contracts first, extract Rust core after second host (chosen):** Delivers a fast, native macOS product first while keeping `SessionEngine`, lexicon format, and test fixtures portable once a second platform is validated on physical hardware.

## Consequences
- Initial platform-specific glue is written natively per OS.
- Mobile engineering base selection remains an explicit open decision until physical-device validation of typing → dictating → editing completes.
