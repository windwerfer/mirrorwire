//! The only module with `unsafe` in this crate (AGENTS.md 1.12, decision D15). Everything the
//! objc2 bindings mark `unsafe` is called here, behind a small safe API; `screen.rs` and the rest
//! of the app never see a raw pointer or an Objective-C object.
//!
//! Layout: (1) the ScreenCaptureKit output/delegate class, (2) the pixel-buffer lock and copy,
//! (3) the content query, stream start and stop. Every block has a `// SAFETY:` comment.
//! No `unsafe impl Send/Sync` except the one-line `DisplayHandoff` (explained at its definition).

use crate::access::SckFailure;
use crate::size::{copy_rows, pixels_from_points};
use crate::start_plan::{config_for, Attempt, StartConfig, PIXEL_FORMAT_BGRA};
use crate::wait::{wait_reply, WaitError};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use mirrorwire_media::frame::{PixelFormat, RawFrame};
use mirrorwire_proto::clock::now_us;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    kCGColorSpaceSRGB, CGDisplayCopyDisplayMode, CGDisplayMode, CGMainDisplayID,
};
use objc2_core_media::CMSampleBuffer;
use objc2_core_media::{CMTime, CMTimeFlags};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetDataSize, CVPixelBufferGetHeight, CVPixelBufferGetPixelFormatType,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress,
};
use objc2_foundation::{NSArray, NSError, NSProcessInfo};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCShareableContent, SCStream, SCStreamConfiguration,
    SCStreamDelegate, SCStreamErrorCode, SCStreamOutput, SCStreamOutputType,
};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Streams that exist (built and not yet stopped/dropped) in this process. More than one means
/// a stream leaked; logged on every start failure.
static LIVE_STREAMS: AtomicUsize = AtomicUsize::new(0);
/// Largest edge accepted from a delivered buffer (hostile or broken values are dropped).
const MAX_EDGE: usize = 16384;

/// What the capture callbacks share with the rest of the process. Plain, thread-safe data only.
pub(crate) struct Shared {
    pub frames: crossbeam_channel::Sender<RawFrame>,
    /// Frames the callback dropped (queue full, odd buffer, copy refused).
    pub dropped: AtomicU64,
    /// Sample buffers that carried no picture (idle / blank status).
    pub idle: AtomicU64,
    /// Set by the delegate when the stream ended on its own (permission revoked, display gone).
    pub stopped: AtomicBool,
    pub stop_reason: Mutex<Option<String>>,
}

// (1) ---------------------------------------------------------------------------------------
define_class!(
    // SAFETY: NSObject has no subclassing requirements and the class has no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "MirrorWireStreamHandler"]
    #[ivars = Arc<Shared>]
    struct Handler;

    unsafe impl NSObjectProtocol for Handler {}

    // SAFETY: the one optional method of the protocol is declared with the selector and types
    // of Apple's header (`stream:didOutputSampleBuffer:ofType:`).
    unsafe impl SCStreamOutput for Handler {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        #[allow(non_snake_case)]
        fn stream_didOutputSampleBuffer_ofType(
            &self,
            _stream: &SCStream,
            sample_buffer: &CMSampleBuffer,
            kind: SCStreamOutputType,
        ) {
            if kind == SCStreamOutputType::Screen {
                handle_sample(self.ivars(), sample_buffer);
            }
        }
    }

    // SAFETY: as above, for `stream:didStopWithError:`.
    unsafe impl SCStreamDelegate for Handler {
        #[unsafe(method(stream:didStopWithError:))]
        #[allow(non_snake_case)]
        fn stream_didStopWithError(&self, _stream: &SCStream, error: &NSError) {
            let shared = self.ivars();
            if let Ok(mut reason) = shared.stop_reason.lock() {
                *reason = Some(error.localizedDescription().to_string());
            }
            shared.stopped.store(true, Ordering::Release);
        }
    }
);

impl Handler {
    fn new(shared: Arc<Shared>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(shared);
        // SAFETY: `init` is NSObject's designated initialiser; `this` is a fresh allocation with
        // its ivars set.
        unsafe { msg_send![super(this), init] }
    }
}

