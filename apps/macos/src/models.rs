//! The catalog is independent of installation state. Disk and engine work lives
//! outside the reactive view, which reads only snapshots from the event loop.
use crate::{dictation, settings::*};
use crate::{send, Availability, Message, NavTab, Palette, Strings};
use chimein_core::registry::{
    format_disk_bytes, preferred_fallback_model, LanguageScope, ModelDescriptor, V1_CATALOG,
};
use nsh_base::SelectItem;
use nsh_core::prelude::*;
use std::collections::HashMap;

const BAR_WIDTH: f32 = 80.0;
const BAR_HEIGHT: f32 = 7.0;
const ICON_QUALITY: &str = "M7 1.5a5.5 5.5 0 1 1 0 11 5.5 5.5 0 0 1 0-11 M4.6 7.2l1.6 1.6 3.2-3.3";
const ICON_SPEED: &str = "M8 1.5L3.2 7.5h3.5L6 12.5l4.8-6H7.3z";
const ICON_SIZE: &str =
    "M2 4.5h10a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1H2a1 1 0 0 1-1-1v-3a1 1 0 0 1 1-1z M9.5 7h1";
const ICON_LIVE: &str = "M2 4.2v3.6 M6 1.8v8.4 M10 3.2v5.6";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Download,
    Load,
    Save,
    Uninstall,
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

fn mini_icon(color: u32, path: &'static str, size_pt: f32) -> CanvasView {
    canvas(move || {
        Painter::new()
            .line_width(1.35)
            .line_cap(nsh_core::canvas::LineCap::Round)
            .stroke_color(rgb(color))
            .stroke_svg(path)
    })
    .w(px(size_pt))
    .h(px(size_pt))
}

fn language_tag(scope: LanguageScope, s: Strings) -> &'static str {
    match scope {
        LanguageScope::MixedZhEn => s.pick("中英", "ZH · EN"),
        LanguageScope::PrimarilyZh => s.pick("偏中文", "Mainly ZH"),
        LanguageScope::EnglishOnly => s.pick("仅英文", "EN only"),
    }
}

fn pill(pal: Palette, caption: &'static str, tonal: bool) -> View {
    let (bg_hex, border_hex, ink_hex) = if tonal {
        (pal.accent_tonal, pal.accent_tonal, pal.accent_on_tonal)
    } else {
        (
            pal.surface_card_elevated,
            pal.border_card,
            pal.text_secondary,
        )
    };
    view()
        .flex_row()
        .items_center()
        .px(px(7.))
        .py(px(1.))
        .rounded_full()
        .border_1()
        .border_color(rgb(border_hex))
        .bg(rgb(bg_hex))
        .child(
            text(caption)
                .text_size(px(12.))
                .when(tonal, |t| t.font_weight(FontWeight::SEMIBOLD))
                .text_color(rgb(ink_hex)),
        )
}

fn live_preview_pill(pal: Palette, s: Strings) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .px(px(7.))
        .py(px(1.))
        .rounded_full()
        .border_1()
        .border_color(rgb(pal.accent_tonal))
        .bg(rgb(pal.accent_tonal))
        .child(mini_icon(pal.accent_on_tonal, ICON_LIVE, 12.0))
        .child(
            text(s.pick("实时预览", "Live Preview"))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(pal.accent_on_tonal)),
        )
}

fn metric_bar(pal: Palette, ratio: f32) -> View {
    let fill_w = (BAR_WIDTH * ratio.clamp(0.10, 1.0)).round();
    view()
        .w(px(BAR_WIDTH))
        .h(px(BAR_HEIGHT))
        .rounded_full()
        .bg(rgb(pal.border_card))
        .child(
            view()
                .w(px(fill_w))
                .h(px(BAR_HEIGHT))
                .rounded_full()
                .bg(rgb(pal.accent_primary)),
        )
}

