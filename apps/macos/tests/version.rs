use std::process::Command;

#[test]
fn version_reports_the_macos_package_semver() {
    let output = Command::new(env!("CARGO_BIN_EXE_chimein"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        output.stdout,
        concat!("ChimeIn ", env!("CARGO_PKG_VERSION"), "\n").as_bytes()
    );
}
