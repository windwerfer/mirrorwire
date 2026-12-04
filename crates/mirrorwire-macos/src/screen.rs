//! ScreenCaptureKit display capture as a `FrameSource` (macOS 12.3+, display only in M1).
//!
//! All ScreenCaptureKit objects live on one capture thread (`capture_thread`); this struct holds
//! only channels and flags, so it is `Send` without any `unsafe impl`. The callback copies each
//! frame out as bytes (BGRA, already scaled by ScreenCaptureKit to the encode size) and sends it
//! over a small bounded channel; the newest frame wins when the consumer is slower.

use crate::access::{access_from, no_frames_message, SckFailure, ScreenAccess};
use crate::gate::{gate_for, MacVersion, PresentGate};
use crate::start_plan::{next_attempt, refused_on_every_attempt, Attempt};
use crate::sys::{Capture, Info, Params, Shared};
use crate::trust::ProblemSink;
use anyhow::{anyhow, bail, Result};
use crossbeam_channel::{bounded, Receiver, RecvTimeoutError};
use mirrorwire_media::frame::RawFrame;
use mirrorwire_media::source::{CursorCapture, FrameSource};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::NSProcessInfo;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// How long `open` waits for the capture thread (the system query and the start, each bounded).
const OPEN_TIMEOUT: Duration = Duration::from_secs(25);
/// How long the first frame may take after the stream started (the portal source has the same
/// guard): a silent stall is never invisible (AGENTS.md 1.8).
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(5);

/// The OS version through `NSProcessInfo` (public, correct for binaries built with the current
/// SDK; the link check pins that the binary keeps its deployment target).
fn os_version() -> MacVersion {
    let v = NSProcessInfo::processInfo().operatingSystemVersion();
    let part = |n: isize| u32::try_from(n).unwrap_or(0);
    MacVersion::new(
        part(v.majorVersion),
        part(v.minorVersion),
        part(v.patchVersion),
    )
}

/// Can this Mac present (macOS 12.3 or newer)? Evaluated when asked; cheap.
pub fn present_gate() -> PresentGate {
    gate_for(os_version())
}

/// What the capture is asked for.
pub struct ScreenOptions {
    pub fps: u32,
    /// `Embedded` draws the cursor into the video; anything else leaves it out (M1 has no
    /// separate cursor yet, so `Metadata` is reported as `Hidden`, see `cursor_note`).
    pub cursor: CursorCapture,
    /// Largest picture to ask ScreenCaptureKit for (default 2560x1440).
    pub max_size: Option<(u32, u32)>,
    /// Raised to abandon a start that waits.
    pub cancel: Arc<AtomicBool>,
    /// Told about the Accessibility problem of pen/key input: `Some(text)` to show in the
    /// window, `None` to clear it.
    pub input_problem: ProblemSink,
    /// Path of the log file; named in the window when the capture cannot start.
    pub log_path: String,
}

pub struct ScreenSource {
    frames: Receiver<RawFrame>,
    shared: Arc<Shared>,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
    info: Info,
    srgb: bool,
    cursor: CursorCapture,
    seq: u64,
    reported_stop: bool,
    first_frame_seen: bool,
    /// Pen and remote-key input for this display (`FrameSource::remote_input`).
    input: Option<tokio::sync::mpsc::Sender<mirrorwire_proto::control::RemoteInput>>,
    input_note: Option<String>,
}

