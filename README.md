<h1 id="chimein" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/chimein-wordmark-dark.svg">
    <img src="assets/brand/chimein-wordmark-light.svg" width="315" alt="ChimeIn">
  </picture>
</h1>

<p align="center"><strong>English</strong> · <a href="README.zh-CN.md">简体中文</a></p>

<p align="center">
  <strong>Dictate in Chinese and English in the same sentence. Your audio stays on your Mac.</strong>
</p>

<p align="center">
  <kbd>Play Sample</kbd> → Qwen3-ASR on your Mac<br>
  今天先<strong>不要</strong>发布这个版本，等<strong>Lisa</strong>确认一下<strong>API</strong>，明天再决定要不要上线。
</p>

<p align="center">
  <a href="https://trychimein.com">Website</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="apps/macos/README.md">macOS guide</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="#repository-map">Docs</a>
</p>

Hold your shortcut and speak. Release to insert editable text at your cursor, then keep typing with your usual input method. ChimeIn only produces editable text—it never answers a question, runs a command, or presses Send.

## Dictation & Privacy

ChimeIn is a model-agnostic, local-first voice input platform — the “Orca” for voice input. You can switch speech recognition and text-processing models independently while keeping your shortcuts, personal dictionary, and privacy guarantees.

- **Dictate offline and compare models.** Open model comparison from **Dictation**, or compare and download SHA-256-verified speech models in **Models**. Use **Qwen3-ASR 0.6B** for whole-sentence mixed Chinese-English dictation, or switch to **Nemotron 3.5 Streaming 0.6B** and enable **Live Preview** (streaming may miss more English names and terms). Both run offline on Apple silicon after download.
- **Keep names, numbers, and negation.** The sample says to hold the release today and decide tomorrow after Lisa checks the API. ChimeIn aims to preserve negation, names, numbers, and English terms in Chinese speech. **Dictionary** ships with local developer terms, custom spellings and aliases, and reviewed imports—all kept on-device.
- **Optional bilingual writing tools.** **Smart Organization** runs offline with local rules (removing fillers, resolving simple self-corrections, and formatting enumerations) or with an optional text model. Connect local **Ollama / LM Studio** or a BYOK **OpenAI-compatible / Anthropic** endpoint in **Writing** for LLM organization, **English proofreading** (keeping Chinese verbatim), or **explicit translation** (only on spoken triggers like “翻译一下” or “translate this”, within a strict non-agent boundary). API keys live exclusively in macOS Keychain.
- **Choose what leaves your Mac.** Cloud text processing is off by default. In **Privacy**, allow text sharing separately for Smart Organization, English proofreading, or translation. Sent text may include dictionary-corrected terms (translation sends only the text before the trigger), while audio and your dictionary stay local. Changing the provider, endpoint, or model requires fresh consent.
- **Dictate without a text field & recover drafts.** On the Mac desktop or a confirmed non-text control, shortcut dictation copies the final text once (**Copied · Ready to paste**). If focus moves or insertion is uncertain, the latest failed draft stays in memory for up to five minutes—check the original field first and choose **Copy** from the menu bar. On failure, only explicit **Copy** changes the clipboard, and you can keep dictating immediately.
- **Unified native macOS settings.** Five-page Material 3 settings UI (**Dictation**, **Writing**, **Dictionary**, **Models**, **Privacy**) built in Rust, NSH, and AppKit (`objc2`), with menu-bar switching between English and Simplified Chinese.

## Platform Status

- **macOS (`0.8.0`)** — Active desktop build for Apple silicon (macOS 14+). Native Rust + Longbridge NSH + AppKit (`objc2`) app with local Metal inference (`transcribe.cpp`), shortcuts-first dictation, model comparison and downloads, bilingual writing tools, personal dictionary, bundled third-party notices, and an optional `ChimeIn Inline` helper. Built from source and verified on GitHub-hosted CI. See [CHANGELOG.md](CHANGELOG.md) and the [macOS guide](apps/macos/README.md).
- **iPhone (development build, iOS 18+)** — Built from source on Mac in Rust + NSH + UIKit/AVFAudio (`objc2`) with bundled on-device Qwen3-ASR 0.6B (CPU). Keyboard extension and recording/candidate handoff logic live in Rust (keeping Swift to minimal ActivityKit, AppIntents, and WidgetKit entry points). Dictate Mandarin with English terms, edit in place, and copy/paste—or share a short-lived candidate with the optional read-only App Group keyboard extension (one-time keyboard insertion and Control Center recording control still need real-device validation). Keep Apple Pinyin enabled. See the [iPhone guide](apps/ios/README.md).
- **Android** — Deferred (planned future `InputMethodService`; not yet implemented).

## Quick start

Build from source on **Apple silicon with macOS 14 or later**. You’ll need Xcode Command Line Tools, Rust 1.97 or later, and CMake. The first build fetches dependencies online.

The [packaging script](apps/macos/package.sh) also uses Apple’s Tingting voice for the sample and local Silero VAD v6.2 F32 weights. If it can’t find the weights, place the [pinned weights file](https://github.com/cjpais/Handy/blob/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src-tauri/resources/models/silero-vad-v6.2-F32.gguf) at `apps/macos/out/silero.gguf`.

From the repository root, [build the app](apps/macos/README.md#build--package) and open it.

```sh
(cd apps/macos && ./package.sh)
open apps/macos/out/ChimeIn.app
```

1. In **Models**, download **Qwen3-ASR 0.6B** if needed and make it active (you can also compare speech models from **Dictation**).
2. In **Dictation**, choose **Play Sample** to transcribe the sentence above without microphone access or an API key.
3. Set **Hold to speak** in **Dictation**. Open **Practice** (or **Try dictation** under Setup and help), hold the shortcut, and allow microphone access when prompted. After **Finish Setup**, find Practice and Play Sample in **Dictation Help**.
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
