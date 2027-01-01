<h1 id="chimein" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/chimein-wordmark-zh-CN-dark.svg">
    <img src="assets/brand/chimein-wordmark-zh-CN-light.svg" width="428" alt="茶米 ChimeIn">
  </picture>
</h1>

<p align="center"><a href="README.md">English</a> · <strong>简体中文</strong></p>

<p align="center">
  <strong>本地优先、云端可选、模型中立的中英混输语音平台。</strong><br>
  音频始终留在你的 Mac 上，语音与文字模型跨厂商自由切换。
</p>

<p align="center">
  <kbd>播放样音</kbd> → Qwen3-ASR 在你的 Mac 上识别<br>
  今天先<strong>不要</strong>发布这个版本，等 <strong>Lisa</strong> 确认一下 <strong>API</strong>，明天再决定要不要上线。
</p>

<p align="center">
  <a href="https://trychimein.com">官网</a> ·
  <a href="#核心特点">核心特点</a> ·
  <a href="#快速开始">快速开始</a> ·
  <a href="apps/macos/README.md">macOS 指南</a> ·
  <a href="CHANGELOG.md">更新日志</a> ·
  <a href="#仓库导航">仓库导航</a>
</p>

在 Mac 上，把光标放到想输入的位置，按住快捷键说话。松开后，茶米（ChimeIn）会把识别出的文字插入光标处，你可以接着用键盘修改。茶米只产出可编辑文本——即使说的是问题或命令，也不会回答、执行或替你发送。

## 核心特点

茶米是一个模型中立、本地优先的语音输入平台。语音识别和文字处理解耦选择；自由换模型时，快捷键、个人词典、写入校验和隐私边界照旧沿用。

