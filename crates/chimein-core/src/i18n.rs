//! Bilingual localization (`zh-Hans` & `en`), following the system by default.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Locale {
    #[serde(rename = "zh-Hans")]
    ZhHans,
    #[default]
    #[serde(rename = "en")]
    En,
}

impl Locale {
    pub fn from_tag(tag: &str) -> Self {
        let lower = tag.to_ascii_lowercase();
        if lower.starts_with("zh") {
            Self::ZhHans
        } else {
            Self::En
        }
    }

    pub fn from_env() -> Self {
        for var in ["CHIMEIN_LANG", "LC_ALL", "LANG"] {
            if let Ok(val) = std::env::var(var) {
                if !val.is_empty() {
                    return Self::from_tag(&val);
                }
            }
        }
        Self::En
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Strings {
    pub locale: Locale,
}

impl Strings {
    pub const fn new(locale: Locale) -> Self {
        Self { locale }
    }

    pub fn is_zh(&self) -> bool {
        self.locale == Locale::ZhHans
    }

    pub fn pick<'a>(&self, zh: &'a str, en: &'a str) -> &'a str {
        if self.is_zh() {
            zh
        } else {
            en
        }
    }

    pub fn app_title(&self) -> &'static str {
        "ChimeIn"
    }

    pub fn language_save_error(&self) -> &'static str {
        self.pick("无法保存语言设置", "Could not save language")
    }

