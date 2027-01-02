# ChimeIn for macOS (`apps/macos`)

Native macOS 14+ (Apple Silicon) client for **ChimeIn**, built with **Rust + Longbridge NSH 0.12.0 + AppKit via objc2 + `transcribe.cpp` (Metal)**.

## Build & Package

```bash
./package.sh
```

`package.sh` verifies the pinned `longbridge/nsh` checkout (`v0.12.0`), runs `./generate-icons.sh` for the **G-M3 B** app icon and 18 pt @2x monochrome menu bar template, builds `chimein` and `ChimeInIME`, assembles the Input Method bundle `out/ChimeIn.app`, signs it, and verifies the bundle with `codesign --verify --strict --deep`. Chinese display name is `茶米输入法`; English display name is `ChimeIn`. Build the installer with `./package-pkg.sh` after `package.sh`. The pkg payload is `Library/Input Methods/ChimeIn.app`. Local tests may copy the bundle to `~/Library/Input Methods/ChimeIn.app`, then add the input source in System Settings → Keyboard → Input Sources.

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

# 3. Rust PlatformShell, Shortcut Recorder, Composition, Delivery, and Clipboard checks
./test-native.sh

# 4. Verify bundled IMK server registration
"out/ChimeIn.app/Contents/MacOS/ChimeInIME" --verify-server

# 5. Verify pinned local five-model catalog SHA-256 digests
#    (qwen3-asr-0.6b, qwen3-asr-1.7b, sensevoice-small, parakeet-tdt-0.6b-v2, nemotron-3.5-streaming-0.6b)
"out/ChimeIn.app/Contents/MacOS/chimein" --check-catalog

# 6. Real Metal inference probes on bundled sample.wav or a custom 16 kHz mono WAV fixture
"out/ChimeIn.app/Contents/MacOS/chimein" --probe --batch
"out/ChimeIn.app/Contents/MacOS/chimein" --probe
"out/ChimeIn.app/Contents/MacOS/chimein" --probe --model qwen3-asr-1.7b --wav /path/to/16k-mono.wav
"out/ChimeIn.app/Contents/MacOS/chimein" --cycles
```

## Architecture & Upstream Attribution

- Product spec: [`docs/mac-v1-spec.md`](../../docs/mac-v1-spec.md)
- Technical specs: [`docs/mac-v1-tech-spec.md`](../../docs/mac-v1-tech-spec.md) · [`docs/mac-v1.1-tech-spec.md`](../../docs/mac-v1.1-tech-spec.md)
- Design system: [`DESIGN.md`](../../DESIGN.md)
- Upstream sync ledger (`cjpais/Handy` MIT modules): [`docs/upstream/HANDY_LEDGER.md`](../../docs/upstream/HANDY_LEDGER.md)
