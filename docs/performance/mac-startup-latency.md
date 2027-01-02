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
       ├─ Native CoreAudio HAL fast path (`mac/audio_hal.rs`):
       │    ├─ Resolve default or preferred UID directly via CoreAudio HAL (< 0.6 ms; zero cpal enumeration)
       │    ├─ Validate live ASBD (48 kHz or 16 kHz float32 Linear PCM; any exotic format falls back transparently to handy-recorder)
       │    ├─ AudioDeviceCreateIOProcID + AudioDeviceStart + DeviceIsAlive listener
       │    ├─ RT IOProc callback: zero allocations, lock-free `rtrb` ring push + `Thread::unpark()` wakeup
       │    ├─ First non-empty callback ──► `CaptureSink::mark_live()` ──► immediate `Event::Ready` ──► `Hud::ready()` immediate canvas repaint
       │    └─ Consumer thread: 93-tap Kaiser-windowed linear-phase 3:1 FIR decimator (0.96 ms group delay) ──► exact 512-sample 16 kHz frames ──► Silero + SmoothedVad (480 ms pre-roll)
       └─ On release/cancel: deterministic `AudioDeviceStop` + `AudioDeviceDestroyIOProcID` (mic closed immediately) ──► `CaptureSink::finish()` (with 1-syllable voiced tail rescue) ──► warm transcribe-worker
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

