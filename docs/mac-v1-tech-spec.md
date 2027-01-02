# ChimeIn — macOS Milestone 1 Technical Implementation Specification

**Status:** Active Technical Spec · **Target:** macOS 14.0+ (Apple Silicon) · **License:** MIT  
**Companion Docs:** [Architecture](architecture.md) · [macOS Milestone 1 Product Spec](mac-v1-spec.md) · [Design System](../DESIGN.md) · [Handy Upstream Ledger](upstream/HANDY_LEDGER.md) · [Acceptance Register](mac-acceptance-register.csv)

---

## 1. Repository Topology & Upstream Sync Policy

ChimeIn is maintained as a **clean, independent repository** (`NoSugarCoffee/ChimeIn`) with zero Tauri/React/WebView dependencies ([ADR-0001](adr/0001-native-macos-shell-over-electron-and-tauri.md)). It reuses MIT-licensed audio capture, VAD, and child-process inference modules from [`cjpais/Handy`](https://github.com/cjpais/Handy) ([ADR-0002](adr/0002-handy-worker-isolation-with-transcribe-cpp.md)) tracked via [HANDY_LEDGER.md](upstream/HANDY_LEDGER.md) and [`scripts/sync-handy-upstream.sh`](../scripts/sync-handy-upstream.sh).

```text
ChimeIn/
├── Cargo.toml                           # Workspace root: crates/chimein-core, apps/macos
├── THIRD_PARTY_NOTICES.md               # MIT attribution for cjpais/Handy & longbridge/nsh
├── scripts/
│   └── sync-handy-upstream.sh           # Syncs pinned Handy core modules & verifies diff
├── assets/brand/                        # G-M3 B SVGs & rasterized PNGs
├── crates/
│   └── chimein-core/                    # OS-agnostic pure Rust core & seam traits (100% unit-tested)
│       └── src/
│           ├── session.rs               # SessionEngine state machine (explicit monotonic Instant)
│           ├── recovery.rs              # Dual-slot RecoveryStore (5m failed / 60s succeeded, generation IDs)
│           ├── registry.rs              # ModelRegistry (pinned catalog, SHA-256, HF cache reuse, atomic .part)
│           ├── recognizer.rs            # SpeechRecognizer seam trait + AsrCapabilities + FakeRecognizer
│           ├── processor.rs             # TextProcessor seam trait + PassthroughProcessor + Non-Agent checks
│           ├── settings.rs              # Versioned Preferences v2 + ShortcutBinding validator
│           └── i18n.rs                  # Bilingual zh-Hans & en string table (follows macOS locale)
└── apps/
    └── macos/                           # Native macOS app (Rust + NSH + AppKit via objc2 + transcribe-cpp Metal)
        ├── Cargo.toml
        ├── Info.plist                   # com.chimein.inputmethod.chimein Input Method bundle
        ├── toolchain.sh                 # Rust toolchain and pinned NSH checkout
        ├── package.sh                   # Native binaries, resources and signing
        ├── package-pkg.sh               # Standard pkg into /Library/Input Methods/ChimeIn.app
        ├── test-native.sh               # Native checks and helper build
        ├── tests/native.rs              # Main-thread offscreen editor and isolated pasteboard
        └── src/
            ├── mac/                     # AppKit, shortcuts, Keychain, AX, delivery and practice
            ├── bin/inline.rs            # InputMethodKit server and input controller
            ├── text.rs                  # AppKit text adapter
            ├── wire.rs                  # Unix socket framing and peer checks
            ├── main.rs                  # Worker entrypoint, CLI probes, NSH settings window and navigation
            ├── settings.rs              # Shared page, group, row and control components
            ├── shortcut_ui.rs           # Hold and toggle shortcut recorders
            ├── dictionary_ui.rs         # Built-in terms, personal terms and import preview
            ├── models.rs                # Installed speech model picker and model catalog
            ├── hud.rs                   # Material 3 Expressive Light/Dark Floating Capsule + unit tests
            ├── theme.rs                 # DESIGN.md Light/Dark semantic color tokens
            ├── capture.rs               # TranscribeCppBatch/Stream adapters, Silero VAD, 5s silence, 50s/60s cap
            ├── audio_toolkit/           # Synced from cjpais/Handy (MIT)
            ├── engine_supervisor/       # Synced from cjpais/Handy (MIT)
            └── memory.rs                # Synced from cjpais/Handy (MIT)
```

- **Pinned UI dependency:** `longbridge/nsh` (`v0.12.0`, commit `7b4d3a743925613d6b709ed111032741c7f49383`) checked out into ignored `apps/macos/vendor/nsh` by `package.sh`.
- **Pinned ASR runtime:** `transcribe-cpp = "=0.6.0"` with `metal` feature, isolated inside `engine_supervisor` child process invoked with the worker flag on the same binary (`ChimeIn.app/Contents/MacOS/chimein`).

---

## 2. Threading, Event-Loop & Concurrency Model

Every subsystem owns a single concurrency domain; cross-thread state mutation is forbidden.

| Domain | Thread / Process | Responsibilities | Communication Mechanism |
|---|---|---|---|
| **AppKit Main Thread** | macOS Main Thread | `NSStatusItem` menu bar, global `NSEvent` monitors, `AVCaptureDevice` checks, inline shortcut capture, Accessibility (`AXUIElement`) snapshot/delivery, `NSPasteboard` explicit copy, `NSWorkspace` Sleep/Lock notifications. | Enqueues typed Rust messages on the UI channel. |
| **NSH UI Executor** | NSH Event Loop | Owns `SessionEngine`, `RecoveryStore`, `Preferences`, `Hud` overlay state, reactive NSH UI signals, and all state transitions. | Receives `Message` on the Rust channel and dispatches AppKit work to the main queue. |
| **Capture & VAD Thread** | Per-session OS thread | Runs `handy-recorder` audio callback (or bundled 16 kHz `sample.wav`), `SileroVad` + `SmoothedVad`, 5 s initial silence detector, 50 s warning timer, 60 s duration cap, and `SpeechRecognizer` stream/batch handoff. | Receives `CaptureAction` (`Stop` / `Cancel`) via `std::sync::mpsc`; sends `CaptureEvent` (`Ready`, `Meter`, `Preview`, `DurationWarning`, `Finishing`, `Done`, `Cancelled`, `Failed`) to `AppMsg`. |
| **Inference Worker** | Child OS Process (`engine_supervisor`) | Loads Metal GGUF weights from the five-model `V1_CATALOG` (`Qwen3-ASR 0.6B` / `1.7B`, `SenseVoice Small`, `Parakeet TDT 0.6B v2`, and `Nemotron 3.5 Streaming 0.6B`) and executes `transcribe.cpp` inference. | Framed stdin/stdout binary protocol managed by `EngineSupervisor`. A Metal crash or OOM terminates only the child process; the host app survives with recovery slots intact. |
| **Model Download Thread** | Detached OS thread | Streams pinned HuggingFace HTTPS URL via `curl` / HTTP client into `ModelRegistry::stage_from_reader` with SHA-256 verification and `AtomicBool` cancel flag. | Emits `DownloadProgress` / `DownloadFinished` messages to NSH UI executor. |

### Ordering & Race Invariants
1. **SessionId fencing:** Every async callback carries `session_id: u64`. Any audio frame, partial preview, final transcript, timeout, or delivery receipt with `session_id != engine.id()` is silently dropped.
2. **Generation fencing:** Every recovery slot entry carries a monotonic `generation: u64`. Expiry timers, Copy callbacks, and Dismiss requests verify `(slot_kind, generation)` before mutating or reporting status (`M82`, `M111`).
3. **Single-use write permit.** The session supplies an absolute deadline. Cancellation revokes the atomic ticket before queuing cleanup. The main thread claims the ticket once after checking the original target.
4. **Lock & Sleep purge:** Observing `NSWorkspace.willSleepNotification`, `com.apple.screenIsLocked`, or `NSApplication.willTerminateNotification` cancels active capture, revokes `WritePermit`, and invokes `RecoveryStore::purge_all()` without touching the system clipboard (`M60`).

---

## 3. Core Crate Contracts (`crates/chimein-core`)

`chimein-core` has zero macOS or UI dependencies and runs under standard `cargo test -p chimein-core`.

### 3.1 `SessionEngine` (`session.rs`)
- **States:** `Idle` → `Recording` → `Stopping(StopReason)` → `Transcribing(StopReason)` → `AwaitingReceipt { text, draft_only }` → `Idle`.
- **Deadlines:** `WRITE_PERMIT_LIMIT = 5 s`, `INITIAL_SILENCE_LIMIT = 5 s`, `DURATION_WARNING_AT = 50 s`, `MAX_RECORDING_DURATION = 60 s`.
- **Duration cap rule:** `StopReason::DurationCap` sets `draft_only = true`, routing the final transcript directly to `RecoveryStore::record_failed(..., DraftReason::DurationLimit)` without invoking host insertion (`M65`).

### 3.2 `RecoveryStore` (`recovery.rs`)
- **Slots:** `latest_failed` (`300 s` TTL, tagged `NotInserted | Uncertain | DurationLimit`) and `latest_succeeded` (`60 s` TTL).
- **Non-blocking invariant:** `can_start_next_session()` always returns `true`. A new failure replaces `latest_failed` immediately with a fresh generation and 5-minute TTL while leaving `latest_succeeded` intact (`M66`, `M81–M83`).

### 3.3 `ModelRegistry` (`registry.rs`)
- **Managed directory:** `~/Library/Application Support/com.chimein.macos/models/<model-id>/<filename>`.
- **Read-only shared cache lookup:** `~/.cache/huggingface/hub/models--<org>--<repo>/snapshots/<revision>/<filename>`.
- **Pinned macOS Catalog (`V1_CATALOG`):**

| Model ID | Filename | Exact Bytes | SHA-256 | Revision | Streaming | Default Lang |
|---|---|---:|---|---|---|---|
| `qwen3-asr-0.6b` | `Qwen3-ASR-0.6B-Q8_0.gguf` | `850,423,456` | `f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8` | `e4e16599b900eb0cb36e524514756bb92eb092b7` | `false` | `auto` (`None`) |
| `qwen3-asr-1.7b` | `Qwen3-ASR-1.7B-Q8_0.gguf` | `2,185,030,624` | `9a0d81792dfea2d5f278b8a63deb3ea6e02139ce42c2301f32ea19c4f77526b7` | `92282af1610a2db19d66f2bef1e260f5deca782d` | `false` | `auto` (`None`) |
| `sensevoice-small` | `SenseVoiceSmall-Q8_0.gguf` | `252,684,608` | `6c759ee4c9748c9b3f7a5a60ca74f0f7e685fb9d45d1378fce7cfd62f59adf29` | `4a08b8e900b38a977e32eb08d5d0697d6e72ba04` | `false` | `auto` (`None`) |
| `parakeet-tdt-0.6b-v2` | `parakeet-tdt-0.6b-v2-Q8_0.gguf` | `729,574,912` | `f0d0e99cebb6d3b83f1f7069b82b5d3c2e39a54545b0da039cb4bafd9c4e5caa` | `07cee0616125a08ef619729bb47f40ef747e4bc4` | `false` | `"en"` |
| `nemotron-3.5-streaming-0.6b` | `nemotron-3.5-asr-streaming-0.6b-Q8_0.gguf` | `751,094,240` | `b94545b313b3223fda7b2857a52681da813935c2127643d1e9ff0c23d988089c` | `6d44e540bc31b0de1dbe174a3cea87f53a7f22fb` | `true` | `auto` (`None`) |

- **Integrity & cleanup:** Downloads stream into `<dest>.part`, compute SHA-256 incrementally, assert `written == desc.bytes && digest == desc.sha256`, and `fs::rename` atomically. `remove_managed` deletes only files under `com.chimein.macos/models/` (`M84–M85`).

### 3.4 `SpeechRecognizer` & `TextProcessor` Seams (`recognizer.rs`, `processor.rs`)
- `SpeechRecognizer` exposes `AsrCapabilities { id, native_streaming, incremental_live_preview, supports_hotwords, locality }`. Live Preview is enabled only when `supports_live_preview()` is true: `native_streaming` for `Nemotron 3.5`, or `incremental_live_preview` for `Qwen3-ASR 0.6B`. A clean profile defaults `qwen_live_preview` on. A preferences file that omits `qwen_live_preview`, and an explicit saved `false`, both stay off. Batch-only models cannot turn Live Preview on in place.
- `TextProcessor` enforces a pure text-in/text-out interface (`TextProcessRequest -> ProcessedText`). Milestone 1 wires `PassthroughProcessor` (zero latency, verbatim output, non-agent checks `M103–M106`). Milestone 1.1 drops in local LLM and opt-in BYOK adapters with fail-closed `cloud_consent_token` checks.

### 3.5 `Preferences` & Shortcut Validation (`settings.rs`)
- **Path:** `~/Library/Application Support/com.chimein.macos/preferences.json` (atomic `.tmp` + `rename`).
- **Trailing period:** `crates/chimein-core/src/punctuation.rs` adjusts the finished string after spacing. `omit_trailing_period` defaults to false, and a preferences file that omits the key stays false. macOS reads at most 8 UTF-16 units after the caret through `AXStringForRange`, or through the IMK `stringFromRange` / `attributedSubstringFromRange` path, and classifies native single-line controls only by `AXSearchField`, `AXComboBox`, and `AXTextField`. `AXTextArea`, `AXWebArea`, controls nested inside an `AXWebArea`, and secure fields are not single-line. A failed read leaves `after_caret` unset.
- **Schema (`v2`):**
```json
{
  "schema_version": 2,
  "selected_model_id": "qwen3-asr-0.6b",
  "live_preview": false,
  "qwen_live_preview": true,
  "omit_trailing_period": false,
  "hold_shortcut": {
    "kind": "solo_modifier",
    "key_code": 56,
    "modifier_mask": 1,
    "side": "left",
    "label": "Left ⇧ Shift"
  },
  "hands_free_shortcut": null,
  "microphone_id": null,
  "onboarding_completed": false
}
```
- **Supported `ShortcutKind` values:** Shortcut JSON keeps the original `kind`, `key_code`, `modifier_mask`, `side`, and `label` shape. That binding format is independent of preferences schema v2 and stays backward-compatible with files written as schema 1.
  - `solo_modifier`: side-specific modifier (`Left`/`Right` Shift, Control, Option, Command) or `Fn`.
  - `modifier_combo`: multi-modifier combination (`key_code: 0`, `modifier_mask` with `≥ 2` bits across `Shift=1`, `Control=2`, `Option=4`, `Command=8`, `Fn=16`; formatted canonically with `Fn`, `⌃`, `⌥`, `⇧`, `⌘`, e.g. `⌃+⌥`, `⌥+⌘`, `⌃+⇧`, `Fn+⌥`).
  - `function_key`: unmodified OS-exposed function key (`F1`–`F20`).
  - `chord`: one or more modifiers + non-modifier key (e.g. `⌥+Space`, `⇧+⌘+D`, `⌃+Space`, `⌥+F5`), formatted canonically for `zh-Hans` and `en`.
- **Validation rules (`M93–M102`):** Clean install defaults to `hold_shortcut: null`, `hands_free_shortcut: null`. Rejects Return (`36`), Keypad Enter (`76`), Esc (`53`), Caps Lock (`57`), unmodified non-function typing keys (`A`, `Space`, `Backspace`, `Tab`, etc.), `Shift`-only non-function chords, reserved system chords (`Cmd+Q/W/C/V/X/Z/Tab/Space/Backspace`), unknown modifier bits, mismatched solo modifier key/mask pairs, malformed modifier combos (`< 2` bits), and Hold/Hands-Free duplicates or modifier-combo prefix overlaps.

---

## 4. Rust platform boundary

`main.rs` owns the NSH settings window, capture lifecycle, writing pipeline and recovery slots. `hud.rs` draws the nonactivating overlay. `mac/` uses objc2 bindings for AppKit, Accessibility, AVFoundation and Security. AppKit actions and AX observers stay on the main thread. The host keeps only typed Rust messages and calls across these modules.

### 4.1 Activation and delivery

When Accessibility is granted, `mac/shortcuts.rs` installs an active `CGEventTap` (`SessionEventTap`, `HeadInsertEventTap`, `Default`) on the main `CFRunLoop` (re-enabling automatically on tap timeout and falling back to read-only `NSEvent` monitors when Accessibility is absent, in which case external-app events cannot be suppressed until Accessibility is granted). For `Chord` and `FunctionKey` bindings in Hold or Toggle mode, the active tap suppresses the triggered `KeyDown`, its autorepeat (`CGEventField::KeyboardEventAutorepeat`) events, and its matching `KeyUp` so no stray characters leak into the focused editor. For `ModifierCombo` Hold bindings, recording starts when the exact modifier set is held and stops on the first required modifier release; for `Chord` Hold bindings, releasing either the trigger key or any required modifier stops recording. App focus changes (`NSWorkspaceDidActivateApplicationNotification`), modifier flag resets, and `Esc` cancellation stop any active hold and reset the state machine cleanly to prevent stuck holds or latches. The shortcut monitor captures a target before emitting `HoldPress` or `HandsFreeToggle`. The session passes the matching token to `delivery::start`. A new token cannot claim an earlier target. An active input-method lease owns any inline text. Other sessions preview in the HUD. A change of focus, input source, selection or editor contents invalidates delivery.

`delivery::finish` checks the original target and remaining permit. The host can commit an owned composition, set selected text at an empty caret, or post one modifier-free Unicode event pair to an eligible editor. A Unicode payload must fit 8192 UTF-16 units and contain no control characters, line separators or function keys. No editor route writes to the clipboard.

For a shortcut with explicit AX no-value focus, or a focused control that is not an editor, capture a clipboard destination and its change count. Desktop groups, web areas, message lists and read-only surfaces qualify when they expose no text role, `AXEditable` or writable web area. Standard text roles remain editors even if a host reports them as not writable. Chromium settable flags on buttons and layout groups, read-only character counts and collapsed selections are not editor evidence. Unsupported focus queries and failed editor checks remain ineligible. Recheck the same process, focused elements, input source and document throughout the session; do not key identity on the window title. On the main thread, prepare a plain-text item before claiming the permit, check the change count and replace the local pasteboard once with `CurrentHostOnly`. Confirm the same generation and text before returning `Copied`. AppKit separates taking ownership from writing. A failure after takeover can leave the board empty. Never read or restore the old payload over a newer owner. Preserve an unconfirmed copy as a failed draft.

### 4.2 Receipts

The main queue sends `Message::Delivery(ticket, Receipt)` to the NSH event loop. `Field` and `Caption` select a preview surface. `Entered` requires confirming evidence. `Local` retains a local-only result. `Draft` indicates no write. `Uncertain` preserves the result for inspection after an unconfirmed write. `Denied`, `Interrupted` and `Cancelled` end protected, invalidated or cancelled work. Event readback may poll three times without resubmission.

---

## 5. Unix Socket IPC Protocol (`ChimeInIME` ↔ host `chimein`)

- **Bundle ID:** `com.chimein.inputmethod.chimein` for both processes. macOS enumerates an input source only when the identifier contains `.inputmethod.`. The Input Method executable is `ChimeInIME`; the dictation host executable is `chimein`. Both live in `/Library/Input Methods/ChimeIn.app` (local tests may use `~/Library/Input Methods/ChimeIn.app`).
- **Input mode ID:** `com.chimein.inputmethod.chimein.pinyin`.
- **Display names:** UTF-16 `InfoPlist.strings` in `Resources/zh-Hans.lproj/InfoPlist.strings` (`茶米输入法`) and `Resources/en.lproj/InfoPlist.strings` (`ChimeIn`). With `CFBundleDevelopmentRegion=en`, locales outside `zh-Hans` automatically fall back to `en.lproj/InfoPlist.strings`; no unlocalized root `Resources/InfoPlist.strings` is bundled because CoreFoundation resolves root strings ahead of `.lproj` localizations.
- **Socket path:** `<NSTemporaryDirectory()>/chimein-inline-v1.sock`, permissions `0600` (user-only).
- **Peer authentication (both sides):**
  - Checks `getpeereid(fd) == getuid()` and `LOCAL_PEERPID`.
  - Both processes present bundle ID `com.chimein.inputmethod.chimein`. Each side accepts only the canonical installed peer executable under `/Library/Input Methods/ChimeIn.app` or `~/Library/Input Methods/ChimeIn.app`, or its own exact canonical sibling executable inside the same `.app` bundle during local testing (never an arbitrary suffix-matched path). Data stays in `~/Library/Application Support/com.chimein.macos/` and BYOK keys stay in Keychain service `com.chimein.macos.byok`.
- **Wire framing:** `uint32_be length` (`<= 131,072` bytes) + UTF-8 JSON `{"op":"begin|update|finish|cancel","session":"<uuid>","target":<pid>,"text":"..."}` → 1-byte `EditResult` reply (`0=unavailable, 1=applied, 2=interrupted, 3=uncertain, 4=guarded`), `650 ms` socket timeout, 70 s stale-lease reaper.

---

## 6. Material 3 Expressive HUD & App Shell (`theme.rs`, `hud.rs`, `main.rs`)

Strictly implements [DESIGN.md](../DESIGN.md) with zero `NSGlassEffectView` / Liquid Glass dependency (works identically on macOS 14+):

- **Color Roles (`theme.rs`):** Light (`#eef3fa` canvas, `#ffffff` sheets, `#d5e0f0` 1px border, `#0b57d0` cobalt primary, `#0d9488` acoustic teal) and Dark (`#0b0f18` canvas, `#151d2b` sheets, `#273650` 1px border, `#8ab4f8` sky primary, `#2dd4bf` luminous teal), dynamically queried from `chimein_is_dark_mode()`.
- **Floating Voice Capsule (`hud.rs`):**
  - Compact listening pill (`96 × 34 pt`, `rx = 17`) with **7 rounded cobalt/teal bars** (`2.5 pt` wide, center harmonic peak accented in `#0d9488` / `#2dd4bf`), driven by real RMS energy with speech noise-floor gating and fast silence settle.
  - Live Preview pill (`112–288 × 34 pt`) only when `supports_live_preview() == true` and Live Preview is active; grapheme-safe scrolling (`unicode-segmentation`), distinct committed/tentative contrast.
  - Finishing holds compact width for `160 ms` (`DELAY = 0.16`), then spring-morphs (`~240 ms`) to `154 × 34 pt` with cobalt/sky spinner and localized label (`正在转写…` / `Transcribing…`).
  - Quiet `~350 ms` exit with zero success checkmark; `Reduce Motion` disables travel/expansion and uses crisp static updates.
  - Non-blocking notices use amber tint (`#b45309` / `#fbbf24`) for `DraftOnly` / `CheckTarget` / `DurationLimit`.
- **Settings window (`main.rs`, `settings.rs`):** A persistent sidebar selects one of five scrollable pages. Each uses a title, at most one primary action and groups of rows in flat panels. Place the static `v<package.version>` label outside the scroll area at the bottom right, aligned with the panels’ right edge.
  - **Dictation:** Use a title-only header. Keep failed drafts above Input. Give each shortcut its own keycap row. Refresh input devices when the Microphone menu opens. List installed speech models followed by Compare and Download Models…, which opens Models without starting a transfer. Follow with Live Preview and a Writing tools row showing the effective route.
  - **Writing:** Bind separate switches to Smart Organization, English Proofreading and Translate on request. Place the Translate to menu below translation. Mark the active connection with a check and put Use or Stop Using, Edit…, Test and Delete in each connection’s Manage… menu. Render key status from cached state, not a Keychain query.
  - **Dictionary:** Separate the Developer terms switch from personal entries. Show aliases or casing-only status and Remove for each entry. Preview import rows by status and commit only new terms.
  - **Models:** Split the five pinned models into up to two flat panels (**On this Mac** and, while any remain uninstalled or corrupted, **Available to download**). Each row shows the model name, compact language/role pills (plus a `Live Preview` waveform pill on Nemotron and a non-waveform `Live Preview` pill on `Qwen3-ASR 0.6B`), an aligned visual comparison strip of proportional **Quality** and **Speed** bars plus iconized file size, and quiet license attribution (beside the header pills on downloadable rows, and in a compact footer with installation origin and low-chrome `Redownload` / managed-only `Remove` links on installed rows). Support progress, cancellation, SHA-256 verification and retry.
  - **Privacy:** Explain local audio and dictionary processing. Bind each cloud text consent switch to its feature and active destination, defaulting to off. Disable the switches and explain why for missing or loopback destinations. Offer Revoke All. In System permissions, show Microphone and Accessibility status with links to their macOS settings. Recheck Permissions beside the group heading refreshes both and displays feedback.

**Dictation setup:** Only new profiles with no preferences, dictionary or connections start the inline guide. Persist `onboarding_in_progress` only while pending, including across incidental model saves. Finish Setup atomically saves `onboarding_completed: true` and removes the pending marker. Legacy profiles with no marker stay in daily mode regardless of their old completion bit. Dictation Help expands for this visit only. Setup and Help offer Play Sample and Practice when a model is ready.

**Try dictation:** The secondary Start / Finish control in Setup and help sends `Message::Toggle`. Disable it while the model is unavailable or the session is finishing. For a non-sample `Receipt::Local`, match the success and original by recovery generation and reveal the rows below the trial with `ScrollAlignment::Nearest`. Keep other results and their originals above Input. Cross-App Setup explains shortcut and Accessibility requirements separately.

---

## 7. Build, Signing, Packaging & Upgrade Pipeline (`apps/macos/package.sh`)

1. Ensures `vendor/nsh` matches pinned commit `7b4d3a743925613d6b709ed111032741c7f49383`.
2. Generates bundled mixed Chinese-English `out/sample.wav` (`16 kHz`, mono, `LEI16`) if absent and stages `out/silero.gguf`.
3. Builds `chimein` and `ChimeInIME` with `cargo build --locked --release` in `apps/macos`.
4. Generates `ChimeIn.icns` from `assets/brand/chimein-icon-1024.png` via `sips` + `iconutil`, and rasterizes `chimein-mark-mono.svg` as a transparent black **G-M3 B** template (`menu-template@2x.png`, 36 × 36 px). The input method bundle uses both resources. AppKit tints the status image at 18 pt.
5. Assembles `out/ChimeIn.app` (`com.chimein.inputmethod.chimein`, executable `ChimeInIME`) with UTF-16 `InfoPlist.strings` in `Resources/`, `zh-Hans.lproj`, and `en.lproj`. `package-pkg.sh` builds a `.pkg` whose payload is `Library/Input Methods/ChimeIn.app`. The postinstall script fixes ownership and permissions, removes leftover `ChimeIn Inline.app` copies, and registers the input source. It never reads or clears Application Support or Keychain.
6. Signs both executables, the bundled dylib, and the app with an explicit identity or a locally available development or distribution certificate, falling back to ad-hoc signing. See the [release guide](release.md) for the forced ad-hoc rehearsal and the separate distribution gates.

---

## 8. Verification & Test Matrix Mapping

| Verification Command | Covered Modules & Acceptance Cases |
|---|---|
| `cargo test --workspace` | `SessionEngine` (`M01–M04`), `RecoveryStore` (`M66–M67`, `M81–M83`, `M111`), `ModelRegistry` (`M54–M56`, `M84–M86`, `M107`), `TextProcessor` Non-Agent (`M103–M106`), `Preferences`/Shortcut validation (`M93–M102`), `i18n`, composition and virtual prompt readback (`M79–M80`). |
| `./apps/macos/test-native.sh` | Hold and hands-free shortcuts, shared validation, `Composition` (`24/24` cancel + commit), single-use permits, delivery routing, Unicode events, isolated pasteboard, disposable Keychain and socket authentication. |
| `ChimeInIME --verify-server` | `IMKServer` startup and `ChimeInInputController` class registration (`M75`, `M78`). |
| `chimein --check-catalog` | Live byte-length & SHA-256 verification across all five curated catalog models (`OK` for verified local copies, `MISS` for uninstalled, `FAIL` for corrupted). |
| `chimein --probe --batch` | Real Metal inference on `Qwen3-ASR 0.6B` with bundled mixed Chinese-English `sample.wav`. |
| `chimein --probe` | Real Metal streaming inference on `Nemotron 3.5 Streaming 0.6B` with partial/final timestamps (`M69`). |
| `chimein --probe --model <id> [--wav <path>]` | Real Metal inference on any curated catalog model (`qwen3-asr-0.6b`, `qwen3-asr-1.7b`, `sensevoice-small`, `parakeet-tdt-0.6b-v2`, `nemotron-3.5-streaming-0.6b`), optionally targeting a 16 kHz mono WAV fixture. |
| `chimein --cycles` | 20 alternating cancel / early-finish streaming sessions verifying zero worker leaks or hung streams (`M68`, `M92`). |
