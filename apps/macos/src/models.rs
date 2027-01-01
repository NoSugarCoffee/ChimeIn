//! The catalog is independent of installation state. Disk and engine work lives
//! outside the reactive view, which reads only snapshots from the event loop.
use crate::{send, Availability, Message, NavTab, Palette, Strings};
use chimein_core::registry::{ModelDescriptor, NEMOTRON_MODEL_ID, QWEN_MODEL_ID, V1_CATALOG};
use nsh_base::button;
use nsh_core::prelude::*;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Download,
    Load,
    Save,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Transfer {
    pub id: &'static str,
    pub done: u64,
    total: u64,
    pub cancelling: bool,
}

impl Transfer {
    pub fn new(model: &ModelDescriptor) -> Self {
        Self {
            id: model.id,
            done: 0,
            total: model.bytes,
            cancelling: false,
        }
    }

    fn label(self, s: Strings) -> String {
        if self.cancelling {
            return s.pick("正在取消…", "Cancelling…").into();
        }
        if self.done == self.total {
            return s.pick("正在校验 SHA-256…", "Verifying SHA-256…").into();
        }
        format!(
            "{} {}% · {:.1} / {:.1} MB",
            s.pick("下载中", "Downloading"),
            self.done * 100 / self.total,
            self.done as f64 / 1e6,
            self.total as f64 / 1e6
        )
    }
}

// docs/feature-map.md#r3. The comparison applies only to these pinned Q8_0 weights.
fn comparison(model: &ModelDescriptor, s: Strings) -> String {
    let retained = match (model.id, model.revision) {
        (QWEN_MODEL_ID, "e4e16599b900eb0cb36e524514756bb92eb092b7") => 33,
        (NEMOTRON_MODEL_ID, "6d44e540bc31b0de1dbe174a3cea87f53a7f22fb") => 14,
        _ => {
            return s
                .pick("识别质量未评测", "Recognition quality untested")
                .into()
        }
    };
    if s.is_zh() {
        format!("中文 + 英文 · 测试中保留了 39 个英文词中的 {retained} 个")
    } else {
        format!("Chinese + English · Kept {retained} of 39 English words")
    }
}

