# macOS presenter: plan (planning only, nothing built)

Status: **plan, 2026-12-03, owner answers in.** No code, no `Cargo.toml`, packaging, CI,
`CHANGELOG`, version or tag was changed for this document. **D27 is DECIDED** in
[decisions.md](decisions.md) (section 12 below points there). The owner answered all five
questions on 2026-12-03 (section 13); sections 1, 5.1, 8.1, 9.3, 10.3 and 11 are updated to
match. Where an older paragraph in sections 3 to 7 still says "later", "not in v1" or
"optional", sections 1, 11, 12 and 13 win.

Owner decision this plan serves (Thomas, 2026-12-03, t370u): start a macOS presenter. **Minimum
macOS 12.3 (ScreenCaptureKit); no older capture path** (no CGDisplayStream, no pre-12.3 code).
Macs below 12.3, including the 2011 iMac on 10.13, stay **viewers only**. Test machine for the
presenter: iMac 2017 (i5, Radeon Pro 575, Ventura 13.7.8).

## 0. How this plan was sourced (D20 / AGENTS.md §2)

- **Allowed sources used:** Apple developer documentation pages (the `.md` renderings of
  `developer.apple.com/documentation/...`), Apple technote TN3179, Apple Developer Forums
  answers by Apple staff, docs.rs / crates.io `Cargo.toml` metadata of `objc2*` crates, and this
  repository.
- **Not used:** no source code of any other screen-sharing application, no GPL/LGPL/AGPL code,
  no FFmpeg source. One FFmpeg *documentation* page was fetched, but its VideoToolbox section was
  not reached, so every FFmpeg `h264_videotoolbox` statement below is marked unverified. Web
  searches also surfaced third-party repositories that wrap Apple's private virtual-display
  classes; only the search snippets were seen, **no code of them was opened**, and none of it is
  a source for anything here.
- **Marking:** "**[Apple]**" = read on an Apple page in this session. "**[crate]**" = read in the
  crate's published `Cargo.toml`. "**[unverified]**" = not confirmed from an allowed source; it
  must be checked on real hardware or in docs before anyone relies on it. Apple's reference pages
  for several C functions (`CGPreflightScreenCaptureAccess`, `CGRequestScreenCaptureAccess`,
  `CGEvent.post`) contain only the signature and availability, no behaviour text; behaviour
  claims about them are therefore marked.
- **Not verifiable from here:** nothing was compiled or run on a Mac. This box is Linux. Every
  performance and behaviour statement is a design claim until a hardware run shows numbers
  (AGENTS.md §1.7).

## 1. Summary (the answers first)

| Question | Answer |
|---|---|
| Capture | ScreenCaptureKit `SCStream` + `SCContentFilter` (display **and** single window, both in v1, with a picker in the presenter UI; D27), macOS 12.3+. Display capture first (M1), windows in M4. |
| Cursor | **Not burned in**: `showsCursor = false`; the cursor goes to the viewer as coordinates through the existing `CursorEvent` path. SCK has **no cursor metadata** (§3.1), so position comes from polling the system cursor position and the image from `NSCursor.currentSystem` (deprecated in macOS 27, §3.1). |
| Encode | **FFmpeg `h264_videotoolbox`** (already wired in `encode/ffmpeg.rs`) first, fed with a CPU copy of the captured frame. Direct `VTCompressionSession` only if the iMac numbers say the FFmpeg path misses the latency budget or cannot do IDR on demand (§4). |
| Input | `CGEvent` (pointer, left button, the four remote keys) in M2; **scroll, right/middle button and arbitrary keys arrive with protocol 15 in M3, on Linux and macOS together** (owner decision, D27). Needs the user's **Accessibility** permission, requested only when the viewer first uses pen or remote keys. |
| Pen pressure | **Not in v1.** `CGEvent` has public tablet pressure fields, but nothing public says that apps treat a synthetic, driverless event as a tablet pen. Time-boxed Krita spike in M5 (after input and protocol 15); pointer-only if it fails (§5.4). |
| **Extend** | **Not possible with public API.** Apple DTS: "No, not a public one" (§6). **The macOS presenter is mirror-only.** |
| Discovery | mDNS via `mdns-sd` as on the other platforms. macOS 15+: **Local Network permission** (user alert) covers advertising and sending UDP to the viewer. macOS 12.3 to 14: no such permission (§7). |
| Signing | Ad-hoc today (D9). **Trial (M6):** a self-signed certificate from a CI secret to keep the TCC identity stable across updates; outcome pending, instructions for the owner in §9.3. |
| Packaging | Keep the universal DMG minima (D9). Presenter code must not make the app unlaunchable on 10.13 / 11 (**main packaging risk**: the ScreenCaptureKit framework does not exist there, §9.2). Runtime gate disables the Presenter button below 12.3. |
| `unsafe` | Needed in our code in about 3 small sites in one new crate (§8). Owner report, required before implementation. |
| Protocol | **Stays 14 through M1 and M2. M3 bumps it to 15** (scroll, right/middle button, arbitrary keys) on Linux and macOS, both viewers, `protocol.md` and `CHANGELOG.md` in that milestone. M4 to M7 add no wire change. |

## 2. What exists today (verified in the repo)

- `crates/mirrorwire-media/src/source/mod.rs`: `FrameSource` trait (pull-based `RawFrame`
  with `data: Vec<u8>`, `PixelFormat::Bgra/Bgrx/...`), `CursorCapture::{Hidden, Embedded,
  Metadata}`, `CursorSink`, `CaptureMode::{Mirror, Extend}`. The only real source is the Linux
  portal (`#[cfg(all(target_os = "linux", feature = "portal"))]`). `FrameSource::remote_input`
  is where a source hands back an input channel.
- `crates/mirrorwire-media/src/encode/`: `EncoderBackend::VideoToolbox` exists and opens
  `h264_videotoolbox` with `realtime=1`, `allow_sw=0`, `prio_speed=1`, `profile=high`, NV12 via
  swscale (`ffmpeg.rs`, `open_with`). The BT.601 limited labels are set on the context for every
  encoder (decision log 2026-11-29). Keyframes are requested with `picture::Type::I`.
  **Never run on hardware** (roadmap, "macOS presenter").
- `Encoder::new` on macOS tries `VideoToolbox` then `X264`. **The macOS static FFmpeg has no
  libx264** (D8: LGPL parts + VideoToolbox only; `packaging/build-ffmpeg.sh`), so the second
  entry can never work there. The real fallback is FilmCraft (`--features filmcraft`, not in the
  DMG today). This is a small fix for M1 (§4.4).
- `crates/mirrorwire-app/src/gui/mod.rs`: `PRESENT_AVAILABLE = cfg!(all(target_os = "linux",
  feature = "portal"))`. On macOS the Presenter button is disabled today.
- `crates/mirrorwire-proto/src/control.rs`: `RemoteInput::{Key(RemoteKey), Pointer{phase, x, y,
  pressure: Option<u16>}, PenMode(bool)}`; `RemoteKey` is only `Next`, `Previous`, `Space`,
  `Escape`; `PointerPhase` is `Down/Move/Up` (left button only); x/y are 0..=65535.
  **No scroll, no right button, no other keys.**
- Packaging: `packaging/macos/Info.plist.in` already has `NSLocalNetworkUsageDescription` and
  `NSBonjourServices` (`_mirrorwire._udp`). `bundle.sh` ad-hoc signs with
  `codesign --force --deep --sign -`, no hardened runtime, no entitlements, and refuses a binary
  that links anything outside `/usr/lib` and `/System/Library`. CI builds the DMG with
  `--no-default-features --features gui,static-ffmpeg` (no `portal`, so no presenter code).
- `deny.toml` allows MIT, Apache-2.0, BSD-2/3, ISC, Zlib, Unicode-3.0, MPL-2.0, 0BSD,
  Unlicense, BSL-1.0, CDLA-Permissive-2.0, WTFPL; `[graph] all-features = true`, no target
  filter, so macOS-only dependencies are checked by the Linux `cargo deny` run too.
- Workspace lints: `undocumented_unsafe_blocks = deny` (clippy). `unsafe_code` is **not**
  denied workspace-wide; `proto`, `net`, `film`, `miracast-*` have `#![forbid(unsafe_code)]`,
  `mirrorwire-android` has `#![deny(unsafe_code)]` with two `#[allow(unsafe_code)]` items.

## 3. Capture (ScreenCaptureKit, macOS 12.3+)

### 3.1 API and facts

