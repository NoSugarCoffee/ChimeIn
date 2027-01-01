use crate::{mac, send, Message, Palette, Strings, UiText};
use chimein_core::dictionary::{ImportPreview, PersonalDictionary, RowStatus, MAX_FILE_BYTES};
use nsh_base::button;
use nsh_core::prelude::*;
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

const PAGE: usize = 12;

pub enum Action {
    Add {
        preferred: String,
        aliases: Vec<String>,
    },
    Remove(String),
    Toggle,
    Preview(PathBuf),
    Confirm,
    Cancel,
}

fn read_preview(dict: &PersonalDictionary, path: &Path) -> anyhow::Result<ImportPreview> {
    anyhow::ensure!(path.is_file(), "Not a file");
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    dict.preview(&bytes)
}

#[derive(Clone, Copy)]
pub struct Panel {
    saved: Signal<PersonalDictionary>,
    pending: Signal<Option<Arc<ImportPreview>>>,
    notice: Signal<UiText>,
    page: Signal<usize>,
}

impl Panel {
    pub fn new(dict: Option<PersonalDictionary>) -> Self {
        let notice = if dict.is_some() {
            UiText::default()
        } else {
            UiText::new(|s| {
                s.pick(
                    "无法读取词典。请检查文件后重新打开应用。",
                    "Cannot read the dictionary. Check the file and reopen the app.",
                )
                .into()
            })
        };
        Self {
            saved: signal(dict.unwrap_or_default()),
            pending: signal(None),
            notice: signal(notice),
            page: signal(0),
        }
    }

    pub fn handle(self, action: Action, dict: &mut PersonalDictionary, path: Option<&Path>) {
        self.notice.set(UiText::default());
        let mut next = dict.clone();
        match action {
            Action::Preview(file) => {
                self.page.set(0);
                self.pending.set(None);
                match read_preview(dict, &file) {
                    Ok(p) => self.pending.set(Some(Arc::new(p))),
                    Err(_) => self.notice.set(UiText::new(|s| s.pick(
                        "无法导入。请选择非空 UTF-8 文本（最多 1 MiB、2000 行），个人词条总数不超过 1000。",
                        "Choose nonempty UTF-8 text up to 1 MiB and 2,000 lines. Limit 1,000 personal terms."
                    ).into())),
                }
                return;
            }
            Action::Cancel => {
                self.pending.set(None);
                self.page.set(0);
                return;
            }
            Action::Confirm => {
                let Some(p) = self.pending.get_untracked() else {
                    return;
                };
                if p.count(RowStatus::New) == 0 {
                    return;
                }
                next = p.merged.clone();
            }
            Action::Toggle => next.developer_enabled = !next.developer_enabled,
            Action::Remove(id) => {
                if !next.remove(&id) {
                    return;
                }
            }
            Action::Add { preferred, aliases } => {
                let id = (1..)
                    .map(|n| format!("personal-{n}"))
                    .find(|id| !dict.entries.iter().any(|e| &e.id == id))
                    .unwrap();
                if next.upsert(id, preferred, aliases).is_err() {
                    self.notice.set(UiText::new(|s| s.pick(
                        "请检查重复、冲突或歧义。最多 1000 个词条，每条 16 个别名，每项 128 个字符。",
                        "Check duplicates, conflicts or ambiguous aliases. Limits are 1,000 entries, 16 aliases each and 128 characters per form."
                    ).into()));
                    return;
                }
            }
        }
        if path.is_some_and(|p| dict.commit(p, next).is_ok()) {
            self.pending.set(None);
            self.saved.set(dict.clone());
            self.page.set(0);
        } else {
            self.notice.set(UiText::new(|s| s.pick(
                "未保存。请检查文件是否受损、已变更或不可写，再重新打开应用。原词典未被覆盖。",
                "Changes were not saved. Check for a damaged, changed or read-only file and reopen the app. The existing dictionary is intact."
            ).into()));
        }
    }

