<p align="left">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/chimein-lockup-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/chimein-lockup-light.svg">
    <img alt="ChimeIn" src="assets/brand/chimein-lockup-light.svg" height="44">
  </picture>
</p>

**A model-agnostic, local-first voice input platform — the "Orca" for voice input.**

Keep one consistent, habit-friendly input experience (shortcuts, dictionary, focus-safe insertion, privacy boundaries) while freely choosing and swapping your speech recognition (ASR) and text post-processing (LLM) models.

---

## Confirmed Direction

- **Model-Agnostic (Not Vendor-Locked):** Decouple the input layer from underlying models. Support local offline models out of the box plus flexible model switching and Bring Your Own Key (BYOK) for power users.
- **Local-First & Transparent Privacy:** Core dictation works offline on-device. Any cloud text processing is strictly opt-in and user-controlled.
- **Chinese-First Mixed-Language:** Optimize for natural Chinese + English technical speech (preserving English terms, names, numbers, and negation), rather than treating Chinese as an English-first afterthought.
- **Input Tool, Not a Voice AI Agent:** ChimeIn turns speech into editable text inside whichever app you are typing in. It never answers questions, runs autonomous tasks, or hits Send for you.
- **Cross-Platform Trajectory:** Start with a lightweight native desktop experience that works alongside your existing keyboard/IME, with a long-term path to unified voice + typing across desktop and mobile.

---

## Repository Map

| Document | Purpose | Status |
|---|---|---|
| **[macOS releases](docs/release.md)** | Version changes, candidate builds, distribution approval and rollback. | Active |
| **[apps/macos/](apps/macos/README.md)** | Native macOS V1 app (`ChimeIn.app` + `ChimeIn Inline.app`, Rust + NSH + Swift/AppKit + `transcribe.cpp` Metal). | Active |
| **[crates/chimein-core/](crates/chimein-core/)** | OS-agnostic pure Rust core (`SessionEngine`, `RecoveryStore`, `ModelRegistry`, `SpeechRecognizer`, `TextProcessor`, `Preferences`, `i18n`). | Active |
| **[PRODUCT.md](PRODUCT.md)** | Product identity, target platforms, core user loops, and boundary rules. | Active |
| **[DESIGN.md](DESIGN.md)** | Adaptive Material 3 Expressive design system (Light & Dark), Balanced Arch Chime brand mark rules, color tokens, and surface contracts. | Active |
| **[assets/brand/](assets/brand/)** | Master brand SVGs (Light, Dark, Monochrome template, Horizontal lockups) and rasterized PNG app icons (`512px`, `1024px`). | Active |
| **[docs/product-brief.md](docs/product-brief.md)** | Goal, core experience, design philosophy, non-goals, and success criteria. | Active |
| **[docs/feature-map.md](docs/feature-map.md)** | Release-agnostic capability map, full settings architecture, and supporting experiment evidence. | Active |
| **[docs/architecture.md](docs/architecture.md)** | System architecture design: deep modules & seams, session state machine, data/privacy lifecycle, failure modes, and testability plan. | Active |
| **[docs/adr/](docs/adr/)** | Architecture Decision Records (`ADR-0001`–`ADR-0004`) capturing hard-to-reverse trade-offs. | Active |
| **[docs/comparable.md](docs/comparable.md)** | Two-group **Feature Comparable** (Model-Agnostic / BYOK Tools vs. Vendor-Locked Ecosystem Products, one product per row) showing where ChimeIn can win. | Active |
| **[docs/mac-settings-study.md](docs/mac-settings-study.md)** | Accessibility-tree settings study of Doubao IME and Handy. | Active |
| **[docs/mac-v1-spec.md](docs/mac-v1-spec.md)** | Active macOS V1 milestone specification (Lean V1 local dictation + pluggable seams, bilingual `zh-Hans`/`en`, M3 visual contract, V1.1 roadmap boundary). | Active |
| **[docs/mac-v1-tech-spec.md](docs/mac-v1-tech-spec.md)** | Detailed macOS V1 technical implementation spec (repo topology, concurrency model, C-ABI & Unix socket IPC contracts, schemas, packaging, test matrix). | Active |
| **[docs/mac-v1.1-tech-spec.md](docs/mac-v1.1-tech-spec.md)** | macOS V1.1 technical spec (Writing Tools, Personal Dictionary, Keychain BYOK Connections, fail-closed per-feature Privacy consent). | Active |
| **[docs/mac-acceptance-register.csv](docs/mac-acceptance-register.csv)** | 120-case macOS acceptance test matrix (`M01–M114` V1 gates; `M115–M120` V1.1 & mobile). | Active |
| **[docs/upstream/HANDY_LEDGER.md](docs/upstream/HANDY_LEDGER.md)** | Upstream attribution and sync ledger for MIT-licensed modules from `cjpais/Handy` and pinned `longbridge/nsh`. | Active |
| **[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)** | Open-source license notices (`cjpais/Handy`, `longbridge/nsh`). | Active |
