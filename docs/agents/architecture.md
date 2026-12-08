# Architecture

## 1. Crates and layering

A Cargo workspace: the product crates below, the `miracast-*` spike crates and `xtask`. Lower layers never depend on higher ones.

| Layer | Crate | Job | May depend on |
|---|---|---|---|
| L0 | `mirrorwire-proto` | Wire format: datagram fragment header, fragmentation and reassembly, control messages (JSON over a length-prefixed stream), clock-offset estimation, latency statistics, protocol constants (`PROTOCOL_VERSION`, `ALPN`, `MDNS_SERVICE`, `DEFAULT_PORT`). **No I/O, no async, no FFmpeg.** | `bytes`, `serde`, `serde_json`, `anyhow`, `reed-solomon-simd` (FEC) only |
| L0 | `mirrorwire-film` | The only crate that calls FilmCraft's decoders (`craft-video`, pinned here): `FilmDecoder` → tight I420 `Planes`, one worker thread, panics caught. Upgrades and measurements: [filmcraft.md](filmcraft.md). | `anyhow`, `craft-video` only |
| L0 | `mirrorwire-checklist` | Dev tool: the owner's hardware test checklist (`docs/agents/hardware-tests.md`, built in) as an egui panel, filtered to this OS, results in `hardware-tests.json`. Shown only with Settings › Debug on. No network, no effect on mirroring. | `egui`, `serde`, `serde_json`, `tracing` only |
| L1 | `mirrorwire-media` | Frame sources (test pattern, portal + PipeWire), H.264 encoder (`Encoder` enum: FFmpeg VAAPI / VideoToolbox / x264 behind cargo feature `ffmpeg`, or pure-Rust FilmCraft behind `filmcraft`), H.264 decoders behind the `VideoDecoder` trait (FFmpeg hardware/software in `decode.rs`, FilmCraft's pure-Rust decoder from `mirrorwire-film` in `film_decode.rs`, the default software decoder except on macOS), YUV→RGBA conversion, the capture→encode loop and the `VideoSink` trait. | `mirrorwire-proto`, `mirrorwire-film` |
| L1 | `mirrorwire-net` | Identity (self-signed cert), pinned TLS verifiers, QUIC presenter/viewer sessions, pairing (`paired_viewers.json`, pairing code, `mirrorwire://` URI, QR), mDNS announce/browse, persisted presenter and viewer settings (`settings.json`), Linux firewall detection and a best-effort firewalld D-Bus open-port request. | `mirrorwire-proto` |
| L2 | `mirrorwire-macos` | macOS presenter (D27): ScreenCaptureKit display capture as a `FrameSource` (`ScreenSource`), the runtime gate (macOS 12.3), Screen Recording state and messages, picture size choice, Mirror-only rule, and (M2) pen/key input. Platform-neutral logic (`gate`, `access`, `size`, `mode`, `wait`, `coords`, `input_map`, `trust`) is safe and unit-tested on Linux; `sys.rs` is the **only** module with `unsafe` (D15); `screen.rs` is the safe `ScreenSource`; non-macOS builds get a stub with the same API. Depended on by `mirrorwire-app` on macOS only (its media dependency forces the `filmcraft` feature, the last encoder fallback). | `mirrorwire-proto`, `mirrorwire-media` |
| L2 | `mirrorwire-windows` | Windows presenter (D28): Windows.Graphics.Capture monitor capture as a `FrameSource` (`ScreenSource`), the runtime gate (build 19041, `RtlGetVersion` + API checks), monitor model/identity, DPI and coordinate maths, texture-copy arithmetic, start plan with the `CaptureBackend` seam (WGC only), Mirror-only rule. Platform-neutral logic (`gate`, `mode`, `monitor`, `window`, `target`, `coords`, `handoff`, `plan`, `input_map`, `key_map`) is safe and unit-tested on Linux; `src/sys/` is the **only** module tree with `unsafe` (D15); `capture/` (backend trait + `wgc`) and `screen.rs` are safe; non-Windows builds get a stub. Depended on by `mirrorwire-app` on Windows only. | `mirrorwire-proto`, `mirrorwire-media` |
| L2 | `mirrorwire-app` | The `mirrorwire` binary: CLI (`present`, `view`, `view --headless`, `discover`), presenter and viewer glue, the egui GUI (start screen, presenter status, viewer list, video, stats overlay), and on Linux the opt-in pen pressure (`pen/`: system check and fix text, the virtual uinput pen via the `evdev` crate, the router between it and the portal, on its own `remote-input` thread so no input call runs on the network runtime; D26). | all of the above |
| L2 | `mirrorwire-android` | The Android viewer: `libmirrorwire_android.so` loaded by the APK. egui (glow) via `android-activity` NativeActivity, MediaCodec decode (`ndk` crate, `AImageReader` → CPU BT.601 limited range → texture), the viewer receive loop. No FFmpeg. On non-Android targets only its pure helpers (`h264`, `yuv`) compile, so host `cargo test` covers them. | `mirrorwire-proto`, `mirrorwire-net`, `mirrorwire-film`, `mirrorwire-checklist` |

```
mirrorwire-proto  <-  mirrorwire-media
                  <-  mirrorwire-net
                         ^       ^
                         mirrorwire-app   mirrorwire-android (proto + net + film)
```

Rules:

- **`mirrorwire-media` and `mirrorwire-net` never depend on each other.** The presenter pushes
  encoded frames into a `VideoSink`; QUIC is one sink. A Miracast/RTSP sink or a file sink can be
  added beside it without touching the encoder.
- **Miracast (spike, cargo feature `miracast` of `mirrorwire-app`)** enters the viewer as a
  second producer of `ViewerHandle` (`mirrorwire-app/src/miracast.rs`): the standalone
  `miracast-*` crates do Wi-Fi Direct, RTSP and RTP/TS; the app's `VideoDecoder` decodes, sized
  from the stream's SPS; the GUI's video view is unchanged. No `mirrorwire-*` crate depends on
  the `miracast-*` crates; only the app, and only with the feature. See [miracast.md](miracast.md).
- **Only `mirrorwire-app` and `mirrorwire-android` know about egui/eframe** (exception: the
  dev-tool crate `mirrorwire-checklist`, which is only an egui panel) (and only the app
  about clap and tracing-subscriber). Library crates
  log through `tracing` and return `anyhow::Result`.
- **`unsafe` is avoided (D15).** Today it exists as FFI in `mirrorwire-media` (`encode.rs`,
  `decode.rs`, `hw.rs`, one site in `source/portal.rs`), in `mirrorwire-app` (`yuv_glow.rs` GL
  calls only; the crate is `#![deny(unsafe_code)]` with one `allow` on that module; the
  `isatty` call in `applog.rs` became `std::io::IsTerminal`, 2026-11-17). All of it lacks `// SAFETY:` comments (see roadmap 0b).
  `mirrorwire-net` is `#![forbid(unsafe_code)]` (local log time comes from the pure-Rust
  `tz-rs`, not `localtime_r`). The goal is to remove the sites outside media where a safe API
  exists and to keep proto `unsafe`-free. Any new `unsafe` needs a note to the owner.
- New platform code (Android JNI, a pure-Rust encoder) goes behind the same traits
  (`FrameSource`, `VideoSink`, the encoder backend enum), not as special cases in `mirrorwire-app`.

## 2. Pipeline

```
Presenter                                                         Viewer
---------                                                         ------
xdg-desktop-portal ScreenCast  (one-time dialog, restore token)
  -> PipeWire stream (BGRx/BGRA/RGBx/RGBA), maxFramerate = --fps (30|60|max, default 60);
       the negotiated max is read back and caps the encoder's nominal fps
       cursor: portal cursor_mode METADATA (if AvailableCursorModes has it) + SPA_META_Cursor
         -> CursorSink -> transport cursor_loop -> pointer datagrams / image uni streams
            (bypasses the encoder; see protocol.md §3a); else EMBEDDED
       a changed cursor mode / fps cap reopens the source (Controls::request_source_restart,
         CaptureExit::RestartSource keeps the encoder; portal restore token = no dialog)
       DMA-BUF with modifiers offered first (VAAPI encoders), shared memory second
  -> FrameSource::poll_frame -> RawFrame (pixels in `data`, or a DMA-BUF fd in `dmabuf`)
  -> Encoder (FFmpeg): h264_vaapi | h264_videotoolbox | libx264
       capture paths (shown as "Capture path" in the presenter):
         dmabuf-zero-copy          DRM-PRIME -> av_hwframe_map -> VAAPI surface -> scale_vaapi -> NV12
         shm+upload (vaapi-vpp)    memcpy -> hwupload -> scale_vaapi -> NV12
         shm+upload (cpu convert)  swscale BGRx->NV12 on the CPU -> upload
         shm (cpu)                 x264 / VideoToolbox, CPU conversion
       a quiet source (KWin sends frames on damage only) gets the last frame
       re-encoded every 100 ms (REPEAT_AFTER), counted apart from real frames
       low latency: no B-frames, no lookahead, IDR on request,
       optional intra refresh, CBR-ish rate control
  -> VideoSink (QUIC)                                          QUIC endpoint (pinned cert)
       fragment frame into <= max_datagram_size pieces           reassemble fragments by frame_id,
       48-byte header each, unreliable datagrams  ---------->    detect loss, request keyframe
       (FEC: Reed-Solomon parity per block,                      (FEC: rebuild a block from any
        overhead from LinkReport)                                 k of n packets, report loss)
       control stream: Hello/StreamInfo/Ping/Pong/   <------>    over control stream
       RequestKeyframe/LinkReport/Rejected/Bye                             -> VideoDecoder (FFmpeg VideoToolbox/VAAPI
                                                                    by default, else FilmCraft or
                                                                    FFmpeg software, see D-log)
                                                                -> RgbaConverter (swscale, CPU)
                                                                -> egui texture, drawn by
                                                                   wgpu (Metal/Vulkan/GL) or glow (OpenGL)
```

DMA-BUF fallback: if the encoder is not VAAPI, FFmpeg lacks libdrm, or the VAAPI import
fails, the pipeline drops that frame and calls `FrameSource::disable_dmabuf`; the portal
source renegotiates shared memory with the compositor. `--no-dmabuf` or
`MIRRORWIRE_NO_DMABUF=1` skips DMA-BUF entirely. The release FFmpeg builds need
`--enable-libdrm` for the zero-copy path.

Encoder selection (`--encoder auto|vaapi|x264|videotoolbox|filmcraft`): `auto` tries VAAPI on
Linux, then x264. On macOS `auto` is VideoToolbox (hardware, then Apple's software encoder via
`allow_sw=1`), then FilmCraft when built in, **never x264**: the static LGPL FFmpeg of the macOS
release cannot contain libx264 (`encode::backend_order`, unit-tested). The chosen encoder is reported in `StreamInfo` and shown
in both GUIs. The presenter GUI's Quality panel has an Encoder selector; Apply re-opens the
encoder live, and if the new one can't open, the old one keeps running (logged).

`filmcraft` is FilmCraft's pure-Rust H.264 encoder (`craft-video` from craft-libs, feature
`h264-encode`, MIT/Apache, D23; reported as `filmcraft-h264enc`), compiled only with cargo feature
`filmcraft` (`mirrorwire-media/src/filmcraft.rs`). It takes the same swscale I420 picture as
x264, so the two software encoders compare like for like. Encoder name and per-frame encode
time (last and 1 s mean) are in the presenter's per-second log line and status panel.

