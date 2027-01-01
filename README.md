<h1 id="chimein" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/chimein-wordmark-dark.svg">
    <img src="assets/brand/chimein-wordmark-light.svg" width="315" alt="ChimeIn">
  </picture>
</h1>

<p align="center"><strong>English</strong> · <a href="README.zh-CN.md">简体中文</a></p>

<p align="center">
  <strong>Local-first, cloud-optional, model-neutral voice input for mixed Chinese and English.</strong><br>
  Audio stays on your Mac. Swap speech and writing models freely across vendors.
</p>

<p align="center">
  <kbd>Play Sample</kbd> → Qwen3-ASR on your Mac<br>
  今天先<strong>不要</strong>发布这个版本，等<strong>Lisa</strong>确认一下<strong>API</strong>，明天再决定要不要上线。
</p>

<p align="center">
  <a href="https://trychimein.com">Website</a> ·
  <a href="#why-chimein">Why ChimeIn</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="apps/macos/README.md">macOS guide</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="#repository-map">Docs</a>
</p>

Hold your shortcut and speak. Release to insert editable text at your cursor, then keep typing with your usual input method. ChimeIn only produces editable text—it never answers questions, runs commands, or presses Send.

## Why ChimeIn

ChimeIn is a model-agnostic, local-first voice input platform—the “Orca” for voice input. Swap speech recognition and text-processing models independently while keeping your shortcuts, personal dictionary, delivery guarantees, and privacy boundaries intact.

