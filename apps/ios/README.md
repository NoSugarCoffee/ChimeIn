# ChimeIn for iPhone

Keep Apple Pinyin or your usual keyboard. Open ChimeIn, wait for the local model, tap **Start** and allow microphone access. Wait for **Listening**, speak Mandarin with English terms, then tap **Stop**. A take ends automatically after 30 seconds.

Edit the transcript in place. **Copy** replaces the clipboard on this iPhone only. Switch apps, touch and hold the destination field and paste. ChimeIn never sends a message. **Next sentence** replaces the editor contents on successful recognition. Copy anything you need before another take or quitting. The app keeps one editor draft in memory. Use the optional keyboard to insert a result without touching the pasteboard.

## Keyboard setup

1. Open **Settings → General → Keyboard → Keyboards → Add New Keyboard → ChimeIn**. Keep Apple Pinyin. The extension requests no Full Access.
2. In ChimeIn, stop dictation and edit the result. Tap **Share with keyboard** to offer exactly the current single-line editor contents for 90 seconds. To withdraw the offer, tap **Revoke**. Editing or starting another take also withdraws it. Copy is independent.
3. Return to the destination, put the cursor where the text belongs and hold the globe to select ChimeIn. Read the preview, check the field and tap **Insert** once. Changing fields never inserts text on its own. An offer is available in any supported field until claimed, revoked or expired. The keyboard cannot identify a conversation.
4. Use the globe to switch back. ChimeIn includes letters, Shift, numbers, punctuation, space, delete and a newline for default return keys. Use the host to undo inserted text. Revocation only cancels an unclaimed offer.

