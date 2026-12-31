# Cross-Platform Source Review

**Snapshot:** December 2026 · **Scope:** Source-level evaluation of open-source voice input projects spanning macOS, iOS, and Android.

**Summary recommendation:** **Zero open-source projects qualify as a drop-in three-platform base today.** Retain **Handy upstream** as the macOS engine base, study post-processing/provider orchestration from **OpenWhispr**, and treat **MSIME (水杉)** as the reference architecture if unified mobile Pinyin + voice becomes a hard requirement.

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
| **[OpenWhispr](https://github.com/OpenWhispr/openwhispr)** | MIT | Electron desktop | Keyboard extension (App Store US `3.6★`, 20 ratings) | Floating overlay mic (`android/beta`, Play `1K+`) | **Strong post-processing & provider registry reference.** Heavy Electron coupling (`audioManager.js` ~9k lines); Android lacks Pinyin IME integration. |
| **[MSIME (水杉)](https://github.com/metasequoiaime/msime)** | GPL-3.0-only | Native IME + voice | Keyboard extension (TestFlight) | Full IME + spacebar voice (beta) | **Closest to unified 3-platform Pinyin + voice.** Shared Rust engine + X-ASR hotwords, but GPL-3.0-only and iOS distribution constrained by lexicon licensing. |
| **[UTUVO Type](https://github.com/mickyyang-1407/utuvo-type)** | MIT (code) | Menu-bar dictation (`AXAdapter`) | Voice + Pinyin/EN keyboard (App Store CN/TW, tiny rating base) | Voice + Pinyin/Zhuyin/EN IME (Play `10+`) | Worth watching for mobile voice+Pinyin switching, but very small public adoption sample. |
| **Type4Me / Voquill / Voca / AI Dictation / opennib** | MIT / AGPL-3.0 | Desktop hotkey dictation | Keyboard extensions (mixed maturity / TestFlight) | Voice IME or floating overlay | Architecture references only; insufficient 3-platform maturity or Chinese Pinyin support. |

---

## 3. Deep Dive: Handy, OpenWhispr & MSIME Boundaries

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

## 4. Cross-Platform Validation Protocol

Before locking any mobile engineering base, run the same end-to-end task on physical macOS, iOS, and Android devices:

1. In a blank draft, type *"周五"*, dictate *"和 Lisa 确认 API"*, manually edit `Lisa` → `Liza`, then dictate *"下午三点"*.
2. Execute once from a cold companion app and once within an active warm session.
3. Measure: app-switch count, where the first character appears, release-to-editable latency, and whether manual edits survive.
4. Leave an uncommitted Pinyin composition active, hold-to-talk and cancel, and verify zero accidental commits.
