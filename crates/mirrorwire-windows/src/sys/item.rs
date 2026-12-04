//! Site 3: a capture item for one monitor. WGC specific (a DXGI backend would not use it).

use anyhow::{Context as _, Result};
use std::ffi::c_void;
use windows::Graphics::Capture::GraphicsCaptureItem;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

/// The `GraphicsCaptureItem` of the monitor with this handle (from [`super::monitors`]).
pub fn for_monitor(handle: isize) -> Result<GraphicsCaptureItem> {
    let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
        .context("this Windows has no screen capture (Windows.Graphics.Capture)")?;
    // SAFETY: `interop` is a live interface. The handle was returned by our own
    // `EnumDisplayMonitors` call in this process; if the monitor has since gone, Windows returns
    // an error code (turned into `Err`), it does not dereference the value.
    unsafe { interop.CreateForMonitor(HMONITOR(handle as *mut c_void)) }
        .context("Windows refused to capture this monitor")
}