pub fn browse(s: Strings, pal: Palette) -> impl IntoElement {
    button()
        .on_press(|| send(Message::SelectTab(NavTab::Models)))
        .rounded_lg()
        .focus_visible(|st| st.border_1().border_color(rgb(pal.accent_primary)))
        .child(
            text(s.pick(
                "比较和下载更多语音模型 →",
                "Compare & Download More Models →",
            ))
            .text_size(px(13.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(pal.accent_primary)),
        )
}

#[derive(Clone, Copy)]
pub struct Panel {
    pub availability: Signal<HashMap<String, Availability>>,
    pub selected: Signal<String>,
    pub ready: Signal<bool>,
    pub loading: Signal<bool>,
    pub active: Signal<bool>,
    pub transfer: Signal<Option<Transfer>>,
    pub failures: Signal<HashMap<String, Failure>>,
}

impl Panel {
    pub fn render(self, s: Strings, pal: Palette, header: impl IntoElement) -> impl IntoElement {
        let mut list = view().gap_3().child(header)
            .child(text(s.pick("本机语音模型", "On-device speech models"))
                .text_size(px(19.0)).font_weight(FontWeight::BOLD).text_color(rgb(pal.text_primary)))
            .child(text(s.pick(
                "只需一个模型。以下结果来自两位说话人的 20 句中英混合语音。",
                "One model is enough. Results below are from 20 mixed Chinese–English sentences by two speakers.",
            )).text_size(px(13.0)).text_color(rgb(pal.text_secondary)));
        for model in V1_CATALOG {
            list = list.child(self.row(model, s, pal));
        }
        scroll().flex_1().child(list)
    }

    fn row(self, model: &'static ModelDescriptor, s: Strings, pal: Palette) -> impl IntoElement {
        let id = model.id;
        let availability = move || {
            self.availability
                .with(|m| m.get(id).copied().unwrap_or_default())
        };
        let in_use = move || self.ready.get() && self.selected.get() == id;
        let transfer = move || self.transfer.get().filter(|t| t.id == id);
        let failure = move || self.failures.with(|m| m.get(id).copied());
        let preview = if model.streaming {
            s.pick("支持实时预览", "Live Preview available")
        } else {
            s.pick("不支持实时预览", "No Live Preview")
        };
        let title = s.pick(model.display_name_zh, model.display_name_en);
        let summary = s.pick(model.summary_zh, model.summary_en);
        let details = format!("{} MB · {} · {preview}", model.decimal_mb(), model.license);
        let status = move || {
            if let Some(progress) = transfer() {
                return progress.label(s);
            }
            match failure() {
                Some(Failure::Download) => s.pick("下载失败", "Download failed"),
                Some(Failure::Load) => s.pick("载入失败", "Load failed"),
                Some(Failure::Save) => s.pick("无法保存选择", "Could not save selection"),
                None => availability().label(s),
            }
            .to_owned()
        };
        let actions = view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(when(
                move || availability().installed() || in_use(),
                move || {
                    button()
                        .on_press(move || send(Message::SwitchModel(id.into())))
                        .disabled(move || {
                            self.active.get()
                                || in_use()
                                || self.loading.get()
                                || transfer().is_some()
                        })
                        .px_3()
                        .py_1()
                        .rounded_full()
                        .bg(move || {
                            rgb(if in_use() {
                                pal.accent_tonal
                            } else {
                                pal.accent_primary
                            })
                        })
                        .focus_visible(|st| st.border_1().border_color(rgb(pal.text_primary)))
                        .child(
                            text(move || {
                                if in_use() {
                                    s.pick("当前使用", "Active")
                                } else if matches!(failure(), Some(Failure::Load | Failure::Save)) {
                                    s.pick("重试载入", "Retry Load")
                                } else {
                                    s.pick("切换使用", "Use Model")
                                }
                            })
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || {
                                rgb(if in_use() {
                                    pal.accent_on_tonal
                                } else {
                                    pal.accent_on_primary
                                })
                            }),
                        )
                },
            ))
            .child(
                button()
                    .on_press(move || {
                        if self.transfer.get_untracked().is_some_and(|t| t.id == id) {
                            send(Message::CancelDownload);
                        } else {
                            send(Message::StartDownload(id.into()));
                        }
                    })
                    .disabled(move || {
                        self.transfer
                            .get()
                            .is_some_and(|t| t.id != id || t.cancelling)
                    })
                    .disabled_style(|st| st.opacity(0.5))
                    .px_3()
                    .py_1()
                    .rounded_full()
                    .bg(move || {
                        rgb(if availability().installed() || transfer().is_some() {
                            pal.surface_card_elevated
                        } else {
                            pal.accent_primary
                        })
                    })
                    .border_1()
                    .border_color(rgb(pal.border_card))
                    .focus_visible(|st| st.border_color(rgb(pal.text_primary)))
                    .child(
                        text(move || {
                            if transfer().is_some() {
                                s.pick("取消下载", "Cancel")
                            } else if failure() == Some(Failure::Download) {
                                s.pick("重试下载", "Retry Download")
                            } else if availability().installed()
                                || availability() == Availability::Corrupt
                            {
                                s.pick("重新下载", "Redownload")
                            } else {
                                s.pick("下载", "Download")
                            }
                        })
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            rgb(if availability().installed() || transfer().is_some() {
                                pal.text_primary
                            } else {
                                pal.accent_on_primary
                            })
                        }),
                    ),
            )
            .child(when(
                move || availability() == Availability::Managed,
                move || {
                    button()
                        .on_press(move || send(Message::DeleteManagedModel(id.into())))
                        .disabled(move || {
                            self.active.get() || self.loading.get() || transfer().is_some()
                        })
                        .px_2()
                        .py_1()
                        .rounded_full()
                        .focus_visible(|st| st.border_1().border_color(rgb(pal.accent_primary)))
                        .child(
                            text(s.pick("删除本地副本", "Remove"))
                                .text_size(px(12.5))
                                .text_color(rgb(pal.text_secondary)),
                        )
                },
            ));
        view()
            .rounded_2xl()
            .p_3()
            .gap_2()
            .bg(move || {
                rgb(if in_use() {
                    pal.surface_container_high
                } else {
                    pal.surface_card
                })
            })
            .border_1()
            .border_color(rgb(pal.border_card))
            .child(
                text(title)
                    .text_size(px(15.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(pal.text_primary)),
            )
            .child(
                text(details)
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(pal.accent_primary)),
            )
            .child(
                view()
                    .gap_1()
                    .child(
                        text(summary)
                            .text_size(px(13.0))
                            .text_color(rgb(pal.text_primary)),
                    )
                    .child(
                        text(comparison(model, s))
                            .text_size(px(12.5))
                            .text_color(rgb(pal.text_secondary)),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(
                        text(status)
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || {
                                rgb(
                                    if failure().is_some()
                                        || availability() == Availability::Corrupt
                                    {
                                        pal.status_error
                                    } else {
                                        pal.text_secondary
                                    },
                                )
                            }),
                    )
                    .child(actions),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimein_core::i18n::Locale;

    #[test]
    fn results_are_scoped_to_tested_revisions() {
        for locale in [Locale::En, Locale::ZhHans] {
            let s = Strings::new(locale);
            for (id, count) in [(QWEN_MODEL_ID, "33"), (NEMOTRON_MODEL_ID, "14")] {
                let mut model = V1_CATALOG.iter().find(|m| m.id == id).unwrap().clone();
                let label = comparison(&model, s);
                assert!(label.contains(count) && label.contains("39"));
                model.revision = "untested";
                assert!(comparison(&model, s).contains(s.pick("未评测", "untested")));
            }
        }
    }

    #[test]
    fn progress_never_claims_completion_before_verification() {
        let s = Strings::new(Locale::En);
        for model in V1_CATALOG {
            let mut transfer = Transfer::new(model);
            assert!(transfer.label(s).starts_with("Downloading 0%"));
            transfer.done = model.bytes - 1;
            assert!(transfer.label(s).starts_with("Downloading 99%"));
            transfer.done += 1;
            assert!(transfer.label(s).contains("SHA-256"));
            transfer.cancelling = true;
            assert!(transfer.label(s).starts_with("Cancelling"));
        }
    }
}
