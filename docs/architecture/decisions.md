# Architecture & Product Decisions

**Status:** Active baseline · **Scope:** ChimeIn (macOS V1 + Cross-Platform Direction)

This document captures the settled product, architecture, privacy, and platform decisions that govern ChimeIn.

---

## 1. Product Positioning: Model-Agnostic, Local-First Input Platform

**Decision:** Position ChimeIn as a **model-agnostic, local-first input platform** rather than a single-vendor AI dictation app.

- **Separation of concerns:** Users keep one consistent input core (shortcuts, personal dictionary, target-verified insertion, recovery, privacy rules) while independently configuring the **Speech Recognition** layer and the **Text Processing** layer.
- **Four distinct levels of model flexibility:**
  1. *Built-in curated models* — Tested local models selectable by language, device, speed, and accuracy.
  2. *Local weights import* — Supported only when matching verified architecture, tokenizer, quantization, and inference runtime.
  3. *BYOK cloud text services* — Verified per protocol; chat completion endpoints are never conflated with streaming ASR endpoints.
  4. *Engine adapters* — New inference runtimes require explicit framing, VAD, streaming partial, finalization, and cancellation adapters.
- **Zero-config default:** First-time users never need to choose a model, write a prompt, or supply an API key to dictate accurately offline.

---

## 2. Hard Product Boundaries (Non-Goals)

**Decision:** ChimeIn helps people write editable text. It is **never** a voice AI agent.

- Spoken questions, imperatives, and reminders (e.g., *"Remind me at three"*, *"Why is the build failing?"*) are inserted as text into the user's focused editor. ChimeIn never answers questions, executes tools, changes recipients, or simulates Return/Send.
- Text processors return proposed text only, with no tool execution or autonomous actions.
- Explicit voice commands are restricted to text-only transformations (with trailing *"翻译一下"* as the first V2 candidate for explicit translation).

---

## 3. Privacy, Local-First & BYOK Governance

**Decision:** Audio never leaves the device by default; cloud text processing is strictly opt-in, per feature, via BYOK.

- **On-device audio:** Core speech recognition runs locally and offline after model download.
- **Connection vs. permission separation:** Adding and testing an API key in *Connections* sends no user text. Each cloud-capable feature (e.g., English correction, Smart Organization, explicit translation) requires separate opt-in in *Privacy*.
- **No silent fallback:** A local model failure never triggers a cloud request. Removing a connection disables all dependent cloud features.
- **No clipboard hijacking:** Failed insertions never silently overwrite the user's clipboard. Recovery retains the latest failed draft for 5 minutes (independent of a 60-second success slot) and never blocks the next recording.

### iOS App Store Compliance for BYOK

iOS **allows** BYOK architecture when designed around three App Store review requirements:

1. **Explicit in-app disclosure & consent (Guideline 5.1.2(i)):** Before any text leaves the device to a third-party AI service—even using the user's own key—display an in-app prompt stating *what data is sent* and *to which provider/endpoint*, obtain explicit user permission, and match App Store privacy nutrition labels.
2. **Full out-of-the-box local utility (Guidelines 3.1.1 / 2.1 / 4.2):** Pure BYOK wrappers risk rejection as external activation keys or incomplete apps. Because ChimeIn works completely offline out of the box with local models, BYOK is strictly an optional advanced preference with zero external payment/top-up links in-app.
3. **Keychain & keyboard extension hygiene (Guideline 4.4.1):** Store API keys in iOS Keychain, always provide a system Next Keyboard (`advanceToNextInputMode`) button, use neutral copy (`Continue` / `Next`) before system permission sheets, and ensure basic local functionality never crashes when cloud access is off. *(Mainland China App Store distribution requires a separate regulatory review for cloud LLM endpoints.)*

---

## 4. macOS V1 Engineering Foundation

