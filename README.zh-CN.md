<h1 id="chimein" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/chimein-wordmark-zh-CN-dark.svg">
    <img src="assets/brand/chimein-wordmark-zh-CN-light.svg" width="428" alt="茶米 ChimeIn">
  </picture>
</h1>

<p align="center"><a href="README.md">English</a> · <strong>简体中文</strong></p>

<p align="center">
  <strong>本地优先、云端可选、模型中立的原生语音输入。</strong><br>
  音频留在你的 Mac 上，边说边出字，语音与文字模型可跨厂商自由切换。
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

茶米是模型中立、本地优先的语音输入平台。快捷键、词典、写入校验和隐私边界保持不变；语音识别和文字处理可以分开更换。

- **本地优先，云端可选。** 音频永不出本机。下载模型后可在 Apple 芯片 Mac 上完全离线听写，无需账号、订阅或静默遥测；个人词典也留在本机。智能整理、英文校对和翻译默认关闭。自备密钥（BYOK）云端文字模型需按功能单独授权，并绑定当前目标（更换服务商、接口地址或模型都要重新授权）；API 密钥只存放在 macOS 钥匙串。「权限与隐私」可总览并一键撤销全部云端授权。保存密钥不会发出请求，本地失败也绝不静默改走云端。
- **原生轻量，边说边出字。** 产品逻辑用纯 Rust 与原生 Apple 框架实现，没有 Electron 或 WebView。在 Apple 芯片 Metal 上，内置 0.6B 模型的热态松手到出字中位延迟为亚秒级（[本地基准](docs/feature-map.md#r3)：Qwen3-ASR 0.6B 为 179 ms，Nemotron 3.5 为 79 ms；CPU 或更大模型会更慢）。全新配置下，Qwen3-ASR 0.6B 的「实时预览」默认开启，可随时关闭。预览在整句识别器上复用同一份已校验的 GGUF 权重做增量识别（预览可能局部修正前文，最终仍由同一模型给出整句结果）；只有 Nemotron 3.5 使用原生流式识别，单独选用 Nemotron 时实时预览仍保持关闭。旧偏好文件若没有 `qwen_live_preview`，或用户已保存关闭，重启后仍保持关闭。仅当选中 **茶米输入法** 且当前输入框成功建立内联会话（IMK `Begin` 成功）时，预览才出现在光标处；终端、画布、密码框等不支持内联或握手失败时，会自动回退到悬浮字幕。一次听写只用一个识别器，不会再用第二个模型悄悄改写最终结果。
- **模型中立，自由换模型。** 在「模型」中从五款精选本地语音模型里按需选择：**Qwen3-ASR 0.6B**（默认）、**Qwen3-ASR 1.7B**、**SenseVoice Small**、**Parakeet TDT 0.6B v2** 和 **Nemotron 3.5 Streaming 0.6B**，下载均经 SHA-256 校验。本地语音识别与本机智能整理规则均原生运行，无需安装第三方本地服务；如需云端润色或翻译，可在「模型 → 文本模型 · 云端 BYOK」使用 **OpenRouter**（内置低延迟推荐模型并支持手填任意模型 ID）、**OpenAI**、**DeepSeek**、**Gemini** 等一键预设，也可手动配置自定义 OpenAI 兼容接口或 **Anthropic** 协议。
- **统一输入法，服务日常写作。** **茶米输入法** 是统一的 librime 中英输入法：拼音打字和语音听写进入同一输入框，候选窗使用不抢焦点的 `NSPanel`。可在本机导入本地 Rime 词库；导入失败或文件损坏时回退到随应用提供的 Apache-2.0 词库，「恢复默认」可一键切回。内置程序员高频词典含 277 条拼写和 155 个别名，默认关闭。中文与英文、数字之间默认自动加空格。听写快捷键支持组合键。麦克风电平表只在录音时出现；首选麦克风断开后改用系统默认设备，重新接入后自动恢复。设置分为五个原生页面：语音输入、智能整理、词典、模型、权限与隐私，云端授权就地放在对应写作功能旁。上方样音是识别目标：保留中文、英文术语、人名、数字和否定。
- **口语指令，严守输入边界。** 开启「按口令翻译」并完成当前目标授权后，句尾说「翻译一下」或「translate this」即可插入译文。只发送口令前的文字；否定和引用不会误触发。句中改口和编号列举可由智能整理规整。茶米始终是输入工具，语音指令也只改文字——不会执行命令、点击界面、回答问题或替你发送消息。

写入保持克制：一次校验后的写入；仅当快捷键会话确认无焦点，或非文本焦点未变化时，才自动复制一次（提示「已复制，可直接粘贴」）；插入失败则保留 5 分钟内存草稿，不覆盖更新的剪贴板，也不阻塞下一次听写。

## 平台进展

围绕共享 Rust 契约推进的跨端路线 — **macOS**：现已可用 · **iOS**：即将推出（开发中） · **Android**：暂缓。

- **macOS（现已可用）** — 面向 Apple 芯片（macOS 14+）。原生 Rust 应用，含本机 Metal 语音识别、快捷键听写、实时预览、统一的 **茶米输入法**、模型下载、写作工具和个人词典。目前从源码构建，尚未提供公开签名安装包。详见[更新日志](CHANGELOG.md)与 [macOS 指南](apps/macos/README.md)。
- **iOS（即将推出 · 开发中，iOS 18+）** — 第二阶段开发版，需从源码构建。宿主应用为轻量安装（架构目标约 30 MB），不再内置约 850 MB 的语音权重；首次使用语音时再下载本地模型。键盘扩展是 26 键 librime 拼音/英文键盘。本阶段内存预算目标为 35 MB，真机峰值尚未验收。先打开一次宿主以部署打字词库，再点键盘上的「语音」键，经本机 App Group 完成听写闭环。未安装语音模型时仍可离线打字。详见 [iPhone 指南](apps/ios/README.md)。
- **Android（暂缓）** — 规划中的系统输入法，尚未开发。

## 快速开始

从源码构建需要一台搭载 Apple 芯片、运行 macOS 14 或更高版本的 Mac。请先安装 Xcode 命令行工具、Rust 1.97 或更高版本和 CMake。首次构建需要联网获取依赖。

[打包脚本](apps/macos/package.sh)使用系统语音 Tingting（婷婷）生成样音，还需要 Silero VAD v6.2 F32 语音活动检测模型。如果脚本找不到它，请将[指定版本的权重](https://github.com/cjpais/Handy/blob/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src-tauri/resources/models/silero-vad-v6.2-F32.gguf)保存为 `apps/macos/out/silero.gguf`。

在仓库根目录运行以下命令，[构建输入法包与 `.pkg` 安装器](apps/macos/README.md#build--package)：

```sh
(cd apps/macos && CHIMEIN_BUILD_PKG=1 ./package.sh)
```

安装生成的 `apps/macos/out/ChimeIn-<version>-<build>.pkg`（或把 `apps/macos/out/ChimeIn.app` 复制到 `~/Library/Input Methods/ChimeIn.app` 做本地验证），然后在「系统设置 → 键盘 → 输入法」中添加 **茶米输入法**。

1. 打开「模型」，找到千问 Qwen3-ASR 0.6B。若未安装，先点「下载」；确认模型显示「当前使用」，否则点「切换使用」（也可以在「语音输入」页进入模型对比）。全新配置下实时预览默认开启，不需要时可关闭。
2. 回到「语音输入」，点「播放样音」。这一步无需麦克风权限或 API 密钥，也不会把文字写入其他应用。
3. 在「语音输入」页点「按住说话」旁的键位，按下并松开想用的快捷键。打开「练习输入框」（或在「测试与跨应用」中试用听写），按住快捷键试说一句；首次使用时按提示允许麦克风访问。完成引导后，可从「听写帮助」再次打开练习或播放样音。
4. 要在其他应用里输入，请打开「跨应用设置」，按提示在系统设置中为茶米输入法开启「辅助功能」权限。若要在同一输入法里打拼音并在光标处看到实时预览，请选择 **茶米输入法**。可从输入法菜单打开设置。

## 仓库导航

- **代码** · [macOS 输入法](apps/macos/README.md)（Rust、NSH、AppKit 与 Metal） · [iPhone 开发版](apps/ios/README.md)（Rust、NSH、UIKit 与 CPU） · [跨平台 Rust 核心](crates/chimein-core/)
- **发布与产品** · [更新日志](CHANGELOG.md) · [产品原则](PRODUCT.md) · [设计规范](DESIGN.md) · [品牌资源](assets/brand/) · [产品简介](docs/product-brief.md) · [功能地图](docs/feature-map.md)
- **架构** · [会话生命周期与隐私](docs/architecture.md) · [架构决策](docs/adr/)
- **调研** · [同类工具对比](docs/comparable.md) · [macOS 设置研究](docs/mac-settings-study.md)
- **macOS 规格** · [听写与草稿恢复](docs/mac-v1-spec.md) · [原生实现](docs/mac-v1-tech-spec.md) · [写作工具与授权](docs/mac-v1.1-tech-spec.md) · [验收清单](docs/mac-acceptance-register.csv)

## 许可与致谢

ChimeIn 的原创部分采用 [MIT 许可](LICENSE)。第三方代码与语音模型各有许可，详见[致谢](ACKNOWLEDGMENTS.md)、[上游代码记录](docs/upstream/HANDY_LEDGER.md)和[第三方声明](THIRD_PARTY_NOTICES.md)。

## 参与贡献

欢迎提交问题反馈、功能建议或 Pull Request。本地构建、验证命令与项目边界请参见[贡献指南](CONTRIBUTING.md)。
