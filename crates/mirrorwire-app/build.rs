//! macOS: link ScreenCaptureKit weakly. The framework exists only from macOS 12.3, and a normal
//! load command for it would stop the whole app (the viewer too) from launching on macOS 10.13
//! and 11 (decision D27, docs/agents/macos-presenter-plan.md section 9.2).
//! `scripts/macos-link-check.sh` asserts the result in CI.
//!
//! `cargo:rustc-link-arg-bins` only reaches this package's binary, which is why the library
//! crate `mirrorwire-macos` cannot do it for us.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=windows/mirrorwire.rc");
    println!("cargo:rerun-if-changed=windows/mirrorwire.manifest");
    embed_windows_manifest();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg-bins=-Wl,-weak_framework,ScreenCaptureKit");
    }
}

/// Windows: embed the application manifest (Per-Monitor-V2 DPI awareness for every code path,
/// `asInvoker`, `supportedOS`). Needed for the presenter's input mapping (W2): winit makes only
/// the GUI path DPI aware, the command line would see scaled monitor rectangles. The resource
/// compiler is `rc.exe` of the Windows SDK (found by the `embed-resource` crate); a failure is
/// a build error, not a silent unaware exe.
#[cfg(windows)]
fn embed_windows_manifest() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        if let Err(e) = embed_resource::compile("windows/mirrorwire.rc", embed_resource::NONE)
            .manifest_required()
        {
            eprintln!("could not embed windows/mirrorwire.manifest: {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(not(windows))]
fn embed_windows_manifest() {}
