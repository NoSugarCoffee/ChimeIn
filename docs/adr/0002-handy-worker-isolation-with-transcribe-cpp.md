---
status: accepted
---

# ADR-0002: Reuse Handy Worker Isolation With `transcribe.cpp`

ChimeIn's macOS audio capture and local ASR inference reuse Handy upstream's `audio_toolkit` and `engine_supervisor` child-process architecture backed by `transcribe.cpp` (Metal), behind ChimeIn's `SpeechRecognizer` seam.

## Considered Options
- **In-process inference:** Simpler IPC, but a Metal driver fault, OOM, or native model crash kills the menu-bar host app and drops active recovery drafts.
- **Rewrite audio/VAD/inference from scratch:** High engineering cost to re-solve CoreAudio device switching, Silero VAD, and model lifecycle management.
- **Handy upstream `audio_toolkit` + `engine_supervisor` (chosen):** Both modules compile cleanly without Tauri UI dependencies, isolate model crashes in a child process with timeout and CPU fallback, and already catalog Qwen3-ASR and Fun-ASR for Chinese-English speech.

## Consequences
- The child-process supervisor is scoped strictly to macOS; mobile platforms will supply their own `SpeechRecognizer` adapters.
- `SpeechRecognizer` exposes capability metadata rather than `transcribe.cpp`-specific types so additional local or cloud engines can be added later without modifying `SessionEngine`.
