# ChimeIn — macOS V1 Technical Implementation Specification

**Status:** Active Technical Spec · **Target:** macOS 14.0+ (Apple Silicon) · **License:** MIT  
**Companion Docs:** [Architecture](architecture.md) · [macOS V1 Product Spec](mac-v1-spec.md) · [Design System](../DESIGN.md) · [Handy Upstream Ledger](upstream/HANDY_LEDGER.md) · [Acceptance Register](mac-acceptance-register.csv)

---

## 1. Repository Topology & Upstream Sync Policy

ChimeIn is maintained as a **clean, independent repository** (`NoSugarCoffee/ChimeIn`) with zero Tauri/React/WebView dependencies ([ADR-0001](adr/0001-native-macos-shell-over-electron-and-tauri.md)). It reuses MIT-licensed audio capture, VAD, and child-process inference modules from [`cjpais/Handy`](https://github.com/cjpais/Handy) ([ADR-0002](adr/0002-handy-worker-isolation-with-transcribe-cpp.md)) tracked via [HANDY_LEDGER.md](upstream/HANDY_LEDGER.md) and [`scripts/sync-handy-upstream.sh`](../scripts/sync-handy-upstream.sh).

```text
ChimeIn/
├── Cargo.toml                           # Workspace root: crates/chimein-core, apps/macos
├── THIRD_PARTY_NOTICES.md               # MIT attribution for cjpais/Handy & longbridge/nsh
├── scripts/
│   └── sync-handy-upstream.sh           # Syncs pinned Handy core modules & verifies diff
├── assets/brand/                        # Balanced Arch Chime SVGs & rasterized PNGs
├── crates/
│   └── chimein-core/                    # OS-agnostic pure Rust core & seam traits (100% unit-tested)
│       └── src/
│           ├── session.rs               # SessionEngine state machine (explicit monotonic Instant)
│           ├── recovery.rs              # Dual-slot RecoveryStore (5m failed / 60s succeeded, generation IDs)
│           ├── registry.rs              # ModelRegistry (pinned catalog, SHA-256, HF cache reuse, atomic .part)
│           ├── recognizer.rs            # SpeechRecognizer seam trait + AsrCapabilities + FakeRecognizer
│           ├── processor.rs             # TextProcessor seam trait + PassthroughProcessor + Non-Agent checks
│           ├── settings.rs              # Versioned Preferences v1 + ShortcutBinding validator
│           └── i18n.rs                  # Bilingual zh-Hans & en string table (follows macOS locale)
└── apps/
    └── macos/                           # Native macOS app (Rust + NSH + Swift/AppKit + transcribe-cpp Metal)
        ├── Cargo.toml
        ├── build.rs                     # Compiles Swift PlatformShell into out/libChimeInShell.dylib
        ├── Info.plist                   # com.chimein.macos (ChimeIn 0.1.0, macOS 14.0+)
        ├── package.sh                   # Builds ChimeIn.app + ChimeIn Inline.app, icons, signing & verify
        ├── test-native.sh               # Compiles & runs Swift NativeChecks suite
        ├── swift/                       # AppKit/Carbon/AX/IMK PlatformShell & ChimeIn Inline helper
        │   ├── Shell.swift              # Menu bar NSStatusItem, Hold/HandsFree triggers, Shortcut Recorder, Mic list, Dark/Locale, Lock/Sleep
        │   ├── Delivery.swift           # Single-write WritePermit, MacAxShell / Practice / IMK dispatch
        │   ├── Target.swift             # AX snapshot, InsertionSnapshot, WebText Unicode events, readback
        │   ├── Composition.swift        # Owned marked-range composition lease
        │   ├── Practice.swift           # Bilingual Practice window (NSTextView)
        │   ├── Wire.swift               # Unix socket IPC framing & peer verification
        │   ├── InputSource.swift        # ChimeIn Inline IMKServer (bundle-path-independent peer check)
        │   └── InlineInfo.plist         # com.chimein.inputmethod.Inline
        ├── tests/
        │   └── NativeChecks.swift       # Swift unit & integration tests (shortcuts, composition, delivery, clipboard)
        └── src/
            ├── main.rs                  # Worker entrypoint, CLI probes, NSH App Shell (M3 Dictation/Models/Privacy)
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
| **AppKit Main Thread** | macOS Main Thread | `NSStatusItem` menu bar, global `NSEvent` monitors, `AVCaptureDevice` checks, Shortcut Recorder modal, Accessibility (`AXUIElement`) snapshot/delivery, `NSPasteboard` explicit copy, `NSWorkspace` Sleep/Lock notifications. | Calls Rust C-ABI callbacks (`extern "C" fn`), which immediately enqueue typed `AppMsg` onto the lock-free `tokio::sync::mpsc::UnboundedSender` and return without blocking AppKit. |
| **NSH UI Executor** | NSH Event Loop | Owns `SessionEngine`, `RecoveryStore`, `Preferences`, `Hud` overlay state, reactive NSH UI signals, and all state transitions. | Receives `AppMsg` on `UnboundedReceiver`; invokes Swift FFI functions that dispatch asynchronously onto `DispatchQueue.main`. |
| **Capture & VAD Thread** | Per-session OS thread | Runs `handy-recorder` audio callback (or bundled 16 kHz `sample.wav`), `SileroVad` + `SmoothedVad`, 5 s initial silence detector, 50 s warning timer, 60 s duration cap, and `SpeechRecognizer` stream/batch handoff. | Receives `CaptureAction` (`Stop` / `Cancel`) via `std::sync::mpsc`; sends `CaptureEvent` (`Ready`, `Meter`, `Preview`, `DurationWarning`, `Finishing`, `Done`, `Cancelled`, `Failed`) to `AppMsg`. |
| **Inference Worker** | Child OS Process (`engine_supervisor`) | Loads Metal GGUF weights (`Qwen3-ASR 0.6B` / `Nemotron 3.5 Streaming`) and executes `transcribe.cpp` inference. | Framed stdin/stdout binary protocol managed by `EngineSupervisor`. A Metal crash or OOM terminates only the child process; the host app survives with recovery slots intact. |
| **Model Download Thread** | Detached OS thread | Streams pinned HuggingFace HTTPS URL via `curl` / HTTP client into `ModelRegistry::stage_from_reader` with SHA-256 verification and `AtomicBool` cancel flag. | Emits `DownloadProgress` / `DownloadFinished` messages to NSH UI executor. |

### Ordering & Race Invariants
1. **SessionId fencing:** Every async callback carries `session_id: u64`. Any audio frame, partial preview, final transcript, timeout, or delivery receipt with `session_id != engine.id()` is silently dropped.
2. **Generation fencing:** Every recovery slot entry carries a monotonic `generation: u64`. Expiry timers, Copy callbacks, and Dismiss requests verify `(slot_kind, generation)` before mutating or reporting status (`M82`, `M111`).
3. **Single-use `WritePermit`:** `WritePermit` in `Delivery.swift` is protected by `NSLock`. `delivery_event(ticket, Cancel)` revokes the permit synchronously on the caller's thread so an `Esc` pressed milliseconds before AppKit main-queue execution immediately blocks mutation.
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
- **Pinned V1 Catalog (`V1_CATALOG`):**

| Model ID | Filename | Exact Bytes | SHA-256 | Revision | Streaming |
|---|---|---:|---|---|---|
| `qwen3-asr-0.6b` | `Qwen3-ASR-0.6B-Q8_0.gguf` | `850,423,456` | `f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8` | `e4e16599b900eb0cb36e524514756bb92eb092b7` | `false` |
| `nemotron-3.5-streaming-0.6b` | `nemotron-3.5-asr-streaming-0.6b-Q8_0.gguf` | `751,094,240` | `b94545b313b3223fda7b2857a52681da813935c2127643d1e9ff0c23d988089c` | `6d44e540bc31b0de1dbe174a3cea87f53a7f22fb` | `true` |

- **Integrity & cleanup:** Downloads stream into `<dest>.part`, compute SHA-256 incrementally, assert `written == desc.bytes && digest == desc.sha256`, and `fs::rename` atomically. `remove_managed` deletes only files under `com.chimein.macos/models/` (`M84–M85`).

### 3.4 `SpeechRecognizer` & `TextProcessor` Seams (`recognizer.rs`, `processor.rs`)
- `SpeechRecognizer` exposes `AsrCapabilities { id, native_streaming, supports_hotwords, locality }`. Live Preview is enabled only when `native_streaming == true`.
- `TextProcessor` enforces a pure text-in/text-out interface (`TextProcessRequest -> ProcessedText`). V1 wires `PassthroughProcessor` (zero latency, verbatim output, non-agent checks `M103–M106`). V1.1 drops in local LLM and opt-in BYOK adapters with fail-closed `cloud_consent_token` checks.

### 3.5 `Preferences` & Shortcut Validation (`settings.rs`)
- **Path:** `~/Library/Application Support/com.chimein.macos/preferences.json` (atomic `.tmp` + `rename`).
- **Schema (`v1`):**
```json
{
  "schema_version": 1,
  "selected_model_id": "qwen3-asr-0.6b",
  "live_preview": false,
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
- **Validation rules (`M93–M102`):** Clean install defaults to `hold_shortcut: null`, `hands_free_shortcut: null`. Rejects Return (`36`), Esc (`53`), unmodified non-function keys, reserved system chords (`Cmd+Q/W/C/V/X/Z/Tab/Space`), and Hold/Hands-Free duplicates.

---

## 4. Rust ↔ Swift C-ABI Contract (`libChimeInShell.dylib`)

`apps/macos/build.rs` compiles `apps/macos/swift/{Shell,Delivery,Target,Composition,Practice,Wire}.swift` into `out/libChimeInShell.dylib` (`@rpath/libChimeInShell.dylib`).

### 4.1 Exported Swift Symbols Called by Rust

| Symbol | Signature | Behavior |
|---|---|---|
| `chimein_setup_mac` | `(cb: fn(i32, u64), menu_icon_path: *const c_char, is_zh: bool)` | Installs `NSStatusItem` menu bar icon, Carbon `Esc` hotkey handler, global/local keyboard monitors, Sleep/Lock/Terminate observers, and device disconnect notifications. |
| `chimein_apply_shortcuts` | `(json: *const c_char)` | Atomically installs serialized Hold + Hands-Free `ShortcutBinding` JSON into active Swift monitors. |
| `chimein_open_shortcut_recorder` | `(is_hands_free: bool, is_zh: bool, current_json: *const c_char, on_save: fn(*const c_char))` | Suspends live triggers, opens native Shortcut Recorder + Test Press dialog, validates gesture, calls `on_save` with JSON (or `""` when cleared). |
| `chimein_update_menu_state` | `(state_json: *const c_char)` | Refreshes `NSStatusItem` menu items (status line, Start/Stop, Practice, Failed Draft Copy/Dismiss, Recent Success Copy/Dismiss, Settings, Quit). |
| `chimein_delivery_start` | `(ticket: u64, live: bool, hotkey_token: u64, practice_sample: bool, cb: fn(u64, i32))` | Initializes `WritePermit`, inspects captured `PendingHotkey`, checks secure input & capabilities, and selects one route (`MacImkInlineAdapter` / `MacAxShell` / `WebText` / `Draft`). |
| `chimein_delivery_event` | `(ticket: u64, event: i32, text: *const c_char, budget_ms: u64)` | `0 = preview`, `1 = finish(budget_ms)`, `2 = cancel`. Revokes permit synchronously on `2`. |
| `chimein_open_practice` | `(is_zh: bool)` | Presents bilingual local Practice `NSWindow` (`NSTextView`). |
| `chimein_open_cross_app_settings` | `(is_zh: bool)` | Opens Accessibility check & optional `ChimeIn Inline.app` installer dialog. |
| `chimein_open_system_settings` | `(pane: i32)` | `0 = Accessibility`, `1 = Microphone`, `2 = Keyboard Input Sources`. |
| `chimein_mic_permission` | `() -> i32` | `1 = authorized`, `0 = requesting`, `-1 = denied/restricted`. |
| `chimein_ax_trusted` | `() -> bool` | Live `AXIsProcessTrusted()` query on the running process. |
| `chimein_list_microphones` | `() -> *mut c_char` | Returns JSON array of `{id, name, is_default}` via `AVCaptureDevice` (freed with `chimein_free_string`). |
| `chimein_system_locale` | `() -> *mut c_char` | Returns primary `Locale.preferredLanguages` tag (`zh-Hans` / `en`). |
| `chimein_is_dark_mode` | `() -> bool` | Returns `true` when `NSApp.effectiveAppearance` matches `.darkAqua`. |
| `chimein_copy_text` | `(text: *const c_char, slot: i32, generation: u64, cb: fn(i32, u64, bool))` | Explicit clipboard write on main queue; reports `(slot, generation, success)`. |
| `chimein_pointer_location` | `(x: *mut f32, y: *mut f32) -> bool` | Global CoreGraphics pointer position for multi-display HUD placement. |
| `chimein_show_main_window` | `()` | Brings the main NSH window to front when opened from the menu bar. |

### 4.2 Swift → Rust Event Codes (`chimein_setup_mac` Callback)

| Code | Meaning | Payload (`u64`) |
|---:|---|---|
| `1` | Hold shortcut armed & started | `hotkey_token` |
| `2` | Hold shortcut released | `0` |
| `3` | Cancel (`Esc` / Sleep / Lock) | `0` |
| `4` | Hands-Free shortcut toggled | `hotkey_token` (when starting) or `0` |
| `5` | Global monitor unavailable | `0` |
| `6` / `7` | Microphone permission granted / denied | `0` |
| `9` | Blocked by Secure Input (`IsSecureEventInputEnabled`) | `0` |
| `10` | Blocked by missing Accessibility permission | `0` |
| `12` | Practice window Finish pressed | `0` |
| `13` | Practice window Try Sample pressed | `0` |
| `15` | Screen locked / App terminating (purge recovery slots) | `0` |
| `16` | Audio input device disconnected | `0` |
| `20` | Menu bar: Toggle recording | `0` |
| `21` | Menu bar: Open Practice | `0` |
| `22` | Menu bar: Open Settings / Show main window | `0` |
| `23` | Menu bar: Copy Failed Draft | `generation` |
| `24` | Menu bar: Dismiss Failed Draft | `generation` |
| `25` | Menu bar: Copy Recent Success | `generation` |
| `26` | Menu bar: Dismiss Recent Success | `generation` |
| `27` | Menu bar: Quit ChimeIn | `0` |

### 4.3 Delivery State Codes (`chimein_delivery_start` Callback)

| Code | Enum | Meaning |
|---:|---|---|
| `1` | `practice` | Inline field / IMK owns live preview |
| `2` | `entered` | Single verified write succeeded |
| `4` | `draft` | Not inserted (safe fallback to `latest_failed`, reason `NotInserted`) |
| `5` | `uncertain` | Write left process without readback confirmation (`latest_failed`, reason `Uncertain`) |
| `6` | `denied` | Protected / secure input detected |
| `7` | `interrupted` | Target invalidated mid-session |
| `11` | `caption` | Floating capsule owns live preview |
| `12` | `localResult` | Local window/demo dictation completed (`latest_succeeded`) |
| `13` | `cancelled` | Revoked before host write |

---

## 5. Unix Socket IPC Protocol (`ChimeIn.app` ↔ `ChimeIn Inline.app`)

- **Helper bundle ID:** `com.chimein.inputmethod.Inline` (`~/Library/Input Methods/ChimeIn Inline.app`).
- **Host bundle ID:** `com.chimein.macos`.
- **Socket path:** `<NSTemporaryDirectory()>/chimein-inline-v1.sock`, permissions `0600` (user-only).
- **Peer authentication (both sides):**
  - Checks `getpeereid(fd) == getuid()` and `LOCAL_PEERPID`.
  - Host verifies helper has bundle ID `com.chimein.inputmethod.Inline` and executable inside `~/Library/Input Methods/ChimeIn Inline.app/Contents/MacOS/ChimeInInline`.
  - Helper verifies host has bundle ID `com.chimein.macos` and executable path ending in `.app/Contents/MacOS/chimein` — **eliminating any hardcoded `~/Desktop` install path assumption**.
- **Wire framing:** `uint32_be length` (`<= 131,072` bytes) + UTF-8 JSON `{"op":"begin|update|finish|cancel","session":"<uuid>","target":<pid>,"text":"..."}` → 1-byte `EditResult` reply (`0=unavailable, 1=applied, 2=interrupted, 3=uncertain, 4=guarded`), `650 ms` socket timeout, 70 s stale-lease reaper.

---

## 6. Material 3 Expressive HUD & App Shell (`theme.rs`, `hud.rs`, `main.rs`)

Strictly implements [DESIGN.md](../DESIGN.md) with zero `NSGlassEffectView` / Liquid Glass dependency (works identically on macOS 14+):

- **Color Roles (`theme.rs`):** Light (`#eef3fa` canvas, `#ffffff` sheets, `#d5e0f0` 1px border, `#0b57d0` cobalt primary, `#0d9488` acoustic teal) and Dark (`#0b0f18` canvas, `#151d2b` sheets, `#273650` 1px border, `#8ab4f8` sky primary, `#2dd4bf` luminous teal), dynamically queried from `chimein_is_dark_mode()`.
- **Floating Voice Capsule (`hud.rs`):**
  - Compact listening pill (`96 × 34 pt`, `rx = 17`) with **7 rounded cobalt/teal bars** (`2.5 pt` wide, center harmonic peak accented in `#0d9488` / `#2dd4bf`), driven by real RMS energy with speech noise-floor gating and fast silence settle.
  - Live Preview pill (`112–288 × 34 pt`) only when `native_streaming == true` and Live Preview is active; grapheme-safe scrolling (`unicode-segmentation`), distinct committed/tentative contrast.
  - Finishing holds compact width for `160 ms` (`DELAY = 0.16`), then spring-morphs (`~240 ms`) to `154 × 34 pt` with cobalt/sky spinner and localized label (`正在转写…` / `Transcribing…`).
  - Quiet `~350 ms` exit with zero success checkmark; `Reduce Motion` disables travel/expansion and uses crisp static updates.
  - Non-blocking notices use amber tint (`#b45309` / `#fbbf24`) for `DraftOnly` / `CheckTarget` / `DurationLimit`.
- **Main Window Navigation (`main.rs`):**
  - Top bar with **ChimeIn** title + segmented switcher (**Dictation**, **Models**, **Privacy**).
  - **Dictation:** Top twin **Model Routing Cards** (`Speech (ASR) · Local` active switcher + `Text (LLM) · Raw Passthrough` V1 indicator), interactive Practice & Live Waveform card, Dual-slot Non-Blocking Recovery cards (`Latest Failed Draft · 5m` + `Most Recent Result · 60s`), and everyday rows (`Shortcuts`, `Microphone`, `Live Preview`).
  - **Models:** Pinned V1 catalog cards with MB size, license, local origin (`Managed` / `Shared Cache` / `Not installed`), active badge, async Download with live progress + Cancel + SHA-256 verification, and Delete (managed files only).
  - **Privacy:** `"Audio stays on this Mac"` trust badge, live Microphone & Accessibility status + Recheck + System Settings links, retention policy, and one-click Purge Drafts.

---

## 7. Build, Signing, Packaging & Upgrade Pipeline (`apps/macos/package.sh`)

1. Ensures `vendor/nsh` matches pinned commit `7b4d3a743925613d6b709ed111032741c7f49383`.
2. Generates bundled mixed Chinese-English `out/sample.wav` (`16 kHz`, mono, `LEI16`) if absent and stages `out/silero.gguf`.
3. Builds Rust workspace (`cargo build -p chimein-macos`) and Swift bridge (`build.rs` → `out/libChimeInShell.dylib`).
4. Generates `ChimeIn.icns` from `assets/brand/chimein-icon-1024.png` via `sips` + `iconutil`, and renders crisp `36×36` (`18pt@2x`) monochrome **Balanced Arch Chime** template PNG (`menu-template@2x.png`) from `assets/brand/chimein-mark-mono.svg`.
5. Assembles `out/ChimeIn.app` (`com.chimein.macos`) and nested `Contents/Resources/ChimeIn Inline.app` (`com.chimein.inputmethod.Inline`) with `en.lproj` and `zh-Hans.lproj` strings.
6. Signs inner helper, `libChimeInShell.dylib`, and outer bundle using `CHIMEIN_SIGN_IDENTITY` (defaults to installed `Apple Development` identity when Keychain is unlocked, falling back cleanly to stable ad-hoc `-` signing in headless CI/unattended builds), then runs `codesign --verify --strict --deep`.

---

## 8. Verification & Test Matrix Mapping

| Verification Command | Covered Modules & Acceptance Cases |
|---|---|
| `cargo test --workspace` | `SessionEngine` (`M01–M04`), `RecoveryStore` (`M66–M67`, `M81–M83`, `M111`), `ModelRegistry` (`M54–M56`, `M84–M86`, `M107`), `TextProcessor` Non-Agent (`M103–M106`), `Preferences`/Shortcut validation (`M93–M102`), `i18n`, `Hud` (`M89`, `M113`). |
| `./apps/macos/test-native.sh` | Swift `HoldShortcut`, `HandsFreeShortcut`, Shortcut validator, `Composition` (`24/24` cancel + commit), `WritePermit`, `Delivery` routing, `InsertionSnapshot` + Feishu virtual prompt (`M79–M80`), `WebText` Unicode, isolated `NSPasteboard`. |
| `ChimeInInline --verify-server` | `IMKServer` startup and `ChimeInInputController` class registration (`M75`, `M78`). |
| `chimein --check-catalog` | Live byte-length & SHA-256 verification of local `Qwen3-ASR 0.6B` and `Nemotron 3.5 Streaming` weights. |
| `chimein --probe --batch` | Real Metal inference on `Qwen3-ASR 0.6B` with bundled mixed Chinese-English `sample.wav`. |
| `chimein --probe` | Real Metal streaming inference on `Nemotron 3.5 Streaming 0.6B` with partial/final timestamps (`M69`). |
| `chimein --cycles` | 20 alternating cancel / early-finish streaming sessions verifying zero worker leaks or hung streams (`M68`, `M92`). |
