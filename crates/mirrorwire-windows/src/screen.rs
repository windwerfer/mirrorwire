//! [`ScreenSource`]: the Windows monitor capture as a `FrameSource`. One capture thread owns the
//! WinRT apartment, the Direct3D device, the backend and the readback (so no COM object crosses
//! threads); finished BGRA frames go to the pipeline through a small channel.

use crate::capture::{self, Event};
use crate::gate::{gate_for, Facts, PresentGate};
use crate::input_map::InputTarget;
use crate::input_map::ProblemSink;
use crate::monitor::MonitorInfo;
use crate::plan::{plan, CaptureRequest};
use crate::sys;
use crate::target::{Planned, SavedTarget};
use crate::window::{accept_all, WatchAction, WindowInfo, WindowWatch};
use anyhow::{anyhow, bail, Result};
use crossbeam_channel::{bounded, Receiver, RecvTimeoutError, Sender};
use mirrorwire_media::frame::{PixelFormat, RawFrame};
use mirrorwire_media::source::{CursorCapture, FrameSource};
use mirrorwire_proto::clock::now_us;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Foundation::Metadata::ApiInformation;
use windows::Graphics::Capture::GraphicsCaptureSession;

/// How long `open` waits for the capture thread to report.
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// How often the capture thread looks at the shared window's state.
const WATCH_EVERY: Duration = Duration::from_millis(250);
/// Frames waiting for the pipeline; a late frame is worse than a missed one.
const QUEUE: usize = 2;

/// What the capture is asked for.
pub struct ScreenOptions {
    pub cursor: CursorCapture,
    /// The monitor or window saved in settings, if any.
    pub target: Option<SavedTarget>,
    /// Told about blocked or paused pen/key input: `Some(text)` to show, `None` to clear.
    pub input_problem: ProblemSink,
    /// Told about the shared window (minimised): `Some(text)` to show, `None` to clear.
    pub target_note: ProblemSink,
}

/// Every monitor Windows lists.
pub fn monitors() -> Vec<MonitorInfo> {
    sys::monitors::enumerate()
}

/// Every top-level window worth sharing (W4), top of the z-order first. Needs no apartment.
pub fn shareable_windows() -> Vec<WindowInfo> {
    accept_all(sys::windows::enumerate())
}

/// Can this PC present? Decided from the real OS facts (see `gate`). The WinRT calls run on a
/// short-lived thread with its own apartment, so the caller's thread needs no setup.
pub fn present_gate() -> PresentGate {
    let probe = std::thread::Builder::new()
        .name("mirrorwire-gate".into())
        .spawn(|| {
            let version = sys::version::windows_version();
            let _apartment = sys::apartment::Apartment::enter().ok();
            let cursor_api = ApiInformation::IsPropertyPresent(
                &HSTRING::from("Windows.Graphics.Capture.GraphicsCaptureSession"),
                &HSTRING::from("IsCursorCaptureEnabled"),
            )
            .unwrap_or(false);
            let capture_supported = GraphicsCaptureSession::IsSupported().unwrap_or(false);
            Facts {
                version,
                cursor_api,
                capture_supported,
            }
        })
        .ok()
        .and_then(|h| h.join().ok());
    match probe {
        Some(facts) => gate_for(facts),
        None => PresentGate::Unsupported,
    }
}

struct Started {
    describe: String,
    input_target: InputTarget,
    cursor: CursorCapture,
    cursor_note: Option<String>,
    notes: Vec<String>,
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    frames: AtomicU64,
    dropped: AtomicU64,
    /// Why the capture ended, set once by the capture thread.
    ended: Mutex<Option<String>>,
}

impl Shared {
    fn end(&self, why: String) {
        if let Ok(mut e) = self.ended.lock() {
            e.get_or_insert(why);
        }
    }

    fn ended(&self) -> Option<String> {
        self.ended.lock().ok().and_then(|e| e.clone())
    }
}