- **Local-First, Cloud-Optional.** Audio never leaves your Mac: speech recognition runs fully offline on Apple silicon with no account, subscription, or silent telemetry, and your personal dictionary stays on-device. When you want stronger Smart Organization, English proofreading, or explicit translation, opt in per feature inline in **Smart Organization** with your own BYOK cloud text model—off by default, bound to the active destination (changing provider, endpoint, or model requires fresh consent), with API keys stored exclusively in macOS Keychain and a read-only overview plus one-click revocation in **Permissions & Privacy**. Sent text may include dictionary-corrected terms (translation sends only the text before the trigger), while your dictionary and audio never leave the Mac. Saving a key sends nothing, and local failure never falls back to the cloud—you are neither forced into the cloud nor locked into local-only.
- **Model-Neutral Across Vendors.** Never locked into one AI vendor or one fixed runtime. Open model comparison from **Voice Input**, or compare and download SHA-256-verified local speech models in **Models**: use Alibaba Qwen **Qwen3-ASR 0.6B** for whole-sentence mixed Chinese–English accuracy, or switch to NVIDIA **Nemotron 3.5 Streaming 0.6B** with opt-in **Live Preview** (streaming may miss more English names and terms). Swap optional text-organization and translation backends freely in **Models → Text Models** too: offline local rules, local **Ollama / LM Studio**, or your own key (**BYOK**) for OpenAI-compatible endpoints (OpenRouter, DeepSeek, Gemini, OpenAI, etc.) or **Anthropic**.
- **Explicit Voice Commands, Safely Bounded.** Speak naturally and issue explicit text commands inline. After enabling **Translate on request** in **Smart Organization** and satisfying the active connection’s consent, end a sentence with a spoken trigger (“翻译一下” or “translate this”) to insert a clean translation directly into your app—only the text before the trigger is sent (which may include dictionary-corrected terms), and direct preceding negations (such as “不用翻译一下” or “don’t translate this”) or quoted mentions are ignored. Speak mid-sentence self-corrections (such as “不” / “不对” offline, or “算了” / “改用” with an optional text model) and numbered enumerations for automatic **Smart Organization**, or enable **English proofreading** while keeping Chinese verbatim. Strictly a writing and input tool—never an autonomous agent that runs shell commands, clicks UI, answers questions, or submits messages.
- **Fast & Native on Apple Silicon.** Rust-native app shell and product logic (`objc2` + Longbridge NSH) paired with local Metal ASR via `transcribe.cpp`—no Electron or heavy browser shell—reaching sub-second warm release-to-final medians on Apple silicon Metal with the shipped 0.6B models (179 ms for Qwen3-ASR 0.6B and 79 ms for Nemotron 3.5 in our [local benchmark](docs/feature-map.md#r3); CPU or larger models are slower), plus opt-in **Live Preview** with streaming models and a unified five-page Material 3 settings UI (**Voice Input**, **Smart Organization**, **Dictionary**, **Models**, **Permissions & Privacy**) with menu-bar EN/ZH switching. Aims to preserve Chinese speech, English technical terms, names, numbers, and negation (like “不要”, Lisa, and API above), backed by an on-device **Dictionary**, verified single writes across apps, one-time copy on confirmed non-text surfaces (**Copied · Ready to paste**), and 5-minute in-memory draft recovery without clobbering your clipboard or blocking the next utterance.
- **Cross-Platform Rust Architecture.** Built around shared Rust contracts and privacy boundaries with platform-specific Rust implementations—macOS runs the full `chimein-core` crate today, iOS is in progress with Rust recording/keyboard logic and shared model-registry verification, and Android is planned. See [Platform Status](#platform-status) below.

## Platform Status

Cross-platform roadmap built around shared Rust contracts and boundaries — **macOS**: Available now · **iOS**: Coming soon (in progress) · **Android**: Planned.

- **macOS (`0.9.0` · Available now)** — Active desktop build for Apple silicon (macOS 14+). Native Rust + Longbridge NSH + AppKit (`objc2`) app with local Metal inference (`transcribe.cpp`), shortcuts-first dictation, model comparison and downloads, bilingual writing tools, personal dictionary, bundled third-party notices, and an optional `ChimeIn Inline` helper. Built from source and verified on GitHub-hosted CI. See [CHANGELOG.md](CHANGELOG.md) and the [macOS guide](apps/macos/README.md).
- **iOS (Coming soon · in progress, iOS 18+)** — Development build built from source on Mac in Rust + NSH + UIKit/AVFAudio (`objc2`) with bundled on-device Qwen3-ASR 0.6B (CPU). Keyboard extension and recording/candidate handoff logic live in Rust (keeping Swift to minimal ActivityKit, AppIntents, and WidgetKit entry points). Dictate Mandarin with English terms, edit in place, and copy/paste—or share a short-lived candidate with the optional read-only App Group keyboard extension (one-time keyboard insertion and Control Center recording control still need real-device validation). Keep Apple Pinyin enabled. See the [iPhone guide](apps/ios/README.md).
- **Android (Planned · deferred)** — On the roadmap (planned `InputMethodService`; not yet implemented).

## Quick start

Build from source on **Apple silicon with macOS 14 or later**. You’ll need Xcode Command Line Tools, Rust 1.97 or later, and CMake. The first build fetches dependencies online.

The [packaging script](apps/macos/package.sh) also uses Apple’s Tingting voice for the sample and local Silero VAD v6.2 F32 weights. If it can’t find the weights, place the [pinned weights file](https://github.com/cjpais/Handy/blob/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src-tauri/resources/models/silero-vad-v6.2-F32.gguf) at `apps/macos/out/silero.gguf`.

From the repository root, [build the app](apps/macos/README.md#build--package) and open it.

```sh
(cd apps/macos && ./package.sh)
open apps/macos/out/ChimeIn.app
```

1. In **Models**, download **Qwen3-ASR 0.6B** if needed and make it active (you can also compare speech models from **Voice Input**).
2. In **Voice Input**, choose **Play Sample** to transcribe the sentence above without microphone access or an API key.
3. Set **Hold to speak** in **Voice Input**. Open **Practice** (or **Try dictation** under **Test & Cross-App**), hold the shortcut, and allow microphone access when prompted. After **Finish Setup**, find Practice and Play Sample in **Dictation Help**.
4. To dictate in other apps, use **Cross-App Setup** to enable Accessibility.

## Repository Map

- **Code** · [Native macOS app and Inline helper](apps/macos/README.md) (Rust, NSH, AppKit via objc2, Metal) · [iPhone development build](apps/ios/README.md) (Rust, NSH, UIKit via objc2, CPU) · [Platform-independent Rust core](crates/chimein-core/)
- **Releases & product** · [Changelog](CHANGELOG.md) · [Product principles](PRODUCT.md) · [Design system](DESIGN.md) · [Brand assets](assets/brand/) · [Product brief](docs/product-brief.md) · [Feature map](docs/feature-map.md)
- **Architecture** · [Session lifecycle and privacy](docs/architecture.md) · [Architecture decisions](docs/adr/)
- **Research** · [Comparable tools](docs/comparable.md) · [macOS settings study](docs/mac-settings-study.md)
- **macOS specifications** · [Dictation and recovery](docs/mac-v1-spec.md) · [Native implementation](docs/mac-v1-tech-spec.md) · [Writing tools and consent](docs/mac-v1.1-tech-spec.md) · [Acceptance tests](docs/mac-acceptance-register.csv)
- **License and credits** · [MIT license](LICENSE) · [Acknowledgments](ACKNOWLEDGMENTS.md) · [Upstream ledger](docs/upstream/HANDY_LEDGER.md) · [Third-party license notices for Handy and Longbridge NSH](THIRD_PARTY_NOTICES.md)

## Contributing

Bug reports, feature proposals, and pull requests are welcome. Read the [Contributing Guide](CONTRIBUTING.md) for project boundaries, local setup, and verification commands.
