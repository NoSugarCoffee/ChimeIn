# ChimeIn — System Architecture & Design

**Status:** Active Design Baseline · **Scope:** macOS Desktop Foundation + Cross-Platform Seams

ChimeIn is a **model-agnostic, local-first voice input platform**. This design applies **deep-module seam discipline** (small interfaces hiding platform and model complexity, tested directly across those seams) and **Google Design Doc rigor** (explicit state machine, data lifecycle, privacy invariants, and deterministic failure modes).

> **Vocabulary note:** Throughout this document, **Module** means any unit with an **Interface** (types, invariants, error modes, ordering rules) and an **Implementation**. A **Seam** is where an interface lives so **Adapters** can vary without changing callers.

---

## 1. Goals & Hard Non-Goals

### Architectural Goals
1. **Swap models without breaking habits:** Changing a speech recognizer or text-processing model never resets shortcuts, personal vocabulary, insertion reliability, or privacy guarantees.
2. **Local-first by construction:** Core dictation works offline with zero network calls. Cloud text processing is opt-in per feature via BYOK and fails closed.
3. **Reliability before intelligence:** At most one verified insertion per dictation session, zero silent clipboard hijacking, and non-blocking recovery.
4. **Native ergonomics per OS:** Direct OS control on macOS (Rust + NSH + AppKit via objc2), without forcing a heavy cross-platform UI runtime or leaking desktop process management into mobile.
5. **Testable at the seam:** Every state transition, failure mode, and privacy rule is exercisable deterministically through fake adapters without launching a GUI or hitting a network.

### Hard Non-Goals
- **No voice AI agent surface:** `TextProcessor` accepts text and returns proposed text only. It has no tool-calling, browsing, UI-control, or message-submission interface.
- **No premature shared cross-platform SDK:** Share contracts, vocabulary schema, and test cases first; extract shared Rust logic only after validating a second platform ([ADR-0004](adr/0004-contracts-first-no-premature-cross-platform-sdk.md)).
- **No silent cloud fallback:** A local failure never escalates to a cloud provider.

---

## 2. System Topology & Deep Modules

Every seam below exists because **at least two real adapters** vary across it (never a hypothetical one-adapter abstraction).

```mermaid
flowchart TB
    subgraph OS["Platform Layer (Native per OS)"]
        Host["PlatformShell Module — macOS AppKit via objc2 + NSH · iOS NSH + UIKit · Android IME"]
    end

    subgraph Core["ChimeIn Core (OS-Agnostic)"]
        Session["SessionEngine Module — Pure State Machine + RecoveryStore"]
        Registry["ModelRegistry Module — Catalog · Download · SHA-256 · Cache"]
    end

    subgraph Seams["Pluggable Model Seams"]
        ASR["SpeechRecognizer Seam — Qwen3-ASR Batch · Nemotron Streaming · Future Adapters"]
        LLM["TextProcessor Seam — Passthrough · Local LLM · OpenAI/Anthropic BYOK"]
    end

    Host -- "SessionEvent (hotkey, audio ready, focus lost, receipt)" --> Session
    Session -- "Effect (capture, preview, commit_once, recover)" --> Host
    Session -- "AudioSink / finish / cancel" --> ASR
    Session -- "TextProcessRequest (gated by Privacy)" --> LLM
    ASR -- "resolve verified weights" --> Registry
```

### Why the Platform Layer Differs by OS
- **macOS:** A single menu-bar native app (AppKit via objc2 + NSH) can capture audio, listen for global shortcuts, and insert text into focused editors via Accessibility (with an optional InputMethodKit inline source).
- **Android:** An `InputMethodService` (IME) can request microphone access, record via foreground service, and commit directly through `InputConnection`; the companion app is only needed for settings and model downloads.
- **iOS:** The [iPhone app](../apps/ios/README.md) records in the foreground via AVAudioEngine. A Rust worker verifies bundled Qwen3-ASR with the core catalog and decodes locally on CPU. Only an explicit Copy writes the editable draft to a local-only pasteboard. An explicit Share makes one short-lived candidate available to the system keyboard extension. Its UIKit controller checks the active document and claims that candidate before calling `insertText`. The extension has no microphone or model. The optional WidgetKit control delegates recording to the main app through an authenticated audio intent with a Live Activity. The app owns both microphone paths and serializes them against the same local model.

---

## 3. Core Module Interfaces & Seams

### 3.1 `SessionEngine` (Pure Core Module — No Side Effects)
Owns the full lifecycle of a dictation attempt and short-lived draft recovery. Accepts a monotonic clock and returns explicit effects rather than performing I/O directly.

- **Interface:**
  - `dispatch(event: SessionEvent, now: Instant) -> Vec<Effect>`
  - `recovery_snapshot(now: Instant) -> RecoveryState`
