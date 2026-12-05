//! Windows presenter pieces (decision D28, docs/agents/windows-presenter-plan.md).
//!
//! * Platform-neutral, safe, tested on every platform: `gate` (Windows build gate), `mode`
//!   (Mirror only), `monitor` (monitor model and identity), `coords` (wire to virtual-desktop
//!   pixels, DPI scale), `handoff` (texture copy arithmetic, size tracking) and `plan` (backend
//!   choice and start plan), `input_map` (W2, W3: which `SendInput` events a remote input becomes,
//!   pointer target on the virtual desktop, held buttons and keys, wheel notches, the
//!   blocked-input hint) and `key_map` (W3: HID usage -> scan code).
//! * `sys` (Windows only): the only module tree with `unsafe` (D15). Everything the `windows`
//!   crate marks `unsafe` is called there, behind a safe API.
//! * `capture` (Windows only): the backend seam (`capture::Backend`) and its one implementation,
//!   Windows.Graphics.Capture (`capture::wgc`, safe code).
//! * `window` and `target` (W4, neutral): which windows are listed, how a saved monitor or
//!   window is found again, the picker entries, the minimised/closed messages.
//! * `screen` (Windows only): [`ScreenSource`], implementing
//!   `mirrorwire_media::source::FrameSource`. Elsewhere a stub with the same API reports "not
//!   Windows", so the app crate needs no `cfg` at the call sites.
#![deny(unsafe_code)]

pub mod coords;
pub mod gate;
pub mod handoff;
pub mod input_map;
pub mod key_map;
pub mod mode;
pub mod monitor;
pub mod plan;
pub mod target;
pub mod window;

pub use gate::{gate_for, Facts, PresentGate, WinVersion, MIN_BUILD};
pub use input_map::ProblemSink;
pub use monitor::{MonitorId, MonitorInfo};
pub use target::{entries, Entry, SavedTarget};
pub use window::{WindowInfo, WindowKey};

#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod input;
#[cfg(windows)]
mod screen;
#[cfg(windows)]
#[allow(unsafe_code)]
mod sys;
#[cfg(windows)]
pub use screen::{monitors, present_gate, shareable_windows, ScreenOptions, ScreenSource};

#[cfg(not(windows))]
mod stub;
#[cfg(not(windows))]
pub use stub::{monitors, present_gate, shareable_windows, ScreenOptions, ScreenSource};
