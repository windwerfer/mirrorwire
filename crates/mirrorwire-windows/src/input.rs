//! The input thread (W2, Windows only): remote pointer and keys become `SendInput` calls. No
//! `unsafe` here; the one call is in `sys/input.rs`.
//!
//! Input runs on its own thread. The presenter hands it over with `try_send` (a full channel
//! drops the input), and everything this thread calls returns at once (`SendInput` queues, the
//! monitor list is cached for a moment), so input can never hold up the capture or the network
//! (HANDOFF 2025-11-25, owner report t316u).

use crate::input_map::{
    pointer_in_rect, pointer_target, text_events, window_input_rect, BlockedHint, InputEvent,
    InputTarget, KeyState, PointerState, ProblemSink, WheelState, BLOCKED_MESSAGE,
    MONITOR_GONE_MESSAGE, WINDOW_GONE_MESSAGE,
};
use crate::monitor::MonitorInfo;
use crate::sys;
use crate::window::WindowState;
use mirrorwire_proto::control::RemoteInput;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Capacity of the channel from the presenter's route (drops when full).
const QUEUE: usize = 64;
/// Typed-text events handed to `SendInput` per call (`sys::input::MAX_EVENTS`).
const TEXT_EVENTS_PER_CALL: usize = 32;
/// How long a monitor list is reused (a resolution change shows up within this time).
const MONITORS_FRESH: Duration = Duration::from_millis(500);
/// How long the shared window's rectangle is reused (a moved window shows up within this time;
/// one `DwmGetWindowAttribute` call is cheap, a pen sends hundreds of points a second).
const WINDOW_FRESH: Duration = Duration::from_millis(50);

/// Start the input thread for the shared monitor or window. It ends when every sender is dropped.
pub(crate) fn spawn(
    target: InputTarget,
    problem: ProblemSink,
) -> std::io::Result<mpsc::Sender<RemoteInput>> {
    let (tx, mut rx) = mpsc::channel::<RemoteInput>(QUEUE);
    std::thread::Builder::new()
        .name("mirrorwire-input".into())
        .spawn(move || {
            let mut injector = Injector::new(target, problem);
            while let Some(input) = rx.blocking_recv() {
                injector.handle(input);
            }
            injector.release_all();
        })?;
    Ok(tx)
}

struct Injector {
    target: InputTarget,
    problem: ProblemSink,
    pointer: PointerState,
    keys: KeyState,
    wheel: WheelState,
    hint: BlockedHint,
    monitors: Vec<MonitorInfo>,
    listed: Option<Instant>,
    /// The shared window's state, looked at `WINDOW_FRESH` ago.
    window: Option<(Instant, WindowState)>,
    /// The monitor message is showing (it must not clear the blocked hint's line).
    gone_shown: bool,
    blocked_shown: bool,
}

impl Injector {
    fn new(target: InputTarget, problem: ProblemSink) -> Self {
        Self {
            target,
            problem,
            pointer: PointerState::default(),
            keys: KeyState::default(),
            wheel: WheelState::default(),
            hint: BlockedHint::default(),
            monitors: Vec::new(),
            listed: None,
            window: None,
            gone_shown: false,
            blocked_shown: false,
        }
    }

    fn handle(&mut self, input: RemoteInput) {
        match input {
            // Switching the pen off, or a viewer that left, while a button or a key is down
            // must not leave it pressed (a stuck Shift or Ctrl is worse than an extra event).
            RemoteInput::PenMode(false) | RemoteInput::ReleaseAll => self.release_all(),
            RemoteInput::PenMode(true) => {}
            RemoteInput::Key { phase, key } => {
                if let Some(event) = self.keys.event_for(phase, key) {
                    self.send(&[event]);
                }
            }
            RemoteInput::Scroll { dx, dy } => {
                let events = self.wheel.push(dx, dy);
                if !events.is_empty() {
                    self.send(&events);
                }
            }
            RemoteInput::Text(text) => {
                // Up to 256 events for 64 astral characters; `send` takes 32 at a time.
                for chunk in text_events(text.as_str()).chunks(TEXT_EVENTS_PER_CALL) {
                    self.send(chunk);
                }
            }
            RemoteInput::Pointer {
                phase,
                button,
                x,
                y,
                ..
            } => {
                let target = self.target_point(x, y);
                self.set_gone(target.is_none());
                let Some((nx, ny)) = target else {
                    // Nowhere to put the pointer: let go of what is held, where it was.
                    let releases = self.pointer.force_release();
                    self.send(&releases);
                    return;
                };
                if let Some(event) = self.pointer.event_for(phase, button, nx, ny) {
                    self.send(&[event]);
                }
            }
        }
    }

    /// Where a wire point lands on the shared monitor or window now; `None` when it is not
    /// available (gone, unplugged, minimised).
    fn target_point(&mut self, x: u16, y: u16) -> Option<(i32, i32)> {
        self.refresh_monitors();
        match self.target.clone() {
            InputTarget::Monitor(id) => pointer_target(&self.monitors, &id, x, y),
            InputTarget::Window(handle) => {
                let rect = window_input_rect(self.window_state(handle))?;
                pointer_in_rect(&self.monitors, rect, x, y)
            }
        }
    }

    fn window_state(&mut self, handle: isize) -> WindowState {
        match self.window {
            Some((at, state)) if at.elapsed() < WINDOW_FRESH => state,
            _ => {
                let state = sys::windows::state(handle);
                self.window = Some((Instant::now(), state));
                state
            }
        }
    }

    /// Release every held button and key and forget a half-collected wheel notch.
    fn release_all(&mut self) {
        let mut events = self.pointer.force_release();
        events.extend(self.keys.force_release());
        self.wheel.clear();
        self.send(&events);
    }

    fn send(&mut self, events: &[InputEvent]) {
        if events.is_empty() {
            return;
        }
        let accepted = sys::input::send(events);
        if let Some(blocked) = self.hint.observe(events.len(), accepted) {
            if blocked {
                tracing::warn!(
                    "input: SendInput took {accepted} of {} events (blocked, probably by an \
                     elevated window)",
                    events.len()
                );
            }
            self.blocked_shown = blocked;
            self.show();
        }
    }

    fn set_gone(&mut self, gone: bool) {
        if self.gone_shown != gone {
            self.gone_shown = gone;
            self.show();
        }
    }

    /// One line at a time; a missing monitor outranks the blocked hint.
    fn show(&self) {
        let line = if self.gone_shown {
            Some(match self.target {
                InputTarget::Monitor(_) => MONITOR_GONE_MESSAGE,
                InputTarget::Window(_) => WINDOW_GONE_MESSAGE,
            })
        } else if self.blocked_shown {
            Some(BLOCKED_MESSAGE)
        } else {
            None
        };
        (self.problem)(line.map(str::to_string));
    }

    fn refresh_monitors(&mut self) {
        let stale = self.listed.is_none_or(|t| t.elapsed() >= MONITORS_FRESH);
        if stale {
            self.monitors = sys::monitors::enumerate();
            self.listed = Some(Instant::now());
        }
    }
}
