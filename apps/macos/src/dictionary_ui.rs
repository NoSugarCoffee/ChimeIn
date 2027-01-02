use crate::settings::*;
use crate::{mac, send, Message, Palette, Strings, UiText};
use anyhow::anyhow;
use chimein_core::{
    dictionary::{DictionaryEntry, ImportPreview, PersonalDictionary, RowStatus, MAX_FILE_BYTES},
    edit_learning::{EditLearningStore, EditSuggestion, SuggestionKind},
    rime_dict::{DictionaryMessage, PinyinDictionaryStatus},
    settings::Preferences,
    typing::UserDictionaryConfig,
};
use chimein_rime::{
    current_status, import_user_dictionary, resolve_shared_data_dir_for_app,
    restore_bundled_dictionary,
};
use nsh_core::prelude::*;
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
};

const PAGE: usize = 12;

pub struct LearningCtx<'a> {
    pub dict: &'a mut PersonalDictionary,
    pub dict_path: Option<&'a Path>,
    pub learn: &'a mut EditLearningStore,
    pub learn_path: Option<&'a Path>,
    pub prefs: &'a mut Preferences,
    pub prefs_path: Option<&'a Path>,
}

pub enum Action {
    Add {
        preferred: String,
        aliases: Vec<String>,
    },
    Remove(String),
    SetDeveloper(bool),
    Preview(PathBuf),
    Confirm,
    Cancel,
    ImportRime(PathBuf),
    ImportRimeFinished(Result<PinyinDictionaryStatus, DictionaryMessage>),
    RestoreRime,
    SetLearn(bool),
    AcceptSuggestion {
        wrong: String,
        right: String,
    },
    DismissSuggestion {
        wrong: String,
        right: String,
    },
    ClearSuggestions,
}

fn read_preview(
    dict: &PersonalDictionary,
    path: &Path,
) -> anyhow::Result<(ImportPreview, Vec<u8>)> {
    anyhow::ensure!(path.is_file(), "Not a file");
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    let preview = dict.preview(&bytes)?;
    Ok((preview, bytes))
}

fn accept_persistence_failure(err: &anyhow::Error) -> bool {
    err.downcast_ref::<std::io::Error>().is_some()
        || err.downcast_ref::<serde_json::Error>().is_some()
        || err.chain().any(|cause| {
            cause.downcast_ref::<std::io::Error>().is_some()
                || cause.downcast_ref::<serde_json::Error>().is_some()
        })
        || {
            let text = format!("{err:#}");
            text.contains("rollback")
                || text.contains("path is unavailable")
                || text.contains("changed on disk")
        }
}

fn bundle_resources_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.parent()?.join("Resources"))
}

fn rime_config() -> anyhow::Result<UserDictionaryConfig> {
    let shared = resolve_shared_data_dir_for_app(bundle_resources_dir().as_deref())?;
    UserDictionaryConfig::default_for_shared_dir(shared)
}

fn load_rime_status() -> PinyinDictionaryStatus {
    rime_config()
        .map(|config| current_status(&config))
        .unwrap_or(PinyinDictionaryStatus::Bundled)
}

fn to_message(err: anyhow::Error) -> DictionaryMessage {
    if let Some(message) = err.downcast_ref::<DictionaryMessage>() {
        return message.clone();
    }
    if let Some(message) = err
        .chain()
        .find_map(|cause| cause.downcast_ref::<DictionaryMessage>())
    {
        return message.clone();
    }
    DictionaryMessage::new(
        format!("无法更新拼音词库：{err:#}"),
        format!("Could not update the Pinyin dictionary: {err:#}"),
    )
}

fn import_rime(source: &Path) -> Result<PinyinDictionaryStatus, DictionaryMessage> {
    let config = rime_config().map_err(to_message)?;
    import_user_dictionary(&config, source).map_err(to_message)
}

fn restore_rime() -> Result<PinyinDictionaryStatus, DictionaryMessage> {
    let config = rime_config().map_err(to_message)?;
    restore_bundled_dictionary(&config).map_err(to_message)
}

