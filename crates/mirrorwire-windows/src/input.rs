//! The input thread (W2, Windows only): remote pointer and keys become `SendInput` calls. No
//! `unsafe` here; the one call is in `sys/input.rs`.
//!
//! Input runs on its own thread. The presenter hands it over with `try_send` (a full channel
//! drops the input), and everything this thread calls returns at once (`SendInput` queues, the
//! monitor list is cached for a moment), so input can never hold up the capture or the network
//! (HANDOFF 2025-11-25, owner report t316u).

use crate::input_map::{
    key_tap, pointer_target, BlockedHint, InputEvent, PointerState, ProblemSink, BLOCKED_MESSAGE,
    MONITOR_GONE_MESSAGE,
};
use crate::monitor::{MonitorId, MonitorInfo};
use crate::sys;
use mirrorwire_proto::control::{PointerPhase, RemoteInput};
use mirrorwire_proto::input::{KeyPhase, PointerButton};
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
            injector.release_button();
        })?;
    Ok(tx)
}

struct Injector {
    monitor: MonitorId,
    problem: ProblemSink,
    pointer: PointerState,
    hint: BlockedHint,
    monitors: Vec<MonitorInfo>,
    listed: Option<Instant>,
    /// The monitor message is showing (it must not clear the blocked hint's line).
    gone_shown: bool,
    blocked_shown: bool,
    /// Kinds of protocol 15 input already reported as ignored.
    unmapped_logged: Vec<&'static str>,
}

impl Injector {
    fn new(monitor: MonitorId, problem: ProblemSink) -> Self {
        Self {
            monitor,
            problem,
            pointer: PointerState::default(),
            hint: BlockedHint::default(),
            monitors: Vec::new(),
            listed: None,
            gone_shown: false,
            blocked_shown: false,
            unmapped_logged: Vec::new(),
        }
    }

    fn handle(&mut self, input: RemoteInput) {
        match input {
            // Switching the pen off while a stroke is down must not leave the button pressed.
            RemoteInput::PenMode(false) => self.release_button(),
            RemoteInput::PenMode(true) => {}
            // A viewer that left with the button down.
            RemoteInput::ReleaseAll => self.release_button(),
            // Press taps the key (the slide remote's four keys); the release has nothing
            // left to do. Every other key waits for plan W3.
            RemoteInput::Key {
                phase: KeyPhase::Up,
                ..
            } => {}
            RemoteInput::Key {
                phase: KeyPhase::Down,
                key,
            } => match key_tap(key) {
                Some(events) => self.send(&events),
                None => self.unmapped("a key other than Right, Left, Space or Escape"),
            },
            RemoteInput::Scroll { .. } => self.unmapped("scrolling"),
            RemoteInput::Pointer { button, phase, .. }
                if button != PointerButton::Left && phase != PointerPhase::Move =>
            {
                self.unmapped("the right and middle button")
            }
            RemoteInput::Pointer { phase, x, y, .. } => {
                self.refresh_monitors();
                let target = pointer_target(&self.monitors, &self.monitor, x, y);
                self.set_gone(target.is_none());
                let Some((nx, ny)) = target else {
                    self.pointer = PointerState::default();
                    return;
                };
                if let Some(event) = self.pointer.event_for(phase, nx, ny) {
                    self.send(&[event]);
                }
            }
        }
    }

    /// Protocol 15 input the Windows presenter does not map yet (plan W3): ignored, logged
    /// once per kind so the log shows why a viewer's scroll or key does nothing.
    fn unmapped(&mut self, what: &'static str) {
        if !self.unmapped_logged.contains(&what) {
            self.unmapped_logged.push(what);
            tracing::info!("input: ignoring {what} from the viewer (not mapped on Windows yet)");
        }
    }

    fn release_button(&mut self) {
        if let Some(event) = self.pointer.force_release() {
            self.send(&[event]);
        }
    }

    fn send(&mut self, events: &[InputEvent]) {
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
