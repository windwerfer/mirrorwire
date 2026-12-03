//! Link ScreenCaptureKit weakly into this crate's own test and example binaries (the product
//! binary does the same from `mirrorwire-app/build.rs`). `cargo:rustc-link-arg` only reaches
//! the targets of the package that emits it, so each package with a binary repeats it.
//!
//! Why: the framework does not exist on macOS 10.13 / 11 / 12.0-12.2, and a plain
//! `LC_LOAD_DYLIB` for it would stop the universal binary from launching there at all
//! (docs/agents/macos-presenter-plan.md section 9.2).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg=-Wl,-weak_framework,ScreenCaptureKit");
    }
}
