//! The window model (W4): what the presenter can share besides a monitor, which top-level
//! windows are worth listing, how a window is identified across runs, and what to tell the
//! user when the shared window is minimised or gone. Backend-neutral and pure: `sys/windows.rs`
//! fills [`RawWindow`] from `EnumWindows` and friends, everything decided here is tested on
//! Linux.

use crate::monitor::Rect;

/// Titles and class names are cut to this many characters (bounded outside input, AGENTS.md
/// 1.9; the `sys` buffer is the same size in UTF-16 units).
pub const MAX_TEXT_CHARS: usize = 256;
/// `sys` stops collecting visible top-level windows after this many.
pub const MAX_SCANNED: usize = 512;
/// The picker lists at most this many windows.
pub const MAX_LISTED: usize = 100;
/// Windows smaller than this on either side are not offered (tooltips, invisible helpers).
pub const MIN_SIDE: u32 = 32;

/// Shown when the shared window was closed. The capture ends with it (like a vanished
/// monitor); the viewer is disconnected and the user starts again.
pub const WINDOW_CLOSED_MESSAGE: &str =
    "The window being shared was closed. Press Presenter again and pick another window or a \
     monitor in the list.";

/// Shown while the shared window is minimised (it sends no pictures then).
pub const WINDOW_MINIMISED_MESSAGE: &str =
    "The shared window is minimised, so the picture stands still. Restore the window (click it \
     in the taskbar) and sharing continues. Pen input is paused meanwhile.";

/// What the picker shows for a window that cannot be chosen right now.
pub const MINIMISED_HOVER: &str = "Minimised. Restore the window first, then refresh the list.";

/// Identity of a window that survives a restart. A window handle (`HWND`) is only valid while
/// the window lives, so the saved choice is the window class (the program's kind of window,
/// "Notepad", "Chrome_WidgetWin_1") plus the title. See `target::resolve` for how a saved key
/// finds its window again.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WindowKey {
    pub class: String,
    pub title: String,
}

/// One window the presenter can capture, as listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    /// The `HWND` value; valid only while the window lives.
    pub handle: isize,
    pub key: WindowKey,
    /// Physical pixels on the virtual desktop; meaningless while minimised.
    pub rect: Rect,
    pub minimised: bool,
}

impl WindowInfo {
    /// "Untitled - Notepad (800x600)" for the log and the window.
    pub fn label(&self) -> String {
        if self.minimised {
            format!("{} (minimised)", self.key.title)
        } else {
            format!(
                "{} ({}x{})",
                self.key.title, self.rect.width, self.rect.height
            )
        }
    }
}

/// The facts `sys` reads about one top-level window, before any decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawWindow {
    pub handle: isize,
    pub title: String,
    pub class: String,
    pub rect: Rect,
    pub visible: bool,
    /// `DWMWA_CLOAKED` is non-zero: a window of another virtual desktop, or a suspended UWP
    /// shell, "visible" but not on screen.
    pub cloaked: bool,
    pub minimised: bool,
    /// `WS_EX_TOOLWINDOW` (palettes, tooltips) and not `WS_EX_APPWINDOW`.
    pub tool_window: bool,
    /// Has an owner window (dialogs belong to their program's main window).
    pub owned: bool,
    /// A window of this very program (sharing it would show the picture of itself).
    pub own_process: bool,
}

/// Text from the OS made safe for a list and for `settings.json`: control characters become
/// spaces, runs of spaces collapse, the result is trimmed and cut to [`MAX_TEXT_CHARS`].
pub fn clean_text(raw: &str) -> String {
    let mut out = String::new();
    let mut space = true;
    for c in raw.chars() {
        let c = if c.is_control() { ' ' } else { c };
        if c == ' ' {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
        if out.chars().count() >= MAX_TEXT_CHARS {
            break;
        }
    }
    out.trim_end().to_string()
}

/// Is this window one the user would want to share (the same idea as the Alt+Tab list)?
/// Visible, on screen, with a title, not a tool window, not owned, not ours, big enough.
pub fn accept(raw: RawWindow) -> Option<WindowInfo> {
    let title = clean_text(&raw.title);
    let class = clean_text(&raw.class);
    let big_enough = raw.rect.width >= MIN_SIDE && raw.rect.height >= MIN_SIDE;
    let listed = raw.visible
        && !raw.cloaked
        && !raw.tool_window
        && !raw.owned
        && !raw.own_process
        && !title.is_empty()
        && !class.is_empty()
        && (raw.minimised || big_enough);
    listed.then_some(WindowInfo {
        handle: raw.handle,
        key: WindowKey { class, title },
        rect: raw.rect,
        minimised: raw.minimised,
    })
}

/// [`accept`] over a scan, in the OS order (top of the z-order first), at most [`MAX_LISTED`].
pub fn accept_all(raw: Vec<RawWindow>) -> Vec<WindowInfo> {
    raw.into_iter()
        .filter_map(accept)
        .take(MAX_LISTED)
        .collect()
}

/// The state of the window being shared, as `sys` reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowState {
    /// The handle no longer names a window.
    Gone,
    Minimised,
    /// Where the window is on the virtual desktop right now.
    Open(Rect),
}