Planned encoder option (see [roadmap.md](roadmap.md)): an optional "use the system FFmpeg" mode (Flatpak: the `org.freedesktop.Platform.ffmpeg-full`
extension) so bundled builds can drop x264.

Renderer selection (`--renderer gl|wgpu|auto`, env `MIRRORWIRE_RENDERER`): `auto` is glow
(OpenGL) on macOS x86_64 and wgpu elsewhere, retrying with glow if wgpu fails to start.

## 3. Threads (today)

- Presenter: a capture+encode thread (`run_capture_encode`), a tokio runtime for QUIC,
  mDNS in its own daemon thread (`mdns-sd`), the GUI thread polling `PresenterHandle::poll()`.
- Viewer: tokio runtime receiving datagrams and the control stream, a decode thread, the GUI
  thread taking the newest RGBA frame from a bounded channel (old frames are dropped, never
  queued: latency beats smoothness).

Bounded channels everywhere on the media path. A queue that can grow is a latency bug.

## 4. Files on disk

Config dir: `~/.config/mirrorwire` (Flatpak: `~/.var/app/io.github.windwerfer.MirrorWire/config/mirrorwire`,
macOS: `~/Library/Application Support/mirrorwire`), overridable with `--config-dir`.

| File | Written by | Contents |
|---|---|---|
| `identity.cert.der`, `identity.key.der` | both | per-install self-signed cert and key (key file mode 0600) |
| `paired_viewers.json` | presenter | fingerprints and names of viewers that showed the pairing code |
| `portal_restore_token` | presenter (Linux) | ScreenCast restore token, so the share dialog appears once |
| `portal_restore_token_input`, `portal_restore_token_extend_input`, `remote-desktop.token` | presenter (Linux) | RemoteDesktop restore tokens (screen + pen/keys permission). The start screen's pencil is green while one exists; "Forget the pen and keys permission" deletes them |
| `settings.json` | presenter, viewer | Saved UDP port from the start-screen field (overridden by `--port` or `MIRRORWIRE_PORT` for one run), the presenter's capture and pen-pressure choices, and the viewer's menu choices: `show_stats` (on unless `"off"`), `min_bitrate_kbps`, `powerpoint` (default on for Android, off for the desktop), and desktop only `pixel_exact` and `fullscreen` (off unless `"on"`). Pen and the no-video modes are never saved. The Android viewer keeps its own file in the app data dir. |

