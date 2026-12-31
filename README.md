# ChimeIn

**A model-agnostic, local-first, AI-native input platform — starting with reliable mixed-language dictation on macOS.**

Speak naturally anywhere you type, keep your shortcuts and personal dictionary across models and platforms, and stay in complete control of what stays local versus what reaches the cloud.

---

## Why ChimeIn

Most big-tech voice inputs lock you into one vendor's app and one model ecosystem. Most open-source dictation tools treat Chinese-English code-switching, focus-safe insertion, and cross-platform typing as afterthoughts.

ChimeIn separates the **input experience** from the **underlying models**:

```text
                        User Input Experience
               macOS            iOS            Android
                 │               │                │
                 └───────────────┼────────────────┘
                                 │
                            Input Core
       Shortcuts · Personal Dictionary · Safe Insertion · Recovery
                                 │
                 ┌───────────────┴───────────────┐
                 │                               │
       Speech Recognition Layer         Text Processing Layer
                 │                               │
        Local Qwen3-ASR / Fun-ASR        Local Gemma / Qwen
        Local Nemotron / Whisper         BYOK (OpenAI, Anthropic,
        Compatible local engines         OpenAI-compatible APIs)
```

### Core Pillars

1. **Model-Agnostic** — Swap speech recognition and text post-processing models independently without losing your shortcuts, dictionary, or editing workflow.
2. **Local-First & User-Controlled** — Audio stays on-device. Core dictation works fully offline with no account or API key. Cloud text processing is strictly opt-in via Bring Your Own Key (BYOK) with explicit per-feature consent and zero silent cloud fallback.
3. **Chinese-First Mixed-Language** — Built for real bilingual workflows (e.g., *"今天先不要 merge 这个 PR，等 Lisa 确认一下 API 的 backward compatibility 再说"*), preserving technical terms, names, numbers, and negation.
4. **Reliability Before Intelligence** — Target-verified single insertion, zero clipboard hijacking, non-blocking 5-minute draft recovery, and strict non-agent boundaries (ChimeIn writes text; it never answers questions or hits Send).
5. **Native Cross-Platform Direction** — macOS V1 works cleanly alongside your existing keyboard and IME; iOS and Android expand toward unified voice + typing.

---

## Documentation Map

### Product & Specifications
- **[Product Brief](docs/product/product-brief.md)** — Goal, core experience, design philosophy, non-goals, and success criteria.
- **[Feature Map & Evidence](docs/product/feature-map.md)** — 11 capability areas, full settings hierarchy, V1/V2/Future delivery scope, and local experiment summaries.
- **[Mac Dictation Specification (v2.0)](docs/product/mac-dictation-spec.md)** — Detailed macOS V1 product contract, interaction flows, engineering architecture, and release gates.

### Architecture & Decisions
- **[Architecture & Product Decisions](docs/architecture/decisions.md)** — Settled decisions covering positioning, model-agnostic layering, BYOK & iOS App Store compliance, Mac V1 stack, and mobile strategy.
- **[Cross-Platform Source Review](docs/architecture/cross-platform-review.md)** — Deep source-level evaluation of Handy, Dictus, OpenWhispr, MSIME, and UTUVO Type across macOS, iOS, and Android.

### Competitive Research & Benchmarks
- **[Competitive Landscape](docs/research/competitive-landscape.md)** — Synthesis of 80 products and capabilities across big tech, model-agnostic tools, and open-source clients, plus the 14-product head-to-head trial plan.
- **[Google AI Edge Eloquent Review](docs/research/google-eloquent-review.md)** — Deep comparison against our primary Mac benchmark and verification plan.
- **[Mac Settings Study](docs/research/mac-settings-study.md)** — Accessibility-tree UI study of Doubao IME and Handy settings design.

### Verification & Design
- **[Mac Acceptance Register](docs/verification/mac-acceptance-register.csv)** — 120 release test cases (`M01`–`M120`) covering sessions, editors, setup, lifecycle, shortcuts, and non-agent boundaries.
- **UI Concept Mockups** — [Adaptive Dictation Flow](docs/design/mac-dictation-adaptive.png) · [Cross-Platform Settings](docs/design/mac-dictation-adaptive-settings.png)

---

## Current Status & Next Milestone

| Track | Status | Next Step |
|---|---|---|
| Product Spec & Architecture | Settled for Mac V1 | Freeze any updates from head-to-head trials |
| Competitive & OSS Research | Complete (80 entries + source reviews) | Execute live 20–30 utterance mixed-language benchmark against Eloquent, Spokenly, Handy, OpenWhispr, and WeChat/Feishu |
| macOS V1 Engineering | Prototype validated (`0.5.4` fixed-text delivery across TextEdit, Chrome, Feishu) | Implement onboarding, in-app model downloads, custom shortcut recording, non-blocking recovery, and pass `M01`–`M120` |
| iOS & Android | Strategy defined, deferred past Mac V1 | Prototype iOS warm-engine keep-alive and Android voice-only IME handoff on physical devices |
