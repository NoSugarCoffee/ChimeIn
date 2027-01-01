# ChimeIn — Agent & Maintainer Guide

ChimeIn (`NoSugarCoffee/ChimeIn`) is a model-agnostic, local-first, Chinese-first voice input platform ("Orca for voice input"). Keep repository code and documentation in English (intentional bilingual `zh-Hans` UI strings and Chinese-English dictation test fixtures excepted).

## Implementation language across platforms

These rules apply to every target, including extensions and test hosts. Preserve them in generated and nested instructions.

1. Use Rust for product logic, shared protocols, lifecycle decisions, validation, policies and tests.
2. Build general UI, component state and interactions in Rust with NSH.
3. For system integration, check the pinned NSH version, then Rust bindings such as `objc2`. Use Rust wherever it can implement the behavior, including native UIKit controls.
4. Keep Swift, Kotlin and other platform code to the smallest adapter required by a specific API, compiler or extension entry point. A platform template alone is not a requirement. Document the constraint, scope and verification for each exception.

For iOS builds and extension checks, follow [the iPhone guide](apps/ios/README.md#verification).

## Source of Truth

- **Product & boundaries:** [PRODUCT.md](PRODUCT.md), [docs/product-brief.md](docs/product-brief.md), [docs/feature-map.md](docs/feature-map.md)
- **Design system & brand:** [DESIGN.md](DESIGN.md) (Material 3 Expressive Light & Dark; G-M3 B mark in [assets/brand/](assets/brand/))
- **Architecture & ADRs:** [docs/architecture.md](docs/architecture.md), [docs/adr/](docs/adr/), [docs/upstream/HANDY_LEDGER.md](docs/upstream/HANDY_LEDGER.md)
- **Active macOS specs & matrix:** [docs/mac-v1-spec.md](docs/mac-v1-spec.md), [docs/mac-v1-tech-spec.md](docs/mac-v1-tech-spec.md), [docs/mac-v1.1-tech-spec.md](docs/mac-v1.1-tech-spec.md), [docs/mac-acceptance-register.csv](docs/mac-acceptance-register.csv)
- **End-to-end verification skill:** [.agents/skills/verify-chimein/SKILL.md](.agents/skills/verify-chimein/SKILL.md) and its 6-feature map in [.agents/skills/verify-chimein/features/README.md](.agents/skills/verify-chimein/features/README.md)

## Non-Negotiable Invariants

1. **Audio stays on-device.** Never transmit audio off the Mac.
2. **Fail-closed cloud text consent.** BYOK API keys live exclusively in macOS Keychain (`com.chimein.macos.byok`) — never in JSON files, logs, or CLI arguments. Every cloud text-processing feature (`Organize`, `ProofreadEn`, `Translate`) defaults to off and binds strictly to the active destination's fingerprint (`kind|base_url|model`).
3. **Input tool, not an AI agent.** Post-processing edits or translates user speech into text only; it never answers questions, runs tools, or submits messages.
4. **No clipboard clobbering & non-blocking recovery.** Only a shortcut session with confirmed, unchanged non-text focus may automatically copy its final text once. Never paste, retry a host write through the clipboard, or overwrite a newer clipboard item. Failed delivery keeps a non-blocking 5-minute draft in memory.
5. **No AppKit calls off the main thread.** Cache appearance/UI queries safely on the main thread; precompute Keychain/disk status outside reactive NSH UI render closures.

## Build, Test & Packaging

- **Toolchain:** `crates/chimein-core` uses standard stable Rust; `apps/macos` depends on pinned `longbridge/nsh` (`v0.12.0`, commit `7b4d3a743925613d6b709ed111032741c7f49383`, requires Rust 1.97+) and `cmake`. `apps/macos/package.sh` auto-detects the local Rust 1.97+ toolchain and `cmake` when present.
- **Core checks (OS-agnostic):**
  ```bash
  cargo fmt -p chimein-core -- --check
  cargo clippy -p chimein-core --all-targets -- -D warnings
  cargo test -p chimein-core
  ```
- **macOS Rust native checks:**
  ```bash
  ./apps/macos/test-native.sh
  ```
- **macOS Rust tests (HUD, VAD, supervisor protocol, loopback mock-HTTP M118):**
  ```bash
  (cd apps/macos && cargo test --release)
  ```
- **Build & sign release bundle (`apps/macos/out/ChimeIn.app` + nested `ChimeIn Inline.app`):**
  ```bash
  (cd apps/macos && ./package.sh)
  ```
  `package.sh` defaults to `--release` and automatically selects the first valid local `Apple Development` / `Developer ID Application` certificate so macOS TCC grants (Accessibility, Microphone) persist across rebuilds (falls back to ad-hoc `-` on CI).
- **Isolated E2E verification:** Always pass `CHIMEIN_DATA_DIR=/tmp/chimein-verify-...` via `.agents/skills/verify-chimein/scripts/verify-chimein.sh` so verification never modifies the user's live `~/Library/Application Support/com.chimein.macos/` profile. Verify GUI fixes from real `screencapture` images read directly, never from compilation alone.

## Delivery & CI

- Use lower-case `type(scope): summary` commit subjects and PR titles.
- Open PRs against `main` and wait for all four GitHub Actions jobs in [.github/workflows/ci.yml](.github/workflows/ci.yml) (`core`, `verify-hygiene`, `macos-native`, `macos-rust`) to pass before merging.
- Merge GitHub PRs with `gh pr merge --squash --delete-branch` only with owner approval.
- Keep `.agents/skills/verify-chimein/` and its 6-feature map in sync with user-facing changes (run `/maintain-verification-skill` periodically and `python3 scripts/check-verify-skill.py` in CI).
