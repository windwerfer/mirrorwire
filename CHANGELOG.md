# Changelog

## Unreleased

### Changed
- Start screen (desktop and Android): the rarely needed settings moved behind a ⚙ Settings button in the top-right corner (desktop: UDP port, FilmCraft encoder, formerly "Advanced"; Android: the software-decoder switch). Settings ends with a **Debug** toggle, off by default; when on, a **Hardware tests** button shows the owner's test checklist for this OS (new dev-tool crate `mirrorwire-checklist`; results saved in `hardware-tests.json` in the config directory).

### Security tooling
- `packaging/android/build-apk.sh` uses `[[` in its conditionals (Sonar S7688, behaviour unchanged); Dependabot groups minor/patch updates per ecosystem and ignores the vendored `winit`.
- Helper scripts `count-unsafe.py` and `windows-import-check.py` confine their path argument (Sonar S8707); CodeQL skips the vendored `vendor/` tree (two false positives, decisions.md D31).

### Changed (BREAKING: protocol 15 -> 16)
- **Protocol 16: presenter, desktop viewer and Android APK must be updated together** (a peer with
  another version is rejected with an "update both devices" message; no compatibility, D6). New
  `text` message for characters that have no physical key (the Android soft keyboard): at most 64
  characters, no control characters except newline and tab, 20 messages and 256 characters per
  second. Backspace, Enter, Tab, Esc and the arrows stay `key` messages. Decision D30, wire design
  in `docs/agents/protocol.md` 2b.
- **Android viewer, while Pen is on:** two-finger drag scrolls, a long press is a right click,
  tap and drag are the left button, a key row (Esc, Tab, sticky Ctrl/Alt/Shift, arrows, Enter,
  Backspace) and the soft keyboard (menu: "Key row and keyboard"). Not run on a phone yet. The
  stylus keeps the immediate pointer. F-Droid reproducibility must be rechecked at the next
  release (the APK code changed).
- **Linux presenter** types `text` through the portal's `NotifyKeyboardKeysym`, the **Windows
  presenter** through `SendInput` with `KEYEVENTF_UNICODE` (no new `unsafe`); the macOS presenter
  ignores it for now. Neither is verified on hardware.

### Changed (BREAKING: protocol 14 -> 15)
- **Protocol 15: presenter, desktop viewer and Android APK must be updated together** (a peer with
  another version is rejected with an "update both devices" message; no compatibility, D6). New
  input messages: `key` (any physical key by USB HID usage, modifiers are keys), `scroll`
  (1/120-notch units, both axes), and `pointer` gains a required `button` (left, right, middle).
  The closed four-key `remote_key` message is gone. Limits: 60 key presses/s, 16 keys held, 60
  scrolls/s, scroll clamped to ten notches, and whatever a viewer still holds down is released when
  it disconnects. Decision D29, wire design in `docs/agents/protocol.md` 2a.
- **Linux presenter:** scroll (vertical and horizontal), right and middle click and every key now
  work through the RemoteDesktop portal (`NotifyKeyboardKeycode`, `NotifyPointerAxisDiscrete`,
  `NotifyPointerButton`); no uinput, no new permission. **Desktop viewer:** with Pen on it sends
  keys, scroll and right/middle clicks; its own one-key shortcuts (F, S, 1, R, Esc) are off while
  Pen is on. The macOS presenter keeps the pointer, left button and four keys and
  ignores (and logs) the new inputs until its own step; the **Windows presenter maps all of it
  (W3)**: scroll as wheel notches (vertical and horizontal), right and middle button, every key
  by scan code (so the Windows layout decides the character; Pause and Num Lock by virtual key),
  and nothing stays pressed when the viewer leaves or Pen is switched off (not yet run on Windows
  hardware); the Android viewer keeps the pointer and
  the four PowerPoint buttons (gestures and soft keyboard are a later step). F-Droid
  reproducibility must be rechecked at the next release (the APK code changed).

