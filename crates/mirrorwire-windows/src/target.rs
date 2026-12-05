//! What is shared (W4): a monitor or a window. The saved choice, how it is found again after a
//! restart (or replaced, with a note), and the entries of the picker list. Backend-neutral
//! (plan section 3.4): a DXGI backend would take the monitor half and refuse windows.

use crate::monitor::{choose, MonitorId, MonitorInfo};
use crate::window::{WindowInfo, WindowKey};

/// The choice saved in `settings.json` (`capture_target`) and shown selected in the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedTarget {
    Monitor(MonitorId),
    Window(WindowKey),
}

const MONITOR_PREFIX: &str = "monitor:";
const WINDOW_PREFIX: &str = "window:";
/// Between class and title. `window::clean_text` turns every control character into a space,
/// so neither part contains it.
const SEP: char = '\t';

impl SavedTarget {
    /// The text saved in the settings file.
    pub fn to_setting(&self) -> String {
        match self {
            SavedTarget::Monitor(id) => format!("{MONITOR_PREFIX}{}", id.as_str()),
            SavedTarget::Window(key) => {
                format!("{WINDOW_PREFIX}{}{SEP}{}", key.class, key.title)
            }
        }
    }

    /// Reads a saved setting; anything unreadable is `None` (the presenter then starts on the
    /// main monitor, as if nothing was saved; data on disk never causes a failure).
    pub fn parse(text: &str) -> Option<Self> {
        if let Some(name) = text.strip_prefix(MONITOR_PREFIX) {
            return (!name.is_empty() && name.chars().count() <= crate::window::MAX_TEXT_CHARS)
                .then(|| SavedTarget::Monitor(MonitorId(name.to_string())));
        }
        let rest = text.strip_prefix(WINDOW_PREFIX)?;
        let (class, title) = rest.split_once(SEP)?;
        let ok = |s: &str| !s.is_empty() && s.chars().count() <= crate::window::MAX_TEXT_CHARS;
        (ok(class) && ok(title)).then(|| {
            SavedTarget::Window(WindowKey {
                class: class.to_string(),
                title: title.to_string(),
            })
        })
    }
}

/// What the capture will really share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Planned {
    Monitor(MonitorInfo),
    Window(WindowInfo),
}

impl Planned {
    pub fn label(&self) -> String {
        match self {
            Planned::Monitor(m) => m.label(),
            Planned::Window(w) => w.label(),
        }
    }

