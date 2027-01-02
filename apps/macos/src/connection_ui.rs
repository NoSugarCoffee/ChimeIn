//! Native NSH cloud BYOK connection editor inside the Text Processing tab.
//!
//! Replaces the blocking AppKit `NSAlert` modal so every field uses NSH's native
//! `NSTextField` / `NSSecureTextField` pipeline with reliable keyboard focus,
//! `Cmd+V` paste, `Cmd+A` select-all, Backspace, `Tab` traversal, and inline
//! validation without discarding user edits. API keys stay transient in UI state
//! only while editing, are written directly to macOS Keychain (`com.chimein.macos.byok`),
//! and are wiped immediately on save, cancel, or close.

use crate::{mac, send, settings::*, Message, Palette, Strings, UiText};
use chimein_core::connections::{
    ConnectionProfile, ConnectionsStore, PrivacyConsent, ProviderKind, ProviderPreset,
};
use nsh_base::{button, SelectItem};
use nsh_core::{element::input, prelude::*};

fn validation_error_text(profile: &ConnectionProfile) -> Option<UiText> {
    if profile.name.trim().is_empty() {
        return Some(UiText::new(|s| {
            s.pick("请填写连接名称。", "Enter a connection name.")
                .into()
        }));
    }
    let url = profile.normalized_base_url();
    let authority = url
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default())
        .unwrap_or_default();
    if url.contains(['|', '\\'])
        || url.chars().any(char::is_whitespace)
        || authority.contains('@')
        || !(url.starts_with("https://") || url.starts_with("http://"))
    {
        return Some(UiText::new(|s| {
            s.pick(
                "接口地址必须以 https:// 或 http:// 开头，不含空格或内嵌凭据。",
                "Base URL must start with https:// or http:// with no spaces or embedded credentials.",
            )
            .into()
        }));
    }
    if profile.model.trim().is_empty() || profile.model.contains('|') {
        return Some(UiText::new(|s| {
            s.pick("请填写有效的模型 ID。", "Enter a valid model ID.")
                .into()
        }));
    }
    None
}

fn kind_id(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Anthropic => "anthropic",
        ProviderKind::OpenAiCompatible | ProviderKind::LocalOllama => "openai_compatible",
    }
}

fn parse_kind(id: &str) -> ProviderKind {
    match id {
        "anthropic" => ProviderKind::Anthropic,
        _ => ProviderKind::OpenAiCompatible,
    }
}

fn saved_kind(preserve_legacy: bool, selected: ProviderKind) -> ProviderKind {
    if preserve_legacy {
        ProviderKind::LocalOllama
    } else {
        selected.editable_cloud_kind()
    }
}

fn destination_changed(
    original_kind: Option<ProviderKind>,
    original_base_url: &str,
    next: &ConnectionProfile,
) -> bool {
    let Some(original_kind) = original_kind else {
        return false;
    };
    original_kind != next.kind
        || original_base_url.trim().trim_end_matches('/') != next.normalized_base_url()
}

fn should_clear_key_on_preset(
    current_preset: ProviderPreset,
    current_base_url: &str,
    preserve_legacy: bool,
    next_preset: ProviderPreset,
) -> bool {
    current_preset != next_preset
        || preserve_legacy
        || current_base_url.trim().trim_end_matches('/')
            != next_preset.default_base_url().trim_end_matches('/')
}

fn needs_replacement_key(
    destination_changed: bool,
    secret_empty: bool,
    has_saved_key: bool,
) -> bool {
    destination_changed && secret_empty && has_saved_key
}

#[derive(Clone, Copy)]
pub struct Panel {
    open: Signal<bool>,
    editing_id: Signal<Option<String>>,
    original_kind: Signal<Option<ProviderKind>>,
    original_base_url: Signal<String>,
    preserve_legacy_kind: Signal<bool>,
    preset: Signal<ProviderPreset>,
    kind: Signal<ProviderKind>,
    name: Signal<String>,
    base_url: Signal<String>,
    model: Signal<String>,
    api_key: Signal<String>,
    error: Signal<Option<UiText>>,
    area: ElementRef,
}

impl Panel {
    pub fn new() -> Self {
        let this = Self {
            open: signal(false),
            editing_id: signal(None),
            original_kind: signal(None),
            original_base_url: signal(String::new()),
            preserve_legacy_kind: signal(false),
            preset: signal(ProviderPreset::OpenRouter),
            kind: signal(ProviderKind::OpenAiCompatible),
            name: signal(String::new()),
            base_url: signal(String::new()),
            model: signal(String::new()),
            api_key: signal(String::new()),
            error: signal(None),
            area: element_ref(),
        };
        effect(move || {
            if this.open.get() {
                this.area.reveal(
                    RevealOptions::default()
                        .vertical(ScrollAlignment::End)
                        .animated(false),
                );
            }
        });
        this
    }

