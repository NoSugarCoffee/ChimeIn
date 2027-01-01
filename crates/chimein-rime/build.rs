use std::{
    env,
    path::{Path, PathBuf},
};

fn linker_library_name(target_os: &str) -> &'static str {
    match target_os {
        "macos" => "librime.dylib",
        _ => "librime.so",
    }
}

fn has_linkable_librime(dir: &Path, lib_name: &str) -> bool {
    dir.join(lib_name).exists()
}

fn find_librime_dir(manifest_dir: &Path, lib_name: &str) -> Option<PathBuf> {
    if let Some(dir) = env::var_os("CHIMEIN_RIME_LIB_DIR") {
        let p = PathBuf::from(dir);
        if has_linkable_librime(&p, lib_name) {
            return Some(p);
        }
    }

    if let Some(root) = env::var_os("CHIMEIN_RIME_DIR") {
        let p = PathBuf::from(root).join("lib");
        if has_linkable_librime(&p, lib_name) {
            return Some(p);
        }
    }

    // Repo root: crates/chimein-rime -> ../..
    if let Some(repo_root) = manifest_dir.parent().and_then(Path::parent) {
        let vendored = repo_root.join("vendor/librime/lib");
        if has_linkable_librime(&vendored, lib_name) {
            return Some(vendored);
        }
    }

    for candidate in [
        "/opt/homebrew/lib",
        "/usr/local/lib",
        "/usr/lib/aarch64-linux-gnu",
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib",
    ] {
        let p = Path::new(candidate);
        if has_linkable_librime(p, lib_name) {
            return Some(p.to_path_buf());
        }
    }

    None
}

fn main() {
    println!("cargo:rerun-if-env-changed=CHIMEIN_RIME_LIB_DIR");
    println!("cargo:rerun-if-env-changed=CHIMEIN_RIME_DIR");
    println!("cargo:rerun-if-changed=build.rs");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let lib_name = linker_library_name(&target_os);
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));

    if let Some(repo_root) = manifest_dir.parent().and_then(Path::parent) {
        let vendored = repo_root.join("vendor/librime/lib");
        println!("cargo:rerun-if-changed={}", vendored.display());
    }

    let Some(lib_dir) = find_librime_dir(&manifest_dir, lib_name) else {
        panic!(
            "librime ({lib_name}) not found. On macOS run `./scripts/prepare-librime.sh`, \
             or set CHIMEIN_RIME_DIR / CHIMEIN_RIME_LIB_DIR to a directory containing {lib_name}."
        );
    };

    println!("cargo:rerun-if-changed={}", lib_dir.display());
    println!(
        "cargo:rerun-if-changed={}",
        lib_dir.join(lib_name).display()
    );
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rustc-link-lib=dylib=rime");

    // Cargo scopes `rustc-link-arg` strictly to this crate's own test/bin targets,
    // so downstream production app bundles never inherit user-specific rpaths.
    if matches!(target_os.as_str(), "macos" | "linux") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", lib_dir.display());
    }
}
