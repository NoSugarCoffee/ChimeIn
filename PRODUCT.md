# Product

<!-- impeccable:product-schema 1 -->

## Platform

adaptive

## Stack

delegated: Native macOS shell (Rust + NSH + AppKit via objc2) with Handy upstream `audio_toolkit` + `engine_supervisor` + `transcribe.cpp` (Metal); iPhone app (Rust + NSH, UIKit and AVFAudio via objc2, transcribe.cpp on CPU), optional system keyboard extension and recording control. Android InputMethodService remains future work.

## Users

Bilingual knowledge workers (starting with Chinese-first engineers, PMs, and builders on macOS) who dictate mixed Chinese and English messages, notes, and AI prompts across everyday work apps (Feishu, Chrome, IDEs, TextEdit) and switch seamlessly between voice and typing.

## Product Purpose

Make voice a natural, effortless, and reliable way to input text anywhere people type—preserving meaning, English technical terms, names, numbers, and negation while keeping the user in complete control of editing, insertion, and sending.

## Positioning

ChimeIn is a model-agnostic, local-first voice input platform ("Orca for voice input"): users keep one consistent input core (shortcuts, personal dictionary, target-verified single insertion, non-blocking draft recovery, explicit privacy controls) while freely choosing and swapping speech recognition (ASR) and text post-processing (LLM) models locally or via BYOK.

## Operating Context

- Used hundreds of times a day inside active work editors (light and dark environments: chat windows, browsers, IDEs, documents).
- Invisible when idle; active for 3–15 seconds per utterance; must never steal focus, corrupt the clipboard, or block the next utterance on failure.
- Works offline out of the box with local models; optional BYOK cloud text processing requires per-feature Privacy opt-in.

## Capabilities and Constraints

- **Confirmed:** Local-first offline dictation; decoupled ASR and text-processing layers; BYOK with per-feature cloud consent and zero silent cloud fallback; target-verified single insertion; non-blocking 5-minute failed draft recovery; strict non-agent boundary (produces editable text only, never answers questions or hits Send).
- **Platform constraints:** macOS native menu-bar app + floating HUD + settings window; iPhone offers tap-to-insert alongside Apple Pinyin, with explicit copy/paste for hosts that prohibit third-party keyboards; Android uses InputMethodService.
- **Open decisions:** Final embedded local LLM runtime (`llama.cpp` vs. MLX), optional BYOK cloud streaming ASR, and mobile codebase selection.

## Brand Commitments

- **Product name:** ChimeIn
- **Confirmed visual direction constraints:** Clean, cross-platform clarity that travels naturally across macOS, iOS, and Android (rejected: heavy retro hardware/knobs aesthetic; cautious about macOS-only glass idioms that break on Android). User wants elevated craft and refinement beyond flat basic wireframes, plus a distinctive ChimeIn logo.

## Evidence on Hand

- `docs/product-brief.md` — Goal, core experience, design philosophy, non-goals, and success criteria.
- `docs/feature-map.md` — Release-agnostic capability map, full settings architecture, and local experiment summaries.
- `docs/architecture.md` & `docs/adr/` — Deep-module seams, session state machine, data/privacy model, failure modes, and ADRs.
- `docs/comparable.md` — Competitive feature comparable across model-agnostic tools and vendor-locked ecosystems.
- `docs/mac-settings-study.md` — Accessibility-tree study of Doubao IME and Handy settings.

## Product Principles

1. Simplicity by default, powerful by choice (zero-config offline start; full model freedom when wanted).
2. Invisible when idle, delightful and legible when active.
3. Preserve user intent (faithful mixed-language text, names, numbers, and negation).
4. Local-first, cloud-optional, user-controlled (audio on-device; per-feature BYOK consent).
5. Reliability before intelligence (one verified delivery, automatic copy on macOS when no editor is focused, non-blocking recovery).

## Accessibility & Inclusion

- High legibility across light and dark host windows (≥4.5:1 text contrast).
- Full keyboard navigation and Reduced Motion fallbacks for recording/transcribing states.
- Clear bilingual Chinese + English typography without crowding.
