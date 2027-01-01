# Contributing to ChimeIn

Thanks for your interest in contributing to ChimeIn (`NoSugarCoffee/ChimeIn`). This guide covers project boundaries, architecture principles, local verification commands, and pull request expectations.

## Project Boundaries

ChimeIn is a model-agnostic, local-first, Chinese-first bilingual voice input platform for **macOS** and **iOS** (Android `InputMethodService` is currently deferred). Every contribution must preserve these invariants:

- **Audio stays on-device.** Never transmit raw or encoded audio off the user's device.
- **Fail-closed cloud text consent.** Cloud text-processing features (`Organize`, `ProofreadEn`, `Translate`) default to off, require separate per-feature consent bound to the active destination (`kind|base_url|model`), and never silently fall back to a cloud provider on local failure. BYOK API keys are stored exclusively in OS Keychain — never in JSON files, logs, or CLI arguments.
- **Input tool, not an AI agent.** Post-processing edits or translates user speech into editable text only. It never answers questions, runs tools, or submits messages.
- **Generic cross-app delivery and no clipboard clobbering.** Insert text through generic OS capabilities (macOS Accessibility and optional InputMethodKit inline helper; iOS foreground copy or explicit keyboard candidate offer) rather than per-app hacks. On macOS, only a shortcut session with confirmed, unchanged non-text focus may automatically copy its final text once; failed or uncertain deliveries keep a non-blocking 5-minute draft in memory without overwriting the clipboard or retrying via paste.

## Architecture & Technical Principles

- **Rust-first across platforms:** Write product logic, shared protocols, lifecycle state machines, validation, policies, and unit tests in Rust (`crates/chimein-core` and platform crates). Build UI in Rust with pinned Longbridge NSH (`v0.12.0`), using `objc2` for native AppKit, UIKit, and AVFAudio integration. Keep Swift strictly to the smallest adapter required by a platform entry point (such as iOS ActivityKit, WidgetKit, and AppIntents entry points documented in [apps/ios/README.md](apps/ios/README.md#implementation-boundaries)).
- **Design system:** Follow [DESIGN.md](DESIGN.md) for Material 3 Expressive Light & Dark semantic color tokens, typography, spacing, and motion contracts. Never hardcode raw hex values inside UI views.
- **Language:** Keep repository code, comments, and documentation in English (intentional bilingual `zh-Hans` UI strings and Chinese-English dictation test fixtures excepted).
- **Read before major changes:** Review [PRODUCT.md](PRODUCT.md), [DESIGN.md](DESIGN.md), [docs/architecture.md](docs/architecture.md), and [docs/adr/](docs/adr/) before adding new subsystems or changing cross-module seams.

## Finding Work & Opening Issues

- Check existing [issues](https://github.com/NoSugarCoffee/ChimeIn/issues) and [pull requests](https://github.com/NoSugarCoffee/ChimeIn/pulls) before starting work.
- Use the **Bug report** form for bug reports so maintainers have platform, OS, version, model, and reproduction details up front; use the **Feature request** form for proposals with a target platform, problem, and proposed behavior.
- For large architectural, UX, or cross-platform changes, open an issue to align on scope and boundaries before writing code.

## Local Setup & Verification

### Prerequisites

- **Core (`crates/chimein-core`):** Stable Rust toolchain with `rustfmt` and `clippy`.
- **macOS (`apps/macos`):** Apple Silicon Mac running macOS 14 or later, Xcode Command Line Tools, Rust 1.97+, CMake, Apple's Tingting system voice (for sample synthesis), and local Silero VAD v6.2 F32 weights (placed at `apps/macos/out/silero.gguf` if not auto-detected). See [apps/macos/README.md](apps/macos/README.md) for details.
- **iOS (`apps/ios`):** Apple Silicon Mac with Xcode iOS/Simulator SDKs, Rust 1.97+, `aarch64-apple-ios` / `aarch64-apple-ios-sim` targets, CMake, and Python 3. See [apps/ios/README.md](apps/ios/README.md) for build and simulator verification steps.

### Verification Commands

Run the checks that match your changes from the repository root:

```sh
# 1. OS-agnostic Rust core (formatting, lints, unit tests)
cargo fmt -p chimein-core -- --check
cargo clippy -p chimein-core --all-targets -- -D warnings
cargo test -p chimein-core

# 2. iOS adapter boundary check (runs on Linux and macOS)
rustc --edition 2021 --test apps/ios/tests/boundary.rs -o /tmp/check-ios-boundary
/tmp/check-ios-boundary

# 3. Repository hygiene & license notice checks
python3 scripts/check-verify-skill.py
python3 -B scripts/test-verify-skill.py -v
python3 -B scripts/test-notices.py -v
```

On macOS (`apps/macos`):

```sh
# Native editor, shortcut, delivery, Keychain, and IPC checks
./apps/macos/test-native.sh

# macOS Rust tests (HUD, VAD, supervisor protocol, loopback mock-HTTP BYOK/consent)
(cd apps/macos && cargo test --locked --release)

# Build and sign the release app bundle (apps/macos/out/ChimeIn.app + ChimeIn Inline.app)
(cd apps/macos && ./package.sh)
```

For macOS GUI and end-to-end verification, run the app against a disposable `CHIMEIN_DATA_DIR` (see [.agents/skills/verify-chimein/SKILL.md](.agents/skills/verify-chimein/SKILL.md)) so verification never touches your live `~/Library/Application Support/com.chimein.macos/` profile.

GitHub Actions runs four CI jobs (`core`, `verify-hygiene`, `macos-native`, `macos-rust`) in [.github/workflows/ci.yml](.github/workflows/ci.yml) plus the `version` check in [.github/workflows/release.yml](.github/workflows/release.yml). Workflow runs for external contributor PRs require maintainer approval before starting.

## Pull Request Guidelines

- **Focused branches:** Open one focused branch per pull request targeting `main`. Keep diffs clean and scoped to a single goal.
- **Conventional Commits PR titles:** Pull requests are squash-merged with the PR title preserved as the squash commit subject, which drives automated macOS versioning (`feat` → minor, `fix`/`perf` → patch, `!` in the title → major, `docs`/`chore`/`ci`/`refactor`/`style`/`test` → no bump). Use a single-line lowercase title such as `feat(macos): ...`, `fix(core): ...`, `feat(core)!: ...`, or `docs(github): ...` (`tools/release/semantic/title.mjs` validates `!` in the title; if using a `BREAKING CHANGE:` footer instead, place it separately in the squash commit message body rather than the PR title — see [docs/release.md](docs/release.md#automatic-macos-version-prs)).
- **UI evidence:** Attach screenshots or recordings (Light and Dark appearances when applicable) captured from the real running app.
- **No secrets or personal data:** Never commit BYOK API keys, Keychain exports, signing certificates/profiles, private audio recordings, or personal transcripts.
- **License compliance:** ChimeIn's original code is MIT-licensed ([LICENSE](LICENSE)). New dependencies and bundled assets must be compatible with MIT distribution; do not bundle GPL-3.0 code or assets (for example, `MSIME` is reference-only). Update [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and run `python3 -B scripts/test-notices.py -v` whenever third-party code or bundled resources change.

## Security & Privacy Reporting

- Never include BYOK API keys, private audio recordings, or sensitive personal dictation text in public issues, pull requests, screenshots, or logs.
- If you discover a security vulnerability or privacy regression (such as unintended network egress, Keychain mishandling, or unexpected clipboard leakage), please avoid posting exploit details publicly. Use GitHub's private vulnerability reporting if enabled, or open a minimal issue asking a maintainer for a private reporting channel.
