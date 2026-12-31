# Competitive Landscape & Benchmark Plan

**Snapshot:** December 2026 · **Coverage:** 80 products and platform capabilities across big-tech ecosystems, model-agnostic tools, open-source repositories (50 repos), and OS-native dictation.

> **Evidence boundary:** This document synthesizes public documentation, release notes, store metadata, and source-code inspection. Live head-to-head scoring across the 14 primary benchmarks is scheduled next and has not yet been executed.

---

## 1. Big-Tech Ecosystems (Vertically Integrated)

Big-tech vendors pair their own apps with their own models and system integrations. They compete on convenience and distribution, but lock users into one vendor's model and privacy stack.

| Vendor | Product | Key Capabilities to Benchmark | Overlap / Gap vs. ChimeIn |
|---|---|---|---|
| **Google** | [AI Edge Eloquent](https://developers.google.com/edge/eloquent) | Local ASR, local Gemma 4 12B Voice Edit, personal context dictionary, optional Gemini cloud, free on macOS/Windows/iOS. | **Primary Mac benchmark.** No BYOK; Chinese-English code-switching unverified; mobile keyboard still forthcoming; no Android release. See [Eloquent Review](google-eloquent-review.md). |
| **Tencent** | [Chatterfly](https://chatterfly.tencent.com/) | 4-platform coverage, Chinese-English mixed speech, voice commands, personal lexicon, dual voice + Pinyin keyboard. | High functional overlap across platforms; closed vendor model stack. |
| **Tencent** | [WeChat IME](https://z.weixin.qq.com/web/change-log/144) | macOS `2.0.0` inline real-time transcription + mixed Chinese/English/dialects; iOS `4.0.2` jump-free overlay (iPhone 15 Pro+ only). | Strongest domestic inline-preview reference; vendor-locked. |
| **NetEase** | [Youdao Bug (叭哥说)](https://bug.youdao.com/) | Cross-app dictation, Pinyin keyboard sharing personal dictionary, jump-free voice, failed-recording retry, cross-device history. | High product-shape overlap; closed ecosystem. |
| **ByteDance** | [Doubao IME](https://ime.doubao.com/pc) & [Feishu Voice](https://www.feishu.cn/hc/zh-CN/articles/360039394633) | Doubao: full IME + mixed speech + Smart Organization. Feishu: native in-chat dictation with colleague names, hotwords, and dedup. | Feishu native voice is a critical real-world baseline inside our primary target chat app. |
| **Alibaba** | [Qianwen IME](https://ime.qianwen.com/) & [CosyVoice IME](https://apps.apple.com/cn/app/id6774552649) | Real-time transcription, polishing, translation, term learning, self-correction cleanup, lists/tables. | Strong Chinese models; offline vs. server data paths need per-mode verification. |
| **Anthropic** | [Claude Quick Write](https://support.claude.com/en/articles/18981055-use-quick-write-in-claude-desktop) | Global hold-to-talk dictation into any app cursor + voice editing via Claude Desktop. | Tied to Claude Desktop & Anthropic cloud. |
| **Microsoft** | [Fluid Dictation](https://support.microsoft.com/en-au/accessibility/windows/voice-access/fluid-dictation) | On-device SLM real-time English grammar correction in Windows Voice Access. | Windows-only, English-focused. |
| **Zhipu / Baidu / Xiaomi / Huawei** | AutoTyper, Baidu IME, Super XiaoAi, Celia IME | Desktop/mobile LLM voice polishing, Fn trigger, translation, inline preview/replace. | Closed vendor stacks; test only where relevant to Chinese baseline. |

---

## 2. Direct Competitors: Model-Agnostic Input Platforms

Under ChimeIn's **"model-agnostic, local-first input platform"** positioning, our direct rivals are tools that let users swap ASR and text-processing models independently:

| Product | Configurable ASR | Configurable Text LLM | BYOK | Open Source | Strategic Takeaway |
|---|---|---|---|---|---|
| **[Spokenly](https://spokenly.app/docs/models)** | Yes (local + cloud) | Yes (OpenAI, Aliyun, Google, Volcano, Ollama, LM Studio) | Yes | Unverified | **Closest direct competitor.** Clean two-layer split (*Dictation* + *AI Processing*) plus per-app/trigger *Modes*. |
| **[Handy](https://handy.computer/docs/models)** | Yes (local + custom compatible) | Yes (OpenAI / Anthropic protocols) | Yes | MIT | **Our macOS upstream.** Strong local engine & catalog (including Qwen3-ASR / Fun-ASR); weak out-of-the-box Chinese UX and no mobile apps. |
| **[OpenWhispr](https://docs.openwhispr.com/guides/cloud-vs-local)** | Yes (local + cloud) | Yes | Yes | MIT | Strong provider registry & prompt profiles; Electron desktop and mixed mobile ratings (`3.6★` US App Store). |
| **[Shandianshuo (闪电说)](https://shandianshuo.cn/privacy-first)** | Yes | Yes | Yes | Unverified | Domestic Chinese competitor emphasizing privacy-first and configurable models. |
| **[Superwhisper](https://superwhisper.com/docs/billing/plans)** | Yes | Yes | Yes | Closed | Mature macOS/iOS UX and modes; paid subscription model. |
| **[TypeFree (灵言)](https://github.com/dengxuezhao/TypeFree)** | Yes | Yes | Yes | Open | Mac, Windows, Android; lacks official unified iOS client. |
| **[Dictus](https://github.com/getdictus/dictus-desktop)** | Local only | Local GGUF / Apple Intelligence / OpenAI / Anthropic | Yes | MIT | Handy fork + independent iOS/Android clients; weaker Chinese ASR than Handy upstream. See [Cross-Platform Source Review](../architecture/cross-platform-review.md). |

---

## 3. Where ChimeIn Differentiates

No single competitor combines all five commitments cleanly:

1. **Model-Agnostic without complexity** — One-click offline start for everyday users; independent ASR and post-processing model swaps + BYOK for power users.
2. **Strict Local-First Privacy Contract** — Audio stays on device; adding a key sends nothing; per-feature cloud consent; zero silent cloud fallback.
3. **Chinese-First Code-Switching** — Benchmarked on real bilingual sentences (Chinese grammar + English terms, names, numbers, and negation), not English-only accuracy.
4. **Insertion Reliability & Non-Blocking Recovery** — Target verification, zero clipboard takeover, immediate next utterance even with a pending failed draft.
5. **Native Cross-Platform Trajectory** — Native macOS shell first, expanding to seamless voice + typing on iOS and Android without vendor lock-in.

---

## 4. Head-to-Head Trial Plan (14 Primary Benchmarks)

Before major engineering investment beyond macOS V1 core, run matched live trials across the priority cohort:

- **Model-agnostic cohort:** Handy, Spokenly, OpenWhispr, Shandianshuo, Dictus.
- **Big-tech & host-native cohort:** Google Eloquent, WeChat IME, Chatterfly, Youdao Bug, Doubao IME, Qianwen IME, Feishu native voice, Wispr Flow, Claude Quick Write.

### Core Test Matrix
1. **Mixed-language fidelity (20–30 live utterances):** Score raw ASR and post-processed output separately for English term retention, names, numbers, and preserved negation.
2. **Host delivery safety (Feishu, Chrome, TextEdit):** Type prefix → dictate mid-sentence → continue typing; test focus switch mid-recognition, clipboard preservation, zero duplicate writes, and recovery speed.
3. **Model-switching & BYOK hygiene:** Swap ASR model while retaining shortcuts/dictionary; authorize cloud *only* for translation and verify grammar/dictation make zero network calls; simulate API failure and confirm clean fallback without data loss.