#[derive(Clone, Copy)]
pub struct Panel {
    entries: Signal<Vec<DictionaryEntry>>,
    developer_enabled: Signal<bool>,
    pending: Signal<Option<Arc<ImportPreview>>>,
    preview_bytes: Signal<Option<Arc<Vec<u8>>>>,
    notice: Signal<UiText>,
    notice_ok: Signal<bool>,
    page: Signal<usize>,
    rime_status: Signal<PinyinDictionaryStatus>,
    rime_importing: Signal<bool>,
    learn_enabled: Signal<bool>,
    suggestions: Signal<Vec<EditSuggestion>>,
}

impl Panel {
    pub fn new(
        dict: Option<PersonalDictionary>,
        learn: EditLearningStore,
        learn_enabled: bool,
    ) -> Self {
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
            preview_bytes: signal(None),
            notice: signal(notice),
            notice_ok: signal(false),
            page: signal(0),
            rime_status: signal(load_rime_status()),
            rime_importing: signal(false),
            learn_enabled: signal(learn_enabled),
            suggestions: signal(learn.pending),
        }
    }

    pub fn reload_suggestions(self, learn: &EditLearningStore) {
        self.suggestions.set(learn.pending.clone());
    }

    pub fn reload_dictionary(self, dict: &PersonalDictionary) {
        self.entries.set(dict.entries.clone());
        self.developer_enabled.set(dict.developer_enabled);
        self.refresh_import_preview(dict);
    }

    fn refresh_import_preview(self, dict: &PersonalDictionary) {
        let Some(bytes) = self.preview_bytes.get_untracked() else {
            return;
        };
        match dict.preview(&bytes) {
            Ok(preview) => self.pending.set(Some(Arc::new(preview))),
            Err(_) => {
                self.pending.set(None);
                self.preview_bytes.set(None);
                self.notice.set(UiText::new(|s| {
                    s.pick(
                        "词典已更新，请重新导入以预览。",
                        "The dictionary changed. Import the file again to preview it.",
                    )
                    .into()
                }));
            }
        }
    }

    pub fn refresh_rime_status(self) {
        self.rime_status.set(load_rime_status());
    }

    pub fn handle_learning(self, action: &Action, ctx: LearningCtx<'_>) -> bool {
        let LearningCtx {
            dict,
            dict_path,
            learn,
            learn_path,
            prefs,
            prefs_path,
        } = ctx;
        if !matches!(
            action,
            Action::SetLearn(_)
                | Action::AcceptSuggestion { .. }
                | Action::DismissSuggestion { .. }
                | Action::ClearSuggestions
        ) {
            return false;
        }
        self.notice.set(UiText::default());
        self.notice_ok.set(false);
        if let Action::SetLearn(next) = *action {
            if prefs_path.is_some_and(|path| {
                prefs
                    .save_learn_from_post_dictation_edits(path, next)
                    .is_ok()
            }) {
                self.learn_enabled
                    .set(prefs.learn_from_post_dictation_edits);
                mac::edit_learn::set_learn_enabled(prefs.learn_from_post_dictation_edits);
                if !prefs.learn_from_post_dictation_edits {
                    mac::edit_learn::cancel_on_main();
                }
            } else {
                self.notice.set(UiText::new(|s| {
                    s.pick(
                        "未能保存听写后改字学习开关。",
                        "Could not save the post-dictation learning switch.",
                    )
                    .into()
                }));
            }
            return true;
        }
        if let Action::DismissSuggestion { wrong, right } = action {
            let saved = learn_path.and_then(|path| {
                EditLearningStore::update_at(path, |store| store.dismiss_suggestion(wrong, right))
                    .ok()
            });
            if let Some((next, true)) = saved {
                *learn = next;
                self.suggestions.set(learn.pending.clone());
            } else {
                self.notice.set(UiText::new(|s| {
                    s.pick(
                        "未能忽略该建议。请检查文件后重试。",
                        "Could not dismiss that suggestion. Check the file and try again.",
                    )
                    .into()
                }));
            }
            return true;
        }
        if matches!(action, Action::ClearSuggestions) {
            let saved = learn_path.and_then(|path| {
                EditLearningStore::update_at(path, |store| {
                    let changed = !store.pending.is_empty();
                    if changed {
                        store.clear_pending();
                    }
                    changed
                })
                .ok()
            });
            if let Some((next, _)) = saved {
                *learn = next;
                self.suggestions.set(learn.pending.clone());
            } else {
                self.notice.set(UiText::new(|s| {
                    s.pick(
                        "未能清空建议。请检查文件后重试。",
                        "Could not clear suggestions. Check the file and try again.",
                    )
                    .into()
                }));
            }
            return true;
        }
        if let Action::AcceptSuggestion { wrong, right } = action {
            let accepted = match (dict_path, learn_path) {
                (Some(dict_path), Some(learn_path)) => {
                    EditLearningStore::accept_at(dict_path, learn_path, wrong, right)
                }
                _ => Err(anyhow!("Dictionary or suggestion path is unavailable")),
            };
            match accepted {
                Ok((next_dict, next_learn)) => {
                    *dict = next_dict;
                    *learn = next_learn;
                    self.entries.set(dict.entries.clone());
                    self.suggestions.set(learn.pending.clone());
                }
                Err(err) => {
                    let persistence = accept_persistence_failure(&err);
                    self.notice.set(UiText::new(move |s| {
                        if persistence {
                            s.pick(
                                "未能保存该建议。请检查文件是否受损、已变更或不可写，再重新打开应用。",
                                "Could not save that correction. Check for a damaged, changed or read-only file and reopen the app.",
                            )
                            .into()
                        } else {
                            s.pick(
                                "未能加入词典。请检查冲突、别名上限或词条上限。",
                                "Could not add that correction. Check conflicts and dictionary limits.",
                            )
                            .into()
                        }
                    }));
                    if let (Some(dict_path), Some(learn_path)) = (dict_path, learn_path) {
                        if let Ok(next) = PersonalDictionary::load(dict_path) {
                            *dict = next;
                        }
                        if let Ok(next) = EditLearningStore::load(learn_path) {
                            *learn = next;
                        }
                    }
                    self.entries.set(dict.entries.clone());
                    self.suggestions.set(learn.pending.clone());
                }
            }
            return true;
        }
        false
    }

    pub fn handle(self, action: Action, dict: &mut PersonalDictionary, path: Option<&Path>) {
        if matches!(action, Action::RestoreRime) && self.rime_importing.get_untracked() {
            return;
        }
        self.notice.set(UiText::default());
        self.notice_ok.set(false);
        self.refresh_rime_status();
        if let Action::ImportRime(source) = action {
            if self.rime_importing.get_untracked() {
                return;
            }
            self.rime_importing.set(true);
            self.notice.set(UiText::new(|s| {
                s.pick(
                    "正在导入自定义 Rime 词库…",
                    "Importing the custom Rime dictionary…",
                )
                .into()
            }));
            thread::spawn(move || {
                let result = import_rime(&source);
                send(Message::Dictionary(Action::ImportRimeFinished(result)));
            });
            return;
        }
        if let Action::ImportRimeFinished(result) = action {
            self.rime_importing.set(false);
            match result {
                Ok(status) => {
                    self.rime_status.set(status);
                    self.notice_ok.set(true);
                    self.notice.set(UiText::new(|s| {
                        s.pick(
                            "已导入自定义 Rime 词库。茶米输入法会在导入文件变化后重新加载。",
                            "Imported the custom Rime dictionary. ChimeIn reloads after the imported files change.",
                        )
                        .into()
                    }));
                }
                Err(message) => {
                    self.rime_status.set(load_rime_status());
                    self.notice
                        .set(UiText::new(move |s| message.pick(s.is_zh()).to_owned()));
                }
            }
            return;
        }
        if matches!(action, Action::RestoreRime) {
            match restore_rime() {
                Ok(status) => {
                    self.rime_status.set(status);
                    self.notice_ok.set(true);
                    self.notice.set(UiText::new(|s| {
                        s.pick(
                            "已恢复内置 Apache-2.0 精简词库。",
                            "Restored the bundled Apache-2.0 slim dictionary.",
                        )
                        .into()
                    }));
                }
                Err(message) => {
                    self.notice
                        .set(UiText::new(move |s| message.pick(s.is_zh()).to_owned()));
                }
            }
            return;
        }
        let mut next = dict.clone();
        match action {
            Action::Preview(file) => {
                self.page.set(0);
                self.pending.set(None);
                self.preview_bytes.set(None);
                match read_preview(dict, &file) {
                    Ok((p, bytes)) => {
                        self.preview_bytes.set(Some(Arc::new(bytes)));
                        self.pending.set(Some(Arc::new(p)));
                    }
                    Err(_) => self.notice.set(UiText::new(|s| s.pick(
                        "无法导入。请选择非空 UTF-8 文本（最多 1 MiB、2000 行），个人词条总数不超过 1000。",
                        "Choose nonempty UTF-8 text up to 1 MiB and 2,000 lines. Limit 1,000 personal terms."
                    ).into())),
                }
                return;
            }
            Action::Cancel => {
                self.pending.set(None);
                self.preview_bytes.set(None);
                self.page.set(0);
                return;
            }
            Action::Confirm => {
                let Some(bytes) = self.preview_bytes.get_untracked() else {
                    return;
                };
                let Ok(preview) = dict.preview(&bytes) else {
                    self.pending.set(None);
                    self.preview_bytes.set(None);
                    return;
                };
                if preview.count(RowStatus::New) == 0 {
                    self.pending.set(Some(Arc::new(preview)));
                    return;
                }
                next = preview.merged;
            }
            Action::SetDeveloper(enabled) => next.developer_enabled = enabled,
            Action::Remove(id) => {
                if !next.remove(&id) {
                    return;
                }
            }
            Action::ImportRime(_)
            | Action::ImportRimeFinished(_)
            | Action::RestoreRime
            | Action::SetLearn(_)
            | Action::AcceptSuggestion { .. }
            | Action::DismissSuggestion { .. }
            | Action::ClearSuggestions => return,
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
            self.preview_bytes.set(None);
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
        let notice_ok = self.notice_ok.get();
        let rime_status = self.rime_status.get();
        let rime_importing = self.rime_importing.get();
        let suggestions = self.suggestions.get();
        let reviewing_import = pending.is_some();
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
                    .text_color(rgb(if notice_ok {
                        pal.status_local
                    } else {
                        pal.status_error
                    }))
                    .accessibility_live_region(|| nsh_core::LiveRegion::Polite),
            );
        }
        let privacy = s.pick(
            "听写仅在定稿时校正。获准的服务可收到校正后的文字，词典留在本机。",
            "Dictation corrections apply only to final text. Authorized services may receive corrected text. Your dictionary stays on this Mac.",
        );
        let mut rows = panel(pal);
        let total;
        let section: String;
        let mut options_group: Option<View> = None;
        if let Some(p) = pending {
            use RowStatus::*;
            section = s.pick("预览导入", "Preview import").to_owned();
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
            section = if s.is_zh() {
                format!("个人词条（{total}）")
            } else {
                format!("Personal Terms ({total})")
            };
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
            let dev_title = s.pick("内置开发术语", "Built-in Developer Terms");
            let learn_title = s.pick("根据改字建议新词", "Suggest Terms From Edits");
            let learn_hint = s.pick(
                "本机短时比对刚插入的文字，自动跳过密码框，确认后才加入词典。",
                "Compares recent edits in local memory, skips password fields, and asks before adding terms.",
            );
            options_group = Some(group(
                pal,
                s.pick("词条选项", "Dictionary Options"),
                panel(pal)
                    .child(row(
                        detail(pal, dev_title, description),
                        toggle(
                            pal,
                            dev_title,
                            move || self.developer_enabled.get(),
                            || false,
                            |want| send(Message::Dictionary(Action::SetDeveloper(want))),
                        ),
                    ))
                    .child(divider(pal))
                    .child(row(
                        detail(pal, learn_title, learn_hint),
                        toggle(
                            pal,
                            learn_title,
                            move || self.learn_enabled.get(),
                            || false,
                            |want| send(Message::Dictionary(Action::SetLearn(want))),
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
                    s.pick("导入词条…", "Import Terms…"),
                    move || mac::dialogs::choose_dictionary(s.is_zh()),
                ),
            ));
            for e in entries.into_iter().skip(index * PAGE).take(PAGE) {
                let mut forms = e.aliases.clone();
                forms.extend(e.voice_aliases.iter().cloned());
                let aliases = if forms.is_empty() {
                    s.pick("仅校正大小写", "Casing only").to_owned()
                } else {
                    format!("{} {}", s.pick("别名：", "Aliases:"), forms.join(", "))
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

        // 1. Personal Terms (or Import Preview) prominently on top
        content = content.child(group(pal, section, rows));

        // 2. Pending Suggestions (when present and not reviewing import)
        if !reviewing_import && !suggestions.is_empty() {
            let mut suggestion_rows = panel(pal);
            for (index, item) in suggestions.iter().enumerate() {
                let pair = if item.seen_count > 1 {
                    format!("{} → {} · {}", item.wrong, item.right, item.seen_count)
                } else {
                    format!("{} → {}", item.wrong, item.right)
                };
                let label_text = if item.source == SuggestionKind::TypingHabit {
                    format!("{pair} · {}", s.pick("拼音常打", "Frequently Typed"))
                } else {
                    pair
                };
                let wrong = item.wrong.clone();
                let right = item.right.clone();
                let dismiss_wrong = item.wrong.clone();
                let dismiss_right = item.right.clone();
                if index > 0 {
                    suggestion_rows = suggestion_rows.child(divider(pal));
                }
                suggestion_rows = suggestion_rows.child(row(
                    label(pal, label_text),
                    actions()
                        .child(action(
                            pal,
                            Primary,
                            s.pick("加入词典", "Add to Dictionary"),
                            move || {
                                send(Message::Dictionary(Action::AcceptSuggestion {
                                    wrong: wrong.clone(),
                                    right: right.clone(),
                                }))
                            },
                        ))
                        .child(action(
                            pal,
                            Secondary,
                            s.pick("忽略", "Dismiss"),
                            move || {
                                send(Message::Dictionary(Action::DismissSuggestion {
                                    wrong: dismiss_wrong.clone(),
                                    right: dismiss_right.clone(),
                                }))
                            },
                        )),
                ));
            }
            suggestion_rows = suggestion_rows.child(divider(pal)).child(row(
                note(
                    pal,
                    s.pick(
                        "忽略后不再提示同一组改字。",
                        "Dismissed pairs are not suggested again.",
                    ),
                ),
                action(
                    pal,
                    Secondary,
                    s.pick("清空建议", "Clear Suggestions"),
                    || send(Message::Dictionary(Action::ClearSuggestions)),
                ),
            ));
            let suggestion_heading = if s.is_zh() {
                format!("待确认（{}）", suggestions.len())
            } else {
                format!("Suggestions ({})", suggestions.len())
            };
            content = content.child(group(pal, suggestion_heading, suggestion_rows));
        }

        // 3. Dictionary Options (Built-in Developer Terms + Suggest Terms From Edits)
        if let Some(opts) = options_group {
            content = content.child(opts);
        }

        // 4. Pinyin Typing Dictionary (hidden during import preview to avoid unrelated actions)
        let imported = matches!(rime_status, PinyinDictionaryStatus::Custom { .. });
        let status_label = match &rime_status {
            PinyinDictionaryStatus::Bundled => s
                .pick(
                    "内置 Apache-2.0 精简词库",
                    "Built-in Apache-2.0 slim dictionary",
                )
                .to_owned(),
            PinyinDictionaryStatus::Custom { display_name } => {
                if s.is_zh() {
                    format!("自定义 Rime 词库 · {display_name}")
                } else {
                    format!("Custom Rime dictionary · {display_name}")
                }
            }
        };
        let rime_hint = s.pick(
            "ChimeIn 仅内置 Apache-2.0 精简词库，你可以自行导入本地 Rime 词库（如自定义 dict.yaml），所有词库仅保存在本机。",
            "ChimeIn ships only a slim Apache-2.0 dictionary. You can import a local Rime dictionary such as a custom dict.yaml. Dictionaries stay on this Mac.",
        );
        let rime_rows = panel(pal)
            .child(row(
                detail(pal, s.pick("当前词库", "Current dictionary"), status_label),
                actions()
                    .child(
                        action(
                            pal,
                            Secondary,
                            s.pick("导入 Rime 词库…", "Import Rime Dictionary…"),
                            move || mac::dialogs::choose_rime_dictionary(s.is_zh()),
                        )
                        .disabled(rime_importing),
                    )
                    .child(
                        action(
                            pal,
                            Secondary,
                            s.pick("恢复内置词库", "Restore Built-in Dictionary"),
                            || send(Message::Dictionary(Action::RestoreRime)),
                        )
                        .disabled(!imported || rime_importing),
                    ),
            ))
            .child(divider(pal))
            .child(row(note(pal, rime_hint), view()));
        if !reviewing_import {
            content = content.child(group(
                pal,
                s.pick("拼音输入词库", "Pinyin Typing Dictionary"),
                rime_rows,
            ));
        }

        scroll().flex_1().child(content.child(note(pal, privacy)))
    }
}
