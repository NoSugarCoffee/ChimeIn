//! The catalog is independent of installation state. Disk and engine work lives
//! outside the reactive view, which reads only snapshots from the event loop.
use crate::{dictation, settings::*};
use crate::{send, Availability, Message, NavTab, Palette, Strings};
use chimein_core::registry::{ModelDescriptor, NEMOTRON_MODEL_ID, QWEN_MODEL_ID, V1_CATALOG};
use nsh_base::SelectItem;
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
        format!("中英混合 · 测试中保留了 39 个英文词中的 {retained} 个")
    } else {
        format!("Chinese and English · Kept {retained} of 39 English words")
    }
}

const BROWSE: &str = "browse";

fn options(s: Strings, available: &HashMap<String, Availability>) -> Vec<SelectItem> {
    V1_CATALOG
        .iter()
        .filter(|m| available.get(m.id).is_some_and(|a| a.installed()))
        .map(|m| SelectItem::new(m.id, dictation::model_name(m.id)))
        .chain([SelectItem::new(
            BROWSE,
            s.pick("比较和下载模型…", "Compare and Download Models…"),
        )])
        .collect()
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
    pub fn picker(self, s: Strings, p: Palette, status: Signal<crate::UiText>) -> impl IntoElement {
        let title = s.pick("识别模型", "Speech model");
        let selected = move || {
            self.ready
                .get()
                .then(|| SharedString::from(self.selected.get()))
        };
        let caption = move || {
            selected()
                .map(|id| SharedString::from(dictation::model_name(&id).to_owned()))
                .unwrap_or_else(|| s.pick("选择模型…", "Choose Model…").into())
        };
        row(
            view().gap_1().child(label(p, title)).child(when(
                move || self.ready.get() && !self.active.get(),
                move || {
                    note(p, move || status.get().render(s).to_owned())
                        .accessibility_live_region(|| nsh_core::LiveRegion::Polite)
                },
            )),
            picker(p, title, caption, selected, move |id| {
                if id == BROWSE {
                    send(Message::SelectTab(NavTab::Models))
                } else {
                    send(Message::SwitchModel(id.to_owned()))
                }
            })
            .items(move || self.availability.with(|a| options(s, a)))
            .disabled(move || self.active.get() || self.loading.get()),
        )
    }

    pub fn render(self, s: Strings, pal: Palette, status: impl IntoElement) -> impl IntoElement {
        let mut list = page(pal, s.models_tab(), status);
        for model in V1_CATALOG {
            list = list.child(self.row(model, s, pal));
        }
        let sample = s.pick(
            "只需一个模型。测试使用两位说话人的 20 句中英混合语音。",
            "One model is enough. We tested 20 mixed Chinese–English sentences from two speakers.",
        );
        scroll().flex_1().child(list.child(note(pal, sample)))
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
        let controls = actions()
            .child(when(
                move || availability() == Availability::Managed,
                move || {
                    action(
                        pal,
                        Danger,
                        s.pick("删除本地副本", "Remove"),
                        move || send(Message::DeleteManagedModel(id.into())),
                    )
                    .disabled(move || {
                        self.active.get() || self.loading.get() || transfer().is_some()
                    })
                },
            ))
            .child(
                action(
                    pal,
                    Secondary,
                    move || {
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
                    },
                    move || {
                        if self.transfer.get_untracked().is_some_and(|t| t.id == id) {
                            send(Message::CancelDownload)
                        } else {
                            send(Message::StartDownload(id.into()))
                        }
                    },
                )
                .disabled(move || {
                    self.transfer
                        .get()
                        .is_some_and(|t| t.id != id || t.cancelling)
                }),
            );
        group(
            pal,
            title,
            panel(pal)
                .child(row(
                    detail(pal, summary, details),
                    view()
                        .child(when(in_use, move || current(pal, s)))
                        .child(when(
                            move || availability().installed() && !in_use(),
                            move || {
                                action(
                                    pal,
                                    Secondary,
                                    move || {
                                        if matches!(failure(), Some(Failure::Load | Failure::Save))
                                        {
                                            s.pick("重试载入", "Retry Load")
                                        } else {
                                            s.pick("切换使用", "Use Model")
                                        }
                                    },
                                    move || send(Message::SwitchModel(id.into())),
                                )
                                .disabled(move || {
                                    self.active.get() || self.loading.get() || transfer().is_some()
                                })
                            },
                        )),
                ))
                .child(divider(pal))
                .child(row(value(pal, comparison(model, s)), view()))
                .child(divider(pal))
                .child(row(
                    value(pal, status).text_color(move || {
                        rgb(
                            if failure().is_some() || availability() == Availability::Corrupt {
                                pal.status_error
                            } else {
                                pal.text_secondary
                            },
                        )
                    }),
                    controls,
                )),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimein_core::i18n::Locale;

    #[test]
    fn picker_only_lists_installed_models_then_the_catalog() {
        let s = Strings::new(Locale::En);
        let mut available = HashMap::from([
            (QWEN_MODEL_ID.to_owned(), Availability::Missing),
            (NEMOTRON_MODEL_ID.to_owned(), Availability::Corrupt),
        ]);
        let values = |a: &HashMap<String, Availability>| {
            options(s, a)
                .into_iter()
                .map(|item| item.value.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(values(&available), [BROWSE]);
        available.insert(QWEN_MODEL_ID.into(), Availability::Cached);
        assert_eq!(values(&available), [QWEN_MODEL_ID, BROWSE]);
        available.insert(NEMOTRON_MODEL_ID.into(), Availability::Managed);
        assert_eq!(
            values(&available),
            [QWEN_MODEL_ID, NEMOTRON_MODEL_ID, BROWSE]
        );
    }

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
