<h1 id="chimein" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/chimein-wordmark-dark.svg">
    <img src="assets/brand/chimein-wordmark-light.svg" width="315" alt="ChimeIn">
  </picture>
</h1>

<p align="center"><strong>English</strong> · <a href="README.zh-CN.md">简体中文</a></p>

<p align="center">
  <strong>Local-first, cloud-optional, model-neutral native voice input.</strong><br>
  Audio stays on your Mac. Words can stream as you speak. Swap speech and writing models freely.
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

Hold your shortcut and speak. Release to insert editable text at your cursor, then keep typing. ChimeIn only produces editable text—it never answers questions, runs commands, or presses Send.

## Why ChimeIn

ChimeIn is a model-agnostic, local-first voice input platform—the “Orca” for voice input. Keep one input core (shortcuts, dictionary, verified delivery, and privacy boundaries) while swapping speech recognition and text-processing models independently.

- **Local-First, Cloud-Optional.** Audio never leaves your Mac. Speech recognition runs offline on Apple silicon with no account, subscription, or silent telemetry, and your personal dictionary stays on-device. Optional Smart Organization, English proofreading, and translation stay off until you enable them. Cloud BYOK text models need a separate consent switch per feature, bound to the active destination (changing provider, endpoint, or model requires fresh consent). API keys live only in macOS Keychain. **Permissions & Privacy** shows a read-only overview and one-click revocation. Saving a key sends nothing. Local failure never falls back to the cloud.
- **Native, with Streaming Live Preview.** Pure Rust product logic and native Apple frameworks—no Electron or WebView. On Apple silicon Metal, warm release-to-final medians with the shipped 0.6B models are sub-second ([local benchmark](docs/feature-map.md#r3): 179 ms for Qwen3-ASR 0.6B and 79 ms for Nemotron 3.5; CPU or larger models are slower). On a clean profile, Live Preview starts on for Qwen3-ASR 0.6B and can be turned off. The Qwen preview reuses the same verified GGUF weights (the preview may revise earlier words, then one final from the same model). Only Nemotron 3.5 uses native streaming, and selecting Nemotron alone leaves Live Preview off. A preferences file from before this default, or a saved off choice, stays off. Caret preview appears only when **ChimeIn** is selected and the current field successfully starts an inline IMK session (`Begin`); terminals, canvas editors, secure fields, and failed handshakes fall back to the floating HUD. One utterance uses one recognizer—the final is never silently rewritten by a second model.
- **Model-Neutral Across Vendors.** Choose among five curated local speech models in **Models**: **Qwen3-ASR 0.6B** (default), **Qwen3-ASR 1.7B**, **SenseVoice Small**, **Parakeet TDT 0.6B v2**, and **Nemotron 3.5 Streaming 0.6B**. Downloads are SHA-256 checked. Local speech recognition and local Smart Organization rules run natively without third-party daemons. For optional cloud writing tools, configure **Models → Text Models · Cloud BYOK** with one-click presets for **OpenRouter** (with recommended low-latency models or any custom model ID), **OpenAI**, **DeepSeek**, **Gemini**, or custom OpenAI-compatible endpoints; **Anthropic** is also supported as a manually selected protocol.
- **One Input Method for Typing and Everyday Writing.** **ChimeIn** is a unified librime Chinese/English input method: type Pinyin and dictate into the same field, with a non-activating `NSPanel` candidate window that does not steal focus. Import a local Rime dictionary on this Mac; a failed or corrupt import falls back to the bundled Apache-2.0 dictionary, and **Restore default** brings that dictionary back. The built-in developer pack has 277 IT spellings and 155 aliases (off until you enable it). Auto-space between Chinese, English, and numbers is on by default. Dictation shortcuts accept modifier combinations. The microphone level meter appears only while recording; a disconnected preferred mic falls back to the system default and restores when it returns. Settings use five native pages—**Voice Input**, **Smart Organization**, **Dictionary**, **Models**, and **Permissions & Privacy**—with cloud consent inline on each writing feature. The sample above is the accuracy target: keep Chinese, English terms, names, numbers, and negation.
- **Spoken Edits, Safely Bounded.** End a sentence with “翻译一下” or “translate this” after enabling **Translate on request** and granting that destination’s consent. Only the text before the trigger is sent. Negations and quoted mentions are ignored. Mid-sentence corrections and numbered lists can be cleaned up by Smart Organization. ChimeIn is an input tool with bounded voice commands—not an agent that runs shell commands, clicks UI, answers questions, or submits messages.

Delivery stays conservative: one verified write, one automatic copy only when a shortcut session confirms absent focus or an unchanged focused control that is not an editor (**Copied · Ready to paste**), and a 5-minute in-memory draft if insertion fails—without overwriting a newer clipboard item or blocking the next utterance.

## Platform Status

Cross-platform roadmap around shared Rust contracts — **macOS**: Available now · **iOS**: Coming soon (in progress) · **Android**: Deferred.

- **macOS (Available now)** — Apple silicon, macOS 14+. Native Rust app with local Metal speech recognition, shortcut dictation, Live Preview, the unified **ChimeIn** input method, model downloads, writing tools, and the personal dictionary. Build from source; there is no public signed installer yet. See [CHANGELOG.md](CHANGELOG.md) and the [macOS guide](apps/macos/README.md).
- **iOS (Coming soon · in progress, iOS 18+)** — Phase 2 development build from source. The host app is a lightweight installer (about 30 MB in the architecture target) and no longer bundles the roughly 850 MB speech weights; download a local model on first voice use. The keyboard extension is a 26-key librime Pinyin/English keyboard. This phase targets a 35 MB memory budget; the peak on a real iPhone has not been verified. Open the host once so it can deploy the typing dictionary, then tap the keyboard **Voice** key for the on-device App Group dictation loop. Offline typing works before any speech model is installed. See the [iPhone guide](apps/ios/README.md).
- **Android (Deferred)** — Planned system input method; not implemented.

## Quick start

Build from source on **Apple silicon with macOS 14 or later**. You’ll need Xcode Command Line Tools, Rust 1.97 or later, and CMake. The first build fetches dependencies online.

The [packaging script](apps/macos/package.sh) also uses Apple’s Tingting voice for the sample and local Silero VAD v6.2 F32 weights. If it can’t find the weights, place the [pinned weights file](https://github.com/cjpais/Handy/blob/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src-tauri/resources/models/silero-vad-v6.2-F32.gguf) at `apps/macos/out/silero.gguf`.

From the repository root, [build the input method bundle and `.pkg` installer](apps/macos/README.md#build--package):

```sh
(cd apps/macos && CHIMEIN_BUILD_PKG=1 ./package.sh)
```

Install the generated `apps/macos/out/ChimeIn-<version>-<build>.pkg` (or copy `apps/macos/out/ChimeIn.app` to `~/Library/Input Methods/ChimeIn.app` for a local test), then add **ChimeIn** in System Settings → Keyboard → Input Sources.

1. In **Models**, download **Qwen3-ASR 0.6B** if needed and make it active (you can also compare speech models from **Voice Input**). On a clean profile, Live Preview starts on and can be turned off.
2. In **Voice Input**, choose **Play Sample** to transcribe the sentence above without microphone access or an API key.
3. Set **Push to talk** in **Voice Input**. Open **Practice** (or **Try dictation** under **Test & Cross-App**), hold the shortcut, and allow microphone access when prompted. After **Finish Setup**, find Practice and Play Sample in **Dictation Help**.
4. To dictate in other apps, use **Cross-App Setup** to enable Accessibility. Select **ChimeIn** when you want Pinyin typing and caret live preview in the same input method. Open settings from the input method menu.

## Repository Map

- **Code** · [Native macOS input method](apps/macos/README.md) (Rust, NSH, AppKit, Metal) · [iPhone development build](apps/ios/README.md) (Rust, NSH, UIKit, CPU) · [Platform-independent Rust core](crates/chimein-core/)
- **Releases & product** · [Changelog](CHANGELOG.md) · [Product principles](PRODUCT.md) · [Design system](DESIGN.md) · [Brand assets](assets/brand/) · [Product brief](docs/product-brief.md) · [Feature map](docs/feature-map.md)
- **Architecture** · [Session lifecycle and privacy](docs/architecture.md) · [Architecture decisions](docs/adr/)
- **Research** · [Comparable tools](docs/comparable.md) · [macOS settings study](docs/mac-settings-study.md)
- **macOS specifications** · [Dictation and recovery](docs/mac-v1-spec.md) · [Native implementation](docs/mac-v1-tech-spec.md) · [Writing tools and consent](docs/mac-v1.1-tech-spec.md) · [Acceptance tests](docs/mac-acceptance-register.csv)
- **License and credits** · [MIT license](LICENSE) · [Acknowledgments](ACKNOWLEDGMENTS.md) · [Upstream ledger](docs/upstream/HANDY_LEDGER.md) · [Third-party license notices for Handy and Longbridge NSH](THIRD_PARTY_NOTICES.md)

## Contributing

Bug reports, feature proposals, and pull requests are welcome. Read the [Contributing Guide](CONTRIBUTING.md) for project boundaries, local setup, and verification commands.