### Added
- **Windows presenter: share a window, and a list to pick a monitor or window (W4; built, NOT
  tested on a real Windows PC).** The presenter window has a "Share" list (every monitor, then
  the open windows; Refresh; a filter box); picking one switches the capture without a dialog and
  is remembered (`capture_target` in `settings.json`; a window is found again by its class and
  title, otherwise the main monitor is used and the window says so). Pen and keys are mapped onto
  the shared window, follow it when it moves or is resized, and pause while it is minimised; a
  closed window ends the sharing with a readable message. New Win32 calls only in the existing
  `sys/` unsafe module (+55 unsafe lines in 7 sites, listed in the plan, section 9.2d).
- **Windows presenter, first step (W1, decision D28; built, NOT tested on real Windows hardware).**
  The Windows app can present a monitor on **Windows 10 version 2004 (build 19041) or newer**:
  Windows.Graphics.Capture capture (new crate `mirrorwire-windows`), encoder order NVENC, AMF,
  Quick Sync, Media Foundation, OpenH264, then FilmCraft (never x264/VAAPI), Mirror only (Extend is
  disabled with a message), no input from the viewer yet. Windows draws a yellow border around the
  shared monitor. Older Windows 10 stays a viewer (button off, message); CI checks the exe's
  imports (`scripts/windows-import-check.py`). The zip README notes that Cisco's OpenH264 patent
  licence does not cover the OpenH264 inside the third-party FFmpeg build. **Protocol unchanged (14).**
- **Windows presenter input (W2; built, NOT tested on real Windows hardware).** A viewer's Pen
  mode and the four remote keys now work on a Windows presenter: pointer move, left click and
  drag, Right / Left / Space / Escape, sent with `SendInput` onto the shared monitor (multi-monitor
  and 125%/150% scaling aware). Windows does not let a normal program send input into a window
  running as administrator; the presenter window then shows an orange hint. The exe now embeds an
  application manifest (Per-Monitor-V2 DPI awareness for every code path, `asInvoker`, no
  `uiAccess`). Scroll, right click and arbitrary keys follow with protocol 15. **Protocol
  unchanged (14).**
- **macOS presenter, first step (M1, decision D27; built, not yet tested on a Mac).** The macOS
  app can present on **macOS 12.3 or newer**: ScreenCaptureKit display capture (new crate
  `mirrorwire-macos`), VideoToolbox encode, Mirror only (Extend is disabled with a message), a
  Screen Recording permission flow with readable messages in the window, and the Presenter
  button decided at run time (macOS below 12.3 stays a viewer, with a message). No cursor in the
  picture unless Cursor is "embedded", no input, no window capture yet (later milestones).
  ScreenCaptureKit is linked **weakly**, so the same universal DMG still starts as a viewer on
  macOS 10.13 / 11; CI asserts it (`scripts/macos-link-check.sh`, also in `bundle.sh`).
  **Protocol unchanged (14).** Linux and Android are unaffected.
- **macOS presenter input (M2; built, not yet tested on a Mac).** A viewer's Pen mode and the
  four remote keys now work on a macOS presenter: pointer move, left click and drag, Right /
  Left / Space / Escape, posted with `CGEvent` onto the captured display (Retina and
  multi-display aware). macOS asks for the **Accessibility** permission the first time the pen
  or a key is used, not at startup; until it is granted input is dropped and the presenter
  window explains where to switch it on. Scroll, right click and arbitrary keys follow with
  protocol 15 (M3). **Protocol unchanged (14).**