// (2) ---------------------------------------------------------------------------------------

/// A pixel buffer whose base address is locked for reading; unlocks on drop, so an early return
/// cannot leave it locked.
struct Locked<'a>(&'a CVPixelBuffer);

impl<'a> Locked<'a> {
    fn new(buffer: &'a CVPixelBuffer) -> Option<Self> {
        // SAFETY: `buffer` is a valid pixel buffer for 'a; read-only lock, paired with the
        // unlock in `Drop` (taken only when the lock succeeded, i.e. returned 0).
        let status =
            unsafe { CVPixelBufferLockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly) };
        (status == 0).then_some(Self(buffer))
    }

    /// The first `len` bytes of the locked memory, or `None` when the buffer has no base
    /// address or is smaller than `len`.
    fn bytes(&self, len: usize) -> Option<&[u8]> {
        let base = NonNull::new(CVPixelBufferGetBaseAddress(self.0))?;
        if len > CVPixelBufferGetDataSize(self.0) {
            return None;
        }
        // SAFETY: the buffer is locked until `self` drops, so `base` points to
        // `CVPixelBufferGetDataSize` readable bytes that nobody else mutates meanwhile
        // (ScreenCaptureKit hands the frame over and writes no more into it), and `len` was
        // just checked against that size. The slice borrows `self`, so it cannot outlive the
        // lock.
        Some(unsafe { std::slice::from_raw_parts(base.as_ptr().cast::<u8>(), len) })
    }
}

impl Drop for Locked<'_> {
    fn drop(&mut self) {
        // SAFETY: the matching read-only lock was taken in `new` on this same buffer.
        unsafe { CVPixelBufferUnlockBaseAddress(self.0, CVPixelBufferLockFlags::ReadOnly) };
    }
}

