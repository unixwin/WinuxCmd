//! Derive the WinuxCmd product version for the rust2 command library.
//!
//! Priority: the WINUXCMD_PRODUCT_VERSION environment variable (the CMake
//! build passes PROJECT_VERSION through it), then the repository's
//! PROJECT_VERSION file (rust2/crates/winux-core -> repo root is ../../..),
//! then the crate version as a last resort. A whereis-style "-V" one-liner
//! that hardcodes its own number (the stale "1.0" of
//! fix/version-banner-232) must never outlive a release bump again.

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-env-changed=WINUXCMD_PRODUCT_VERSION");

    let version = std::env::var("WINUXCMD_PRODUCT_VERSION")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .or_else(|| {
            let path = Path::new("../../../PROJECT_VERSION");
            println!("cargo:rerun-if-changed={}", path.display());
            std::fs::read_to_string(path)
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|v| !v.is_empty())
        })
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());

    println!("cargo:rustc-env=WINUXCMD_PRODUCT_VERSION={version}");
}