- macOS encoder `auto` is now VideoToolbox (hardware, then Apple's software encoder), then the
  FilmCraft encoder; it no longer lists libx264, which the static LGPL FFmpeg of the macOS
  release cannot contain. The macOS DMG build now includes FilmCraft (+0.8 MB).
- Both viewers (desktop and Android): in **Pen** mode the viewer draws its **own pen dot**
  (white disc with a dark ring) at the stylus/finger/mouse position at once, at the
  repaint rate, without waiting for the presenter. The presenter's own cursor and ink still
  come back through capture, encode, network and decode (a full round trip) and arrive later;
  in pen mode that remote cursor is drawn dimmed so it does not fight the dot. Works in
  "Wacom pen (no video)" too. Outside pen mode nothing changes. The position uses the same
  mapping as the pen messages (`mirrorwire_proto::control::local_pen_mark`). **Protocol
  unchanged (14)**; rebuild the desktop viewer and the Android APK.

### Changed
- **Presenter: less colour fringing on text.** The CPU colour conversion (BGRx to 4:2:0, used
  by x264) used swscale's `FAST_BILINEAR` at native size, which placed the chroma about 0.9
  luma pixels right of where the viewers' linear chroma sampling expects it and sampled
  unevenly, so one-pixel coloured stems (text, subpixel antialiasing) got coloured edges.
  It now uses `BILINEAR` (chroma centred on its 2x2 block, matching the viewers); about
  0.2 ms more per 1080p frame. Colour matrix and range were already consistent (BT.601
  limited everywhere). **Protocol unchanged (14)**; rebuild the presenter only.
- README restructured (MIR-19): short description, two teaser illustrations
  (`docs/images/`), three feature boxes, a compact feature list; build, layout, options, usage
  details, testing, status and limitations moved unchanged to the new `BUILD.md`. Docs only.
- Start screen: the **Viewer** button (the one right under "Presenter") is now as big as the
  Presenter button (320 x 72, large bold label); before it was a small 160 x 28 button. The
  Presenter button and the Miracast button are unchanged. Desktop GUI only (the layout is
  shared by all desktop platforms). **Protocol unchanged (14)**; rebuild the desktop app.

### Fixed
- Presenter: **Stop while the screen-share dialog is open now cancels the start.** Before,
  `PortalSource::open` waited for the unanswered xdg-desktop-portal dialog (ScreenCast, or the
  combined RemoteDesktop one) and Stop could not interrupt it; the next Start only said it was
  waiting. Now Stop closes the portal session (which ends the dialog), the window leaves the
  starting state as "stopped" (not a failure), and a new Start works at once and asks again.
  A refused or failed plain ScreenCast start also closes its session now instead of leaving it
  open. **Protocol unchanged (14)**; rebuild the presenter.
- Both viewers (desktop and Android): **Pen mode is sent again after a reconnect**. When the
  presenter restarted and the viewer followed it, the window still showed Pen on but the new
  presenter session did not know: its pointer-permission dialog only came with the first stroke
  (which was dropped while the dialog was open). Now every choice the new session would not
  know (Pen, "no video" modes, minimum bitrate) is sent as soon as the session is up, by one
  shared helper (`mirrorwire_net::choices::ChoiceSync`); only what differs from a new
  session's defaults is sent. The presenter's desktop asks for pointer permission again after
  its restart (the dialog is expected). **Protocol unchanged (14)**; rebuild the desktop viewer
  and the Android APK.
- Android viewer: **follows a presenter that stops and starts again**, like the desktop viewer
  (owner report t350u, the Android half). The APK ended the session with "connection closed"
  and a frozen frame when the presenter went away, so the presenter's restart meant scanning
  again. Now it shows "The presenter ended the session. Reconnecting to ... " (attempt and
  seconds) over the dimmed last frame, retries every second for up to 5 minutes, finds a new
  port by the pinned certificate fingerprint over mDNS, never follows another certificate, and
  stops with the reason on a refusal or at the end of the window. The retry policy, the
  refusal rules, the mDNS refresh and the loop are one shared implementation
  (`mirrorwire_net::reconnect`) used by both viewers. The headless `view` command still ends
  with the session. **Protocol unchanged (14)**; rebuild the Android APK (presenter and
  desktop viewer: no change in behaviour).

## 0.3.0 (2026-12-01)

Protocol 12 -> 14: **0.3.0 is not compatible with 0.2.x. Update the presenter, the desktop viewer and the Android APK together.** (Version 0.3.0 rather than 0.2.3 because the wire protocol changed twice, a breaking change in 0.x.)

### Breaking
- Protocol version 14: the video's colours are defined as BT.601 limited range and labelled in
  the stream. **Update the presenter, the desktop viewer and the Android viewer together.**
- Protocol version 13: new `min_bitrate` control message. **Update the presenter, the desktop
  viewer and the Android viewer together**; a peer of another version is rejected with an
  "update both devices" message.

### Fixed
- Short taps on the presenter (PhotoCraft tool buttons): when a tap's press and release fell in one
  viewer frame, egui had already forgotten the pointer position in the next frame, so the viewer
  never sent the release; the presenter's button stayed down and was released somewhere else (no
  click). The release is now always sent, at the tapped point, as its own message after the press.
  Protocol unchanged (14).