/// The callback body: validate, copy the pixels out, `try_send`. Never blocks the SCK queue.
fn handle_sample(shared: &Shared, sample: &CMSampleBuffer) {
    // SAFETY: `sample` is a valid sample buffer for the duration of this callback.
    let Some(image) = (unsafe { sample.image_buffer() }) else {
        shared.idle.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let capture_us = now_us();
    let pixels: &CVPixelBuffer = &image;
    let (width, height) = (
        CVPixelBufferGetWidth(pixels),
        CVPixelBufferGetHeight(pixels),
    );
    let stride = CVPixelBufferGetBytesPerRow(pixels);
    let ok_size = (1..=MAX_EDGE).contains(&width) && (1..=MAX_EDGE).contains(&height);
    if CVPixelBufferGetPixelFormatType(pixels) != PIXEL_FORMAT_BGRA || !ok_size {
        shared.dropped.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let data = (|| {
        let need = stride.checked_mul(height)?;
        let locked = Locked::new(pixels)?;
        copy_rows(locked.bytes(need)?, stride, width * 4, height).ok()
    })();
    let Some(data) = data else {
        shared.dropped.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let frame = RawFrame {
        seq: 0, // numbered by the receiving side
        width: width as u32,
        height: height as u32,
        stride,
        format: PixelFormat::Bgra,
        data,
        capture_us,
        dmabuf: None,
    };
    if shared.frames.try_send(frame).is_err() {
        shared.dropped.fetch_add(1, Ordering::Relaxed);
    }
}

// (3) ---------------------------------------------------------------------------------------

/// What to capture and how (all pure data).
pub(crate) struct Params {
    pub fps: u32,
    pub shows_cursor: bool,
    pub cap: Option<(u32, u32)>,
}

/// What the start found out.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Info {
    pub display_id: u32,
    pub native: (u32, u32),
    /// The display's size in points (what the filter covers).
    pub points: (u32, u32),
    pub out: (u32, u32),
}

/// A failed step: the classified failure plus the system's text.
#[derive(Debug)]
pub(crate) struct StepError {
    pub failure: SckFailure,
    /// Short text for the window: description, domain and code.
    pub text: String,
    /// The `NSError` code, when the failure came from the system.
    pub code: Option<i64>,
    /// Everything the `NSError` carried (domain, code, description, userInfo), for the log.
    pub detail: String,
}

impl StepError {
    fn other(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            failure: SckFailure::Other(text.clone()),
            detail: text.clone(),
            text,
            code: None,
        }
    }

    fn from_ns(error: &NSError) -> Self {
        let code = error.code();
        let text = format!(
            "{} ({} code {})",
            error.localizedDescription(),
            error.domain(),
            code
        );
        let detail = format!(
            "domain={} code={} description={:?} userInfo={}",
            error.domain(),
            code,
            error.localizedDescription().to_string(),
            error.userInfo().description()
        );
        let failure = if code == SCStreamErrorCode::UserDeclined.0 {
            SckFailure::UserDeclined
        } else {
            SckFailure::Other(text.clone())
        };
        Self {
            failure,
            text,
            code: i64::try_from(code).ok(),
            detail,
        }
    }
}

/// A display found on ScreenCaptureKit's completion thread, moved to the capture thread.
struct DisplayHandoff(Retained<SCDisplay>);

// SAFETY: `SCDisplay` is an immutable value object (its properties are read-only descriptions).
// The handoff only moves the one strong reference from the completion handler's thread to the
// capture thread, which is its sole user from then on; it is never shared between threads.
unsafe impl Send for DisplayHandoff {}

/// The running stream. Not `Send`: it lives on, and is dropped by, the capture thread.
pub(crate) struct Capture {
    stream: Retained<SCStream>,
    _handler: Retained<Handler>,
    _queue: DispatchRetained<DispatchQueue>,
    pub info: Info,
}

const STEP: Duration = Duration::from_millis(50);
const QUERY_TIMEOUT: Duration = Duration::from_secs(10);
const START_TIMEOUT: Duration = Duration::from_secs(10);
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

fn wait_error(what: &str, e: WaitError) -> StepError {
    match e {
        WaitError::Timeout => StepError::other(format!("{what} did not answer in time")),
        WaitError::Cancelled => StepError::other(format!("{what} was cancelled")),
        WaitError::Gone => StepError::other(format!("{what} ended without an answer")),
    }
}

/// Ask ScreenCaptureKit for the shareable content and return the main display.
fn main_display(cancel: &AtomicBool) -> Result<DisplayHandoff, StepError> {
    let (tx, rx) = channel::<Result<DisplayHandoff, StepError>>();
    let main_id = CGMainDisplayID();
    let block = RcBlock::new(
        move |content: *mut SCShareableContent, error: *mut NSError| {
            // SAFETY: the pointers are either null or valid for the duration of this call.
            let (content, error) = unsafe { (content.as_ref(), error.as_ref()) };
            let result = match (content, error) {
                (_, Some(e)) => Err(StepError::from_ns(e)),
                (None, None) => Err(StepError::other("no shareable content was returned")),
                (Some(c), None) => {
                    // SAFETY: `c` is valid for this call; `displays` is a plain getter.
                    let displays = unsafe { c.displays() }.to_vec();
                    // SAFETY: `displayID` is a plain getter on each valid display.
                    let pick = displays
                        .iter()
                        .position(|d| unsafe { d.displayID() } == main_id)
                        .unwrap_or(0);
                    match displays.into_iter().nth(pick) {
                        Some(d) => Ok(DisplayHandoff(d)),
                        None => Err(StepError::other("this Mac reports no display to capture")),
                    }
                }
            };
            let _ = tx.send(result);
        },
    );
    // SAFETY: `block` outlives the call, and the handler only touches its own arguments and a
    // channel sender; ScreenCaptureKit may run it on any thread, which that code allows.
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&block) };
    wait_reply(&rx, QUERY_TIMEOUT, cancel, STEP)
        .map_err(|e| wait_error("the screen content query", e))?
}

