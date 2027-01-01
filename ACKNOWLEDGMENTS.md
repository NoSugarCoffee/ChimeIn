# Acknowledgments · 致谢

Thank you to the people who built the tools and models that let ChimeIn turn speech into editable text on the device.

感谢以下项目的作者和维护者。得益于他们的工作，ChimeIn 可以在设备上把语音转成可编辑的文字。

## Code and audio · 代码与音频

| Project · 项目 | Contribution | 在 ChimeIn 中的用途 |
| --- | --- | --- |
| [CJ Pais and Handy contributors](https://github.com/cjpais/Handy/tree/cbde284ecdd9c157a9fea81ee7459b4967f9d840) · MIT | The Mac app adapts Handy’s [audio pipeline](apps/macos/src/audio_toolkit/), [worker isolation](apps/macos/src/engine_supervisor/) and model catalog entries. | Mac 端的音频处理、识别进程隔离和部分模型目录数据源自 Handy。引入版本和本地修改见[上游台账](docs/upstream/HANDY_LEDGER.md)。 |
| [Longbridge NSH](https://github.com/longbridge/nsh/blob/7b4d3a743925613d6b709ed111032741c7f49383/LICENSE-APACHE) · Apache-2.0 | NSH v0.12.0 supplies native views for the [Mac](apps/macos/src/main.rs) and [iPhone](apps/ios/src/app.rs) apps. [objc2](https://github.com/madsmtm/objc2) (MIT) connects Rust to AppKit. | 两端的应用界面使用 NSH。Mac 端还通过 objc2 调用 AppKit，实现菜单栏和原生窗口。 |
| [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp/tree/fcdf11ce393741db1bf7a84c9d3b6d74c6684866) · MIT | The Rust bindings run local recognition in the [macOS worker](apps/macos/src/engine_supervisor/worker.rs) and on the [iPhone CPU](apps/ios/src/speech.rs). [ggml](https://github.com/ggml-org/ggml) supplies tensor operations. | 本地识别使用 transcribe.cpp，Mac 端支持 Metal，iPhone 端使用 CPU。ggml、Silero VAD 和 miniz 的声明见[引擎随附许可](https://github.com/handy-computer/transcribe.cpp/blob/fcdf11ce393741db1bf7a84c9d3b6d74c6684866/THIRD-PARTY-LICENSES.md)。 |
| [handy-recorder](https://github.com/handy-computer/handy-recorder) · MIT · [Silero VAD](https://github.com/snakers4/silero-vad) · MIT | On macOS, handy-recorder delivers microphone frames and Silero detects speech. The audio toolkit also includes an [Earshot](https://github.com/pykeio/earshot) adapter (MIT or Apache-2.0). | [Mac 录音流程](apps/macos/src/capture.rs)用 handy-recorder 采集麦克风音频，用 Silero 检测人声。音频工具库另有 [Earshot 适配器](apps/macos/src/audio_toolkit/vad/earshot.rs)。 |
| [Hound](https://github.com/ruuda/hound) · [RustFFT](https://github.com/ejmahler/RustFFT) | Hound (Apache-2.0) reads WAV samples. RustFFT (MIT or Apache-2.0) computes the spectrum for the [audio visualizer](apps/macos/src/audio_toolkit/audio/visualizer.rs). | Hound 读取 WAV 样音，RustFFT 为录音时的可视化计算频谱。 |
| [librime](https://github.com/rime/librime/releases/tag/1.19.2) · BSD-3-Clause · [rime-pinyin-simp](https://github.com/rime/rime-pinyin-simp/tree/615f87326eb3a03bc529c1e0c63b2f6bd30fa456) · Apache-2.0 | `librime` 1.19.2 powers the offline Simplified Pinyin [`TypingEngine`](crates/chimein-rime/) backed by the Apache-2.0 `pinyin_simp` dictionary and MIT ChimeIn schema. | `librime` 1.19.2 与 Apache-2.0 的 `pinyin_simp` 词库共同提供离线中文拼音打字引擎，搭配 ChimeIn 自有 MIT 方案，不包含任何 GPL/LGPL 词库。 |

## Speech models · 语音模型

The [model catalog](crates/chimein-core/src/registry.rs) pins GGUF files from [handy-computer](https://huggingface.co/handy-computer) by revision and SHA-256. Each model has its own terms.

[模型目录](crates/chimein-core/src/registry.rs)记录了 handy-computer 提供的 GGUF 权重版本和校验值。模型权重各有许可。

- [Qwen3-ASR 0.6B](https://huggingface.co/Qwen/Qwen3-ASR-0.6B) · [GGUF](https://huggingface.co/handy-computer/Qwen3-ASR-0.6B-gguf/tree/e4e16599b900eb0cb36e524514756bb92eb092b7) · Apache-2.0. Default whole-utterance recognition on Mac and iPhone. 千问 0.6B 用于 Mac 默认整句识别与 iPhone 识别。
- [Qwen3-ASR 1.7B](https://huggingface.co/Qwen/Qwen3-ASR-1.7B) · [GGUF](https://huggingface.co/handy-computer/Qwen3-ASR-1.7B-gguf/tree/92282af1610a2db19d66f2bef1e260f5deca782d) · Apache-2.0. High-accuracy mixed Chinese–English recognition on Mac. 千问 1.7B 用于 Mac 端高准度中英混说识别。
- [SenseVoiceSmall](https://huggingface.co/FunAudioLLM/SenseVoiceSmall) by FunAudioLLM / FunASR, Alibaba Group · [GGUF](https://huggingface.co/handy-computer/SenseVoiceSmall-gguf/tree/4a08b8e900b38a977e32eb08d5d0697d6e72ba04) · [FunASR Model License v1.1](https://huggingface.co/FunAudioLLM/SenseVoiceSmall/blob/main/MODEL_LICENSE.md). Ultra-light, fast Chinese-focused recognition on Mac. 阿里 FunAudioLLM/FunASR SenseVoiceSmall 用于 Mac 端超轻极速中文识别。
- [NVIDIA Parakeet TDT 0.6B v2](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v2) · [GGUF](https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v2-gguf/tree/07cee0616125a08ef619729bb47f40ef747e4bc4) · [CC-BY-4.0](https://creativecommons.org/licenses/by/4.0/). English-only recognition on Mac (GGUF Q8_0 quantization by `handy-computer`). NVIDIA Parakeet TDT 0.6B v2 用于 Mac 端纯英文识别。
- [NVIDIA Nemotron 3.5 Streaming 0.6B](https://huggingface.co/nvidia/nemotron-3.5-asr-streaming-0.6b) · [GGUF](https://huggingface.co/handy-computer/nemotron-3.5-asr-streaming-0.6b-gguf/tree/6d44e540bc31b0de1dbe174a3cea87f53a7f22fb) · [OpenMDW-1.1](https://openmdw.ai/license/1-1/). Optional live transcription on Mac. 在 Mac 上开启实时预览时，Nemotron 可以边听边出字。

## Packaging and licenses · 打包与许可

The [macOS build](apps/macos/package.sh) bundles Silero VAD weights and a sample synthesized with Apple’s Tingting voice. It loads speech recognition weights from a local cache or a separate download. To read the licenses offline, choose **Show Package Contents** on `ChimeIn.app` and open `Contents/Resources/Notices.txt`. The [iPhone development build](apps/ios/package.sh) includes Qwen weights and their Apache-2.0 terms alongside the library licenses in `Notices.txt`.

macOS 应用包内含 Silero 人声检测权重和用系统语音 Tingting 合成的样音。语音识别模型从本地缓存读取或另行下载。右键点击 `ChimeIn.app`，选择「显示包内容」，打开 `Contents/Resources/Notices.txt` 即可离线查看许可。iPhone 开发版内含千问权重，`Notices.txt` 收录了权重的 Apache-2.0 许可和依赖库的许可。

ChimeIn’s [MIT license](LICENSE) covers its own work. Third-party code and weights retain their respective terms. Before redistributing a build, review its actual contents and include the applicable licenses, copyright notices and attributions. See the [third-party notices](THIRD_PARTY_NOTICES.md) and the [macOS](apps/macos/Cargo.lock) and [iOS](apps/ios/Cargo.lock) dependency versions. Names and marks belong to their respective owners. These credits imply no endorsement and grant no trademark rights.

ChimeIn 的 [MIT 许可](LICENSE)适用于项目原创部分。第三方代码和权重仍遵循各自的许可。分发前，请按实际打包内容核对并附上相应的许可、版权声明和署名，参见[第三方声明](THIRD_PARTY_NOTICES.md)及两端的依赖版本。文中名称和标识仅用于说明来源，致谢不代表相关方背书，也不授予商标使用权。