- Cursor at 60 Hz, priority over video (traced, no code change was needed): pen/pointer moves are
  sampled per input event (not per video frame), at most one per 16 ms with a guaranteed flush,
  travel on the control stream (the other direction and another stream than the video
  datagrams) and are injected without waiting for a frame. Two regression tests pin it.

### Added
- Android viewer ☰ menu: **Pen only (ignore fingers)**, off by default and remembered
  (`settings.json`: `pen_only`). While Pen is on, only the stylus (and its eraser) reaches the
  presenter: a finger, a resting palm or a mouse does not move the cursor, click or draw, hover
  included; the pen keeps working while a palm rests on the glass. A finger that is down when
  the option comes on is released on the presenter. Fingers still work in the corner icon column
  and while the menu is open, so the menu stays reachable without the stylus. The tool type only
  exists in Android's `MotionEvent`, so the desktop viewer (winit on Wayland sees no tablet
  tool) does not have it. No protocol change. Needs the new APK.
- Viewer ☰ menu (desktop and Android): **Minimum bitrate** slider, Auto (default) up to the
  presenter's bitrate setting. The presenter's adaptive bitrate never cuts below it. Owner
  report: a blurry picture; the presenter log showed the budget pinned at the 3 Mbit/s floor,
  cut again every few seconds on a small Wi-Fi queue (mean ~20 ms, max 50–140 ms) while only
  0.4 Mbit/s was sent. Saved in `settings.json` (`min_bitrate_kbps`); the presenter's bitrate
  line shows `viewer minimum N Mbit/s`.
- Viewer ☰ menu: **PowerPoint mode, 1:1 pixel-exact display and Fullscreen are remembered**
  for the next start (`settings.json`: `powerpoint`, `pixel_exact`, `fullscreen`; the
  Android viewer has PowerPoint mode only), like Show statistics and Minimum bitrate (owner
  report: menu choices were lost on restart). Pen and the two no-video modes are not saved on
  purpose: they act on the presenter.

### Changed
- Viewer ☰ menu: **Hide** removed (owner request); Show statistics and PowerPoint mode switch
  the two overlay parts. A tap on the video in the Android viewer still hides and shows them.

### Fixed
- **Pen hover moved the presenter's cursor in coarse steps** (owner report, Android tablet). The viewers' pen sampler holds back moves inside its 16 ms window but nothing ran a frame afterwards, so the last position of a small movement was only sent when another event or video frame came (the Android viewer repaints every 250 ms when idle). The sampler now says when a held move is due (`retry_after`) and both viewers repaint then. No protocol change.
- **Wrong colours in the viewers** (owner report: washed out on the tablet). No encoder labelled
  its BT.601 limited-range video, so Android's hardware path showed it as BT.709 (wrong hues).
  x264, VAAPI, VideoToolbox and FilmCraft now label it, and VAAPI is asked for that conversion
  explicitly. The desktop OpenGL renderer and Android's software-decoder and CPU paths assumed
  BT.709 full range (black shown as dark grey, white as light grey); they now use BT.601 limited
  range, like the default desktop renderer. This also applies to Miracast in the OpenGL renderer.