Deleting the directory resets identity and pairings; viewers then see a new fingerprint.

One presenter session runs at a time per process (`SESSION_SLOT` in `presenter/mod.rs`). Stop
only raises a flag and the GUI drops the handle at once, so the old `present` thread is still
closing its portal session, PipeWire stream and QUIC endpoint when the user presses Presenter
again. The new thread waits for the slot (window note after 0.5 s; Stop works meanwhile) and
`wait_for_port` waits for the old UDP socket to be released before binding (t348u).

The presenter UDP port defaults to 47800. A changed port is what mDNS advertises and
what the QR/`mirrorwire://` URI contains, so the viewer does not need a matching
setting. On Linux the presenter probes firewalld over the system bus when it can
(and ufw's readable config otherwise), using only calls polkit allows without
authentication (D14): `getDefaultZone`/`getActiveZones` (`…FirewallD1.info`), and
`queryPort`/`queryService` (`…config.info`, `auth_admin_keep` in firewalld's default
server policy) only after a non-interactive polkit `CheckAuthorization` says yes (in
the Flatpak the bus proxy blocks polkit, so the state is "unknown"). A viewer connection
or attempt counts as "firewall OK". If the port is blocked or unknown, the GUI shows
the command with a Copy button and **Open port for me…** (D-Bus add-port, runtime +
permanent per zone, stops at the first cancelled or denied authorization: one click,
at most one dialog). The logic is `mirrorwire-net/src/firewall.rs` against a
`Firewalld` trait; the D-Bus code is `firewall/system.rs`. The app never runs as root.

## 5. Packaging

**macOS presenter (D27, M1).** `ScreenSource` (crate `mirrorwire-macos`) captures the main display
with `SCStream` + `SCContentFilter(display:excludingWindows:)`, asks ScreenCaptureKit to scale to
the encode size (default cap 2560x1440, same aspect rule as `EncoderConfig::resolved_size`), BGRA,
sRGB (retried without if refused), cursor not drawn (`showsCursor=false`; cursor "embedded" turns
it on, a separate cursor is M5). All ScreenCaptureKit objects live on one capture thread; the
SCK callback validates the buffer, copies the pixels out (bounded, checked) and `try_send`s on a
2-deep channel, newest frame wins. The encoder is the existing FFmpeg `h264_videotoolbox` path
fed by the existing BGRA to NV12 conversion. Mirror only: Extend is disabled with a message
(no public virtual-display API). The same universal binary runs as a viewer on macOS 10.13 /
11: ScreenCaptureKit is linked **weakly** (`-weak_framework`, `crates/mirrorwire-app/build.rs`),
checked in CI by `scripts/macos-link-check.sh`; the Presenter button is decided at run time
(`present_gate`). Plan and later milestones: [macos-presenter-plan.md](macos-presenter-plan.md).

**Windows presenter (D28, W1).** `ScreenSource` (crate `mirrorwire-windows`) captures one monitor
with Windows.Graphics.Capture: a capture thread owns the WinRT apartment, the D3D11 device, the
backend and the readback; `GraphicsCaptureItem` from `IGraphicsCaptureItemInterop::CreateForMonitor`,
`Direct3D11CaptureFramePool::CreateFreeThreaded` (2 buffers, BGRA), `FrameArrived` signals the
thread, the newest frame is copied `CopyResource` -> staging texture -> `Map` -> tight BGRA `Vec`
(row pitch arithmetic in `handoff.rs`, tested) and `try_send`s on a 2-deep channel. A content size
change recreates the frame pool; the item closing ends the source with a window message. **Backend
seam:** `plan::CaptureBackend` (only `Wgc`) and `capture::Backend` (`acquire`, `describe`);
monitors, identity, coordinates and the readback are backend-neutral, so a DXGI Desktop Duplication
backend (W8) adds a variant and an implementation without restructuring. Encoder: FFmpeg
`h264_nvenc`, `h264_amf`, `h264_qsv`, `h264_mf`, `libopenh264`, then FilmCraft (`backend_order`).
Mirror only; no cursor metadata yet (W5). **Input (W2, protocol 14 only):**
`ScreenSource::remote_input` returns the sender of the `mirrorwire-input` thread (`input.rs`),
fed by the presenter's `RemoteRoute` with `try_send` (a full channel drops input, so input cannot
stall video or network). `input_map.rs` (neutral, tested) turns a pointer phase into
`MOUSEEVENTF_MOVE|ABSOLUTE|VIRTUALDESK` events (left down/up flags on the same event, drag while
held, button released on `PenMode(false)` and when the source closes) and a key into press+release
(arrows with `KEYEVENTF_EXTENDEDKEY`); `coords` maps wire 0..65535 to the shared monitor's
physical pixels and then to 0..65535 over the virtual desktop (union of the monitor list, looked
up by monitor id every 500 ms, so a resolution change is followed and a missing monitor drops
input with a window message). The single `SendInput` call is `sys/input.rs`. Fewer events
accepted than sent (UIPI: an elevated foreground window) shows the orange "Hint: input may be
blocked by a window running as administrator" line (`input_problem`); no `uiAccess`, no
elevation. `crates/mirrorwire-app/windows/mirrorwire.manifest` (embedded by `build.rs` through
`embed-resource`) makes every code path Per-Monitor-V2 DPI aware. The same exe runs as a viewer on Windows 10
before 2004: the gate is decided at run time and `scripts/windows-import-check.py` asserts in CI
that the exe statically imports nothing newer than Windows 10 1507. Plan:
[windows-presenter-plan.md](windows-presenter-plan.md).