pub struct ScreenSource {
    frames: Receiver<RawFrame>,
    recycle: Sender<Vec<u8>>,
    shared: Arc<Shared>,
    info: Started,
    thread: Option<JoinHandle<()>>,
    seq: u64,
    reported_end: bool,
    /// Pen and remote-key input for the shared monitor (`FrameSource::remote_input`).
    input: Option<tokio::sync::mpsc::Sender<mirrorwire_proto::control::RemoteInput>>,
    input_note: Option<String>,
}

impl ScreenSource {
    pub fn open(options: ScreenOptions) -> Result<Self> {
        let input_problem = options.input_problem.clone();
        let shared = Arc::new(Shared::default());
        let (frames_tx, frames) = bounded::<RawFrame>(QUEUE);
        let (recycle, recycle_rx) = bounded::<Vec<u8>>(QUEUE + 1);
        let (ready_tx, ready_rx) = bounded::<Result<Started, String>>(1);
        let thread = {
            let shared = shared.clone();
            let drop_rx = frames.clone();
            std::thread::Builder::new()
                .name("mirrorwire-capture".into())
                .spawn(move || {
                    capture_thread(
                        options,
                        &shared,
                        &ready_tx,
                        &frames_tx,
                        &drop_rx,
                        &recycle_rx,
                    );
                })
                .map_err(|e| anyhow!("could not start the capture thread: {e}"))?
        };
        match ready_rx.recv_timeout(OPEN_TIMEOUT) {
            Ok(Ok(info)) => {
                let (input, input_note) =
                    match crate::input::spawn(info.input_target.clone(), input_problem) {
                        Ok(tx) => (Some(tx), None),
                        Err(e) => {
                            tracing::warn!("input thread: {e}");
                            (None, Some(format!("pen and remote keys unavailable: {e}")))
                        }
                    };
                Ok(Self {
                    frames,
                    recycle,
                    shared,
                    info,
                    thread: Some(thread),
                    seq: 0,
                    reported_end: false,
                    input,
                    input_note,
                })
            }
            Ok(Err(why)) => {
                let _ = thread.join();
                bail!("{why}")
            }
            Err(_) => {
                shared.stop.store(true, Ordering::Release);
                bail!(
                    "the screen capture did not start; Windows did not answer in {} s",
                    OPEN_TIMEOUT.as_secs()
                )
            }
        }
    }

    fn end_error(&mut self) -> Option<anyhow::Error> {
        if self.reported_end {
            return None;
        }
        let why = self.shared.ended()?;
        self.reported_end = true;
        Some(anyhow!("The screen capture stopped: {why}"))
    }
}

