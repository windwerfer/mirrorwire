//! Reaching a presenter again after it ended the session (it restarted, or its user stopped
//! and started it): the policy, the retry loop, and the rules both viewers share (the desktop
//! viewer in `mirrorwire-app` and the Android viewer). Pairing stays by certificate
//! fingerprint: the loop never follows another certificate, and it ends on a final refusal.

use crate::diag::ConnectTrace;
use crate::discovery::{Browser, Presenter};
use crate::identity::Identity;
use crate::pairing::ConnectInfo;
use crate::transport::ViewerSession;
use mirrorwire_proto::control::DisplayInfo;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::time::Instant;

/// How long and how often a viewer whose presenter went away tries to reach it again. The
/// presenter's next start can take a while (wait for the old session and the UDP port, the
/// screen-share dialog), so the window is generous.
#[derive(Clone, Copy, Debug)]
pub struct ReconnectPolicy {
    /// Give up (with a message in the window) after this long without a new session.
    pub window: Duration,
    /// Pause between two attempts.
    pub interval: Duration,
    /// Handshake timeout of one attempt.
    pub attempt_timeout: Duration,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            window: Duration::from_secs(300),
            interval: Duration::from_secs(1),
            attempt_timeout: Duration::from_secs(4),
        }
    }
}

/// How a reconnect ended.
pub enum Reconnect<T> {
    /// A new session is up.
    Up(Box<T>),
    /// The user stopped the viewer meanwhile.
    Stopped,
    /// Give up; the text is for the window.
    GaveUp(String),
}

/// One finished session: what the caller returns, and whether the presenter (not the user)
/// ended it.
pub struct SessionEnd<T> {
    pub value: T,
    /// The presenter closed the connection: worth reconnecting. `false` for the user's stop,
    /// a local failure.
    pub peer_gone: bool,
    /// Why, for the log.
    pub reason: String,
}

/// Run sessions one after the other: `run` takes a connected session to its end, `again`
/// reaches the presenter again (see [`reconnect_viewer`]). With `policy == None` the viewer
/// ends with its first session (the headless `view` command). Used by the desktop and the
/// Android viewer.
pub async fn run_sessions<S, T, R, RFut, A, AFut>(
    first: S,
    policy: Option<ReconnectPolicy>,
    mut run: R,
    mut again: A,
) -> anyhow::Result<T>
where
    R: FnMut(S) -> RFut,
    RFut: Future<Output = anyhow::Result<SessionEnd<T>>>,
    A: FnMut(String, ReconnectPolicy) -> AFut,
    AFut: Future<Output = Reconnect<S>>,
{
    let mut session = first;
    loop {
        let end = run(session).await?;
        let Some(policy) = policy.filter(|_| end.peer_gone) else {
            return Ok(end.value);
        };
        match again(end.reason, policy).await {
            Reconnect::Up(next) => session = *next,
            Reconnect::Stopped => return Ok(end.value),
            Reconnect::GaveUp(msg) => return Err(anyhow::anyhow!(msg)),
        }
    }
}

/// An error that more attempts cannot fix: the presenter said no, or it is another presenter
/// than the pinned one. (Not [`crate::diag::is_logical_reject`]: its word search also
/// matches the "no answer" text of a plain timeout, which is exactly what to retry.)
pub fn is_final_refusal(err: &anyhow::Error) -> bool {
    let s = format!("{err:#}");
    !s.starts_with("No answer from")
        && (s.contains("presenter rejected connection")
            || s.contains("presenter fingerprint mismatch")
            || s.contains("presenter sent no certificate"))
}

/// A presenter that restarts may listen on another port or address: take the new ones from
/// mDNS, matched by the pinned certificate fingerprint. Returns whether the target changed.
pub fn refresh_target(target: &mut ConnectInfo, seen: &[Presenter]) -> bool {
    let Some(p) = seen
        .iter()
        .find(|p| p.fingerprint.eq_ignore_ascii_case(&target.fingerprint))
    else {
        return false;
    };
    if p.addr == target.addr && p.addrs == target.addrs {
        return false;
    }
    target.addr = p.addr;
    target.addrs = p.addrs.clone();
    true
}