**Remote input, protocol 15 (shared, D29).** `Control::{Key, Scroll, Pointer{button}}` arrive on
the presenter's control reader (`transport/presenter.rs`), pass `InputGate` (`transport/input_gate.rs`:
usage validation, key/scroll rate limits, the held-key cap and the held set) and `InputForward`
(never waits; a release that does not fit becomes a pending `ReleaseAll`), and reach the app's
`RemoteRoute` as `RemoteInput::{Key, Scroll, Pointer, ReleaseAll, PenMode}`. When the control
loop ends with something held the net layer queues `ReleaseAll`. **Linux:** `media/source/remote/`
(`keymap.rs`: HID usage to evdev; `calls.rs`: `NotifyKeyboardKeycode`, `NotifyPointerAxisDiscrete`
via `NotchAccumulator`, `NotifyPointerButton`; `Held` per session releases exactly what it
pressed), the same code for the separate injector (`remote.rs`) and the combined capture session
(`portal.rs`); the opt-in uinput pen keeps only the left button (`pen::PenRouter`). **Desktop
viewer:** `gui/remote_input.rs` turns egui events into the messages while Pen is on (physical key
table, `ScrollSampler`, right/middle press/release, release on focus loss). macOS maps
the four slide keys from their HID usage and ignores and logs the rest until its own step.
Windows (W3) maps everything: `key_map.rs` HID usage -> scan code, `input_map.rs` held keys and
buttons, wheel notches; one `SendInput` site.