    /// The saved form of this target.
    pub fn saved(&self) -> SavedTarget {
        match self {
            Planned::Monitor(m) => SavedTarget::Monitor(m.id.clone()),
            Planned::Window(w) => SavedTarget::Window(w.key.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub target: Planned,
    /// Set when the saved choice had to be replaced: the window says so.
    pub note: Option<String>,
}

/// Find the saved target again, or fall back to the main monitor with a note. `None` only when
/// no monitor exists to fall back to.
///
/// A saved window is found by class and title; if the title changed (a document name) and
/// exactly one window of that class is open, that one is used. A minimised window cannot be
/// captured (no size, no pictures), so it counts as not found, with its own wording.
pub fn resolve(
    monitors: &[MonitorInfo],
    windows: &[WindowInfo],
    saved: Option<&SavedTarget>,
) -> Option<Resolution> {
    let key = match saved {
        Some(SavedTarget::Window(key)) => key,
        Some(SavedTarget::Monitor(id)) => return monitor_resolution(monitors, Some(id)),
        None => return monitor_resolution(monitors, None),
    };
    let usable = |w: &&WindowInfo| !w.minimised;
    if let Some(w) = windows.iter().filter(usable).find(|w| &w.key == key) {
        return Some(Resolution {
            target: Planned::Window(w.clone()),
            note: None,
        });
    }
    let same_class: Vec<&WindowInfo> = windows
        .iter()
        .filter(usable)
        .filter(|w| w.key.class == key.class)
        .collect();
    if let [only] = same_class[..] {
        return Some(Resolution {
            target: Planned::Window(only.clone()),
            note: Some(format!(
                "The window you chose earlier (\"{}\") is now called \"{}\"; sharing it.",
                key.title, only.key.title
            )),
        });
    }
    let fallback = monitor_resolution(monitors, None)?;
    let why = if windows.iter().any(|w| &w.key == key && w.minimised) {
        "is minimised"
    } else {
        "is not open"
    };
    let Planned::Monitor(m) = &fallback.target else {
        return None;
    };
    Some(Resolution {
        note: Some(format!(
            "The window you chose earlier (\"{}\") {why}; sharing {} instead.",
            key.title,
            m.label()
        )),
        target: fallback.target,
    })
}

fn monitor_resolution(monitors: &[MonitorInfo], saved: Option<&MonitorId>) -> Option<Resolution> {
    let choice = choose(monitors, saved)?;
    Some(Resolution {
        target: Planned::Monitor(choice.monitor.clone()),
        note: choice.note,
    })
}

/// One selectable line of the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub target: SavedTarget,
    pub label: String,
    pub is_window: bool,
    /// Windows that are minimised cannot be chosen until restored.
    pub minimised: bool,
    /// Extra text for the hover (the window class).
    pub detail: String,
}

/// The picker list: every monitor first (always shown), then the windows whose title or
/// class contains `filter` (case-insensitive; empty = all).
pub fn entries(monitors: &[MonitorInfo], windows: &[WindowInfo], filter: &str) -> Vec<Entry> {
    let needle = filter.trim().to_lowercase();
    let mut list: Vec<Entry> = monitors
        .iter()
        .map(|m| Entry {
            target: SavedTarget::Monitor(m.id.clone()),
            label: format!("Monitor {}", m.label()),
            is_window: false,
            minimised: false,
            detail: String::new(),
        })
        .collect();
    list.extend(
        windows
            .iter()
            .filter(|w| {
                needle.is_empty()
                    || w.key.title.to_lowercase().contains(&needle)
                    || w.key.class.to_lowercase().contains(&needle)
            })
            .map(|w| Entry {
                target: SavedTarget::Window(w.key.clone()),
                label: w.label(),
                is_window: true,
                minimised: w.minimised,
                detail: w.key.class.clone(),
            }),
    );
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::test_monitor;
    use crate::window::{accept, test_raw};

    fn monitors() -> Vec<MonitorInfo> {
        vec![
            test_monitor("DISPLAY1", 0, 0, 1920, 1080, true),
            test_monitor("DISPLAY2", 1920, 0, 1920, 1080, false),
        ]
    }

    fn win(handle: isize, class: &str, title: &str) -> WindowInfo {
        accept(test_raw(handle, class, title)).unwrap()
    }

    fn key(class: &str, title: &str) -> SavedTarget {
        SavedTarget::Window(WindowKey {
            class: class.into(),
            title: title.into(),
        })
    }

    #[test]
    fn the_saved_form_round_trips() {
        for t in [
            SavedTarget::Monitor(MonitorId(r"\\.\DISPLAY2".into())),
            key("Chrome_WidgetWin_1", "Tab: a \"quoted\" title — ünï"),
        ] {
            assert_eq!(SavedTarget::parse(&t.to_setting()), Some(t));
        }
    }

    #[test]
    fn unreadable_saved_text_is_none_not_a_failure() {
        for bad in [
            "",
            "monitor:",
            "window:",
            "window:OnlyClass",
            "window:\tTitle",
            "window:Class\t",
            "banana",
            "Window:C\tT",
        ] {
            assert_eq!(SavedTarget::parse(bad), None, "{bad:?}");
        }
        let long = format!("monitor:{}", "x".repeat(10_000));
        assert_eq!(SavedTarget::parse(&long), None);
        let long = format!("window:C\t{}", "x".repeat(10_000));
        assert_eq!(SavedTarget::parse(&long), None);
    }

    #[test]
    fn no_saved_target_is_the_main_monitor() {
        let r = resolve(&monitors(), &[], None).unwrap();
        assert!(matches!(&r.target, Planned::Monitor(m) if m.primary));
        assert!(r.note.is_none());
    }

    #[test]
    fn a_saved_monitor_keeps_the_monitor_rules() {
        let saved = SavedTarget::Monitor(MonitorId(r"\\.\DISPLAY2".into()));
        let r = resolve(&monitors(), &[], Some(&saved)).unwrap();
        assert!(matches!(&r.target, Planned::Monitor(m) if !m.primary));
        let gone = SavedTarget::Monitor(MonitorId(r"\\.\DISPLAY9".into()));
        let r = resolve(&monitors(), &[], Some(&gone)).unwrap();
        assert!(r.note.unwrap().contains("DISPLAY9"));
    }

    #[test]
    fn a_saved_window_is_found_by_class_and_title_not_by_handle() {
        let windows = [win(1, "Notepad", "a"), win(2, "Notepad", "b")];
        let r = resolve(&monitors(), &windows, Some(&key("Notepad", "b"))).unwrap();
        assert!(matches!(&r.target, Planned::Window(w) if w.handle == 2));
        assert!(r.note.is_none());
        assert_eq!(r.target.saved(), key("Notepad", "b"));
    }

    #[test]
    fn a_renamed_window_is_followed_only_when_it_is_the_only_one_of_its_class() {
        let one = [win(5, "Word", "Doc2 - Word")];
        let r = resolve(&monitors(), &one, Some(&key("Word", "Doc1 - Word"))).unwrap();
        assert!(matches!(&r.target, Planned::Window(w) if w.handle == 5));
        assert!(r.note.unwrap().contains("Doc1"));

        let two = [win(5, "Word", "Doc2 - Word"), win(6, "Word", "Doc3 - Word")];
        let r = resolve(&monitors(), &two, Some(&key("Word", "Doc1 - Word"))).unwrap();
        assert!(matches!(&r.target, Planned::Monitor(m) if m.primary));
    }

    #[test]
    fn a_window_that_is_gone_falls_back_to_the_main_monitor_and_says_so() {
        let r = resolve(&monitors(), &[], Some(&key("Notepad", "Old"))).unwrap();
        assert!(matches!(&r.target, Planned::Monitor(m) if m.primary));
        let note = r.note.unwrap();
        assert!(
            note.contains("Old") && note.contains("not open") && note.contains("DISPLAY1"),
            "{note}"
        );
    }

    #[test]
    fn a_minimised_window_is_not_started_on_and_the_note_says_why() {
        let mut w = test_raw(3, "Notepad", "Min");
        w.minimised = true;
        let windows = [accept(w).unwrap()];
        let r = resolve(&monitors(), &windows, Some(&key("Notepad", "Min"))).unwrap();
        assert!(matches!(&r.target, Planned::Monitor(_)));
        assert!(r.note.unwrap().contains("minimised"));
    }

    #[test]
    fn nothing_to_share_is_none() {
        assert!(resolve(&[], &[], Some(&key("C", "T"))).is_none());
        assert!(resolve(&[], &[], None).is_none());
    }

    #[test]
    fn the_list_has_the_monitors_first_and_filters_windows_only() {
        let windows = [
            win(1, "Notepad", "Untitled - Notepad"),
            win(2, "Chrome_WidgetWin_1", "Mail"),
        ];
        let all = entries(&monitors(), &windows, "");
        assert_eq!(all.len(), 4);
        assert!(!all[0].is_window && !all[1].is_window && all[2].is_window);
        assert!(all[0].label.starts_with("Monitor DISPLAY1"));

        let f = entries(&monitors(), &windows, "  NOTE ");
        assert_eq!(f.len(), 3);
        assert_eq!(f[2].target, key("Notepad", "Untitled - Notepad"));
        // The class matches too.
        assert_eq!(entries(&monitors(), &windows, "chrome").len(), 3);
        assert_eq!(entries(&monitors(), &windows, "zzz").len(), 2);
    }

    #[test]
    fn a_minimised_entry_is_marked_so_the_list_can_disable_it() {
        let mut w = test_raw(3, "C", "Min");
        w.minimised = true;
        let e = entries(&[], &[accept(w).unwrap()], "");
        assert!(e[0].minimised && e[0].label.contains("minimised"));
    }
}