| Need | API | Evidence |
|---|---|---|
| Stream object | `SCStream(filter:configuration:delegate:)`, `addStreamOutput(_:type:sampleHandlerQueue:)`, `startCapture`, `stopCapture`, `updateConfiguration`, `updateContentFilter` | **[Apple]** SCStream page, macOS 12.3+ |
| Whole display | `SCContentFilter(display:excludingWindows:)`, `(display:excludingApplications:exceptingWindows:)`, `(display:including:)` | **[Apple]** SCContentFilter page, macOS 12.3+ |
| One window | `SCContentFilter(desktopIndependentWindow:)` | **[Apple]** same page |
| Enumerate | `SCShareableContent` (displays, windows, apps) | **[Apple]** (sample article, 12.3+ per the reference) |
| Frame rate | `SCStreamConfiguration.minimumFrameInterval` (a `CMTime`, "desired minimum time between frame updates"); Apple's sample sets 1/60 | **[Apple]** |
| Queue | `queueDepth`: default and minimum 3, "Don't exceed a queue depth of eight frames" | **[Apple]** |
| Output size | `width`, `height` (output pixels), `scalesToFit`, `sourceRect`, `destinationRect`, `preservesAspectRatio`; `SCContentFilter.pointPixelScale` ("scaling factor used to translate screen points into pixels") | **[Apple]** |
| Pixel formats | `BGRA`, `l10r`, `420v` (two-plane video range YCbCr 4:2:0), `420f` (full range) | **[Apple]** `pixelFormat` page, 12.3+ |
| Colour | `colorMatrix`, `colorSpaceName` ("color space to use for the output buffer") | **[Apple]** page lists them; the allowed constant values are **[unverified]** |
| Cursor | `showsCursor: Bool`, "The cursor is visible by default." No cursor position or image in the frame metadata: `SCStreamFrameInfo` keys are status, displayTime, scaleFactor, contentScale, contentRect, boundingRect, screenRect, dirtyRects, videoOrientation, presenterOverlayContentRect | **[Apple]** |
| Buffers | Each sample buffer wraps a `CVPixelBuffer` "backed by an `IOSurface`"; check `SCFrameStatus.complete` from the attachments first | **[Apple]** sample article |
| Damage | `dirtyRects` per frame (could drive "no change, skip encode"; not v1) | **[Apple]** |

### 3.2 Decisions

1. **Display capture only in v1** (`SCContentFilter(display:excludingWindows: [])`, main display
   by default; a display picker when `SCShareableContent` returns more than one). Window capture
   (`desktopIndependentWindow`) works the same way and is a later optional step (it needs a
   window picker UI and handling of window resize through the existing `stream_info` re-send);
   open question Q5.
2. **Do not use `SCContentSharingPicker`**: the search excerpt of Apple's sample article calls it
   the recommended picker, but it is newer than 12.3 (macOS 14 from general knowledge,
   **[unverified]** here; the sample article itself is listed as macOS 15.0+), so it cannot be
   our baseline.
3. **Size: scale on the GPU in SCK, not on the CPU.** An iMac 5K is 5120 x 2880 (Thomas's
   Radeon Pro 575 model is the 27-inch machine; **[unverified]** that his panel is 5K, check at
   the first run). A BGRA copy of 5K is about 59 MB per frame. Set `width`/`height` to the
   encoder size the presenter already resolves (the existing encode-size cap), with
   `scalesToFit` and `preservesAspectRatio`. The resolved size comes from the existing
   `EncoderConfig`; nothing new on the wire.
4. **Cursor not in the video** (`showsCursor = false`) so the viewer gets the cursor as
   coordinates, like Linux `CursorCapture::Metadata`. Because SCK offers no cursor metadata:
   - **Position:** poll the system cursor position on a timer thread at the capture rate
     (60 Hz default), send a `CursorEvent` only on change. The public calls are
     `CGEvent` created with no source then `location`, or `NSEvent.mouseLocation`. **[Apple]**
     `NSEvent.mouseLocation` "returns the location regardless of the current event or pending
     events", in screen coordinates (y up, bottom-left origin; convert). Whether either call
     needs Input Monitoring or Accessibility on recent macOS is **[unverified]**: hardware test.
   - **Image:** `NSCursor.currentSystem` returns "a cursor whose image and hot spot match those
     of the currently-displayed cursor on the system" **[Apple]**; it is documented as
     available macOS 10.6 to **27.0** (i.e. deprecated at 27), so it works on the target
     range today and needs a replacement before macOS 27 is the target. It is an AppKit class:
     main-thread rules apply (objc2 expresses them with `MainThreadMarker`).
   - **Fallback:** if cursor polling cannot be made to work (permission, main-thread cost),
     `showsCursor = true` and `CursorCapture::Embedded`, exactly like the Linux embedded
     fallback; the GUI line already reports "cursor embedded". Decide in M5 from the hardware
     result; M1 may start with Embedded to get video on screen first.
5. **Colours.** The pipeline label is BT.601 limited (protocol.md section 3, decision log
   2026-11-29). Two safe orders:
   - **M1: ask for `BGRA` and reuse the existing `convert_cpu` (swscale) path**, which is
     already pinned by the `*_colours_are_labelled_bt601_limited` tests. Zero new colour risk,
     costs CPU (the Linux x264 path does the same today). Measure it.
   - **Optimisation after M1 numbers:** ask SCK for `420v` and `colorMatrix` = BT.601 so the
     GPU does the conversion. Only if a hardware capture of the test pattern shows the same
     small colour error as the Linux fixed path (the 2026-11-29 measurement method). Until then
     NV12 from SCK may carry a different matrix than the label (the exact bug fixed on Linux).
   - **Wide gamut:** a Mac display is Display P3 typically. Ask `colorSpaceName` for sRGB
     (property exists **[Apple]**; the constant name is **[unverified]**) or the picture will
     look over-saturated against the sRGB/BT.601 label. Hardware check with a known test image.
6. **Frame hand-over.** M1 copies the locked `IOSurface` planes into `RawFrame.data` (one
   memcpy at the already-scaled size, about 8 MB at 1080p BGRA, about 15 MB at 1440p) inside the
   SCK callback, then drops the pixel buffer. This needs **no `unsafe impl Send`** for Core
   Video objects (nothing crosses threads except bytes). Zero-copy is §4.3 and only if
   measured to matter.
7. **Frame pacing.** SCK delivers a frame when something changes, with `status` values other
   than `complete` for idle frames **[Apple]** (status key exists; the value list is
   **[unverified]**). `FrameSource::poll_frame` already models damage-driven sources (portal).
   The source re-sends the held frame to a newly connected viewer exactly as the portal source
   does. `minimumFrameInterval` follows the existing fps setting (30/60/max; "max" = the
   display's refresh, **[unverified]** how SCK reports it, use 1/120 and measure).

### 3.3 Permission (TCC) flow and first launch

- **[Apple]** (sample article): "The first time you run this sample, the system prompts you to
  grant the app Screen Recording permission. After you grant permission, you need to restart the
  app to enable capture." So the **app must be restarted after the grant**, and the UI must say
  so.
- `CGPreflightScreenCaptureAccess() -> Bool` and `CGRequestScreenCaptureAccess() -> Bool`
  exist, macOS 10.15+ **[Apple]** (signatures and availability only; the pages carry no
  behaviour text). **[unverified]:** Preflight does not prompt; Request prompts once.
- Info.plist: `NSScreenCaptureUsageDescription` (a search excerpt of Apple's sample article
  names it; **[unverified]** whether it is required for a non-sandboxed app). Cheap to add.
- **Flow in the app (all messages visible in the GUI, AGENTS.md §1.8):**
  1. Presenter button pressed. macOS < 12.3: stop with the version message (section 9.1).
  2. `Preflight` false: call `Request` once (system alert). Show in the presenter window,
     persistent until fixed: *"MirrorWire needs Screen Recording permission. Open System
     Settings > Privacy & Security > Screen Recording, switch MirrorWire on, then quit and reopen
     MirrorWire."* plus an "Open System Settings" button (the `x-apple.systempreferences:` URL
     for the Screen Recording pane is widely used but **[unverified]** from an allowed source;
     the written path in the text is the fallback).
  3. `Preflight` true but `SCShareableContent` / `startCapture` return an error (SCK errors
     include a "user declined" code; exact value **[unverified]**): same message plus the raw
     error text under "Details".
  4. The first-frame wait has a timeout with a message, as the portal source has, so a silent
     stall is never invisible.
- **Re-prompts:** newer macOS asks users to re-approve screen recording periodically (reported
  for macOS 15); **[unverified]** from allowed sources and not testable on Ventura. Document as
  a known behaviour to look for on 15+.
- **Picker:** `SCContentSharingPicker` might change the permission model but is newer than 12.3 (above); not used.

## 4. Encoding

### 4.1 Requirements (D7, protocol.md section 3)

H.264, High profile, no B-frames, no look-ahead, IDR on demand, real-time, BT.601 limited
labels, Annex B output the viewers already parse. Intra refresh optional (not on VT).

### 4.2 Option A: FFmpeg `h264_videotoolbox` (existing path)

- Exists and is built into the static FFmpeg (`--enable-encoder=h264_videotoolbox`).
- Code already sets `realtime=1`, `allow_sw=0`, `prio_speed=1`, `profile=high`, max B-frames 0,
  GOP, BT.601 labels. FFmpeg returns Annex B packets (no AVCC conversion in our code).
- Licence: D8 already permits the LGPL static FFmpeg with VideoToolbox on macOS.
- Unsafe in our code: none new (the existing ffmpeg-next `unsafe` stays; our macOS crate only
  hands over bytes).