/// What the capture thread does after looking at the shared window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchAction {
    Nothing,
    /// Show this line in the window.
    Show(&'static str),
    /// Remove the line.
    Clear,
    /// Stop the capture with this text.
    End(&'static str),
}

/// Turns the window's states over time into messages: shown once when it is minimised, cleared
/// when it is back, and the end of the capture when it is gone.
#[derive(Debug, Default)]
pub struct WindowWatch {
    minimised: bool,
}

impl WindowWatch {
    pub fn observe(&mut self, state: WindowState) -> WatchAction {
        match state {
            WindowState::Gone => WatchAction::End(WINDOW_CLOSED_MESSAGE),
            WindowState::Minimised if !self.minimised => {
                self.minimised = true;
                WatchAction::Show(WINDOW_MINIMISED_MESSAGE)
            }
            WindowState::Open(_) if self.minimised => {
                self.minimised = false;
                WatchAction::Clear
            }
            _ => WatchAction::Nothing,
        }
    }
}

#[cfg(test)]
pub(crate) fn test_raw(handle: isize, class: &str, title: &str) -> RawWindow {
    RawWindow {
        handle,
        title: title.into(),
        class: class.into(),
        rect: Rect {
            x: 100,
            y: 100,
            width: 800,
            height: 600,
        },
        visible: true,
        cloaked: false,
        minimised: false,
        tool_window: false,
        owned: false,
        own_process: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_normal_window_is_listed_with_its_key() {
        let w = accept(test_raw(7, "Notepad", "Untitled - Notepad")).unwrap();
        assert_eq!(w.handle, 7);
        assert_eq!(w.key.class, "Notepad");
        assert_eq!(w.label(), "Untitled - Notepad (800x600)");
    }

    #[test]
    fn helpers_cloaked_tool_owned_own_and_untitled_windows_are_not_listed() {
        let cases: [fn(&mut RawWindow); 8] = [
            |w| w.visible = false,
            |w| w.cloaked = true,
            |w| w.tool_window = true,
            |w| w.owned = true,
            |w| w.own_process = true,
            |w| w.title = " \t ".into(),
            |w| w.class = String::new(),
            |w| w.rect.width = MIN_SIDE - 1,
        ];
        for (i, change) in cases.iter().enumerate() {
            let mut w = test_raw(1, "C", "T");
            change(&mut w);
            assert!(accept(w).is_none(), "case {i}");
        }
    }

    #[test]
    fn a_minimised_window_is_listed_even_though_windows_gives_it_a_tiny_rectangle() {
        let mut w = test_raw(1, "C", "Doc");
        w.minimised = true;
        w.rect = Rect {
            x: -32000,
            y: -32000,
            width: 160,
            height: 28,
        };
        let w = accept(w).unwrap();
        assert!(w.minimised);
        assert_eq!(w.label(), "Doc (minimised)");
    }

    #[test]
    fn titles_are_cleaned_and_bounded() {
        assert_eq!(clean_text("  a\t\tb\nc  "), "a b c");
        assert_eq!(clean_text("tab\u{1f}sep"), "tab sep");
        let long = "x".repeat(MAX_TEXT_CHARS * 3);
        assert_eq!(clean_text(&long).chars().count(), MAX_TEXT_CHARS);
        let wide = "é".repeat(MAX_TEXT_CHARS * 2);
        assert_eq!(clean_text(&wide).chars().count(), MAX_TEXT_CHARS);
        assert_eq!(clean_text(""), "");
    }

    #[test]
    fn the_list_is_bounded_and_keeps_the_os_order() {
        let raw: Vec<RawWindow> = (0..MAX_LISTED as isize * 3)
            .map(|i| test_raw(i, "C", &format!("W{i}")))
            .collect();
        let list = accept_all(raw);
        assert_eq!(list.len(), MAX_LISTED);
        assert_eq!(list[0].key.title, "W0");
        assert_eq!(list[1].key.title, "W1");
    }

    #[test]
    fn minimising_shows_one_line_and_restoring_clears_it() {
        let open = WindowState::Open(Rect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        });
        let mut w = WindowWatch::default();
        assert_eq!(w.observe(open), WatchAction::Nothing);
        assert_eq!(
            w.observe(WindowState::Minimised),
            WatchAction::Show(WINDOW_MINIMISED_MESSAGE)
        );
        assert_eq!(w.observe(WindowState::Minimised), WatchAction::Nothing);
        assert_eq!(w.observe(open), WatchAction::Clear);
        assert_eq!(w.observe(open), WatchAction::Nothing);
    }

    #[test]
    fn a_closed_window_ends_the_capture_with_a_readable_text() {
        let mut w = WindowWatch::default();
        assert_eq!(
            w.observe(WindowState::Gone),
            WatchAction::End(WINDOW_CLOSED_MESSAGE)
        );
        assert!(WINDOW_CLOSED_MESSAGE.contains("closed"));
        assert!(WINDOW_MINIMISED_MESSAGE.contains("minimised"));
    }
}