impl Drop for Capture {
    fn drop(&mut self) {
        LIVE_STREAMS.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Capture {
    /// Query the display, configure and start the stream with the settings of `attempt`.
    /// `shared` receives the frames. A stream whose start failed is stopped before returning.
    pub(crate) fn start(
        params: &Params,
        attempt: Attempt,
        shared: Arc<Shared>,
        cancel: &AtomicBool,
    ) -> Result<Capture, StepError> {
        let DisplayHandoff(display) = main_display(cancel)?;
        let display_id = {
            // SAFETY: plain getter on a valid display.
            unsafe { display.displayID() }
        };
        let (native, points) = native_pixels(display_id, &display);
        let cfg = config_for(attempt, native, params.cap, params.fps, params.shows_cursor);
        let (config, queue_depth) = configure(&cfg);
        tracing::info!(
            "ScreenCaptureKit start, attempt \"{}\": macOS {}; display {} {}x{} points, \
             {}x{} pixels; configuration {}; streams alive before this one: {}",
            attempt.name(),
            NSProcessInfo::processInfo().operatingSystemVersionString(),
            display_id,
            points.0,
            points.1,
            native.0,
            native.1,
            cfg.describe(queue_depth),
            LIVE_STREAMS.load(Ordering::Acquire)
        );
        // SAFETY: `initWithDisplay:excludingWindows:` (macOS 12.3+) takes a valid display and an
        // array of windows (none excluded); both live for the call.
        let filter = unsafe {
            SCContentFilter::initWithDisplay_excludingWindows(
                SCContentFilter::alloc(),
                &display,
                &NSArray::new(),
            )
        };
        let handler = Handler::new(shared);
        let queue = DispatchQueue::new(
            "io.github.windwerfer.MirrorWire.capture",
            DispatchQueueAttr::SERIAL,
        );
        // SAFETY: filter and configuration are valid; the delegate is our handler, which
        // implements `SCStreamDelegate` and outlives the stream (stored in `Capture`).
        let stream = unsafe {
            SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                &filter,
                &config,
                Some(ProtocolObject::from_ref(&*handler)),
            )
        };
        LIVE_STREAMS.fetch_add(1, Ordering::AcqRel);
        // From here on `Drop` balances the counter, and a failed start still stops the stream.
        let capture = Capture {
            stream,
            _handler: handler,
            _queue: queue,
            info: Info {
                display_id,
                native,
                points,
                out: (cfg.width, cfg.height),
            },
        };
        match capture.begin(cancel) {
            Ok(()) => Ok(capture),
            Err(e) => {
                tracing::warn!(
                    "ScreenCaptureKit start failed, attempt \"{}\": {}; configuration {}; \
                     filter: display {} ({}x{} points, {}x{} pixels); macOS {}; streams alive \
                     (including this one): {}",
                    attempt.name(),
                    e.detail,
                    cfg.describe(queue_depth),
                    display_id,
                    points.0,
                    points.1,
                    native.0,
                    native.1,
                    NSProcessInfo::processInfo().operatingSystemVersionString(),
                    LIVE_STREAMS.load(Ordering::Acquire)
                );
                capture.stop();
                Err(e)
            }
        }
    }

    /// Add the output and start the stream.
    fn begin(&self, cancel: &AtomicBool) -> Result<(), StepError> {
        // SAFETY: the handler implements `SCStreamOutput` and the serial queue is a plain
        // dispatch queue; the callback only does thread-safe work (see `handle_sample`).
        let added = unsafe {
            self.stream.addStreamOutput_type_sampleHandlerQueue_error(
                ProtocolObject::from_ref(&*self._handler),
                SCStreamOutputType::Screen,
                Some(&self._queue),
            )
        };
        if let Err(e) = added {
            return Err(StepError::from_ns(&e));
        }
        let (tx, rx) = channel::<Option<StepError>>();
        let done = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: null or valid for the duration of this call.
            let failure = unsafe { error.as_ref() }.map(StepError::from_ns);
            let _ = tx.send(failure);
        });
        // SAFETY: `done` outlives the call; it only touches its argument and a channel sender.
        unsafe { self.stream.startCaptureWithCompletionHandler(Some(&done)) };
        match wait_reply(&rx, START_TIMEOUT, cancel, STEP) {
            Ok(None) => Ok(()),
            Ok(Some(e)) => Err(e),
            Err(e) => Err(wait_error("the capture start", e)),
        }
    }

    /// Stop the stream and wait briefly for the system to confirm.
    pub(crate) fn stop(self) {
        let (tx, rx) = channel::<()>();
        let done = RcBlock::new(move |_error: *mut NSError| {
            let _ = tx.send(());
        });
        // SAFETY: `done` outlives the call and only sends on a channel; the stream is valid.
        unsafe { self.stream.stopCaptureWithCompletionHandler(Some(&done)) };
        let never = AtomicBool::new(false);
        let _ = wait_reply(&rx, STOP_TIMEOUT, &never, STEP);
    }
}

