# macOS Dictation Startup Latency — Architecture, Bottlenecks & Benchmark Ledger

This document defines the critical path from physical shortcut keydown to the first captured audio sample and `"Listening"` (`正在听`) HUD transition on macOS, explains the measured bottlenecks on Apple Silicon hardware, and tracks the before/after impact of the three-phase optimization roadmap (**P0 → P1 → P2**).

**Non-negotiable product boundary:** ChimeIn **never** keeps the microphone open continuously in the background. Between dictations the microphone stream is closed and the macOS menu-bar orange microphone indicator is off.

---

## 1. End-to-End Startup Architecture

```text
Physical keydown (CGEventTap / HeadInsertEventTap on CFRunLoop::main)
  │
  ├─ [SoloModifier hold] Debounce timer (250 ms baseline; adaptive / two-stage in P2)
  │  [ModifierCombo / Chord / FunctionKey] 0 ms immediate trigger
  │
  ├─ Main thread: delivery::preflight_snapshot() (< 0.01 ms: IsSecureEventInputEnabled + frontmost app + AXIsProcessTrusted)
  │    ├──► send(Message::HoldPress(token)) to UI task ──► spawn capture thread IN PARALLEL
  │    └──► Main thread continues delivery::complete_snapshot() (single-pass AX + AXObserver)
  │           └─ If password/protected field detected → stores PendingSnapshot::Denied → cancels capture fail-closed
  │
  ├─ UI task (background): cached MicAccess check + cached mic list + async edit_learn flush
  │    └──► spawns capture thread + calls delivery::start() (FIFO after complete_snapshot) + opens HUD
  │
  └─ Capture thread:
       ├─ Borrow reused CaptureVad from LoadedEngine.vad_pool (reset() clears Silero LSTM state)
       ├─ Resolve explicit preferred mic id (0 ms short-circuit when System Default)
       ├─ Open audio stream & start CoreAudio I/O
       ├─ First audio callback ──► Resample to 16 kHz mono ──► Silero + SmoothedVad (480 ms pre-roll)
       ├─ First chunk emits Event::Ready ──► HUD transitions "Preparing…" → "Listening"
       └─ On release: CaptureSink::finish() (with 1-syllable voiced tail rescue) ──► warm transcribe-worker
```

---

## 2. Reproducible Profiling Methodology

All timings in this ledger are measured in `--release` builds on Apple Silicon macOS using:

1. **Built-in microsecond trace (`CHIMEIN_TRACE_TIMING=1`):**
   - `apps/macos/src/main.rs` defines a `timing!` macro backed by `CLOCK_UPTIME_RAW` (the exact clock backing `NSEvent` timestamps).
   - Emits `hold_press`, `shortcut_recognized`, `target_snapshot`, `accepted`, `vad_session_ready`, `device_open`, `device_opened`, `capture_start_queued`, `first_resampled`, `first_nonzero_buffer`, `first_vad`, `ready_ui`, and `hud_first_paint`.
2. **Isolated data directory:**
   - Always pass `CHIMEIN_DATA_DIR=/tmp/chimein-perf-<id>` so live preferences, dictionaries, and Keychain remain untouched.
3. **Read-only CoreAudio HAL inspection:**
   - Query `kAudioHardwarePropertyDevices`, `kAudioDevicePropertyTransportType`, `kAudioDevicePropertyNominalSampleRate`, `kAudioDevicePropertyBufferFrameSize`, `kAudioDevicePropertyLatency`, `kAudioDevicePropertySafetyOffset`, and `kAudioStreamPropertyLatency` without mutating device properties.
   - Measure three regimes per device: **cold** (first open in process), **consecutive** (50 ms gap), and **after idle** (6–7 s pause).
   - Never open an iPhone Continuity Microphone (`ccwd`) during automated profiling to avoid ringing nearby devices.
