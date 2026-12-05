//! The only module tree with `unsafe` in this crate (D15, AGENTS.md 1.12). Every Win32 function
//! and COM method the `windows` crate marks `unsafe fn` is called here, one small file per area,
//! behind a safe API that returns owned, checked values. Each block has a `// SAFETY:` comment
//! (the workspace lint `undocumented_unsafe_blocks` enforces it). No `unsafe impl Send/Sync`:
//! every COM object lives on the one capture thread that creates it.
//!
//! Plan section 9.1 sites: 1 `apartment`, 2 `device`, 3 `item`, 4 `readback`, 5 `monitors`;
//! `windows` (W4) lists the top-level windows and reads the shared one's state; `version` reads the OS version; `input` (W2) is the one `SendInput` call. The exact count is in HANDOFF.md.

pub mod apartment;
pub mod device;
pub mod input;
pub mod item;
pub mod monitors;
pub mod readback;
pub mod version;
pub mod windows;
