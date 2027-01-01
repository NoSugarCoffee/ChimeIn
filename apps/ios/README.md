# ChimeIn for iPhone

Keep Apple Pinyin or your usual keyboard. Open ChimeIn, wait for the local model, tap **Start** and allow microphone access. Wait for **Listening**, speak Mandarin with English terms, then tap **Stop**. A take ends automatically after 30 seconds.

Edit the transcript in place. **Copy** replaces the clipboard on this iPhone only. Switch apps, touch and hold the destination field and paste. ChimeIn never sends a message. **Next sentence** replaces the editor contents on successful recognition. Copy anything you need before another take or quitting. The app keeps one draft in memory.

## Requirements

- An arm64 iPhone running iOS 18 or later. The reference device is an iPhone 17. Older models need separate memory, speed and audio-route checks. Allow space for the roughly 832 MiB app and installation staging.
- Apple silicon Mac, Xcode with iOS and Simulator SDKs (tested with 26.5), Rust 1.97 or later, CMake, Python 3 and Git. Both builds use Xcode command-line tools directly.
- A paired development device, an existing Apple Development identity with its private key and an unexpired development profile covering the device and `com.chimein.ios`. No account or signing changes are made by the build.
- Bundled [Qwen3-ASR 0.6B Q8_0](https://huggingface.co/handy-computer/Qwen3-ASR-0.6B-gguf/tree/e4e16599b900eb0cb36e524514756bb92eb092b7) (Apache-2.0). The build and Rust worker check the [catalog](../../crates/chimein-core/src/registry.rs) digest. Recognition uses transcribe.cpp on CPU, including in airplane mode. It needs neither a system speech pack nor speech service authorization.

## Build

From this directory, install the Rust targets if needed.

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
```

The script uses the pinned Hugging Face cache snapshot by default. For a separate model file, set `MODEL` to its absolute path or download the pinned weights on the Mac.

```sh
mkdir -p build
export MODEL="$PWD/build/Qwen3-ASR-0.6B-Q8_0.gguf"
curl -fL https://huggingface.co/handy-computer/Qwen3-ASR-0.6B-gguf/resolve/e4e16599b900eb0cb36e524514756bb92eb092b7/Qwen3-ASR-0.6B-Q8_0.gguf -o "$MODEL"
```

Run `./package.sh simulator` or `./package.sh device`. The first build fetches pinned NSH and Cargo dependencies. For private verification, prefix either command with `SAMPLES=1` to generate two synthetic clips with the Mac's Tingting voice. Keep sample builds and signed profiles private.

## Install on a development iPhone

Find the identity fingerprint and target. Use the hardware UDID from device details for profile validation. Set `DEVICE` to the selected CoreDevice identifier.

```sh
security find-identity -v -p codesigning
xcrun devicectl list devices
xcrun devicectl device info details --device "$DEVICE"
export PROFILE="/absolute/path/to/development.mobileprovision"
export IDENTITY="certificate fingerprint"
export UDID="hardware UDID"
SAMPLES=1 ./package.sh device
xcrun devicectl device info apps --device "$DEVICE" --include-all-apps --filter "bundleIdentifier == 'com.chimein.ios'"
xcrun devicectl device info processes --device "$DEVICE" --filter "executable.lastPathComponent == 'ChimeIn'"
```

Inspect existing installs before proceeding. Preserve work in progress. Only update a known installation after it has exited. Keep the phone unlocked for launch.

```sh
xcrun devicectl device install app --device "$DEVICE" build/iphoneos/Payload/ChimeIn.app
xcrun devicectl device process launch --device "$DEVICE" --console com.chimein.ios --verify-samples
xcrun devicectl device process launch --device "$DEVICE" com.chimein.ios
```

The signed development archive is `build/iphoneos/ChimeIn.ipa`. Installation and continued use depend on the embedded development profile and certificate. Rebuild and install with valid credentials before they expire.

## Verification

Use a fresh simulator. The following example uses the iOS 26.5 runtime. Keep the generated identifier for cleanup.

```sh
SAMPLES=1 ./package.sh simulator
SIM=$(xcrun simctl create ChimeIn-Verify com.apple.CoreSimulator.SimDeviceType.iPhone-17 com.apple.CoreSimulator.SimRuntime.iOS-26-5)
xcrun simctl boot "$SIM"
xcrun simctl install "$SIM" build/iphonesimulator/Payload/ChimeIn.app
xcrun simctl launch --console "$SIM" com.chimein.ios --verify-samples
xcrun simctl launch --console-pty "$SIM" com.chimein.ios --fixture-input
```

- **Samples** run through the shared PCM buffer, mono conversion, 16 kHz resampling and recognition. Check both lines for the afternoon walk and the Lisa/API request. The command exits after two clips. No microphone or clipboard is needed.
- **Simulator UI** runs with `--fixture-input`. Tap Start and Stop, edit the Chinese transcript and tap Copy. Check the console for `Fixture pasteboard matches editor: true` from a private pasteboard. Record the next sentence and check that Lisa and API appear. This test substitutes input clips at Stop and bypasses hardware capture.
- **Permission denial** on the disposable simulator only. Terminate the fixture run, run `xcrun simctl privacy "$SIM" revoke microphone com.chimein.ios`, then launch normally. Tap Start and verify the microphone settings hint and Retry. For a missing model, remove the GGUF from a disposable copy of the simulator bundle and ad-hoc sign that copy with `codesign --force --sign -`. The editor should remain available with a model retry prompt. Capture proof with `xcrun simctl io "$SIM" screenshot result.png`. Shut down and delete only the simulator you created.
- **Owner check** in airplane mode with Wi-Fi off. Launch cold, grant microphone access, speak a short Mandarin sentence, stop, edit, copy and paste into a disposable field. Repeat with English names and abbreviations. Verify the mic indicator clears after Stop. Switch away mid-take and confirm recording ends, partial audio is discarded and the previous draft survives. Return, retry and confirm a fresh take works. Record model, OS and outcome without saving private speech.

Run the authorization, interruption and stop-order tests without using a microphone. The offline test additionally needs FFmpeg and the simulator sample build. It runs the same Rust recognizer in a network-denied macOS child process.

```sh
xcrun swiftc Capture.swift tests/main.swift -o build/check-capture
build/check-capture
cargo fmt -- --check
cargo clippy --locked --release --target aarch64-apple-ios-sim -- -D warnings
tests/offline.sh
```
