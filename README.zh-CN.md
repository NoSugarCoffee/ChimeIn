<h1 id="chimein" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/chimein-wordmark-zh-CN-dark.svg">
    <img src="assets/brand/chimein-wordmark-zh-CN-light.svg" width="428" alt="茶米 ChimeIn">
  </picture>
</h1>

<p align="center"><a href="README.md">English</a> · <strong>简体中文</strong></p>

<p align="center">
  <strong>一句话里，中英文可以混着说。音频始终留在你的设备上。</strong>
</p>

<p align="center">
  <kbd>播放样音</kbd> → Qwen3-ASR 在你的 Mac 上识别<br>
  今天先<strong>不要</strong>发布这个版本，等 <strong>Lisa</strong> 确认一下 <strong>API</strong>，明天再决定要不要上线。
</p>

<p align="center">
  <a href="https://trychimein.com">官网</a> ·
  <a href="#快速开始">快速开始</a> ·
  <a href="apps/macos/README.md">macOS 指南</a> ·
  <a href="CHANGELOG.md">更新日志</a> ·
  <a href="#仓库导航">仓库导航</a>
</p>

在 Mac 上，把光标放到想输入的位置，按住快捷键说话。松开后，茶米（ChimeIn）会把识别出的文字插入光标处，你可以接着用键盘修改。茶米只产出可编辑文本——即使说的是问题或命令，也不会回答、执行或替你发送。

## 听写与隐私

茶米是一个模型无关、本地优先的语音输入平台。语音识别和文字处理可以分别选择模型；换模型时，快捷键、个人词典、写入校验和隐私边界都可以照旧使用。

- **离线听写与模型对比。** 在「听写」页可以打开模型对比；在「模型」页可以直接对比并下载经 SHA-256 校验的本地语音模型，下载后断网也能在 Apple 芯片 Mac 上听写。中英文混说推荐用千问 **Qwen3-ASR 0.6B** 识别整句；想边说边看文字，可以换用 **Nemotron 3.5 Streaming 0.6B** 并开启「实时预览」（流式识别可能更容易听错英文人名和术语）。
- **保留细节与个人词典。** 试完样音，可以核对「不要」有没有漏掉、Lisa 和 API 的拼写是否正确。「词典」内置本地开发常用词条，支持自定义写法、别名与导入预览，词典本身始终留在本机。
- **按需使用双语写作工具。** 「智能整理」可以仅靠本地规则离线运行（去除语气词、处理简单的自我纠正，并整理编号列表），也可接入文字模型。在「写作」中可连接本机 **Ollama / LM Studio**，或自备密钥的 **OpenAI 兼容 / Anthropic** 接口，按需启用大模型整理、英文语法纠错（中文原样保留）和显式翻译（仅在说出「翻译一下」或「translate this」等口令时触发，严守非 Agent 边界）。云端 API 密钥仅保存在 macOS 钥匙串中。
- **按功能控制云端文字授权。** 云端文字处理默认关闭。在「隐私」里分别为智能整理、英文语法纠错和翻译开启授权。发出的文字可能包含词典校正过的词（翻译仅发送口令前的内容），音频和词典本身留在本机。更换服务商、接口地址或模型后，需要重新授权。
- **没有输入框时听写与草稿找回。** 在 Mac 桌面或可确认的非输入区域用快捷键听写，看到「已复制，可直接粘贴」后，最终文字会替换这台 Mac 的剪贴板内容一次，方便自行粘贴。如果焦点移走或无法确认是否写入，茶米会在内存中保留最近一条失败草稿（最长 5 分钟）；先核对目标输入框，再按需从菜单栏选择「复制草稿」。这些失败情况下，只有主动复制才会改动剪贴板，且不会阻塞下一次听写。
- **统一原生 macOS 设置。** 基于 Rust、NSH 与 AppKit（`objc2`）打造的五页 Material 3 统一设置界面（听写、写作、词典、模型、隐私），并支持从菜单栏直接切换中英文界面。

## 平台进展

- **macOS（`0.8.0`）** — 面向 Apple 芯片（macOS 14+）的当前主力版本。采用 Rust + Longbridge NSH + AppKit（`objc2`）原生壳与 Metal 本地识别（`transcribe.cpp`），包含快捷键优先听写、统一设置界面、模型对比与下载、双语写作工具、个人词典、随包打包的第三方许可声明以及可选的 `ChimeIn Inline` 辅助程序。支持从源码构建，并在 GitHub 托管 CI 上完成验证，详见[更新日志](CHANGELOG.md)与 [macOS 指南](apps/macos/README.md)。
- **iPhone（开发版，iOS 18+）** — 需在 Mac 上从源码构建和签名。采用 Rust + NSH + UIKit/AVFAudio（`objc2`），内置本地运行的千问 Qwen3-ASR 0.6B（CPU），键盘扩展与录音/候选词交接核心逻辑已迁入 Rust（Swift 仅保留 ActivityKit、AppIntents、WidgetKit 最小系统入口）。支持离线前台听写、就地编辑和复制粘贴，也提供只读 App Group 的可选键盘扩展（一次性候选插入与控制中心录音控制仍需真机验证，日常试用建议保留系统拼音键盘）。详见 [iPhone 指南](apps/ios/README.md)。
- **Android** — 暂缓（规划中的 `InputMethodService`，尚未开发）。

## 快速开始

从源码构建需要一台搭载 Apple 芯片、运行 macOS 14 或更高版本的 Mac。请先安装 Xcode 命令行工具、Rust 1.97 或更高版本和 CMake。首次构建需要联网获取依赖。

[打包脚本](apps/macos/package.sh)使用系统语音 Tingting（婷婷）生成样音，还需要 Silero VAD v6.2 F32 语音活动检测模型。如果脚本找不到它，请将[指定版本的权重](https://github.com/cjpais/Handy/blob/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src-tauri/resources/models/silero-vad-v6.2-F32.gguf)保存为 `apps/macos/out/silero.gguf`。

在仓库根目录运行以下命令，[构建并打开应用](apps/macos/README.md#build--package)。

```sh
(cd apps/macos && ./package.sh)
open apps/macos/out/ChimeIn.app
```

1. 打开「模型」，找到千问 Qwen3-ASR 0.6B。若未安装，先点「下载」；确认模型显示「当前使用」，否则点「切换使用」（也可以在「听写」页进入模型对比）。
2. 回到「听写」，点「播放样音」。这一步无需麦克风权限或 API 密钥，也不会把文字写入其他应用。
3. 在「听写」页点「按住说话」旁的键位，按下并松开想用的快捷键。打开「练习输入框」（或在「设置与帮助」中试用听写），按住快捷键试说一句；首次使用时按提示允许麦克风访问。完成引导后，可从「听写帮助」再次打开练习或播放样音。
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
