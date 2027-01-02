---
status: accepted
---

# ADR-0005: Unified IME Architecture With `librime` on macOS and iOS

ChimeIn unifies everyday Chinese/English typing and local voice dictation inside its own macOS InputMethodKit input source and iOS Keyboard Extension, backed by a shared Rust `TypingEngine` seam using `librime` and an `Apache-2.0` base dictionary, while preserving on-device audio, verified single-write delivery, and native platform boundaries.

## Decisions

### 1. Shared Rust `TypingEngine` Seam With `librime` and an `Apache-2.0` Dictionary
- Define a platform-agnostic `TypingEngine` trait in `crates/chimein-core` shared by macOS and iOS, exposing key feeding, pre-edit state, candidate selection, language toggling, and `PersonalDictionary` term merging into typing candidates.
- Use **`librime` (`BSD-3-Clause`)** as the Pinyin/Chinese typing engine behind a minimal C ABI (`rime_api.h`) Rust FFI adapter, paired with **`rime-pinyin-simp` (`Apache-2.0`)** as the bundled slim dictionary.
- Allow users to optionally import their own Rime dictionaries locally on device.
- **Hard license boundary:** Never bundle `GPL-3.0` dictionaries (specifically `rime-ice`) in the repository or app bundles so the MIT repository and Apple App Store distribution remain license-clean.

### 2. macOS Input Method Bundle (`ChimeIn.app`), Pure Rust Candidate Panel, and Inline Voice Preview
- Ship the product as the standard Input Method bundle at `/Library/Input Methods/ChimeIn.app` (`com.chimein.inputmethod.chimein`). macOS lists an input method only when the bundle identifier contains `.inputmethod.`. Display names are `茶米输入法` in Simplified Chinese and `ChimeIn` in English. A `.pkg` installs that path. Local verification may copy the same bundle to `~/Library/Input Methods/ChimeIn.app`.
- Keep `apps/macos/src/bin/inline.rs` (pure Rust + `objc2`) as the light IMK process `ChimeInIME`: daily Chinese/English typing, `Shift` toggling, and a non-activating `NSPanel` candidate window using [`DESIGN.md`](../../DESIGN.md) tokens. The input-method menu opens the native NSH settings window, checks dictation permissions, and switches Chinese/English.
- The host process `chimein` in the same bundle owns the global dictation shortcut, NSH settings, and `--transcribe-worker` isolation ([ADR-0002](0002-handy-worker-isolation-with-transcribe-cpp.md)). Starting the IMK process starts the host in the background when it is not already running.
- Share `setMarkedText` / `insertText` between Pinyin typing composition and inline voice live preview inside the IMK controller, with single-owner arbitration over marked text so starting dictation deterministically finalizes or clears active typing pre-edit and hides the candidate panel.
- Keep `TypingEngine` in the IMK process for sub-frame keystroke latency while keeping ASR isolated in the host process.
- Complement—without replacing—[ADR-0003](0003-verified-single-write-no-clipboard-fallback.md): inline `setMarkedText` composition applies when ChimeIn's IMK owns an eligible field, while terminals, canvas editors, secure fields, non-IMK contexts, and any failed inline `Begin` handshake gracefully fall back to ADR-0003's floating HUD preview, verified single-write delivery, and 5-minute non-blocking recovery path.
- Preserve `~/Library/Application Support/com.chimein.macos/` and the existing Keychain items. Postinstall never clears those stores.

### 3. iOS Keyboard Extension (`RequestsOpenAccess = YES`), Light Base App, and On-Demand ASR Download
- Respect iOS platform boundaries: keep microphone capture and local ASR inference in the host app while keeping the Keyboard Extension lightweight (strictly under the ~50–70 MB extension memory ceiling, without linking NSH or `transcribe.cpp`) for 26-key Pinyin/English typing (`librime` + slim `Apache-2.0` dictionary) and `UITextDocumentProxy.setMarkedText`. Perform Rime schema compilation and deployment in the host app so the extension opens prebuilt dictionary artifacts read-only.
- Enable `RequestsOpenAccess = YES` on the iOS Keyboard Extension strictly for local App Group IPC with the host app, accompanied by explicit user-facing disclosure that audio never leaves the device and the keyboard initiates zero network traffic.
- Replace bundling ~850 MB of ASR weights in the iOS base app with a lightweight base installer (~30 MB, immediately ready for offline Pinyin/English typing) plus on-demand local ASR model download (including lighter model tiers) via `ModelRegistry` upon first voice use.
- **Delivery order:** Execute in two phases—Phase 1 (macOS unified IMK) followed by Phase 2 (iOS unified keyboard and lightweight base app).

## Considered Options
- **Pure Rust `inputx-pinyin`:** Zero C++ build chain, but very early in maturity with a Wubi-first design that does not yet meet daily Chinese Pinyin quality expectations.
- **Fcitx5 / `libime` / SunPinyin / other GPL or LGPL engines:** Strong Chinese typing capabilities, but GPL/LGPL terms and static-linking constraints conflict with ChimeIn's MIT repository and iOS App Store distribution.
- **Apple system Pinyin engine:** Neither macOS (`IMKInputController` / TextInputSources) nor iOS (`UIInputViewController` / `UITextChecker`) exposes a public third-party API for system Pinyin composition.
- **Bundling `rime-ice` (`GPL-3.0`) with `librime`:** High out-of-the-box vocabulary coverage, but violates the MIT and App Store license boundary.
- **iOS Keyboard Extension with `RequestsOpenAccess = NO` or bundled ~850 MB ASR weights:** Keeping `RequestsOpenAccess = NO` blocks bidirectional App Group IPC and keyboard-initiated voice triggers; keeping ~850 MB weights bundled makes an everyday typing keyboard too heavy to install and update; running ASR inside the extension violates Apple's ~50–70 MB memory ceiling and microphone restriction.
- **`librime` (`BSD-3-Clause`) + `rime-pinyin-simp` (`Apache-2.0`) behind `TypingEngine`, macOS Rust IMK + `NSPanel`, and iOS `RequestsOpenAccess = YES` + light base app (chosen):** Combines mature Pinyin typing, clean licensing, strict local-audio privacy, native platform ergonomics, and phased delivery.

## Consequences
- Build pipelines on macOS and iOS must cross-compile and statically link `librime` and its C++ dependencies behind a narrow Rust FFI boundary.
- iOS requires strict extension memory discipline (host-side Rime deployment, slim bundled dictionary, zero NSH/`transcribe.cpp` linkage) to stay safely below the ~50–70 MB Jetsam ceiling.
- iOS onboarding and Privacy settings must clearly disclose why `RequestsOpenAccess = YES` is requested (local App Group IPC only; zero network traffic; on-device audio only) and prompt users to download a local ASR model on first voice use while keeping offline typing available immediately.
- Preserves [ADR-0003](0003-verified-single-write-no-clipboard-fallback.md) invariants end to end: inline `setMarkedText` never weakens focus verification, single-write guarantees, or clipboard protection, and degrades cleanly to the HUD path whenever inline `Begin` fails or the host editor is unsupported.
- Follows [ADR-0004](0004-contracts-first-no-premature-cross-platform-sdk.md) by sharing only the Rust `TypingEngine` contract and `PersonalDictionary` integration in `crates/chimein-core` while keeping macOS (`IMKInputController` + `NSPanel`) and iOS (`UIInputViewController` + App Group IPC) shells native per platform.
