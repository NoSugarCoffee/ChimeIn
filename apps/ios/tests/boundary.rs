// This test runs on Linux before any vendored iOS dependencies are available.
use std::{fs, path::Path};

fn assert_match_heads_release_mut_borrows(src: &str) {
    let mut rest = src;
    while let Some(at) = rest.find("match ") {
        let after = &rest[at + "match ".len()..];
        let end = after
            .find('{')
            .expect("keyboard match expressions end with a block");
        let head = &after[..end];
        assert!(
            !head.contains("borrow_mut()"),
            "a match must not keep borrow_mut alive across its arms: {head}"
        );
        rest = &after[end + 1..];
    }
}

#[test]
fn project_instructions_keep_the_platform_decision() {
    let guide = include_str!("../../../AGENTS.md");
    assert!(guide.contains("## Implementation language across platforms"));
    let section = guide
        .split("## Implementation language across platforms")
        .nth(1)
        .unwrap()
        .split("\n## ")
        .next()
        .unwrap();
    for term in ["Rust", "NSH", "bindings", "adapter", "verification"] {
        assert!(
            section.contains(term),
            "restore the {term} decision in AGENTS.md"
        );
    }
}

#[test]
fn swift_is_confined_to_reviewed_system_adapters() {
    fn visit(root: &Path, dir: &Path) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                if !matches!(
                    entry.file_name().to_str(),
                    Some("vendor" | "target" | "build")
                ) {
                    visit(root, &path);
                }
            } else if path.extension().is_some_and(|ext| ext == "swift") {
                let text = fs::read_to_string(&path).unwrap();
                let required = match path.strip_prefix(root).unwrap().to_str().unwrap() {
                    "main.swift" => "Activity<Recording>",
                    "Control/Intents.swift" => "AudioRecordingIntent",
                    "Control/Widgets.swift" => "WidgetBundle",
                    _ => panic!("Document the required system API and test before adding {path:?}"),
                };
                assert!(text.contains(required), "review the adapter for {required}");
                for token in [
                    "import UIKit",
                    "import AVFAudio",
                    "FileManager",
                    "JSONEncoder",
                    "JSONDecoder",
                    "Timer.",
                    "UIPasteboard",
                    "UserDefaults",
                ] {
                    assert!(!text.contains(token), "keep {token} in Rust ({path:?})");
                }
            }
        }
    }
    let source = Path::new(".").join(file!());
    let root = source.parent().unwrap().parent().unwrap();
    visit(root, root);
}