- **Invariants:**
  - Every session receives a monotonically increasing `SessionId`. Any callback (`Partial`, `Final`, `Processed`, `DeliveryReceipt`) carrying a non-matching `SessionId` is silently dropped.
  - `RecoveryStore` maintains **two independent slots**: `latest_failed` (5-minute TTL) and `latest_succeeded` (60-second TTL). Starting a new session **never blocks** on an uncleared failed draft; only a new failure replaces `latest_failed`.
  - Screen lock or explicit quit clears both slots immediately.

### 3.2 `PlatformShell` (Seam 1 — Host Capture & Delivery)
Hides macOS Accessibility/IMK mechanics, permission state, secure-input checks, focus fingerprinting, and overlay presentation behind one small contract.

- **Adapters:** `MacAxShell` (default macOS alongside existing IME), `MacImkInlineAdapter` (optional caret pre-edit), `FakePlatformShell` (deterministic test suite), the foreground iOS shell and a future Android shell.
- **Interface:**
  - `snapshot_target() -> Result<TargetToken, TargetError>` *(checks permissions, secure/password field, and editor capabilities)*
  - `update_preview(session_id, target, text)` *(renders in at most one surface: inline caret OR floating caption, never both)*
  - `commit_once(session_id, target, text) -> DeliveryReceipt` *(re-verifies focus/caret ownership, writes at most once, reads back when supported)*
  - `clear_preview(session_id)`
- **Invariants:**
  - `commit_once` returns a typed `DeliveryReceipt`: `Verified`, `Copied`, `TargetLost`, `Uncertain`, or `BlockedSensitive`.
  - On `Uncertain`, the caller **must not retry** through a second route (prevents duplicate insertions).
  - On macOS, shortcut dictation can select the clipboard at activation when Accessibility confirms there is no editor. Recheck the same non-text focus and clipboard generation before copying once. Recovery always requires explicit Copy.

### 3.3 `SpeechRecognizer` (Seam 2 — Pluggable ASR)
Hides audio resampling, VAD, framing, inference runtime, and process supervision behind capability-driven metadata.

- **Adapters:** `TranscribeCppBatchAdapter` (Qwen3-ASR), `TranscribeCppStreamAdapter` (Nemotron streaming), `FakeRecognizer` (tests), and future local or opt-in cloud adapters.
- **Interface:**
  - `capabilities() -> AsrCapabilities` (`id`, `languages`, `native_streaming: bool`, `incremental_live_preview: bool`, `supports_hotwords: bool`, `locality: Local | Cloud`)
  - `start(session_id, config) -> Result<AudioSink, AsrError>`
  - `finish(session_id) -> Result<RawTranscript, AsrError>`
  - `cancel(session_id)`
- **Invariants:**
  - **Model and display are decoupled:** UI renders live captions only when `capabilities().supports_live_preview() == true` and the user enabled Live Preview. Native streaming covers `Nemotron 3.5`; incremental streaming covers `Qwen3-ASR 0.6B`, which is on by default for a clean profile and can be turned off. Batch-only models keep the Wave HUD and never receive simulated interim text.
  - **One recognizer per utterance:** A streaming preview is never silently rewritten by a second batch recognizer.
  - **Process isolation on macOS:** Runs inside Handy upstream's `engine_supervisor` child process so OOM/Metal crashes never take down the host app ([ADR-0002](adr/0002-handy-worker-isolation-with-transcribe-cpp.md)).

### 3.4 `TextProcessor` (Seam 3 — Pluggable Post-Processing & BYOK)
Sits strictly between `RawTranscript` and `commit_once`. Enforces the non-agent contract and per-feature cloud consent.

- **Adapters:** `PassthroughProcessor` (raw transcript, zero latency), `LocalLlmProcessor` (on-device model), `OpenAiCompatibleProcessor` (BYOK), `AnthropicProcessor` (BYOK), `FakeTextProcessor` (tests).
- **Interface:**
  - `process(req: TextProcessRequest) -> Result<ProcessedText, ProcessError>`
    - `TextProcessRequest`: `{ session_id, raw_text, task: Raw | Organize | ProofreadEn | Translate(lang), consent_token }`
    - `ProcessedText`: `{ text, original_text, changed: bool }`
- **Invariants:**
  - **Text-in, text-out only:** No tool calls, no action execution, no host control.
  - **Fail-closed privacy gate:** Cloud adapters require an active per-feature `consent_token` from Privacy settings. Saving or testing a key in Connections never grants consent.
  - **Local failure never escalates to cloud:** If local processing fails or times out, return `ProcessError` and fall back to `raw_text` (or recoverable draft)—never reroute to a cloud provider.

