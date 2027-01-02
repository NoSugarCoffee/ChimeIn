use crate::settings::*;
use crate::{mac::shortcuts, send, Message, Palette, Strings};
use chimein_core::settings::{Preferences, ShortcutBinding as Binding, ShortcutValidationError};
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
            Self::Hold => s.pick("按住说话", "Push to talk"),
            Self::Toggle => s.pick("免提听写", "Hands-free dictation"),
        }
    }

    fn clear_label(self, s: Strings) -> &'static str {
        match self {
            Self::Hold => s.pick("清除按住说话快捷键", "Clear push-to-talk shortcut"),
            Self::Toggle => s.pick("清除免提听写快捷键", "Clear hands-free dictation shortcut"),
        }
    }
}

pub enum Action {
    Begin(Mode),
    Preview(Binding),
    Commit(Result<Binding, ShortcutValidationError>),
    Clear(Mode),
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Error {
    UnsafeKey,
    Conflict,
    Reserved,
    InvalidCombination,
    Save,
}

impl From<ShortcutValidationError> for Error {
    fn from(value: ShortcutValidationError) -> Self {
        match value {
            ShortcutValidationError::UnsafeKey => Self::UnsafeKey,
            ShortcutValidationError::Reserved => Self::Reserved,
            ShortcutValidationError::InvalidCombination => Self::InvalidCombination,
            ShortcutValidationError::Conflict => Self::Conflict,
        }
    }
}

impl Error {
    fn label(self, s: Strings) -> &'static str {
        match self {
            Self::UnsafeKey => s.pick(
                "不能单独绑定打字键或仅 ⇧ 组合，请搭配 ⌃/⌥/⌘ 或使用修饰键组合。",
                "Bare typing keys or Shift-only chords can’t be bound. Add ⌃/⌥/⌘ or use a modifier combo.",
            ),
            Self::Conflict => s.pick(
                "另一种听写方式已使用相同或重叠的快捷键。",
                "The other dictation mode already uses this or an overlapping shortcut.",
            ),
            Self::Reserved => s.pick(
                "该按键或系统快捷键已保留，请换一个组合。",
                "That key or system shortcut is reserved. Try another.",
            ),
            Self::InvalidCombination => s.pick(
                "请使用单个修饰键、多修饰键组合、功能键或修饰键 + 按键。",
                "Use a modifier, multi-modifier combo, function key, or modifier + key.",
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
        let other = match mode {
            Mode::Hold => next.hands_free_shortcut.as_ref(),
            Mode::Toggle => next.hold_shortcut.as_ref(),
        };
        b.validate_binding_with(other).map_err(Error::from)?;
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
    hold: Signal<Option<Binding>>,
    toggle: Signal<Option<Binding>>,
    editing: Signal<Option<Mode>>,
    preview: Signal<Option<Binding>>,
    error: Signal<Option<(Mode, Error)>>,
}

impl Panel {
    pub fn new(prefs: &Preferences) -> Self {
        Self {
            hold: signal(prefs.hold_shortcut.clone()),
            toggle: signal(prefs.hands_free_shortcut.clone()),
            editing: signal(None),
            preview: signal(None),
            error: signal(None),
        }
    }

    pub fn bound(self) -> bool {
        self.hold.get().is_some() || self.toggle.get().is_some()
    }

    pub fn is_editing(self) -> bool {
        self.editing.get_untracked().is_some()
    }

    pub fn cancel(self) {
        if self.editing.get_untracked().is_some() {
            self.editing.set(None);
            self.preview.set(None);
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
                    self.preview.set(None);
                    self.editing.set(Some(mode));
                    shortcuts::record();
                }
                return;
            }
            Action::Cancel => return self.cancel(),
            Action::Preview(binding) => return self.preview.set(Some(binding)),
            Action::Clear(mode) => {
                self.cancel();
                (mode, None)
            }
            Action::Commit(result) => {
                let Some(mode) = self.editing.get_untracked() else {
                    return;
                };
                self.editing.set(None);
                self.preview.set(None);
                match result {
                    Ok(binding) => (mode, Some(binding)),
                    Err(err) => {
                        self.error.set(Some((mode, err.into())));
                        return;
                    }
                }
            }
        };
        match save(prefs, path, mode, binding) {
            Ok(()) => {
                self.error.set(None);
                shortcuts::apply(prefs);
                self.hold.set(prefs.hold_shortcut.clone());
                self.toggle.set(prefs.hands_free_shortcut.clone());
            }
            Err(reason) => self.error.set(Some((mode, reason))),
        }
    }

