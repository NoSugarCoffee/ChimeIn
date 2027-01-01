use crate::settings::*;
use crate::{mac, send, Message, Palette, Strings, UiText};
use chimein_core::dictionary::{
    DictionaryEntry, ImportPreview, PersonalDictionary, RowStatus, MAX_FILE_BYTES,
};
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
    entries: Signal<Vec<DictionaryEntry>>,
    developer_enabled: Signal<bool>,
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
        let dict = dict.unwrap_or_default();
        Self {
            entries: signal(dict.entries),
            developer_enabled: signal(dict.developer_enabled),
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
            self.developer_enabled.set(dict.developer_enabled);
            if self
                .entries
                .with_untracked(|entries| *entries != dict.entries)
            {
                self.entries.set(dict.entries.clone());
            }
            self.page.set(0);
        } else {
            self.notice.set(UiText::new(|s| s.pick(
                "未保存。请检查文件是否受损、已变更或不可写，再重新打开应用。原词典未被覆盖。",
                "Changes were not saved. Check for a damaged, changed or read-only file and reopen the app. The existing dictionary is intact."
            ).into()));
        }
    }

    pub fn render(self, s: Strings, pal: Palette) -> impl IntoElement {
        let pending = self.pending.get();
        let index = self.page.get();
        let notice = self.notice.get();
        let add = if let Some(preview) = &pending {
            action(
                pal,
                Primary,
                s.pick("导入新词", "Import new terms"),
                || send(Message::Dictionary(Action::Confirm)),
            )
            .disabled(preview.count(RowStatus::New) == 0)
        } else {
            action(pal, Primary, s.add_term_btn(), || {
                send(Message::OpenDictionaryEditor)
            })
        };
        let mut content = page(pal, s.dictionary_tab(), add);
        if !notice.render(s).is_empty() {
            content = content.child(
                note(pal, notice.render(s).to_owned())
                    .text_color(rgb(pal.status_error))
                    .accessibility_live_region(|| nsh_core::LiveRegion::Polite),
            );
        }
        let privacy = s.pick(
                "仅在定稿时校正，不改变识别或实时预览。授权时可发送校正后的文字，词典留在本机。",
                "Corrections apply to final text only. Recognition and live previews stay unchanged. Authorized tools may receive corrected text. Your dictionary stays on this Mac.",
            );
        let mut rows = panel(pal);
        let total;
        let section;
        if let Some(p) = pending {
            use RowStatus::*;
            section = s.pick("预览导入", "Preview import");
            total = p.rows.len();
            let [new, duplicate, conflict, invalid] =
                [New, Duplicate, Conflict, Invalid].map(|k| p.count(k));
            let summary = if s.is_zh() {
                format!("新增 {new} · 重复 {duplicate} · 冲突 {conflict} · 无效 {invalid}")
            } else {
                format!("{new} new · {duplicate} duplicate · {conflict} conflicting · {invalid} invalid")
            };
            let policy = s.pick(
                "只添加新词。已有词条和先出现的有效行优先。其余行将跳过。",
                "Only new terms will be added. Existing entries and earlier valid rows win. All other rows are skipped.",
            );
            rows = rows.child(row(
                detail(pal, summary, policy),
                action(pal, Secondary, s.pick("取消", "Cancel"), || {
                    send(Message::Dictionary(Action::Cancel))
                }),
            ));
            for (n, line, status) in p.rows.iter().skip(index * PAGE).take(PAGE) {
                let label_text = match status {
                    New => s.pick("新增", "New"),
                    Duplicate => s.pick("重复", "Duplicate"),
                    Conflict => s.pick("冲突", "Conflict"),
                    Invalid => s.pick("无效", "Invalid"),
                };
                rows = rows.child(divider(pal)).child(row(
                    label(pal, format!("{n}  ·  {line}")),
                    value(pal, label_text),
                ));
            }
        } else {
            let entries = self.entries.get();
            total = entries.len();
            section = s.pick("个人词条", "Personal terms");
            let dev_count = PersonalDictionary::developer_terms().len();
            let description = if s.is_zh() {
                format!("{dev_count} 个本地词条，含 Claude Code、Codex、GitHub 和 VS Code。个人词条优先。")
            } else {
                format!("{dev_count} local terms including Claude Code, Codex, GitHub and VS Code. Personal terms take priority.")
            };

            let format = s.pick(
                "UTF-8 文本每行一词，或 TSV 两列（首选拼写、逗号分隔的别名）。可先预览。",
                "Preview UTF-8 text with one term per line, or TSV with a spelling and comma-separated aliases.",
            );
            let title = s.pick("开发术语", "Developer terms");
            content = content.child(group(
                pal,
                s.pick("内置词条", "Built-in terms"),
                panel(pal).child(row(
                    detail(pal, title, description),
                    toggle(
                        pal,
                        title,
                        move || self.developer_enabled.get(),
                        || false,
                        || send(Message::Dictionary(Action::Toggle)),
                    ),
                )),
            ));
            let count = if s.is_zh() {
                format!("{total} 个词条")
            } else if total == 1 {
                "1 term".into()
            } else {
                format!("{total} terms")
            };
            rows = rows.child(row(
                detail(pal, count, format),
                action(
                    pal,
                    Secondary,
                    s.pick("导入…", "Import…"),
                    move || mac::dialogs::choose_dictionary(s.is_zh()),
                ),
            ));
            for e in entries.into_iter().skip(index * PAGE).take(PAGE) {
                let aliases = if e.aliases.is_empty() {
                    s.pick("仅校正大小写", "Casing only").to_owned()
                } else {
                    format!("{} {}", s.pick("别名：", "Aliases:"), e.aliases.join(", "))
                };
                let id = e.id;
                rows = rows.child(divider(pal)).child(row(
                    detail(pal, e.preferred, aliases),
                    action(pal, Danger, s.pick("移除", "Remove"), move || {
                        send(Message::Dictionary(Action::Remove(id.clone())))
                    }),
                ));
            }
        }
        if total > PAGE {
            let pages = total.div_ceil(PAGE);
            let controls = actions()
                .child(
                    action(pal, Secondary, s.pick("上一页", "Previous"), move || {
                        self.page.set(index.saturating_sub(1))
                    })
                    .disabled(index == 0),
                )
                .child(
                    action(pal, Secondary, s.pick("下一页", "Next"), move || {
                        self.page.set(index + 1)
                    })
                    .disabled(index + 1 == pages),
                );
            rows = rows.child(divider(pal)).child(row(
                value(pal, format!("{} / {pages}", index + 1)),
                controls,
            ));
        }
        scroll().flex_1().child(
            content
                .child(group(pal, section, rows))
                .child(note(pal, privacy)),
        )
    }
}