    pub fn render(self, s: Strings, pal: Palette) -> impl IntoElement {
        let dict = self.saved.get();
        let pending = self.pending.get();
        let page = self.page.get();
        let notice = self.notice.get();
        let mut card = view()
            .rounded_2xl()
            .p_4()
            .bg(rgb(pal.surface_card))
            .border_1()
            .border_color(rgb(pal.border_card))
            .gap_3();
        if !notice.render(s).is_empty() {
            card = card.child(
                text(notice.render(s).to_owned())
                    .text_size(px(12.))
                    .text_color(rgb(pal.status_error)),
            );
        }
        let total;
        if let Some(p) = pending {
            use RowStatus::*;
            total = p.rows.len();
            let [new, duplicate, conflict, invalid] =
                [New, Duplicate, Conflict, Invalid].map(|k| p.count(k));
            let summary = if s.is_zh() {
                format!("新增 {new} · 重复 {duplicate} · 冲突 {conflict} · 无效 {invalid}")
            } else {
                format!("{new} new · {duplicate} duplicate · {conflict} conflicting · {invalid} invalid")
            };
            let mut actions = view().flex_row().flex_wrap().gap_2();
            if new > 0 {
                actions = actions.child(pill(
                    s.pick("导入新词", "Import new terms"),
                    pal,
                    true,
                    || send(Message::Dictionary(Action::Confirm)),
                ));
            }
            let policy = s.pick(
                "只添加新词。已有词条和先出现的有效行优先。其余行将跳过。",
                "Only new terms will be added. Existing entries and earlier valid rows win. All other rows are skipped.",
            );
            card = card
                .child(heading(s.pick("预览导入", "Preview import"), pal))
                .child(note(summary, pal))
                .child(note(policy, pal))
                .child(
                    actions.child(pill(s.pick("取消", "Cancel"), pal, false, || {
                        send(Message::Dictionary(Action::Cancel))
                    })),
                );
            for (n, line, status) in p.rows.iter().skip(page * PAGE).take(PAGE) {
                let label = match status {
                    New => s.pick("新增", "New"),
                    Duplicate => s.pick("重复", "Duplicate"),
                    Conflict => s.pick("冲突", "Conflict"),
                    Invalid => s.pick("无效", "Invalid"),
                };
                card = card.child(note(format!("{n}  ·  {label}   {line}"), pal));
            }
        } else {
            total = dict.entries.len();
            let enabled = dict.developer_enabled;
            let title = s.pick("开发术语", "Developer terms");
            let state = if enabled {
                s.pick("已开启", "On")
            } else {
                s.pick("已关闭", "Off")
            };
            let action = if enabled {
                s.pick("关闭", "Disable")
            } else {
                s.pick("开启", "Enable")
            };
            let description = s.pick(
                "40 个本地词条，含 Claude Code、Codex、GitHub 和 VS Code。个人词条优先。",
                "40 local terms including Claude Code, Codex, GitHub and VS Code. Personal terms take priority.",
            );
            let privacy = s.pick(
                "仅在定稿时校正，不改变识别或实时预览。授权时可发送校正后的文字，词典留在本机。",
                "Corrections apply to final text only. Recognition and live previews stay unchanged. Authorized tools may receive corrected text. Your dictionary stays on this Mac.",
            );
            let format = s.pick(
                "UTF-8 文本每行一词，或 TSV 两列（首选拼写、逗号分隔的别名）。可先预览。",
                "Preview UTF-8 text with one term per line, or TSV with a spelling and comma-separated aliases.",
            );
            let pack = view()
                .rounded_xl()
                .p_3()
                .gap_2()
                .bg(rgb(pal.surface_container_high))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .flex_wrap()
                        .justify_between()
                        .gap_2()
                        .child(heading(format!("{title}  ·  {state}"), pal))
                        .child(pill(action, pal, !enabled, || {
                            send(Message::Dictionary(Action::Toggle))
                        })),
                )
                .child(note(description, pal));
            let personal = view()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap_2()
                .justify_between()
                .child(heading(
                    format!("{}  ·  {total}", s.pick("个人词典", "Personal Dictionary")),
                    pal,
                ))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .child(pill(
                            s.pick("导入…", "Import…"),
                            pal,
                            false,
                            move || mac::dialogs::choose_dictionary(s.is_zh()),
                        ))
                        .child(pill(s.add_term_btn(), pal, true, || {
                            send(Message::OpenDictionaryEditor)
                        })),
                );
            card = card
                .child(pack)
                .child(note(privacy, pal))
                .child(personal)
                .child(note(format, pal));
            for e in dict.entries.into_iter().skip(page * PAGE).take(PAGE) {
                let aliases = if e.aliases.is_empty() {
                    s.pick("仅校正大小写", "Casing only").to_owned()
                } else {
                    format!("{} {}", s.pick("别名：", "Aliases:"), e.aliases.join(", "))
                };
                let id = e.id;
                card = card.child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .rounded_xl()
                        .p_3()
                        .bg(rgb(pal.surface_card_elevated))
                        .child(
                            view()
                                .flex_1()
                                .gap_1()
                                .child(heading(e.preferred, pal))
                                .child(note(aliases, pal)),
                        )
                        .child(pill(s.pick("移除", "Remove"), pal, false, move || {
                            send(Message::Dictionary(Action::Remove(id.clone())))
                        })),
                );
            }
        }
        if total > PAGE {
            let pages = total.div_ceil(PAGE);
            let mut row = view().flex_row().items_center().gap_2().flex_wrap();
            if page > 0 {
                row = row.child(pill(
                    s.pick("上一页", "Previous"),
                    pal,
                    false,
                    move || self.page.set(page - 1),
                ));
            }
            row = row.child(note(format!("{} / {pages}", page + 1), pal));
            if page + 1 < pages {
                row = row.child(pill(s.pick("下一页", "Next"), pal, false, move || {
                    self.page.set(page + 1)
                }));
            }
            card = card.child(row);
        }
        scroll().flex_1().child(card)
    }
}

fn heading(label: impl Into<String>, pal: Palette) -> impl IntoElement {
    text(label.into())
        .text_size(px(14.5))
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(pal.text_primary))
}

fn note(label: impl Into<String>, pal: Palette) -> impl IntoElement {
    text(label.into())
        .text_size(px(12.5))
        .text_color(rgb(pal.text_secondary))
}

fn pill(
    label: &'static str,
    pal: Palette,
    primary: bool,
    click: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(click)
        .px_3()
        .py_2()
        .rounded_full()
        .bg(rgb(if primary {
            pal.accent_primary
        } else {
            pal.accent_tonal
        }))
        .child(
            text(label)
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(if primary {
                    pal.accent_on_primary
                } else {
                    pal.accent_on_tonal
                })),
        )
}
