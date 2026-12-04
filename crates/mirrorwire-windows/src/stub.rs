//! The same API as `screen.rs` for platforms that are not Windows, so the app crate calls it
//! without `cfg` at every site. Nothing here captures anything.

use crate::gate::PresentGate;
use crate::input_map::ProblemSink;
use crate::monitor::{MonitorId, MonitorInfo};
use anyhow::{bail, Result};
use mirrorwire_media::frame::RawFrame;
use mirrorwire_media::source::{CursorCapture, FrameSource};

/// Always [`PresentGate::NotWindows`] here.
pub fn present_gate() -> PresentGate {
    PresentGate::NotWindows
}

/// No monitors off Windows.
pub fn monitors() -> Vec<MonitorInfo> {
    Vec::new()
}

/// What the capture is asked for (see the Windows `ScreenOptions`).
pub struct ScreenOptions {
    pub cursor: CursorCapture,
    /// The monitor saved in settings, if any.
    pub monitor: Option<MonitorId>,
    /// Told about blocked or paused pen/key input: `Some(text)` to show, `None` to clear.
    pub input_problem: ProblemSink,
}

pub struct ScreenSource;

impl ScreenSource {
    pub fn open(_options: ScreenOptions) -> Result<Self> {
        bail!("Windows screen capture exists only in Windows builds")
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
