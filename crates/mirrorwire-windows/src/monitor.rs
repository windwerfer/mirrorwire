//! The monitor model: what the presenter can share, and how a chosen monitor is remembered.
//! Backend-neutral (decision D28, plan section 3.4): WGC and a later DXGI backend both start
//! from this list, which `sys/monitors.rs` fills from `EnumDisplayMonitors`.

/// A stable name for a monitor, saved in settings. It is the GDI device name
/// (`\\.\DISPLAY1`), not the API handle: handles change between runs, and the name survives
/// unplugging another monitor as long as Windows keeps the numbering.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MonitorId(pub String);

impl MonitorId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A rectangle on the virtual desktop in physical pixels (the origin of the primary monitor is
/// 0,0; monitors to its left or above have negative coordinates).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    /// Union of two rectangles (used for the virtual desktop). Saturating, never panics.
    pub fn union(self, other: Rect) -> Rect {
        let left = self.x.min(other.x);
        let top = self.y.min(other.y);
        let right = self.right().max(other.right());
        let bottom = self.bottom().max(other.bottom());
        Rect {
            x: left,
            y: top,
            width: u32::try_from(right.saturating_sub(i64::from(left))).unwrap_or(0),
            height: u32::try_from(bottom.saturating_sub(i64::from(top))).unwrap_or(0),
        }
    }

    pub fn right(self) -> i64 {
        i64::from(self.x) + i64::from(self.width)
    }

    pub fn bottom(self) -> i64 {
        i64::from(self.y) + i64::from(self.height)
    }
}

/// One monitor as Windows reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    pub id: MonitorId,
    /// Physical pixels on the virtual desktop. Needs a DPI-aware process; an unaware process
    /// sees scaled values (the capture itself always uses the real size).
    pub rect: Rect,
    pub primary: bool,
    /// Display scaling in percent (100, 125, 150 ...), from the monitor DPI; `None` if unknown.
    pub scale_percent: Option<u32>,
    /// The opaque platform handle (`HMONITOR` value) the backend needs to open the monitor.
    pub handle: isize,
}

impl MonitorInfo {
    /// "DISPLAY1 2560x1440 (150%, main)" for the log and the window.
    pub fn label(&self) -> String {
        let name = self
            .id
            .as_str()
            .trim_start_matches(r"\\.\")
            .trim_start_matches(r"\\?\");
        let mut s = format!("{name} {}x{}", self.rect.width, self.rect.height);
        let mut extra = Vec::new();
        if let Some(p) = self.scale_percent {
            extra.push(format!("{p}%"));
        }
        if self.primary {
            extra.push("main".to_string());
        }
        if !extra.is_empty() {
            s.push_str(&format!(" ({})", extra.join(", ")));
        }
        s
    }
}

/// The smallest rectangle holding every monitor; `None` for an empty list.
pub fn virtual_desktop(monitors: &[MonitorInfo]) -> Option<Rect> {
    monitors.iter().map(|m| m.rect).reduce(Rect::union)
}

/// Why no monitor could be picked, or which one was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice<'a> {
    pub monitor: &'a MonitorInfo,
    /// Set when the saved monitor was asked for and is gone: the window says so.
    pub note: Option<String>,
}

/// Pick the monitor to share: the saved one if it is still connected, otherwise the main
/// monitor (then the first), with a note when a saved choice had to be replaced. `None` only for
/// an empty list.
pub fn choose<'a>(monitors: &'a [MonitorInfo], saved: Option<&MonitorId>) -> Option<Choice<'a>> {
    let fallback = monitors
        .iter()
        .find(|m| m.primary)
        .or_else(|| monitors.first())?;
    match saved {
        None => Some(Choice {
            monitor: fallback,
            note: None,
        }),
        Some(id) => match monitors.iter().find(|m| &m.id == id) {
            Some(monitor) => Some(Choice {
                monitor,
                note: None,
            }),
            None => Some(Choice {
                monitor: fallback,
                note: Some(format!(
                    "The monitor you chose earlier ({}) is not connected; sharing {} instead.",
                    id.as_str().trim_start_matches(r"\\.\"),
                    fallback.label()
                )),
            }),
        },
    }
}

#[cfg(test)]
pub(crate) fn test_monitor(
    name: &str,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    primary: bool,
) -> MonitorInfo {
    MonitorInfo {
        id: MonitorId(format!(r"\\.\{name}")),
        rect: Rect {
            x,
            y,
            width: w,
            height: h,
        },
        primary,
        scale_percent: Some(100),
        handle: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two() -> Vec<MonitorInfo> {
        vec![
            test_monitor("DISPLAY1", 0, 0, 1920, 1080, true),
            test_monitor("DISPLAY2", -1280, -100, 1280, 1024, false),
        ]
    }

    #[test]
    fn the_virtual_desktop_covers_monitors_left_of_and_above_the_main_one() {
        let v = virtual_desktop(&two()).unwrap();
        assert_eq!(
            v,
            Rect {
                x: -1280,
                y: -100,
                width: 3200,
                height: 1180
            }
        );
        assert_eq!(virtual_desktop(&[]), None);
    }

    #[test]
    fn no_saved_choice_means_the_main_monitor_even_if_listed_second() {
        let mut m = two();
        m.reverse();
        let c = choose(&m, None).unwrap();
        assert!(c.monitor.primary && c.note.is_none());
    }

    #[test]
    fn a_saved_monitor_is_used_while_connected() {
        let m = two();
        let id = MonitorId(r"\\.\DISPLAY2".into());
        let c = choose(&m, Some(&id)).unwrap();
        assert_eq!(c.monitor.id, id);
        assert!(c.note.is_none());
    }

    #[test]
    fn a_vanished_saved_monitor_falls_back_to_main_and_says_so() {
        let m = two();
        let id = MonitorId(r"\\.\DISPLAY3".into());
        let c = choose(&m, Some(&id)).unwrap();
        assert!(c.monitor.primary);
        let note = c.note.unwrap();
        assert!(
            note.contains("DISPLAY3") && note.contains("DISPLAY1"),
            "{note}"
        );
    }

    #[test]
    fn without_a_main_flag_the_first_monitor_is_used_and_empty_is_none() {
        let m = vec![test_monitor("DISPLAY5", 0, 0, 800, 600, false)];
        assert_eq!(
            choose(&m, None).unwrap().monitor.id.as_str(),
            r"\\.\DISPLAY5"
        );
        assert!(choose(&[], None).is_none());
    }

    #[test]
    fn labels_are_short_and_readable() {
        let mut m = test_monitor("DISPLAY1", 0, 0, 2560, 1440, true);
        m.scale_percent = Some(150);
        assert_eq!(m.label(), "DISPLAY1 2560x1440 (150%, main)");
        m.scale_percent = None;
        m.primary = false;
        assert_eq!(m.label(), "DISPLAY1 2560x1440");
    }
}
