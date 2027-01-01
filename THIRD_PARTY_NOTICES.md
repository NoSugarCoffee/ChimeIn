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

---

## Rime Input Method Engine (`rime/librime`)

- **Website:** https://github.com/rime/librime
- **Pinned Release:** `1.19.2` (`rime-1.19.2-macOS-universal.tar.bz2`, SHA-256 `5d31e4a2f9d93410e0a63e6f5787104446b08225c08693e2c66ec93e78a64bd4`)
- **License:** BSD-3-Clause
- **Copyright:** Copyright (c) 2014, RIME Developers
- **Used in:** `crates/chimein-rime/` (core `librime.1.19.2.dylib` only; external plugins `librime-lua`, `librime-octagram`, and `librime-predict` are excluded and never loaded).
- **Statically linked / vendored components inside `librime` 1.19.2:**
  - `google/leveldb` — BSD-3-Clause (`docs/upstream/licenses/leveldb-BSD-3-Clause.txt`)
  - `jbeder/yaml-cpp` — MIT (`docs/upstream/licenses/yaml-cpp-MIT.txt`)
  - `s-yata/marisa-trie` — BSD-2-Clause elected from `BSD-2-Clause OR LGPL-2.1-or-later` (`docs/upstream/licenses/marisa-trie-BSD-2-Clause.txt`)
  - `BYVoid/OpenCC` — Apache-2.0 (`docs/upstream/licenses/Apache-2.0.txt`; includes `darts-clone` BSD-3-Clause, `marisa` BSD-2-Clause, `rapidjson` MIT `docs/upstream/licenses/rapidjson-MIT.txt`, `tclap` MIT `docs/upstream/licenses/tclap-MIT.txt`)
  - `Boost` 1.92.0 and `utf8cpp` — BSL-1.0 (`docs/upstream/licenses/boost-BSL-1.0.txt`)
  - `darts-clone` — BSD-3-Clause (`docs/upstream/licenses/darts-clone-BSD-3-Clause.txt`)
  - `X11 keysym headers` — MIT / X11 (The Open Group / Digital Equipment Corporation, `docs/upstream/licenses/x11-keysym-MIT.txt`)

```text
Copyright (c) 2014, RIME Developers
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

  * Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.

  * Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in
    the documentation and/or other materials provided with the
    distribution.

  * Neither the name of the copyright holder nor the names of its
    contributors may be used to endorse or promote products derived
    from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

---

## Rime Simplified Pinyin Dictionary (`rime/rime-pinyin-simp`)

- **Website:** https://github.com/rime/rime-pinyin-simp
- **Pinned Revision:** `615f87326eb3a03bc529c1e0c63b2f6bd30fa456`
- **Bundled File:** `crates/chimein-rime/data/pinyin_simp.dict.yaml` (SHA-256 `e341598343a0f0f2035bb1aafc34a7f3bb7887deeecb3f60796262aaa2983e6b`)
- **License:** Apache-2.0 (`docs/upstream/licenses/Apache-2.0.txt`), derived from Android Open Source Project `PinyinIME`.
- **License boundary:** ChimeIn's `crates/chimein-rime/data/default.yaml` and `crates/chimein-rime/data/chimein_pinyin.schema.yaml` are MIT-licensed originals authored for ChimeIn. Zero GPL or LGPL Rime schemas, presets, or dictionaries (`rime-ice`, `rime-prelude`, `rime-essay`, `rime-stroke`, `rime-luna-pinyin`) are bundled in the repository or app bundles.

---

## CSpell Software Terms Dictionary (`@cspell/dict-software-terms`)

- **Website:** https://github.com/streetsidesoftware/cspell-dicts/tree/main/dictionaries/software-terms
- **Pinned Package & Revision:** `@cspell/dict-software-terms` `5.4.16` (`00bbcc0b9370bfca6fbacf899ab7e8bc4ab18e9f`)
- **License:** MIT License (`docs/upstream/licenses/cspell-software-terms-MIT.txt`)
- **Copyright:** Copyright (c) 2017-2025 Street Side Software
- **Used in:** Canonical software-tool and computing-acronym spelling reference for the bundled developer terminology preset in `crates/chimein-core/src/dictionary/developer.tsv`.
- **License boundary:** Only the independently MIT-licensed `@cspell/dict-software-terms` sub-package is referenced. Copyleft dictionaries in the `streetsidesoftware/cspell-dicts` monorepo (GPL-3.0) and other GPL/copyleft or non-commercial wordlists (`RealKai42/qwerty-learner` GPL-3.0, `iDvel/rime-ice` GPL-3.0) are strictly excluded. ChimeIn's curated bilingual developer terms and ASR misrecognition aliases in `crates/chimein-core/src/dictionary/developer.tsv` are MIT-licensed originals authored for ChimeIn.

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
