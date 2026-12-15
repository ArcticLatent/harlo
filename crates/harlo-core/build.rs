//! Stage the pinned, already quantized model for `ese::include_model!` offline.

// Rust guideline compliant 2026-10-09

use std::{env, fs, io, path::PathBuf};

fn main() -> io::Result<()> {
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("No OUT_DIR"))?);
    println!("cargo:rerun-if-changed=potion");
    for name in [
        "seeds.bin",
        "verify.bin",
        "weights.bin",
        "model_constants.rs",
    ] {
        let source = if name == "model_constants.rs" {
            "model_constants.rs.in"
        } else {
            name
        };
        fs::copy(PathBuf::from("potion").join(source), out.join(name))?;
    }
    Ok(())
}