fn capture_thread(
    options: ScreenOptions,
    shared: &Shared,
    ready: &Sender<Result<Started, String>>,
    frames_tx: &Sender<RawFrame>,
    drop_rx: &Receiver<RawFrame>,
    recycle_rx: &Receiver<Vec<u8>>,
) {
    let fail = |why: String| {
        let _ = ready.send(Err(why));
    };
    let _apartment = match sys::apartment::Apartment::enter() {
        Ok(a) => a,
        Err(e) => return fail(format!("{e:#}")),
    };
    let gpu = match sys::device::create() {
        Ok(g) => g,
        Err(e) => {
            return fail(format!(
                "Could not start Direct3D for screen capture: {e:#}. Update your graphics driver."
            ))
        }
    };
    let monitors = sys::monitors::enumerate();
    for m in &monitors {
        tracing::info!("monitor: {}", m.label());
    }
    let windows = match &options.target {
        Some(SavedTarget::Window(_)) => shareable_windows(),
        _ => Vec::new(),
    };
    let request = CaptureRequest {
        cursor: options.cursor,
        target: options.target,
    };
    let start = match plan(&request, &monitors, &windows) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    let mut backend = match capture::start(&gpu, &start) {
        Ok(b) => b,
        Err(e) => return fail(format!("Screen capture could not start: {e:#}")),
    };
    let mut readback = sys::readback::Readback::new(&gpu.device, &gpu.context);
    let describe = format!(
        "{} ({}; GPU {}; BGRA, cursor {})",
        backend.describe(),
        start.target.label(),
        gpu.description,
        start.cursor_capture.as_str()
    );
    tracing::info!("capture: {describe}");
    let _ = ready.send(Ok(Started {
        describe,
        input_target: match &start.target {
            Planned::Monitor(m) => InputTarget::Monitor(m.id.clone()),
            Planned::Window(w) => InputTarget::Window(w.handle),
        },
        cursor: start.cursor_capture,
        cursor_note: start.cursor_note.clone(),
        notes: start.notes.clone(),
    }));
    // A shared window can be minimised (no frames then) or closed; look at it now and then.
    let watched = match &start.target {
        Planned::Window(w) => Some(w.handle),
        Planned::Monitor(_) => None,
    };
    let mut watch = WindowWatch::default();
    let mut last_look = Instant::now();
    while !shared.stop.load(Ordering::Acquire) {
        if let Some(handle) = watched.filter(|_| last_look.elapsed() >= WATCH_EVERY) {
            last_look = Instant::now();
            match watch.observe(sys::windows::state(handle)) {
                WatchAction::Nothing => {}
                WatchAction::Show(text) => (options.target_note)(Some(text.to_string())),
                WatchAction::Clear => (options.target_note)(None),
                WatchAction::End(why) => return shared.end(why.to_string()),
            }
        }
        let acquired = match backend.acquire(Duration::from_millis(100)) {
            Ok(Event::Frame(a)) => a,
            Ok(Event::Idle) => continue,
            Ok(Event::Ended(why)) => return shared.end(why),
            Err(e) => return shared.end(format!("{e:#}")),
        };
        let mut data = recycle_rx.try_recv().unwrap_or_default();
        let (width, height) = match readback.read(&acquired.texture, acquired.content, &mut data) {
            Ok(size) => size,
            Err(e) => return shared.end(format!("{e:#}")),
        };
        drop(acquired);
        let frame = RawFrame {
            seq: 0,
            width,
            height,
            stride: width as usize * 4,
            format: PixelFormat::Bgra,
            data,
            capture_us: now_us(),
            dmabuf: None,
        };
        shared.frames.fetch_add(1, Ordering::Relaxed);
        if frames_tx.try_send(frame).is_err() {
            // Queue full: drop the oldest, keep the newest.
            let _ = drop_rx.try_recv();
            shared.dropped.fetch_add(1, Ordering::Relaxed);
        }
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
            Ok(mut frame) => {
                while let Ok(newer) = self.frames.try_recv() {
                    self.shared.dropped.fetch_add(1, Ordering::Relaxed);
                    frame = newer;
                }
                self.seq += 1;
                frame.seq = self.seq;
                Ok(Some(frame))
            }
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => {
                if let Some(e) = self.end_error() {
                    return Err(e);
                }
                Ok(None)
            }
        }
    }

    fn is_finished(&self) -> bool {
        self.shared.ended().is_some() && self.frames.is_empty()
    }

    fn recycle(&mut self, buffer: Vec<u8>) {
        let _ = self.recycle.try_send(buffer);
    }

    fn describe(&self) -> String {
        format!(
            "{} [{} frames, {} dropped]",
            self.info.describe,
            self.shared.frames.load(Ordering::Relaxed),
            self.shared.dropped.load(Ordering::Relaxed)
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
        self.info.cursor
    }

    fn cursor_note(&self) -> Option<String> {
        // The backend notes (the yellow border, a replaced monitor) ride along with the cursor
        // note: the presenter window shows this one line.
        let mut parts: Vec<&str> = Vec::new();
        parts.extend(self.info.cursor_note.as_deref());
        parts.extend(self.info.notes.iter().map(String::as_str));
        (!parts.is_empty()).then(|| parts.join(". "))
    }
}

impl Drop for ScreenSource {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