#[test]
fn keyboard_stays_free_of_asr_and_requests_open_access_for_local_ipc() {
    let cargo = include_str!("../Cargo.toml");
    let keyboard = cargo
        .split("keyboard = [")
        .nth(1)
        .unwrap()
        .split(']')
        .next()
        .unwrap();
    assert!(
        !keyboard.contains("transcribe-cpp"),
        "keyboard must not link transcribe.cpp"
    );
    let plist = include_str!("../Keyboard/Info.plist");
    assert!(plist.contains("<key>RequestsOpenAccess</key><true/>"));
    let package = include_str!("../package.sh");
    assert!(
        !package.contains("cp -cL \"$source_model\""),
        "the host app must not bundle ASR weights"
    );
    assert!(package.contains("crates/chimein-rime/data/pinyin_simp.dict.yaml"));
    let keyboard_src = include_str!("../src/keyboard.rs");
    assert!(keyboard_src.contains("needsInputModeSwitchKey"));
    // A non-optional msg_send would still satisfy a bare selector check and abort on nil.
    assert!(
        keyboard_src.contains(
            "let identifier: Option<Retained<NSUUID>> = unsafe { msg_send![&*p, documentIdentifier] };"
        ) && keyboard_src.contains("let identifier = identifier?;"),
        "documentIdentifier must be read as an optional value and treated as absent when nil"
    );
    assert!(
        !keyboard_src.contains("p.documentIdentifier()"),
        "a non-null documentIdentifier read aborts when UIKit returns nil"
    );
    assert!(
        !keyboard_src.contains("let identifier: Retained<NSUUID>"),
        "a non-optional documentIdentifier binding aborts when UIKit returns nil"
    );
    // Bind the result first so the RefMut temporary ends before a match arm borrows again.
    assert!(
        keyboard_src
            .contains("let cleanup = self.ivars().marked.borrow_mut().on_selection_changed();")
            && keyboard_src
                .contains("let cleanup = self.ivars().marked.borrow_mut().on_focus_lost();"),
        "release marked.borrow_mut before matching cleanup"
    );
    assert!(
        keyboard_src
            .contains("let layout_action = self.ivars().layout.borrow_mut().apply_control(label);"),
        "release layout.borrow_mut before matching layout_action"
    );
    assert_match_heads_release_mut_borrows(keyboard_src);
    assert!(keyboard_src.contains("setMarkedText_selectedRange"));
    assert!(keyboard_src.contains("chimeSpaceDown:withEvent:"));
    assert!(keyboard_src.contains("mic.fill"));
    assert!(keyboard_src.contains("space_key_copy(chinese, listening, cancel_armed)"));
    assert!(keyboard_src.contains("copy.accessibility_label"));
    assert!(
        !keyboard_src.contains("空格，长按说话"),
        "Space VoiceOver must not stay on the idle label while dictation is active"
    );
    let space_src = include_str!("../src/space.rs");
    assert!(space_src.contains("空格 · 长按语音"));
    assert!(space_src.contains("Space · Hold to speak"));
    assert!(space_src.contains("空格，长按说话"));
    assert!(space_src.contains("Space, hold to speak"));
    assert!(space_src.contains("松手结束 · 上滑取消"));
    assert!(space_src.contains("Release to finish · Slide up to cancel"));
    assert!(space_src.contains("松手取消"));
    assert!(space_src.contains("Release to cancel"));
    assert!(keyboard_src.contains("长按空格说话"));
    assert!(keyboard_src.contains("Hold Space to speak"));
    assert!(!keyboard_src.contains("点按顶部语音键开始听写"));
    assert!(!keyboard_src.contains("Tap the voice key to dictate"));
    assert!(!keyboard_src.contains("s.strip.addArrangedSubview(&s.voice)"));
    assert!(keyboard_src.contains("warm::voice_session_url(request_id)"));
    assert!(keyboard_src.contains("openURL:options:completionHandler:"));
    assert!(keyboard_src.contains("nextResponder"));
    assert!(keyboard_src.contains("respondsToSelector"));
    assert!(keyboard_src.contains("isKindOfClass"));
    assert!(keyboard_src.contains("UISceneOpenExternalURLOptions"));
    assert!(keyboard_src.contains("请在系统设置中开启完全访问"));
    assert!(keyboard_src.contains("无法打开茶米输入法"));
    assert!(keyboard_src.contains("正在打开茶米输入法以开启免跳转语音"));
    assert!(
        !keyboard_src.contains("openURL_completionHandler"),
        "keyboard extensions must not open the host through NSExtensionContext"
    );
    assert!(!keyboard_src.contains("正在打开 ChimeIn"));
    assert!(!keyboard_src.contains("transcribe"));
    assert!(!keyboard_src.contains("WKWebView"));
    let layout = include_str!("../src/layout.rs");
    assert!(layout.contains("中/英"));
    assert!(layout.contains("needs_globe"));
}