**Decision:** Build macOS V1 on **Handy upstream** paired with a **native macOS shell** (Rust + Swift) and **`transcribe.cpp` 0.6.0 (Metal)**. Do not fork Dictus desktop or migrate to Electron.

- **Why Handy upstream over Dictus desktop:**
  - Handy upstream's model catalog already includes **Qwen3-ASR** and **Fun-ASR**, both critical for Chinese-English mixed speech (absent in Dictus desktop).
  - Handy upstream's `chinese_script.rs` normalizes Simplified/Traditional Chinese by inspecting output text—handling mixed utterances even when detected as English—whereas Dictus only converts when a user manually locks a Chinese variant.
  - Handy's `audio_toolkit` and `engine_supervisor` cleanly isolate model loading and inference in a child process with timeout, crash recovery, and CPU fallback, without pulling in Tauri UI dependencies.
- **Model defaults for V1 (single recognizer per utterance):**
  - **Default (Accuracy-first batch):** Local **Qwen3-ASR 0.6B** (`7.6%` mixed error rate, `33/39` English terms retained, `179 ms` warm median finalization in internal 20-utterance bilingual tests).
  - **Optional Live Preview (Streaming):** Local **Nemotron 3.5** (`1.11 s` first visible text, `23.9%` mixed error rate, `14/39` English terms retained), offered strictly as an opt-in trade-off. Never silently replace streaming prefixes with a second batch model's output.
- **Hallucination mitigation:** Trim trailing audio **0.5 seconds after the last detected speech** (proven in Dictus's Whisper research to drop Chinese closing-phrase hallucinations from `5/15` to `0/15`) and add it to macOS regression tests.
- **Delivery contract:** Capability-based insertion (verified readback, single write permit per utterance, strict focus/caret ownership checks). No clipboard-based fallback that corrupts user data.

---

## 5. Cross-Platform Strategy (iOS & Android)

**Decision:** Ship macOS V1 first. Do **not** force a premature cross-platform shared core. Validate mobile interaction patterns on physical devices before committing to a mobile base.

- **No proven single-repo shared core:** Source review across Handy, Dictus, OpenWhispr, and MSIME confirms that desktop subprocess supervisors do not map directly to mobile keyboards, and Dictus itself writes Rust (desktop), Swift (iOS), and Kotlin (Android) independently. Share product contracts (terminology, recovery semantics, privacy boundaries), not premature cross-platform runtime wrappers.
- **iOS direction (adopt selectively from Dictus & MSIME):**
  - **Adopt:** Warm-engine background keep-alive—keyboard extension signals the companion app over IPC and only switches to the companion app if no response arrives within `500 ms`; user-configurable keep-alive timeout (default `10 min`, from immediate release to unlimited) with transparent microphone/battery notice.
  - **Reject by default:** Private-API method swizzling to auto-return to host apps (used in Dictus's `HostAppResolver.swift`). Fragile across iOS updates, carries App Review risk, and fails on apps like Safari and Claude; guide users to swipe back instead.
- **Android direction (validate voice-only IME first):**
  - Prioritize validating a **dedicated voice-only `InputMethodService`** (like Dictus's `DictusVoiceImeService`) invoked from the microphone key of users' existing Pinyin keyboards, writing text and automatically switching back. This avoids building a full Pinyin engine before validating voice demand.
  - Keep **MSIME (水杉)** as the reference architecture (GPL-3.0-only—study cleanly without copying into MIT code) if full integrated Pinyin + spacebar voice becomes mandatory on both mobile platforms.

---

## 6. Deferred Capabilities (Post-V1)

- **V2 experiments:** Context-aware Smart Organization (prose vs. list), reversible English light correction (separate from general cleanup), explicit trailing translation (`翻译一下`), Personal Dictionary with unambiguous aliases, and Connections/BYOK UI.
- **Future:** Permissioned learning from manual edits, mobile Pinyin + voice unified keyboard, and opt-in cross-device preference/vocabulary sync (excluding audio, transcripts, credentials, and cloud consent flags).