/// The stream configuration for `cfg` and its `queueDepth` (for the log). All setters exist since macOS 12.3, the first system
/// that has the class.
fn configure(cfg: &StartConfig) -> (Retained<SCStreamConfiguration>, i64) {
    // SAFETY: a fresh configuration object, set up on this thread only; each setter takes the
    // plain value (usize, bool, u32 fourcc, CMTime) its Apple header declares, and
    // `kCGColorSpaceSRGB` is a constant CFString exported by CoreGraphics (macOS 10.4+).
    unsafe {
        let config = SCStreamConfiguration::new();
        config.setWidth(cfg.width as usize);
        config.setHeight(cfg.height as usize);
        config.setScalesToFit(cfg.scales_to_fit);
        config.setShowsCursor(cfg.shows_cursor);
        config.setPixelFormat(cfg.pixel_format);
        config.setMinimumFrameInterval(CMTime {
            value: cfg.interval.0,
            timescale: cfg.interval.1,
            flags: CMTimeFlags::Valid,
            epoch: 0,
        });
        if cfg.srgb {
            config.setColorSpaceName(kCGColorSpaceSRGB);
        }
        // The depth we never set, read back for the log.
        let depth = config.queueDepth() as i64;
        (config, depth)
    }
}

/// The display's size in pixels (its current mode's backing size, else points times 1) and in
/// points (from ScreenCaptureKit's display).
fn native_pixels(display_id: u32, display: &SCDisplay) -> ((u32, u32), (u32, u32)) {
    // SAFETY: plain getters on a valid display.
    let (pw, ph) = unsafe { (display.width(), display.height()) };
    let points = (
        pw.clamp(0, MAX_EDGE as isize) as u32,
        ph.clamp(0, MAX_EDGE as isize) as u32,
    );
    let mode: Option<CFRetained<CGDisplayMode>> = CGDisplayCopyDisplayMode(display_id);
    let (w, h) = (
        CGDisplayMode::pixel_width(mode.as_deref()),
        CGDisplayMode::pixel_height(mode.as_deref()),
    );
    if w > 0 && h > 0 {
        return ((w.min(MAX_EDGE) as u32, h.min(MAX_EDGE) as u32), points);
    }
    (
        pixels_from_points((points.0 as f64, points.1 as f64), 1.0),
        points,
    )
}

// (4) ---------------------------------------------------------------------------------------
// Accessibility trust (M2). The `CGEvent` creation and posting calls the input thread uses are
// safe functions in `objc2-core-graphics`; only these two ApplicationServices calls are not.

/// Whether this process may post input events (Accessibility). Never prompts.
pub(crate) fn accessibility_trusted() -> bool {
    // SAFETY: `AXIsProcessTrusted` takes no arguments and has no preconditions; it returns a
    // bool.
    unsafe { objc2_application_services::AXIsProcessTrusted() }
}

/// Show the system's Accessibility prompt (it also adds MirrorWire to the Accessibility list).
/// Returns the trust state at the time of the call; the prompt itself is asynchronous.
pub(crate) fn prompt_accessibility() -> bool {
    use objc2_application_services::{kAXTrustedCheckOptionPrompt, AXIsProcessTrustedWithOptions};
    use objc2_core_foundation::{CFBoolean, CFDictionary, CFString};
    // SAFETY: `kAXTrustedCheckOptionPrompt` is a constant CFString that ApplicationServices
    // exports for the life of the process; reading the extern static copies a reference.
    let key: &CFString = unsafe { kAXTrustedCheckOptionPrompt };
    let options = CFDictionary::<CFString, CFBoolean>::from_slices(&[key], &[CFBoolean::new(true)]);
    // SAFETY: the options dictionary has exactly the documented shape (CFString key, CFBoolean
    // value) and lives for the call.
    unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) }
}
