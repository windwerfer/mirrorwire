//! macOS presenter pieces (decision D27, docs/agents/macos-presenter-plan.md).
//!
//! * `gate`, `access`, `size`, `mode`: platform-neutral, safe logic (version gate,
//!   Screen Recording state and messages, picture size, Mirror-only rule). They compile and are
//!   tested on every platform.
//! * `sys` (macOS only): the only module with `unsafe` (D15). Everything the Objective-C and
//!   Core Video bindings mark `unsafe` is called there, behind a safe API.
//! * `coords`, `input_map`, `trust` (M2): pointer mapping to display points, which event an input
//!   becomes, and the Accessibility policy and messages; also platform-neutral and tested.
//! * `input` (macOS only): posts the `CGEvent`s on its own thread (safe bindings, no `unsafe`).
//! * `screen` (macOS only): [`ScreenSource`], the ScreenCaptureKit display capture that
//!   implements `mirrorwire_media::source::FrameSource`. Elsewhere a stub with the same API
//!   reports "not macOS", so the app crate needs no `cfg` at the call sites.
#![deny(unsafe_code)]

pub mod access;
pub mod coords;
pub mod gate;
pub mod input_map;
pub mod mode;
pub mod size;
pub mod start_plan;
pub mod trust;
pub mod wait;

pub use access::{access_from, SckFailure, ScreenAccess};
pub use gate::{gate_for, MacVersion, PresentGate, MIN_PRESENT};
pub use trust::ProblemSink;

#[cfg(target_os = "macos")]
mod input;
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
