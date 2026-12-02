//! The viewer's per-session choices, and re-sending them to every new presenter session.
//!
//! A presenter session starts from defaults (video on, minimum bitrate automatic, pen off).
//! The viewer's window keeps what the user chose across a reconnect (the presenter ended the
//! session and a new one is up), so whatever differs from those defaults must be sent again
//! or the new session silently ignores it (Pen strokes do nothing, no-video mode still gets
//! video). Both viewers (desktop and Android) call [`ChoiceSync::sync`] every frame and
//! after a change; it is cheap and sends only what the current session does not know yet.
//!
//! Not state, so not here: pen pressure (rides on each `pointer`), presenter-remote keys
//! (events), `link_report` and `bottleneck` (the session loop produces them afresh), and the
//! purely local choices (pixel-exact, fullscreen, overlay).

use mirrorwire_proto::control::Control;
use tokio::sync::mpsc::UnboundedSender;

/// What the user has chosen that the presenter must know.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Choices {
    /// The viewer shows no video ("Wacom pen" / "PowerPoint remote only").
    pub video_paused: bool,
    /// Lowest bitrate the adaptive bitrate may cut to, kbit/s; 0 = automatic.
    pub min_bitrate_kbps: u32,
    /// The Pen button is on. Sending it makes a new presenter ask its desktop for pointer
    /// permission again (its dialog appears now, not on the first stroke).
    pub pen_mode: bool,
}

/// Remembers which session already knows which choices.
#[derive(Debug, Default)]
pub struct ChoiceSync {
    /// The control channel of the session the `known` values belong to.
    session: Option<UnboundedSender<Control>>,
    /// What that session has been told (a fresh session starts at the defaults).
    known: Choices,
}

impl ChoiceSync {
    /// Send what `control`'s session does not know yet. `None` (between sessions) sends
    /// nothing. A control channel that is not the one seen before is a new session: it starts
    /// at the defaults, so everything else is sent. Returns the messages sent.
    pub fn sync(&mut self, control: Option<&UnboundedSender<Control>>, want: Choices) -> usize {
        let Some(tx) = control else {
            self.session = None;
            return 0;
        };
        if !self.session.as_ref().is_some_and(|s| s.same_channel(tx)) {
            self.session = Some(tx.clone());
            self.known = Choices::default();
        }
        let mut sent = 0;
        // Pen last: its permission dialog should not come before the no-video state is known.
        if want.video_paused != self.known.video_paused {
            let _ = tx.send(Control::VideoPaused {
                paused: want.video_paused,
            });
            self.known.video_paused = want.video_paused;
            sent += 1;
        }
        if want.min_bitrate_kbps != self.known.min_bitrate_kbps {
            let _ = tx.send(Control::MinBitrate {
                kbps: want.min_bitrate_kbps,
            });
            self.known.min_bitrate_kbps = want.min_bitrate_kbps;
            sent += 1;
        }
        if want.pen_mode != self.known.pen_mode {
            let _ = tx.send(Control::PenMode { on: want.pen_mode });
            self.known.pen_mode = want.pen_mode;
            sent += 1;
        }
        sent
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    fn drain(rx: &mut mpsc::UnboundedReceiver<Control>) -> Vec<Control> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    const ALL_ON: Choices = Choices {
        video_paused: true,
        min_bitrate_kbps: 12_000,
        pen_mode: true,
    };

    #[test]
    fn a_new_session_gets_every_choice_that_differs_from_the_defaults() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut sync = ChoiceSync::default();
        assert_eq!(sync.sync(Some(&tx), ALL_ON), 3);
        assert_eq!(
            drain(&mut rx),
            vec![
                Control::VideoPaused { paused: true },
                Control::MinBitrate { kbps: 12_000 },
                Control::PenMode { on: true },
            ]
        );
        // Nothing new: nothing sent.
        assert_eq!(sync.sync(Some(&tx), ALL_ON), 0);
        assert!(drain(&mut rx).is_empty());
    }

    #[test]
    fn defaults_are_not_sent_to_a_fresh_session() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut sync = ChoiceSync::default();
        assert_eq!(sync.sync(Some(&tx), Choices::default()), 0);
        assert!(drain(&mut rx).is_empty());
    }

    #[test]
    fn a_change_is_sent_once() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut sync = ChoiceSync::default();
        sync.sync(Some(&tx), ALL_ON);
        drain(&mut rx);
        let off = Choices {
            pen_mode: false,
            ..ALL_ON
        };
        assert_eq!(sync.sync(Some(&tx), off), 1);
        assert_eq!(drain(&mut rx), vec![Control::PenMode { on: false }]);
    }

    #[test]
    fn a_reconnect_sends_the_choices_again_even_if_no_frame_saw_the_gap() {
        let (tx1, mut rx1) = mpsc::unbounded_channel();
        let mut sync = ChoiceSync::default();
        sync.sync(Some(&tx1), ALL_ON);
        drain(&mut rx1);
        // The next session's channel arrives with no `None` in between.
        let (tx2, mut rx2) = mpsc::unbounded_channel();
        assert_eq!(sync.sync(Some(&tx2), ALL_ON), 3);
        assert_eq!(drain(&mut rx2).len(), 3);
        assert!(drain(&mut rx1).is_empty());
    }

    #[test]
    fn nothing_is_sent_between_sessions_and_the_next_one_gets_everything() {
        let (tx1, _rx1) = mpsc::unbounded_channel();
        let mut sync = ChoiceSync::default();
        sync.sync(Some(&tx1), ALL_ON);
        assert_eq!(sync.sync(None, ALL_ON), 0);
        let (tx2, mut rx2) = mpsc::unbounded_channel();
        assert_eq!(sync.sync(Some(&tx2), ALL_ON), 3);
        assert_eq!(drain(&mut rx2).len(), 3);
    }
}
