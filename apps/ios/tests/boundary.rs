// This test runs on Linux before any vendored iOS dependencies are available.
use std::{fs, path::Path};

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
    assert!(keyboard_src.contains("setMarkedText_selectedRange"));
    assert!(!keyboard_src.contains("transcribe"));
    let layout = include_str!("../src/layout.rs");
    assert!(layout.contains("中/英"));
    assert!(layout.contains("needs_globe"));
}
