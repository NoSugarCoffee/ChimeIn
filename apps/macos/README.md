# ChimeIn for macOS (`apps/macos`)

Native macOS 14+ (Apple Silicon) client for **ChimeIn**, built with **Rust + Longbridge NSH 0.12.0 + Swift/AppKit + `transcribe.cpp` (Metal)**.

## Build & Package

```bash
./package.sh
```

`package.sh` verifies the pinned `longbridge/nsh` checkout (`v0.12.0`), generates `ChimeIn.icns` and the 18pt@2x monochrome **Balanced Arch Chime** menu bar template icon from `../../assets/brand/`, compiles `libChimeInShell.dylib` and the `chimein` Rust binary, assembles `out/ChimeIn.app` and the nested optional `ChimeIn Inline.app` InputMethodKit helper, signs both, and verifies the bundle with `codesign --verify --strict --deep`.

For version changes, a credential-free candidate or external distribution, follow the [release guide](../../docs/release.md). Local builds automatically select the first valid Apple Development or Developer ID Application identity and fall back to ad-hoc signing. To select an identity explicitly, run

```bash
CHIMEIN_SIGN_IDENTITY="Apple Development: <your-identity>" ./package.sh
```

## Verification Commands

```bash
# 1. Pure Rust core & seam unit tests (SessionEngine, RecoveryStore, ModelRegistry, Non-Agent, Preferences, i18n)
cd ../.. && cargo test -p chimein-core

# 2. macOS Rust unit tests (Material 3 HUD, Audio/VAD)
cd apps/macos && DYLD_LIBRARY_PATH="$PWD/out" cargo test -- --test-threads=1

# 3. Swift PlatformShell, Shortcut Recorder, Composition, Delivery, and Clipboard checks
./test-native.sh

# 4. Verify bundled IMK server registration
"out/ChimeIn.app/Contents/Resources/ChimeIn Inline.app/Contents/MacOS/ChimeInInline" --verify-server

# 5. Verify pinned local Qwen3-ASR 0.6B and Nemotron 3.5 Streaming SHA-256 digests
"out/ChimeIn.app/Contents/MacOS/chimein" --check-catalog

# 6. Real Metal inference probes on bundled mixed Chinese-English sample.wav
"out/ChimeIn.app/Contents/MacOS/chimein" --probe --batch
"out/ChimeIn.app/Contents/MacOS/chimein" --probe
"out/ChimeIn.app/Contents/MacOS/chimein" --cycles
```

## Architecture & Upstream Attribution

- Product spec: [`docs/mac-v1-spec.md`](../../docs/mac-v1-spec.md)
- Technical specs: [`docs/mac-v1-tech-spec.md`](../../docs/mac-v1-tech-spec.md) · [`docs/mac-v1.1-tech-spec.md`](../../docs/mac-v1.1-tech-spec.md)
- Design system: [`DESIGN.md`](../../DESIGN.md)
- Upstream sync ledger (`cjpais/Handy` MIT modules): [`docs/upstream/HANDY_LEDGER.md`](../../docs/upstream/HANDY_LEDGER.md)
