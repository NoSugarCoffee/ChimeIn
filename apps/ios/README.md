# ChimeIn for iPhone

Open ChimeIn once so the host app can deploy the local typing dictionary, then switch to the ChimeIn keyboard for everyday 26-key Pinyin and English. Voice is optional: download a light or high-accuracy local model from the host, then hold the keyboard **Space** key. Offline typing stays available before any speech model is installed.

Edit the transcript in place. **Copy** replaces the clipboard on this iPhone only. Switch apps, touch and hold the destination field and paste. ChimeIn never sends a message. **Next sentence** replaces the editor contents on successful recognition. Copy anything you need before another take or quitting. The app keeps one editor draft in memory. Use the optional keyboard to type directly or to insert a shared dictation result without touching the pasteboard.

## Keyboard setup

1. Open **Settings → General → Keyboard → Keyboards → Add New Keyboard**. On a Simplified Chinese system the keyboard is listed as **茶米输入法**; English keeps **ChimeIn**. Allow **Full Access**. If a Space hold reports that Full Access is off, the strip repeats that Settings path. ChimeIn uses that grant only for local App Group IPC with the host app. Audio never leaves this iPhone, and the keyboard extension makes no network requests. Bundle IDs, the App Group, and the `chimein://` scheme stay unchanged.
2. Open ChimeIn once. The host UI starts immediately, then copies the slim Apache-2.0 Pinyin dictionary into the shared container, compiles Rime artifacts in process-private storage, publishes those prebuilt files, and writes the personal dictionary. Offline typing is available after that handshake even when no speech model is installed. The App Group keeps only read-only shared YAML, prebuilt artifacts, and IPC files.
3. Return to the destination and hold the globe to select ChimeIn. Type Pinyin and watch the marked pre-edit plus the scrolling candidate bar. Tap a candidate or Space to commit the highlighted word. Enter commits the raw Pinyin while composing. When the field uses the default return key, Enter otherwise inserts a newline; other return-key types ignore Enter. **中/英** switches Chinese and English. **Shift** changes letter case. **123** and **#+＝** open number and symbol pages. Hold Delete to repeat. The globe key appears only when iOS asks for `needsInputModeSwitchKey`.
4. Hold **Space** for at least 350 ms to dictate. The idle Space key shows a microphone and **空格 · 长按语音** / **Space · Hold to speak**, and the strip reads **长按空格说话** / **Hold Space to speak**. VoiceOver uses **空格，长按说话** / **Space, hold to speak** while idle. A short Space press still commits the highlighted Pinyin candidate, or inserts a space when idle. Hold-to-talk starts only when Pinyin is not composing, so fast typing does not trigger it. The hold gives a light haptic and never inserts a space on release. If Full Access is off, the strip says to turn it on in Settings. If no local model is installed, the strip asks you to download one and the keyboard opens the host through the responder chain. If that open fails, the strip says the host did not open. When the host warm session is alive, the keyboard stays in the current app: hold sends `Start`, the Space key turns ChimeIn green and reads **松手结束 · 上滑取消** / **Release to finish · Slide up to cancel**, VoiceOver uses that same prompt, release sends `Stop`, and sliding up arms **松手取消** / **Release to cancel**. Releasing there, tapping the strip while dictation is in progress, or dismissing the keyboard sends `Cancel`. After recognition, stay on the ChimeIn keyboard: the result inserts on the same field, or tap the strip to insert. Results expire after 90 seconds and cannot insert twice. If the warm session is inactive, the keyboard walks the responder chain and calls `openURL:options:completionHandler:` with `chimein://voice-session?request_id=...` so the host can start standby. The host receives that URL through the scene `openURLContexts` path and the cold-launch URL option. A failed open replaces the opening banner instead of claiming the host is launching. Return to the original app afterwards.
5. **Share with keyboard** still offers an edited transcript for 90 seconds. Changing fields never inserts that shared offer on its own. The keyboard cannot identify a conversation.

## Jump-free warm session

Standby never starts on a cold launch. Turn on **Start jump-free dictation standby** in ChimeIn, or open the app from the keyboard Space hold. The host then keeps a background audio session so the system status bar shows the microphone indicator. During standby the host does not buffer, write, or recognize audio. PCM is captured on this iPhone only between keyboard `Start` and `Stop` / `Cancel`, or the 30-second utterance limit. Darwin notifications `com.chimein.ios.voice.cmd` and `com.chimein.ios.voice.state` carry no payload; command and result files stay in the App Group. After 5 idle minutes by default, or when you tap **Stop jump-free dictation standby**, the host stops the audio session, marks the heartbeat inactive, and releases the microphone. The idle timeout defaults to 300 seconds and is read from App Group `warm-settings.json` when present.

