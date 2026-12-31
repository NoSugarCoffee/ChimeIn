# ChimeIn

**A model-agnostic, local-first voice input platform — the "Orca" for voice input.**

Keep one consistent, habit-friendly input experience (shortcuts, dictionary, focus-safe insertion, privacy boundaries) while freely choosing and swapping your speech recognition (ASR) and text post-processing (LLM) models.

---

## Confirmed Direction

These are the core principles currently agreed upon for ChimeIn:

- **Model-Agnostic (Not Vendor-Locked):** Decouple the input layer from underlying models. Support local offline models out of the box plus flexible model switching and Bring Your Own Key (BYOK) for power users.
- **Local-First & Transparent Privacy:** Core dictation works offline on-device. Any cloud text processing is strictly opt-in and user-controlled.
- **Chinese-First Mixed-Language:** Optimize for natural Chinese + English technical speech (preserving English terms, names, numbers, and negation), rather than treating Chinese as an English-first afterthought.
- **Input Tool, Not a Voice AI Agent:** ChimeIn turns speech into editable text inside whichever app you are typing in. It never answers questions, runs autonomous tasks, or hits Send for you.
- **Cross-Platform Trajectory:** Start with a lightweight native desktop experience that works alongside your existing keyboard/IME, with a long-term path to unified voice + typing across desktop and mobile.

---

## Repository Map

| Document | Purpose | Status |
|---|---|---|
| **[docs/comparable.md](docs/comparable.md)** | Two-group **Feature Comparable** (Model-Agnostic / BYOK Tools vs. Vendor-Locked Ecosystem Products, one product per row) showing where ChimeIn can win. | Active |
| **[docs/drafts/](docs/drafts/README.md)** | Unreviewed long-form specs, acceptance cases, UI mockups, and deep-dive research notes archived for selective review. | Draft / Unapproved |