4. **AX IPC counting & wall-clock timing:**
   - Instrument `AXUIElementCopyAttributeValue`, `AXUIElementIsAttributeSettable`, `AXObserverCreate`, and `AXObserverAddNotification` roundtrips against representative desktop hosts (Chromium/Chrome `AXWebArea`, Finder `AXTextField`, Electron/native windows).

---

## 3. Baseline Bottleneck Breakdown (Pre-P0, `main` @ `afc19cb5`)

Baseline profiling on Apple M5 (`Mac17,2`, macOS 26.5.2) with `Right ⌘ Command` (`SoloModifier`) and a 48 kHz 2-channel USB wireless microphone (default input) revealed **365–420 ms (warm) to 640–1,250+ ms (cold)** of dead time *before* the first audio sample entered CoreAudio, and **450–550 ms (warm) to 750–1,400+ ms (cold)** before the HUD switched from `Preparing…` to `Listening`. At normal Mandarin speaking cadence (4–5 syllables/s ≈ 200–250 ms/syllable), speaking immediately on keydown lost the first 1–2 (and occasionally 3) syllables before the mic opened.

### Six Stacked Serial Bottlenecks

| # | Stage | Baseline Warm (ms) | Baseline Cold (ms) | Root Cause |
|---|---|---:|---:|---|
| 1 | Solo-modifier hold debounce (`shortcuts.rs`) | **250.0** (+0–15 GCD leeway) | **265.0** | Hard 250 ms `DispatchQueue::main().after` timer before any snapshot or audio work began |
| 2 | Synchronous `delivery::snapshot()` (`shortcuts.rs` → `delivery.rs` → `ax.rs`) | **1.9 – 4.0** (same app) / **16 – 40** (app switch) | **189.5 – 237.0** (cold Chrome) | **65–71 synchronous AX IPCs** across `ax::blocked()`, `Focus::capture()`, `facts()`, `Watch::new()`, `Identity::read()`, `Target::capture()`, and duplicate `Delivery::open()` re-verification — all blocking audio spawn |
| 3 | UI pre-spawn hot path (`main.rs`) | **12.7** (+`edit_learn` if < 9 s) | **1,186.4** (`AVCapture` discovery + auth) | Synchronous `AVCaptureDevice::authorizationStatusForMediaType` (9–32 ms), synchronous `AVCaptureDeviceDiscoverySession` (up to ~700–1,150 ms cold), unconditional `handy_recorder::list_input_devices()` (~1.8 ms even for System Default), and synchronous `edit_learn::finish_on_main()` (`on_main_sync` + up to 100k-char `AXValue` read + disk writer `join()`) |
| 4 | `handy-recorder` `open()` + `start()` (`capture.rs`) | **112.8 – 122.3** (USB) / **90.8** (Built-in) | **142.3** (USB) | 2× additional `AVCaptureDevice::authorizationStatus` calls (~20 ms total), `cpal` full device re-enumeration, `AudioComponentInstanceNew` + `AudioUnitInitialize` (~34 ms), `DisconnectManager` 2-thread spawn, `AudioOutputUnitStart` (~54–60 ms USB / ~38–40 ms Built-in) |
| 5 | 1st callback → 1st 512-sample 16 kHz chunk (`Event::Ready`) | **+60 – 69** | **+69.4** | `rubato` FFT resampler requires 2 × 1024 frames @ 48 kHz (42.67 ms = +32 ms after 1st 512-frame callback) to emit the first 512-sample chunk + `handy-recorder` 10 ms delivery polling interval (`CONSUMER_POLL_INTERVAL`) |
| 6 | HUD repaint cadence (`hud.rs`) | **~8** (0–16) | **16** (100 ms Reduce Motion) | Fixed 16 ms canvas timer tick after `hud.ready()` |

