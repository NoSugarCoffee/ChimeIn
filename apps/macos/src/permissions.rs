use chimein_core::i18n::Strings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MicAccess {
    Granted,
    NotAsked,
    Denied,
    Restricted,
    Unknown,
}

impl MicAccess {
    pub fn label(self, s: Strings) -> &'static str {
        match self {
            Self::Granted => s.pick("已授权", "Granted"),
            Self::NotAsked => s.pick("尚未请求", "Not Requested"),
            Self::Denied => s.pick("未授权", "Not Granted"),
            Self::Restricted => s.pick("受限制", "Restricted"),
            Self::Unknown => s.pick("未知", "Unknown"),
        }
    }
}

pub fn ax_label(ax: Option<bool>, s: Strings) -> &'static str {
    match ax {
        Some(true) => s.pick("已授权", "Granted"),
        Some(false) => s.pick("未授权", "Not Granted"),
        None => s.pick("未知", "Unknown"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Permissions {
    pub mic: MicAccess,
    pub ax: Option<bool>,
}

impl Permissions {
    pub fn read() -> Self {
        Self {
            mic: chimein_macos::boundary(MicAccess::Unknown, || crate::mac::mic_permission(false)),
            ax: chimein_macos::boundary(None, || Some(crate::mac::ax::trusted())),
        }
    }

    pub fn granted(self) -> bool {
        self.mic == MicAccess::Granted && self.ax == Some(true)
    }

    fn guidance(self, s: Strings) -> &'static str {
        match (self.mic, self.ax) {
            (MicAccess::Unknown, _) | (_, None) => {
                s.pick("状态未知，请重试", "Status unknown. Try again.")
            }
            (MicAccess::Restricted, _) => s.pick(
                "麦克风受限，请联系管理员",
                "Microphone restricted. Contact your administrator.",
            ),
            (MicAccess::NotAsked, _) => s.pick(
                "在「听写」的「试说一句」旁点「开始」以请求麦克风权限",
                "In Dictation, click Start next to Try Dictation to request microphone access.",
            ),
            (MicAccess::Denied, Some(false)) => s.pick(
                "请在系统设置中开启两项权限",
                "Allow both permissions in System Settings.",
            ),
            (MicAccess::Denied, Some(true)) => s.pick(
                "请在系统设置中开启麦克风",
                "Allow microphone access in System Settings.",
            ),
            (MicAccess::Granted, Some(false)) => s.pick(
                "请在系统设置中开启辅助功能",
                "Allow Accessibility in System Settings.",
            ),
            (MicAccess::Granted, Some(true)) => {
                s.pick("两项权限均已授权", "Both permissions granted")
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PermissionCheck {
    pub permissions: Permissions,
    generation: u64,
    recent: u64,
}

impl PermissionCheck {
    pub fn new(permissions: Permissions) -> Self {
        Self {
            permissions,
            generation: 0,
            recent: 0,
        }
    }

    pub fn recheck(&mut self, read: impl FnOnce() -> Permissions) -> u64 {
        self.permissions = read();
        self.generation += 1;
        self.recent += 1;
        self.generation
    }

    pub fn set_mic(&mut self, mic: MicAccess) {
        self.permissions.mic = mic;
        self.recent = 0;
    }

    pub fn set_ax(&mut self, trusted: bool) {
        self.permissions.ax = Some(trusted);
        self.recent = 0;
    }

    pub fn expire(&mut self, generation: u64) {
        if generation == self.generation {
            self.recent = 0;
        }
    }

    pub fn notice(self, s: Strings) -> String {
        if self.recent == 0 {
            return String::new();
        }
        let checked = if self.permissions.mic == MicAccess::Unknown || self.permissions.ax.is_none()
        {
            s.pick("检查未完成", "Check incomplete")
        } else {
            s.pick("刚刚检查", "Just checked")
        };
        let count = if self.recent > 1 {
            format!(" ({})", self.recent)
        } else {
            String::new()
        };
        format!("{checked}{count} · {}", self.permissions.guidance(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimein_core::i18n::Locale;

    const EN: Strings = Strings::new(Locale::En);
    const ZH: Strings = Strings::new(Locale::ZhHans);
    const GRANTED: Permissions = Permissions {
        mic: MicAccess::Granted,
        ax: Some(true),
    };
    const DENIED: Permissions = Permissions {
        mic: MicAccess::Denied,
        ax: Some(false),
    };

    #[test]
    fn unchanged_results_repeat_and_only_the_latest_timer_can_clear_feedback() {
        for (permissions, expected) in [
            (GRANTED, "Both permissions granted"),
            (DENIED, "Allow both permissions in System Settings."),
        ] {
            let mut state = PermissionCheck::new(permissions);
            let mut calls = 0;
            let mut read = || {
                calls += 1;
                permissions
            };
            assert!(state.notice(EN).is_empty());
            let first = state.recheck(&mut read);
            assert_eq!(state.notice(EN), format!("Just checked · {expected}"));
            let second = state.recheck(&mut read);
            assert_eq!(calls, 2);
            state.expire(first);
            assert_eq!(state.notice(EN), format!("Just checked (2) · {expected}"));
            state.expire(second);
            assert!(state.notice(EN).is_empty());
            assert_eq!(state.permissions, permissions);
        }
    }

    #[test]
    fn fresh_results_replace_both_rows_and_external_events_clear_the_notice() {
        let mut state = PermissionCheck::new(DENIED);
        state.recheck(|| GRANTED);
        assert_eq!(state.permissions, GRANTED);
        assert_eq!(state.notice(ZH), "刚刚检查 · 两项权限均已授权");
        state.set_ax(false);
        assert!(state.notice(ZH).is_empty());
        state.recheck(|| DENIED);
        assert_eq!(state.permissions, DENIED);
        assert!(state.notice(ZH).contains("开启两项权限"));
        state.set_mic(MicAccess::Granted);
        assert!(state.notice(EN).is_empty());
    }

    #[test]
    fn missing_or_unknown_access_never_claims_success() {
        for (mic, ax, hint, zh) in [
            (
                MicAccess::Granted,
                Some(false),
                "Allow Accessibility",
                "开启辅助功能",
            ),
            (
                MicAccess::Denied,
                Some(true),
                "Allow microphone",
                "开启麦克风",
            ),
            (MicAccess::NotAsked, Some(true), "Try Dictation", "试说一句"),
            (MicAccess::Restricted, Some(true), "administrator", "管理员"),
            (MicAccess::Unknown, Some(true), "Try again", "重试"),
            (MicAccess::Granted, None, "Try again", "重试"),
        ] {
            let mut state = PermissionCheck::new(GRANTED);
            state.recheck(|| Permissions { mic, ax });
            assert!(!state.permissions.granted());
            assert!(state.notice(EN).contains(hint));
            assert!(state.notice(ZH).contains(zh));
            assert!(!state.notice(EN).contains("granted"));
            assert!(!state.notice(ZH).contains("均已授权"));
        }
    }

    #[test]
    fn microphone_and_accessibility_labels_are_unified_for_granted_and_missing() {
        assert_eq!(MicAccess::Granted.label(ZH), "已授权");
        assert_eq!(ax_label(Some(true), ZH), "已授权");
        assert_eq!(MicAccess::Granted.label(EN), "Granted");
        assert_eq!(ax_label(Some(true), EN), "Granted");
        assert_eq!(MicAccess::Denied.label(ZH), "未授权");
        assert_eq!(ax_label(Some(false), ZH), "未授权");
        assert_eq!(MicAccess::Denied.label(EN), "Not Granted");
        assert_eq!(ax_label(Some(false), EN), "Not Granted");
    }
}
