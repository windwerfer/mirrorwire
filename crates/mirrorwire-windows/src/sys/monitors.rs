//! Site 5: monitor enumeration (`EnumDisplayMonitors`, `GetMonitorInfoW`, `GetDpiForMonitor`).

use crate::coords::scale_percent;
use crate::monitor::{MonitorId, MonitorInfo, Rect};
use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

/// Never list more than this (bounded input, AGENTS.md 1.9).
const MAX_MONITORS: usize = 32;

const MONITORINFOF_PRIMARY: u32 = 1;

unsafe extern "system" fn collect(
    monitor: HMONITOR,
    _dc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data` is the address of the `Vec<HMONITOR>` that `enumerate` keeps alive and
    // exclusively borrows for the whole `EnumDisplayMonitors` call; the callback runs on that
    // same thread, synchronously, and only pushes (no panic path, no unwinding across FFI).
    let list = unsafe { &mut *(data.0 as *mut Vec<HMONITOR>) };
    if list.len() >= MAX_MONITORS {
        return BOOL(0); // stop
    }
    list.push(monitor);
    BOOL(1)
}

fn describe(monitor: HMONITOR) -> Option<MonitorInfo> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `MONITORINFOEXW` begins with a `MONITORINFO`, and `cbSize` is set to the size of
    // the larger struct, which is the documented way to ask for the device name; the pointer is
    // to a live local.
    let ok =
        unsafe { GetMonitorInfoW(monitor, std::ptr::from_mut(&mut info).cast::<MONITORINFO>()) };
    if !ok.as_bool() {
        return None;
    }
    let r = info.monitorInfo.rcMonitor;
    let end = info
        .szDevice
        .iter()
        .position(|c| *c == 0)
        .unwrap_or(info.szDevice.len());
    let name = String::from_utf16_lossy(info.szDevice.get(..end).unwrap_or(&[]));
    let (mut dx, mut dy) = (0u32, 0u32);
    // SAFETY: the two out-pointers are live locals; the handle is the one just enumerated.
    let dpi = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
    Some(MonitorInfo {
        id: MonitorId(name),
        rect: Rect {
            x: r.left,
            y: r.top,
            width: u32::try_from(r.right.saturating_sub(r.left)).unwrap_or(0),
            height: u32::try_from(r.bottom.saturating_sub(r.top)).unwrap_or(0),
        },
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        scale_percent: dpi.ok().and_then(|()| scale_percent(dx)),
        handle: monitor.0 as isize,
    })
}

/// Every monitor of the desktop, in Windows' order.
pub fn enumerate() -> Vec<MonitorInfo> {
    let mut handles: Vec<HMONITOR> = Vec::new();
    // SAFETY: no device context and no clip rectangle; `collect` matches the callback type and
    // the `LPARAM` is the address of `handles`, which outlives the synchronous call.
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(std::ptr::from_mut(&mut handles) as isize),
        )
    };
    handles.into_iter().filter_map(describe).collect()
}