**Typed text, protocol 16 (D30).** `Control::Text` passes `InputGate::text` (validation through
`proto::input::TypedText`, 20 messages and 256 characters/s) and becomes `RemoteInput::Text` (inline,
still `Copy`). Linux: `media/src/keysym.rs` (pure) + `calls.rs` `NotifyKeyboardKeysym`; Windows:
`input_map::text_events` + `InputEvent::Unit` through the same `SendInput` site; macOS ignores it.
Android viewer: `gesture.rs` and `softkeys.rs` (pure, host-tested) decide, `remote_ui.rs` (egui,
Android only) reads events, draws the key row and sends.

**Windows presenter: monitor or window (W4).** What is shared is a `target::SavedTarget`
(monitor GDI name, or window class + title; saved as `capture_target` in `settings.json`,
opaque to `mirrorwire-app` and `-net`). `target::resolve` finds it again among the current
monitors and windows or falls back to the main monitor with a note; `plan::plan` turns that into
a `StartPlan` whose `target` is `Planned::Monitor|Window`, and `CaptureBackend::captures_windows`
is what a monitor-only DXGI backend (W8) would answer `false`. WGC opens the item with
`CreateForMonitor` or `CreateForWindow` (`sys/item.rs`), and a window's size changes go through
the existing `SizeTracker` (frame pool `Recreate`). The capture thread looks at a shared window
every 250 ms (`window::WindowWatch`: minimised shows a line, closed ends the capture); the input
thread maps the wire onto the window's current frame rectangle (re-read at most every 50 ms,
`input_map::pointer_in_rect`) and drops pointer input while it is minimised or gone. In the app,
`PresenterHandle::set_target` saves the choice and reopens the capture without a dialog; the
list is `gui/target_picker.rs` (neutral egui) plus `gui/share.rs` (Windows glue).

