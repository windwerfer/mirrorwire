//! Pointer and key injection through `CGEvent` (M2, macOS only). No `unsafe` here: the
//! `objc2-core-graphics` event functions used are safe; the Accessibility calls live in
//! `sys.rs`.
//!
//! The input runs on its own thread. The presenter hands input over with `try_send` (a full
//! channel drops it), and everything this thread calls returns at once (event creation and
//! `CGEventPost` are non-blocking, the trust answer is cached), so input can never hold up the
//! capture or the network (HANDOFF 2025-11-25, owner report t316u).

use crate::coords::{map_to_display, DisplayBounds};
use crate::input_map::{keycode, PointerEvent, PointerState};
use crate::sys;
use crate::trust::{InputGate, ProblemSink, DISPLAY_GONE_MESSAGE, NOT_TRUSTED_MESSAGE};
use mirrorwire_proto::control::{PointerPhase, RemoteInput};
use mirrorwire_proto::input::{HidKey, KeyPhase, PointerButton};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{
    CGDisplayBounds, CGEvent, CGEventField, CGEventSource, CGEventSourceStateID,
    CGEventTapLocation, CGEventType, CGMouseButton,
};
use std::time::Instant;
use tokio::sync::mpsc;

/// Capacity of the channel from the presenter's route (drops when full).
const QUEUE: usize = 64;

/// Start the input thread for the captured display `display_id`. The thread ends when every
/// sender is dropped.
pub(crate) fn spawn(
    display_id: u32,
    problem: ProblemSink,
) -> std::io::Result<mpsc::Sender<RemoteInput>> {
    let (tx, mut rx) = mpsc::channel::<RemoteInput>(QUEUE);
    std::thread::Builder::new()
        .name("mirrorwire-input".into())
        .spawn(move || {
            let mut injector = Injector::new(display_id, problem);
            while let Some(input) = rx.blocking_recv() {
                injector.handle(input);
            }
        })?;
    Ok(tx)
}

struct Injector {
    display_id: u32,
    problem: ProblemSink,
    gate: InputGate,
    pointer: PointerState,
    source: Option<objc2_core_foundation::CFRetained<CGEventSource>>,
    /// The line currently shown, so the sink is called only on a change.
    shown: Option<&'static str>,
    /// Permission state last reported (the display message must not hide the permission one).
    trusted: bool,
    /// Kinds of protocol 15 input already reported as ignored.
    unmapped_logged: Vec<&'static str>,
}

impl Injector {
    fn new(display_id: u32, problem: ProblemSink) -> Self {
        Self {
            display_id,
            problem,
            gate: InputGate::default(),
            pointer: PointerState::default(),
            source: CGEventSource::new(CGEventSourceStateID::HIDSystemState),
            shown: None,
            trusted: true,
            unmapped_logged: Vec::new(),
        }
    }

    fn show(&mut self, line: Option<&'static str>) {
        if self.shown != line {
            self.shown = line;
            (self.problem)(line.map(str::to_string));
        }
    }

    fn handle(&mut self, input: RemoteInput) {
        let release = matches!(input, RemoteInput::PenMode(false) | RemoteInput::ReleaseAll);
        if release {
            return; // nothing to ask or to post
        }
        let check = self.gate.check(Instant::now(), sys::accessibility_trusted);
        if let Some(trusted) = check.changed_to {
            self.trusted = trusted;
            self.show((!trusted).then_some(NOT_TRUSTED_MESSAGE));
            if !trusted {
                tracing::warn!("input: Accessibility permission missing; input is dropped");
            }
        }
        if check.prompt_now {
            // Registers MirrorWire in the Accessibility list and shows the system prompt.
            tracing::info!("input: asking for the Accessibility permission");
            sys::prompt_accessibility();
        }
        if !check.deliver {
            self.pointer.reset();
            return;
        }
        match input {
            RemoteInput::PenMode(_) | RemoteInput::ReleaseAll => {}
            // Press taps the key (the slide remote's four keys); every other key, scroll and
            // the right and middle button wait for the macOS protocol 15 milestone (D28).
            RemoteInput::Key {
                phase: KeyPhase::Up,
                ..
            } => {}
            RemoteInput::Key {
                phase: KeyPhase::Down,
                key,
            } => {
                if !self.tap(key) {
                    self.unmapped("a key other than Right, Left, Space or Escape");
                }
            }
            RemoteInput::Scroll { .. } => self.unmapped("scrolling"),
            RemoteInput::Text(_) => self.unmapped("typed text"),
            RemoteInput::Pointer { button, phase, .. }
                if button != PointerButton::Left && phase != PointerPhase::Move =>
            {
                self.unmapped("the right and middle button")
            }
            RemoteInput::Pointer { phase, x, y, .. } => {
                let Some(event) = self.pointer.event_for(phase) else {
                    return;
                };
                let Some(bounds) = display_bounds(self.display_id) else {
                    self.pointer.reset();
                    if self.trusted {
                        self.show(Some(DISPLAY_GONE_MESSAGE));
                    }
                    return;
                };
                if self.trusted && self.shown == Some(DISPLAY_GONE_MESSAGE) {
                    self.show(None);
                }
                let (px, py) = map_to_display(x, y, &bounds);
                if !self.post_pointer(event, px, py) {
                    tracing::warn!("input: the system refused to create a pointer event");
                }
            }
        }
    }

    fn post_pointer(&self, event: PointerEvent, x: f64, y: f64) -> bool {
        let kind = match event {
            PointerEvent::Moved => CGEventType::MouseMoved,
            PointerEvent::LeftDown => CGEventType::LeftMouseDown,
            PointerEvent::LeftDragged => CGEventType::LeftMouseDragged,
            PointerEvent::LeftUp => CGEventType::LeftMouseUp,
        };
        let Some(ev) = CGEvent::new_mouse_event(
            self.source.as_deref(),
            kind,
            CGPoint { x, y },
            CGMouseButton::Left,
        ) else {
            return false;
        };
        if matches!(event, PointerEvent::LeftDown | PointerEvent::LeftUp) {
            CGEvent::set_integer_value_field(Some(&ev), CGEventField::MouseEventClickState, 1);
        }
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&ev));
        true
    }

    /// Protocol 15 input this presenter does not map yet: ignored, logged once per kind.
    fn unmapped(&mut self, what: &'static str) {
        if !self.unmapped_logged.contains(&what) {
            self.unmapped_logged.push(what);
            tracing::info!("input: ignoring {what} from the viewer (not mapped on macOS yet)");
        }
    }

    /// A key tap: press, then release. `false` when the key has no mapping here.
    fn tap(&self, key: HidKey) -> bool {
        let Some(code) = keycode(key) else {
            return false;
        };
        for down in [true, false] {
            match CGEvent::new_keyboard_event(self.source.as_deref(), code, down) {
                Some(ev) => CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&ev)),
                None => {
                    tracing::warn!("input: the system refused to create a key event");
                    return true;
                }
            }
        }
        true
    }
}

/// The display's frame in global points, `None` when it is gone or reports nonsense.
fn display_bounds(display_id: u32) -> Option<DisplayBounds> {
    let r = CGDisplayBounds(display_id);
    DisplayBounds::new(r.origin.x, r.origin.y, r.size.width, r.size.height)
}