- **[unverified], decide with numbers on the iMac:** (a) whether the FFmpeg wrapper honours
  `picture::Type::I` as a real IDR with SPS/PPS (viewers need an IDR to recover; a non-IDR "I"
  frame would break recovery); (b) whether it turns on Apple's low-latency mode
  (`kVTVideoEncoderSpecification_EnableLowLatencyRateControl`, below) or leaves VT's default
  rate control with its internal delay; (c) the real capture-to-encoded latency; (d) VT hardware
  H.264 on this Intel iMac (Quick Sync via the iGPU vs the Radeon) and what `allow_sw=0` does if
  no hardware encoder opens.
- Colour conversion: CPU swscale to NV12 as for x264 today (BGRA input), so colours are proven.

### 4.3 Option B: direct VideoToolbox (`VTCompressionSession`)

- **[Apple]** facts that make it attractive: `kVTVideoEncoderSpecification_EnableLowLatencyRateControl`
  (macOS 11.3+): "Specifies to select an encoder that supports low-latency operation and enables
  low-latency mode", which enforces "Infinite GOP (all P frames following the beginning IDR). No
  frame reordering (B frame) or looking ahead. Only High profiles. The encoder sets the levels
  automatically. Temporal Layer structure."; `kVTCompressionPropertyKey_RealTime`
  ("recommended that the video encoder perform compression in real time"; default NULL =
  unknown); `kVTCompressionPropertyKey_AllowFrameReordering` (set false to prevent reordering;
  macOS 10.8+); `kVTEncodeFrameOptionKey_ForceKeyFrame` in the per-frame `frameProperties`
  ("it may not be possible for the encoder to accommodate all requests"). Apple's sentence about
  force-keyframe not always honoured applies to this path too.
- Gains: guaranteed low-latency mode, per-frame `ForceKeyFrame`, and **zero-copy** from SCK:
  the `CVPixelBuffer` from the sample buffer goes straight into
  `VTCompressionSessionEncodeFrame`; with `420v` from SCK no CPU conversion at all.
- Costs: our own code for AVCC to Annex B conversion, SPS/PPS extraction from the format
  description (the relevant CoreMedia getter and the colour-tag keys `ColorPrimaries`,
  `TransferFunction`, `YCbCrMatrix` are **[unverified]**, not fetched), output callback
  (a block/C callback = `unsafe`), rate control and live bitrate change for the adaptive bitrate
  (`AverageBitRate` / `DataRateLimits` set on a live session: **[unverified]** behaviour), more
  `unsafe` in our code (§8), a second code path to test with no x86 CI hardware.
- Cross-thread `CVPixelBuffer` ownership would need `unsafe impl Send`, unless encoding runs on
  the SCK callback queue itself (possible: SCK lets us give it a serial dispatch queue; encode
  there and send encoded bytes on).

### 4.4 Recommendation

1. **v1 = Option A** with BGRA capture, CPU copy, existing swscale conversion. Smallest
   `unsafe`, reuses tested code, D8-compatible.
2. **Gate in M1** on iMac numbers (loopback-style stats: capture_to_encoded, decode, end-to-end;
   same args before/after): if (a) IDR on demand is not a real IDR, or (b) capture to encoded
   exceeds what the Linux x264 path does on the T480s (about 6 ms per the 2026-12-02 handoff)
   by a margin Thomas can feel, then **M7 = Option B** (direct VT, with 420v zero-copy).
3. **Fallback chain on macOS** (fix `Encoder::new`'s `Auto` order, which lists the impossible
   `X264`): VideoToolbox hardware (`allow_sw=0`) -> VideoToolbox with `allow_sw=1` (Apple's own
   software encoder; availability **[unverified]**, test on the iMac) -> FilmCraft (pure Rust,
   already in the tree behind `filmcraft`, +0.8 MB; must then be enabled in the DMG build).
   If all fail: GUI message (AGENTS.md §1.8), never a crash.

## 5. Input (CGEvent)

### 5.1 What our protocol carries (see §2)

`Key(Next|Previous|Space|Escape)`, `Pointer{Down|Move|Up, x, y, pressure}` (left button, 0..65535
per axis over the mirrored picture), `PenMode(bool)`. Mapping to macOS:

| Remote input | CGEvent | Note |
|---|---|---|
| `Move` | `mouseMoved` (`leftMouseDragged` while a stroke is down) | **[Apple]** `CGEventType` list has both; created with `CGEvent(mouseEventSource:mouseType:mouseCursorPosition:mouseButton:)` |
| `Down` / `Up` | `leftMouseDown` / `leftMouseUp` | same |
| keys | `keyDown` / `keyUp` with a virtual keycode | Right arrow, Left arrow, Space, Escape. The keycode constants are Apple's `Events.h` values, **[unverified]** here; verify on hardware. Layout independent. |
| scroll | `scrollWheel` | **M3 (protocol 15)**; no message exists before that |
| right/middle | `rightMouse*` / `otherMouse*` | **M3 (protocol 15)** |
| arbitrary keys | `keyDown` / `keyUp` | **M3 (protocol 15)**; key identity on the wire (a keysym or a layout-independent code) is decided in M3 and written to `protocol.md`; modifiers and text input to be designed there |

> **Update 2026-12-05:** protocol 15 exists (D29, protocol.md 2a: key = USB HID usage, scroll in 1/120 notches, `pointer.button`). The macOS presenter currently maps only the four slide keys from their HID usage and ignores and logs the rest; the HID usage to `kVK_*` table, `scrollWheel` and `rightMouse*/otherMouse*` events are this plan's M3 (Linux part already done by P15).

Scroll, a right/middle button and arbitrary keys are a wire change (new `RemoteInput` variants
and viewer capture): **owner decision 2026-12-03 (D27): protocol 15, on Linux and macOS
together, as its own milestone M3.** M2 ships only what protocol 14 carries.

### 5.2 Permission (Accessibility) and UI

- Posting events to the system needs the user's **Accessibility** permission. Apple's reference
  page for `AXIsProcessTrustedWithOptions` could not be fetched (404) and the `CGEvent.post(tap:)`
  page has no behaviour text; the statement rests on Apple Developer Forums threads (posting
  events works for a sandboxed app but "requires accessibility permission"; the trust check can
  return stale values after the user toggles the setting). **Treat as [unverified] until the
  iMac run.**
- `AXIsProcessTrustedWithOptions` with the prompt option asks (opens the system pane), the plain
  `AXIsProcessTrusted` only reports. Both live in the ApplicationServices (HIServices) area;
  `objc2-application-services` has the feature flags `HIServices`, `Accessibility`,
  `AXUIElement` **[crate]** but whether the trust functions are bound is **[unverified]**.
- **When to ask:** like Linux's pen permission (decision log 2026-11-25), **only when the viewer
  switches Pen or the remote keys on** (`pen_mode` / first `Key`), never at presenter start. So a
  view-only user is never asked for Accessibility. The presenter window shows a dialog-style
  line while the system pane is open and drops input until trusted.
- **Denied/not yet granted message (visible in the window):** *"Pen and remote keys need the
  Accessibility permission. Open System Settings > Privacy & Security > Accessibility and switch
  MirrorWire on. Video keeps working without it."* Input is dropped and counted, not queued.
- `CGEvent` posting is subject to **secure input** (password fields) and to the macOS
  login window; no workaround, we do not fight it.

### 5.3 Coordinate mapping (0..65535 to display points)

- `CGEvent` positions are **global display coordinates in points**, origin top-left of the main
  display, y down (Quartz). Retina scale is irrelevant for events (points); it only matters for
  the capture pixel size. **[unverified]** wording from the CGEvent page (not fetched); this is
  the long-standing Quartz convention, confirm on the iMac.
- Map: `x_pt = bounds.x + (x / 65535) * bounds.w` (and y), where `bounds` is the
  captured display's frame in global points (`CGDisplayBounds` of the display chosen in capture;
  for window capture the window frame, **[unverified]** coordinate space of `SCWindow.frame`).
  Menu bar: display capture includes it (`SCContentFilter.includeMenuBar` exists **[Apple]**,
  default **[unverified]**) so the mapping is over the full display bounds, not the usable area.
- **Multiple displays:** the mapped display is the *captured* display; other displays have other
  origins (can be negative). Bounds are re-read at each stroke start (displays can be moved or
  unplugged); if the display is gone, drop and show "captured display no longer available".
- **Pen "no video" surface** and the viewer's aspect-fit already work in proto
  (`fit_rect`), so the presenter only maps the normalised result. Put the mapping in a
  platform-neutral pure function (unit-testable on Linux, see §10).
- The presenter's own cursor position as *output* (cursor metadata, §3.2) uses the inverse
  mapping, clamped to the captured display.

### 5.4 Pen pressure: honest evaluation

**What is public [Apple]:**
- `CGEventType.tabletPointer` ("Specifies a tablet pointer event") and `.tabletProximity`.
- `CGEventField`: `tabletEventPointX/Y/Z`, `tabletEventPointButtons`, `tabletEventPointPressure`
  ("0.0 represents no pressure, and 1.0 represents maximum pressure"), `tabletEventTiltX/Y`,
  `tabletEventRotation`, `tabletEventTangentialPressure`, `tabletEventDeviceID`, vendor fields,
  and the `tabletProximityEvent*` fields (vendor/tablet/pointer IDs, capability mask, pointer
  type, "enter proximity"). `mouseEventPressure`: "commonly set by tablet pens mimicking a
  mouse"; `mouseEventSubtype` exists.