fn thread_main(
    params: Params,
    shared: Arc<Shared>,
    cancel: Arc<AtomicBool>,
    ready: Sender<Result<(Info, bool), (SckFailure, String)>>,
    stop: std::sync::mpsc::Receiver<()>,
) {
    // Attempt 1 is the normal picture. One retry on failure (never after the permission
    // answer): conservative settings for -3802, else the same size without sRGB. The failed
    // stream was stopped inside `Capture::start`, so never two streams run.
    let mut attempt = Attempt::Standard;
    let mut first = Capture::start(&params, attempt, shared.clone(), &cancel);
    let mut srgb = true;
    // The error code of every attempt that failed, in order.
    let mut codes: Vec<Option<i64>> = Vec::new();
    if let Err(e) = &first {
        codes.push(e.code);
        if let Some(next) = next_attempt(attempt, e.code) {
            tracing::warn!(
                "capture attempt \"{}\" failed ({}); retrying once with attempt \"{}\"",
                attempt.name(),
                e.text,
                next.name()
            );
            attempt = next;
            first = Capture::start(&params, attempt, shared.clone(), &cancel);
            srgb = false;
            if let Err(e) = &first {
                codes.push(e.code);
            }
        }
    }
    match first {
        Err(e) => {
            tracing::warn!(
                "capture gave up after attempt \"{}\": {}",
                attempt.name(),
                e.detail
            );
            let failure = if refused_on_every_attempt(&codes) {
                SckFailure::StartRefused(e.text.clone())
            } else {
                e.failure
            };
            let _ = ready.send(Err((failure, e.text)));
        }
        Ok(capture) => {
            if attempt != Attempt::Standard {
                tracing::warn!("capture runs with attempt \"{}\" settings", attempt.name());
            }
            let _ = ready.send(Ok((capture.info, srgb)));
            // Park until the owner drops its sender (or sends), then stop on this thread.
            let _ = stop.recv();
            capture.stop();
        }
    }
}

impl ScreenSource {
    pub fn open(options: ScreenOptions) -> Result<Self> {
        match present_gate() {
            PresentGate::Available => {}
            gate => bail!(gate
                .message()
                .unwrap_or_else(|| "screen capture is not available".to_string())),
        }
        if !CGPreflightScreenCaptureAccess() {
            // Shows the system alert once; the answer only counts for the next start.
            let _ = CGRequestScreenCaptureAccess();
            bail!(ScreenAccess::NotGranted.message().unwrap_or_default());
        }
        let shows_cursor = options.cursor == CursorCapture::Embedded;
        let params = Params {
            fps: options.fps,
            shows_cursor,
            cap: options.max_size,
        };
        let (frame_tx, frames) = bounded(2);
        let shared = Arc::new(Shared {
            frames: frame_tx,
            dropped: AtomicU64::new(0),
            idle: AtomicU64::new(0),
            stopped: AtomicBool::new(false),
            stop_reason: Mutex::new(None),
        });
        let (ready_tx, ready_rx) = channel();
        let (stop_tx, stop_rx) = channel();
        let thread_shared = shared.clone();
        let cancel = options.cancel.clone();
        let thread = std::thread::Builder::new()
            .name("mirrorwire-sck".into())
            .spawn(move || thread_main(params, thread_shared, cancel, ready_tx, stop_rx))?;

        let mut this = Self {
            frames,
            shared,
            stop: Some(stop_tx),
            thread: Some(thread),
            info: Info {
                display_id: 0,
                native: (0, 0),
                points: (0, 0),
                out: (0, 0),
            },
            srgb: false,
            cursor: if shows_cursor {
                CursorCapture::Embedded
            } else {
                CursorCapture::Hidden
            },
            seq: 0,
            reported_stop: false,
            first_frame_seen: false,
            input: None,
            input_note: None,
        };
        let reply = crate::wait::wait_reply(
            &ready_rx,
            OPEN_TIMEOUT,
            &options.cancel,
            Duration::from_millis(50),
        );
        match reply {
            Ok(Ok((info, srgb))) => {
                this.info = info;
                this.srgb = srgb;
                // The input thread asks for no permission until the first pen/key input.
                match crate::input::spawn(info.display_id, options.input_problem.clone()) {
                    Ok(tx) => this.input = Some(tx),
                    Err(e) => {
                        tracing::warn!("input thread: {e}");
                        this.input_note = Some(format!("pen and remote keys unavailable: {e}"));
                    }
                }
                tracing::info!(
                    "ScreenCaptureKit display {}: {}x{} -> {}x{} BGRA, cursor {}, sRGB {}",
                    info.display_id,
                    info.native.0,
                    info.native.1,
                    info.out.0,
                    info.out.1,
                    this.cursor.as_str(),
                    srgb
                );
                Ok(this)
            }
            Ok(Err((failure, text))) => {
                let access = access_from(CGPreflightScreenCaptureAccess(), Some(failure));
                tracing::warn!(
                    "ScreenCaptureKit start failed (Screen Recording preflight: {}): {text}",
                    CGPreflightScreenCaptureAccess()
                );
                // Dropping `this` stops the thread.
                drop(this);
                Err(anyhow!(access
                    .message_with_log(&options.log_path)
                    .unwrap_or_else(|| format!(
                        "the screen capture could not start: {text}. Details are in the log: {}",
                        options.log_path
                    ))))
            }
            Err(crate::wait::WaitError::Cancelled) => {
                drop(this);
                bail!("the screen share start was cancelled")
            }
            Err(e) => {
                drop(this);
                bail!(
                    "the screen capture did not start ({e:?}); the system did not answer in {} s",
                    OPEN_TIMEOUT.as_secs()
                )
            }
        }
    }

