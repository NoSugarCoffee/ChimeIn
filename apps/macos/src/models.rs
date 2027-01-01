//! The catalog is independent of installation state. Disk and engine work lives
//! outside the reactive view, which reads only snapshots from the event loop.
use crate::{dictation, settings::*};
use crate::{send, Availability, Message, NavTab, Palette, Strings};
use chimein_core::registry::{ModelDescriptor, V1_CATALOG};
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

    fn fraction(self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.done as f64 / self.total as f64).clamp(0.0, 1.0) as f32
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

// Measurements apply strictly to the pinned Q8_0 weights recorded on each descriptor.
fn comparison(model: &ModelDescriptor, s: Strings) -> &'static str {
    if !model.benchmark_matches_revision() {
        return s.pick("识别质量未评测", "Recognition quality untested");
    }
    s.pick(model.benchmark.detail_zh, model.benchmark.detail_en)
}

fn partition_catalog(
    available: &HashMap<String, Availability>,
) -> (Vec<&'static ModelDescriptor>, Vec<&'static ModelDescriptor>) {
    let mut installed = Vec::new();
    let mut downloadable = Vec::new();
    for model in V1_CATALOG {
        if available.get(model.id).is_some_and(|a| a.installed()) {
            installed.push(model);
        } else {
            downloadable.push(model);
        }
    }
    (installed, downloadable)
}

fn level_bars(pal: Palette, filled: u8) -> View {
    let mut bars = view().flex_row().items_center().gap(px(2.));
    for i in 0..4 {
        let color = if i < filled {
            pal.text_secondary
        } else {
            pal.border_card
        };
        bars = bars.child(view().w(px(7.)).h(px(4.)).rounded_full().bg(rgb(color)));
    }
    bars
}

fn metrics_strip(model: &'static ModelDescriptor, s: Strings, pal: Palette) -> View {
    let mut strip = view().flex_row().flex_wrap().items_center().gap_3();
    if model.benchmark_matches_revision() {
        strip = strip
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(5.))
                    .child(note(pal, s.pick("质量", "Quality")))
                    .child(level_bars(pal, model.benchmark.quality_tier))
                    .child(note(
                        pal,
                        s.pick(
                            model.benchmark.quality_note_zh,
                            model.benchmark.quality_note_en,
                        ),
                    )),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(5.))
                    .child(note(pal, s.pick("速度", "Speed")))
                    .child(level_bars(pal, model.benchmark.speed_tier))
                    .child(note(pal, format!("{} ms", model.benchmark.median_latency_ms))),
            );
    }
    strip.child(note(
        pal,
        format!("{} {}", s.pick("大小", "Size"), model.formatted_size()),
    ))
}