- **本地优先，云端可选。** 架构级隐私边界：音频永不出本机，下载模型后在 Apple 芯片 Mac 上完全离线听写，无需账号、订阅或静默遥测；个人词典也始终留在本机。当你需要更强的智能整理、英文语法纠错或显式翻译时，可随时在「智能整理」中按功能就地开启自备密钥（BYOK）云端文字模型——默认全部关闭、绑定当前目标（更换服务商、接口地址或模型均需重新授权）、API 密钥仅存放在 macOS 钥匙串中，并可在「权限与隐私」中随时总览或一键撤销全部云端授权。发出的文字可能包含词典校正过的词（翻译仅发送口令前的内容），音频和词典本身始终留在本机；保存密钥不会发出任何请求，本地失败也绝不静默回退到云端——不被迫全上云，也不被锁死在纯本地。
- **模型中立，自由换模型。** 不绑定单一 AI 厂商或固定运行时。在「语音输入」页可打开模型对比，在「模型」页可直接对比并下载经 SHA-256 校验的本地语音模型：中英混说整句推荐阿里千问 **Qwen3-ASR 0.6B**，想边说边看可换用 NVIDIA **Nemotron 3.5 Streaming 0.6B** 并开启「实时预览」（流式识别可能更容易听错英文人名和术语）。在「模型 → 文字整理模型」同样可自由切换文字整理与翻译后端：离线本地规则、本机 **Ollama / LM Studio**，或自备密钥（**BYOK**）接入 OpenAI 兼容接口（如 OpenRouter、DeepSeek、Gemini、OpenAI 等）与 **Anthropic**。
- **自然语音指令，严守输入边界。** 自然口述的同时，可直接在句尾或句中下达明确的文字指令：在「智能整理」中开启「按口令翻译」并满足当前文字后端的授权条件后，句尾说出「翻译一下」或「translate this」即可直接插入译文——仅发送口令前的内容（可能包含词典校正过的词），紧邻的直接否定（如「不用翻译一下」「don’t translate this」）或引用提及不会误触发；口述句中自我纠正（如离线规则支持的「不」「不对」「不是」，以及接入文字模型后的「算了」「改用」等）与多步编号列举时，由「智能整理」自动规整；也可开启英文语法纠错并原样保留中文。茶米始终是纯文字输入工具——绝不是会执行命令、点击界面、回答问题或擅自发送消息的 Agent。
- **原生极速，轻量低延迟。** 应用壳与产品逻辑采用 Rust 原生实现（`objc2` + Longbridge NSH），配合 `transcribe.cpp` 调用 Apple 芯片 Metal 本地推理，无 Electron / 浏览器壳开销；在 Apple 芯片 Metal 环境下使用内置 0.6B 模型时，本地实测热态松手到出字中位延迟可达亚秒级（[本地基准](docs/feature-map.md#r3)中 Qwen3-ASR 0.6B 为 179 ms、Nemotron 3.5 为 79 ms；CPU 或更大模型会更慢），流式模型还支持按需开启「实时预览」，并配有五页 Material 3 统一原生设置界面（语音输入、智能整理、词典、模型、权限与隐私）及菜单栏中英文切换。致力于保留中文语境中的英文术语、人名、数字与否定词（如上方样音中的「不要」、Lisa 与 API），配合本地「词典」实现经校验的单次跨应用写入、无输入框自动复制一次（提示「已复制，可直接粘贴」）及 5 分钟内存草稿找回（失败时不覆盖剪贴板，也不阻塞下一次听写）。
- **跨端 Rust 架构。** 围绕共享的 Rust 契约与隐私边界向多端演进：macOS 现已使用完整 `chimein-core`，iOS 已将录音与键盘核心逻辑迁入 Rust 并复用模型校验（开发中），Android 处于规划阶段；详见下方[平台进展](#平台进展)。

## 平台进展

围绕共享 Rust 契约与边界推进的跨端路线 — **macOS**：现已可用 · **iOS**：即将推出（开发中） · **Android**：规划中（稍后排期）。

- **macOS（`0.9.0` · 现已可用）** — 面向 Apple 芯片（macOS 14+）的当前主力版本。采用 Rust + Longbridge NSH + AppKit（`objc2`）原生壳与 Metal 本地识别（`transcribe.cpp`），包含快捷键优先听写、统一设置界面、模型对比与下载、双语写作工具、个人词典、随包打包的第三方许可声明以及可选的 `ChimeIn Inline` 辅助程序。支持从源码构建，并在 GitHub 托管 CI 上完成验证，详见[更新日志](CHANGELOG.md)与 [macOS 指南](apps/macos/README.md)。
- **iOS（即将推出 · 开发中，iOS 18+）** — 当前为开发版，需在 Mac 上从源码构建和签名。采用 Rust + NSH + UIKit/AVFAudio（`objc2`），内置本地运行的千问 Qwen3-ASR 0.6B（CPU），键盘扩展与录音/候选词交接核心逻辑已迁入 Rust（Swift 仅保留 ActivityKit、AppIntents、WidgetKit 最小系统入口）。支持离线前台听写、就地编辑和复制粘贴，也提供只读 App Group 的可选键盘扩展（一次性候选插入与控制中心录音控制仍需真机验证，日常试用建议保留系统拼音键盘）。详见 [iPhone 指南](apps/ios/README.md)。
- **Android（规划中 · 稍后排期）** — 规划中的系统输入法（`InputMethodService`），暂缓，尚未开发。

## 快速开始

从源码构建需要一台搭载 Apple 芯片、运行 macOS 14 或更高版本的 Mac。请先安装 Xcode 命令行工具、Rust 1.97 或更高版本和 CMake。首次构建需要联网获取依赖。

[打包脚本](apps/macos/package.sh)使用系统语音 Tingting（婷婷）生成样音，还需要 Silero VAD v6.2 F32 语音活动检测模型。如果脚本找不到它，请将[指定版本的权重](https://github.com/cjpais/Handy/blob/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src-tauri/resources/models/silero-vad-v6.2-F32.gguf)保存为 `apps/macos/out/silero.gguf`。

在仓库根目录运行以下命令，[构建并打开应用](apps/macos/README.md#build--package)。

```sh
(cd apps/macos && ./package.sh)
open apps/macos/out/ChimeIn.app
```

1. 打开「模型」，找到千问 Qwen3-ASR 0.6B。若未安装，先点「下载」；确认模型显示「当前使用」，否则点「切换使用」（也可以在「语音输入」页进入模型对比）。
2. 回到「语音输入」，点「播放样音」。这一步无需麦克风权限或 API 密钥，也不会把文字写入其他应用。
3. 在「语音输入」页点「按住说话」旁的键位，按下并松开想用的快捷键。打开「练习输入框」（或在「测试与跨应用」中试用听写），按住快捷键试说一句；首次使用时按提示允许麦克风访问。完成引导后，可从「听写帮助」再次打开练习或播放样音。
4. 要在其他应用里输入，请打开「跨应用设置」，按提示在系统设置中为 ChimeIn 开启「辅助功能」权限。

## 仓库导航

- **代码** · [macOS 应用与 Inline 输入法](apps/macos/README.md)（Rust、NSH、objc2 与 Metal） · [iPhone 开发版](apps/ios/README.md)（Rust、NSH、objc2 与 CPU） · [跨平台 Rust 核心](crates/chimein-core/)
- **发布与产品** · [更新日志](CHANGELOG.md) · [产品原则](PRODUCT.md) · [设计规范](DESIGN.md) · [品牌资源](assets/brand/) · [产品简介](docs/product-brief.md) · [功能地图](docs/feature-map.md)
- **架构** · [会话生命周期与隐私](docs/architecture.md) · [架构决策](docs/adr/)
- **调研** · [同类工具对比](docs/comparable.md) · [macOS 设置研究](docs/mac-settings-study.md)
- **macOS 规格** · [听写与草稿恢复](docs/mac-v1-spec.md) · [原生实现](docs/mac-v1-tech-spec.md) · [写作工具与授权](docs/mac-v1.1-tech-spec.md) · [验收清单](docs/mac-acceptance-register.csv)

## 许可与致谢

ChimeIn 的原创部分采用 [MIT 许可](LICENSE)。第三方代码与语音模型各有许可，详见[致谢](ACKNOWLEDGMENTS.md)、[上游代码记录](docs/upstream/HANDY_LEDGER.md)和[第三方声明](THIRD_PARTY_NOTICES.md)。

## 参与贡献

欢迎提交问题反馈、功能建议或 Pull Request。本地构建、验证命令与项目边界请参见[贡献指南](CONTRIBUTING.md)。
