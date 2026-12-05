//! Site 5 (W4): top-level window enumeration and the state of the shared window
//! (`EnumWindows`, `GetWindowTextW`, `GetClassNameW`, `IsWindowVisible`, `IsIconic`,
//! `IsWindow`, `GetWindowLongW`, `GetWindow`, `GetWindowThreadProcessId`,
//! `DwmGetWindowAttribute`, `GetWindowRect`). The decisions (which window is listed, what a
//! state means) are in the neutral `window.rs`.

use crate::monitor::Rect;
use crate::window::{RawWindow, WindowState, MAX_SCANNED, MAX_TEXT_CHARS};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, GWL_EXSTYLE, GW_OWNER,
    WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

/// What the callback fills; lives on `enumerate`'s stack for the whole `EnumWindows` call.
struct Scan {
    found: Vec<RawWindow>,
    own_pid: u32,
}

unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
    // A panic must not unwind into Windows (undefined behaviour): catch it and stop the scan.
    let go_on = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `data` is the address of the `Scan` that `enumerate` keeps alive and
        // exclusively borrows for the whole synchronous `EnumWindows` call; this callback runs
        // on that thread, one call at a time.
        let scan = unsafe { &mut *(data.0 as *mut Scan) };
        if scan.found.len() >= MAX_SCANNED {
            return false;
        }
        scan.found.extend(read(hwnd, scan.own_pid));
        true
    }));
    BOOL::from(go_on.unwrap_or(false))
}

/// The facts of one window; `None` for an invisible one (most top-level windows are).
fn read(hwnd: HWND, own_pid: u32) -> Option<RawWindow> {
    let (mut title, mut class) = ([0u16; MAX_TEXT_CHARS], [0u16; MAX_TEXT_CHARS]);
    let (mut pid, mut cloaked) = (0u32, 0u32);
    // SAFETY: `hwnd` came from `EnumWindows` a moment ago (a window that died since makes each
    // call fail or return zero, never touch memory); the buffers, `pid` and `cloaked` are live
    // locals of the sizes passed; `cloaked` is a `DWORD` as `DWMWA_CLOAKED` documents.
    let (visible, title_len, class_len, ex_style, owner, minimised) = unsafe {
        let visible = IsWindowVisible(hwnd).as_bool();
        let title_len = GetWindowTextW(hwnd, &mut title);
        let class_len = GetClassNameW(hwnd, &mut class);
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let owner = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.0.is_null());
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            std::ptr::from_mut(&mut cloaked).cast::<c_void>(),
            size_of::<u32>() as u32,
        );
        (
            visible,
            title_len,
            class_len,
            ex_style,
            owner,
            IsIconic(hwnd).as_bool(),
        )
    };
    if !visible {
        return None;
    }
    let text = |buf: &[u16], len: i32| {
        let len = usize::try_from(len).unwrap_or(0).min(buf.len());
        String::from_utf16_lossy(buf.get(..len).unwrap_or(&[]))
    };
    Some(RawWindow {
        handle: hwnd.0 as isize,
        title: text(&title, title_len),
        class: text(&class, class_len),
        rect: frame_rect(hwnd).unwrap_or(Rect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        }),
        visible,
        cloaked: cloaked != 0,
        minimised,
        tool_window: ex_style & WS_EX_TOOLWINDOW.0 != 0 && ex_style & WS_EX_APPWINDOW.0 == 0,
        owned: owner,
        own_process: pid == own_pid,
    })
}

/// The window's visible frame on the virtual desktop in physical pixels
/// (`DWMWA_EXTENDED_FRAME_BOUNDS`, without the invisible resize border and the shadow that
/// `GetWindowRect` can include); `GetWindowRect` if DWM does not answer. Needs a DPI-aware
/// process (the manifest, W2). `None` when the window has no rectangle (it is gone).
fn frame_rect(hwnd: HWND) -> Option<Rect> {
    let mut r = RECT::default();
    // SAFETY: `r` is a live `RECT` and the size passed is `size_of::<RECT>()`, as
    // `DWMWA_EXTENDED_FRAME_BOUNDS` documents; `GetWindowRect` writes one `RECT` through the
    // pointer to the same local; an invalid handle returns an error, never an access.
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            std::ptr::from_mut(&mut r).cast::<c_void>(),
            size_of::<RECT>() as u32,
        )
        .or_else(|_| GetWindowRect(hwnd, &mut r))
    };
    ok.ok()?;
    Some(Rect {
        x: r.left,
        y: r.top,
        width: u32::try_from(r.right.saturating_sub(r.left)).unwrap_or(0),
        height: u32::try_from(r.bottom.saturating_sub(r.top)).unwrap_or(0),
    })
}

/// Every visible top-level window, in z-order (top first), not yet filtered
/// (`window::accept_all` decides what is listed). At most `MAX_SCANNED`.
pub fn enumerate() -> Vec<RawWindow> {
    let mut scan = Scan {
        found: Vec::new(),
        // SAFETY: no arguments, no pointers.
        own_pid: unsafe { GetCurrentProcessId() },
    };
    // SAFETY: `collect` matches the callback type; the `LPARAM` is the address of `scan`, which
    // outlives the synchronous call. Stopping the scan early makes `EnumWindows` return an
    // error, which is not a failure here.
    let _ = unsafe {
        EnumWindows(
            Some(collect),
            LPARAM(std::ptr::from_mut(&mut scan) as isize),
        )
    };
    scan.found
}

/// The state of the window with this handle now.
pub fn state(handle: isize) -> WindowState {
    let hwnd = HWND(handle as *mut c_void);
    // SAFETY: `IsWindow` and `IsIconic` accept any handle value, including a stale one, and
    // only answer.
    let (alive, minimised) = unsafe { (IsWindow(Some(hwnd)).as_bool(), IsIconic(hwnd).as_bool()) };
    if !alive {
        WindowState::Gone
    } else if minimised {
        WindowState::Minimised
    } else {
        frame_rect(hwnd).map_or(WindowState::Gone, WindowState::Open)
    }
}