#[test]
fn warm_session_stays_on_the_host_and_rejects_open_urls() {
    let host = include_str!("../Info.plist");
    assert!(host.contains("<key>UIBackgroundModes</key><array><string>audio</string></array>"));
    assert!(host.contains("<string>chimein</string>"));
    assert!(host.contains("<string>com.chimein.ios</string>"));
    assert!(host.contains("LSHasLocalizedDisplayName"));
    let keyboard = include_str!("../Keyboard/Info.plist");
    assert!(!keyboard.contains("UIBackgroundModes"));
    assert!(!keyboard.contains("CFBundleURLTypes"));
    assert!(keyboard.contains("<string>com.chimein.ios.keyboard</string>"));
    assert!(keyboard.contains("zh-Hans"));
    let control = include_str!("../Control/Info.plist");
    assert!(control.contains("<string>com.chimein.ios.control</string>"));
    assert!(control.contains("zh-Hans"));
    assert_eq!(
        include_str!("../zh-Hans.lproj/InfoPlist.strings")
            .lines()
            .find(|line| line.starts_with("\"CFBundleDisplayName\""))
            .unwrap(),
        "\"CFBundleDisplayName\" = \"茶米输入法\";"
    );
    assert!(include_str!("../en.lproj/InfoPlist.strings")
        .contains("\"CFBundleDisplayName\" = \"ChimeIn\";"));
    assert!(include_str!("../Keyboard/zh-Hans.lproj/InfoPlist.strings")
        .contains("\"CFBundleDisplayName\" = \"茶米输入法\";"));
    assert!(include_str!("../Control/zh-Hans.lproj/InfoPlist.strings")
        .contains("\"CFBundleDisplayName\" = \"茶米输入法\";"));
    let package = include_str!("../package.sh");
    assert!(package.contains("copy_localizations \"$keyboard\" Keyboard"));
    assert!(package.contains("copy_localizations \"$control\" Control"));
    let host_src = include_str!("../src/app.rs");
    assert!(host_src.contains(".url_schemes([\"chimein\"])"));
    assert!(host_src.contains("next_url_scheme_open"));
    assert!(host_src.contains("warm_host::note_open_url"));
    let warm_host = include_str!("../src/warm_host.rs");
    assert!(warm_host.contains("parse_voice_session_url"));
    assert!(warm_host.contains("note_launch_options"));
    let cargo = include_str!("../Cargo.toml");
    let keyboard_feature = cargo
        .split("keyboard = [")
        .nth(1)
        .unwrap()
        .split(']')
        .next()
        .unwrap();
    for banned in ["transcribe-cpp", "nsh-core", "nsh-platform-ios"] {
        assert!(
            !keyboard_feature.contains(banned),
            "keyboard must not enable {banned}"
        );
    }
    let warm = include_str!("../src/warm.rs");
    assert!(warm.contains("chimein://voice-session"));
    assert!(warm.contains("only voice-session is accepted"));
    assert!(warm.contains("pub fn standby_captures_pcm(capturing: bool) -> bool"));
    assert!(warm_host.contains("standby_captures_pcm(CAPTURING.load"));
    assert!(warm_host.contains(".append(pcm.as_ref())"));
}

#[test]
fn host_launch_does_not_compile_rime_on_the_main_thread() {
    let host = include_str!("../src/app.rs");
    let launch = host
        .split("extern \"C\" fn launch_chimein()")
        .nth(1)
        .unwrap()
        .split("fn tr(")
        .next()
        .unwrap();
    assert!(
        !launch.contains("prepare_host();"),
        "launch_chimein must not compile or copy Rime dictionaries on the UI thread"
    );
    assert!(
        launch.contains("thread::spawn") || launch.contains("start_host_deploy"),
        "dictionary deployment must start off the main thread before the event loop"
    );
    assert!(
        host.contains("if shared.get_untracked() >= 0 && remaining != shared.get_untracked()"),
        "the one-second poll must not rewrite unchanged countdown signals"
    );
    assert!(
        host.contains("if pending != voice_request.get_untracked()"),
        "the one-second poll must not rewrite an unchanged keyboard voice request"
    );
    assert!(
        host.contains("if next_warm != warm.get_untracked()"),
        "the one-second poll must not rewrite an unchanged warm-session flag"
    );
    let retry = host
        .split("Event::Tap => {")
        .nth(1)
        .unwrap()
        .split("Action::Wait")
        .next()
        .unwrap();
    assert!(
        !retry.contains("prepare_host();"),
        "the setup retry button must not run deployment on the UI thread"
    );
}

#[test]
fn keyboard_releases_rime_before_the_extension_can_suspend() {
    let keyboard = include_str!("../src/keyboard.rs");
    let disappear = keyboard
        .split("fn disappear(&self, animated: bool)")
        .nth(1)
        .unwrap()
        .split("fn traits_changed")
        .next()
        .unwrap();
    assert!(
        disappear.contains("close_rime"),
        "the keyboard must drop its Rime session before iOS suspends the extension"
    );
    let refresh = keyboard
        .split("fn refresh(&self)")
        .nth(1)
        .unwrap()
        .split("fn refresh_page_accessibility")
        .next()
        .unwrap();
    assert!(
        refresh.contains("open_shared_ime"),
        "the keyboard must reopen Rime after the host finishes publishing artifacts"
    );
}

#[test]
fn control_extension_enters_through_nsextension_main() {
    let package = include_str!("../package.sh");
    let control_link = package
        .split("prepare_bundle \"$control\"")
        .nth(1)
        .unwrap()
        .split("sign_bundle \"$control\"")
        .next()
        .unwrap();
    assert!(
        control_link.contains("_NSExtensionMain"),
        "the WidgetKit control must enter through _NSExtensionMain so ExtensionFoundation can bootstrap"
    );
}