### 3.5 `ModelRegistry` (Deep Module — Integrity & Storage)
Hides catalog metadata, atomic downloads, checksum validation, and storage cleanup.

- **Interface:**
  - `list_catalog() -> Vec<ModelDescriptor>`
  - `status(model_id) -> ModelStatus` (`Ready(path)`, `NotInstalled(bytes)`, `Corrupted`)
  - `download(model_id, on_progress, cancel_token) -> Result<PathBuf, RegistryError>`
  - `remove(model_id) -> Result<(), RegistryError>`
- **Invariants:**
  - Verifies pinned revision, byte length, and SHA-256 before marking `Ready`.
  - Downloads write to a staging file and atomically rename; cancellation or corruption leaves the previous working model untouched.
  - `remove` only deletes ChimeIn-owned files (never deletes third-party cached weights).

---

## 4. Session State Machine

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Armed : HotkeyDown / PracticeStart
    Armed --> Idle : Blocked (Sensitive / NoPermission / ModelNotReady)
    Armed --> Capturing : AudioReady + TargetSnapshotOK

    Capturing --> Capturing : AudioFrame / PartialTranscript
    Capturing --> Idle : Cancel (Esc) / SilenceTimeout
    Capturing --> Transcribing : HotkeyUp / DurationCutoff(60s) / MicDisconnect

    Transcribing --> Idle : Cancel (Esc) / EmptyTranscript
    Transcribing --> PostProcessing : RawFinal (if text tool enabled)
    Transcribing --> Delivering : RawFinal (raw mode)

    PostProcessing --> Idle : Cancel (Esc)
    PostProcessing --> Delivering : ProcessedText (or RawFallback on error)

    Delivering --> Idle : Receipt=Verified (save 60s success slot)
    Delivering --> Idle : Receipt=TargetLost/Uncertain (save 5m failed slot, non-blocking)