    pub fn render(self, s: Strings, pal: Palette, active: Signal<bool>) -> impl IntoElement {
        let entry = move |mode: Mode, saved: Signal<Option<Binding>>| {
            let title = mode.label(s);
            let recording = move || self.editing.get() == Some(mode);
            let value = move || {
                if recording() {
                    return self
                        .preview
                        .get()
                        .map(|b| b.display_label(s.locale))
                        .unwrap_or_else(|| s.pick("请按键…", "Press keys…").to_owned());
                }
                saved
                    .get()
                    .map(|b| b.display_label(s.locale))
                    .unwrap_or_else(|| s.set_shortcut().to_owned())
            };
            let clear = mode.clear_label(s);
            let keycap = action(pal, Key, value, move || {
                send(Message::Shortcut(Action::Begin(mode)))
            })
            .accessibility_label(move || Some(format!("{title}: {}", value()).into()))
            .accessibility_hint(s.pick(
                "按下修饰键松开保存，或按修饰键 + 按键立即保存，Esc 取消。",
                "Release modifiers to save, or press a modifier + key to save immediately. Escape cancels.",
            ))
            .disabled(move || active.get())
            .border_color(move || {
                rgb(if recording() {
                    pal.accent_primary
                } else {
                    pal.border_card
                })
            });
            let controls = actions()
                .child(when(
                    move || saved.get().is_some(),
                    move || {
                        action(pal, Danger, s.pick("清除", "Clear"), move || {
                            send(Message::Shortcut(Action::Clear(mode)))
                        })
                        .disabled(move || active.get())
                        .accessibility_label(clear)
                    },
                ))
                .child(keycap);
            row(label(pal, title), controls)
        };
        let instructions = s.pick(
            "支持单修饰键、多修饰键（如 ⌃+⌥）或组合键（如 ⌥+Space、F5）。Esc 取消。",
            "Supports single modifier, multi-modifier (e.g. ⌃+⌥), or chord (e.g. ⌥+Space, F5). Esc cancels.",
        );
        view()
            .child(entry(Mode::Hold, self.hold))
            .child(divider(pal))
            .child(entry(Mode::Toggle, self.toggle))
            .child(when(
                move || self.error.get().is_some() || self.editing.get().is_some(),
                move || {
                    note(pal, move || match self.error.get() {
                        Some((mode, error)) => format!("{} · {}", mode.label(s), error.label(s)),
                        None => instructions.to_owned(),
                    })
                    .accessibility_live_region(|| nsh_core::LiveRegion::Polite)
                    .text_color(move || {
                        rgb(if self.error.get().is_some() {
                            pal.status_error
                        } else {
                            pal.text_secondary
                        })
                    })
                    .pb_2()
                },
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimein_core::i18n::Locale;
    use chimein_core::settings::{MOD_CONTROL, MOD_OPTION, MOD_SHIFT};
    use std::fs;

    #[test]
    fn shortcut_mode_labels_use_push_to_talk_and_hands_free_copy() {
        let zh = Strings::new(Locale::ZhHans);
        let en = Strings::new(Locale::En);
        assert_eq!(Mode::Hold.label(zh), "按住说话");
        assert_eq!(Mode::Hold.label(en), "Push to talk");
        assert_eq!(Mode::Toggle.label(zh), "免提听写");
        assert_eq!(Mode::Toggle.label(en), "Hands-free dictation");
        assert_eq!(Mode::Hold.clear_label(zh), "清除按住说话快捷键");
        assert_eq!(Mode::Hold.clear_label(en), "Clear push-to-talk shortcut");
        assert_eq!(Mode::Toggle.clear_label(zh), "清除免提听写快捷键");
        assert_eq!(
            Mode::Toggle.clear_label(en),
            "Clear hands-free dictation shortcut"
        );
    }

    #[test]
    fn failed_edits_preserve_disk_and_active_preferences() {
        let dir = std::env::temp_dir().join(format!("chimein-shortcuts-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("preferences.json");
        let path = Some(file.as_path());
        let mut prefs = Preferences::default();
        let ctrl_opt = Binding::modifier_combo(MOD_CONTROL | MOD_OPTION).unwrap();
        let opt_space = Binding::chord(49, MOD_OPTION, None).unwrap();
        save(&mut prefs, path, Mode::Hold, Some(ctrl_opt.clone())).unwrap();
        save(&mut prefs, path, Mode::Toggle, Some(opt_space.clone())).unwrap();
        let original = prefs.clone();
        assert_eq!(
            save(&mut prefs, path, Mode::Toggle, Some(ctrl_opt.clone())),
            Err(Error::Conflict)
        );
        assert_eq!(
            save(
                &mut prefs,
                path,
                Mode::Hold,
                Some(Binding {
                    kind: chimein_core::settings::ShortcutKind::Chord,
                    key_code: 49,
                    modifier_mask: MOD_SHIFT,
                    side: None,
                    label: "⇧+Space".into(),
                })
            ),
            Err(Error::UnsafeKey)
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