fn metrics_chart(
    model: &'static ModelDescriptor,
    size_label: impl IntoReactive<SharedString>,
    s: Strings,
    pal: Palette,
) -> View {
    let mut strip = view().flex_row().flex_wrap().items_center().gap_3();
    if model.benchmark_matches_revision() {
        let label_w = if s.is_zh() { 26.0 } else { 42.0 };
        strip = strip
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(5.))
                    .child(mini_icon(pal.text_secondary, ICON_QUALITY, 14.0))
                    .child(note(pal, s.pick("质量", "Quality")).w(px(label_w)))
                    .child(metric_bar(pal, model.benchmark.quality_bar_ratio()))
                    .child(note(pal, model.benchmark.formatted_accuracy()).w(px(40.))),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(5.))
                    .child(mini_icon(pal.text_secondary, ICON_SPEED, 14.0))
                    .child(note(pal, s.pick("速度", "Speed")).w(px(label_w)))
                    .child(metric_bar(pal, model.benchmark.speed_bar_ratio()))
                    .child(
                        note(pal, format!("{} ms", model.benchmark.median_latency_ms)).w(px(46.)),
                    ),
            );
    } else {
        strip = strip.child(note(pal, comparison(model, s)));
    }
    strip.child(
        view()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .child(mini_icon(pal.text_secondary, ICON_SIZE, 14.0))
            .child(note(pal, size_label)),
    )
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
                .h(px(4.))
                .rounded_full()
                .bg(rgb(pal.border_card))
                .child(
                    view()
                        .h(px(4.))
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
    pub disk_bytes: Signal<HashMap<String, u64>>,
    pub selected: Signal<String>,
    pub ready: Signal<bool>,
    pub loading: Signal<bool>,
    pub active: Signal<bool>,
    pub transfer: Signal<Option<Transfer>>,
    pub failures: Signal<HashMap<String, Failure>>,
    pub confirm_uninstall: Signal<Option<String>>,
    pub uninstalling: Signal<Option<String>>,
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
            .disabled(move || {
                self.active.get() || self.loading.get() || self.uninstalling.get().is_some()
            }),
        )
    }

    pub fn render(
        self,
        s: Strings,
        pal: Palette,
        status: impl IntoElement,
        text_models: impl IntoElement,
    ) -> impl IntoElement {
        let methodology = s.pick(
            "质量与速度条基于本机 Apple Silicon（Metal，Q8_0）实测：准确度 = 100% − 错误率（中英模型测 20 句混说 + 6 句技术句，Parakeet 测 12 句纯英文）。",
            "Quality and speed bars reflect local Apple Silicon (Metal, Q8_0) tests: accuracy = 100% − error rate (20 mixed + 6 tech sentences, or 12 English sentences for Parakeet).",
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
                s.pick("语音模型 · 已在这台电脑上", "Speech Models · On this Mac"),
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
                    s.pick("语音模型 · 可下载", "Speech Models · Available to download"),
                    available_panel,
                ));
            }

            container
        });

        scroll().flex_1().child(
            page(pal, s.models_tab(), status)
                .child(sections)
                .child(note(pal, methodology))
                .child(text_models),
        )
    }

    fn header_badges(
        self,
        model: &'static ModelDescriptor,
        s: Strings,
        pal: Palette,
        show_license: bool,
    ) -> View {
        let title = s.pick(model.display_name_zh, model.display_name_en);
        let mut header = view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(row_title(pal, title))
            .child(pill(pal, language_tag(model.language_scope, s), false));

        if let Some(role) = if s.is_zh() {
            model.role_badge_zh
        } else {
            model.role_badge_en
        } {
            let is_default = model.id == chimein_core::registry::QWEN_MODEL_ID;
            header = header.child(pill(pal, role, is_default));
        }

        if model.streaming {
            header = header.child(live_preview_pill(pal, s));
        } else if model.experimental_live_preview {
            header = header.child(pill(pal, s.pick("实时预览", "Live Preview"), false));
        }

        if show_license {
            header = header.child(note(pal, model.license));
        }

        header
    }

    fn formatted_managed_size(self, model: &'static ModelDescriptor) -> String {
        let on_disk = self
            .disk_bytes
            .with(|m| m.get(model.id).copied().unwrap_or(0));
        if on_disk > 0 {
            format_disk_bytes(on_disk)
        } else {
            model.formatted_size()
        }
    }

    fn uninstall_confirm_card(
        self,
        model: &'static ModelDescriptor,
        in_use: impl Fn() -> bool + Copy + 'static,
        s: Strings,
        pal: Palette,
    ) -> impl IntoElement {
        let id = model.id;
        let model_title = s.pick(model.display_name_zh, model.display_name_en);
        let transfer = move || self.transfer.get().filter(|t| t.id == id);
        let busy = move || {
            self.active.get()
                || self.loading.get()
                || transfer().is_some()
                || self.uninstalling.get().is_some()
        };

        when(
            move || self.confirm_uninstall.with(|c| c.as_deref() == Some(id)),
            move || {
                let freed = self.formatted_managed_size(model);
                let active_note = move || {
                    if !in_use() {
                        return None;
                    }
                    let fallback = self.availability.with(|avail| {
                        preferred_fallback_model(V1_CATALOG, id, |candidate| {
                            avail.get(candidate).is_some_and(|a| a.installed())
                        })
                    });
                    Some(match fallback {
                        Some(next) => {
                            let name = s.pick(next.display_name_zh, next.display_name_en);
                            s.uninstall_active_switch_note(name)
                        }
                        None => s.uninstall_active_none_note().to_owned(),
                    })
                };

                view()
                    .mt(px(4.))
                    .p(px(10.))
                    .gap(px(6.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(pal.border_card))
                    .bg(rgb(pal.surface_card_elevated))
                    .child(
                        text(s.uninstall_confirm_title(model_title))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal.text_primary)),
                    )
                    .child(note(pal, s.uninstall_confirm_body(&freed)))
                    .child(dynamic(move || {
                        active_note().map(|msg| note(pal, msg).text_color(rgb(pal.status_recovery)))
                    }))
                    .child(
                        actions()
                            .justify_end()
                            .pt(px(2.))
                            .child(
                                action(pal, Secondary, s.cancel_btn(), move || {
                                    send(Message::CancelUninstallModel)
                                })
                                .disabled(move || self.uninstalling.get().is_some()),
                            )
                            .child(
                                action(pal, DangerAction, s.confirm_uninstall_btn(), move || {
                                    send(Message::ConfirmUninstallModel(id.into()))
                                })
                                .disabled(busy),
                            ),
                    )
            },
        )
    }

    fn installed_row(
        self,
        model: &'static ModelDescriptor,
        s: Strings,
        pal: Palette,
    ) -> impl IntoElement {
        let id = model.id;
        let license = model.license;
        let model_title = s.pick(model.display_name_zh, model.display_name_en);
        let availability = move || {
            self.availability
                .with(|m| m.get(id).copied().unwrap_or_default())
        };
        let in_use = move || self.ready.get() && self.selected.get() == id;
        let transfer = move || self.transfer.get().filter(|t| t.id == id);
        let failure = move || self.failures.with(|m| m.get(id).copied());
        let is_uninstalling = move || self.uninstalling.with(|u| u.as_deref() == Some(id));

        let status = move || {
            if is_uninstalling() {
                return s.uninstalling_model().to_owned();
            }
            if let Some(progress) = transfer() {
                return progress.label(s);
            }
            match failure() {
                Some(Failure::Download) => s.pick("下载失败", "Download failed").to_owned(),
                Some(Failure::Load) => s.pick("载入失败", "Load failed").to_owned(),
                Some(Failure::Save) => s
                    .pick("无法保存选择", "Could not save selection")
                    .to_owned(),
                Some(Failure::Uninstall) => s.uninstall_failed(model_title),
                None => format!("{license} · {}", availability().label(s)),
            }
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
                        self.active.get()
                            || self.loading.get()
                            || transfer().is_some()
                            || self.uninstalling.get().is_some()
                    })
                },
            ));

        let file_controls = actions()
            .child(when(
                move || availability() == Availability::Managed,
                move || {
                    action(pal, Danger, s.uninstall_model_btn(), move || {
                        send(Message::RequestUninstallModel(id.into()))
                    })
                    .accessibility_label(s.uninstall_model_ax_label(model_title))
                    .disabled(move || {
                        self.active.get()
                            || self.loading.get()
                            || transfer().is_some()
                            || self.uninstalling.get().is_some()
                    })
                },
            ))
            .child(
                action(
                    pal,
                    Link,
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
                    self.uninstalling.get().is_some()
                        || self
                            .transfer
                            .get()
                            .is_some_and(|t| t.id != id || t.cancelling)
                }),
            );

        view()
            .gap(px(5.))
            .pt(px(10.))
            .pb(px(5.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        view()
                            .flex_1()
                            .child(self.header_badges(model, s, pal, false)),
                    )
                    .child(activation),
            )
            .child(metrics_chart(
                model,
                move || SharedString::from(self.formatted_managed_size(model)),
                s,
                pal,
            ))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        view()
                            .flex_1()
                            .gap_1()
                            .child(note(pal, status).text_color(move || {
                                rgb(
                                    if failure().is_some()
                                        || availability() == Availability::Corrupt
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
            .child(self.uninstall_confirm_card(model, in_use, s, pal))
    }

    fn available_row(
        self,
        model: &'static ModelDescriptor,
        s: Strings,
        pal: Palette,
    ) -> impl IntoElement {
        let id = model.id;
        let model_title = s.pick(model.display_name_zh, model.display_name_en);
        let availability = move || {
            self.availability
                .with(|m| m.get(id).copied().unwrap_or_default())
        };
        let managed_bytes = move || self.disk_bytes.with(|m| m.get(id).copied().unwrap_or(0));
        let transfer = move || self.transfer.get().filter(|t| t.id == id);
        let failure = move || self.failures.with(|m| m.get(id).copied());
        let is_uninstalling = move || self.uninstalling.with(|u| u.as_deref() == Some(id));

        let has_notice = move || {
            is_uninstalling()
                || transfer().is_some()
                || failure().is_some()
                || availability() == Availability::Corrupt
        };

        let status = move || {
            if is_uninstalling() {
                return s.uninstalling_model().to_owned();
            }
            if let Some(progress) = transfer() {
                return progress.label(s);
            }
            match failure() {
                Some(Failure::Download) => s.pick("下载失败", "Download failed").to_owned(),
                Some(Failure::Load) => s.pick("载入失败", "Load failed").to_owned(),
                Some(Failure::Save) => s
                    .pick("无法保存选择", "Could not save selection")
                    .to_owned(),
                Some(Failure::Uninstall) => s.uninstall_failed(model_title),
                None => availability().label(s).to_owned(),
            }
        };

        let row_controls = actions()
            .child(when(
                move || availability() == Availability::Corrupt && managed_bytes() > 0,
                move || {
                    action(pal, Danger, s.uninstall_model_btn(), move || {
                        send(Message::RequestUninstallModel(id.into()))
                    })
                    .accessibility_label(s.uninstall_model_ax_label(model_title))
                    .disabled(move || {
                        self.active.get()
                            || self.loading.get()
                            || transfer().is_some()
                            || self.uninstalling.get().is_some()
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
                    self.uninstalling.get().is_some()
                        || self
                            .transfer
                            .get()
                            .is_some_and(|t| t.id != id || t.cancelling)
                }),
            );

        view()
            .gap(px(6.))
            .py(px(10.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        view()
                            .flex_1()
                            .child(self.header_badges(model, s, pal, true)),
                    )
                    .child(row_controls),
            )
            .child(metrics_chart(
                model,
                move || SharedString::from(self.formatted_managed_size(model)),
                s,
                pal,
            ))
            .child(when(has_notice, move || {
                view()
                    .gap_1()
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
            }))
            .child(self.uninstall_confirm_card(model, || false, s, pal))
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
            [
                QWEN_MODEL_ID,
                PARAKEET_EN_MODEL_ID,
                NEMOTRON_MODEL_ID,
                BROWSE
            ]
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

    #[test]
    fn bar_ratios_rank_measured_quality_and_speed_monotonically() {
        let by_id = |id| V1_CATALOG.iter().find(|m| m.id == id).unwrap().benchmark;
        let qwen06 = by_id(QWEN_MODEL_ID);
        let qwen17 = by_id(QWEN_1_7B_MODEL_ID);
        let sv = by_id(SENSEVOICE_SMALL_MODEL_ID);
        let pk = by_id(PARAKEET_EN_MODEL_ID);
        let nem = by_id(NEMOTRON_MODEL_ID);

        assert!(pk.quality_bar_ratio() > qwen17.quality_bar_ratio());
        assert!(qwen17.quality_bar_ratio() > qwen06.quality_bar_ratio());
        assert!(qwen06.quality_bar_ratio() > sv.quality_bar_ratio());
        assert!(sv.quality_bar_ratio() > nem.quality_bar_ratio());

        assert!(sv.speed_bar_ratio() > pk.speed_bar_ratio());
        assert!(pk.speed_bar_ratio() > nem.speed_bar_ratio());
        assert!(nem.speed_bar_ratio() > qwen06.speed_bar_ratio());
        assert!(qwen06.speed_bar_ratio() > qwen17.speed_bar_ratio());
    }

    #[test]
    fn uninstalling_model_moves_row_back_to_downloadable_and_removes_from_picker() {
        let s = Strings::new(Locale::En);
        let mut available = HashMap::from([
            (QWEN_MODEL_ID.to_owned(), Availability::Managed),
            (QWEN_1_7B_MODEL_ID.to_owned(), Availability::Missing),
            (SENSEVOICE_SMALL_MODEL_ID.to_owned(), Availability::Managed),
            (PARAKEET_EN_MODEL_ID.to_owned(), Availability::Missing),
            (NEMOTRON_MODEL_ID.to_owned(), Availability::Missing),
        ]);
        let (inst, dl) = partition_catalog(&available);
        assert_eq!(
            inst.iter().map(|m| m.id).collect::<Vec<_>>(),
            [QWEN_MODEL_ID, SENSEVOICE_SMALL_MODEL_ID]
        );
        assert_eq!(dl.len(), 3);

        // Uninstall inactive SenseVoice Small -> moves back to downloadable & leaves picker
        available.insert(SENSEVOICE_SMALL_MODEL_ID.into(), Availability::Missing);
        let (inst, dl) = partition_catalog(&available);
        assert_eq!(
            inst.iter().map(|m| m.id).collect::<Vec<_>>(),
            [QWEN_MODEL_ID]
        );
        assert!(dl.iter().any(|m| m.id == SENSEVOICE_SMALL_MODEL_ID));
        let picker_vals: Vec<String> = options(s, &available)
            .into_iter()
            .map(|i| i.value.to_string())
            .collect();
        assert_eq!(picker_vals, [QWEN_MODEL_ID, BROWSE]);

        // Uninstall last active Qwen -> empty installed section & browse-only picker
        available.insert(QWEN_MODEL_ID.into(), Availability::Missing);
        let (inst, dl) = partition_catalog(&available);
        assert!(inst.is_empty());
        assert_eq!(dl.len(), 5);
        let picker_vals: Vec<String> = options(s, &available)
            .into_iter()
            .map(|i| i.value.to_string())
            .collect();
        assert_eq!(picker_vals, [BROWSE]);
    }
}