- The `CGEventType` page: "tablet devices may generate mouse events with embedded tablet data,
  or tablet pointer and proximity events. Tablet mouse events allow tablets to be used with
  applications that are not tablet-aware."
- The generic setters `setDoubleValueField` / `setIntegerValueField` are public **[Apple]**.

**What is not established by any allowed source:**
1. That an app (Krita, Photoshop, Pixelmator, the system) **treats a synthetic event as a
   pen** when no tablet driver registered a device. Apple documents the *fields* (what a tablet
   driver sets) but nothing says an arbitrary process posting them gets pressure-aware
   behaviour. Real tablet events also carry a proximity event that identifies the device first.
2. The numeric value of the mouse subtype constant for "tablet point" (an `NSEvent` constant;
   not fetched).
3. Whether the system filters or ignores tablet fields on events not produced by a registered
   device.

**Verdict:** the *API calls exist and are public*, so no private API is needed to try. Whether
it *works* cannot be known from documentation. **Plan: v1 = pointer-only** (as Linux without the
opt-in), `pressure` ignored on macOS, the GUI says "Pen pressure is not available on macOS" next
to the setting. **M5 includes one time-boxed spike (about half a session plus an hour of
Thomas's time):** post a proximity event then tablet-flavoured mouse events with
`mouseEventPressure` and `tabletEventPointPressure`, and look at Krita's tablet tester. If it
shows pressure, wire it behind the same opt-in as D26; if not, record "no" in the decision log
and stop. There is no macOS equivalent of `/dev/uinput` (D26): the only route to a real,
recognised virtual tablet is a DriverKit/HID driver, which needs an Apple-granted entitlement
and a signing identity we do not have (D9) and is **out of scope**. No private API under any
outcome.

## 6. Extend mode (virtual second display)

- **Public API: none.** Apple Developer Forums, "Is there a supported public API to create a
  macOS desktop display?": Apple DTS engineer (accepted answer, Aug 2026): "No, not a public one.
  There's an SPI thats relatively widely known and which several apps have built upon, but
  we've never provided public API for this." **[Apple]**
- `CGVirtualDisplay` is that SPI. This plan does not read, and no session may read, any header
  dump or wrapper of it (D20: undocumented, unknown licence, and a private API breaks "no
  private APIs" and the Mac App Store, though we are not on it). **Rejected.**
- Quartz Display Services (the public CoreGraphics display API) configures *existing* displays
  (mirroring, resolution) and does not create new ones.
- The other documented route, a **DriverKit display driver** (PGDisplay in
  ParavirtualizedGraphics is for virtual machines), needs Apple-granted entitlements and a
  signing identity (D9 forbids a paid account). **Rejected for now.**
- **Result: the macOS presenter is mirror-only.** What the UI does with the Mirror/Extend
  setting on macOS:
  - The setting is **disabled, not hidden**, forced to Mirror, with the line: *"Extend is not
    available on macOS: macOS has no public way for an app to add a screen. Mirror shows an
    existing display. A physical or HDMI dummy display plugged into the Mac can be mirrored
    here as a second display."* (The last sentence is a user workaround, not an app feature.)
  - `--mode extend` / `MIRRORWIRE_MODE=extend` / a saved `extend` setting on macOS: start in
    Mirror and show the same line (never an error exit, AGENTS.md §1.8: it is visible in the GUI).
  - The per-mode restore token file is Linux-only; nothing to do.
  - The viewer-side `display` hint in `hello` (D19) is still received and ignored.

## 7. Discovery and network

- mDNS: `mdns-sd` 0.21 (already a dependency of `mirrorwire-net`, used by the macOS viewer
  today). It speaks multicast UDP itself and does not use Apple's `dnssd` API **[repo]**.
- Firewall prompt (all macOS versions): the presenter listens on UDP 47800. With the macOS
  application firewall on, the system may show an "accept incoming connections" alert for the
  binary; how it treats ad-hoc signed apps is **[unverified]** (Apple page not fetched).
  Hardware test with the firewall on. The presenter window gets a short macOS line mirroring
  the Linux firewall guide, no admin action of ours (D14).
- **macOS 12.3 to 14: no Local Network privacy.** **[Apple]** TN3179: introduced on macOS in
  macOS 15 ("WWDC 2024 Session 10123"; table: macOS, introduced 15).
- **macOS 15 and later: Local Network permission**, per user account, asked on the first local
  network operation. **[Apple]** TN3179 tables:
  - Registering a Bonjour service, browsing, resolving: **requires** (applies to all APIs that
    use Bonjour).
  - Sending UDP unicast / multicast / broadcast and connecting a UDP socket: **requires**.
  - **Receiving** an incoming UDP *unicast* and listening for TCP: does **not** require.
  - Receiving incoming UDP multicast/broadcast: requires.
  - So advertising over multicast (`mdns-sd`) and the QUIC replies to the viewer (UDP unicast
    send) are covered by the same single permission; a denied permission means the viewer cannot
    connect or see the presenter. mDNS multicast over raw sockets is covered by the multicast
    rows ("applies to all networking APIs ... BSD Sockets").
  - The multicast *entitlement* "isn't required on macOS" **[Apple]**.
  - The alert appears automatically at the first local network operation; **there is no API to
    query the state** (TN3179: "There's no general API that returns whether the current process
    has local network access"). The Bonjour error `kDNSServiceErr_PolicyDenied` and
    `NWPath.UnsatisfiedReason.localNetworkDenied` exist but belong to Apple's own APIs that we do
    not use. So: show a standing hint in the presenter window on macOS 15+ ("If a viewer cannot
    find or reach this Mac, check System Settings > Privacy & Security > Local Network").
    Trigger the alert early on purpose by starting the mDNS advertisement when presenting
    starts (the user is at the Mac and sees the alert).
  - Programs from Terminal are exempt ("Command-line tools run from Terminal or over SSH");
    **a hardware test run from Terminal therefore does not reproduce the app's behaviour**:
    always test the `.app` from Finder.
  - **Identity tracking [Apple]:** "Local network privacy tracks the identity of your program
    using its code signature ... ad hoc signed code ... To ensure that local network privacy
    reliably tracks the identity ... sign it with an Apple-issued code-signing identity", plus
    the main executable needs a unique UUID. Same ad-hoc caveat as TCC (§9.3).
- Info.plist: `NSLocalNetworkUsageDescription` and `NSBonjourServices` (`_mirrorwire._udp`) are
  already there. **Change the description text** from "finds and connects to screens" to also
  say it shares this Mac's screen with devices on the network. `NSBonjourServices` for the
  presenter side (registering): TN3179 says to list service types for registering/browsing.
- Nothing in Info.plist or entitlements for UDP listening on a non-sandboxed app **[unverified]**
  (we are not sandboxed; keep it that way).

## 8. Crates and bindings

All versions are what docs.rs / crates.io showed on 2026-12-03.

| Crate | Version | Licence | Use | Notes |
|---|---|---|---|---|
| `objc2` | 0.6.5 **[crate]** | MIT | Objective-C runtime, `define_class!`, `Retained`, `MainThreadMarker` | the base; maintained |
| `objc2-screen-capture-kit` | 0.3.2 **[crate]** | Zlib OR Apache-2.0 OR MIT | `SCStream`, `SCContentFilter`, `SCShareableContent`, `SCStreamConfiguration`, `SCStreamOutput`. Features default on: `SCStream`, `SCShareableContent`, `SCError`, ... | MSRV 1.71; targets aarch64/x86_64-apple-darwin; docs do not state a minimum macOS (**[unverified]**, binds the 12.3 API as Apple's headers declare) |
| `objc2-foundation` | 0.3.2 **[crate]** | same family (Zlib OR Apache-2.0 OR MIT) | `NSProcessInfo` (version gate), strings, errors | |
| `objc2-core-media` | 0.3.2 **[crate]** | same family | `CMSampleBuffer`, `CMTime` | |
| `objc2-core-video` | 0.3.2 (a dependency of `objc2-video-toolbox` **[crate]**) | same family (**[unverified]** per crate; verify with `cargo deny` at M1) | `CVPixelBuffer` lock and plane access | where our `unsafe` slice is |
| `objc2-core-graphics` | 0.3.2 **[crate]** | Zlib OR Apache-2.0 OR MIT | `CGEvent` (default feature), display functions (`CGDirectDisplay`, ...), `CGWindow`; also screen-capture access functions (**[unverified]** which are bound) | input injection and display bounds |
| `objc2-application-services` | 0.3.2 **[crate]** | Zlib OR Apache-2.0 OR MIT | `HIServices`, `Accessibility`, `AXUIElement`, `AXValue` flags | whether `AXIsProcessTrusted*` is bound: **[unverified]** |
| `objc2-app-kit` | 0.3.x (**[unverified]** not fetched) | same family expected | `NSCursor`, `NSEvent` | cursor image and position; main-thread only |
| `objc2-video-toolbox` | 0.3.2 **[crate]** | Zlib OR Apache-2.0 OR MIT | `VTCompressionSession` | **only for M7 (Option B)**; not needed for v1 |
| `dispatch2` | 0.3 to 0.4 (range **[crate]**) | Zlib OR Apache-2.0 OR MIT (**[unverified]**, verify) | serial dispatch queue for SCK callbacks | |
| `block2` | 0.6 to 0.7 (range **[crate]**) | MIT-family (**[unverified]**, verify) | completion-handler blocks (`startCapture`, `SCShareableContent`) | |

All of Zlib, Apache-2.0 and MIT are on the `deny.toml` allow list; `cargo deny` runs
`all-features` without a target filter, so these macOS-only crates are checked by the normal
Linux job. Binary-size cost: bindings are generated per-feature; enable only the needed
features (`default-features = false`).

**`unsafe` pushed into our code by these crates:** the bindings are generated from Apple's
headers. objc2 marks a method safe only when the header gives enough to prove it; much of the
generated surface is therefore `unsafe fn` (**[unverified]** how much for the specific calls
we use; the M1 session must list them exactly, not guess). That drives §8.1.

**Rejected or not chosen:**

| Crate | Why |
|---|---|
| `screencapturekit` (a different crate from objc2's) | its docs.rs 0.3.5 build was shown as failed in the search result; licence and maintenance not verified; a second Objective-C binding stack next to `objc2` |
| `screen-capture-kit` (0.7.x, MIT OR Apache-2.0 per the docs.rs listing) | not objc2-based, separate wrapper style, adds a second binding stack; maintenance not verified. Could be revisited only if `objc2-screen-capture-kit` proves unusable, and then only its public documentation read, never copied |
| servo `core-graphics` / `core-foundation` | an older, separate binding family, mostly a duplicate of `objc2-core-graphics`; licence not re-verified here |
| `scap`, `cidre` and similar higher-level capture/media crates | licence and unsafe-surface not verified; higher-level wrappers hide where `unsafe` lives, against D15's "tell the owner where" |
| any `CGVirtualDisplay` wrapper | private API (§6) |
| a Swift or Objective-C shim compiled in the build | adds a second language and toolchain to CI and a larger, less reviewable FFI surface than the small Rust sites below |
| `ffmpeg-next` VideoToolbox hwaccel context for zero-copy | possible later, but it widens the existing FFmpeg `unsafe`; revisit only with M7 numbers |

### 8.1 D15 unsafe report (for the owner, before any implementation session writes `unsafe`)

**Nothing was added in this session.** This is where `unsafe` would be needed in **our** code in
a later session, why, how it is contained, and what else was considered.

**Containment (applies to every site):** a **new crate `mirrorwire-macos`** (compiled only for
`target_os = "macos"`; its source is `#![deny(unsafe_code)]` at the crate root and
`#[allow(unsafe_code)]` on exactly one small module, `sys.rs`), with a safe public API. The
platform-neutral logic (coordinate mapping, permission state to message, version gate, state
machine) lives in a *separate, safe* module of the same crate that is **not** `cfg(macos)`, so
Linux CI tests it. `mirrorwire-media` / `mirrorwire-app` call only the safe API, as with
`portal.rs`. **Never** in `mirrorwire-proto` or `mirrorwire-net` (D15). Every block has a
`// SAFETY:` comment (the workspace lint `undocumented_unsafe_blocks = deny` already enforces
it). The new crate needs the crate-layer check in `cargo xtask ci` taught about it (decision for
that session; recorded here). Alternative considered and rejected: a module inside
`mirrorwire-media` with `#[allow(unsafe_code)]`, like `portal.rs`: it works, but then
`mirrorwire-media` pulls the Objective-C crates on macOS builds for the viewer-only path, and
the `unsafe` sits in a crate that already holds FFmpeg `unsafe`, which makes the audit harder.

**Sites (expected, to be confirmed against what `objc2-*` marks safe, by the M1 session):**

| # | Where (`sys.rs`) | What | Why unavoidable | Containment / invariant | Safe alternative considered, why not enough |
|---|---|---|---|---|---|
| 1 | The SCK output/delegate class: `define_class!` implementing `SCStreamOutput` and `SCStreamDelegate` | Our Rust type receives Objective-C callbacks (`stream:didOutputSampleBuffer:ofType:`, `stream:didStopWithError:`) | The framework calls *into* us through an Objective-C protocol; objc2 requires `unsafe impl` for protocol conformance in the class definition because the compiler cannot check the selector/type contract. There is no callback-free SCK API. | One class, one file; the callback only validates the status, locks, copies bytes (site 2), unlocks, and sends through a bounded channel (`try_send`, never blocks the SCK queue). Class holds only `Send + Sync` data (a channel sender, atomics). | `SCScreenshotManager` (single frames, macOS 14+: not baseline, too slow). A Swift/ObjC shim: needs another toolchain, bigger FFI. An objc2 safe helper that hides the macro: none exists. |
| 2 | `with_locked_pixels(&CVPixelBuffer, f)` | Lock the buffer's `IOSurface`, read the base address and per-plane stride into a `&[u8]` for the copy, unlock | Core Video exposes the surface memory only as a raw base-address pointer with a row stride; making a slice of it is a raw-pointer to slice conversion the compiler cannot verify. | One function; creates the slice only between the lock and the unlock call (RAII guard type that unlocks on drop, so an early return cannot leak the lock); length = `bytes_per_row * height` checked with `checked_mul` and compared to the plane size reported by Core Video; the slice never escapes the closure; copies into `Vec<u8>` immediately. | Using `objc2-io-surface` / `objc2-core-video` safe accessors: they return the pointer; the slice step stays ours. Asking SCK for a CPU-readable *copy*: there is none (the delivered object is the surface). Zero-copy in M7 would remove this site but add the VT ones. |
| 3 | Permission FFI: `CGPreflightScreenCaptureAccess`, `CGRequestScreenCaptureAccess`, `AXIsProcessTrustedWithOptions` | Plain C calls returning `bool`; the last takes a CF dictionary | If `objc2-core-graphics` / `objc2-application-services` bind them as `unsafe fn` (extern C), calling needs `unsafe`. If they bind them safe, this site disappears. | A 3-function wrapper returning an enum; no pointers cross; the dictionary is built with safe `objc2-core-foundation` types or avoided (use the non-prompting `AXIsProcessTrusted` and open the system pane ourselves). | Spawning `/usr/bin/open` or a helper: cannot read the state. Hand-written `extern "C"` blocks: strictly worse (we would write the `unsafe`). |
| 4 | `CGEvent` creation and `post` | Build and post mouse/key events | `objc2-core-graphics` may mark `CGEvent::new_*` / `post` as `unsafe` (raw `CFTypeRef` options); **[unverified]** | `input.rs` wrapper, input already range-checked (`x`/`y` clamped, only the four keys, finite numbers); the event is created, posted, dropped in one function. | none safe if the bindings are `unsafe`; if safe, no site |
| 5 | M5: `NSCursor::currentSystem` image to bytes | The cursor image becomes RGBA bytes | `NSBitmapImageRep`/`CGImage` pixel access: same pattern as site 2 | reuse site 2's guard | `showsCursor = true` (Embedded) avoids this site entirely: the fallback |
| 6 | **M7 only** (direct VT, if chosen) | `VTCompressionSessionCreate` with an output callback, `EncodeFrame`, CF dictionary properties, `CVPixelBuffer` hand-over | C callback and raw CF types; cross-thread buffer ownership would need `unsafe impl Send` | Encode on the SCK serial queue so no buffer crosses threads; keep the session in one struct with a `Drop` that invalidates it first | FFmpeg path (v1). This is why Option B is gated by numbers. |

**Window capture (M4) adds no new kind of site.** A window filter (`SCContentFilter(desktopIndependentWindow:)`)
and `SCShareableContent` enumeration are plain Objective-C calls through the same objc2 bindings;
the callback class (site 1) and the pixel lock (site 2) are reused unchanged. Expected added
`unsafe`: none, unless the objc2 bindings for `SCShareableContent` completion handlers or
window/display properties are `unsafe fn` (block-based async API: a completion-handler block
may need an `unsafe` call, **[unverified]**). M4 must list every such call in its D15 report. A
window size that changes while streaming (resize, minimise) is handled by reconfiguring the
stream, not by raw buffers.

**Estimate:** M1 introduces sites 1 and 2 (and 3 if bound unsafe): on the order of 50 to 80 lines
of `unsafe`-adjacent code including the `// SAFETY:` comments, in one module. M2 adds site 4
(maybe zero). M3 (protocol 15) adds a keycode map (safe) and more `CGEvent` calls inside site 4,
no new site. M4: see above. M5 adds site 5 (maybe zero with the Embedded fallback). M7 (optional)
adds site 6 (about 150 lines) **and requires a fresh owner report**. **No `unsafe impl Send`/`Sync` in M1 to M6**: the
design copies bytes out in the callback so no Core Video object crosses a thread. If a later
change needs one, that is a new D15 report.

**How to minimise further:** (a) prefer objc2 APIs that are already safe, and list every
`unsafe fn` actually used in the M1 report; (b) hold no state outside `Retained` smart pointers;
(c) keep the callback tiny (validate, copy, `try_send`); (d) do the permission and version
checks through safe `NSProcessInfo` and a non-prompting trust check where possible; (e) tests
(run on Linux for the neutral module, on the iMac for `sys.rs`) pin each invariant (length
check, unlock-on-error).

## 9. Packaging

### 9.1 Runtime gate (preferred over a separate build)

- **Do not raise the DMG minimum** (D9: x86_64 10.13, arm64 11.0 stay; the 2011 iMac viewer
  must keep working). One universal binary.
- At runtime, ask the OS version with `NSProcessInfo.isOperatingSystemAtLeastVersion` (public,
  correct under macOS's version-compat shim for old SDKs; **[unverified]** both slices report
  right on 10.13 and 13.7.8: hardware check). Below 12.3: `PRESENT_AVAILABLE` is false on
  that machine and the Presenter button is disabled with the visible line *"Sharing this Mac's
  screen needs macOS 12.3 or newer (this Mac has macOS X.Y). You can still use it as a
  viewer."* (This means `PRESENT_AVAILABLE` stops being a `const` on macOS; the version check
  runs once at start.) The code that touches ScreenCaptureKit is never reached below 12.3.

### 9.2 The real packaging risk: loading the app on a Mac without ScreenCaptureKit

`ScreenCaptureKit.framework` does not exist on 10.13, 11.x or 12.0 to 12.2. A normal link adds a
hard `LC_LOAD_DYLIB` for it, and **the whole app then fails to launch on those Macs, including
as a viewer**. objc2 looks Objective-C classes up by name at runtime, but the crates also emit a
framework link directive; the exact link behaviour of `objc2-screen-capture-kit` is
**[unverified]**. Also: C functions newer than the 10.13 target (`CGPreflightScreenCaptureAccess`
is 10.15+ **[Apple]**) must be weakly bound or looked up at runtime.

Options, in order of preference, to be settled by a **first spike in M1 (before writing the
real source)**:
1. **Weak-link the framework** (linker flag `-weak_framework ScreenCaptureKit`, set from the new
   crate's `build.rs` for macOS; Apple's linker feature, from general knowledge **[unverified]**
   whether it overrides a crate's strong directive). Check mechanically in CI with
   `otool -l` that the load command is `LC_LOAD_WEAK_DYLIB` (a new `bundle.sh` assertion in M6).
2. **Resolve at runtime** (`dlopen` of the framework path when the version gate passes, then
   look up classes by name) so the binary carries no link to it.
3. **Helper executable** inside the `.app` (a second Mach-O built for 12.3+, started only when
   the gate passes, doing capture and encode and writing encoded H.264 to the main process
   over a pipe, keyframe requests back over stdin). The owner said "prefer runtime check over a
   separate build"; this is the fallback if 1 and 2 fail, and it costs a second FFmpeg link
   (binary size) and IPC. TCC attribution of a helper process to the app bundle
   (the "responsible code" idea, spelled out for Local Network in TN3179) is **[unverified]**
   for Screen Recording.

Proof needed: the same universal DMG launches **as a viewer** on the 2011 iMac (10.13 slice) and
on an arm64 Mac below 12.3 if one exists (otherwise the x86_64 10.13 test plus the `otool`
assertion is the evidence for arm64 11.x); and presents on the iMac 2017. Only Thomas can run
the 10.13 launch.

### 9.3 Ad-hoc signing and TCC

- D9 stays: ad-hoc (`codesign --force --deep --sign -`), no notarization.
- **Consequence for users:** macOS ties a Screen Recording or Accessibility grant to the app's
  code identity. Apple staff on the Developer Forums say identity tracking uses the signing
  identity (the designated requirement), that ad-hoc signed code has no stable one, that "TCC
  never behaves well with ad hoc signed code", and that a stable identity (even an Apple
  Development one) makes grants survive updates. So **after each update the user may have to
  re-grant Screen Recording and Accessibility (and Local Network on 15+)**, and stale entries
  may remain in the list: remove and re-add. TN3179 gives the same warning for Local Network.
  The exact trigger (per-build hash vs identity) is **[unverified]** from Apple; third-party
  reports say each ad-hoc build gets a new hash.
- The presenter window and the README must say it in one sentence, shown when the permission
  is missing: *"If MirrorWire was updated, switch the old MirrorWire entry off and on again or
  remove it with the minus button, then add it."*
- **Mitigation, decided as a trial (owner 2026-12-03, D27; D9 stays ad-hoc until measured):**
  sign CI builds with a **self-signed code-signing certificate** kept as a CI secret, so the
  designated requirement stays the same across builds. Whether TCC (Screen Recording,
  Accessibility, Local Network) then keeps the grant across an update is **[unverified]**
  (Apple staff say a stable signing identity helps and only mention Apple-issued ones). "A test
  is enough": M6 runs it and records the result in HANDOFF and decisions.md.
  The trial changes nothing for Gatekeeper: the DMG stays un-notarized (D9), users still
  open it via right-click > Open.

#### 9.3.1 What Thomas must create (instructions only; nothing here is a secret)

**Never paste the private key, the `.p12` or its password in chat, an issue, a commit or a log.**
Do it on a machine you trust; the agent never asks for these values.

1. Make the certificate (any Linux or macOS shell with OpenSSL 3; the file names are examples).
   Code signing needs the `codeSigning` extended key usage:
   ```sh
   cat > mw-sign.cnf <<'CNF'
   [req]
   distinguished_name = dn
   x509_extensions = ext
   prompt = no
   [dn]
   CN = MirrorWire Signing
   [ext]
   basicConstraints = critical,CA:false
   keyUsage = critical,digitalSignature
   extendedKeyUsage = critical,codeSigning
   CNF
   openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -config mw-sign.cnf \
     -keyout mw-sign.key -out mw-sign.crt
   ```
   (Ten years so the identity does not change for a long time. If it ever has to be replaced,
   every user re-grants once, like today.)
2. Package it as `.p12`. macOS `security import` has refused OpenSSL 3's default PKCS#12
   encryption in the past **[unverified, from third-party reports]**; use the legacy algorithms:
   ```sh
   openssl pkcs12 -export -inkey mw-sign.key -in mw-sign.crt -name "MirrorWire Signing" \
     -keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -macalg sha1 -out mw-sign.p12
   ```
   Choose an export password when asked (a long random one from your password manager).
3. Create three GitHub **repository secrets** (Settings > Secrets and variables > Actions), with
   the GitHub web page or `gh secret set NAME < file` so values never appear on a command line:
   - `MACOS_SIGN_P12_BASE64`: the output of `base64 -w0 mw-sign.p12` (on macOS `base64 -i mw-sign.p12`);
   - `MACOS_SIGN_P12_PASSWORD`: the export password;
   - `MACOS_SIGN_KEYCHAIN_PASSWORD`: any new random string (protects the temporary CI keychain).
   (AGENTS.md section 5: adding a CI secret is the owner's act; the agent only reads these names in the workflow.)
4. Keep `mw-sign.key` and `mw-sign.p12` in your password manager or encrypted backup, then
   delete the loose copies. **Do not commit them.** Do not add them to the repo even encrypted
   (rule 1.6). `mw-sign.crt` (public) may be kept anywhere.
5. Tell the agent only "the three secrets exist". It never needs the values.

#### 9.3.2 CI procedure (for M6; macOS job, secrets from the step `env`, never echoed)

```sh
KC="$RUNNER_TEMP/mw-sign.keychain-db"
security create-keychain -p "$MACOS_SIGN_KEYCHAIN_PASSWORD" "$KC"
security set-keychain-settings -lut 21600 "$KC"                # no auto-lock during the job
security unlock-keychain -p "$MACOS_SIGN_KEYCHAIN_PASSWORD" "$KC"
echo "$MACOS_SIGN_P12_BASE64" | base64 --decode > "$RUNNER_TEMP/mw-sign.p12"
security import "$RUNNER_TEMP/mw-sign.p12" -k "$KC" -P "$MACOS_SIGN_P12_PASSWORD" -T /usr/bin/codesign
rm -f "$RUNNER_TEMP/mw-sign.p12"
security set-key-partition-list -S apple-tool:,apple: -s -k "$MACOS_SIGN_KEYCHAIN_PASSWORD" "$KC"   # let codesign use the key without a prompt
security list-keychains -d user -s "$KC" $(security list-keychains -d user | tr -d '"')
HASH=$(security find-identity -p codesigning "$KC" | awk '/MirrorWire Signing/ {print $2; exit}')
codesign --force --deep --sign "$HASH" --keychain "$KC" MirrorWire.app   # replaces `--sign -`
```
Notes **[all unverified until the M6 run; sources: `security(1)`/`codesign(1)` man pages and
Apple's code-signing documentation]**: a self-signed certificate is not "trusted", so
`find-identity -v` may list zero valid identities while `-p codesigning` without `-v` lists it;
signing by the SHA-1 hash from the plain list is the intended workaround. If codesign still
refuses, `security add-trusted-cert -p codeSign -k "$KC" mw-sign.crt` is the next thing to try
(it can ask for authorisation on a normal Mac but is not expected to on an ephemeral runner;
record what happened). Always `security delete-keychain "$KC"` in a final `if: always()` step.
Hardened runtime stays off (no `-o runtime`).

**How to verify the designated requirement is stable across two builds (the actual trial):**
1. Build and sign twice from different commits (or the same commit twice).
2. For each `.app`: `codesign -d -r- MirrorWire.app` prints the designated requirement.
   Expected for a self-signed leaf: `identifier "io.github.windwerfer.MirrorWire" and certificate
   leaf = H"<sha1 of the leaf certificate>"`; the **hash must be identical in both builds**.
   Ad-hoc builds, in contrast, print a `cdhash H"..."` requirement that differs per build.
3. `codesign --verify --deep --strict MirrorWire.app` passes; `codesign -dv --verbose=4`
   shows the same `Authority=MirrorWire Signing` and `TeamIdentifier=not set`.
4. CI asserts steps 2 and 3 (a diff of the two requirement strings) and fails if they differ.
5. **The part CI cannot answer, done by Thomas on the iMac 2017 (hardware step 2):** install
   build A, grant Screen Recording (and Accessibility), quit; install build B over it (same
   path), start the presenter and note whether capture works **without** a new prompt. Then
   say "kept" or "reset" in HANDOFF. Repeat once with Local Network only on a macOS 15 Mac,
   if one is ever available. If "reset": the trial failed, D9 stays ad-hoc, the secrets can be deleted.
6. The result decides: kept = D9 changes to the self-signed identity (an owner confirmation
   and a D9 text update in the same commit); reset = trial closed, note in decisions.md.
- The README sentence about re-granting after updates (above) stays until the trial succeeds.
- Hardened runtime and entitlements: none today (`codesign` without `-o runtime`), none needed
  for a non-sandboxed ad-hoc app on the known paths **[unverified]**. If notarization ever
  arrives, hardened runtime would need review of entitlements for capture and Accessibility;
  out of scope. **Do not enable the App Sandbox.**
- Info.plist additions in M6: `NSScreenCaptureUsageDescription` (see §3.3). There is **no
  usage-description key for Accessibility** that I could confirm; the system prompt text is the
  system's (**[unverified]**). `LSMinimumSystemVersion` stays `@MIN_MACOS@` (10.13).
- Each ad-hoc build needs a **unique main-executable UUID** for Local Network privacy
  (TN3179): the linker emits one by default; CI should assert `otool -l` shows `LC_UUID`
  and that the two slices differ (cheap check in M6).

## 10. CI and testing

### 10.1 What GitHub macOS runners can do (`macos-15` arm64, `macos-15-intel` x86_64, as in `build.yml`)

- **Can:** build both slices with the real deployment targets; `cargo clippy --target`;
  unit tests of pure logic; `otool` assertions (weak link, UUID, min OS); `lipo`; launch
  `mirrorwire --version` and the universal `arch -x86_64` run (already done); try the
  VideoToolbox encode of the generated test pattern through the existing encoder tests
  (hardware encode inside a CI VM is **[unverified]**; mark that test advisory or allow
  `allow_sw`).
- **Cannot (honest):** grant TCC permissions. There is no supported way to pre-grant Screen
  Recording or Accessibility on a hosted runner (no user at the screen, and we do not script
  TCC databases or touch SIP). So **no real capture smoke test and no input smoke test in CI**.
  A call to `SCShareableContent` on a runner can at best exercise the *denied* error mapping;
  its actual behaviour there (hang, error, empty list) is **[unverified]**, so it would be an
  advisory, time-limited step, never a gate.
- **From this Linux box:** the new crate's neutral module and the unit tests run here;
  `cargo check`/`clippy --target aarch64-apple-darwin` for the macOS code may work without an
  SDK because the `objc2` crates have no C build steps **[unverified]**; the M1 session must try
  it first and, if it works, add it to `cargo xtask ci` as a Linux-side type check. Linking and
  running need a Mac.

### 10.2 Tests that need no Mac (to write in M1 to M5)

Coordinate mapping (0..65535 to points, negative display origins, scale, clamping, display
gone); permission state to message mapping; version gate parsing; Mirror/Extend setting
override on macOS; the keycode table (just constants); state machine of "Preflight/Request/
Granted/Denied/RestartNeeded"; copy routine with a synthetic plane (stride > width, odd sizes,
length mismatch rejected); hostile `RemoteInput` (NaN-free, out-of-range already clamped by
proto). All platform-neutral, no sleeps (AGENTS.md style).

### 10.3 Hardware test steps on Thomas's iMac 2017 (Ventura 13.7.8), for a later session

Each is a checklist the session hands to Thomas; results go into HANDOFF with numbers.
Always run the `.app` from Finder (Terminal is exempt from Local Network privacy and may change
TCC attribution, §7).
1. **Launch + gate:** the new DMG opens; version shown; Presenter enabled (13.7.8 >= 12.3). On
   the 2011 iMac (10.13) the *same* DMG still launches as a viewer and shows the disabled
   Presenter message.
2. **Screen Recording:** fresh state: press Presenter, see the system alert and the in-app
   message; grant; quit and reopen; capture works. Then deny/remove and check the message and
   the "Details" error text. Then update the app (second build; ad-hoc until M6, self-signed
   in the M6 trial) and note whether the grant survived.
3. **Capture:** with an existing viewer (T480s Fedora, Android tablet, or the Mac viewer on
   another machine), 60 fps and 30 fps; the 5K display (if 5K) is scaled to the encode size;
   record `capture_to_encoded`, `capture_to_decoded` (loopback-style stats), CPU use, dropped
   frames; a still screen then movement; display sleep/wake; resolution change.
4. **Encoder:** which encoder opened (the presenter window line); hardware or software;
   IDR on demand (cause a viewer keyframe request, confirm an IDR with SPS/PPS in the stream and
   the viewer recovers); live bitrate change under adaptive bitrate; `allow_sw` fallback if
   hardware does not open; FilmCraft fallback.
5. **Colours:** test-pattern and a known image on the iMac; compare viewer output with the
   source (the 2026-11-29 method); sRGB vs Display P3; BT.601 labels.
6. **Cursor:** with `showsCursor = false`, the viewer shows the cursor as coordinates;
   updates/s reading; shape changes; cursor on a second display if present; polling cost.
7. **Local network / firewall:** macOS 14 or older has no permission; if a macOS 15+ Mac is
   available, repeat the connect test there (Thomas's iMac is 13.7.8, so the 15+ behaviour in
   this plan stays **unverified until such a Mac is used**: the 2011 iMac viewer runs 15 via
   OCLP but is not a presenter). Test with the macOS firewall on and off.
8. **Accessibility + input (M2; M3 repeats it for the protocol 15 inputs):** pen on in a viewer: the permission message and System Settings
   flow; pointer move, click, drag (map accuracy at the four corners and the centre); the four
   remote keys in Keynote/PowerPoint; retina vs scaled resolution; menu bar/Dock region;
   second display if Thomas has one (origin and negative coordinates).
9. **Pressure spike (M5, after M2 and M3):** Krita (free) tablet tester, §5.4.
10. **Protocol 15 (M3):** from the desktop viewer and the Android APK: scroll in a browser, right-click context menu, a few arbitrary keys (letters, Enter, Backspace, arrows, a shortcut with a modifier); the same on the T480s Linux presenter. Both viewers and both presenters on the same release.
11. **Window capture (M4):** the picker lists displays and windows; capture one window; move, resize, minimise and close it; a window on a second display; the stream ends with a visible message when the window is gone.
12. **Signing trial (M6):** see §9.3.2 step 5 (build A, grant, build B over it: kept or reset).
13. **Extend:** confirm the setting is disabled with the message and `--mode extend` starts in
    Mirror.

## 11. Phases (re-planned 2026-12-03 after the owner's answers)

> **Amended by D28 (2026-12-04):** protocol 15 is done for **Linux + Windows first** (shared milestone P15 in [windows-presenter-plan.md](windows-presenter-plan.md)). The macOS presenter ignores the new variants until its own later milestone adds the `CGEvent` mapping (items (e) and the keycode map below); the proto, Linux and viewer parts of M3 are then already done.

Each milestone is a **separate fresh session**; each ends green on the gates (`cargo xtask ci`:
fmt, layer check, clippy `-D warnings`, tests, loopback; `cargo deny`; `cargo audit`) and with
the hardware checklist handed to Thomas. Effort is rough (one session about 3 to 5 hours of
agent work); hardware rounds with Thomas are extra. **No release, tag or version bump in any
milestone** unless the owner says so. M3 changes the protocol; **say so loudly in its commit
messages, `protocol.md`, `CHANGELOG.md` and HANDOFF.**

| M | Goal | Main files (likely) | Needs Thomas | Protocol |
|---|---|---|---|---|
| **M1** (about 2 sessions, 900 to 1300 LOC) | **Weak-link / packaging spike first** (§9.2: weak link or runtime load of ScreenCaptureKit so the universal DMG still launches on 10.13/11; `cargo check --target` from Linux, `otool` assertions). Then **SCK display capture + `h264_videotoolbox` encode to an existing viewer**, Mirror only: new crate `mirrorwire-macos` (`sys.rs` sites 1 and 2, neutral module), `FrameSource` impl, `PRESENT_AVAILABLE` runtime gate, Screen Recording flow and messages (§3.3), Mirror forced (§6), and the **`Encoder::new` Auto -> x264 fallback fix on macOS** (§4.4: the static LGPL FFmpeg has no x264, so the real order is VideoToolbox, VT with `allow_sw`, FilmCraft; error message in the GUI). FilmCraft enabled in the DMG build if needed, README + docs, D15 report with the exact `unsafe` list. | new `crates/mirrorwire-macos/`; `media/src/source/mod.rs`; `media/src/encode/mod.rs`; `app/src/gui/mod.rs` and `presenter/`; `Cargo.toml` of media/app; `xtask` layer check; `packaging/macos/Info.plist.in`; `.github/workflows/build.yml` (build flags only) | Hardware steps 1 to 5 and 7; numbers for the §4.4 gate | **No (14)** |
| **M2** (about 1 session, 350 to 500 LOC) | **Input with what protocol 14 carries:** pointer move, left button, drag, the four remote keys via `CGEvent`; coordinate mapping (§5.3) as a pure function with tests; Accessibility flow and message (§5.2), asked only when pen/keys is first used; `FrameSource::remote_input` returns the channel. | `mirrorwire-macos` (`input.rs`, neutral mapping), `app/src/presenter/`, GUI strings | Hardware step 8 | **No (14)** |
| **M3** (**own milestone, own session, about 2 to 3 sessions**, 900 to 1500 LOC across five crates) | **Protocol 15: scroll, right/middle button, arbitrary keys, on Linux and macOS.** (a) `mirrorwire-proto`: new `RemoteInput`/control variants (scroll with axis and step or pixel delta, button enum, key with a defined identity and modifiers), bounds and rate limits (rule 1.9), `PROTOCOL_VERSION` 14 -> 15, unit tests (fail-before) in proto and net; (b) **Linux presenter:** portal `NotifyPointerAxis` / `NotifyPointerAxisDiscrete`, `NotifyPointerButton` (BTN_RIGHT/BTN_MIDDLE), `NotifyKeyboardKeysym` for arbitrary keys (RemoteDesktop portal, no uinput, D1; no new permission); `remote.rs` and the combined-session route; the closed-enum safety of the 2026-11-18 entry is replaced by a **bounded** key model, so a paired viewer can now type (state this in `protocol.md` and the security notes: pairing already means trust, rate limit, length limit); (c) **desktop viewer:** capture scroll, secondary/middle buttons, key events in pen/remote mode; (d) **Android viewer:** touch gestures for scroll and right-click (two-finger, long press) and a soft keyboard or key row; (e) **macOS presenter:** the same inputs via `CGEvent` (`scrollWheel`, `rightMouse*`/`otherMouse*`, `keyDown`/`keyUp`, keycode map); (f) `protocol.md`, README, `CHANGELOG.md` (breaking: presenter, desktop viewer and APK update together, D6), docs/agents; the old 14 path is deleted, no compatibility. Split into several commits (proto + tests, Linux presenter, viewers, macOS). | `crates/proto`, `crates/net` (tests), `media/src/source/remote.rs` and `portal.rs`, `app/src/viewer*`, `app/src/gui/video.rs`, the Android crate (`session.rs`, `app.rs`), `mirrorwire-macos/input.rs`, `docs/agents/protocol.md`, `CHANGELOG.md` | Linux part: the T480s (portal axis/buttons/keys); hardware step 10 on both presenters and both viewers | **YES: 14 -> 15** |
| **M4** (about 1.5 sessions, 450 to 700 LOC) | **Window capture + picker** (owner decision: in v1): `SCShareableContent` enumeration, `SCContentFilter(desktopIndependentWindow:)`, a **window/display picker in the presenter UI** (list with names, refresh, the chosen target saved in settings, a visible message when the window is gone or covered/minimised), stream reconfiguration on resize, D15 addendum (§8.1). Pure parts (picker model, state machine, size handling) in the neutral module, tested on Linux. | `mirrorwire-macos` (`capture.rs`, neutral picker model), `app/src/gui/` presenter UI, `settings` | Hardware step 11 | **No (15)** |
| **M5** (about 1.5 sessions, 300 to 450 LOC; plus a half-session spike) | **Krita pressure spike** (§5.4, time-boxed, after M2 and M3, Thomas installs Krita) with a documented yes/no; then **cursor metadata** (§3.2.4: position polling, `NSCursor` image, `CursorEvent`) and the Embedded fallback. If pressure works: wire it behind a D26-style opt-in; if not: record it in decisions and stay pointer-only. | `mirrorwire-macos`, `app` presenter cursor wiring, GUI pen-pressure text | Hardware steps 6 and 9; Krita installed | **No (15)** (`pressure` already exists, protocol 11) |
| **M6** (about 1 to 2 sessions, 250 to 450 LOC of script/CI/docs) | **Packaging, CI, signing trial, docs:** `bundle.sh` assertions (weak load command, `LC_UUID`, min versions), Info.plist keys and texts, a macOS CI job (build + neutral tests), the **signing trial** (§9.3: keychain import of the base64 `.p12` secret, `codesign` by identity hash, a CI assertion that the designated requirement is the same in two builds), README macOS presenter section (permissions, re-grant note until the trial succeeds, mirror-only, window capture), `testing.md`/`architecture.md`/`roadmap.md`. **No release, tag or version bump.** Needs the three secrets from §9.3.1; **without them the trial step is skipped (job stays ad-hoc and green).** | `packaging/macos/*`, `.github/workflows/ci.yml` + `build.yml`, docs | **The three CI secrets (instructions §9.3.1, only Thomas can create them)**; end-to-end on the iMac 2017 incl. hardware step 12 (grant kept or reset); the 10.13 launch on the 2011 iMac | **No (15)** |
| **M7** (optional, about 2 sessions, 400 to 600 LOC, **only if the M1 numbers fail the §4.4 gate**) | Direct `VTCompressionSession` with 420v zero-copy from SCK; its own D15 report (site 6). | `mirrorwire-macos/src/vt.rs`, `media/encode` backend enum | Hardware latency comparison A vs B | **No (15)** |

Dependencies: M1 before everything; M2 after M1; **M3 after M2** (it extends the same input
path, and its Linux/viewer parts do not need a Mac, so those commits can be done first if the
iMac is not available); M4 after M1 (independent of M2/M3); M5 after M2 (pressure) and M1
(cursor); M6 after M1 to M5 (signing step may be built earlier since it only needs the
secrets); M7 anytime after M1 numbers. Rough total: **9 to 12 sessions** plus hardware rounds
(the earlier estimate of 6 to 8 grew by the protocol 15 milestone and window capture).

**Protocol: 14 until M3, then 15.** Everything in M3 is breaking by design (D6): presenter,
desktop viewer and Android APK must be rebuilt and installed together; an older peer gets the
existing "update both devices" rejection.

## 12. D27 (DECIDED 2026-12-03)

The draft became **D27** in [decisions.md](decisions.md) (table row plus decision-log entry
dated 2026-12-03); that text is the authority, this plan is not. D27 amends D1 (and AGENTS.md
section 1.1) for macOS and records the D9 signing trial as **pending, ad-hoc unchanged**.
Summary of what it fixes: minimum 12.3, no older capture path; mirror only; display and window
capture with a picker; Screen Recording and (on first pen/key use) Accessibility as user-granted
OS permissions; protocol 15 for scroll, right/middle button and arbitrary keys on Linux and
macOS; `h264_videotoolbox` first; Krita pressure spike; self-signed certificate trial.

## 13. Owner questions: all answered (2026-12-03)

| Q | Answer (Thomas) | Where it landed |
|---|---|---|
| Q1 D1 / AGENTS.md 1.1 wording | **(a):** Screen Recording and Accessibility are user-granted OS permissions, not elevated privileges; Accessibility only when pen/keys is first used. | D1 amendment, AGENTS.md 1.1, D27; §3.3, §5.2 |
| Q3 Scroll, right-click, arbitrary keys | **(b), now:** protocol 15 on **both** Linux and macOS (D6: no compatibility needed); its own milestone with its own session and tests. | M3 (§11), §5.1, D27 |
| Q4 Pressure spike | **(a):** Krita test after M2; M3 spike stays but is ordered after M2 (now M5, after protocol 15). | M5, §5.4 |
| Q5 Window capture in v1 | **(b):** yes, `SCContentFilter` for a window plus a window/display picker in the presenter UI. | M4, §3.2, §8.1 |
| Q7 Stable signing | **Try it:** a self-signed certificate as a CI secret for a stable TCC identity; a test is enough. | §9.3 (procedure), M6, D9 trial note |

**Open item for Thomas (the only one):** create the self-signed code-signing certificate and
the three GitHub secrets following **§9.3.1** (instructions only; never paste a key, `.p12` or
password anywhere; the agent never asks for them). Needed before M6's signing step; M1 to M5 do
not wait for it.

Decided inside the plan (unchanged, change if you disagree): new crate `mirrorwire-macos`
instead of a module in `mirrorwire-media`; weak link first, helper executable only as a
fallback.