**macOS presenter input (M2, protocol 14 only).** `ScreenSource::remote_input` returns the
sender of the `mirrorwire-input` thread (`input.rs`), which the presenter's `RemoteRoute` feeds
with `try_send` (a full channel drops input, so input cannot stall video or the network). The
thread maps `RemoteInput` to `CGEvent`s posted at `kCGHIDEventTap`: `Move` is `mouseMoved`
(`leftMouseDragged` while a stroke is down, `input_map::PointerState`), `Down`/`Up` are
`leftMouseDown/Up`, a key is a tap of `kVK_RightArrow/LeftArrow/Space/Escape`. Protocol
coordinates map onto the captured display's `CGDisplayBounds` (global points, re-read on every
event, so a Retina scale, a negative-origin display or an unplugged display is handled;
`coords::map_to_display`, 0 is the first point and 65535 the last point of that display).
**Accessibility** (`trust::InputGate`): asked on the first Pen switch-on or key, never at
startup; the system prompt is shown once per run; while the permission is missing input is
dropped (not queued, a held button forgotten) and `CaptureStatus::input_problem` shows the
instruction in orange in the presenter window; a grant is noticed within 0.5 s, a revocation
within 1 s. The capture is never reopened for input on macOS (that is a Linux portal-session
matter). Pressure, scroll, right/middle button and arbitrary keys are M3 / M5.

