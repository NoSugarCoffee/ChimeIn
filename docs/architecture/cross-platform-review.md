# Cross-Platform Source Review

**Snapshot:** December 2026 · **Scope:** Source-level evaluation of open-source voice input projects spanning macOS, iOS, and Android.

**Summary recommendation:** **Zero open-source projects qualify as a drop-in three-platform base today.** Retain **Handy upstream** as the macOS engine base, borrow mobile interaction patterns and App Store lessons from **Dictus**, study post-processing/provider orchestration from **OpenWhispr**, and treat **MSIME (水杉)** as the reference architecture if unified mobile Pinyin + voice becomes a hard requirement.

---

## 1. Selection Criteria

1. **True cross-app text delivery** on macOS, iOS, and Android (excluding in-app-only recorders, remote controllers, or roadmap-only claims).
2. **Verifiable open-source client code and licenses** across all three platforms (model-only or SDK-only open source excluded).
3. **Public reliability and store evidence** evaluated per platform separately (small rating counts, TestFlight links, or GitHub stars alone do not prove daily-driver maturity).
4. **Mobile failure modes tracked explicitly:** cold-start app switches, first-word clipping, lost commits, overwriting manual edits, and microphone release.

---

## 2. Candidate Matrix

| Project | License | macOS | iOS | Android | Public Maturity & Verdict |
|---|---|---|---|---|---|
| **[Handy](https://github.com/cjpais/Handy)** | MIT | Tauri/Rust desktop + `transcribe.cpp` | — | — | **Selected macOS upstream.** Clean `audio_toolkit` & `engine_supervisor` isolation, Qwen3-ASR & Fun-ASR catalog, text-based Simplified/Traditional normalization. |
| **[Dictus](https://github.com/getdictus/dictus-desktop)** | MIT (3 repos) | Handy fork (Rust) | Swift keyboard + companion app (App Store US `2.1.0`, 3 ratings) | Kotlin full keyboard + voice-only IME (GitHub beta) | **High architectural value for mobile.** Proves Handy-to-3-platform trajectory, but no shared core and weaker Chinese support than Handy upstream. |
| **[OpenWhispr](https://github.com/OpenWhispr/openwhispr)** | MIT | Electron desktop | Keyboard extension (App Store US `3.6★`, 20 ratings) | Floating overlay mic (`android/beta`, Play `1K+`) | **Strong post-processing & provider registry reference.** Heavy Electron coupling (`audioManager.js` ~9k lines); Android lacks Pinyin IME integration. |
| **[MSIME (水杉)](https://github.com/metasequoiaime/msime)** | GPL-3.0-only | Native IME + voice | Keyboard extension (TestFlight) | Full IME + spacebar voice (beta) | **Closest to unified 3-platform Pinyin + voice.** Shared Rust engine + X-ASR hotwords, but GPL-3.0-only and iOS distribution constrained by lexicon licensing. |
| **[UTUVO Type](https://github.com/mickyyang-1407/utuvo-type)** | MIT (code) | Menu-bar dictation (`AXAdapter`) | Voice + Pinyin/EN keyboard (App Store CN/TW, tiny rating base) | Voice + Pinyin/Zhuyin/EN IME (Play `10+`) | Worth watching for mobile voice+Pinyin switching, but very small public adoption sample. |
| **Type4Me / Voquill / Voca / AI Dictation / opennib** | MIT / AGPL-3.0 | Desktop hotkey dictation | Keyboard extensions (mixed maturity / TestFlight) | Voice IME or floating overlay | Architecture references only; insufficient 3-platform maturity or Chinese Pinyin support. |

---

## 3. Deep Dive: Dictus Source Review

Dictus consists of three MIT-licensed repositories maintained primarily by a single developer (`dictus-desktop`, `dictus-ios`, `dictus-android`).

| Dimension | Verified Source Behavior | Decision for ChimeIn |
|---|---|---|
| **Shared core** | None. Rust on desktop, Swift on iOS, Kotlin on Android—business rules re-implemented per platform. | Do not assume a shared core is free; share product contracts first. |
| **iOS continuous dictation** | Keyboard signals background companion app and only jumps to the companion app if there is no response within 500 ms ([`KeyboardState.swift`](https://github.com/getdictus/dictus-ios/blob/caae33787594125ac0dd99c9b0e35219fd654bf2/DictusKeyboard/KeyboardState.swift#L1361-L1375)). Companion app keeps audio warm for 10 min by default ([`WarmEngineTimeout.swift`](https://github.com/getdictus/dictus-ios/blob/caae33787594125ac0dd99c9b0e35219fd654bf2/DictusCore/Sources/DictusCore/WarmEngineTimeout.swift)), configurable from immediate release to unlimited. | **Adopt.** Cold start jumps once; warm session dictates in place with user-controlled timeout and transparent battery/mic disclosure. |
| **iOS auto-return to host app** | Swizzles a private iOS method to identify the host app ([`HostAppResolver.swift`](https://github.com/getdictus/dictus-ios/blob/caae33787594125ac0dd99c9b0e35219fd654bf2/DictusKeyboard/HostAppResolver.swift#L355-L383)) and opens its URL scheme ([`KnownAppSchemes.swift`](https://github.com/getdictus/dictus-ios/blob/caae33787594125ac0dd99c9b0e35219fd654bf2/DictusCore/Sources/DictusCore/KnownAppSchemes.swift#L105-L215)). Present in shipped App Store builds `1.9.0` and `2.1.0`; WeChat scheme is copied from another project and unverified; Safari and Claude cannot auto-return. | **Do not adopt by default.** High fragility across OS updates and App Review risk; instruct users to swipe back manually. |
| **Android entry point** | Offers a dedicated voice-only IME ([`DictusVoiceImeService.kt`](https://github.com/getdictus/dictus-android/blob/467da754c27fecf182bb5e4b1502f1fd3b667539/ime/src/main/java/dev/pivisolutions/dictus/ime/DictusVoiceImeService.kt#L55-L63)) triggered by another keyboard's mic key, recording via foreground service and auto-switching back after insertion. | **Validate first on Android.** Lets users keep their favorite Pinyin keyboard; test handoff compatibility across major Chinese keyboards. |
| **Chinese ASR & script normalization** | Internal benchmark used only 3 synthetic Chinese clips ([`report.md`](https://github.com/getdictus/dictus-ios/blob/caae33787594125ac0dd99c9b0e35219fd654bf2/docs/research/932-invented-closing-phrases/report.md)): Whisper Turbo `4.3%` CER, Small `25.3%`, Parakeet v3 unusable. Desktop lacks Qwen3-ASR / Fun-ASR and only normalizes Simplified/Traditional when manually selected ([`actions.rs`](https://github.com/getdictus/dictus-desktop/blob/3ad3dfe46d778c63a837301913590030482dbdf7/src-tauri/src/actions.rs#L522-L564)). | **Stay on Handy upstream** for macOS (`catalog.json` + [`chinese_script.rs`](https://github.com/cjpais/Handy/blob/main/src-tauri/src/chinese_script.rs)). Select mobile models with real bilingual recordings. |
| **Model configurability** | Local-only ASR; text post-processing supports local models, custom GGUF, Apple Intelligence, and OpenAI/Anthropic endpoints ([`llm.rs`](https://github.com/getdictus/dictus-desktop/blob/3ad3dfe46d778c63a837301913590030482dbdf7/src-tauri/src/managers/llm.rs#L116-L175), [`settings.rs`](https://github.com/getdictus/dictus-desktop/blob/3ad3dfe46d778c63a837301913590030482dbdf7/src-tauri/src/settings.rs#L544-L623)). | Borrow the clean separation between local ASR and configurable post-processing. |
| **Closing-phrase hallucinations** | Trimming audio `0.5 s` after the last speech activity cut Whisper Small Chinese hallucinations from `5/15` to `0/15` ([`README.md`](https://github.com/getdictus/dictus-ios/blob/caae33787594125ac0dd99c9b0e35219fd654bf2/docs/research/932-invented-closing-phrases/README.md)). | **Adopt** and include in macOS regression suite. |
| **App Store review lessons** | Real rejections documented in [`.planning/app-review-history.md`](https://github.com/getdictus/dictus-ios/blob/caae33787594125ac0dd99c9b0e35219fd654bf2/.planning/app-review-history.md): suspected undisclosed third-party AI transfer (`5.1.1(i)`/`5.1.2(i)`), directive mic button wording (`5.1.1(iv)`), missing Next Keyboard globe (`4.4.1`), and stalled-looking download progress (`2.1(a)`). | **Incorporate into iOS release checklist.** |

---

## 4. Deep Dive: Handy, OpenWhispr & MSIME Boundaries

### Handy (macOS Engine Reuse)
- **Cleanly reusable:** `audio_toolkit` (18 Rust files) and `engine_supervisor` (4 Rust files) have zero direct `tauri::` or `AppHandle` dependencies and compile cleanly standalone. Process isolation provides timeout, crash recovery, and Metal-to-CPU fallback.
- **Keep out of the native shell:** `TranscriptionManager` and Tauri action glue carry `AppHandle` and settings coupling.
- **Key refactoring point in ChimeIn:** Replace the binary `live: bool` switch between Nemotron and Qwen with a capability-described model descriptor, and insert a clean post-processing hook between raw final transcription and verified delivery (with cancellation spanning both stages).

### OpenWhispr (Post-Processing & Multi-Provider Reference)
- **Best reference for:** Provider registries (`inferenceProviders`), model-specific cleanup prompt profiles (`cleanupPromptProfiles`), and explicit distinction between native streaming vs. VAD-based rolling preview buffers.
- **Why not adopt as desktop base:** Tight Electron coupling (`audioManager.js` ~9,003 lines, `useAudioRecording.js` ~2,116 lines, ~193 `window.electronAPI` touchpoints); Android uses a floating overlay without local Chinese dictation coverage.

### MSIME / 水杉 (Mobile Unified IME Reference)
- **Best reference for:** Composing-range ownership verification on Android (`ImeVoicePreview.java`), iOS spacebar long-press conflict handling (`SpaceVoicePanelTests.swift`), and lexicon-to-ASR hotword injection (`hotwords.rs`).
- **Licensing boundary:** `GPL-3.0-only`. Keep evaluation strictly isolated from MIT codebases; audit lexicon/model licensing separately before any mobile distribution.

---

## 5. Cross-Platform Validation Protocol

Before locking any mobile engineering base, run the same end-to-end task on physical macOS, iOS, and Android devices:

1. In a blank draft, type *"周五"*, dictate *"和 Lisa 确认 API"*, manually edit `Lisa` → `Liza`, then dictate *"下午三点"*.
2. Execute once from a cold companion app and once within an active warm session.
3. Measure: app-switch count, where the first character appears, release-to-editable latency, and whether manual edits survive.
4. Leave an uncommitted Pinyin composition active, hold-to-talk and cancel, and verify zero accidental commits.