    pub fn is_open(self) -> bool {
        self.open.get()
    }

    pub fn open_new(self) {
        self.editing_id.set(None);
        self.original_kind.set(None);
        self.original_base_url.set(String::new());
        self.preserve_legacy_kind.set(false);
        self.apply_preset(ProviderPreset::OpenRouter);
        self.api_key.set(String::new());
        self.error.set(None);
        self.open.set(true);
        self.reveal();
    }

    pub fn open_edit(self, existing: ConnectionProfile) {
        let detected = ProviderPreset::detect(&existing);
        let original_base_url = existing.normalized_base_url();
        self.editing_id.set(Some(existing.id));
        self.original_kind.set(Some(existing.kind));
        self.original_base_url.set(original_base_url);
        self.preserve_legacy_kind
            .set(existing.kind == ProviderKind::LocalOllama);
        self.preset.set(detected);
        self.kind.set(existing.kind.editable_cloud_kind());
        self.name.set(existing.name);
        self.base_url.set(existing.base_url);
        self.model.set(existing.model);
        self.api_key.set(String::new());
        self.error.set(None);
        self.open.set(true);
        self.reveal();
    }

    pub fn apply_preset(self, preset: ProviderPreset) {
        if should_clear_key_on_preset(
            self.preset.get_untracked(),
            &self.base_url.get_untracked(),
            self.preserve_legacy_kind.get_untracked(),
            preset,
        ) {
            self.api_key.set(String::new());
        }
        self.preserve_legacy_kind.set(false);
        self.preset.set(preset);
        self.kind.set(preset.default_kind());
        self.name.set(preset.default_name().to_owned());
        self.base_url.set(preset.default_base_url().to_owned());
        self.model.set(preset.default_model().to_owned());
        self.error.set(None);
    }

    pub fn close(self) {
        self.api_key.set(String::new());
        self.error.set(None);
        self.editing_id.set(None);
        self.original_kind.set(None);
        self.original_base_url.set(String::new());
        self.preserve_legacy_kind.set(false);
        self.open.set(false);
    }

    pub fn close_if_editing(self, id: &str) {
        if self.editing_id.get_untracked().as_deref() == Some(id) {
            self.close();
        }
    }

    fn reveal(self) {
        self.area.reveal(
            RevealOptions::default()
                .vertical(ScrollAlignment::End)
                .animated(false),
        );
    }

    fn submit(self) {
        let id = self
            .editing_id
            .get_untracked()
            .unwrap_or_else(mac::new_uuid);
        let profile = ConnectionProfile {
            id,
            name: self.name.get_untracked().trim().to_owned(),
            kind: saved_kind(
                self.preserve_legacy_kind.get_untracked(),
                self.kind.get_untracked(),
            ),
            base_url: self.base_url.get_untracked().trim().to_owned(),
            model: self.model.get_untracked().trim().to_owned(),
        };
        if let Some(err) = validation_error_text(&profile) {
            self.error.set(Some(err));
            return;
        }
        if let Err(err) = profile.validate() {
            let msg = err.to_string();
            self.error.set(Some(UiText::new(move |_| msg.clone())));
            return;
        }
        let secret = self.api_key.get_untracked().trim().to_owned();
        let changed = destination_changed(
            self.original_kind.get_untracked(),
            &self.original_base_url.get_untracked(),
            &profile,
        );
        if needs_replacement_key(
            changed,
            secret.is_empty(),
            mac::keychain::get(&profile.id).is_some(),
        ) {
            self.error.set(Some(UiText::new(|s| {
                s.pick(
                    "更换服务商或接口地址后，请重新输入 API Key。",
                    "Enter a replacement API key after changing the provider or endpoint.",
                )
                .into()
            })));
            return;
        }
        if !secret.is_empty() && !mac::keychain::set(&profile.id, &secret) {
            self.error.set(Some(UiText::new(|s| {
                s.pick(
                    "无法写入 macOS 钥匙串，未保存该连接。",
                    "Cannot save API key to macOS Keychain. Connection not saved.",
                )
                .into()
            })));
            return;
        }
        self.close();
        send(Message::ConnectionSaved(profile));
    }

    pub fn render(
        self,
        s: Strings,
        pal: Palette,
        connections_sig: Signal<ConnectionsStore>,
        consent_sig: Signal<PrivacyConsent>,
    ) -> impl IntoElement {
        when(
            move || self.open.get(),
            move || self.editor_card(s, pal, connections_sig, consent_sig),
        )
    }

