//! macOS: link ScreenCaptureKit weakly. The framework exists only from macOS 12.3, and a normal
//! load command for it would stop the whole app (the viewer too) from launching on macOS 10.13
//! and 11 (decision D27, docs/agents/macos-presenter-plan.md section 9.2).
//! `scripts/macos-link-check.sh` asserts the result in CI.
//!
//! `cargo:rustc-link-arg-bins` only reaches this package's binary, which is why the library
//! crate `mirrorwire-macos` cannot do it for us.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg-bins=-Wl,-weak_framework,ScreenCaptureKit");
    }
}