```

### Ordering & Concurrency Rules
1. **Cancellation spans every async stage:** Pressing `Esc` during `Capturing`, `Transcribing`, or `PostProcessing` immediately transitions to `Idle`, cancels in-flight inference/HTTP requests, clears previews, and invalidates the `SessionId`.
2. **Focus change freezes target permanently:** If focus leaves the initial field during `Capturing`, `Transcribing`, or `PostProcessing`, the target token is marked invalidated. Returning to the app later does **not** re-authorize automatic insertion—the transcript goes to `latest_failed` for manual copy.
3. **Immediate restart:** While a dismissal animation or a previous `latest_failed` draft exists, a new `HotkeyDown` immediately enters `Armed` with a new `SessionId`.

---

## 5. Data Lifecycle, Storage & Privacy Model

| Data Artifact | Storage Location | Retention / TTL | Network Egress | Purge Trigger |
|---|---|---|---|---|
| **Raw audio frames** | RAM ring buffer only | Discarded immediately after `finish` / `cancel` | **Never** (local-first default) | Session end, cancel, lock, quit |
| **Raw & processed transcript** | RAM only (`RecoveryStore`) | `latest_failed`: 5 min; `latest_succeeded`: 60 sec | Text-only to user-selected BYOK endpoint **only if** that specific feature is opted-in | TTL expiry, manual dismiss, screen lock, quit |
| **Personal Dictionary** | Local app data (JSON/SQLite) | Persistent until edited/deleted | Optional term hints sent only alongside opted-in BYOK text task | User delete / reset |
| **BYOK API Keys** | OS Keychain (macOS Keychain / iOS Keychain) | Persistent until removed | Sent only as auth header to the configured provider endpoint | User removes connection |
| **Model Weights** | Local cache directory (ChimeIn-owned) | Persistent | One-time explicit user-confirmed download | User removes via Manage Downloads |
| **App Preferences** | Local config file | Persistent | Local only (future opt-in sync excludes keys, consent flags, transcripts, audio) | User reset |

### iOS App Store Compliance Constraint (Forward Compatibility)
When iOS BYOK is implemented, the architecture already satisfies App Store review rules:
- **Guideline 5.1.2(i):** Explicit in-app disclosure modal stating *what text is sent* and *to which provider* before enabling any cloud text feature.
- **Guidelines 3.1.1 / 2.1 / 4.2:** Full out-of-the-box offline dictation with zero API key required and zero in-app external payment links.
- **Guideline 4.4.1:** Keychain storage, neutral permission prompts, and a visible Next Keyboard globe control.

---

## 6. Failure Modes & Deterministic Handling

| Failure Scenario | Detection Point | Required System Behavior | Forbidden Behavior |
|---|---|---|---|
| **User switches window/chat mid-recognition** | `PlatformShell` focus observer / pre-commit check | Mark target invalid; store transcript in `latest_failed`; notify non-blockingly | Writing to the new window or retrying on return |
| **User moves caret or edits text mid-transcription** | Pre-commit caret/context verification | Abort insertion; store transcript in `latest_failed` | Overwriting user's manual edit |
| **Delivery receipt lost / uncertain (`Uncertain`)** | `commit_once` timeout / missing AX readback | Prompt user to check field; keep copyable draft in `latest_failed` | Retrying via `⌘V` or a second channel (causes duplicates) |
| **Focused control is a password / secure field** | `snapshot_target` secure-input check | Refuse external capture immediately (`Armed → Idle`) | Recording or inserting into secure fields |
| **Microphone disconnects mid-speech** | CoreAudio device callback | Stop capture safely, flush already-captured frames if valid (or abort cleanly), surface device change | Hanging in `Capturing` state |
| **Inference worker crashes or OOMs** | `engine_supervisor` child exit / timeout | Restart worker cleanly, fall back from Metal to CPU if needed, surface failure cleanly | Crashing host app or replaying prior delivery |
| **Model download interrupted or hash mismatch** | `ModelRegistry` SHA-256 verification | Discard staging file; preserve previously working model | Loading unverified weights or breaking working config |
| **BYOK endpoint fails (offline, 401, 429, timeout)** | `TextProcessor` HTTP error | Surface clear error; allow falling back to `raw_text` or retry manually | Silently switching to another provider or losing `raw_text` |
| **User presses `Esc` during post-processing** | `SessionEngine` cancel event | Cancel HTTP/local LLM request; invalidate `SessionId`; clear overlay | Committing late response after cancel |
| **Screen locks or app quits** | OS workspace notification | Immediately cancel active session and zero out `RecoveryStore` | Persisting private buffers across lock/restart |

---

## 7. Testability Plan

Following *"the interface is the test surface"*:

1. **Deterministic Core Suite (`SessionEngine` + Fake Adapters):** Drive all state transitions, duplicate finals, late post-processing callbacks, stale receipts, independent 5-min / 60-sec expiry clocks, and cancellation races in milliseconds with zero OS/UI dependencies.
2. **Privacy & Egress Suite (`TextProcessor` + Mock HTTP Server):** Assert zero network calls when offline, zero network calls on key save, strict per-feature consent gating, and zero cloud fallback on local failure.
3. **Host Delivery Harness (`PlatformShell` on real macOS editors):** Automated readback and focus-churn checks across TextEdit, Chrome (`textarea` & `contenteditable`), and Feishu drafts before any release build.

---

## 8. Architecture Decision Records (ADRs)

Hard-to-reverse decisions with non-obvious trade-offs are recorded individually in [`docs/adr/`](adr/):

- **[ADR-0001](adr/0001-native-macos-shell-over-electron-and-tauri.md)** — Native macOS shell (Rust + NSH + AppKit via objc2) over Electron and Tauri WebView.
- **[ADR-0002](adr/0002-handy-worker-isolation-with-transcribe-cpp.md)** — Reuse Handy upstream's child-process worker (`audio_toolkit` + `engine_supervisor` + `transcribe.cpp`).
- **[ADR-0003](adr/0003-verified-single-write-no-clipboard-fallback.md)** — Target-verified single insertion with non-blocking local recovery instead of clipboard-paste fallback.
- **[ADR-0004](adr/0004-contracts-first-no-premature-cross-platform-sdk.md)** — Share contracts and tests across platforms before extracting a cross-platform runtime SDK.
- **[ADR-0005](adr/0005-unified-ime-librime-and-ios-architecture.md)** — Unified macOS and iOS IME architecture with a shared Rust `TypingEngine` seam (`librime` + `Apache-2.0` dictionary), pure Rust macOS candidate panel, and lightweight iOS base app with on-demand ASR download.

---

## 9. Open Decisions (Explicitly Deferred)

| Topic | Current Stance | Decision Trigger |
|---|---|---|
| **BYOK Cloud Streaming ASR** | Audio stays strictly on-device by default. | Decide whether opt-in BYOK cloud streaming ASR (e.g., Volcano / OpenAI Realtime) can be exposed without weakening the local-audio promise. |
| **Mobile Engineering Base (iOS & Android)** | The iPhone development build supports local dictation, editing and an optional keyboard. Android remains open. MSIME (`GPL-3.0-only`) is reference-only. | Physical-device validation of type → dictate → edit in one field on iOS and Android, plus license and App Store checks. |
| **Default Local LLM Runtime** | Deferred until text-processing benchmarks complete. | Side-by-side latency, RAM, and bilingual fidelity benchmarks on Apple Silicon. |
