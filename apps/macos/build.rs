use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=swift");
    std::fs::create_dir_all("out").expect("create out directory");

    let status = Command::new("swiftc")
        .args([
            "-swift-version",
            "5",
            "-O",
            "-emit-library",
            "-parse-as-library",
            "swift/Shell.swift",
            "swift/Composition.swift",
            "swift/Practice.swift",
            "swift/Target.swift",
            "swift/Delivery.swift",
            "swift/Wire.swift",
            "-o",
            "out/libChimeInShell.dylib",
            "-Xlinker",
            "-install_name",
            "-Xlinker",
            "@rpath/libChimeInShell.dylib",
        ])
        .status()
        .expect("invoke swiftc");
    assert!(status.success(), "Swift PlatformShell compilation failed");

    println!(
        "cargo:rustc-link-search=native={}/out",
        env!("CARGO_MANIFEST_DIR")
    );
    println!("cargo:rustc-link-lib=dylib=ChimeInShell");
    println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path/../Frameworks");
    println!("cargo:rustc-link-arg=-Wl,-rpath,{}/out", env!("CARGO_MANIFEST_DIR"));
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}