- **Symbols drawn as empty boxes** (owner report: the "settings icon" next to the Presenter
  button). The GUI only has egui's built-in fonts, which lack ✏, ✓, ✗, →, ℹ and ⌫. The pencil
  next to Presenter and the connect-step check/cross marks are now painted shapes; the rest is
  text (`›`, `->`, `(?)`, `Del`). A unit test checks every non-ASCII character in the desktop
  and Android GUI code against those fonts.
- Pen mode: **a hovering pen now moves the presenter's cursor** (owner report: hover was not
  visible on the presenter). Cause: both viewers sent `pointer` messages only between pen down
  and pen up, so a pen in proximity with the tip up never left the viewer; on the Android viewer
  winit also discarded the hover events (`ACTION_HOVER_*`, upstream "TODO mouse events") before
  egui saw them, and the opt-in uinput pen swallowed tip-up moves. Now hover is sent as a
  `move` with pressure 0 (about 60/s, not repeated when still, also in "Wacom pen (no video)"
  mode), the uinput router hands tip-up moves to the portal pointer, and the Android build uses
  a vendored winit 0.30.13 (`vendor/winit`, one marked change) that reports hover as cursor
  events. **No protocol change (still 12)**; the Android APK and the desktop viewer must be
  rebuilt for the fix, the presenter needs no change for the portal path. Hover never presses
  a button; nothing is injected before the pen permission is granted.
- Desktop viewer: **follows a presenter that stops and starts again** (owner report t350u).
  The viewer had no reconnect at all: when the presenter ended the session, the window kept
  the last frame frozen with no message, and the user had to leave and connect again. Now it
  shows "The presenter ended the session. Reconnecting …" over the dimmed last frame and tries
  again every second for up to 5 minutes, re-reading the presenter's address from mDNS by
  certificate fingerprint (a new port is found); a refusal (another certificate, not paired)
  stops it with the reason, and so does the end of the window. The headless `view` command
  still ends with the session. A new start waits up to 15 s (was 5 s) for the UDP port: with
  a retrying viewer the old endpoint was measured holding the port for 9.5 to 9.7 s (the QUIC
  idle timeout).
- Presenter: **Stop presenting, then Presenter again** no longer hangs without a QR code
  (owner report t348u). Stop only signalled the old session, whose thread was left running; the
  next start ran next to it and met the still-bound UDP port (`binding QUIC endpoint: Address
  already in use`) and a portal session that was still closing. A new start now waits, on its
  own thread, until the old session is completely closed (and for its port), says so in the
  window if that takes more than half a second, and Stop still works while it waits.
- Miracast sink: a signal that interrupts the RTSP read (EINTR) no longer ends the session;
  it is treated like a read timeout.

## 0.2.2

### Breaking
- Protocol version 12: new `pen_mode` and `video_paused` control messages. **Update the
  presenter, the desktop viewer and the Android viewer together**; a peer of another version is
  rejected with an "update both devices" message.

### Added
- Start screen › Advanced: **Use the FilmCraft encoder**, remembered in `settings.json`
  (`filmcraft_encoder`). The GUI presenter then starts with FilmCraft instead of `auto`, so a
  machine whose VAAPI/x264 fails at once can still present. Always on in builds without
  FFmpeg.
- Start screen: a **✏** next to the Presenter button shows whether the desktop's pen/keys
  permission is remembered (green); click it for an explanation and **Forget the pen and
  keys permission**.
- Viewer menu (☰, desktop and Android): **Wacom pen (no video)** and **PowerPoint remote
  only (no video)**. The presenter then skips encoding and sending until the viewer shows the
  picture again (resumes with a keyframe).
