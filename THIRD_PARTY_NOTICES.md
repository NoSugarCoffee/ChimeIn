# Third-Party Notices

ChimeIn incorporates or builds upon the following open-source projects:

---

## Handy (`cjpais/Handy`)

- **Website:** https://github.com/cjpais/Handy
- **Revision:** `cbde284ecdd9c157a9fea81ee7459b4967f9d840`
- **License:** MIT License
- **Copyright:** Copyright (c) 2025 CJ Pais
- **Used in:** `apps/macos/src/engine_supervisor/`, `apps/macos/src/audio_toolkit/`, `apps/macos/src/memory.rs`, and pinned model catalog metadata in `crates/chimein-core/src/registry.rs`.

```text
MIT License

Copyright (c) 2025 CJ Pais

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

---

## Longbridge NSH (`longbridge/nsh`)

- **Website:** https://github.com/longbridge/nsh
- **Pinned Version:** `v0.12.0` (`7b4d3a743925613d6b709ed111032741c7f49383`)
- **License:** Apache-2.0. Copyright 2026 Longbridge.
- **Used in:** Native macOS and iOS interfaces.

## macOS resources and dependencies

The bundled `silero.gguf` is Silero VAD v6.2 F32. Its MIT license
(https://github.com/snakers4/silero-vad/blob/v6.2/LICENSE) is reproduced in
the Silero VAD section of the transcribe.cpp notices. The sample is synthesized
with Apple's Tingting voice; open-source licenses do not cover the system voice.
Speech recognition weights are downloaded separately on macOS.

## Curated downloadable speech recognition models (macOS)

The macOS catalog (`crates/chimein-core/src/registry.rs`) offers five optional
Q8_0 GGUF speech recognition models converted by `handy-computer` for
`transcribe.cpp`. Weights are downloaded separately by the user and remain
subject to their upstream model licenses (reproduced in
`Contents/Resources/Notices.txt` and `docs/upstream/licenses/`):

- **Qwen3-ASR 0.6B** — Upstream: [Qwen/Qwen3-ASR-0.6B](https://huggingface.co/Qwen/Qwen3-ASR-0.6B) ·
  GGUF conversion: [handy-computer/Qwen3-ASR-0.6B-gguf](https://huggingface.co/handy-computer/Qwen3-ASR-0.6B-gguf/tree/e4e16599b900eb0cb36e524514756bb92eb092b7) ·
  License: Apache-2.0 (`docs/upstream/licenses/Apache-2.0.txt`).
- **Qwen3-ASR 1.7B** — Upstream: [Qwen/Qwen3-ASR-1.7B](https://huggingface.co/Qwen/Qwen3-ASR-1.7B) ·
  GGUF conversion: [handy-computer/Qwen3-ASR-1.7B-gguf](https://huggingface.co/handy-computer/Qwen3-ASR-1.7B-gguf/tree/92282af1610a2db19d66f2bef1e260f5deca782d) ·
  License: Apache-2.0 (`docs/upstream/licenses/Apache-2.0.txt`).
- **SenseVoiceSmall** — SenseVoiceSmall by FunAudioLLM / FunASR, Alibaba Group.
  [Original model](https://huggingface.co/FunAudioLLM/SenseVoiceSmall) ·
  GGUF conversion: [handy-computer/SenseVoiceSmall-gguf](https://huggingface.co/handy-computer/SenseVoiceSmall-gguf/tree/4a08b8e900b38a977e32eb08d5d0697d6e72ba04) ·
  License: [FunASR Model Open Source License Agreement v1.1 and SenseVoiceSmall clarification](https://huggingface.co/FunAudioLLM/SenseVoiceSmall/blob/main/MODEL_LICENSE.md) (`docs/upstream/licenses/FunASR-Model-License-v1.1.md`, also mirrored at https://github.com/QwenAudio/SenseVoice/blob/main/MODEL_LICENSE.md).
- **Parakeet TDT 0.6B v2** — Upstream: [nvidia/parakeet-tdt-0.6b-v2](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v2) by NVIDIA Corporation ·
  GGUF Q8_0 quantized conversion by `handy-computer`: [handy-computer/parakeet-tdt-0.6b-v2-gguf](https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v2-gguf/tree/07cee0616125a08ef619729bb47f40ef747e4bc4) ·
  License: [Creative Commons Attribution 4.0 International (CC-BY-4.0)](https://creativecommons.org/licenses/by/4.0/) (`docs/upstream/licenses/CC-BY-4.0.txt`). Changes made: converted and quantized to Q8_0 GGUF for `transcribe.cpp`.
- **Nemotron 3.5 Streaming 0.6B** — Upstream: [nvidia/nemotron-3.5-asr-streaming-0.6b](https://huggingface.co/nvidia/nemotron-3.5-asr-streaming-0.6b) by NVIDIA Corporation ·
  GGUF conversion: [handy-computer/nemotron-3.5-asr-streaming-0.6b-gguf](https://huggingface.co/handy-computer/nemotron-3.5-asr-streaming-0.6b-gguf/tree/6d44e540bc31b0de1dbe174a3cea87f53a7f22fb) ·
  License: [OpenMDW-1.1](https://openmdw.ai/license/1-1/) (`docs/upstream/licenses/OpenMDW-1.1.txt`).

`Contents/Resources/Notices.txt` includes this notice, the license texts for the
curated downloadable speech models above, the transcribe.cpp notices for ggml,
miniz and Silero, and license texts for the locked Rust dependencies of the app
and Inline helper. Identical texts are grouped.