/// What the window says while a reconnect runs (`None` clears it).
pub type Report<'a> = &'a (dyn Fn(Option<String>) + Sync);

/// Reach the presenter again with a real QUIC handshake and mDNS lookups.
#[allow(clippy::too_many_arguments)]
pub async fn reconnect_viewer(
    identity: &Identity,
    target: &mut ConnectInfo,
    viewer_name: &str,
    display: DisplayInfo,
    trace: &ConnectTrace,
    stop: &AtomicBool,
    policy: ReconnectPolicy,
    reason: &str,
    report: Report<'_>,
) -> Reconnect<ViewerSession> {
    let mut browser = match Browser::start() {
        Ok(b) => Some(b),
        Err(e) => {
            tracing::warn!("reconnect: no mDNS browser ({e:#}); keeping the old address");
            None
        }
    };
    let mut announced = || {
        browser
            .as_mut()
            .map(|b| b.poll().to_vec())
            .unwrap_or_default()
    };
    reconnect_with(
        target,
        stop,
        policy,
        reason,
        report,
        &mut announced,
        |t| async move {
            ViewerSession::connect_traced(
                identity,
                &t,
                viewer_name,
                display,
                trace,
                policy.attempt_timeout,
            )
            .await
        },
    )
    .await
}

/// The retry loop, with the handshake and the mDNS list injected (tests drive it with a fake
/// presenter and tokio's paused clock).
#[allow(clippy::too_many_arguments)]
pub async fn reconnect_with<T, F, Fut>(
    target: &mut ConnectInfo,
    stop: &AtomicBool,
    policy: ReconnectPolicy,
    reason: &str,
    report: Report<'_>,
    announced: &mut (dyn FnMut() -> Vec<Presenter> + Send),
    mut connect: F,
) -> Reconnect<T>
where
    F: FnMut(ConnectInfo) -> Fut,
    Fut: Future<Output = anyhow::Result<T>>,
{
    tracing::info!(
        "presenter ended the session ({reason}); trying to reach it again for up to {} s",
        policy.window.as_secs()
    );
    let started = Instant::now();
    let mut attempt = 0u32;
    loop {
        // Also before the first attempt: the old presenter is still shutting down.
        let until = Instant::now() + policy.interval;
        while Instant::now() < until && !stop.load(Ordering::Acquire) {
            tokio::time::sleep(Duration::from_millis(25).min(policy.interval)).await;
        }
        if stop.load(Ordering::Acquire) {
            report(None);
            return Reconnect::Stopped;
        }
        attempt += 1;
        if refresh_target(target, &announced()) {
            tracing::info!("reconnect: presenter now announced at {}", target.addr);
        }
        report(Some(format!(
            "The presenter ended the session. Reconnecting to {} …\nattempt {attempt}, {} s so far",
            target.addr,
            started.elapsed().as_secs()
        )));
        tracing::info!("reconnect attempt {attempt} to {}", target.addr);
        match connect(target.clone()).await {
            Ok(session) => {
                tracing::info!(
                    "reconnected to {} after {attempt} attempt(s), {:.1} s",
                    target.addr,
                    started.elapsed().as_secs_f64()
                );
                report(None);
                return Reconnect::Up(Box::new(session));
            }
            Err(e) if is_final_refusal(&e) => {
                tracing::warn!("reconnect refused: {e:#}");
                return Reconnect::GaveUp(format!(
                    "The presenter ended the session and did not accept the viewer again: {e:#}"
                ));
            }
            Err(e) => tracing::debug!("reconnect attempt {attempt} failed: {e:#}"),
        }
        if started.elapsed() >= policy.window {
            return Reconnect::GaveUp(format!(
                "The presenter ended the session and did not come back within {} s ({attempt} attempts). Start presenting again and reconnect.",
                policy.window.as_secs()
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;
    use std::sync::Mutex;

    const FP: &str = "ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12";

    fn target() -> ConnectInfo {
        ConnectInfo {
            addr: "192.168.1.5:47800".parse().unwrap(),
            addrs: Vec::new(),
            fingerprint: FP.into(),
            pairing_code: Some("123456".into()),
            name: None,
        }
    }

    fn announced(fp: &str, addr: &str) -> Presenter {
        Presenter {
            name: "p".into(),
            addr: addr.parse().unwrap(),
            addrs: vec![addr.parse().unwrap()],
            fingerprint: fp.into(),
            resolution: None,
            protocol: Some(mirrorwire_proto::PROTOCOL_VERSION),
        }
    }

    fn policy() -> ReconnectPolicy {
        ReconnectPolicy::default()
    }

    /// Runs on tokio's paused clock: the 300 s window passes in no real time and the outcome
    /// depends on the attempt count, not on sleeping.
    async fn run(
        stop: &AtomicBool,
        shown: &Mutex<Vec<Option<String>>>,
        mut announce: impl FnMut(u32) -> Vec<Presenter> + Send,
        mut handshake: impl FnMut(u32, &ConnectInfo) -> anyhow::Result<u32>,
    ) -> (Reconnect<u32>, ConnectInfo) {
        let mut t = target();
        let tries = AtomicU32::new(0);
        let mut list = || announce(tries.load(Ordering::Relaxed));
        let report = |m: Option<String>| shown.lock().unwrap().push(m);
        let r = reconnect_with(&mut t, stop, policy(), "test", &report, &mut list, |c| {
            let n = tries.fetch_add(1, Ordering::Relaxed) + 1;
            std::future::ready(handshake(n, &c))
        })
        .await;
        (r, t)
    }

    #[tokio::test(start_paused = true)]
    async fn a_restarted_presenter_is_followed_to_its_new_port_by_fingerprint() {
        let shown = Mutex::new(Vec::new());
        let stop = AtomicBool::new(false);
        let (r, t) = run(
            &stop,
            &shown,
            // From the 4th attempt on the presenter announces itself on a new port.
            |n| {
                if n >= 3 {
                    vec![announced(&FP.to_uppercase(), "192.168.1.5:47811")]
                } else {
                    vec![]
                }
            },
            |n, c| {
                if c.addr.port() == 47811 {
                    Ok(n)
                } else {
                    Err(anyhow::anyhow!(
                        "No answer from {} (UDP). timed out",
                        c.addr
                    ))
                }
            },
        )
        .await;
        assert!(matches!(r, Reconnect::Up(n) if *n == 4));
        assert_eq!(t.addr.port(), 47811);
        let shown = shown.lock().unwrap();
        assert!(shown
            .first()
            .unwrap()
            .as_deref()
            .unwrap()
            .contains("attempt 1"));
        assert!(shown.iter().filter(|m| m.is_some()).count() == 4);
        assert_eq!(shown.last().unwrap(), &None, "the overlay is cleared");
    }

    #[tokio::test(start_paused = true)]
    async fn another_certificate_is_not_followed_and_the_window_ends_it() {
        let shown = Mutex::new(Vec::new());
        let stop = AtomicBool::new(false);
        let (r, t) = run(
            &stop,
            &shown,
            |_| vec![announced(&"0".repeat(64), "192.168.1.9:47900")],
            |_, c| {
                assert_eq!(
                    c.addr.port(),
                    47800,
                    "never connects to the other presenter"
                );
                Err(anyhow::anyhow!(
                    "No answer from {} (UDP). timed out",
                    c.addr
                ))
            },
        )
        .await;
        let Reconnect::GaveUp(msg) = r else {
            panic!("should give up")
        };
        assert!(msg.contains("did not come back within 300 s"), "{msg}");
        assert_eq!(t.addr.port(), 47800);
        // About one attempt a second for five minutes.
        let n = shown.lock().unwrap().len();
        assert!((290..=301).contains(&n), "{n} attempts");
    }

    #[tokio::test(start_paused = true)]
    async fn a_final_refusal_ends_the_retries_at_once() {
        let shown = Mutex::new(Vec::new());
        let stop = AtomicBool::new(false);
        let (r, _) = run(
            &stop,
            &shown,
            |_| vec![],
            |n, _| match n {
                1 | 2 => Err(anyhow::anyhow!("connection reset by peer")),
                _ => Err(anyhow::anyhow!("presenter rejected connection: not paired")),
            },
        )
        .await;
        let Reconnect::GaveUp(msg) = r else {
            panic!("should give up")
        };
        assert!(msg.contains("did not accept the viewer again"), "{msg}");
        assert_eq!(shown.lock().unwrap().len(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn the_user_stopping_ends_the_loop_and_clears_the_message() {
        let shown = Mutex::new(Vec::new());
        let stop = AtomicBool::new(false);
        let stop_ref = &stop;
        let (r, _) = run(
            &stop,
            &shown,
            |_| vec![],
            |n, _| {
                if n == 2 {
                    stop_ref.store(true, Ordering::Release);
                }
                Err(anyhow::anyhow!("connection reset by peer"))
            },
        )
        .await;
        assert!(matches!(r, Reconnect::Stopped));
        assert_eq!(shown.lock().unwrap().last().unwrap(), &None);
    }

    #[test]
    fn a_restarted_presenter_is_found_again_by_its_certificate_on_a_new_port() {
        let mut t = target();
        assert!(!refresh_target(&mut t, &[]));
        assert!(!refresh_target(
            &mut t,
            &[announced(&"0".repeat(64), "192.168.1.9:1")]
        ));
        assert_eq!(t.addr.port(), 47800);
        assert!(refresh_target(
            &mut t,
            &[announced(&FP.to_uppercase(), "192.168.1.5:47811")]
        ));
        assert_eq!(t.addr, "192.168.1.5:47811".parse().unwrap());
        assert!(!refresh_target(
            &mut t,
            &[announced(FP, "192.168.1.5:47811")]
        ));
    }

    #[test]
    fn only_a_refusal_ends_the_retries_not_a_silent_presenter() {
        let e = |s: &str| anyhow::anyhow!("{s}");
        assert!(is_final_refusal(&e(
            "presenter rejected connection: not paired"
        )));
        assert!(is_final_refusal(&e(
            "presenter fingerprint mismatch: expected a, got b"
        )));
        assert!(!is_final_refusal(&e(
            "No answer from 1.2.3.4:5 (UDP). timed out waiting for pairing / stream info. fingerprint"
        )));
        assert!(!is_final_refusal(&e("connection reset by peer")));
    }

    fn end(peer_gone: bool, n: u32) -> anyhow::Result<SessionEnd<u32>> {
        Ok(SessionEnd {
            value: n,
            peer_gone,
            reason: "closed".into(),
        })
    }

    #[tokio::test]
    async fn a_session_the_presenter_ended_is_followed_by_the_next_one() {
        let runs = AtomicU32::new(0);
        let r = run_sessions(
            1u32,
            Some(policy()),
            |s| {
                let n = runs.fetch_add(1, Ordering::Relaxed) + 1;
                // The first two sessions end by the presenter, the third by the user.
                std::future::ready(end(n < 3, s))
            },
            |_, _| std::future::ready(Reconnect::Up(Box::new(runs.load(Ordering::Relaxed) + 10))),
        )
        .await
        .unwrap();
        assert_eq!(runs.load(Ordering::Relaxed), 3);
        assert_eq!(r, 12, "the last session's value");
    }

    #[tokio::test]
    async fn without_a_policy_the_viewer_ends_with_its_session() {
        let again = AtomicU32::new(0);
        let r = run_sessions(
            1u32,
            None,
            |s| std::future::ready(end(true, s)),
            |_, _| {
                again.fetch_add(1, Ordering::Relaxed);
                std::future::ready(Reconnect::Stopped)
            },
        )
        .await
        .unwrap();
        assert_eq!((r, again.load(Ordering::Relaxed)), (1, 0));
    }

    #[tokio::test]
    async fn the_users_own_stop_does_not_reconnect() {
        let again = AtomicU32::new(0);
        run_sessions(
            1u32,
            Some(policy()),
            |s| std::future::ready(end(false, s)),
            |_, _| {
                again.fetch_add(1, Ordering::Relaxed);
                std::future::ready(Reconnect::Stopped)
            },
        )
        .await
        .unwrap();
        assert_eq!(again.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn giving_up_is_an_error_for_the_window() {
        let r = run_sessions(
            1u32,
            Some(policy()),
            |s| std::future::ready(end(true, s)),
            |_, _| std::future::ready(Reconnect::GaveUp("did not come back".into())),
        )
        .await;
        assert_eq!(r.unwrap_err().to_string(), "did not come back");
    }
}
