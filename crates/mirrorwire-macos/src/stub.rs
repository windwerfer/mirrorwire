//! The same API as `screen.rs` for platforms that are not macOS, so the app crate calls it
//! without `cfg` at every site. Nothing here captures anything.

use crate::gate::PresentGate;
use crate::trust::ProblemSink;
use anyhow::{bail, Result};
use mirrorwire_media::frame::RawFrame;
use mirrorwire_media::source::{CursorCapture, FrameSource};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Always [`PresentGate::NotMacos`] here.
pub fn present_gate() -> PresentGate {
    PresentGate::NotMacos
}

/// What the capture is asked for (see the macOS `ScreenOptions`).
pub struct ScreenOptions {
    pub fps: u32,
    pub cursor: CursorCapture,
    pub max_size: Option<(u32, u32)>,
    /// Raised to abandon a start that waits for the user.
    pub cancel: Arc<AtomicBool>,
    /// Told about the Accessibility problem of pen/key input (macOS only; unused here).
    pub input_problem: ProblemSink,
    /// Path of the log file named in start-failure messages (macOS only; unused here).
    pub log_path: String,
}

pub struct ScreenSource;

impl ScreenSource {
    pub fn open(_options: ScreenOptions) -> Result<Self> {
        bail!("ScreenCaptureKit capture exists only in macOS builds")
    }
}

impl FrameSource for ScreenSource {
    fn next_frame(&mut self) -> Result<Option<RawFrame>> {
        Ok(None)
    }

    fn is_finished(&self) -> bool {
        true
    }

    fn describe(&self) -> String {
        "no screen capture on this platform".to_string()
    }
}