### P1 — Native CoreAudio HAL Capture Fast Path & Low-Delay 3:1 FIR (Implemented)
- **Direct CoreAudio HAL capture (`apps/macos/src/mac/audio_hal.rs`):** Replaces `handy-recorder` cold open on macOS for standard float32 Linear PCM streams at 48 kHz or 16 kHz (mono or multi-channel, interleaved or non-interleaved). Resolves `kAudioHardwarePropertyDefaultInputDevice` (or preferred UID) directly in **0.3–0.6 ms**, eliminates `cpal` full-device enumeration, `AudioComponentInstanceNew` / `AudioUnitInitialize`, 2 redundant `AVCaptureDevice` authorization checks, and `DisconnectManager` startup overhead.
- **Zero hard-coding & seamless fallback:** Inspects the live `AudioStreamBasicDescription` (`kAudioDevicePropertyStreamFormat`) before starting. Any non-float PCM, big-endian, exotic stride, non-48/16 kHz sample rate (e.g. 44.1 kHz / 96 kHz), or HAL setup error transparently falls back to `handy-recorder` while preserving the pooled `CaptureVad`. Missing/revoked microphone permission (`PermissionDenied`) fails closed immediately without falling back to another device.
- **RT-safe callback & zero-poll delivery:** The CoreAudio `AudioDeviceIOProc` performs zero allocations and zero blocking syscalls, downmixing mono/interleaved/non-interleaved float32 buffers directly into a pre-allocated lock-free `rtrb` ring buffer (768 KiB = 4 s @ 48 kHz) and waking the consumer thread via `AtomicBool` + `Thread::unpark()` (eliminating `handy-recorder`'s 10 ms `CONSUMER_POLL_INTERVAL` sleep).
- **Low-delay 3:1 FIR decimation & immediate `Event::Ready`:** For 48 kHz → 16 kHz, a 93-tap Kaiser-windowed sinc (`beta = 6.5`, cutoff 7.1 kHz) provides unity DC gain, flat speech passband (`±0.25 dB` up to 5.5 kHz), `> 55 dB` alias rejection above 9 kHz, and only **0.96 ms** group delay — processing every 512-frame CoreAudio callback immediately instead of waiting for `rubato`'s 2×1024 FFT chunks (42.67 ms). `CaptureSink::mark_live()` fires `Event::Ready` on the very first non-empty callback while continuing to feed exact 512-sample 16 kHz frames into `SmoothedVad`, and `Hud::ready()` bumps the reactive canvas signal immediately (0 ms timer wait vs 0–16 ms normal / 0–100 ms Reduce Motion).
- **Deterministic teardown & disconnect safety:** `AudioDeviceStop` + `AudioDeviceDestroyIOProcID` run deterministically in both `stop()` and `Drop` (zero leaked streams, zero stuck orange mic dot), and a token-indexed `kAudioDevicePropertyDeviceIsAlive` listener surfaces physical unplug immediately without any use-after-free hazard.
- **Tradeoff:** Zero privacy, behavioral, or orange-indicator tradeoffs — the microphone still opens strictly after shortcut confirmation and closes immediately on release/cancel.

### Planned Next Phase
- **P2 — Adaptive Debounce & Two-Stage Speculative Capture *(deferred until real-hardware validation of P0 + P1)*:** Reduce solo-modifier confirmation for dedicated right-side/`Fn` keys from 250 ms to ~150 ms (keeping ~200 ms for `Left ⇧`/`Left ⌘`) and start `AudioDeviceStart()` speculatively at `t = 70 ms` (after fast typing chords have already aborted) strictly for `bltn`/`usb ` microphones, discarding silently if released early. Targets **0 ms visible `Preparing…`** and **zero swallowed syllables** with zero always-on background microphone.

---

## 5. Before / After Performance Ledger

Measured on Apple M5 (`Mac17,2`, macOS 26.5.2, `--release`):

### End-to-End Pipeline Summary (48 kHz 2ch USB Wireless Mic as System Default)

| Stage / Metric | Baseline (`afc19cb5`) | After P0 (Measured) | **After P1 (Measured)** | After P2 *(Planned)* |
|---|---:|---:|---:|---:|
| **AX IPCs per activation (Chrome / Finder / Cursor)** | 65 / 71 / 70 IPCs | 23 / 30 / 28 IPCs (-58% to -65%) | **23 / 30 / 28 IPCs** | 23–30 IPCs |
| **AX snapshot blocking audio spawn** | 1.9–40 ms warm / 189.5 ms cold Chrome | 0.003–0.004 ms *(parallelized)* | **0.003–0.004 ms** | 0.003 ms |
| **UI pre-spawn hot path (`auth` + `mics` + `list_input_devices`)** | 12.72 ms warm / 1,186.43 ms cold | < 0.001 ms | **< 0.001 ms** *(also 0 ms for explicit preferred mic)* | < 0.001 ms |
| **Audio stack: `open` → `Event::Ready` (USB Wireless Mic)** | 170.6 ms warm / 197.4 ms cold / 185.2 ms after-idle | 170.6 ms warm / 197.4 ms cold / 185.2 ms after-idle | **81.1 ms warm / 84.5 ms cold / 76.5 ms after-idle (-52% to -59%)** | ~76–85 ms |
| **Audio stack: `open` → `Event::Ready` (Built-in MacBook Pro Mic)** | 152.2 ms warm / 176.9 ms cold / 150.6 ms after-idle | 152.2 ms warm / 176.9 ms cold / 150.6 ms after-idle | **59.8 ms warm / 62.0 ms cold / 61.1 ms after-idle (-60% to -65%)** | ~60–62 ms |
| **HUD repaint wait after `Event::Ready`** | ~8 ms (0–16 ms; 0–100 ms Reduce Motion) | ~8 ms (0–16 ms; 0–100 ms Reduce Motion) | **~0 ms (immediate canvas signal bump)** | ~0 ms |
| **Chord/Combo keydown → `Listening` HUD (warm)** | ~180 – 215 ms | ~178 – 188 ms | **~60 ms (Built-in) / ~81 ms (USB)** | ~60–81 ms |
| **Solo-modifier keydown → `Listening` HUD (warm, 250 ms hold intact)** | 450 – 550 ms | ~425 – 465 ms | **~310 ms (Built-in) / ~331 ms (USB)** | **~150 ms (0 ms `Preparing…`)** |
| **Single-syllable (< 64 ms voiced) survival** | Dropped to `SilentExit` | Rescued on finish (pure silence still `SilentExit`) | **Rescued** | Rescued |

### Detailed P1 Audio Backend A/B Benchmark (Apple M5, `--release`)

Reproduced via `cargo test --locked --release --bin chimein -- --ignored bench_hal_vs_handy_real_hardware --nocapture`:

| Device & Regime | Backend | `open` (ms) | `start` (ms) | **`Event::Ready` (ms)** | **1st 512-sample VAD (ms)** | `stop` (ms) | Delta (`Ready`) |
|---|---|---:|---:|---:|---:|---:|---:|
| **USB Wireless Mic (48 kHz 2ch) — Cold** | `handy-recorder` (P0) | 134.14 | 8.64 | 197.44 | 197.48 | 11.17 | — |
| **USB Wireless Mic (48 kHz 2ch) — Cold/Idle** | **CoreAudio HAL (P1)** | **0.62** | **73.94** | **84.47** | **105.84** | **6.32** | **-112.97 ms (-57.2%)** |
| **USB Wireless Mic — Consecutive median (5 runs)** | `handy-recorder` (P0) | 100.67 | 9.67 | 170.61 | 170.62 | 8.25 | — |
| **USB Wireless Mic — Consecutive median (5 runs)** | **CoreAudio HAL (P1)** | **0.57** | **76.84** | **81.10** | **102.46** | **7.57** | **-89.51 ms (-52.5%)** |
| **USB Wireless Mic — After 6.5 s idle** | `handy-recorder` (P0) | 110.14 | 8.39 | 185.18 | 185.19 | 10.58 | — |
| **USB Wireless Mic — After 6.5 s idle** | **CoreAudio HAL (P1)** | **0.49** | **66.46** | **76.53** | **97.82** | **6.20** | **-108.65 ms (-58.7%)** |
| **Built-in MacBook Pro Mic (48 kHz 1ch) — Cold** | `handy-recorder` (P0) | 96.28 | 8.21 | 176.89 | 176.90 | 7.26 | — |
| **Built-in MacBook Pro Mic (48 kHz 1ch) — Cold/Idle** | **CoreAudio HAL (P1)** | **0.29** | **51.43** | **61.95** | **83.23** | **9.97** | **-114.94 ms (-65.0%)** |
| **Built-in Mic — Consecutive median (5 runs)** | `handy-recorder` (P0) | 82.17 | 9.94 | 152.22 | 152.24 | 4.61 | — |
| **Built-in Mic — Consecutive median (5 runs)** | **CoreAudio HAL (P1)** | **0.33** | **50.42** | **59.80** | **81.30** | **10.01** | **-92.42 ms (-60.7%)** |
| **Built-in Mic — After 6.5 s idle** | `handy-recorder` (P0) | 83.06 | 10.49 | 150.63 | 150.85 | 7.99 | — |
| **Built-in Mic — After 6.5 s idle** | **CoreAudio HAL (P1)** | **0.28** | **50.60** | **61.06** | **82.44** | **10.25** | **-89.57 ms (-59.5%)** |
