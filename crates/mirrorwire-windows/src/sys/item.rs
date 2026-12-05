//! Site 3: a capture item for one monitor or one window. WGC specific (a DXGI backend would not use it).

use anyhow::{Context as _, Result};
use std::ffi::c_void;
use windows::Graphics::Capture::GraphicsCaptureItem;
use windows::Win32::Foundation::HWND;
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

/// The `GraphicsCaptureItem` of the top-level window with this handle (W4; from
/// [`super::windows`]). Windows refuses windows it cannot capture (some protected or system
/// windows); that comes back as the error text.
pub fn for_window(handle: isize) -> Result<GraphicsCaptureItem> {
    let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
        .context("this Windows has no screen capture (Windows.Graphics.Capture)")?;
    // SAFETY: `interop` is a live interface. The handle came from our own `EnumWindows` list;
    // a window that has since been destroyed makes Windows return an error code (turned into
    // `Err`), it does not dereference the value.
    unsafe { interop.CreateForWindow(HWND(handle as *mut c_void)) }
        .context("Windows refused to capture this window")
}
