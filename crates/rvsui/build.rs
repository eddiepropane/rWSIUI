//! Embeds an rpath to the cargo-built SDL3 so the binary runs without a
//! system-wide install (mirrors VSIUI's post-build SDL3.dll copy step).
//!
//! Lives in the bin crate because `cargo::rustc-link-arg` emitted by library
//! build scripts does not propagate to the final link.

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    // Preferred: metadata from a direct sdl3-sys dependency, when present.
    if let Ok(dir) = env::var("DEP_SDL3_OUT_DIR") {
        emit_rpath(PathBuf::from(dir).join("lib"));
        return;
    }

    // Fallback: locate the sdl3-sys output dir under this build's target root.
    if let Some(out_dir) = env::var_os("OUT_DIR").map(PathBuf::from) {
        let mut anc = out_dir.as_path();
        while let Some(parent) = anc.parent() {
            if parent.file_name().is_some_and(|n| n == "build") {
                if let Some(root) = parent.parent() {
                    let mut best: Option<PathBuf> = None;
                    if let Ok(entries) = std::fs::read_dir(root) {
                        for e in entries.flatten() {
                            if e.file_name().to_string_lossy().starts_with("sdl3-sys-") {
                                let lib = e.path().join("out/lib");
                                if lib.join("libSDL3.so.0").exists() {
                                    best = Some(lib);
                                }
                            }
                        }
                    }
                    if let Some(lib) = best {
                        emit_rpath(lib);
                    }
                }
                break;
            }
            anc = parent;
        }
    }
}

fn emit_rpath(lib_dir: PathBuf) {
    println!(
        "cargo:warning=emit_rpath({}) exists={}",
        lib_dir.display(),
        lib_dir.exists()
    );
    if lib_dir.exists() {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", lib_dir.display());
    }
}
