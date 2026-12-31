# Google AI Edge Eloquent vs. ChimeIn

**31 December 2026** · Product comparison · macOS, iOS, and Android

**Decision.** Use Google AI Edge Eloquent as our primary Mac reference benchmark. A local transcription engine, configurable shortcut, floating transcript, and optional local polishing already exist together for free. The decisive test for ChimeIn on macOS is whether a Chinese-first speaker can dictate a mixed-language sentence into the right field, keep technical terms and negation intact, retain model choice, and continue typing without repairing the text.

---

## 1. What Is Established

- **macOS.** [Google's desktop announcement](https://developers.googleblog.com/bringing-gemma-4-12b-to-your-laptop-unlocking-local-agentic-workflows-with-google-ai-edge/) confirms customizable system-wide activation, offline file transcription, and local Voice Edit powered by Gemma 4 12B (including rewriting, summarizing, and translating selected text). This does not establish the size or accuracy of the speech recognizer.
- **iOS & iPadOS.** The [App Store version history](https://apps.apple.com/us/app/google-ai-edge-eloquent/id6756505519) lists Chinese among 15 dictation languages as of `1.4.2`. The listing describes offline use, cleanup, an editable dictionary, optional Google account context extraction, and optional cloud features. System keyboard support is still listed as forthcoming. Language listing alone does not establish mixed-language code-switching accuracy.
- **Availability.** The [official product page](https://developers.google.com/edge/eloquent) offers downloads for iOS, macOS, and Windows. No official Android release was verified. The FAQ still carries outdated English-only and desktop-planned statements; prefer dated release notes and shipped binaries.

---

## 2. Package Inspection (macOS `1.6.3`)

The [official Mac download](https://dl.google.com/eloquent-mac/eloquent_mac.dmg) was mounted read-only (not installed or launched).

- **Bundle:** `com.google.AIEdgeEloquent`
- **Version:** `1.6.3` (build `1.6.3.41.20261103`, minimum macOS `14.0`)
- **SHA-256:** `0f3165f61945c594aa658065f408f29c3cc67e110e3e02df04074583ea967aaf` *(vendor may replace the binary at the same URL)*

> These are interface-copy observations from the shipped bundle. They do not establish regional feature flags, defaults, permissions exercised at runtime, network traffic, or host compatibility.

| Area | Evidence in Shipped Package | Question to Test Live |
|---|---|---|
| **Activation & delivery** | Hold-and-release, double-tap, bottom floating bar, live transcript visibility, Accessibility access, direct insertion of polished text. | Does interim text appear at the caret in Chrome and Feishu, or only in the floating bar? |
| **Recovery** | `"Insertion Failed. Copied to Clipboard"`, an auto-copy preference, and history for original and polished text. | Does a failed insertion overwrite an existing clipboard item with auto-copy off? Can an uncertain write duplicate text? |
| **Languages** | Default language, favorites, language picker, and Chinese UI labels. | Can a speaker switch between Chinese and English twice in one sentence without touching the picker? |
| **Processing & models** | Skip polishing, local text processing (Gemma), and optional Gemini cloud cleanup. | Can users supply their own endpoint/key (BYOK) and restrict cloud access to translation only? No BYOK flow was found. |

---

## 3. Where ChimeIn Should Invest

| Phase | ChimeIn Contract | Evidence Required |
|---|---|---|
| **Mac V1** | Chinese-first mixed speech, faithful final text, optional live preview, model flexibility, and non-blocking recovery without clipboard takeover. | Count zero-edit insertions, term mistakes, lost negations, duplicate/wrong-target writes, and clipboard integrity on identical workloads. |
| **V2 Writing Tools** | Trailing *"翻译一下"* requests English for the preceding utterance; separate Connections setup from per-feature cloud consent. | Translate explicit requests while preserving quoted triggers and ordinary sentences; revoke consent without deleting the connection. |
| **Mobile Exploration** | Type a prefix, dictate the middle, and edit the ending within one workflow across iOS and Android. | Count app switches and manual transfers separately on iOS and Android. |

---

## 4. Minimum Decisive Benchmark

1. **Mixed-language accuracy.** Run the same 20-utterance bilingual set (where Qwen3-ASR 0.6B scored `7.6%` mixed error rate and `33/39` English terms retained). Score raw transcription and final polished output separately with identical inputs and scoring rules. Do not mix imported-file latency with live microphone latency.
2. **End-to-end host insertion.** In Chrome and Feishu (unsent drafts), type a prefix, dictate *"今天先不要发 PR，等 Lisa 确认 API v2，再约周五下午三点。"*, and type a suffix. Record zero-edit rate, release-to-verified-insertion latency, manual transfers, and meaning drift.
3. **Focus-change failure test.** Seed the clipboard with a harmless marker. Switch to another empty conversation mid-recognition, then finish. Verify zero unintended writes, zero silent retries/duplicates, preserved clipboard marker, clean draft retrieval, and immediate restart.
4. **Strategic gate.** If Eloquent matches our mixed-language accuracy and insertion reliability on macOS, double down on **model-agnostic BYOK flexibility**, **explicit privacy boundaries**, and **unified mobile keyboards** rather than competing on generic desktop polishing.

---

**Related:** [Product Brief](../product/product-brief.md) · [Feature Map](../product/feature-map.md) · [Mac Dictation Spec](../product/mac-dictation-spec.md) · [Competitive Landscape](competitive-landscape.md)
