use std::{
    env,
    path::{Path, PathBuf},
};

fn main() {
    println!("cargo:rerun-if-env-changed=CHIMEIN_RIME_IOS_LIB_DIR");
    println!("cargo:rerun-if-env-changed=CHIMEIN_RIME_LIB_DIR");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(chimein_rime_linked)");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));

    if target_os == "ios" {
        if let Some(lib_dir) = ios_lib_dir(&manifest_dir) {
            link_ios_static(&lib_dir);
        }
        return;
    }

    if let Some(lib_dir) = host_lib_dir(&manifest_dir) {
        println!("cargo:rustc-cfg=chimein_rime_linked");
        println!("cargo:rustc-link-search=native={}", lib_dir.display());
        println!("cargo:rustc-link-lib=dylib=rime");
        if matches!(target_os.as_str(), "macos" | "linux") {
            println!("cargo:rustc-link-arg=-Wl,-rpath,{}", lib_dir.display());
        }
    }
}

fn ios_lib_dir(manifest_dir: &Path) -> Option<PathBuf> {
    if let Some(dir) = env::var_os("CHIMEIN_RIME_IOS_LIB_DIR") {
        let path = PathBuf::from(dir);
        if path.join("librime.a").is_file() {
            return Some(path);
        }
    }
    let target = env::var("TARGET").unwrap_or_default();
    let slice = if target.contains("ios-sim") || target.contains("apple-ios-sim") {
        "iphonesimulator"
    } else {
        "iphoneos"
    };
    let vendored = manifest_dir
        .join("vendor/librime-ios")
        .join(slice)
        .join("lib");
    vendored.join("librime.a").is_file().then_some(vendored)
}

fn host_lib_dir(manifest_dir: &Path) -> Option<PathBuf> {
    if let Some(dir) = env::var_os("CHIMEIN_RIME_LIB_DIR") {
        let path = PathBuf::from(dir);
        if has_host_rime(&path) {
            return Some(path);
        }
    }
    let repo = manifest_dir.parent().and_then(Path::parent)?;
    let vendored = repo.join("vendor/librime/lib");
    has_host_rime(&vendored).then_some(vendored)
}

fn has_host_rime(dir: &Path) -> bool {
    dir.join("librime.dylib").exists() || dir.join("librime.so").exists()
}

fn link_ios_static(lib_dir: &Path) {
    println!("cargo:rustc-cfg=chimein_rime_linked");
    println!("cargo:rerun-if-changed={}", lib_dir.display());
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    for lib in [
        "rime",
        "opencc",
        "marisa",
        "leveldb",
        "yaml-cpp",
        "boost_regex",
    ] {
        let archive = lib_dir.join(format!("lib{lib}.a"));
        if archive.is_file() {
            println!("cargo:rustc-link-lib=static={lib}");
        }
    }
}