### VAD & Short-Utterance Behavior
- **Normal utterances:** Once audio capture is running, `SmoothedVad` (`VAD_PREFILL_MS = 450`, 15 frames = 480 ms pre-roll; `VAD_ONSET_MS = 60`, 2 consecutive voiced frames > 0.3) flushes its entire pre-roll buffer at speech onset and **does not clip** leading syllables.
- **Single-syllable edge case (fixed in P0):** A crisp 1-syllable utterance ("好", "对", "OK") with only 1 voiced Silero frame (< 64 ms) before release never reached `onset_frames = 2`, causing `CaptureSink::finish()` to drop the withheld frame and emit `SilentExit`.
- **Zero-sample hardware check:** On the USB wireless receiver, leading digital silence after `AudioOutputUnitStart` was **0.0 ms** (first sample live immediately). On a closed-lid MacBook Pro (`AppleClamshellState = Yes`), macOS hardware-disconnects the built-in mic (exact `0.0` digital silence) while its HAL wake latency remains ~15 ms faster than USB.

### Hardware & Privacy Constraints
- **CoreAudio HAL measured floor (raw `AudioDeviceCreateIOProcID` + `AudioDeviceStart`):**
  - USB Wireless Mic (48 kHz 2ch): `create_ioproc` **9.9–11.7 ms** + `AudioDeviceStart` **53.9–59.0 ms** → **74.2–75.6 ms** warm (**88.2 ms** after 6 s idle) to first live callback.
  - Built-in MacBook Pro Mic (48 kHz 1ch): `AudioOutputUnitStart` **37.4–42.1 ms** → **~51.6–65.6 ms** to first callback (with pre-initialized unit).
  - iPhone Continuity Microphone (`ccwd`): **137.75 ms** reported HAL latency alone before wireless wake-up.
  - Bluetooth HFP headsets (`blut` / `blle`): A2DP → HFP SCO negotiation adds 500–2,500+ ms and degrades playback audio quality.
- **Strict P2 guard:** Any speculative pre-open must be restricted to local built-in (`bltn`) and USB (`usb `) microphones — **never** Bluetooth HFP or Continuity Camera (`ccwd`).

---

## 4. Design Choices & Tradeoffs

### P0 — Zero-Waste Startup & Parallel AX Snapshot (Implemented)
- **Parallelize `delivery::snapshot()` with audio capture:** Split `delivery::snapshot()` into a sub-millisecond `preflight_snapshot()` (Secure Input + frontmost app + `AXIsProcessTrusted`, 0 AX IPCs) followed immediately by `send(HoldPress(token))` and `complete_snapshot()` on the main thread. Because the UI task runs off the main thread and `delivery::start()` enqueues onto `DispatchQueue::main()`, GCD main-queue FIFO guarantees `complete_snapshot()` finishes before `Delivery::open()` consumes the pending snapshot, while audio capture spawns in parallel on its own thread. If `complete_snapshot()` detects a password/protected field, it stores `PendingSnapshot::Denied` so `Delivery::open()` aborts capture fail-closed without inserting or copying anything.
- **Single-pass AX deduplication:** `Focus::capture_resolved()` + `Focus::into_editor_and_capabilities()` reads `AXRole`, `AXSubrole`, `AXProtectedContent`, `AXEditable`, and writability at most once, short-circuits on `AXSecureTextField` after 1 read, skips writability probes on non-text clipboard surfaces, and skips redundant `Delivery::open()` re-verification when a fresh (`< 50 ms`) unchanged snapshot was just taken (`verify_later` every 140 ms and `Delivery::finish()` still run full verification).
- **Zero-blocking pre-spawn hot path:** Cache `MicAccess::Granted` atomically (invalidated on `NSApplicationDidBecomeActiveNotification`, permission actions, and any capture failure — fail-closed if revoked; `handy-recorder` still verifies live permission on its background thread). Reuse the event-driven cached microphone list updated by CoreAudio/AVCapture listeners, short-circuit `capture_recorder_id_for_target(None)` in 0 ms, and run `edit_learn::finish_async()` asynchronously without blocking the main thread on disk writer `join()`.
- **Resource & short-utterance hygiene:** Pool and reuse `CaptureVad` inside `LoadedEngine` (preserving `reset()` per recording), avoid killing the warm `transcribe-worker` when cancelling during recording (before ASR inference is in flight), and rescue single-frame voiced utterances in `CaptureSink::finish()` while keeping pure silence and unvoiced noise strictly `SilentExit`.
- **Tradeoff:** Zero UX, privacy, or orange-indicator tradeoffs — pure waste elimination with full fail-closed safety preserved.

