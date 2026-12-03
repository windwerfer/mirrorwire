//! Waiting for a reply that an Objective-C completion handler sends from another thread, with a
//! deadline and a cancel flag (a start that waits for the user must end when Stop is pressed).
//! Pure std; tested on every platform.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitError {
    /// No reply within the deadline.
    Timeout,
    /// The cancel flag was raised first.
    Cancelled,
    /// The sender went away without replying.
    Gone,
}

/// Wait for one message on `rx` for at most `total`, looking at `cancel` every `step`.
pub fn wait_reply<T>(
    rx: &Receiver<T>,
    total: Duration,
    cancel: &AtomicBool,
    step: Duration,
) -> Result<T, WaitError> {
    let deadline = Instant::now() + total;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(WaitError::Cancelled);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        // Always poll once, even with no time left, so an already sent reply is taken.
        match rx.recv_timeout(left.min(step)) {
            Ok(v) => return Ok(v),
            Err(RecvTimeoutError::Disconnected) => return Err(WaitError::Gone),
            Err(RecvTimeoutError::Timeout) => {
                if left <= step {
                    return Err(WaitError::Timeout);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    const STEP: Duration = Duration::from_millis(5);

    #[test]
    fn a_reply_already_sent_is_taken_even_with_no_time_left() {
        let (tx, rx) = channel();
        assert!(tx.send(7).is_ok());
        let no = AtomicBool::new(false);
        assert_eq!(wait_reply(&rx, Duration::ZERO, &no, STEP), Ok(7));
    }

    #[test]
    fn no_reply_times_out() {
        let (_tx, rx) = channel::<u8>();
        let no = AtomicBool::new(false);
        assert_eq!(
            wait_reply(&rx, Duration::ZERO, &no, STEP),
            Err(WaitError::Timeout)
        );
    }

    #[test]
    fn cancel_wins_over_waiting() {
        let (_tx, rx) = channel::<u8>();
        let yes = AtomicBool::new(true);
        assert_eq!(
            wait_reply(&rx, Duration::from_secs(60), &yes, STEP),
            Err(WaitError::Cancelled)
        );
    }

    #[test]
    fn a_dropped_sender_is_reported_not_waited_out() {
        let (tx, rx) = channel::<u8>();
        drop(tx);
        let no = AtomicBool::new(false);
        assert_eq!(
            wait_reply(&rx, Duration::from_secs(60), &no, STEP),
            Err(WaitError::Gone)
        );
    }
}
