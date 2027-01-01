use crate::{mac::shortcuts, send, Message, Palette, Strings};
use chimein_core::settings::{Preferences, ShortcutBinding as Binding};
use nsh_base::button;
use nsh_core::prelude::*;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Hold,
    Toggle,
}

impl Mode {
    fn label(self, s: Strings) -> &'static str {
        match self {
            Self::Hold => s.pick("按住说话", "Hold to speak"),
            Self::Toggle => s.pick("按键切换", "Toggle dictation"),
        }
    }
}

pub enum Action {
    Begin(Mode),
    Preview(String),
    Release(Option<Binding>),
    Clear(Mode),
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Error {
    Unsupported,
    Conflict,
    Reserved,
    Save,
}

impl Error {
    fn label(self, s: Strings) -> &'static str {
        match self {
            Self::Unsupported => s.pick(
                "请用单个修饰键、功能键或组合键，避免影响打字。",
                "Use a modifier, function key or chord that won’t interrupt typing.",
            ),
            Self::Conflict => s.pick(
                "另一种听写方式已使用这个快捷键。",
                "The other dictation mode already uses this shortcut.",
            ),
            Self::Reserved => s.pick(
                "该按键或组合键已保留，请换一个。",
                "That key or combination is reserved. Try another.",
            ),
            Self::Save => s.pick(
                "保存失败。请检查设置文件是否可写。",
                "Couldn’t save. Check that preferences are writable.",
            ),
        }
    }
}

fn save(
    prefs: &mut Preferences,
    path: Option<&Path>,
    mode: Mode,
    binding: Option<Binding>,
) -> Result<(), Error> {
    let mut next = prefs.clone();
    if let Some(b) = &binding {
        b.validate().map_err(|_| Error::Reserved)?;
    }
    match mode {
        Mode::Hold => next.set_hold_shortcut(binding),
        Mode::Toggle => next.set_hands_free_shortcut(binding),
    }
    .map_err(|_| Error::Conflict)?;
    next.save_atomic(path.ok_or(Error::Save)?)
        .map_err(|_| Error::Save)?;
    *prefs = next;
    Ok(())
}

#[derive(Clone, Copy)]
pub struct Panel {
    hold: Signal<Option<String>>,
    toggle: Signal<Option<String>>,
    editing: Signal<Option<Mode>>,
    preview: Signal<String>,
    error: Signal<Option<(Mode, Error)>>,
}

impl Panel {
    pub fn new(prefs: &Preferences) -> Self {
        Self {
            hold: signal(prefs.hold_shortcut.as_ref().map(|b| b.label.clone())),
            toggle: signal(prefs.hands_free_shortcut.as_ref().map(|b| b.label.clone())),
            editing: signal(None),
            preview: signal(String::new()),
            error: signal(None),
        }
    }

    pub fn bound(self) -> bool {
        self.hold.get().is_some() || self.toggle.get().is_some()
    }

    pub fn cancel(self) {
        if self.editing.get_untracked().is_some() {
            self.editing.set(None);
            shortcuts::cancel_recording();
        }
    }

    pub fn handle(self, action: Action, prefs: &mut Preferences, path: Option<&Path>) {
        let (mode, binding) = match action {
            Action::Begin(mode) => {
                self.error.set(None);
                if self.editing.get_untracked() == Some(mode) {
                    self.cancel();
                } else {
                    self.preview.set(String::new());
                    self.editing.set(Some(mode));
                    shortcuts::record();
                }
                return;
            }
            Action::Cancel => return self.cancel(),
            Action::Preview(label) => return self.preview.set(label),
            Action::Clear(mode) => {
                self.cancel();
                (mode, None)
            }
            Action::Release(binding) => {
                let Some(mode) = self.editing.get_untracked() else {
                    return;
                };
                self.editing.set(None);
                let Some(binding) = binding else {
                    self.error.set(Some((mode, Error::Unsupported)));
                    return;
                };
                (mode, Some(binding))
            }
        };
        match save(prefs, path, mode, binding) {
            Ok(()) => {
                self.error.set(None);
                shortcuts::apply(prefs);
                self.hold
                    .set(prefs.hold_shortcut.as_ref().map(|b| b.label.clone()));
                self.toggle
                    .set(prefs.hands_free_shortcut.as_ref().map(|b| b.label.clone()));
            }
            Err(reason) => self.error.set(Some((mode, reason))),
        }
    }