    /// The newest queued frame; older ones are dropped (a late frame is worse than a missed one).
    fn newest(&mut self, mut frame: RawFrame) -> RawFrame {
        while let Ok(newer) = self.frames.try_recv() {
            self.shared.dropped.fetch_add(1, Ordering::Relaxed);
            frame = newer;
        }
        self.seq += 1;
        frame.seq = self.seq;
        self.first_frame_seen = true;
        frame
    }

    fn stop_error(&mut self) -> Option<anyhow::Error> {
        if self.reported_stop || !self.shared.stopped.load(Ordering::Acquire) {
            return None;
        }
        self.reported_stop = true;
        let why = self
            .shared
            .stop_reason
            .lock()
            .ok()
            .and_then(|r| r.clone())
            .unwrap_or_else(|| "unknown reason".to_string());
        Some(anyhow!(
            "The screen capture stopped: {why}. If Screen Recording was switched off in System \
             Settings > Privacy & Security, switch it on, then quit and reopen MirrorWire."
        ))
    }
}

impl FrameSource for ScreenSource {
    fn next_frame(&mut self) -> Result<Option<RawFrame>> {
        loop {
            match self.poll_frame(Duration::from_millis(250))? {
                Some(f) => return Ok(Some(f)),
                None if self.is_finished() => return Ok(None),
                None => {}
            }
        }
    }

    fn poll_frame(&mut self, timeout: Duration) -> Result<Option<RawFrame>> {
        match self.frames.recv_timeout(timeout) {
            Ok(frame) => Ok(Some(self.newest(frame))),
            Err(RecvTimeoutError::Timeout) => {
                if let Some(e) = self.stop_error() {
                    return Err(e);
                }
                Ok(None)
            }
            Err(RecvTimeoutError::Disconnected) => Ok(None),
        }
    }

    fn is_finished(&self) -> bool {
        self.shared.stopped.load(Ordering::Acquire)
    }

    fn describe(&self) -> String {
        let idle = self.shared.idle.load(Ordering::Relaxed);
        let dropped = self.shared.dropped.load(Ordering::Relaxed);
        format!(
            "ScreenCaptureKit display {} ({}x{} scaled to {}x{}, BGRA{}; {} idle, {} dropped){}",
            self.info.display_id,
            self.info.native.0,
            self.info.native.1,
            self.info.out.0,
            self.info.out.1,
            if self.srgb {
                ", sRGB"
            } else {
                ", system colour space"
            },
            idle,
            dropped,
            if self.first_frame_seen {
                String::new()
            } else {
                format!(" - {}", no_frames_message(FIRST_FRAME_TIMEOUT.as_secs()))
            }
        )
    }

    fn remote_input(
        &self,
    ) -> Option<tokio::sync::mpsc::Sender<mirrorwire_proto::control::RemoteInput>> {
        self.input.clone()
    }

    fn input_note(&self) -> Option<String> {
        self.input_note.clone()
    }

    fn cursor_capture(&self) -> CursorCapture {
        self.cursor
    }

    fn cursor_note(&self) -> Option<String> {
        (self.cursor == CursorCapture::Hidden).then(|| {
            "the cursor is not sent separately on macOS yet; choose cursor \"embedded\" to see it \
             in the picture"
                .to_string()
        })
    }
}

impl Drop for ScreenSource {
    fn drop(&mut self) {
        // Dropping the sender wakes the capture thread, which stops the stream itself.
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
