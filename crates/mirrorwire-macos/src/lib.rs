//! macOS presenter pieces (decision D27, docs/agents/macos-presenter-plan.md).
//!
//! * `gate`, `access`, `size`, `mode`: platform-neutral, safe logic (version gate,
//!   Screen Recording state and messages, picture size, Mirror-only rule). They compile and are
//!   tested on every platform.
//! * `sys` (macOS only): the only module with `unsafe` (D15). Everything the Objective-C and
//!   Core Video bindings mark `unsafe` is called there, behind a safe API.
//! * `screen` (macOS only): [`ScreenSource`], the ScreenCaptureKit display capture that
//!   implements `mirrorwire_media::source::FrameSource`. Elsewhere a stub with the same API
//!   reports "not macOS", so the app crate needs no `cfg` at the call sites.
#![deny(unsafe_code)]

pub mod access;
pub mod gate;
pub mod mode;
pub mod size;
pub mod wait;

pub use access::{access_from, SckFailure, ScreenAccess};
pub use gate::{gate_for, MacVersion, PresentGate, MIN_PRESENT};

#[cfg(target_os = "macos")]
mod screen;
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod sys;
#[cfg(target_os = "macos")]
pub use screen::{present_gate, ScreenOptions, ScreenSource};

#[cfg(not(target_os = "macos"))]
mod stub;
#[cfg(not(target_os = "macos"))]
pub use stub::{present_gate, ScreenOptions, ScreenSource};
