//! Has the program find Chromium's library beside itself.

// Rust guideline compliant 2026-10-09

fn main() {
    println!("cargo::rustc-link-arg-bins=-Wl,-rpath,$ORIGIN");
    println!("cargo::rerun-if-changed=build.rs");
}