- Presenter window: a dialog explains the desktop's pointer-permission prompt while the
  capture reopens with input for the viewer's pen.
- Reproducible Android build: pinned toolchain (`rust-toolchain.toml`, Rust 1.100.0), fixed
  timestamps (`SOURCE_DATE_EPOCH` = commit time), remapped build paths, stored `classes.dex`,
  fixed zip order; `MIRRORWIRE_UNSIGNED=1 packaging/android/build-apk.sh` writes the unsigned
  aligned APK. Two clones at different paths give the same bytes and `apksigcopier compare`
  accepts the signed APK. CI checks this on every build.
- `build-apk.sh` dev profile: `MIRRORWIRE_PROFILE=dev` builds an unoptimised APK that installs
  next to the release app as `io.github.windwerfer.mirrorwire.dev`.
- F-Droid / IzzyOnDroid preparation: `fastlane/metadata/android/en-US/` and a draft
  `packaging/fdroid/io.github.windwerfer.mirrorwire.yml` with `packaging/fdroid/README.md`
  (not submitted).

### Changed
- The presenter starts with screen sharing only. Pointer and keyboard permission are asked
  when the viewer switches its pen on (the capture reopens once, the picture pauses for a
  moment), or at start without a dialog when the desktop already remembers that permission.
- Android `versionCode` is derived from the version (major*1000000 + minor*1000 + patch, 0.2.2
  is 2002) instead of the CI run number (v0.2.1 had 139, so this upgrades it). The dev app adds
  2000000000. The APK is signed with v2 + v3 only (no v1 JAR signature; minSdk is 26).
- `scripts/run-stats.py` and `scripts/sim-compare.py` only read files inside the current
  directory, the repository, the temp directory or `MIRRORWIRE_SCRIPT_BASE` (Sonar S8707).
- The separate fallback session for pen/touch (Mirror mode only) and keys now runs on the
  shared portal runtime, and nothing waits for its permission dialog: while it is open or
  unanswered, pen strokes are dropped and the video keeps going.
- Viewers (Android and desktop): the top-right corner of the video always shows three icons,
  menu (☰), Pen and Disconnect, replacing Android's Disconnect and Pen text buttons and the
  desktop's Pen button in the remote row. The menu holds Pen, PowerPoint mode (the
  presenter-remote row), Hide (stats and that row; the icons stay) and Show statistics; the
  desktop menu also has 1:1 pixel-exact display and Fullscreen. Keys `S`, `R`, `1`, `F`,
  `Esc` are unchanged (Esc closes an open menu first).
- Show statistics is saved in `settings.json` (`show_stats`, on by default; missing or
  unreadable means on).
- Android: picture warnings (GPU error, stall, stale picture) stay visible when the stats are
  off or the overlay is hidden.
  The menu also holds the two no-video modes (Wacom pen, PowerPoint remote only). Not tested
  on hardware yet.

### Fixed
- The combined capture + input session no longer asks for persistence on the cast (KDE
  refused it with `InvalidArgument`); persistence belongs to the input selection only.
- Pen/touch and remote keys never worked on KDE: the presenter passed `persist_mode` and a
  restore token to ScreenCast `SelectSources` on RemoteDesktop sessions, which the spec does
  not allow; KDE answered "Remote desktop sessions cannot persist" for the combined session
  and for every pen attempt. Persistence now goes through `SelectDevices` only, and a session
  that fails half-way is closed instead of left open.
- After the capture was reopened (Mirror/Extend, cursor or frame-rate change, also by a
  pen tap on the presenter window in Mirror mode) the Linux presenter could hang with no video
  until restarted, with no dialog. All portal calls now share one long-lived runtime, so the
  portal's D-Bus connection no longer dies with the first capture. Same fix for the Flatpak and
  native builds.
