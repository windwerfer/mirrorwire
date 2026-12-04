//! Windows.Graphics.Capture backend: monitor item, free-threaded frame pool, polling the newest
//! frame. Safe code only; the item and the texture access are in `sys/`.

use super::{Acquired, Backend, Event};
use crate::handoff::{SizeAction, SizeTracker};
use crate::plan::StartPlan;
use crate::sys::{self, device::Gpu};
use anyhow::{anyhow, Context as _, Result};
use crossbeam_channel::{bounded, Receiver, RecvTimeoutError};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use windows::core::IInspectable;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;

/// Frames in the pool. Two is the least WGC allows: fewer buffers, less latency.
const POOL_BUFFERS: i32 = 2;
const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

pub const MONITOR_GONE: &str = "The monitor being shared was turned off, unplugged or changed \
    so that it can no longer be captured. Press Presenter again to share a monitor that is on.";

pub struct Wgc {
    _item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    device: IDirect3DDevice,
    signal: Receiver<()>,
    closed: Arc<AtomicBool>,
    tracker: SizeTracker,
    label: String,
}

impl Wgc {
    pub fn start(gpu: &Gpu, plan: &StartPlan) -> Result<Self> {
        let item = sys::item::for_monitor(plan.monitor.handle)?;
        let size = item.Size().context("could not read the monitor size")?;
        let pool =
            Direct3D11CaptureFramePool::CreateFreeThreaded(&gpu.winrt, FORMAT, POOL_BUFFERS, size)
                .context("could not create the capture frame pool")?;
        let (tx, signal) = bounded::<()>(1);
        pool.FrameArrived(
            &TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(move |_, _| {
                // A full channel already says "a frame is waiting".
                let _ = tx.try_send(());
                Ok(())
            }),
        )
        .context("could not subscribe to capture frames")?;
        let closed = Arc::new(AtomicBool::new(false));
        let closed_flag = closed.clone();
        item.Closed(
            &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                closed_flag.store(true, Ordering::Release);
                Ok(())
            }),
        )
        .context("could not subscribe to the monitor closing")?;
        let session = pool
            .CreateCaptureSession(&item)
            .context("could not create the capture session")?;
        session
            .SetIsCursorCaptureEnabled(plan.cursor_in_frame)
            .context("could not set the cursor option")?;
        session
            .StartCapture()
            .context("Windows would not start the capture")?;
        let width = u32::try_from(size.Width).unwrap_or(0);
        let height = u32::try_from(size.Height).unwrap_or(0);
        Ok(Self {
            _item: item,
            pool,
            session,
            device: gpu.winrt.clone(),
            signal,
            closed,
            tracker: SizeTracker::new((width, height)),
            label: format!("{} {}", plan.backend.label(), plan.monitor.label()),
        })
    }

    /// The newest waiting frame; older ones are returned to the pool unused.
    fn newest(&self) -> Option<windows::Graphics::Capture::Direct3D11CaptureFrame> {
        let mut newest = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            newest = Some(frame);
        }
        newest
    }
}

impl Backend for Wgc {
    fn acquire(&mut self, timeout: Duration) -> Result<Event> {
        if self.closed.load(Ordering::Acquire) {
            return Ok(Event::Ended(MONITOR_GONE.to_string()));
        }
        match self.signal.recv_timeout(timeout) {
            Ok(()) => {}
            Err(RecvTimeoutError::Timeout) => return Ok(Event::Idle),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(anyhow!("the capture callback is gone"))
            }
        }
        let Some(frame) = self.newest() else {
            return Ok(Event::Idle);
        };
        let size = frame
            .ContentSize()
            .context("could not read the frame size")?;
        let content = (
            u32::try_from(size.Width).unwrap_or(0),
            u32::try_from(size.Height).unwrap_or(0),
        );
        match self.tracker.observe(content) {
            SizeAction::Skip => return Ok(Event::Idle),
            SizeAction::Keep => {}
            SizeAction::Recreate(w, h) => {
                tracing::info!("capture size changed to {w}x{h}; resizing the frame pool");
                self.pool
                    .Recreate(
                        &self.device,
                        FORMAT,
                        POOL_BUFFERS,
                        SizeInt32 {
                            Width: size.Width,
                            Height: size.Height,
                        },
                    )
                    .context("could not resize the capture to the new monitor size")?;
            }
        }
        let texture = sys::readback::texture_of(&frame.Surface().context("frame has no surface")?)?;
        Ok(Event::Frame(Acquired {
            texture,
            content,
            _hold: Box::new(frame),
        }))
    }

    fn describe(&self) -> String {
        self.label.clone()
    }
}

impl Drop for Wgc {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