    fn editor_card(
        self,
        s: Strings,
        pal: Palette,
        connections_sig: Signal<ConnectionsStore>,
        consent_sig: Signal<PrivacyConsent>,
    ) -> impl IntoElement {
        let is_zh = s.is_zh();
        let heading = move || {
            if self.editing_id.get().is_some() {
                s.pick("编辑文字服务连接", "Edit Text Service Connection")
            } else {
                s.pick("添加文字服务连接", "Add Text Service Connection")
            }
        };
        let security_note = s.pick(
            "API 密钥仅保存在本机钥匙串中。保存连接不会授权发送听写文字。",
            "API keys are stored exclusively in macOS Keychain. Saving a connection doesn't authorize sharing transcripts.",
        );

        let mut preset_bar = view().flex_row().flex_wrap().items_center().gap(px(6.));
        for preset in ProviderPreset::ALL {
            let selected = move || self.preset.get() == preset;
            preset_bar = preset_bar.child(chip(pal, preset.label(is_zh), selected, move || {
                self.apply_preset(preset)
            }));
        }

        let protocol_label = s.pick("服务商协议", "Protocol");
        let protocol_picker = picker(
            pal,
            protocol_label,
            move || self.kind.get().display_name(is_zh),
            move || Some(kind_id(self.kind.get()).into()),
            move |id| {
                let next = parse_kind(id);
                if self.kind.get_untracked() != next || self.preserve_legacy_kind.get_untracked() {
                    self.api_key.set(String::new());
                    self.preserve_legacy_kind.set(false);
                }
                self.kind.set(next);
                self.error.set(None);
            },
        )
        .items(
            ProviderKind::CLOUD_KINDS
                .map(|k| SelectItem::new(kind_id(k), k.display_name(is_zh)))
                .to_vec(),
        );

        let name_label = s.pick("名称", "Name");
        let name_field = text_field(
            pal,
            s.pick("连接名称", "Connection name"),
            move || self.name.get(),
            move || s.pick("例如 OpenRouter", "e.g. OpenRouter").to_owned(),
            false,
            false,
            move |val| {
                self.name.set(val);
                self.error.set(None);
            },
        );

        let url_field = text_field(
            pal,
            "Base URL",
            move || self.base_url.get(),
            move || "https://openrouter.ai/api/v1".to_owned(),
            false,
            false,
            move |val| {
                self.base_url.set(val);
                self.error.set(None);
            },
        );

        let model_label = s.pick("模型 ID", "Model ID");
        let model_field = text_field(
            pal,
            model_label,
            move || self.model.get(),
            move || {
                s.pick(
                    "例如 google/gemini-3.8-flash，可自由填写任意模型 ID",
                    "e.g. google/gemini-3.8-flash (or any custom model ID)",
                )
                .to_owned()
            },
            false,
            false,
            move |val| {
                self.model.set(val);
                self.error.set(None);
            },
        );

        let recommended_models = dynamic(move || {
            let preset = self.preset.get();
            let models = preset.recommended_models();
            if models.is_empty() {
                return None;
            }
            let mut chips = view().flex_row().flex_wrap().items_center().gap(px(6.));
            for &model_id in models {
                let selected = move || self.model.get().trim() == model_id;
                chips = chips.child(chip(pal, model_id, selected, move || {
                    self.model.set(model_id.to_owned());
                    self.error.set(None);
                }));
            }
            Some(
                view()
                    .gap(px(6.))
                    .pt(px(2.))
                    .child(note(
                        pal,
                        s.pick(
                            "一键推荐低延迟模型（也支持上方自由输入任意模型 ID）",
                            "Recommended low-latency models (or type any model ID above)",
                        ),
                    ))
                    .child(chips),
            )
        });

        let key_field = text_field(
            pal,
            "API Key",
            move || self.api_key.get(),
            move || {
                if self.editing_id.get().is_some() {
                    let draft = ConnectionProfile {
                        id: String::new(),
                        name: String::new(),
                        kind: saved_kind(self.preserve_legacy_kind.get(), self.kind.get()),
                        base_url: self.base_url.get(),
                        model: String::new(),
                    };
                    if destination_changed(
                        self.original_kind.get(),
                        &self.original_base_url.get(),
                        &draft,
                    ) {
                        s.pick(
                            "更换目标后请重新输入 API Key",
                            "Enter a replacement API key for the new destination",
                        )
                        .to_owned()
                    } else {
                        s.pick(
                            "留空保持钥匙串中已有 Key",
                            "Leave blank to keep Keychain key",
                        )
                        .to_owned()
                    }
                } else {
                    self.preset
                        .get()
                        .api_key_placeholder(self.kind.get(), is_zh)
                        .to_owned()
                }
            },
            true,
            true,
            move |val| {
                self.api_key.set(val);
                self.error.set(None);
            },
        );

        panel(pal)
            .element_ref(&self.area)
            .border_1()
            .border_color(rgb(pal.border_card))
            .py(px(11.))
            .gap(px(8.))
            .child(
                view()
                    .gap(px(2.))
                    .child(
                        text(heading)
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal.text_primary)),
                    )
                    .child(note(pal, security_note)),
            )
            .child(
                view()
                    .gap(px(4.))
                    .child(note(
                        pal,
                        s.pick("服务商预设（首选 OpenRouter）", "Provider preset"),
                    ))
                    .child(preset_bar),
            )
            .child(divider(pal))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_end()
                    .gap_2()
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(180.))
                            .child(field_group(pal, name_label, name_field)),
                    )
                    .child(field_group(pal, protocol_label, protocol_picker)),
            )
            .child(field_group(pal, "Base URL", url_field))
            .child(
                view()
                    .gap(px(4.))
                    .child(field_group(pal, model_label, model_field))
                    .child(recommended_models),
            )
            .child(field_group(pal, "API Key", key_field))
            .child(dynamic(move || {
                let editing_id = self.editing_id.get()?;
                let conns = connections_sig.get();
                let active = conns.active()?;
                if active.id != editing_id || !active.requires_cloud_consent() {
                    return None;
                }
                let count = consent_sig.get().authorized_count(active);
                if count == 0 {
                    return None;
                }
                let draft = ConnectionProfile {
                    id: editing_id,
                    name: self.name.get(),
                    kind: saved_kind(self.preserve_legacy_kind.get(), self.kind.get()),
                    base_url: self.base_url.get(),
                    model: self.model.get(),
                };
                if draft.destination_fingerprint() == active.destination_fingerprint() {
                    return None;
                }
                let warning = if is_zh {
                    format!("更换服务、地址或模型后，将自动撤销 {count} 项云端授权。")
                } else if count == 1 {
                    "Changing destinations will revoke cloud access for 1 feature.".into()
                } else {
                    format!("Changing destinations will revoke cloud access for {count} features.")
                };
                Some(note(pal, warning).text_color(rgb(pal.status_recovery)))
            }))
            .child(dynamic(move || {
                let err = self.error.get()?;
                Some(
                    note(pal, err.render(s).to_owned())
                        .accessibility_live_region(|| nsh_core::LiveRegion::Polite)
                        .text_color(rgb(pal.status_error)),
                )
            }))
            .child(
                actions()
                    .justify_end()
                    .pt(px(2.))
                    .child(action(
                        pal,
                        Secondary,
                        s.pick("取消", "Cancel"),
                        move || self.close(),
                    ))
                    .child(action(pal, Primary, s.pick("保存", "Save"), move || {
                        self.submit()
                    })),
            )
    }
}