fn progress_bar(
    pal: Palette,
    transfer: impl Fn() -> Option<Transfer> + Copy + 'static,
) -> impl IntoElement {
    const WIDTH: f32 = 160.0;
    when(
        move || transfer().is_some(),
        move || {
            view()
                .w(px(WIDTH))
                .h(px(3.))
                .rounded_full()
                .bg(rgb(pal.border_card))
                .child(
                    view()
                        .h(px(3.))
                        .rounded_full()
                        .bg(rgb(pal.accent_primary))
                        .w(move || {
                            let ratio = transfer().map_or(0.0, Transfer::fraction);
                            px((WIDTH * ratio).max(if ratio > 0.0 { 4.0 } else { 0.0 }))
                        }),
                )
        },
    )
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
        let methodology = s.pick(
            "只需一个模型即可使用。以上质量与速度为本机 Apple Silicon（Metal，Q8_0）实测：中英模型测 20 句真人混说 + 6 句技术句，Parakeet 测 12 句纯英文，中位等待受系统负载影响仅供参考。",
            "One model is enough. Quality and speed are measured locally on Apple Silicon (Metal, Q8_0): 20 mixed Chinese–English and 6 technical sentences for multilingual models, and 12 English sentences for Parakeet. Median wait varies with system load.",
        );
        let sections = dynamic(move || {
            let (installed, downloadable) = self.availability.with(partition_catalog);

            let mut installed_panel = panel(pal);
            if installed.is_empty() {
                installed_panel = installed_panel.child(row(
                    note(
                        pal,
                        s.pick(
                            "还没有已下载的模型。请从下方选择一个下载。",
                            "No speech models on this Mac yet. Download one below to start.",
                        ),
                    ),
                    view(),
                ));
            } else {
                for (index, model) in installed.iter().enumerate() {
                    if index > 0 {
                        installed_panel = installed_panel.child(divider(pal));
                    }
                    installed_panel = installed_panel.child(self.installed_row(model, s, pal));
                }
            }

            let mut container = view().gap_4().child(group(
                pal,
                s.pick("已在这台电脑上", "On this Mac"),
                installed_panel,
            ));

            if !downloadable.is_empty() {
                let mut available_panel = panel(pal);
                for (index, model) in downloadable.iter().enumerate() {
                    if index > 0 {
                        available_panel = available_panel.child(divider(pal));
                    }
                    available_panel = available_panel.child(self.available_row(model, s, pal));
                }
                container = container.child(group(
                    pal,
                    s.pick("可下载", "Available to download"),
                    available_panel,
                ));
            }

            container
        });

        scroll().flex_1().child(
            page(pal, s.models_tab(), status)
                .child(sections)
                .child(note(pal, methodology)),
        )
    }

    fn model_summary(self, model: &'static ModelDescriptor, s: Strings, pal: Palette) -> View {
        let preview = if model.streaming {
            s.pick("支持实时预览", "Live Preview available")
        } else {
            s.pick("不支持实时预览", "No Live Preview")
        };
        let title = s.pick(model.display_name_zh, model.display_name_en);
        let tagline = s.pick(model.tagline_zh, model.tagline_en);
        let details = format!("{} · {} · {preview}", comparison(model, s), model.license);

        view()
            .gap_1()
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(row_title(pal, title))
                    .child(note(pal, tagline)),
            )
            .child(metrics_strip(model, s, pal))
            .child(note(pal, details))
    }

    fn installed_row(
        self,
        model: &'static ModelDescriptor,
        s: Strings,
        pal: Palette,
    ) -> impl IntoElement {
        let id = model.id;
        let availability = move || {
            self.availability
                .with(|m| m.get(id).copied().unwrap_or_default())
        };
        let in_use = move || self.ready.get() && self.selected.get() == id;
        let transfer = move || self.transfer.get().filter(|t| t.id == id);
        let failure = move || self.failures.with(|m| m.get(id).copied());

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

        let activation = view()
            .child(when(in_use, move || current(pal, s)))
            .child(when(
                move || !in_use(),
                move || {
                    action(
                        pal,
                        Secondary,
                        move || {
                            if matches!(failure(), Some(Failure::Load | Failure::Save)) {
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
            ));

        let file_controls = actions()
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
                        } else {
                            s.pick("重新下载", "Redownload")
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

        view()
            .py_1()
            .child(row(self.model_summary(model, s, pal), activation))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pb_2()
                    .child(
                        view()
                            .flex_1()
                            .gap_1()
                            .child(note(pal, status).text_color(move || {
                                rgb(
                                    if failure().is_some() || availability() == Availability::Corrupt
                                    {
                                        pal.status_error
                                    } else {
                                        pal.text_secondary
                                    },
                                )
                            }))
                            .child(progress_bar(pal, transfer)),
                    )
                    .child(file_controls),
            )
    }

    fn available_row(
        self,
        model: &'static ModelDescriptor,
        s: Strings,
        pal: Palette,
    ) -> impl IntoElement {
        let id = model.id;
        let availability = move || {
            self.availability
                .with(|m| m.get(id).copied().unwrap_or_default())
        };
        let transfer = move || self.transfer.get().filter(|t| t.id == id);
        let failure = move || self.failures.with(|m| m.get(id).copied());

        let has_notice =
            move || transfer().is_some() || failure().is_some() || availability() == Availability::Corrupt;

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

        let download_control = action(
            pal,
            Secondary,
            move || {
                if transfer().is_some() {
                    s.pick("取消下载", "Cancel")
                } else if failure() == Some(Failure::Download) {
                    s.pick("重试下载", "Retry Download")
                } else if availability() == Availability::Corrupt {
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
        });

        let left = self.model_summary(model, s, pal).child(when(
            has_notice,
            move || {
                view()
                    .gap_1()
                    .pt_1()
                    .child(note(pal, status).text_color(move || {
                        rgb(
                            if failure().is_some() || availability() == Availability::Corrupt {
                                pal.status_error
                            } else {
                                pal.text_secondary
                            },
                        )
                    }))
                    .child(progress_bar(pal, transfer))
            },
        ));

        view().py_1().child(row(left, download_control))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimein_core::{
        i18n::Locale,
        registry::{
            NEMOTRON_MODEL_ID, PARAKEET_EN_MODEL_ID, QWEN_1_7B_MODEL_ID, QWEN_MODEL_ID,
            SENSEVOICE_SMALL_MODEL_ID,
        },
    };

    #[test]
    fn picker_only_lists_installed_models_then_the_catalog() {
        let s = Strings::new(Locale::En);
        let mut available = HashMap::from([
            (QWEN_MODEL_ID.to_owned(), Availability::Missing),
            (QWEN_1_7B_MODEL_ID.to_owned(), Availability::Missing),
            (SENSEVOICE_SMALL_MODEL_ID.to_owned(), Availability::Missing),
            (PARAKEET_EN_MODEL_ID.to_owned(), Availability::Missing),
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
        available.insert(PARAKEET_EN_MODEL_ID.into(), Availability::Managed);
        available.insert(NEMOTRON_MODEL_ID.into(), Availability::Managed);
        assert_eq!(
            values(&available),
            [QWEN_MODEL_ID, PARAKEET_EN_MODEL_ID, NEMOTRON_MODEL_ID, BROWSE]
        );
    }

    #[test]
    fn partition_splits_installed_and_downloadable_models_cleanly() {
        let available = HashMap::from([
            (QWEN_MODEL_ID.to_owned(), Availability::Cached),
            (QWEN_1_7B_MODEL_ID.to_owned(), Availability::Missing),
            (SENSEVOICE_SMALL_MODEL_ID.to_owned(), Availability::Managed),
            (PARAKEET_EN_MODEL_ID.to_owned(), Availability::Corrupt),
            (NEMOTRON_MODEL_ID.to_owned(), Availability::Missing),
        ]);
        let (installed, downloadable) = partition_catalog(&available);
        let inst_ids: Vec<&str> = installed.iter().map(|m| m.id).collect();
        let dl_ids: Vec<&str> = downloadable.iter().map(|m| m.id).collect();
        assert_eq!(inst_ids, [QWEN_MODEL_ID, SENSEVOICE_SMALL_MODEL_ID]);
        assert_eq!(
            dl_ids,
            [QWEN_1_7B_MODEL_ID, PARAKEET_EN_MODEL_ID, NEMOTRON_MODEL_ID]
        );
    }

    #[test]
    fn results_are_scoped_to_tested_revisions() {
        for locale in [Locale::En, Locale::ZhHans] {
            let s = Strings::new(locale);
            for (id, needle) in [
                (QWEN_MODEL_ID, "33/39"),
                (QWEN_1_7B_MODEL_ID, "14/14"),
                (SENSEVOICE_SMALL_MODEL_ID, "21/39"),
                (PARAKEET_EN_MODEL_ID, "19/20"),
                (NEMOTRON_MODEL_ID, "14/39"),
            ] {
                let mut model = V1_CATALOG.iter().find(|m| m.id == id).unwrap().clone();
                let label = comparison(&model, s);
                assert!(label.contains(needle), "{id}: {label}");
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
