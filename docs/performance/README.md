# ChimeIn Performance Budgets & Benchmarks

ChimeIn is a latency-sensitive input tool: dictation must feel immediate when pressing the shortcut, stay lightweight while idle, and never keep the microphone open in the background.

## Platform Performance Budgets

| Surface | Metric | Budget / Target | Hard Invariant |
|---|---|---:|---|
| **macOS Dictation Startup** | Hotkey press → first captured audio sample (local USB / built-in mic) | **< 150 ms** (solo modifier) / **< 80 ms** (chord/combo) | Zero always-on background microphone; orange mic indicator off while idle |
| **macOS Dictation Startup** | Visible `Preparing…` (`准备中`) duration on local mics | **0 ms** (P2 target) / **< 85 ms** (P1 achieved: ~60 ms Built-in, ~77–84 ms USB) | Never fabricate `"Listening"` before audio frames are actually flowing |
| **macOS Pre-Spawn Hot Path** | Main/UI-thread work before spawning capture thread | **< 1 ms** warm & cold | No synchronous `AVCaptureDevice` discovery, CoreAudio enumeration, or AX blocking on audio spawn |
| **macOS Idle Footprint** | Idle CPU while waiting for shortcuts | **~0%** | No active audio streams or background polling loops when idle |
| **iOS Keyboard Extension** | Resident memory (RSS) inside `UIInputViewController` | **< 35 MB** (Jetsam headroom) | No microphone or ASR weights in the keyboard extension process |

## Deep-Dives & Ledgers

- [mac-startup-latency.md](mac-startup-latency.md) — End-to-end macOS dictation startup architecture, 6-bottleneck forensic baseline, privacy/hardware tradeoffs, and P0/P1/P2 before/after benchmark ledger.

## Reproducing Measurements Safely

1. **Always isolate app state:** Pass `CHIMEIN_DATA_DIR=/tmp/chimein-perf-...` so profiling never touches a user's live profile, preferences, or Keychain.
2. **Use the built-in microsecond clock trace:** Set `CHIMEIN_TRACE_TIMING=1` when running a locally built release binary from `apps/macos/target/release/chimein`. Timestamps use `CLOCK_UPTIME_RAW` (matching `NSEvent` timestamps) and log only event names, session IDs, and sample counts — never user text or secrets.
3. **Compare cold, consecutive, and after-idle runs:** Measure first open in process (cold), back-to-back runs (~50 ms gap), and runs after ≥ 6 s idle so CoreAudio HAL / USB / built-in ADC wake-up latency is captured honestly.
4. **Never commit personal metadata:** Generalize device names (e.g., `"USB Wireless Mic"`, `"Built-in MacBook Pro Mic"`, `"iPhone Continuity Microphone"`) and omit local home directories or hostnames.
