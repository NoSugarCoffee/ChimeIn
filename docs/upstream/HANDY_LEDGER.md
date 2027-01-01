# Upstream Sync Ledger (`cjpais/Handy` & `longbridge/nsh`)

ChimeIn is a clean independent repository ([ADR-0001](../adr/0001-native-macos-shell-over-electron-and-tauri.md)) that selectively imports MIT-licensed low-level audio and inference-isolation modules from [`cjpais/Handy`](https://github.com/cjpais/Handy) ([ADR-0002](../adr/0002-handy-worker-isolation-with-transcribe-cpp.md)), and builds its macOS native shell on a pinned checkout of [`longbridge/nsh`](https://github.com/longbridge/nsh).

---

## 1. `cjpais/Handy` (MIT License)

- **Repository:** `https://github.com/cjpais/Handy`
- **Pinned Upstream Commit:** `cbde284ecdd9c157a9fea81ee7459b4967f9d840` (*"fix: keep model table column headers inside their columns (#2692)"*)
- **Sync Script:** [`scripts/sync-handy-upstream.sh`](../../scripts/sync-handy-upstream.sh)

| Upstream Path (`cjpais/Handy`) | Local Path (`ChimeIn`) | Purpose | Local Modifications |
|---|---|---|---|
| `src-tauri/src/engine_supervisor/*.rs` | `apps/macos/src/engine_supervisor/` | Isolated child-process supervisor & worker for `transcribe.cpp` Metal inference | Queue stream initialization before dispatching microphone work. Preserve command order and skip cancelled starts. |
| `src-tauri/src/audio_toolkit/{constants,cpu_engine}.rs` | `apps/macos/src/audio_toolkit/` | 16 kHz audio constants & CPU backend init | None (verbatim import) |
| `src-tauri/src/audio_toolkit/vad/*.rs` | `apps/macos/src/audio_toolkit/vad/` | Silero VAD v6.2, Earshot, and Smoothed VAD | Share immutable Silero model weights and create a fresh session per utterance. |
| `src-tauri/src/audio_toolkit/audio/{sink.rs,sink/*,visualizer.rs,utils.rs}` | `apps/macos/src/audio_toolkit/audio/` | Capture sink, speech-band FFT visualizer, WAV helpers | Signal readiness directly on the first valid chunk and trace onset offsets on request. |
| `src-tauri/src/memory.rs` | `apps/macos/src/memory.rs` | Worker allocator trim hooks (no-op on macOS) | None (verbatim import) |
| `src-tauri/src/catalog/catalog.json` (selected entries) | `crates/chimein-core/src/registry.rs` | Pinned `Qwen3-ASR 0.6B` & `Nemotron 3.5 Streaming 0.6B` revision/size/SHA-256 metadata | Extracted into typed `V1_CATALOG` |

### Sync Procedure
1. Run `bash scripts/sync-handy-upstream.sh <handy-commit-or-local-path>`.
2. Review `git diff apps/macos/src/engine_supervisor apps/macos/src/audio_toolkit apps/macos/src/memory.rs`.
3. Run `cargo test --workspace` and `./apps/macos/package.sh` + `--probe --batch` + `--probe` + `--cycles`.
4. Update the **Pinned Upstream Commit** above in the same commit.

---

## 2. `longbridge/nsh` (Apache-2.0 / MIT)

- **Repository:** `https://github.com/longbridge/nsh`
- **Pinned Tag / Commit:** `v0.12.0` (`7b4d3a743925613d6b709ed111032741c7f49383`)
- **Local Checkout Path:** `apps/macos/vendor/nsh` (gitignored; automatically fetched and verified by `apps/macos/package.sh`)