- Pressing **Pen** on the viewer could stop the Linux presenter's video until it was
  restarted (the process kept running). The presenter's control reader waited for the input
  path to take each pen press and release; while it waited, the viewer looked silent and the
  video paused. Input is now handed over without waiting (a full queue drops moves and presses,
  a release is retried), the input router runs on its own thread, and every portal input call
  has a 2 s limit. No protocol change.

## 0.2.1

First published release of the 0.2 series. v0.2.0 was tagged but never released: its Audit job
failed on RUSTSEC-2026-0592 (`url` 2.5.8), so the GitHub Release job never ran. The v0.2.0 tag
stays as it is; everything listed under 0.2.0 below ships in this release.

### Breaking
- Protocol version 11 (unchanged from the 0.2.0 tag): the presenter and all viewers must be
  updated together, including the new Android APK.

### Security
- Upgrade `url` 2.5.8 to 2.5.9 (and `form_urlencoded` 1.2.3) to fix RUSTSEC-2026-0592 (stack
  overflow in `Url::origin()` on nested `blob:` URLs).

### Untested on hardware
- Opt-in pen pressure (uinput) and the Miracast sink under Flatpak have not been tested on
  real hardware yet.

## 0.2.0 (tagged, never released)


### Breaking
- Protocol version 11: the `pointer` control message carries a required `pressure`
  (0..65535, or `null` without a sensor). **The presenter and all viewers must be updated
  together, including the new Android APK**; a peer on another version is rejected with an
  "update both devices" message.

### Added
- Miracast-compatible sink on Linux (D21/D22): the Linux app can show the screen of an Android
  device that casts with "Wireless display".
- Flatpak permission `--system-talk-name=org.freedesktop.NetworkManager` (D24) for Wi-Fi P2P
  when receiving from Android.
- "Name shown on Android" setting, with the read-only `--system-talk-name=org.freedesktop.hostname1`
  Flatpak permission (D25).
- Optional pen pressure on the Linux presenter (off by default, decision D26): a "Check pen
  pressure support on my system" button, an "Enable pen pressure" checkbox that only unlocks
  when the check passes, and a fix panel with the udev rule (and the Flatpak override) to copy.
  When on, pen input goes to a virtual uinput pen with pressure instead of the RemoteDesktop
  portal pointer.

### Fixed
- Release job: the Windows artifact is zipped only when it is a folder, then attached to the
  GitHub Release.

### Untested on hardware
- Opt-in pen pressure (uinput) and the Miracast sink under Flatpak have not been tested on
  real hardware yet.

## 0.1.0

First release. Low-latency screen mirroring over a LAN.

### What works
- Presenter (Linux, Wayland): capture through the xdg-desktop-portal ScreenCast and PipeWire,
  H.264 encode (VAAPI, x264 fallback), QUIC with TLS 1.3, pairing code once then remembered by
  certificate fingerprint. Mirror and Extend modes, adaptive bitrate, FEC.
- Viewers: Linux, Windows, macOS and Android; discovery by mDNS, `mirrorwire://` URI or QR
  code (the Linux desktop viewer can also scan it with a camera).
- Presenter remote (next/previous keys) and pen/touch as a pointer, via the RemoteDesktop portal.
- Protocol version 10. Presenter and viewer must be the same release; a different version is
  rejected with an "update both devices" message.

### Untested on hardware
- Pen/touch in Mirror and Extend, camera QR scan, Extend sizing on KDE, the Flatpak and
  AppImage builds on FFmpeg versions other than the ones in CI, Windows and macOS viewers on
  real machines.

### Known limits
- The presenter runs on Linux only. LAN only (no internet or relay streaming).
- No audio; no remote desktop control beyond the presenter remote and pen/touch pointer.
- The Windows build is unsigned; the macOS build is ad-hoc signed, not notarized; the Android
  APK is debug-signed unless a release key is configured.