fn field_group(pal: Palette, title: &'static str, control: impl IntoElement) -> View {
    view()
        .gap(px(3.))
        .child(sub_label(pal, title))
        .child(control)
}

#[allow(clippy::too_many_arguments)]
fn text_field(
    pal: Palette,
    ax_label: &'static str,
    val: impl Fn() -> String + 'static,
    placeholder: impl Fn() -> String + 'static,
    masked: bool,
    auto_focus: bool,
    on_change: impl Fn(String) + 'static,
) -> impl IntoElement {
    input()
        .label(ax_label)
        .value(val)
        .placeholder(placeholder)
        .placeholder_color(rgb(pal.text_secondary))
        .masked(masked)
        .auto_focus(auto_focus)
        .auto_correct(false)
        .spell_check(false)
        .on_change(move |text: &str| on_change(text.to_owned()))
        .w_full()
        .h(px(28.))
        .px(px(9.))
        .rounded(px(7.))
        .border_1()
        .border_color(rgb(pal.border_card))
        .bg(rgb(pal.surface_card_elevated))
        .text_size(px(13.))
        .text_color(rgb(pal.text_primary))
        .focus(|st| st.border_color(rgb(pal.accent_primary)))
}

fn chip(
    pal: Palette,
    caption: &'static str,
    selected: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(press)
        .selected(selected)
        .accessibility_label(caption)
        .h(px(26.))
        .px(px(9.))
        .justify_center()
        .items_center()
        .rounded_full()
        .border_1()
        .border_color(move || {
            rgb(if selected() {
                pal.accent_primary
            } else {
                pal.border_card
            })
        })
        .bg(move || {
            rgb(if selected() {
                pal.accent_tonal
            } else {
                pal.surface_card_elevated
            })
        })
        .hover(|st| st.opacity(0.85))
        .active(|st| st.opacity(0.7))
        .focus_visible(|st| st.border_color(rgb(pal.accent_primary)))
        .child(text(caption).text_size(px(12.)).text_color(move || {
            rgb(if selected() {
                pal.accent_on_tonal
            } else {
                pal.text_primary
            })
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimein_core::i18n::Locale;

    #[test]
    fn validation_rejects_blank_or_malformed_fields_with_bilingual_messages() {
        let base = ConnectionProfile {
            id: "1".into(),
            name: "OpenRouter".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: "https://openrouter.ai/api/v1".into(),
            model: "google/gemini-3.8-flash".into(),
        };
        assert!(validation_error_text(&base).is_none());

        let blank_name = ConnectionProfile {
            name: "   ".into(),
            ..base.clone()
        };
        let err = validation_error_text(&blank_name).unwrap();
        assert!(!err.render(Strings::new(Locale::ZhHans)).is_empty());
        assert!(!err.render(Strings::new(Locale::En)).is_empty());

        let bad_url = ConnectionProfile {
            base_url: "ftp://openrouter.ai/api/v1".into(),
            ..base.clone()
        };
        assert!(validation_error_text(&bad_url).is_some());

        let blank_model = ConnectionProfile {
            model: "".into(),
            ..base
        };
        assert!(validation_error_text(&blank_model).is_some());
    }

    #[test]
    fn protocol_picker_maps_legacy_ollama_to_openai_compatible() {
        assert_eq!(kind_id(ProviderKind::OpenAiCompatible), "openai_compatible");
        assert_eq!(kind_id(ProviderKind::Anthropic), "anthropic");
        assert_eq!(kind_id(ProviderKind::LocalOllama), "openai_compatible");
        assert_eq!(parse_kind("anthropic"), ProviderKind::Anthropic);
        assert_eq!(
            parse_kind("openai_compatible"),
            ProviderKind::OpenAiCompatible
        );
    }

    #[test]
    fn unchanged_legacy_ollama_save_keeps_local_ollama_kind() {
        assert_eq!(
            saved_kind(true, ProviderKind::LocalOllama.editable_cloud_kind()),
            ProviderKind::LocalOllama
        );
        assert_eq!(
            saved_kind(false, ProviderKind::OpenAiCompatible),
            ProviderKind::OpenAiCompatible
        );
        assert_eq!(
            saved_kind(false, ProviderKind::Anthropic),
            ProviderKind::Anthropic
        );
    }

    #[test]
    fn switching_presets_clears_transient_api_key() {
        assert!(should_clear_key_on_preset(
            ProviderPreset::OpenRouter,
            "https://openrouter.ai/api/v1",
            false,
            ProviderPreset::OpenAi
        ));
        assert!(should_clear_key_on_preset(
            ProviderPreset::OpenRouter,
            "https://proxy.example.com/v1",
            false,
            ProviderPreset::OpenRouter
        ));
        assert!(should_clear_key_on_preset(
            ProviderPreset::CustomOpenAiCompatible,
            "http://127.0.0.1:11434/v1",
            true,
            ProviderPreset::CustomOpenAiCompatible
        ));
        assert!(!should_clear_key_on_preset(
            ProviderPreset::OpenRouter,
            "https://openrouter.ai/api/v1/",
            false,
            ProviderPreset::OpenRouter
        ));
    }

    #[test]
    fn destination_change_requires_a_replacement_key_when_one_is_saved() {
        let next = ConnectionProfile {
            id: "1".into(),
            name: "OpenAI".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-4.1-mini".into(),
        };
        assert!(!destination_changed(
            Some(ProviderKind::OpenAiCompatible),
            "https://api.openai.com/v1/",
            &next
        ));
        assert!(destination_changed(
            Some(ProviderKind::OpenAiCompatible),
            "https://openrouter.ai/api/v1",
            &next
        ));
        assert!(destination_changed(
            Some(ProviderKind::Anthropic),
            "https://api.openai.com/v1",
            &next
        ));
        assert!(needs_replacement_key(true, true, true));
        assert!(!needs_replacement_key(true, false, true));
        assert!(!needs_replacement_key(false, true, true));
        assert!(!needs_replacement_key(true, true, false));
    }
}
