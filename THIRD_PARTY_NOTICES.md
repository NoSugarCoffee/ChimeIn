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

`Contents/Resources/Notices.txt` includes this notice, the transcribe.cpp
notices for ggml, miniz and Silero, and license texts for the locked Rust
dependencies of the app and Inline helper. Identical texts are grouped.