### Planned Next Phases
- **P1 — Native CoreAudio HAL Capture Fast Path:** Replace `handy-recorder` cold open on macOS with direct `AudioDeviceCreateIOProcID` + `AudioDeviceStart`, RT-safe wake-up (removing the 10 ms delivery poll), low-delay 3:1 polyphase FIR decimation for 48 kHz → 16 kHz, immediate `Event::Ready` on the first callback, and immediate HUD repaint. Saves **~100–125 ms** on the audio path.
- **P2 — Adaptive Debounce & Two-Stage Speculative Capture:** Reduce solo-modifier confirmation for dedicated right-side/`Fn` keys from 250 ms to ~150 ms (keeping ~200 ms for `Left ⇧`/`Left ⌘`) and start `AudioDeviceStart()` speculatively at `t = 70 ms` (after fast typing chords have already aborted) strictly for `bltn`/`usb ` microphones, discarding silently if released early. Targets **0 ms visible `Preparing…`** and **zero swallowed syllables** with zero always-on background microphone.

---

## 5. Before / After Performance Ledger

Measured on Apple M5 (`Mac17,2`, macOS 26.5.2, `--release`) with a 48 kHz 2ch USB wireless microphone as System Default:

| Stage / Metric | Baseline (`afc19cb5`) | **After P0 (Measured)** | After P1 *(Planned)* | After P2 *(Planned)* |
|---|---:|---:|---:|---:|
| **AX IPCs per activation (Chrome / Finder / Cursor)** | 65 / 71 / 70 IPCs | **23 / 30 / 28 IPCs (-58% to -65%)** | 23–30 IPCs | 23–30 IPCs |
| **AX snapshot blocking audio spawn** | 1.9–40 ms warm / **189.5 ms** cold Chrome | **0.003 – 0.004 ms** *(parallelized)* | 0.003 ms | 0.003 ms |
| **AX total main-thread time (Chrome / Finder / Cursor)** | 189.5 / 40.2 / 29.7 ms cold | **1.80 / 1.06 / 1.31 ms** | ~1–2 ms | ~1–2 ms |
| **UI pre-spawn hot path (`auth` + `mics` + `list_input_devices`)** | 12.72 ms warm / **1,186.43 ms** cold | **< 0.001 ms** *(-12.7 ms warm / -1,186 ms cold)* | < 0.001 ms | < 0.001 ms |
| **Audio stack: spawn → 1st sample (USB Wireless Mic)** | 104–127 ms raw / 173–212 ms `Ready` | 104–127 ms raw / 173–212 ms `Ready` *(unchanged in P0)* | **~64 – 75 ms** | **~64 – 75 ms** |
| **Solo-modifier keydown → 1st captured sample (warm)** | 365 – 420 ms | **~354 – 377 ms** *(cold spikes down by up to ~1,375 ms!)* | **~225 – 240 ms** *(~75 ms chord)* | **~135 – 145 ms** *(t=70 ms gate)* |
| **Solo-modifier keydown → `Listening` HUD (warm)** | 450 – 550 ms | **~425 – 465 ms** *(cold down from ~1,400+ ms to ~465 ms)* | **~225 – 240 ms** | **~150 ms (0 ms `Preparing…`)** |
| **Single-syllable (< 64 ms voiced) survival** | Dropped to `SilentExit` | **Rescued on finish (pure silence still `SilentExit`)** | Rescued | Rescued |
