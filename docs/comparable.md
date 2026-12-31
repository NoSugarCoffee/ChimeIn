# Competitive Feature Comparable & Where ChimeIn Can Win

**Snapshot:** December 2026

This document distills our competitive, open-source, and local benchmark research into one side-by-side comparable: **who does what well, where existing tools break real workflows, and where ChimeIn has room to outperform them.**

---

## 1. What We Researched (4 Tracks)

1. **Big-Tech IMEs & Voice Apps** — Google AI Edge Eloquent, WeChat IME, Doubao IME, Qianwen IME, Tencent Chatterfly, NetEase Youdao Bug, and Feishu native voice → *to identify the UX ceiling and see where vendors lock users in.*
2. **Model-Agnostic / BYOK Tools** — Spokenly, Handy, OpenWhispr, and Shandianshuo → *to see how far existing "swap-your-own-model" voice tools have gone.*
3. **Open-Source Cross-Platform Codebases** — Handy, OpenWhispr, MSIME, and UTUVO Type → *to verify whether any single open-source base covers macOS + iOS + Android cleanly (conclusion: none does today).*
4. **Hands-On Local Benchmarks** — 20-utterance Chinese-English mixed speech, English grammar cleanup, Smart Organization, and host-editor insertion (TextEdit, Chrome, Feishu) → *to locate the real friction points (dropped English terms, wrong-field writes on focus change, clipboard takeover, and blocking error states).*

---

## 2. Feature Comparable Matrix (8 Real Contenders)

> Legend: `Yes` = verified in docs/package/source · `Partial / Unverified` = claimed or constrained, needs live test · `No` = absent or blocked by product model.

| Contender | Swap Models / BYOK | Offline Local | Chinese-English Mixed Speech | Safe Insertion (No Clipboard Hijack / Focus-Safe) | Desktop + Mobile Continuity | Open Source | Where It Wins (Bar to Match) | Where It Breaks Habits / Room to Beat |
|---|---|---|---|---|---|---|---|---|
| **[Google Eloquent](https://developers.google.com/edge/eloquent)** | No (locked to Gemma / Gemini) | Yes | Partial (Chinese added in `1.4.2`, mixed unverified) | Partial (Mac `1.6.3` copies to clipboard on failure) | No (iOS keyboard forthcoming; no Android) | No | **Free** + local Gemma 4 12B Voice Edit + auto personal dictionary | **Zero model choice / no BYOK**; failure overwrites clipboard; incomplete mobile story; not tuned for Chinese bilingual workflows |
| **[Spokenly](https://spokenly.app/docs/models)** | Yes (ASR & LLM split; multi-API + Ollama) | Yes | Partial (Western-first; mixed unverified) | Unverified | No (no Chinese Pinyin mobile keyboard) | No | **Closest to "Voice Orca"**: clean Dictation vs. AI Processing split + per-app Modes | Closed source; not Chinese-first; domestic host apps (e.g., Feishu) and mobile Chinese typing unaddressed |
| **[Handy](https://github.com/cjpais/Handy)** | Yes (local catalog + OpenAI/Anthropic post-process) | Yes | Yes (catalog includes Qwen3-ASR & Fun-ASR) | Partial (paste/clipboard oriented) | No (desktop only) | Yes (MIT) | **Strongest open local engine base**: process-isolated worker + strong Chinese ASR models | Rough developer-tool UX (sprawling settings, no inline caret preview, rough insertion/recovery); zero mobile apps |
| **[OpenWhispr](https://github.com/OpenWhispr/openwhispr)** | Yes (local + cloud + BYOK) | Yes | Partial (mobile Android lacks local Chinese) | Unverified | Partial (iOS keyboard + Android floating mic) | Yes (MIT) | Clean multi-provider registry and model-specific prompt profiles | Heavy Electron desktop shell; mixed mobile ratings (`3.6★` US App Store); Android floating mic feels bolted on |
| **[Shandianshuo](https://shandianshuo.cn/privacy-first)** | Yes (multi-model + BYOK) | Yes | Yes (Chinese-first) | Unverified | No (lacks unified 3-platform IME) | No | Rare domestic tool positioning around privacy + model choice | Closed black box; cross-platform cohesion and host insertion safety unverified |
| **WeChat / Doubao / Qianwen IME** | No (locked to vendor stack) | Partial (offline vs. cloud boundaries opaque) | Yes (strong) | Yes (inline real-time preview benchmark) | Yes (full 3-platform Pinyin + voice) | No | **UX benchmark** for Chinese code-switching, inline captions, and seamless mobile typing | **Zero model freedom / no BYOK**; opaque privacy/data routing; bundled IME bloat |
| **[Chatterfly](https://chatterfly.tencent.com/) / [Youdao Bug](https://bug.youdao.com/)** | No (locked to vendor stack) | Partial | Yes (strong) | Yes (built for domestic apps) | Yes (multi-platform + shared lexicon) | No | Product shape closest to unified voice + typing + shared dictionary | Completely closed vendor ecosystems; zero model or data sovereignty |
| **Feishu Native Voice** | No (Feishu-only) | No | Yes (colleague names & hotwords) | Yes (native in-app) | Feishu-only | No | Zero friction inside Feishu with org-aware name recognition | **Trapped inside one app** — useless in Chrome, IDEs, Terminal, Notes, or WeChat |

---

## 3. Where ChimeIn Has Room to Win

The market splits cleanly down the middle—and neither half satisfies demanding bilingual users:

- **Big-tech tools** (*WeChat, Doubao, Chatterfly, Google Eloquent*) feel polished, but **lock you into one vendor's models and opaque data rules**.
- **Model-agnostic tools** (*Spokenly, Handy, OpenWhispr*) give you model freedom, but **fail on everyday Chinese habits and native polish**—either closed/Western-first, rough developer UX, heavy Electron shells, or fragmented mobile experiences.

ChimeIn's opportunity is combining **four things no single contender gets right together**:

1. **Model Freedom Without Setup Pain ("Voice Orca")**
   Zero-config offline start out of the box; full separation of **Speech Recognition (ASR)** and **Text Processing (LLM)** for power users, with BYOK and explicit per-feature cloud consent (no silent cloud fallback).
2. **Chinese-First Mixed-Language Fidelity**
   Preserve English technical terms, names, numbers, and negation in bilingual speech instead of over-editing, dropping terms, or forcing manual language switches.
3. **Habit-Respecting Insertion & Recovery**
   Work cleanly alongside your existing keyboard/IME. Never hijack the clipboard on failure, never write into the wrong window after a focus change, and never block the next utterance when a prior draft fails.
4. **Native, Lightweight & Transparent**
   A fast native desktop experience (no Electron bloat) with open, inspectable privacy boundaries—and a clear path toward unified voice + typing on mobile.

---

## 4. Next Decisive Check (Before Heavy Build-Out)

Skip broad 80-app checklists. Run one focused live test across **5 benchmarks** (**Google Eloquent, Spokenly, Handy, WeChat IME, Feishu Voice**) on the same 20–30 bilingual utterances in **Feishu** and **Chrome**:

1. **Accuracy:** English term retention, names, numbers, and preserved negation (raw ASR vs. post-processed).
2. **Insertion & failure hygiene:** Mid-sentence dictation + focus switch mid-recording → verify zero wrong-field writes, zero duplicate commits, and untouched clipboard.
3. **Model switching (Spokenly / Handy):** Confirm how cleanly ASR and LLM swap without breaking shortcuts, dictionary, or offline fallback.
