//! QUIC transport. One reliable bidirectional stream carries control messages
//! (hello, pairing, keyframe requests, clock pings); video goes out as
//! unreliable datagrams so a lost packet never stalls later frames.

mod input_gate;
mod link;
mod presenter;
mod viewer;

pub use link::{rate_summary, LinkControl, LinkState};
pub use presenter::{
    should_drop_for_backlog, KeyframeGate, OutgoingFrame, Presenter, PresenterConfig,
};
pub use viewer::ViewerSession;

use anyhow::Result;
use mirrorwire_proto::control::Control;
use mirrorwire_proto::PROTOCOL_VERSION;
use quinn::{RecvStream, SendStream, TransportConfig};
use std::sync::Arc;
use std::time::Duration;

/// Presenter datagram queue. At Wi-Fi rates 2 MiB is ~100–150 ms of video.
pub const DATAGRAM_SEND_BUFFER: usize = 2 << 20;

fn transport_config() -> Arc<TransportConfig> {
    let mut t = TransportConfig::default();
    t.datagram_receive_buffer_size(Some(32 << 20));
    // Bounded so frames can't pile up inside QUIC: the send loop drops a
    // delta frame (and asks for a keyframe) instead of queueing behind this.
    t.datagram_send_buffer_size(DATAGRAM_SEND_BUFFER);
    t.send_window(8 * 1024 * 1024);
    t.receive_window(quinn::VarInt::from_u32(16 * 1024 * 1024));
    t.stream_receive_window(quinn::VarInt::from_u32(4 * 1024 * 1024));
    // Default initial RTT is 333 ms, which paces a small window down to
    // tens of kilobits. A LAN RTT is a couple of milliseconds.
    t.initial_rtt(Duration::from_millis(2));
    t.keep_alive_interval(Some(Duration::from_secs(1)));
    t.max_idle_timeout(Some(quinn::IdleTimeout::from(quinn::VarInt::from_u32(
        10_000,
    ))));
    t.congestion_controller_factory(crate::lan_cc::factory());
    Arc::new(t)
}

async fn write_msg(send: &mut SendStream, msg: &Control) -> Result<()> {
    send.write_all(&msg.encode()).await?;
    Ok(())
}

async fn read_body(recv: &mut RecvStream) -> Result<Vec<u8>> {
    let mut len = [0u8; 4];
    recv.read_exact(&mut len).await?;
    let len = Control::check_len(u32::from_be_bytes(len))?;
    let mut body = vec![0u8; len];
    recv.read_exact(&mut body).await?;
    Ok(body)
}

async fn read_msg(recv: &mut RecvStream) -> Result<Control> {
    Control::decode_body(&read_body(recv).await?)
}

/// What a viewer of `protocol` is told (and the presenter window lists).
fn version_mismatch(protocol: u32) -> String {
    let side = if protocol < PROTOCOL_VERSION {
        "viewer"
    } else {
        "presenter"
    };
    format!(
        "version mismatch: the presenter speaks protocol {PROTOCOL_VERSION}, the viewer {protocol}; update the {side} to the same MirrorWire release"
    )
}

pub fn ms(later_us: u64, earlier_us: u64) -> f64 {
    (later_us as i64).saturating_sub(earlier_us as i64) as f64 / 1000.0
}

#[cfg(test)]
mod tests {
    use super::input_gate::InputGate;
    use super::*;
    use crate::diag::{no_answer_message, ConnectTrace};
    use crate::identity::Identity;
    use crate::pairing::ConnectInfo;
    use bytes::Bytes;
    use mirrorwire_proto::control::{CursorMode, DisplayInfo, QueueDelay, StreamInfo};
    use mirrorwire_proto::cursor::{CursorEvent, CursorImage, PointerUpdate};
    use mirrorwire_proto::fec::{FecMode, LinkStats};
    use std::net::SocketAddr;
    use std::net::{IpAddr, Ipv4Addr};
    use std::time::Instant;
    use tokio::sync::mpsc;

