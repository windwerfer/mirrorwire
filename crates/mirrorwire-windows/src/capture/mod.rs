//! The capture backend seam (plan section 3.4, decision D28). A backend turns a monitor into GPU
//! textures; everything after that (readback to the encoder, monitor model, coordinates) is
//! backend-neutral. Windows.Graphics.Capture is the only backend; a DXGI Desktop Duplication
//! backend for borderless capture would implement [`Backend`] and be chosen in
//! `plan::choose_backend`, without touching `screen.rs`, `handoff` or the readback.

use crate::plan::{CaptureBackend, StartPlan};
use crate::sys::device::Gpu;
use anyhow::Result;
use std::any::Any;
use std::time::Duration;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

pub mod wgc;

/// One captured frame still on the GPU.
pub struct Acquired {
    pub texture: ID3D11Texture2D,
    /// The valid area of the texture.
    pub content: (u32, u32),
    /// Keeps the backend's frame alive until the texture has been copied out (WGC requires the
    /// frame to be returned to the pool only after use).
    pub _hold: Box<dyn Any>,
}

pub enum Event {
    Frame(Acquired),
    /// Nothing new within the timeout (a static screen sends no frames).
    Idle,
    /// The source is gone for good; the text is for the window.
    Ended(String),
}

/// A running capture of one monitor. Lives on the capture thread that created it.
pub trait Backend {
    fn acquire(&mut self, timeout: Duration) -> Result<Event>;
    fn describe(&self) -> String;
}

/// Start the backend a plan chose.
pub fn start(gpu: &Gpu, plan: &StartPlan) -> Result<Box<dyn Backend>> {
    match plan.backend {
        CaptureBackend::Wgc => Ok(Box::new(wgc::Wgc::start(gpu, plan)?)),
    }
}