`packaging/build-ffmpeg.sh` builds a minimal static FFmpeg used by every release build (with
x264 on Linux only). `packaging/macos/` makes the `.app` and a UDZO DMG (ad-hoc signed),
`packaging/flatpak/` the Flatpak (runtime `org.freedesktop.Platform//25.08`),
`packaging/appimage/` the AppImage (built on Ubuntu 24.04, needs glibc 2.39+). See
[testing.md](testing.md) §5 for CI.

## Android viewer (APK)

```
packaging/android/MainActivity.java   extends NativeActivity; the only Java. Holds the Wi-Fi
                                      MulticastLock (mDNS), keeps the screen on, writes an
                                      opened mirrorwire:// link to files/pending_uri.txt, and
                                      lists the H.264 decoders (MediaCodecList, no NDK API)
                                      into files/h264_decoders.txt
crates/mirrorwire-android             android_main -> eframe (glow) -> ViewerApp
  app.rs      home (mDNS list, 6-digit keypad, link field), connecting steps, video + overlay;
  chrome.rs   corner icons (menu, pen, disconnect) + overlay state; twin of
              mirrorwire-app's gui/chrome.rs, keep the two in step
              polls pending_uri.txt every 500 ms (QR scanned with the camera app opens the link)
  session.rs  QUIC receive loop (like mirrorwire-app's viewer, but a 6-deep decode queue)
              + a decode thread that also polls MediaCodec every 8 ms for late pictures
  codec.rs    AMediaCodec by name from codec_list.rs (hardware decoders only; one that
              fails to start or errors 3x is skipped, the reason is shown), then FilmCraft
              (mirrorwire-film, re-exported as `film`) as the software fallback -> AImageReader.
              GPU output (default): PRIVATE buffers with
              GPU_SAMPLED_IMAGE usage, handed to the UI as gpu.rs GpuFrames. CPU copy
              (fallback when the EGL/GL extensions are missing): YUV_420_888 -> yuv.rs ->
              RGBA. Pictures that a newer queued frame supersedes are released unrendered.
  gpu.rs      AHardwareBuffer -> EGLImage -> GL_TEXTURE_EXTERNAL_OES, or FilmCraft planes
              -> three LUMINANCE textures + a BT.601 limited-range shader, drawn in an egui
              paint callback; the GPU samples the decoder's own layout (MTK tiled YUV) and
              does YUV -> RGB. Holds all of the crate's `unsafe` (EGL extension calls, Send
              wrappers for ndk Image/ImageReader).
  codec_list.rs  parses/ranks h264_decoders.txt; vendor low-latency keys (Qualcomm, Exynos)
  stats.rs    pipeline counters -> HUD "in / decoded / shown fps" + a stall warning that
              names the stuck stage
packaging/android/build-apk.sh        cargo-ndk + javac/d8 + aapt2 + zipalign + apksigner (no Gradle); reproducible, see packaging/fdroid/README.md
packaging/fdroid/                     F-Droid metadata draft + submission notes; fastlane/ holds the store texts
```

The Java shell stays minimal: new features go into the Rust crate. It only grows for what has
no NDK API and would otherwise need JNI (`unsafe`), handed over as a file (pending link, decoder
list). Debug output:
`adb logcat -s mirrorwire`.


## Bottleneck line (viewer HUD)

`crates/mirrorwire-proto/src/bottleneck.rs` turns one stats window (about 1 s) into a verdict
`stage - rating: hint`. Stages: network, viewer (decode), driver (software encoder). Ratings: good,
OK, weak. Thresholds: network weak at loss ≥ 5 % or mean queue ≥ 40 ms, OK at ≥ 1 % or ≥ 15 ms;
viewer weak at decode ≥ 80 % of the frame interval, OK at ≥ 50 %; driver when the source delivers
< 80 % of the requested fps and the encoder is software (a hardware encoder with low fps is an idle
screen, no verdict). The first matching rule wins in that order. The shown verdict changes only
after 3 equal windows in a row (no flicker). Both viewers (desktop and Android) send the stage and rating to the
presenter (`bottleneck` control message, protocol 7) whenever it changes; the presenter window
appends `viewer sees: …` to the bitrate line (display only, never rate control). The hint text
stays on the viewer. Not yet: render stage.
