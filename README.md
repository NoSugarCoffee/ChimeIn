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
  <a href="#repository-map">Docs</a>
</p>

Hold your shortcut and speak. Release to insert editable text at your cursor, then keep typing with your usual input method. ChimeIn never answers a question, runs a command, or presses Send.

## Confirmed Direction

ChimeIn is a model-agnostic, local-first voice input platform — the “Orca” for voice input. You can change speech and text models independently while keeping your shortcuts and personal dictionary.

- **Dictate offline.** Download Qwen3-ASR for whole sentences or switch to Nemotron for Live Preview. Both run on your Mac.
- **Keep the details.** The sample says to hold the release today and decide tomorrow after Lisa checks the API. ChimeIn aims to preserve negation, names, numbers, and English terms in Chinese speech. Set preferred spellings in **Dictionary**.
- **Choose what leaves your Mac.** Cloud text processing is off by default. Store your API key in Keychain via **Writing**. In **Privacy**, allow text sharing separately for organization, English proofreading, or translation. Changing the provider, endpoint, or model requires fresh consent.
- **Dictate without a text field.** On the Mac desktop or a recognized non-text control, use your shortcut and wait for **Copied · Ready to paste**. The final text replaces the clipboard on this Mac once. Paste it yourself wherever you want.
- **Recover a draft.** If focus moves or insertion is uncertain, the latest failed draft stays in memory for up to five minutes. Retrieve it from the menu bar or keep dictating. For these failures, only **Copy** changes the clipboard.

On iPhone, [build the development app](apps/ios/README.md) to dictate Mandarin with English terms, edit the result and offer it once to the [ChimeIn keyboard](apps/ios/README.md#keyboard-setup). Copy and paste is also available. The model runs on the phone. Keep Apple Pinyin enabled.

## Quick start

Build from source on **Apple silicon with macOS 14 or later**. You’ll need Xcode Command Line Tools, Rust 1.97 or later, and CMake.

The [packaging script](apps/macos/package.sh) also needs the Tingting voice for the sample and local Silero VAD v6.2 F32 weights. If it can’t find the weights, place them at `apps/macos/out/silero.gguf`.

From the repository root, [build the app](apps/macos/README.md#build--package) and open it.

```sh
(cd apps/macos && ./package.sh)
open apps/macos/out/ChimeIn.app
```

1. In **Models**, download **Qwen3-ASR 0.6B** if needed and make it active.
2. In **Dictation**, choose **Play Sample** to transcribe the sentence above without microphone access or an API key.
3. Set **Hold to speak** in Dictation. Open **Practice**, hold the shortcut, and allow microphone access when prompted. After **Finish Setup**, find Practice and Play Sample in **Dictation Help**.
4. To dictate in other apps, use **Cross-App Setup** to enable Accessibility.

## Repository Map

- **Code** · [Native macOS app and Inline helper](apps/macos/README.md) (Rust, NSH, AppKit via objc2, Metal) · [Platform-independent Rust core](crates/chimein-core/)
- **Product and design** · [Product principles](PRODUCT.md) · [Design system](DESIGN.md) · [Brand assets](assets/brand/) · [Product brief](docs/product-brief.md) · [Feature map](docs/feature-map.md)
- **Architecture** · [Session lifecycle and privacy](docs/architecture.md) · [Architecture decisions](docs/adr/)
- **Research** · [Comparable tools](docs/comparable.md) · [macOS settings study](docs/mac-settings-study.md)
- **macOS specifications** · [Dictation and recovery](docs/mac-v1-spec.md) · [Native implementation](docs/mac-v1-tech-spec.md) · [Writing tools and consent](docs/mac-v1.1-tech-spec.md) · [Acceptance tests](docs/mac-acceptance-register.csv)
- **License and credits** · [MIT license](LICENSE) · [Acknowledgments](ACKNOWLEDGMENTS.md) · [Upstream ledger](docs/upstream/HANDY_LEDGER.md) · [Third-party license notices for Handy and Longbridge NSH](THIRD_PARTY_NOTICES.md)

## Contributing

Bug reports, feature proposals, and pull requests are welcome. Read the [Contributing Guide](CONTRIBUTING.md) for project boundaries, local setup, and verification commands.