    /// The presenter's cursor is its own datagram per position change: no video frame is
    /// needed to carry it, none is coalesced or rate limited on the way (the rate is whatever
    /// the capture source reports, e.g. 60+ Hz), and the viewer applies each one as it arrives
    /// (the caller then repaints the overlay, see the viewer wiring tests).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn every_cursor_position_is_its_own_datagram_without_any_video_frame() {
        use mirrorwire_proto::cursor::PointerTool;
        const MOVES: i32 = 120;
        let dir = std::env::temp_dir().join(format!("mirrorwire-cursor60-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let presenter_id = Identity::generate().unwrap();
        let (cursor_tx, cursor_rx) = mpsc::channel(1024);
        let presenter = Presenter::start(
            &presenter_id,
            PresenterConfig {
                bind: "127.0.0.1:0".parse().unwrap(),
                stream_info: StreamInfo {
                    width: 64,
                    height: 64,
                    fps: 1,
                    codec: "h264".into(),
                    encoder: "test".into(),
                    bitrate_kbps: 1,
                    intra_refresh: false,
                    cursor: CursorMode::Separate,
                    fec: String::new(),
                },
                pairing_code: None,
                config_dir: dir.clone(),
                attempts: Default::default(),
                cursor_events: Some(cursor_rx),
                remote_keys: None,
                fec: LinkControl::new(FecMode::Auto),
            },
            Arc::new(|| {}),
        )
        .unwrap();
        let target = ConnectInfo {
            addr: presenter.local_addr,
            addrs: Vec::new(),
            fingerprint: presenter_id.fingerprint(),
            pairing_code: None,
            name: None,
        };
        let viewer = ViewerSession::connect(&Identity::generate().unwrap(), &target, "test")
            .await
            .unwrap();
        for i in 1..=MOVES {
            let p = PointerUpdate {
                seq: 0,
                tool: PointerTool::Cursor,
                visible: true,
                x: i,
                y: 2 * i,
                frame_w: 1920,
                frame_h: 1080,
                image_id: 0,
                capture_us: 1,
            };
            cursor_tx.send(CursorEvent::Pointer(p)).await.unwrap();
        }
        let mut seen = 0;
        let mut last_seq = 0;
        tokio::time::timeout(Duration::from_secs(5), async {
            while seen < MOVES {
                let d = viewer.conn.read_datagram().await.unwrap();
                // A pointer datagram is consumed here and never reaches video reassembly.
                assert!(
                    viewer.handle_pointer_datagram(&d),
                    "only pointers: no video was sent"
                );
                seen += 1;
                let latest = viewer.cursor.lock().unwrap().latest().unwrap();
                assert!(latest.seq > last_seq, "positions arrive in order");
                last_seq = latest.seq;
                assert_eq!((latest.x, latest.y), (seen, 2 * seen));
            }
        })
        .await
        .expect("all cursor positions arrive");
        assert_eq!(viewer.cursor.lock().unwrap().updates, MOVES as u64);
        assert_eq!(viewer.cursor.lock().unwrap().stale, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cursor_video_and_link_reports_reach_the_other_side() {
        use mirrorwire_proto::cursor::PointerTool;
        let dir = std::env::temp_dir().join(format!("mirrorwire-cursor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let presenter_id = Identity::generate().unwrap();
        let (cursor_tx, cursor_rx) = mpsc::channel(16);
        let presenter = Presenter::start(
            &presenter_id,
            PresenterConfig {
                bind: "127.0.0.1:0".parse().unwrap(),
                stream_info: StreamInfo {
                    width: 64,
                    height: 64,
                    fps: 60,
                    codec: "h264".into(),
                    encoder: "test".into(),
                    bitrate_kbps: 1,
                    intra_refresh: false,
                    cursor: CursorMode::Separate,
                    fec: String::new(),
                },
                pairing_code: None,
                config_dir: dir.clone(),
                attempts: Default::default(),
                cursor_events: Some(cursor_rx),
                remote_keys: None,
                fec: LinkControl::new(FecMode::Auto),
            },
            Arc::new(|| {}),
        )
        .unwrap();
        // Sent before anyone connects: cached and replayed on connect.
        let image = CursorImage {
            id: 5,
            width: 2,
            height: 2,
            hotspot_x: 1,
            hotspot_y: 1,
            rgba: vec![255; 16],
        };
        cursor_tx
            .send(CursorEvent::Image(image.clone()))
            .await
            .unwrap();
        let pointer = PointerUpdate {
            seq: 0,
            tool: PointerTool::Cursor,
            visible: true,
            x: 10,
            y: 20,
            frame_w: 64,
            frame_h: 64,
            image_id: 5,
            capture_us: 1,
        };
        cursor_tx.send(CursorEvent::Pointer(pointer)).await.unwrap();

        let target = ConnectInfo {
            addr: presenter.local_addr,
            addrs: Vec::new(),
            fingerprint: presenter_id.fingerprint(),
            pairing_code: None,
            name: None,
        };
        let viewer = ViewerSession::connect(&Identity::generate().unwrap(), &target, "test")
            .await
            .unwrap();
        assert_eq!(viewer.cursor_mode(), CursorMode::Separate);
        let deadline = Instant::now() + Duration::from_secs(5);
        while viewer.cursor.lock().unwrap().current().is_none() {
            assert!(Instant::now() < deadline, "cursor never arrived");
            if let Ok(Ok(d)) =
                tokio::time::timeout(Duration::from_millis(50), viewer.conn.read_datagram()).await
            {
                assert!(viewer.handle_pointer_datagram(&d));
            }
        }
        let (p, img) = viewer.cursor.lock().unwrap().current().unwrap();
        assert_eq!((p.x, p.y, p.image_id), (10, 20, 5));
        assert_eq!(*img, image);

        // Video goes out as FEC packets, and the viewer's link report
        // reaches the presenter's FEC state.
        assert_eq!(viewer.stream_info.fec, "auto");
        let payload = Bytes::from(vec![7u8; 20_000]);
        presenter
            .frames
            .send(OutgoingFrame {
                frame_id: 1,
                keyframe: true,
                data: payload.clone(),
                capture_us: 1,
                encoded_us: 2,
            })
            .await
            .unwrap();
        let mut reassembler = mirrorwire_proto::fragment::Reassembler::new(u64::MAX);
        let mut first_dropped = false;
        let frame = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let d = viewer.conn.read_datagram().await.unwrap();
                if viewer.handle_pointer_datagram(&d) {
                    continue;
                }
                assert_eq!(d[0], mirrorwire_proto::fragment::WIRE_VERSION);
                if !first_dropped {
                    first_dropped = true; // lose one packet: parity must cover it
                    continue;
                }
                if let Some((f, ev)) = reassembler.push(d, 0) {
                    return (f, ev);
                }
            }
        })
        .await
        .expect("FEC frame");
        assert_eq!(frame.0.data, payload);
        assert_eq!(frame.1.recovered, 1);
        viewer.report_link(
            &LinkStats {
                expected: 1000,
                received: 950,
                recovered: 40,
                ..Default::default()
            },
            None,
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while presenter.fec.snapshot().reports == 0 {
            assert!(Instant::now() < deadline, "link report never arrived");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let fec = presenter.fec.snapshot();
        assert!((fec.loss_pct - 5.0).abs() < 0.01, "{}", fec.loss_pct);
        assert_eq!(fec.overheads(), Some((0.25, 0.5)));
        // Lost frames on a link that is not congested: more parity.
        // With the viewer's queueing delay (a small, falling queue).
        let delay = QueueDelay {
            mean_us: 5_000,
            max_us: 12_000,
            trend_us_per_s: -1_500,
        };
        viewer.report_link(
            &LinkStats {
                expected: 1000,
                received: 990,
                unrecoverable_frames: 1,
                ..Default::default()
            },
            Some(delay),
        );
        while presenter.fec.snapshot().reports < 2 {
            assert!(
                Instant::now() < deadline,
                "second link report never arrived"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let fec = presenter.fec.snapshot();
        assert_eq!((fec.boost_pct, fec.unrecoverable), (5.0, 1));
        assert_eq!(fec.queue, Some(delay));
        assert!(
            rate_summary(&fec).ends_with("viewer queue 5 ms (max 12, -2 ms/s)"),
            "{}",
            rate_summary(&fec)
        );
        assert!(!fec.rate.congested());
        // Sustained heavy loss is congestion: the budget is cut and parity
        // is not raised further (it would add load).
        for n in 3..=4 {
            viewer.report_link(
                &LinkStats {
                    expected: 1000,
                    received: 800,
                    unrecoverable_frames: 2,
                    ..Default::default()
                },
                None,
            );
            while presenter.fec.snapshot().reports < n {
                assert!(Instant::now() < deadline, "link report {n} never arrived");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        let fec = presenter.fec.snapshot();
        assert!(fec.rate.congested());
        assert!(
            fec.boost_pct <= 5.0,
            "boost grew under congestion: {}",
            fec.boost_pct
        );
        assert!(fec.budget_kbps() < 40_000, "{}", fec.budget_kbps());
        let (delta, _) = fec.overheads().unwrap();
        assert!(delta <= 0.35);
        assert!(
            fec.encoder_kbps() < fec.budget_kbps(),
            "parity is paid from the budget"
        );
        assert!(
            rate_summary(&fec).contains("(adaptive)"),
            "{}",
            rate_summary(&fec)
        );
        let line = fec.bitrate_line();
        assert!(
            line.starts_with("Bitrate: target ") && line.contains("of max 40.0 Mbit/s (adaptive)"),
            "{line}"
        );
        assert!(
            line.contains("FEC parity") && line.contains("congested"),
            "{line}"
        );
        assert!(
            line.contains("last cut: heavy loss 20.0 % (background 0.0 %)"),
            "{line}"
        );
        presenter.fec.set_adaptive(false);
        assert_eq!(presenter.fec.snapshot().budget_kbps(), 40_000);
        assert!(presenter
            .fec
            .snapshot()
            .bitrate_line()
            .contains("target 40.0 of max 40.0 Mbit/s (fixed)"));
        presenter.fec.set_ceiling(8_000);
        assert_eq!(presenter.fec.snapshot().rate.ceiling_kbps(), 8_000);
        assert!(presenter.fec.encoder_kbps() < 8_000);
        presenter.set_fec_mode(FecMode::Off);
        assert_eq!(presenter.fec.snapshot().overheads(), None);

        // A changed cursor mode reaches the connected viewer.
        presenter.update_stream_info(|i| i.cursor = CursorMode::Embedded);
        let mut updates = viewer.stream_updates.clone();
        tokio::time::timeout(Duration::from_secs(5), async {
            while updates.borrow_and_update().cursor != CursorMode::Embedded
                || updates.borrow().fec != "off"
            {
                updates.changed().await.unwrap();
            }
        })
        .await
        .expect("stream_info update");
        viewer.close();
        presenter.close();
        std::fs::remove_dir_all(&dir).ok();
    }

    fn test_presenter(dir: &std::path::Path, fec: FecMode) -> (Presenter, Identity) {
        test_presenter_with(dir, fec, None)
    }

    fn test_presenter_with(
        dir: &std::path::Path,
        fec: FecMode,
        remote_keys: Option<mpsc::Sender<mirrorwire_proto::control::RemoteInput>>,
    ) -> (Presenter, Identity) {
        std::fs::create_dir_all(dir).unwrap();
        let id = Identity::generate().unwrap();
        let p = Presenter::start(
            &id,
            PresenterConfig {
                bind: "127.0.0.1:0".parse().unwrap(),
                stream_info: StreamInfo {
                    width: 64,
                    height: 64,
                    fps: 60,
                    codec: "h264".into(),
                    encoder: "test".into(),
                    bitrate_kbps: 1,
                    intra_refresh: false,
                    cursor: CursorMode::Embedded,
                    fec: String::new(),
                },
                pairing_code: None,
                config_dir: dir.to_path_buf(),
                attempts: Default::default(),
                cursor_events: None,
                remote_keys,
                fec: LinkControl::new(fec),
            },
            Arc::new(|| {}),
        )
        .unwrap();
        (p, id)
    }

    fn target_of(p: &Presenter, id: &Identity) -> ConnectInfo {
        ConnectInfo {
            addr: p.local_addr,
            addrs: Vec::new(),
            fingerprint: id.fingerprint(),
            pairing_code: None,
            name: None,
        }
    }

    fn test_display() -> DisplayInfo {
        DisplayInfo {
            width: 2560,
            height: 1440,
            scale_milli: 2000,
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pointer_events_arrive_in_order() {
        use mirrorwire_proto::control::{PointerPhase, RemoteInput};
        let dir = std::env::temp_dir().join(format!("mirrorwire-ptr-{}", std::process::id()));
        let (tx, mut rx) = mpsc::channel(64);
        let (presenter, id) = test_presenter_with(&dir, FecMode::Off, Some(tx));
        let viewer = ViewerSession::connect_traced(
            &Identity::generate().unwrap(),
            &target_of(&presenter, &id),
            "t",
            test_display(),
            &ConnectTrace::new(),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        use mirrorwire_proto::input::PointerButton::{Left, Right};
        viewer.send_pointer(PointerPhase::Down, Right, 10, 20, Some(1000));
        viewer.send_pointer(PointerPhase::Move, Left, 30, 40, Some(65535));
        viewer.send_pointer(PointerPhase::Up, Right, 30, 40, None);
        for want in [
            RemoteInput::Pointer {
                phase: PointerPhase::Down,
                button: Right,
                x: 10,
                y: 20,
                pressure: Some(1000),
            },
            RemoteInput::Pointer {
                phase: PointerPhase::Move,
                button: Left,
                x: 30,
                y: 40,
                pressure: Some(65535),
            },
            RemoteInput::Pointer {
                phase: PointerPhase::Up,
                button: Right,
                x: 30,
                y: 40,
                pressure: None,
            },
        ] {
            let got = tokio::time::timeout(Duration::from_secs(5), rx.recv())
                .await
                .unwrap();
            assert_eq!(got, Some(want));
        }
    }

    /// t355u follow-up: the cursor has priority over video. Pointer moves travel on the
    /// control stream (viewer to presenter), a different direction and stream from the video
    /// datagrams, and the presenter's control reader never waits for the video. Pinned here:
    /// while the presenter pushes as much video as it can at a viewer that reads none of it,
    /// a 60 Hz move stream still arrives promptly and complete.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pointer_moves_keep_60_hz_behind_a_saturated_video_path() {
        use mirrorwire_proto::control::{PointerPhase, RemoteInput};
        let dir = std::env::temp_dir().join(format!("mirrorwire-ptr-prio-{}", std::process::id()));
        let (tx, mut rx) = mpsc::channel(1024);
        let (presenter, id) = test_presenter_with(&dir, FecMode::Off, Some(tx));
        let viewer = ViewerSession::connect_traced(
            &Identity::generate().unwrap(),
            &target_of(&presenter, &id),
            "t",
            test_display(),
            &ConnectTrace::new(),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        // Video flood: big keyframes as fast as the presenter takes them; nobody reads them.
        let frames = presenter.frames.clone();
        let flood = tokio::spawn(async move {
            let mut id = 1;
            loop {
                let f = OutgoingFrame {
                    frame_id: id,
                    keyframe: true,
                    data: Bytes::from(vec![9u8; 400_000]),
                    capture_us: 1,
                    encoded_us: 2,
                };
                if frames.send(f).await.is_err() {
                    return;
                }
                id += 1;
            }
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        let n = 60u16;
        let mut sent = Vec::new();
        let mut tick = tokio::time::interval(Duration::from_millis(16));
        for i in 0..n {
            tick.tick().await;
            sent.push(Instant::now());
            viewer.send_pointer(
                PointerPhase::Move,
                mirrorwire_proto::input::PointerButton::Left,
                i,
                i,
                Some(0),
            );
        }
        let mut worst = Duration::ZERO;
        for i in 0..n {
            let got = tokio::time::timeout(Duration::from_secs(2), rx.recv())
                .await
                .expect("a pointer move was held up behind the video")
                .unwrap();
            let RemoteInput::Pointer { x, .. } = got else {
                panic!("unexpected input {got:?}")
            };
            assert_eq!(x, i, "moves must arrive in order and complete");
            worst = worst.max(sent[i as usize].elapsed());
        }
        assert!(
            worst < Duration::from_millis(1500),
            "the slowest move took {worst:?}"
        );
        flood.abort();
        viewer.close();
        presenter.close();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Owner report t316u: pressing Pen on the tablet stopped the video until the presenter
    /// was restarted. Input that nobody drains (a portal dialog waiting, a hung injector, a
    /// blocking device) must never stop the control reader, because that reader is what tells
    /// the send loop the viewer is still there: a silent viewer pauses the video.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn undrained_pen_input_does_not_stop_the_video() {
        use mirrorwire_proto::control::PointerPhase;
        let dir = std::env::temp_dir().join(format!("mirrorwire-pen-stall-{}", std::process::id()));
        // Room for one input, and nobody ever reads it.
        let (tx, _never_drained) = mpsc::channel(1);
        let (presenter, id) = test_presenter_with(&dir, FecMode::Off, Some(tx));
        let viewer = ViewerSession::connect_traced(
            &Identity::generate().unwrap(),
            &target_of(&presenter, &id),
            "t",
            test_display(),
            &ConnectTrace::new(),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        for _ in 0..5 {
            let left = mirrorwire_proto::input::PointerButton::Left;
            viewer.send_pointer(PointerPhase::Down, left, 10, 20, None);
            viewer.send_pointer(PointerPhase::Up, left, 10, 20, None);
        }
        // Longer than the viewer-silent threshold: the viewer keeps pinging meanwhile.
        tokio::time::sleep(link::VIEWER_SILENT + Duration::from_millis(700)).await;
        assert_eq!(
            presenter.fec.snapshot().viewer_silent_for(),
            None,
            "the control reader stopped reading behind the input channel"
        );
        let got_video = tokio::time::timeout(Duration::from_secs(3), async {
            let mut frame_id = 1;
            loop {
                presenter
                    .frames
                    .send(OutgoingFrame {
                        frame_id,
                        keyframe: true,
                        data: Bytes::from(vec![7u8; 1_000]),
                        capture_us: 1,
                        encoded_us: 2,
                    })
                    .await
                    .unwrap();
                frame_id += 1;
                if let Ok(Ok(d)) =
                    tokio::time::timeout(Duration::from_millis(50), viewer.conn.read_datagram())
                        .await
                {
                    if d.first() == Some(&mirrorwire_proto::fragment::WIRE_VERSION) {
                        return;
                    }
                }
            }
        })
        .await;
        assert!(got_video.is_ok(), "video stopped after undrained pen input");
        viewer.close();
        presenter.close();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pen_mode_reaches_the_presenter_and_is_rate_limited() {
        use mirrorwire_proto::control::RemoteInput;
        let dir = std::env::temp_dir().join(format!("mirrorwire-penmode-{}", std::process::id()));
        let (tx, mut rx) = mpsc::channel(64);
        let (presenter, id) = test_presenter_with(&dir, FecMode::Off, Some(tx));
        let viewer = ViewerSession::connect_traced(
            &Identity::generate().unwrap(),
            &target_of(&presenter, &id),
            "t",
            test_display(),
            &ConnectTrace::new(),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        viewer.send_pen_mode(true);
        viewer.send_pen_mode(false);
        for want in [RemoteInput::PenMode(true), RemoteInput::PenMode(false)] {
            let got = tokio::time::timeout(Duration::from_secs(5), rx.recv())
                .await
                .unwrap();
            assert_eq!(got, Some(want));
        }
        // A toggle flood is cut to the per-second limit.
        for i in 0..40 {
            viewer.send_pen_mode(i % 2 == 0);
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut n = 0;
        while rx.try_recv().is_ok() {
            n += 1;
        }
        assert!(n <= 10, "{n} pen toggles got through");
    }

    /// Bug 2: the presenter restarted (a new session knows nothing), the viewer window still
    /// shows Pen and "no video" on. The shared sync sends both to the new session, with no
    /// toggling. Two connections to one presenter stand for the two sessions: the presenter
    /// resets its per-session state when a viewer leaves, as a restarted one starts fresh.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_viewers_choices_reach_the_next_session_after_a_reconnect() {
        use crate::choices::{ChoiceSync, Choices};
        use mirrorwire_proto::control::RemoteInput;
        let dir = std::env::temp_dir().join(format!("mirrorwire-resend-{}", std::process::id()));
        let (tx, mut rx) = mpsc::channel(64);
        let (presenter, id) = test_presenter_with(&dir, FecMode::Off, Some(tx));
        let mut paused = presenter.video_paused.clone();
        let viewer_id = Identity::generate().unwrap();
        let want = Choices {
            video_paused: true,
            min_bitrate_kbps: 8_000,
            pen_mode: true,
        };
        let mut sync = ChoiceSync::default();
        for session in 0..2 {
            let viewer = ViewerSession::connect_traced(
                &viewer_id,
                &target_of(&presenter, &id),
                "t",
                test_display(),
                &ConnectTrace::new(),
                Duration::from_secs(5),
            )
            .await
            .unwrap();
            // What the viewer's window does every frame, with the same choices both times.
            let control = viewer.control_sender();
            assert_eq!(sync.sync(Some(&control), want), 3, "session {session}");
            let got = tokio::time::timeout(Duration::from_secs(5), rx.recv())
                .await
                .unwrap();
            assert_eq!(got, Some(RemoteInput::PenMode(true)), "session {session}");
            tokio::time::timeout(Duration::from_secs(5), paused.wait_for(|p| *p))
                .await
                .expect("video pause reaches the session")
                .unwrap();
            viewer.close();
            // The presenter forgets a viewer that left: the next session starts at video on.
            tokio::time::timeout(Duration::from_secs(5), paused.wait_for(|p| !*p))
                .await
                .expect("the pause resets when the viewer leaves")
                .unwrap();
            // The window sees the gap (no control) like it does while reconnecting.
            sync.sync(None, want);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn video_pause_follows_the_viewer_and_resets_when_it_leaves() {
        let dir = std::env::temp_dir().join(format!("mirrorwire-pause-{}", std::process::id()));
        let (presenter, id) = test_presenter_with(&dir, FecMode::Off, None);
        let mut paused = presenter.video_paused.clone();
        let viewer = ViewerSession::connect_traced(
            &Identity::generate().unwrap(),
            &target_of(&presenter, &id),
            "t",
            test_display(),
            &ConnectTrace::new(),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        assert!(!*paused.borrow());
        let wait_for = |rx: &mut tokio::sync::watch::Receiver<bool>, want: bool| {
            let mut rx = rx.clone();
            async move {
                tokio::time::timeout(Duration::from_secs(5), rx.wait_for(|v| *v == want))
                    .await
                    .expect("pause state did not arrive")
                    .unwrap();
            }
        };
        viewer.send_video_paused(true);
        wait_for(&mut paused, true).await;
        viewer.send_video_paused(false);
        wait_for(&mut paused, false).await;
        viewer.send_video_paused(true);
        wait_for(&mut paused, true).await;
        // The viewer leaves while paused: the next one must get video.
        viewer.close();
        wait_for(&mut paused, false).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn keys_reach_the_presenter_validated_and_rate_limited() {
        use mirrorwire_proto::control::RemoteInput;
        use mirrorwire_proto::input::{HidKey, KeyPhase};
        let dir = std::env::temp_dir().join(format!("mirrorwire-remote-{}", std::process::id()));
        let (tx, mut rx) = mpsc::channel(1024);
        let (presenter, id) = test_presenter_with(&dir, FecMode::Off, Some(tx));
        let viewer = ViewerSession::connect_traced(
            &Identity::generate().unwrap(),
            &target_of(&presenter, &id),
            "t",
            test_display(),
            &ConnectTrace::new(),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        // An unaccepted usage (Power) is dropped before it reaches the injector.
        viewer.send_key(KeyPhase::Down, 0x66);
        for i in 0..200u32 {
            viewer.send_key(KeyPhase::Down, 0x04 + (i % 20) as u8);
            viewer.send_key(KeyPhase::Up, 0x04 + (i % 20) as u8);
        }
        let first = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap();
        assert_eq!(
            first,
            Some(RemoteInput::Key {
                phase: KeyPhase::Down,
                key: HidKey::new(0x04).unwrap()
            })
        );
        // Let the rest arrive, then count: a flood of presses is cut to the per-second limit,
        // and every release that belongs to an accepted press gets through.
        tokio::time::sleep(Duration::from_millis(400)).await;
        let (mut downs, mut ups) = (1, 0);
        while let Ok(i) = rx.try_recv() {
            match i {
                RemoteInput::Key {
                    phase: KeyPhase::Down,
                    ..
                } => downs += 1,
                RemoteInput::Key {
                    phase: KeyPhase::Up,
                    ..
                } => ups += 1,
                other => panic!("unexpected {other:?}"),
            }
        }
        assert!(
            (1..=InputGate::KEY_DOWNS_PER_SECOND as usize + 1).contains(&downs),
            "{downs} presses got through"
        );
        assert_eq!(ups, 200, "releases are never refused");
    }

    async fn next(
        rx: &mut mpsc::Receiver<mirrorwire_proto::control::RemoteInput>,
    ) -> Option<mirrorwire_proto::control::RemoteInput> {
        tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn scroll_is_clamped_and_a_vanished_viewer_releases_what_it_held() {
        use mirrorwire_proto::control::RemoteInput;
        use mirrorwire_proto::input::{KeyPhase, MAX_SCROLL_UNITS};
        let dir = std::env::temp_dir().join(format!("mirrorwire-scroll-{}", std::process::id()));
        let (tx, mut rx) = mpsc::channel(64);
        let (presenter, id) = test_presenter_with(&dir, FecMode::Off, Some(tx));
        let viewer = ViewerSession::connect_traced(
            &Identity::generate().unwrap(),
            &target_of(&presenter, &id),
            "t",
            test_display(),
            &ConnectTrace::new(),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        viewer.send_scroll(i16::MIN, i16::MAX);
        viewer.send_scroll(0, 0);
        viewer.send_key(KeyPhase::Down, 0xE0);
        assert_eq!(
            next(&mut rx).await,
            Some(RemoteInput::Scroll {
                dx: -MAX_SCROLL_UNITS,
                dy: MAX_SCROLL_UNITS
            }),
            "a hostile magnitude is clamped; the empty scroll is dropped"
        );
        assert!(matches!(
            next(&mut rx).await,
            Some(RemoteInput::Key {
                phase: KeyPhase::Down,
                ..
            })
        ));
        // Ctrl is held when the viewer disappears: the injector is told to let go.
        viewer.close();
        assert_eq!(next(&mut rx).await, Some(RemoteInput::ReleaseAll));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn typed_text_reaches_the_presenter_validated_and_bounded() {
        use mirrorwire_proto::control::RemoteInput;
        use mirrorwire_proto::input::{TypedText, MAX_TEXT_CHARS};
        let dir = std::env::temp_dir().join(format!("mirrorwire-text-{}", std::process::id()));
        let (tx, mut rx) = mpsc::channel(64);
        let (presenter, id) = test_presenter_with(&dir, FecMode::Off, Some(tx));
        let viewer = ViewerSession::connect_traced(
            &Identity::generate().unwrap(),
            &target_of(&presenter, &id),
            "t",
            test_display(),
            &ConnectTrace::new(),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        viewer.send_text("Grüße 😀");
        // A hostile viewer bypassing `send_text`: escape sequence, over-long message.
        for bad in ["\x1b[2J".to_string(), "a".repeat(MAX_TEXT_CHARS + 1)] {
            let _ = viewer
                .control
                .send(mirrorwire_proto::control::Control::Text { text: bad });
        }
        viewer.send_text("ok");
        assert_eq!(
            next(&mut rx).await,
            Some(RemoteInput::Text(TypedText::new("Grüße 😀").unwrap()))
        );
        assert_eq!(
            next(&mut rx).await,
            Some(RemoteInput::Text(TypedText::new("ok").unwrap())),
            "the refused messages never reach the injector"
        );
        // Text holds nothing: leaving releases nothing.
        viewer.close();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_presenter_learns_the_viewer_display_from_hello() {
        let dir = std::env::temp_dir().join(format!("mirrorwire-disp-{}", std::process::id()));
        let (presenter, id) = test_presenter(&dir, FecMode::Off);
        assert_eq!(*presenter.viewer_display.borrow(), None);
        let _viewer = ViewerSession::connect_traced(
            &Identity::generate().unwrap(),
            &target_of(&presenter, &id),
            "t",
            test_display(),
            &ConnectTrace::new(),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        assert_eq!(*presenter.viewer_display.borrow(), Some(test_display()));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_viewer_of_another_protocol_gets_a_readable_rejection() {
        let dir = std::env::temp_dir().join(format!("mirrorwire-proto-{}", std::process::id()));
        let (presenter, id) = test_presenter(&dir, FecMode::Off);
        for other in [PROTOCOL_VERSION - 1, PROTOCOL_VERSION + 1] {
            let err = viewer::connect_one(
                &Identity::generate().unwrap(),
                &target_of(&presenter, &id),
                "old",
                test_display(),
                presenter.local_addr,
                &ConnectTrace::new(),
                Duration::from_secs(5),
                other,
            )
            .await
            .err()
            .expect("rejected")
            .to_string();
            assert!(err.contains("version mismatch"), "{err}");
            assert!(err.contains("update the"), "{err}");
        }
        presenter.close();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nack_makes_the_presenter_resend_a_lost_fragment() {
        let dir = std::env::temp_dir().join(format!("mirrorwire-nack-{}", std::process::id()));
        let (presenter, id) = test_presenter(&dir, FecMode::Off);
        let viewer = ViewerSession::connect(
            &Identity::generate().unwrap(),
            &target_of(&presenter, &id),
            "t",
        )
        .await
        .unwrap();
        let payload = Bytes::from((0..30_000u32).map(|i| (i % 251) as u8).collect::<Vec<u8>>());
        presenter
            .frames
            .send(OutgoingFrame {
                frame_id: 1,
                keyframe: true,
                data: payload.clone(),
                capture_us: 1,
                encoded_us: 2,
            })
            .await
            .unwrap();
        let mut r = mirrorwire_proto::fragment::Reassembler::new(u64::MAX);
        let (mut seen, mut nacked) = (0, false);
        let started = Instant::now();
        let frame = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let d = match tokio::time::timeout(
                    Duration::from_millis(5),
                    viewer.conn.read_datagram(),
                )
                .await
                {
                    Ok(d) => Some(d.unwrap()),
                    Err(_) => None,
                };
                let now = started.elapsed().as_micros() as u64;
                if let Some(d) = d {
                    seen += 1;
                    if seen == 3 {
                        continue; // lost on the wire; no parity (FEC off)
                    }
                    if let Some((f, _)) = r.push(d, now) {
                        return f;
                    }
                }
                if let Some((f, _)) = r.poll(now) {
                    return f;
                }
                if let Some(n) = r.take_nacks(now) {
                    nacked = true;
                    viewer.send_nack(&n);
                }
            }
        })
        .await
        .expect("frame completed by a resend");
        assert!(nacked);
        assert_eq!(frame.data, payload);
        // The dropped fragment never arrives on its own, so the frame can only have completed
        // through a resend that filled the gap. How many resends were useful is not fixed: a
        // scheduling stall (seen on Windows runners) makes the viewer NACK fragments that are
        // merely late, and their resends may land before the originals and fill gaps too.
        let s = r.nack_stats();
        assert!(s.requested >= 1, "{s:?}");
        assert!(s.resent_received >= 1, "{s:?}");
        assert!((1..=s.resent_received).contains(&s.resent_useful), "{s:?}");
        viewer.close();
        presenter.close();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn version_mismatch_says_which_side_to_update() {
        let old_viewer = version_mismatch(PROTOCOL_VERSION - 1);
        assert!(old_viewer.contains("update the viewer"), "{old_viewer}");
        assert!(
            old_viewer.contains(&format!("presenter speaks protocol {PROTOCOL_VERSION}")),
            "{old_viewer}"
        );
        assert!(version_mismatch(PROTOCOL_VERSION + 1).contains("update the presenter"));
    }

    #[test]
    fn no_answer_message_is_stable() {
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 201, 132)), 47_800);
        let msg = no_answer_message(&[addr], None);
        assert!(msg.contains("192.168.201.132:47800 (UDP)"));
        assert!(msg.contains("sudo firewall-cmd --add-port=47800/udp"));
    }
}