A claim is spent before [UIKit insertion](https://developer.apple.com/documentation/uikit/creating-a-custom-keyboard). A host may ignore an insertion and the proxy supplies no delivery receipt. Check the field before offering the draft again. [Secure and phone fields](https://developer.apple.com/documentation/uikit/configuring-a-custom-keyboard-interface) can force the system keyboard. Hosts can refuse custom keyboards. Use the main app and Copy only where pasting is appropriate.

## Recording control

On iOS 18+, first grant microphone access through a normal foreground take. With Live Activities available, add **ChimeIn** from the Control Center gallery or assign that control to a supported Action button. This optional path needs a device check. Activate the control, wait for **Listening** and expand the Live Activity. **Stop & share** explicitly offers that take to the keyboard after recognition. **Discard**, loss of the activity, interruption or the 30-second limit discards the recording. The activity displays status only. If starting or finishing fails, use the foreground editor and share manually.

The [audio recording intent](https://developer.apple.com/documentation/appintents/audiorecordingintent) requires an active Live Activity throughout recording. iOS can deny background execution. The control extension itself has no candidate access and does not download models.

## Implementation boundaries

The Rust app uses NSH for the editor and controls. Its AVFAudio and UIKit bindings handle microphone permission, audio sessions, PCM conversion, notifications, on-demand model download and explicit pasteboard writes. The keyboard and disposable host each link a separate Rust feature without NSH or the speech engine. NSH v0.12.0 reads `UIApplication.sharedApplication` in its [iOS surface](https://github.com/longbridge/nsh/blob/7b4d3a743925613d6b709ed111032741c7f49383/crates/nsh-platform-ios/src/surface.rs#L2081). That API is unavailable to app extensions. The keyboard registers a Rust `UIInputViewController` subclass before calling `NSExtensionMain`. The test host uses UIKit directly to exercise a separate text client.

The shared Rust surface is `chimein-core`: `TypingEngine`, `ShiftToggleTracker`, `PersonalDictionary` candidate fusion, and the curated `ModelRegistry`. iOS exposes that surface through a small C ABI in `src/ffi.rs` and through the keyboard and host Rust shells. Create a handle with `chimein_typing_session_create`, call `chimein_typing_session_open_rime` with the shared, user and prebuilt directories, then call `chimein_typing_process_char`; destroy the handle with `chimein_typing_session_destroy`. Opening Rime also loads the App Group `dictionary.json` published beside those directories. JSON strings returned by the ABI belong to the caller and must be released with `chimein_string_free`. `librime` 1.19.2 (`BSD-3-Clause`) and `rime-pinyin-simp` (`Apache-2.0`) stay behind that typing contract. The keyboard extension never links `transcribe.cpp`.

Swift has three system entry points.

| File | Required interface | Verification |
| --- | --- | --- |
| [main.swift](main.swift) | ActivityKit's generic `Activity<Recording>`, async updates and lifecycle stream, plus startup of the linked Rust app | Build the app, launch both sample and editor paths, check a Live Activity on device |
| [Control/Intents.swift](Control/Intents.swift) | `AudioRecordingIntent`, `LiveActivityIntent` and `@Parameter` declarations for Swift metadata extraction | Packaging checks both action identifiers in the app and control |
| [Control/Widgets.swift](Control/Widgets.swift) | WidgetKit's SwiftUI result builders for the control, Live Activity and Dynamic Island | Build the extension, then exercise the system control on device |

## App Group IPC

The app and keyboard need the same [registered App Group](https://developer.apple.com/documentation/xcode/configuring-app-groups). The control widget does not join it. Protocol version 1 writes strongly typed JSON for handshake, personal-dictionary snapshots, and voice request or result messages. Phase 2C adds warm-session heartbeat, hold-to-talk commands, a launch ticket, and idle-timeout settings beside those v1 files. Payloads stay on device, reject URLs except the local `chimein://voice-session` opener, never include audio, and never read the clipboard. With Full Access, an empty keyboard candidate strip can request dictation; the host shows that request, and sharing a transcript publishes the result for one keyboard insertion.

The host deploys Rime into the group as read-only shared YAML, compiled prebuilt artifacts, and the personal dictionary. Host and keyboard each keep a process-private Rime user directory so LevelDB locks never live in the App Group. The keyboard loads published artifacts read-only, retries opening Rime while the host is still publishing, and closes Rime when the keyboard disappears, releasing those locks before iOS can suspend the extension. Schema compilation stays in the host so the extension can remain under the 35 MB keyboard budget used for this phase, well below the 50–70 MB Jetsam ceiling. A later host launch reuses published prebuilt artifacts when the bundled YAML is unchanged.

[Full Access](https://developer.apple.com/documentation/uikit/configuring-open-access-for-a-custom-keyboard) is required for this bidirectional local container. The keyboard still never reads surrounding host text except through the document proxy APIs needed to insert the user's own composition, and it never reads the clipboard. A finished voice insertion uses `documentContextBeforeInput` and `documentContextAfterInput` with the shared trailing-period rule: same-line mid-sentence insertions and `URL` or `Web Search` keyboard traits without surrounding line breaks drop a trailing statement period, and secure or password fields are not read.

The previous 90-second candidate file remains for explicit dictation sharing. The app atomically publishes that file under the group's Caches directory with complete file protection. It contains one text value, a random ID and timestamps. The 90-second check uses wall time and uptime. An expired file is unusable and the main app removes it at the next check, which may be after the process resumes. The app accepts up to 4096 UTF-8 bytes and rejects control characters, line breaks and directional overrides.

A touch starts against a specific offer and document ID. The extension creates an exclusive, empty receipt named for that offer in its **private** application support directory. Only the winning process can submit, after checking the shared file and target again. Receipt files hold no text, are excluded from backups and are pruned after a day on subsequent claims. A crash between claim and insertion can consume a result without delivering it. Review the destination before sharing again.

## Requirements

- An arm64 iPhone running iOS 18 or later. The reference device is an iPhone 17. Older models need separate memory, speed and audio-route checks. The installed app no longer carries the roughly 850 MB speech weights; leave room for an optional on-demand model download after install.
- Apple silicon Mac, Xcode with iOS and Simulator SDKs (tested with 26.5), Rust 1.97 or later, CMake, Python 3 and Git. Both builds use Xcode command-line tools directly.
- A paired development device, an existing Apple Development identity with its private key, and matching unexpired profiles. Use explicit IDs `com.chimein.ios` and `com.chimein.ios.keyboard` with the same App Group enabled. The default group is `group.com.chimein.ios`. Set `CHIMEIN_APP_GROUP` to reuse a dedicated authorized alternative. The control profile must cover `com.chimein.ios.control` and can be a wildcard. The script checks each profile before touching build output. It never modifies a developer account.
- Optional [Qwen3-ASR 0.6B Q8_0](https://huggingface.co/handy-computer/Qwen3-ASR-0.6B-gguf/tree/e4e16599b900eb0cb36e524514756bb92eb092b7) (Apache-2.0) from the shared [catalog](../../crates/chimein-core/src/registry.rs). The host downloads the pinned revision on first voice use, checks byte length and SHA-256, and caches the file in the App Group. Recognition uses transcribe.cpp on CPU, including in airplane mode after the model is present. It needs neither a system speech pack nor speech service authorization.
- Typing data: MIT `default.yaml` and `chimein_pinyin.schema.yaml`, plus Apache-2.0 `pinyin_simp.dict.yaml` (`e341598343a0f0f2035bb1aafc34a7f3bb7887deeecb3f60796262aaa2983e6b`). Packaging pins those files and rejects a digest mismatch. No GPL or LGPL dictionary is bundled.

## Build

From this directory, install the Rust targets if needed.

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
```

`./package.sh simulator` or `./package.sh device` cross-compiles static librime and its dependencies through `./prepare-librime-ios.sh`, then links those archives into the host and keyboard. The first native build downloads the pinned source archives and can take several minutes. Speech weights are not copied into the app bundle.

For sample verification, keep a local copy of the pinned model on the Mac. The offline test stages that file through `CHIMEIN_IOS_MODEL_DIR` instead of the bundle.

```sh
mkdir -p build
export MODEL="$PWD/build/Qwen3-ASR-0.6B-Q8_0.gguf"
curl -fL https://huggingface.co/handy-computer/Qwen3-ASR-0.6B-gguf/resolve/e4e16599b900eb0cb36e524514756bb92eb092b7/Qwen3-ASR-0.6B-Q8_0.gguf -o "$MODEL"
```

The first app build fetches pinned NSH and Cargo dependencies. For private verification, prefix either package command with `SAMPLES=1` to generate two synthetic clips with the Mac's Tingting voice. Keep sample builds and signed profiles private.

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

- **Samples** run through the shared PCM buffer, mono conversion, 16 kHz resampling and recognition. Stage the pinned model in the App Group before launching `--verify-samples`; that mode does not download models. Check both lines for the afternoon walk and the Lisa/API request. The command exits after two clips. No microphone or clipboard is needed.
- **Simulator UI** runs with `--fixture-input`. If no model is cached, tap **Download model**. Tap Start and Stop, edit the Chinese transcript and tap Copy. Check the console for `Fixture pasteboard matches editor: true` from a private pasteboard. Record the next sentence and check that Lisa and API appear. This test substitutes input clips at Stop and bypasses hardware capture.
- **Permission denial** on the disposable simulator only. Terminate the fixture run, run `xcrun simctl privacy "$SIM" revoke microphone com.chimein.ios`, then launch normally. Tap Start and verify the microphone settings hint and Retry. For a missing model, launch a fresh App Group with no staged weights. The editor should remain available, offline typing should still work after the host handshake, and the model button should offer a download. Capture proof with `xcrun simctl io "$SIM" screenshot result.png`. Shut down and delete only the simulator you created.
- **Owner check** in airplane mode with Wi-Fi off. After the model is cached, launch cold, grant microphone access, speak a short Mandarin sentence, stop, edit, copy and paste into a disposable field. Repeat with English names and abbreviations. Verify the mic indicator clears after Stop. Switch away mid-take and confirm recording ends, partial audio is discarded and the previous draft survives. Return, retry and confirm a fresh take works. Record model, OS and outcome without saving private speech.

### Independent keyboard host

After the simulator build, install the synthetic host, run its isolated App Group and private receipt checks, then open its text fields.

```sh
tests/host.sh "$SIM"
xcrun simctl launch --console "$SIM" com.chimein.fixture --check-candidates
xcrun simctl launch "$SIM" com.chimein.fixture
```

Use Settings on that simulator to add ChimeIn and allow Full Access. Open ChimeIn once so the App Group handshake can finish. Type `nihao`, confirm marked Pinyin and a Chinese candidate, then commit with Space. Tap **中/英** and confirm English letters insert directly. Open **123** and **#+＝**, then return with **ABC**. In the fixture-input app, dictate the Chinese sample and confirm the keyboard Voice strip can insert it, or share it and insert it between two characters in the host. Tap twice and verify one insertion. Repeat with the mixed sample, making a real key edit first. Switch fields during a pending offer and check that nothing is delivered until a new tap. Check expiry after 90 seconds, manual revocation, switching keyboards, typing, deletion and newline in the multiline field. The secure field must use the system keyboard. Relaunch the synthetic host with `--terminate-running-process` before the simulator ID and `--reject-keyboards` after the bundle ID to test a host that prohibits custom keyboards.

On a provisioned iPhone the owner should separately check both offline takes, keyboard activation, Full Access disclosure, Pinyin typing and actual insertion in a disposable field, then try the optional control and cancel a take. Keep private content out of evidence.

### Space hold and warm-session device checklist

Confirm these on a provisioned iPhone. The simulator can check the host toggle and URL scheme, but background audio and the status-bar microphone indicator need a real device.

1. Cold-launch ChimeIn and confirm standby stays off: no microphone indicator until you tap **Start jump-free dictation standby** or hold Space in the keyboard.
2. Short-press Space: composing commits the highlighted candidate; idle inserts a space. Fast Pinyin typing must not start dictation.
3. With standby off, hold Space: the host opens through `chimein://voice-session` and the strip must not claim success if the open callback returns false. After returning to the original app, a later hold should stay in that app. Confirm a Simplified Chinese device shows the Home Screen and keyboard name **茶米输入法**.
4. With standby on, hold Space and confirm the Space key shows the release and slide-up cancel hint, VoiceOver announces that same hint, release transcribes on device, and the result inserts once. Slide up and release, tap the strip, or dismiss the keyboard to cancel without inserting.
5. Confirm the status-bar microphone indicator is visible during standby, and that ChimeIn stores no audio until Start.
6. Leave standby idle for 5 minutes, or tap **Stop jump-free dictation standby**, and confirm the indicator clears and the next hold opens ChimeIn again.
7. Reject a crafted `chimein://` URL that is not the `voice-session` whitelist and confirm standby does not start.

Run the authorization, interruption and stop-order tests without using a microphone. The offline test additionally needs FFmpeg and a staged model file. It runs the same Rust recognizer in a network-denied macOS child process.

```sh
cargo test --locked --release --lib
cargo test --locked --release --test boundary
cargo fmt -- --check
for feature in app keyboard fixture; do
    cargo clippy --locked --release --target aarch64-apple-ios-sim --no-default-features --features "$feature" -- -D warnings
done
tests/offline.sh
```
