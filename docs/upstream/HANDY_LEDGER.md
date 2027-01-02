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
| `src-tauri/src/audio_toolkit/vad/*.rs` | `apps/macos/src/audio_toolkit/vad/` | Silero VAD v6.2, Earshot, and Smoothed VAD | Share immutable Silero model weights, reuse pooled `CaptureVad` across utterances, and rescue single-frame voiced short utterances on stop. |
| `src-tauri/src/audio_toolkit/audio/{sink.rs,sink/*,visualizer.rs,utils.rs}` | `apps/macos/src/audio_toolkit/audio/` | Capture sink, speech-band FFT visualizer, WAV helpers | Signal readiness directly on the first valid chunk, trace onset offsets on request, and flush rescued short utterances in `finish()`. |
| `src-tauri/src/memory.rs` | `apps/macos/src/memory.rs` | Worker allocator trim hooks (no-op on macOS) | None (verbatim import) |
| `src-tauri/src/catalog/catalog.json` (selected entries) | `crates/chimein-core/src/registry.rs` | Pinned `Qwen3-ASR 0.6B`, `Qwen3-ASR 1.7B`, `SenseVoice Small`, `Parakeet TDT 0.6B v2`, & `Nemotron 3.5 Streaming 0.6B` revision/size/SHA-256 metadata | Extracted into typed `V1_CATALOG` |

### Sync Procedure
1. Run `bash scripts/sync-handy-upstream.sh <handy-commit-or-local-path>`. The script checks the MIT text, then refreshes the 9 unmodified bodies with attribution headers.
2. Port upstream changes manually for `engine_supervisor/supervisor.rs`, `audio_toolkit/vad/{mod,silero,smoothed}.rs`, `audio_toolkit/audio/sink.rs` and `audio_toolkit/audio/sink/tests.rs`. Review the diff and run `python3 -B scripts/test-notices.py`.
3. Run `cargo test --workspace` and `./apps/macos/package.sh` + `--probe --batch` + `--probe` + `--cycles`.
4. Update the **Pinned Upstream Commit**, notices and acknowledgments together.

---

## 2. `longbridge/nsh` (Apache-2.0)

- **Repository:** `https://github.com/longbridge/nsh`
- **Pinned Tag / Commit:** `v0.12.0` (`7b4d3a743925613d6b709ed111032741c7f49383`)
- **Local Checkouts:** `apps/macos/vendor/nsh` and `apps/ios/vendor/nsh` (gitignored; fetched and verified by each app's `package.sh`)

## 3. Offline notices

[`bundle-notices.py`](../../scripts/bundle-notices.py) reads the locked target's normal dependency tree and groups matching license files by content. The engine's `THIRD-PARTY-LICENSES.md` includes the [Silero VAD v6.2 MIT text](https://github.com/snakers4/silero-vad/blob/be95df9152c0d7618fa1edfeb296fc3dae32376f/LICENSE) applicable to the Mac weights. The [iPhone Q8_0 model card](https://huggingface.co/handy-computer/Qwen3-ASR-0.6B-gguf/blob/e4e16599b900eb0cb36e524514756bb92eb092b7/README.md) specifies Apache-2.0.

For archives without license files, review these sources on upgrades. The [local copies](licenses/) keep packaging offline. Qwen and `mac` use the [standard Apache-2.0 text](licenses/Apache-2.0.txt) from `arc-swap` 1.9.5 (`LICENSE-APACHE`), without NSH's Longbridge copyright header.

| Crate | License source |
|---|---|
| `dasp_sample` | [RustAudio MIT](https://github.com/RustAudio/dasp/blob/97c3bb9b2363c0b46ac1633858bf1054fd02a980/LICENSE-MIT) |
| `earshot` | [pyke.io MIT](https://github.com/pykeio/earshot/blob/c400f15bd232dda30a297eec90235bd09066cab7/LICENSE-MIT) |
| `taffy` | [Visly and Taffy authors MIT](https://github.com/DioxusLabs/taffy/blob/c74da34971bf2dceb597dedb937e7dbbf83a96dc/LICENSE) |
| `wuff` | [WOFF2 authors and Nico Burns MIT](https://github.com/nicoburns/wuff/blob/0bb77cb3448100b8f560abf796014c8b85d75e23/LICENSE) |
| `objc2` family, `block2`, `dispatch2` | The [workspace license](https://github.com/madsmtm/objc2/blob/d7d2fa23ceaa5e6096c923b081040e5d81b3b9df/LICENSE.md) is identical at the locked crates' revisions and links to MIT. Include the [MIT text subsequently supplied by upstream](https://github.com/madsmtm/objc2/blob/ee9a7ada2131f5944b8750428e265c15632f2a19/LICENSE-MIT.txt). |
| `rust-i18n-macro`, `rust-i18n-support` | [Same-version rust-i18n workspace MIT](https://github.com/longbridge/rust-i18n/blob/5f3ea5ba03395f2f2908e3587e01788cfdfd3555/LICENSE) from the registry |
| `mac` | [0.1.1 manifest](https://github.com/reem/rust-mac/blob/66afc663b68a65633ea165c742b5a9c6734581c2/Cargo.toml) offers MIT or Apache-2.0. Use the shared Apache-2.0 terms. |