A claim is spent before [UIKit insertion](https://developer.apple.com/documentation/uikit/creating-a-custom-keyboard). A host may ignore an insertion and the proxy supplies no delivery receipt. Check the field before offering the draft again. [Secure and phone fields](https://developer.apple.com/documentation/uikit/configuring-a-custom-keyboard-interface) can force the system keyboard. Hosts can refuse custom keyboards. Use the main app and Copy only where pasting is appropriate.

## Recording control

On iOS 18+, first grant microphone access through a normal foreground take. With Live Activities available, add **ChimeIn** from the Control Center gallery or assign that control to a supported Action button. This optional path needs a device check. Activate the control, wait for **Listening** and expand the Live Activity. **Stop & share** explicitly offers that take to the keyboard after recognition. **Discard**, loss of the activity, interruption or the 30-second limit discards the recording. The activity displays status only. If starting or finishing fails, use the foreground editor and share manually.

The [audio recording intent](https://developer.apple.com/documentation/appintents/audiorecordingintent) requires an active Live Activity throughout recording. iOS can deny background execution. The control extension itself has no candidate access.

## Implementation boundaries

The Rust app uses NSH for the editor and controls. Its AVFAudio and UIKit bindings handle microphone permission, audio sessions, PCM conversion, notifications and explicit pasteboard writes. The keyboard and disposable host each link a separate Rust feature without NSH or the speech engine. NSH v0.12.0 reads `UIApplication.sharedApplication` in its [iOS surface](https://github.com/longbridge/nsh/blob/7b4d3a743925613d6b709ed111032741c7f49383/crates/nsh-platform-ios/src/surface.rs#L2081). That API is unavailable to app extensions. The keyboard registers a Rust `UIInputViewController` subclass before calling `NSExtensionMain`. The test host uses UIKit directly to exercise a separate text client.

Swift has three system entry points.

| File | Required interface | Verification |
| --- | --- | --- |
| [main.swift](main.swift) | ActivityKit's generic `Activity<Recording>`, async updates and lifecycle stream, plus startup of the linked Rust app | Build the app, launch both sample and editor paths, check a Live Activity on device |
| [Control/Intents.swift](Control/Intents.swift) | `AudioRecordingIntent`, `LiveActivityIntent` and `@Parameter` declarations for Swift metadata extraction | Packaging checks both action identifiers in the app and control |
| [Control/Widgets.swift](Control/Widgets.swift) | WidgetKit's SwiftUI result builders for the control, Live Activity and Dynamic Island | Build the extension, then exercise the system control on device |

## Candidate storage

The app and keyboard need the same [registered App Group](https://developer.apple.com/documentation/xcode/configuring-app-groups). The control widget does not join it. The app atomically publishes a file under the group's Caches directory with complete file protection. It contains one text value, a random ID and timestamps. The [keyboard sandbox](https://developer.apple.com/documentation/uikit/configuring-open-access-for-a-custom-keyboard) permits read-only access to this container without Full Access. The extension never reads surrounding host text or the clipboard.

The 90-second check uses wall time and uptime. An expired file is unusable and the main app removes it at the next check, which may be after the process resumes. The app accepts up to 4096 UTF-8 bytes and rejects control characters, line breaks and directional overrides.

A touch starts against a specific offer and document ID. The extension creates an exclusive, empty receipt named for that offer in its **private** application support directory. Only the winning process can submit, after checking the shared file and target again. Receipt files hold no text, are excluded from backups and are pruned after a day on subsequent claims. The read-only extension cannot acknowledge insertion to the main app, so Revoke may stay visible until expiry. A crash between claim and insertion can consume a result without delivering it. Review the destination before sharing again.

## Requirements

- An arm64 iPhone running iOS 18 or later. The reference device is an iPhone 17. Older models need separate memory, speed and audio-route checks. Allow space for the roughly 832 MiB app and installation staging.
- Apple silicon Mac, Xcode with iOS and Simulator SDKs (tested with 26.5), Rust 1.97 or later, CMake, Python 3 and Git. Both builds use Xcode command-line tools directly.
- A paired development device, an existing Apple Development identity with its private key, and matching unexpired profiles. Use explicit IDs `com.chimein.ios` and `com.chimein.ios.keyboard` with the same App Group enabled. The default group is `group.com.chimein.ios`. Set `CHIMEIN_APP_GROUP` to reuse a dedicated authorized alternative. The control profile must cover `com.chimein.ios.control` and can be a wildcard. The script checks each profile before touching build output. It never modifies a developer account.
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
export KEYBOARD_PROFILE="/absolute/path/to/keyboard.mobileprovision"
export CONTROL_PROFILE="/absolute/path/to/control.mobileprovision"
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

### Independent keyboard host

After the simulator build, install the synthetic host, run its isolated App Group and private receipt checks, then open its text fields.

```sh
tests/host.sh "$SIM"
xcrun simctl launch --console "$SIM" com.chimein.fixture --check-candidates
xcrun simctl launch "$SIM" com.chimein.fixture
```

Use Settings on that simulator to add ChimeIn. In the fixture-input app, dictate the Chinese sample, share it and insert it between two characters in the host. Tap twice and verify one insertion. Repeat with the mixed sample, making a real key edit first. Switch fields during a pending offer and check that nothing is delivered until a new tap. Check expiry after 90 seconds, manual revocation, switching keyboards, typing, deletion and newline in the multiline field. The secure field must use the system keyboard. Relaunch the synthetic host with `--terminate-running-process` before the simulator ID and `--reject-keyboards` after the bundle ID to test a host that prohibits custom keyboards.

On a provisioned iPhone the owner should separately check both offline takes, keyboard activation and actual insertion in a disposable field, then try the optional control and cancel a take. Keep private content out of evidence.

Run the authorization, interruption and stop-order tests without using a microphone. The offline test additionally needs FFmpeg and the simulator sample build. It runs the same Rust recognizer in a network-denied macOS child process.

```sh
cargo test --locked --release --lib
cargo test --locked --release --test boundary
cargo fmt -- --check
for feature in app keyboard fixture; do
    cargo clippy --locked --release --target aarch64-apple-ios-sim --no-default-features --features "$feature" -- -D warnings
done
tests/offline.sh
```
