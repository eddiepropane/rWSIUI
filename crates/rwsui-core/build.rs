//! Notes SDL3 linkage provenance; rpath embedding lives in the bin crate
//! (`rustc-link-arg` does not propagate across rlib boundaries).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
}
