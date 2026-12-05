//! The input thread (W2, Windows only): remote pointer and keys become `SendInput` calls. No
//! `unsafe` here; the one call is in `sys/input.rs`.
//!
//! Input runs on its own thread. The presenter hands it over with `try_send` (a full channel
//! drops the input), and everything this thread calls returns at once (`SendInput` queues, the
//! monitor list is cached for a moment), so input can never hold up the capture or the network
//! (HANDOFF 2025-11-25, owner report t316u).

use crate::input_map::{
    pointer_target, BlockedHint, InputEvent, KeyState, PointerState, ProblemSink, WheelState,
    BLOCKED_MESSAGE, MONITOR_GONE_MESSAGE,
};
use crate::monitor::{MonitorId, MonitorInfo};
use crate::sys;
use mirrorwire_proto::control::RemoteInput;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Capacity of the channel from the presenter's route (drops when full).
const QUEUE: usize = 64;
/// How long a monitor list is reused (a resolution change shows up within this time).
const MONITORS_FRESH: Duration = Duration::from_millis(500);

/// Start the input thread for the shared monitor. It ends when every sender is dropped.
pub(crate) fn spawn(
    monitor: MonitorId,
    problem: ProblemSink,
) -> std::io::Result<mpsc::Sender<RemoteInput>> {
    let (tx, mut rx) = mpsc::channel::<RemoteInput>(QUEUE);
    std::thread::Builder::new()
        .name("mirrorwire-input".into())
        .spawn(move || {
            let mut injector = Injector::new(monitor, problem);
            while let Some(input) = rx.blocking_recv() {
                injector.handle(input);
            }
            injector.release_all();
        })?;
    Ok(tx)
}

struct Injector {
    monitor: MonitorId,
    problem: ProblemSink,
    pointer: PointerState,
    keys: KeyState,
    wheel: WheelState,
    hint: BlockedHint,
    monitors: Vec<MonitorInfo>,
    listed: Option<Instant>,
    /// The monitor message is showing (it must not clear the blocked hint's line).
    gone_shown: bool,
    blocked_shown: bool,
}

impl Injector {
    fn new(monitor: MonitorId, problem: ProblemSink) -> Self {
        Self {
            monitor,
            problem,
            pointer: PointerState::default(),
            keys: KeyState::default(),
            wheel: WheelState::default(),
            hint: BlockedHint::default(),
            monitors: Vec::new(),
            listed: None,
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
            RemoteInput::Pointer {
                phase,
                button,
                x,
                y,
                ..
            } => {
                self.refresh_monitors();
                let target = pointer_target(&self.monitors, &self.monitor, x, y);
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
            Some(MONITOR_GONE_MESSAGE)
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
