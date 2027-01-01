use std::{fs, path::Path, process::Command};
use tempfile::TempDir;

const MANIFEST: &str = "apps/macos/Cargo.toml";
const LOCK: &str = "apps/macos/Cargo.lock";
const APP: &str = "apps/macos/Info.plist";
const HELPER: &str = "apps/macos/InlineInfo.plist";
const LOG: &str = "CHANGELOG.md";

fn fixture() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(Command::new("git")
        .args(["init", "-q"])
        .current_dir(root)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("git")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "--allow-empty",
            "-qm",
            "baseline"
        ])
        .current_dir(root)
        .status()
        .unwrap()
        .success());
    fs::create_dir_all(root.join("apps/macos")).unwrap();
    fs::write(root.join(MANIFEST), "[package]\nname = \"chimein-macos\"\nversion = \"1.0.0\"\n[package.metadata.chimein]\nbuild = 7\nthrough = \"1111111111111111111111111111111111111111\"\n").unwrap();
    fs::write(root.join(LOCK), "[[package]]\nname = \"unrelated\"\nversion = \"1.0.0\"\n[[package]]\nname = \"chimein-macos\"\nversion = \"1.0.0\"\n").unwrap();
    for (path, id) in [
        (APP, "com.chimein.macos"),
        (HELPER, "com.chimein.inputmethod.Inline"),
    ] {
        fs::write(
            root.join(path),
            format!(
                r#"<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{id}</string>
<key>CFBundleShortVersionString</key><string>1.0.0</string>
<key>CFBundleVersion</key><string>7</string>
</dict></plist>"#
            ),
        )
        .unwrap();
    }
    fs::write(
        root.join(LOG),
        "# Test\n\n## Unreleased\n\n- Fix\n\n## 1.0.0\n\n- Initial\n",
    )
    .unwrap();
    dir
}

fn run(root: &Path, args: &[&str], success: bool) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_chimein-release"))
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert_eq!(out.status.success(), success, "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn replace(path: &Path, old: &str, new: &str) {
    let text = fs::read_to_string(path).unwrap();
    assert!(text.contains(old));
    fs::write(path, text.replace(old, new)).unwrap();
}

#[test]
fn promote_and_recheck_without_rewriting_other_packages() {
    let dir = fixture();
    let root = dir.path();
    run(root, &["check"], true);
    for (version, build) in [
        ("1.1.0-beta.2", 8),
        ("1.1.0-beta.10", 9),
        ("1.1.0-rc.1", 10),
        ("1.1.0", 11),
    ] {
        let result = run(root, &["set", version], true);
        assert!(result.contains(&format!("v{version} (macOS 1.1.0, build {build})")));
        assert_eq!(run(root, &["check"], true), result);
        run(root, &["set", version], false);
        replace(
            &root.join(LOG),
            "## Unreleased\n",
            "## Unreleased\n\n- Next\n",
        );
    }
    run(root, &["set", "1.1.0-rc.2"], false);
    assert!(fs::read_to_string(root.join(LOCK))
        .unwrap()
        .contains("unrelated\"\nversion = \"1.0.0\""));
}

#[test]
fn reject_drift_before_editing() {
    for (file, old, new) in [
        (LOCK, "1.0.0", "1.0.1"),
        (APP, "1.0.0", "1.0.1"),
        (HELPER, ">7<", ">8<"),
        (HELPER, "Inline", "Wrong"),
        (MANIFEST, "build = 7", "build = 0"),
        (LOG, "## 1.0.0", "## 1.0.1"),
    ] {
        let dir = fixture();
        let root = dir.path();
        replace(&root.join(file), old, new);
        let before = fs::read(root.join(MANIFEST)).unwrap();
        run(root, &["check"], false);
        run(root, &["set", "2.0.0"], false);
        assert_eq!(fs::read(root.join(MANIFEST)).unwrap(), before);
    }
}

#[test]
fn reject_invalid_or_nonadvancing_versions() {
    let dir = fixture();
    for bad in [
        "0.9.0",
        "1.0.0",
        "1.1",
        "v1.1.0",
        "01.1.0",
        "1.1.0+dev",
        "1.1.0-rc",
        "1.1.0-rc.0",
        "1.1.0-alpha.1",
        "1.1.0-beta.01",
    ] {
        run(dir.path(), &["set", bad], false);
    }
    run(dir.path(), &["check"], true);
}

#[test]
fn validate_proposed_tag_and_commit_without_credentials_or_tags() {
    let dir = fixture();
    let root = dir.path();
    run(root, &["set", "1.0.1-rc.1"], true);
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "-c",
        "core.hooksPath=/dev/null",
        "commit",
        "-qm",
        "fixture",
    ]);
    let head = git(&["rev-parse", "HEAD"]);
    let sha = head.trim();
    let tag = "v1.0.1-rc.1";
    let notes = run(root, &["notes", tag, sha], true);
    assert!(notes.contains(sha) && notes.contains("- Fix") && !notes.contains("- Initial"));
    assert_eq!(run(root, &["notes", tag, sha], true), notes);
    assert!(git(&["tag"]).is_empty() && git(&["status", "--porcelain"]).is_empty());
    for bad in ["1.0.1-rc.1", "v1.0.1", "v1.0.1-rc.2", "v*/../x"] {
        run(root, &["notes", bad, sha], false);
    }
    run(root, &["notes", tag, &"0".repeat(40)], false);
    run(root, &["notes", tag, "HEAD"], false);
    replace(&root.join(MANIFEST), "build = 8", "build = 7");
    for path in [APP, HELPER] {
        replace(&root.join(path), ">8<", ">7<");
    }
    run(root, &["check", sha], false);
}
