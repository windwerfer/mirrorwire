//! Packaging spike (M1): a tiny binary that really links the ScreenCaptureKit bindings, so CI can
//! check with `otool` that the framework is a weak load command and that the minimum macOS
//! survives. Not shipped.
#[cfg(target_os = "macos")]
fn main() {
    use objc2::ClassType;
    // Touch a ScreenCaptureKit class by name; with the framework absent this is never reached
    // (the real code checks the OS version first).
    if std::env::args().any(|a| a == "--touch-sck") {
        println!("{}", objc2_screen_capture_kit::SCShareableContent::class());
    } else {
        println!("linkprobe ok (ScreenCaptureKit not touched)");
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