    pub fn render(self, s: Strings, pal: Palette, active: Signal<bool>) -> impl IntoElement {
        let row = move |mode: Mode, saved: Signal<Option<String>>| {
            let title = mode.label(s);
            let recording = move || self.editing.get() == Some(mode);
            let value = move || {
                let label = if recording() {
                    let label = self.preview.get();
                    if label.is_empty() {
                        return s.pick("请按键…", "Press keys…").to_owned();
                    }
                    label
                } else {
                    saved.get().unwrap_or_else(|| s.set_shortcut().to_owned())
                };
                if s.is_zh() {
                    label.replace("Left ", "左 ").replace("Right ", "右 ")
                } else {
                    label
                }
            };
            let clear = match mode {
                Mode::Hold => s.pick("清除按住说话快捷键", "Clear hold shortcut"),
                Mode::Toggle => s.pick("清除按键切换快捷键", "Clear toggle shortcut"),
            };
            let keycap = button()
                .on_press(move || send(Message::Shortcut(Action::Begin(mode))))
                .accessibility_label(move || Some(format!("{title}: {}", value()).into()))
                .accessibility_hint(s.pick(
                    "按下并松开快捷键以保存，Esc 取消。",
                    "Press and release a shortcut to save. Escape cancels.",
                ))
                .disabled(move || active.get())
                .disabled_style(|st| st.opacity(0.55))
                .px_3()
                .py_1()
                .rounded_lg()
                .border_1()
                .border_color(move || {
                    rgb(if recording() {
                        pal.accent_primary
                    } else {
                        pal.border_subtle
                    })
                })
                .bg(move || {
                    rgb(if recording() {
                        pal.accent_tonal
                    } else {
                        pal.surface_container_high
                    })
                })
                .focus_visible(|st| st.border_color(rgb(pal.accent_primary)))
                .child(
                    text(value)
                        .font_family("Menlo")
                        .text_size(px(12.0))
                        .text_color(rgb(pal.accent_on_tonal)),
                );
            let controls = view()
                .flex_row()
                .items_center()
                .gap_1()
                .child(keycap)
                .child(dynamic(move || {
                    if saved.get().is_none() {
                        return view().into_element();
                    }
                    button()
                        .on_press(move || send(Message::Shortcut(Action::Clear(mode))))
                        .disabled(move || active.get())
                        .accessibility_label(clear)
                        .px_2()
                        .py_1()
                        .rounded_lg()
                        .focus_visible(|st| st.border_1().border_color(rgb(pal.accent_primary)))
                        .child(
                            text("×")
                                .text_size(px(16.))
                                .text_color(rgb(pal.text_secondary)),
                        )
                        .into_element()
                }));
            view()
                .flex_row()
                .flex_wrap()
                .gap_1()
                .items_center()
                .justify_between()
                .child(
                    text(title)
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(pal.text_primary)),
                )
                .child(controls)
        };
        view()
            .gap_2()
            .child(row(Mode::Hold, self.hold))
            .child(dynamic(move || {
                if self.toggle.get().is_some() || self.editing.get() == Some(Mode::Toggle) {
                    return row(Mode::Toggle, self.toggle).into_element();
                }
                let title = Mode::Toggle.label(s);
                view().flex_row().child(button()
                    .on_press(|| send(Message::Shortcut(Action::Begin(Mode::Toggle))))
                    .disabled(move || active.get())
                    .accessibility_label(move || Some(format!("{title}: {}", s.set_shortcut()).into()))
                    .focus_visible(|st| st.border_1().border_color(rgb(pal.accent_primary)))
                    .child(text(s.pick("设置按键切换…", "Set toggle shortcut…"))
                        .text_size(px(12.5)).text_color(rgb(pal.accent_primary)))).into_element()
            }))
            .child(when(
                move || self.error.get().is_some() || self.editing.get().is_some(),
                move || text(move || match self.error.get() {
                    Some((mode, error)) => format!("{} · {}", mode.label(s), error.label(s)),
                    None => s.pick(
                        "松开保存，Esc 取消。请自行检查与其他应用的冲突。若 Fn 无响应，请换键。",
                        "Release to save, Esc to cancel. Check other apps for conflicts. If Fn doesn’t respond, try another key.",
                    ).to_owned()
                }).accessibility_live_region(|| nsh_core::LiveRegion::Polite)
                  .text_size(px(12.))
                  .text_color(move || rgb(if self.error.get().is_some(){pal.status_error}else{pal.text_secondary})),
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn failed_edits_preserve_disk_and_active_preferences() {
        let dir = std::env::temp_dir().join(format!("chimein-shortcuts-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("preferences.json");
        let path = Some(file.as_path());
        let mut prefs = Preferences::default();
        save(&mut prefs, path, Mode::Hold, Some(Binding::left_shift())).unwrap();
        save(&mut prefs, path, Mode::Toggle, Some(Binding::right_shift())).unwrap();
        let original = prefs.clone();
        assert_eq!(
            save(&mut prefs, path, Mode::Toggle, Some(Binding::left_shift())),
            Err(Error::Conflict)
        );
        assert_eq!(save(&mut prefs, None, Mode::Hold, None), Err(Error::Save));
        fs::create_dir(file.with_extension("json.tmp")).unwrap();
        assert_eq!(
            save(&mut prefs, path, Mode::Hold, Some(Binding::fn_key())),
            Err(Error::Save)
        );
        assert_eq!(save(&mut prefs, path, Mode::Toggle, None), Err(Error::Save));
        assert_eq!(prefs, original);
        assert_eq!(Preferences::load(&file).unwrap(), original);
        fs::remove_dir(file.with_extension("json.tmp")).unwrap();
        save(&mut prefs, path, Mode::Hold, None).unwrap();
        assert!(prefs.hold_shortcut.is_none());
        assert_eq!(prefs.hands_free_shortcut, original.hands_free_shortcut);
        assert_eq!(Preferences::load(&file).unwrap(), prefs);
        fs::remove_dir_all(dir).unwrap();
    }
}
