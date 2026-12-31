# ChimeIn — Architecture Decisions

This document captures the architectural boundaries, platform invariants, and macOS stack decisions for ChimeIn, along with choices explicitly kept open.

---

## 1. System Layering

ChimeIn separates the **native input experience** from **pluggable speech and text models**:

```text
Host Shell (macOS: Swift/AppKit + NSH  |  iOS: Keyboard + App  |  Android: IME)
  └── Owns focus, permissions, shortcuts, audio lifecycle, and target field identity
        │
Session & Delivery Core
  └── Owns session ID, cancellation, target snapshot, single-write permit, and recovery
        │
  ├── Speech Recognition Layer (ASR)
  │     └── Capability-described backends (local/streaming/hotwords/languages)
  └── Text Processing Layer (LLM)
        └── Sits between raw final transcript and verified delivery (local LLM / BYOK)
```

---

## 2. Core Architectural Invariants

### Native Hosts Own Input; Core Owns Sessions
- Each platform's native host owns focus verification, permissions, shortcut capture, recording lifecycle, and final text insertion.
- Every partial result, final transcript, and async post-processing result carries a unique **session ID**.
- Late callbacks arriving after cancellation or focus loss are discarded.
- **At most one write per session:** If target identity, marked range, or delivery confirmation cannot be verified, ChimeIn does not retry via a second route and never silently overwrites the clipboard. Failed drafts stay locally recoverable without blocking the next utterance.

### Decoupled ASR, Text Processing, and Display
- **Model vs. display separation:** Each ASR backend declares its capabilities (engine, model ID, languages, native streaming support, hotwords, local vs. cloud). Users choose between Wave and Live Preview; if the selected model lacks native streaming, the UI stays in Wave mode honestly and never fakes live text or silently replaces streaming prefixes with a second batch model.
- **Independent text processing:** Grammar cleanup, Smart Organization, and explicit translation hook cleanly between the raw final transcript and verified host delivery, with cancellation spanning both recognition and post-processing.
- **BYOK privacy boundary:** Audio stays on-device by default. Saving or testing a BYOK key transmits no user content. Each cloud-capable text feature requires separate opt-in in Privacy, and local failures never trigger silent cloud fallbacks.

### Share Contracts First, Not a Premature Cross-Platform SDK
- Keep native shells per platform; never force desktop subprocess management onto mobile or wrap all platforms in one heavy UI runtime.
- Share data contracts, personal lexicon format, and cross-platform regression test cases first. Extract a small shared Rust core library only after a second host platform is validated.

---

## 3. macOS Stack Decisions

| Layer | Decision | Notes |
|---|---|---|
| **Desktop Shell** | **Native macOS shell (Rust + NSH + Swift/AppKit)** | Avoids Electron / Tauri WebView weight and gives direct control over focus, overlays, and menu-bar lifecycle. |
| **Audio & Local Inference** | **Handy upstream `audio_toolkit` + `engine_supervisor` + `transcribe.cpp` (Metal)** | Keeps model loading and inference isolated in a child process (crash recovery, timeout, CPU fallback) while keeping an explicit ASR capability abstraction for additional engines later. |
| **Text Delivery (Dual Path)** | **Accessibility insertion (default) + optional InputMethodKit inline source** | Default path works seamlessly alongside the user's existing IME; optional InputMethodKit source enables caret-level marked-text preview when supported. |
| **BYOK Text Protocols** | **OpenAI-compatible and Anthropic Messages APIs** | Strictly for opt-in text post-processing; credentials stored in Keychain and separated from per-feature Privacy permissions. |

---

## 4. Open Decisions (Deferred Until Validated)

| Topic | Current Stance | What Unlocks a Decision |
|---|---|---|
| **Optional Cloud Streaming ASR (BYOK)** | Audio stays strictly on-device by default; cloud ASR is not committed yet. | Explicit decision on whether opt-in BYOK cloud streaming ASR (e.g., Volcano / OpenAI Realtime) fits the privacy promise without confusing users. |
| **Mobile Engineering Base (iOS & Android)** | macOS ships first; no mobile codebase is locked in yet. MSIME (`GPL-3.0-only`) serves as a reference only. | Physical-device validation of typing → dictating → editing in one field on iOS and Android, plus license and App Store review checks. |
| **Local LLM Runtime for Text Processing** | Deferred past core dictation. | Benchmarks comparing local model quality, latency, and memory footprint for mixed-language cleanup and proofreading. |