    pub fn ready(&self) -> &'static str {
        self.pick("就绪", "Ready")
    }

    pub fn loading_model(&self) -> &'static str {
        self.pick("正在载入本地模型…", "Loading local model…")
    }

    pub fn switching_model(&self) -> &'static str {
        self.pick("正在切换本地模型…", "Switching local model…")
    }

    pub fn uninstalling_model(&self) -> &'static str {
        self.pick("正在卸载本地模型…", "Uninstalling local model…")
    }

    pub fn uninstall_model_btn(&self) -> &'static str {
        self.pick("卸载", "Uninstall")
    }

    pub fn confirm_uninstall_btn(&self) -> &'static str {
        self.pick("确认卸载", "Confirm Uninstall")
    }

    pub fn cancel_btn(&self) -> &'static str {
        self.pick("取消", "Cancel")
    }

    pub fn uninstall_model_ax_label(&self, model_name: &str) -> String {
        if self.is_zh() {
            format!("卸载 {model_name}")
        } else {
            format!("Uninstall {model_name}")
        }
    }

    pub fn uninstall_confirm_title(&self, model_name: &str) -> String {
        if self.is_zh() {
            format!("卸载 {model_name}？")
        } else {
            format!("Uninstall {model_name}?")
        }
    }

    pub fn uninstall_confirm_body(&self, freed_size: &str) -> String {
        if self.is_zh() {
            format!("将从此 Mac 删除本地模型文件（约释放 {freed_size} 空间），之后可随时重新下载。")
        } else {
            format!(
                "This removes the local model files ({freed_size}) from this Mac to free disk space. You can download it again anytime."
            )
        }
    }

    pub fn uninstall_active_switch_note(&self, fallback_name: &str) -> String {
        if self.is_zh() {
            format!("卸载后将自动切换至 {fallback_name}。")
        } else {
            format!("Active dictation will switch to {fallback_name}.")
        }
    }

    pub fn uninstall_active_none_note(&self) -> &'static str {
        self.pick(
            "卸载后本机将没有已安装的语音模型，需要重新下载后才能听写。",
            "No local speech model will remain installed until you download another one.",
        )
    }

    pub fn uninstall_blocked_recording(&self) -> &'static str {
        self.pick(
            "正在录音或转写，请结束后再卸载模型",
            "Finish recording or transcribing before uninstalling a model",
        )
    }

    pub fn uninstall_blocked_loading(&self) -> &'static str {
        self.pick(
            "正在载入或切换模型，请稍后再卸载",
            "Wait for model loading to finish before uninstalling",
        )
    }

    pub fn uninstall_blocked_downloading(&self) -> &'static str {
        self.pick(
            "该模型正在下载，请先取消下载后再卸载",
            "Cancel the active download before uninstalling this model",
        )
    }

    pub fn uninstall_succeeded(&self, model_name: &str, freed_size: &str) -> String {
        if self.is_zh() {
            format!("已卸载 {model_name}（释放 {freed_size}）")
        } else {
            format!("Uninstalled {model_name} (freed {freed_size})")
        }
    }

    pub fn uninstall_switching(
        &self,
        model_name: &str,
        freed_size: &str,
        fallback_name: &str,
    ) -> String {
        if self.is_zh() {
            format!("已卸载 {model_name}（{freed_size}）· 切换至 {fallback_name}…")
        } else {
            format!("Uninstalled {model_name} ({freed_size}) · Switching to {fallback_name}…")
        }
    }

    pub fn uninstall_no_model_left(&self, model_name: &str, freed_size: &str) -> String {
        if self.is_zh() {
            format!("已卸载 {model_name}（释放 {freed_size}）· 请下载模型")
        } else {
            format!("Uninstalled {model_name} (freed {freed_size}) · Download a model")
        }
    }

    pub fn uninstall_failed(&self, model_name: &str) -> String {
        if self.is_zh() {
            format!("卸载 {model_name} 失败")
        } else {
            format!("Could not uninstall {model_name}")
        }
    }

    pub fn model_missing(&self) -> &'static str {
        self.pick(
            "本地模型未下载 · 请在「模型」下载",
            "Local model missing · Download in Models",
        )
    }

    pub fn preparing(&self) -> &'static str {
        self.pick("准备中…", "Preparing…")
    }

    pub fn listening(&self) -> &'static str {
        self.pick("正在听…", "Listening…")
    }

    pub fn sample_playback(&self) -> &'static str {
        self.pick("样音试听中…", "Playing sample…")
    }

    pub fn transcribing(&self) -> &'static str {
        self.pick("正在转写…", "Transcribing…")
    }

    pub fn verifying_write(&self) -> &'static str {
        self.pick("正在核对写入…", "Verifying insertion…")
    }

    pub fn inserted(&self) -> &'static str {
        self.pick("已写入", "Inserted")
    }

    pub fn local_done(&self) -> &'static str {
        self.pick("已完成 · 可复制", "Done · Ready to copy")
    }

    pub fn cancelled(&self) -> &'static str {
        self.pick("已取消", "Cancelled")
    }

    pub fn no_speech(&self) -> &'static str {
        self.pick("未检测到语音", "No speech detected")
    }

    pub fn mic_not_ready(&self) -> &'static str {
        self.pick("麦克风还没就绪，请重试", "Mic wasn't ready · Try again")
    }

    pub fn mic_unavailable(&self) -> &'static str {
        self.pick("麦克风未就绪", "Microphone unavailable")
    }

    pub fn warning_10s(&self) -> &'static str {
        self.pick("还可录音 10 秒", "10 seconds remaining")
    }

    pub fn duration_cap_draft(&self) -> &'static str {
        self.pick(
            "已到 60 秒时限 · 已留草稿",
            "60 s limit reached · Saved as draft",
        )
    }

    pub fn copy_draft_hint(&self) -> &'static str {
        self.pick(
            "未写入 · 5 分钟内从菜单栏复制草稿",
            "Not inserted · Copy draft from menu bar (5 min)",
        )
    }

    pub fn not_inserted_copied(&self) -> &'static str {
        self.pick(
            "未能直接写入，已复制到剪贴板（⌘V 粘贴）",
            "Not inserted · Copied (⌘V to paste)",
        )
    }

    pub fn unconfirmed_copied(&self) -> &'static str {
        self.pick(
            "写入未确认，已复制（粘贴前请核对输入框）",
            "Unconfirmed · Copied (check field before pasting)",
        )
    }

    pub fn check_original_field(&self) -> &'static str {
        self.pick(
            "写入未确认 · 请核对原输入框",
            "Unconfirmed · Check original field",
        )
    }

    pub fn check_before_pasting(&self) -> &'static str {
        self.pick(
            "写入未确认 · 粘贴前请先核对原输入框",
            "Unconfirmed · Check original field before pasting",
        )
    }

    pub fn uncertain_draft_title(&self) -> &'static str {
        self.pick(
            "请先核对原输入框（保留 5 分钟）",
            "Check original field first (5 min)",
        )
    }

    pub fn protected_input(&self) -> &'static str {
        self.pick(
            "安全输入已开启 · 已阻止听写",
            "Secure input active · Dictation blocked",
        )
    }

    pub fn needs_accessibility(&self) -> &'static str {
        self.pick(
            "请先在系统设置开启辅助功能",
            "Enable Accessibility in System Settings",
        )
    }

    pub fn copied(&self) -> &'static str {
        self.pick("已复制", "Copied")
    }

    pub fn ready_to_paste(&self) -> &'static str {
        self.pick("已复制，可直接粘贴", "Copied · Ready to paste")
    }

    pub fn copy_draft_failed(&self) -> &'static str {
        self.pick(
            "复制失败 · 草稿保留 5 分钟",
            "Copy failed · Draft kept for 5 min",
        )
    }

    pub fn copy_failed(&self) -> &'static str {
        self.pick("复制失败，请重试", "Copy failed · Try again")
    }

    pub fn timeout_no_final(&self) -> &'static str {
        self.pick("处理超时 · 未生成最终文本", "Timed out · No final text")
    }

    pub fn audio_stays_local(&self) -> &'static str {
        self.pick("音频仅留在本机 Mac", "Audio stays on this Mac")
    }

    pub fn speech_model_label(&self) -> &'static str {
        self.pick("语音识别 (ASR) · 本地", "Speech (ASR) · Local")
    }

    pub fn text_model_label(&self) -> &'static str {
        self.pick("文字处理 (LLM) · 原文直出", "Text (LLM) · Raw Passthrough")
    }

    pub fn text_model_v11_hint(&self) -> &'static str {
        self.pick(
            "默认保留原文 · 可在「智能整理」与「模型」中配置",
            "Raw transcript by default · Configure in Smart Organization and Models",
        )
    }

    pub fn dictation_tab(&self) -> &'static str {
        self.pick("语音输入", "Voice Input")
    }

    pub fn writing_tab(&self) -> &'static str {
        self.pick("智能整理", "Smart Organization")
    }

    pub fn dictionary_tab(&self) -> &'static str {
        self.pick("词典", "Dictionary")
    }

    pub fn models_tab(&self) -> &'static str {
        self.pick("模型", "Models")
    }

    pub fn privacy_tab(&self) -> &'static str {
        self.pick("权限与隐私", "Permissions & Privacy")
    }

    pub fn text_model_active_label(&self) -> &'static str {
        self.pick("文字处理 (LLM)", "Text (LLM)")
    }

    pub fn smart_org_label(&self) -> &'static str {
        self.pick("智能整理", "Smart Organization")
    }

    pub fn proofread_en_label(&self) -> &'static str {
        self.pick("英文语法纠错", "English Proofreading")
    }

    pub fn explicit_translate_label(&self) -> &'static str {
        self.pick("按口令翻译", "Translate on request")
    }

    pub fn connections_heading(&self) -> &'static str {
        self.pick("模型连接", "Connections")
    }

    pub fn add_connection_btn(&self) -> &'static str {
        self.pick("添加连接", "Add Connection")
    }

    pub fn add_term_btn(&self) -> &'static str {
        self.pick("添加词条", "Add Term")
    }

    pub fn original_transcript_label(&self) -> &'static str {
        self.pick(
            "原始转写（可随时复制还原）",
            "Original Transcript (reversible)",
        )
    }

    pub fn shortcuts_row(&self) -> &'static str {
        self.pick("快捷键", "Shortcuts")
    }

    pub fn set_shortcut(&self) -> &'static str {
        self.pick("设置快捷键…", "Set shortcut…")
    }

    pub fn microphone_row(&self) -> &'static str {
        self.pick("麦克风", "Microphone")
    }

    pub fn system_default_mic(&self) -> &'static str {
        self.pick("跟随系统默认", "System default")
    }

    pub fn live_preview_row(&self) -> &'static str {
        self.pick("实时预览", "Live Preview")
    }

    pub fn live_preview_hint(&self) -> &'static str {
        self.pick(
            "使用 Nemotron 3.5 原生流式边说边出字。在中英混说测试中，它保留的英文词较少。",
            "Nemotron streams words natively as you speak. It kept fewer English words in our mixed speech test.",
        )
    }

    pub fn live_preview_qwen_hint(&self) -> &'static str {
        self.pick(
            "新配置默认开启：使用 Qwen3-ASR 0.6B 边说边出字，可能局部修正前文；可随时关闭。使用茶米输入法时直接显示在光标处，否则走悬浮字幕。",
            "Enabled by default for new profiles: Qwen3-ASR 0.6B streams words and may revise earlier text. Turn it off anytime. Inline with ChimeIn or floating capsule otherwise.",
        )
    }

    pub fn live_preview_switch_hint(&self) -> &'static str {
        self.pick(
            "当前模型不支持实时预览。开启将切换至 Qwen3-ASR 0.6B 或 Nemotron 3.5。",
            "Current model does not support Live Preview. Turning on switches to Qwen3-ASR 0.6B or Nemotron 3.5.",
        )
    }

    pub fn auto_space_cjk_row(&self) -> &'static str {
        self.pick(
            "中英与数字间自动加空格",
            "Auto-space Chinese, English, and numbers",
        )
    }

    pub fn auto_space_cjk_hint(&self) -> &'static str {
        self.pick(
            "在中文与英文、数字之间自动插入空格（如「明天 3 点核对 API」），完全在本地处理。",
            "Automatically insert spaces between Chinese text and English words or numbers locally on this Mac.",
        )
    }

    pub fn omit_trailing_period_row(&self) -> &'static str {
        self.pick("省略句末句号", "Omit trailing period")
    }

    pub fn omit_trailing_period_hint(&self) -> &'static str {
        self.pick(
            "听写完成时去掉末尾句号（。/.），保留问号与感叹号。句中插字与单行、搜索或地址输入框默认自动省略。",
            "Drop a trailing period (. / 。) on finished dictation while keeping ? and !. Mid-sentence insertions and single-line, search, or address fields omit it automatically.",
        )
    }

    pub fn start_recording(&self) -> &'static str {
        self.pick("开始录音", "Start Dictation")
    }

    pub fn stop_and_finish(&self) -> &'static str {
        self.pick("结束并定稿", "Finish")
    }

    pub fn try_sample(&self) -> &'static str {
        self.pick("样音试听", "Try Sample")
    }

    pub fn cancel_esc(&self) -> &'static str {
        self.pick("取消 Esc", "Cancel Esc")
    }

    pub fn practice_window(&self) -> &'static str {
        self.pick("练习输入框", "Practice")
    }

    pub fn cross_app_setup(&self) -> &'static str {
        self.pick("跨应用设置", "Cross-App Setup")
    }

    pub fn latest_failed_title(&self) -> &'static str {
        self.pick(
            "最近未写入草稿（保留 5 分钟）",
            "Latest Failed Draft (5 min)",
        )
    }

    pub fn latest_success_title(&self) -> &'static str {
        self.pick("最近成功结果（保留 60 秒）", "Most Recent Result (60 s)")
    }

    pub fn copy_btn(&self) -> &'static str {
        self.pick("复制", "Copy")
    }

    pub fn dismiss_btn(&self) -> &'static str {
        self.pick("清除", "Dismiss")
    }

    pub fn empty_placeholder(&self) -> &'static str {
        self.pick(
            "试试按住快捷键，说一句带英文术语的中文。",
            "Hold your shortcut and speak naturally in Chinese or English.",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_title_is_the_same_in_both_locales() {
        for locale in [Locale::ZhHans, Locale::En] {
            let strings = Strings::new(locale);
            assert_eq!(strings.app_title(), "ChimeIn");
        }
    }

    #[test]
    fn resolves_zh_and_en_locales_cleanly() {
        assert_eq!(Locale::from_tag("zh-Hans-CN"), Locale::ZhHans);
        assert_eq!(Locale::from_tag("zh_CN.UTF-8"), Locale::ZhHans);
        assert_eq!(Locale::from_tag("en-US"), Locale::En);
        assert_eq!(Locale::from_tag("ja-JP"), Locale::En);

        let zh = Strings::new(Locale::ZhHans);
        let en = Strings::new(Locale::En);
        assert_ne!(zh.ready(), en.ready());
        assert_ne!(zh.audio_stays_local(), en.audio_stays_local());
        assert_eq!(zh.omit_trailing_period_row(), "省略句末句号");
        assert_eq!(en.omit_trailing_period_row(), "Omit trailing period");
        assert!(zh.omit_trailing_period_hint().contains("单行、搜索或地址"));
        assert!(en
            .omit_trailing_period_hint()
            .contains("single-line, search, or address"));
        assert_eq!(zh.uninstall_model_btn(), "卸载");
        assert_eq!(en.uninstall_model_btn(), "Uninstall");
        assert_eq!(zh.confirm_uninstall_btn(), "确认卸载");
        assert_eq!(en.confirm_uninstall_btn(), "Confirm Uninstall");
        assert!(zh
            .uninstall_confirm_title("Qwen3-ASR 0.6B")
            .contains("卸载"));
        assert!(en
            .uninstall_confirm_title("Qwen3-ASR 0.6B")
            .contains("Uninstall"));
        assert!(zh.uninstall_confirm_body("850 MB").contains("850 MB"));
        assert!(en.uninstall_confirm_body("850 MB").contains("850 MB"));
        assert_ne!(
            zh.uninstall_blocked_recording(),
            en.uninstall_blocked_recording()
        );
        assert_ne!(
            zh.uninstall_blocked_downloading(),
            en.uninstall_blocked_downloading()
        );
    }
}
