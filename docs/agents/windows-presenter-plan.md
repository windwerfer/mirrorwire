# Windows presenter: plan (planning only, nothing built)

Status: **plan, 2026-12-04; owner answers recorded the same day (section 14).** No code, no
`Cargo.toml`, packaging, CI, `CHANGELOG`, version or tag was changed for this document.
**D28 is DECIDED** and lives in [decisions.md](decisions.md), which is the authority (section 13). Structure and depth follow
[macos-presenter-plan.md](macos-presenter-plan.md).

Owner decision this plan serves (Thomas, 2026-12-04, pt381u): start building the Windows
presenter. The macOS presenter waits until the 2017 iMac is back; **no macOS work is planned
here**, only the points where the two platforms share a milestone (protocol 15, section 6).

## 0. How this plan was sourced (D20 / AGENTS.md §2)

- **Allowed sources used:** Microsoft Learn pages (`learn.microsoft.com`, URLs inline), the
  `crates.io` API metadata (licence, version, dependencies), and the **source of the `windows`
  crate 0.62.2** (Microsoft, `MIT OR Apache-2.0`) as it sits in this box's Cargo registry (used
  only to see which functions are `unsafe fn`). One **binary** was inspected: the BtbN LGPL
  shared FFmpeg zip that `build.yml` downloads (strings and PE imports of `avcodec-62.dll`; no
  FFmpeg source read). The repository itself.
- **Not used:** no OBS, Sunshine/Apollo, no other screen-sharing or streaming application, no
  GPL/LGPL/AGPL source, no IddCx sample wrapper, **no code of the `windows-capture` crate or of
  any other third-party Windows capture crate was opened** (only its crates.io metadata and its
  README summary, for the licence and the shape of the API). The Microsoft IndirectDisplay
  sample was **not opened** (section 7).
- **Marking:** "**[MS]**" = read on a Microsoft Learn page in this session. "**[crate]**" =
  read in published crate metadata or the registry source. "**[binary]**" = observed in the
  shipped FFmpeg DLL. "**[repo]**" = verified in this repository. "**[unverified]**" = not
  confirmed from an allowed source; check on hardware or in docs before relying on it.
- **Not verifiable from here:** nothing was compiled for or run on Windows. This box is Linux.
  Every performance and behaviour statement is a design claim until a hardware run shows
  numbers (AGENTS.md §1.7).

## 1. Summary (the answers first)

| Question | Answer |
|---|---|
| Minimum Windows | **Presenter: Windows 10 version 2004 (build 19041) or newer**, behind a runtime gate (Presenter button disabled with a message, section 1.1). The Windows viewer zip keeps its own minimum; nothing is raised. |
| Capture | **Windows.Graphics.Capture (WGC)**, monitor and single window, free-threaded frame pool, own monitor/window list in the presenter UI (not the system picker). **WGC is the only backend in v1** (owner, Q2); the code keeps a backend seam (section 3.4) so a borderless DXGI Desktop Duplication monitor backend can be added later (optional W8) without restructuring. |
| Yellow border | **Accepted for now (owner, Q2).** It cannot be removed without `GraphicsCaptureAccess.RequestAccessAsync(Borderless)` plus the `graphicsCaptureWithoutBorder` capability in a *package manifest* (Windows build 20348+) [MS]; an unpackaged zip has no manifest capability (unverified whether any route works), so a border-free WGC would need MSIX packaging. Not pursued. |
| Cursor | v1: `IsCursorCaptureEnabled = true` (cursor burned into the frame; property exists from build 19041 [MS]). W5: cursor as coordinates via polling `GetCursorInfo` (WGC has no cursor metadata, unverified), cursor image bitmap. |
| Frames to encoder | v1: GPU texture copied to a CPU staging texture, mapped, handed to the existing `FrameSource`/`RawFrame` BGRA path (same shape as the Linux and macOS sources). GPU `ID3D11VideoProcessor` BGRA->NV12 and zero-copy are later, measured optimisations (section 3.3). |
| Encode | **FFmpeg, the build we already ship:** it contains `h264_nvenc`, `h264_amf`, `h264_qsv`, `h264_mf` (and no libx264) [binary]. Auto order on Windows (owner, Q9): `h264_nvenc`, `h264_amf`, `h264_qsv`, `h264_mf`, **`libopenh264` as the last hardware-less fallback**, then FilmCraft (D23); never VAAPI or x264 on Windows. Patent caveat in section 4.2. Direct Media Foundation (`IMFTransform`) only if measured necessary (W7). |
| Input | `SendInput` for pointer (absolute, virtual desktop), left button, the four remote keys in W2. Scroll, right/middle button, arbitrary keys with protocol 15 (shared milestone **P15**, done now for Linux + Windows; the Windows mapping is W3). UIPI: input does not reach elevated windows; **no `uiAccess`**. |
| Pen pressure | **Krita test in W5 (owner, Q3), then opt-in setting (off by default) if it works.** `CreateSyntheticPointerDevice` + `InjectSyntheticPointerInput` with `POINTER_PEN_INFO.pressure` (0..1024) exists from Windows 10 1809 [MS]; whether Krita receives it is unverified. v1 is pointer-only. |
| **Extend** | **DEFERRED, not never (owner, Q8):** an IddCx indirect display driver needs an admin install and driver signing, which conflicts with D1 today; revisit later (section 7). Until then the Windows presenter is **mirror-only**; an existing extended desktop can be captured as a monitor. |
| Discovery | `mdns-sd` (already in `mirrorwire-net`, 0.21.7 locked, used by the viewer zip). Windows Defender Firewall prompts on the first inbound listen; the prompt needs an administrator, a dismissed prompt creates block rules [MS]. GUI message plus the exact `netsh` command for the user (section 8). |
| Signing | Unsigned exe stays (SmartScreen warning). Options and cost in section 10; nothing is bought. |
| `unsafe` | New crate `mirrorwire-windows`, one `sys` module, about **190 to 310 lines in total across W1 to W5** (W1 about 110). **About three to five times the macOS crate (52 lines)**, because every Win32 call in the `windows` crate is `unsafe fn` while WinRT capture calls are safe [crate]. Report in section 9.1. |
| Protocol | Stays **14** through W1 and W2. **P15 (protocol 15) is a shared milestone, prioritised now for Linux + Windows** (owner, Q4, D28; section 6); macOS follows in its own later milestone. W3 is the Windows side of it. W4 to W6 add no wire change. |

### 1.1 Minimum Windows version (item 0)

| API | Needs | Source |
|---|---|---|
| `Windows.Graphics.Capture` (`GraphicsCaptureSession`, frame pool) | Windows 10 1803 (10.0.17134) | [MS] GraphicsCaptureSession page |
| `IGraphicsCaptureItemInterop::CreateForWindow` (and the monitor variant from the same interface) | **Windows 10 1903 (build 18362)** | [MS] CreateForWindow page |
| `GraphicsCaptureSession.IsCursorCaptureEnabled` | **2004 (build 19041)** | [MS] "Version history" table |
| `GraphicsCaptureSession.IsBorderRequired` | 10.0.20348 ("Windows 10, version 2104"); only useful with consent + manifest capability | [MS] |
| `CreateSyntheticPointerDevice`, `InjectSyntheticPointerInput` | Windows 10 1809 (17763) | [MS] |
| `POINTER_PEN_INFO` | Windows 8 | [MS] |
| `SendInput`, `MOUSEEVENTF_*` | Windows 2000 / Vista (`HWHEEL`) | [MS] |
| `ID3D11VideoContext::VideoProcessorBlt` | Windows 8 | [MS] |
| Microsoft H.264 encoder MFT (High profile) | Windows 7 (High: Windows 8) | [MS] |
| `GraphicsCaptureSession.MinUpdateInterval` | listed as a property; **the version was not on the page fetched** | **[unverified]** |

**Recommendation: presenter requires Windows 10 build 19041 or newer.** The only API that
pushes us from 18362 to 19041 is the cursor on/off switch. Dropping to 18362 would force an
always-burned-in cursor and forbid the W5 cursor-as-coordinates feature. Windows 10 22H2 and
Windows 11 are above the bar; the Windows 10 versions between 1803 and 1909 are out of support
(**unverified here**, general knowledge) and not worth a second code path (D6 spirit).

**Effect on the viewer zip.** None if two rules hold:

1. **Gate at runtime, not at link time.** `GraphicsCaptureSession::IsSupported()` is a safe call
   in the `windows` crate [crate, MS], plus a version check of the `IsCursorCaptureEnabled`
   property through `Windows.Foundation.Metadata.ApiInformation` (**[unverified]**: not fetched).
   WinRT classes are activated at runtime, so a missing class fails softly. The Presenter button
   is disabled with "Sharing this PC's screen needs Windows 10 version 2004 (build 19041) or
   newer (this PC has ...)" (rule 1.8), the same pattern as `gate.rs` in `mirrorwire-macos`.
2. **No load-time import of anything newer than what the viewer already needs.** The `windows`
   crate imports Win32 functions through `windows_core::link!` (the registry source shows
   `link!("user32.dll" "system" fn InjectSyntheticPointerInput ...)` [crate]); whether that
   becomes an import-table entry that stops the exe loading on an older system is **unverified**
   (macOS had exactly this problem with a strongly linked framework, mac plan 9.2). **W1 starts
   with a spike** that builds the exe with the new imports and asserts the PE import table with
   a script in CI (`scripts/windows-import-check.ps1` or `dumpbin /imports`), the analogue of
   `scripts/macos-link-check.sh`. The effective viewer minimum is already Windows 10 (Rust
   1.100 toolchain [repo: `rustc --version`]; **unverified** which exact Windows the std
   supports), so 1809 functions are present anywhere the viewer starts, except 1507 to 1803.
   If the spike shows a hard import problem, the fallback is a runtime `LoadLibraryW` +
   `GetProcAddress` for the few newer Win32 functions (more `unsafe`; counted in section 9.1).
3. **Media Foundation:** the shipped `avcodec-62.dll` loads `mfplat.dll` at runtime
   (`DLL mfplat.dll failed to open` is one of its strings [binary]), so the "N" Windows editions
   without the Media Feature Pack do not stop the app; `h264_mf` just fails to open and the
   next backend is tried. **Our own code must not link `mfplat.dll` statically** (W7 would use
   runtime loading), which is one more reason to keep FFmpeg first.

## 2. What exists today (verified in the repo)

- `.github/workflows/build.yml` job `windows` (lines about 270 to 310): `windows-latest`, downloads
  `ffmpeg-n8.1-latest-win64-lgpl-shared-8.1.zip` from BtbN, builds
  `cargo build --release --locked -p mirrorwire-app --no-default-features --features gui,ffmpeg`,
  zips `mirrorwire.exe`, the FFmpeg DLLs, `LICENSE*`, `FFmpeg-LICENSE.txt` and a one-line
  `README.txt` ending "Presenting from Windows is not supported yet." No manifest, no signing, no
  admin. `ci.yml` has a `Check (Windows)` job (build, clippy, tests) with a GPL FFmpeg shared build
  *for tests only* (D16).
- `PRESENT_AVAILABLE = cfg!(all(target_os = "linux", feature = "portal"))` (gui, per the mac
  plan); `Encoder::new` Auto is `[Vaapi, X264]` on non-macOS (`encode/mod.rs` around line 90):
  **on Windows it can only fail**, because the LGPL build has no libx264 and VAAPI does not exist.
  `EncoderBackend` has `Auto, Vaapi, X264, VideoToolbox, Filmcraft` and `selectable()` knows only
  Linux and macOS.
- The shipped FFmpeg (checked today, `latest` is a rolling tag so this can change): the
  `avcodec-62.dll` configure line has `--enable-version3 --enable-amf --enable-ffnvcodec
  --enable-libvpl --enable-vulkan --enable-libopenh264 --disable-libx264 --disable-libx265`,
  and the registered encoder names include `h264_amf`, `h264_nvenc`, `h264_qsv`, `h264_mf`,
  `h264_vaapi`, `h264_vulkan`, `h264_d3d12va` (as a name only, **[unverified]** whether it is an
  encoder) and **`libopenh264`** [binary]. Option names seen in the DLL strings that matter for
  `h264_mf`: `hw_encoding`, `scenario` (with value `display_remoting`), `rate_control`
  (`pc_vbr`, `u_vbr`), `low_latency`, `quality` [binary]; their meaning is **[unverified]**
  (no FFmpeg docs read). At runtime the DLL loads `nvEncodeAPI` (NVIDIA driver), the AMF runtime
  (AMD driver) and `libvpl`/`libmfx` (Intel driver) itself; none ship in our zip.
- `libopenh264` is compiled in. **Owner decision (Q9, 2026-12-04, D28): it is used as the LAST
  hardware-less fallback**, after the hardware encoders and `h264_mf`, before FilmCraft. **Patent
  caveat:** Cisco's OpenH264 patent licence covers only binaries distributed by Cisco; a
  libopenh264 compiled into a third-party FFmpeg build (the BtbN DLL we ship) is NOT covered.
  Hence it stays last so hardware encoders are always preferred. README/licence notes must say
  so when the encoder ships (W1/W6); until then it is documented here only.
- `crates/mirrorwire-media/src/source/mod.rs`: `FrameSource` (pull `RawFrame`, `PixelFormat`),
  `CursorCapture::{Hidden, Embedded, Metadata}`, `CursorSink`, `CaptureMode`,
  `FrameSource::remote_input`. Same seam the Linux portal and `mirrorwire-macos` use.
- `crates/mirrorwire-proto/src/control.rs`: `PROTOCOL_VERSION = 14`; `RemoteInput::{Key(RemoteKey),
  Pointer{phase, x, y, pressure: Option<u16>}, PenMode(bool)}`, `RemoteKey` = Next, Previous,
  Space, Escape; x/y 0..=65535. **No scroll, no right button, no other keys: protocol 15 is not on
  main** (it is only planned, macos plan M3, D27).
- `crates/mirrorwire-net/Cargo.toml`: `mdns-sd = "0.21"` (locked 0.21.7). `net/firewall.rs` is a
  no-op on Windows (roadmap item 7). `deny.toml`: `all-features = true`, no target filter, so a
  Windows-only dependency is checked by the Linux `cargo deny` run too; `multiple-versions = warn`.
- Lockfile: **`windows` 0.62.2 and `windows-core` 0.62.2 are already in `Cargo.lock`** (via
  `wgpu-hal` and `gpu-allocator`), so the licence check already passes for them and no second
  copy is needed.
- `mirrorwire-macos`: `#![deny(unsafe_code)]`, `#[allow(unsafe_code)]` on `sys.rs` only; xtask
  layer entry `("mirrorwire-macos", &["mirrorwire-proto", "mirrorwire-media"])`; its `lib.rs`
  keeps the neutral logic (coords, gate, state machine) compilable on Linux so Linux CI tests it.
  HANDOFF: 52 `unsafe` lines in 19 blocks plus 4 `unsafe impl`. Windows copies this layout.

## 3. Capture

### 3.1 API facts

**WGC** (`Windows.Graphics.Capture`) [MS screen-capture page, GraphicsCaptureSession page]:

- Items: `GraphicsCaptureItem` for a window or a monitor. The system picker
  (`GraphicsCapturePicker`) invokes "secure system UI" and, per the page, a yellow border is
  drawn around the captured item; with several sessions, around each item. For a desktop app the
  non-UI route is `IGraphicsCaptureItemInterop::CreateForWindow` / `CreateForMonitor`
  (`windows.graphics.capture.interop.h`, 1903) [MS]. In `windows` 0.62.2 these two are
  `unsafe fn` [crate].
- Frames: `Direct3D11CaptureFramePool` (also `CreateFreeThreaded`, callbacks on a pool thread;
  safe fn [crate]) in `DXGI_FORMAT_B8G8R8A8_UNORM`; `FrameArrived` event or polling
  `TryGetNextFrame`; the frame has `Surface`, `ContentSize`, `SystemRelativeTime` (QPC)
  [MS]. "Applications should not save references to ... the underlying Direct3D surface after
  the frame has been checked back in" [MS], so copy out before dropping the frame.
- The surface is the size given at pool creation; larger content is clipped, smaller content
  leaves undefined data, so copy only `ContentSize` [MS]. A resize or a lost device is handled
  with `Recreate` after processing pending frames [MS]. This is our resolution/DPI change path.
- HDR: on systems with HD colour the pixel format may not be B8G8R8A8; the page suggests
  `R16G16B16A16_FLOAT` and tone mapping [MS]. **We stay SDR; the HDR case is a documented
  limitation and a GUI warning is out of scope** (open question for hardware, section 11).
- Cursor: `IsCursorCaptureEnabled` from 19041 [MS]. **No cursor position or shape is delivered**
  (nothing on the pages; unverified that no other route exists), so W5 polls the OS.
- Border: `IsBorderRequired` (build 20348+). "Before the system will disable the colored border
  ... your app must get consent from the user by calling `GraphicsCaptureAccess.RequestAccessAsync`
  with `Borderless`, which displays a prompt ... you must declare the `graphicsCaptureWithoutBorder`
  capability in your app's package manifest." If denied, setting `false` "will succeed, but the
  value will be ignored"; if any other app requires the border for the same item, it is shown
  [MS]. Whether an unpackaged exe can use `RequestAccessAsync`: **[unverified]**; a search found
  no source, and a 2021 Q&A thread about a private-interface workaround reports a crash and
  skips the consent, so it is **not** an option (and would be a hack against the documented
  consent model). Also unverified: whether the border is outside the captured pixels (it is a
  system overlay, so most likely, **[unverified]**).
- `MinUpdateInterval`: a documented property, version and semantics **[unverified]** (the page
  fetched lists it without text). The third-party crate README says the interval "limits update
  rate but does not guarantee a constant frame rate", and WGC "updates frames only when
  required" (README summary of `windows-capture`, not code): **expect no frame on a static
  screen**, as with the Linux portal; our encoder already budgets bits by wall clock
  (`DEFAULT_BITRATE_KBPS` comment in `encode/config.rs`).
- Not capturable: the secure desktop (UAC prompt, Ctrl+Alt+Del, lock screen) and protected
  content; the exact WGC behaviour (black frame vs stop) **[unverified]**. DXGI documents
  `DXGI_ERROR_ACCESS_LOST` for desktop switches [MS]. Both are shown to the user as
  "Windows is showing a secure screen; sharing resumes automatically" (rule 1.8).

**DXGI Desktop Duplication** (`IDXGIOutput1::DuplicateOutput`, `IDXGIOutputDuplication`) [MS
desktop-dup-api page]:

- Per output; `AcquireNextFrame` returns a `B8G8R8A8_UNORM` surface "no matter what the current
  display mode is"; dirty and move rectangles; rotated modes arrive un-rotated and the app must
  rotate; pointer position in `DXGI_OUTDUPL_FRAME_INFO` and shape via `GetFramePointerShape`,
  with the note that the pointer is either already in the image or separate [MS]. Windows 8+.
- No border, no consent UI, **no window capture**, one output at a time, access lost on desktop
  switch and mode change (documented sample handles `DXGI_ERROR_ACCESS_LOST`) [MS]. Several
  limits (one duplication per output and process, protected content, sessions) are **[unverified]**
  because the page fetched does not state them.

### 3.2 Comparison and recommendation

| | WGC | DXGI Desktop Duplication |
|---|---|---|
| Windows | 10 1803 / 1903 (interop) / 2004 (cursor switch) | 8 |
| Border / consent | **yellow border** (cannot be dropped for an unpackaged app, unverified route) | none |
| Window capture | **yes** (`CreateForWindow`) | no |
| Monitors | yes, one session per monitor | yes, one duplication per output |
| Cursor | burn in or not; no metadata | **separate position and shape metadata** |
| Frame pacing | event on change, `MinUpdateInterval` | `AcquireNextFrame(timeout)`, dirty/move rects |
| `unsafe` in our code | low: pool, session, handler are safe WinRT [crate]; device, interop and mapping are unsafe | high: all COM calls `unsafe fn` [crate] |
| Latency | **no number**: design says both are one GPU copy; measure on hardware (rule 1.7) | same |

**Recommendation: WGC for monitor and window capture.** It is the only API with window capture,
its WinRT surface is mostly safe Rust in `windows` (smaller D15 footprint), and the border is an
honest "this PC is being shared" indicator that fits the product. **Fallback only if Q2 says
"no border at any price":** DXGI duplication for full-monitor capture (loses window capture and
adds roughly 40 to 60 lines of `unsafe`, estimate), implemented as a second `FrameSource`
behind the same neutral picker. D6 says no compatibility paths, so this is chosen once by the
owner, not shipped as both.

### 3.3 Decisions

1. **Own monitor/window list, not `GraphicsCapturePicker`.** The picker returns a
   `GraphicsCaptureItem` without a window handle, so the presenter could not map input
   coordinates to the captured window (section 5). Monitors: `EnumDisplayMonitors` + monitor
   rectangles; windows (W4): `EnumWindows`, visible and not cloaked (`DwmGetWindowAttribute`
   `DWMWA_CLOAKED`, **[unverified]**), titles. Both need callbacks (unsafe, section 9.1).
2. **Device ownership.** One `ID3D11Device` per presenter (BGRA support flag), a
   `IDirect3DDevice` made with `CreateDirect3D11DeviceFromDXGIDevice` (unsafe fn [crate]),
   shared by capture and (later) video processor and MFT. One capture thread owns the context
   (`ID3D11DeviceContext` is not free-threaded in practice, **[unverified]**; the `windows`
   crate declares `Send` on it [crate], so the compiler will not warn, and **the design must**).
3. **Copy-out in v1:** `CopyResource` into a pooled `D3D11_USAGE_STAGING` texture of the
   content size, `Map` (read), copy the rows (row pitch may exceed `width * 4`) into the
   `RawFrame` `Vec<u8>`, `Unmap`, drop the WGC frame. Pool of 2 to 3 staging textures so the
   GPU copy and the CPU map overlap (**[unverified]** stall behaviour, measure).
4. **GPU colour conversion later (W1b, optional):** `ID3D11VideoProcessor` / `VideoProcessorBlt`
   (Windows 8 [MS]) BGRA -> NV12 on the GPU, then read back 1.5 instead of 4 bytes per pixel and
   skip swscale. **BT.601 limited range must match protocol 14** (the viewers assume it; the
   existing code labels the context BT.601 limited for every encoder, mac plan 2). Setting that
   output colour space needs `ID3D11VideoContext1` calls that were **not read here
   ([unverified])**. Gate: do it only if the W1 loopback numbers show swscale or the readback
   costing more than the budget (measure first, rule 1.7; for 1080p60 the CPU path is about
   500 MB/s of BGRA, 4K60 about 2 GB/s: the 4K case is the one that needs it).
5. **Frame size:** reuse the existing cap/scale logic in `source` (D19 `hello.display`); WGC
   frame pool size is chosen at `Recreate`, so capture at native size and let the existing
   path scale; revisit for 4K sources in W1b.
6. **Cursor v1:** `IsCursorCaptureEnabled = true` when the viewer cursor mode is Embedded or the
   source cannot do better; Hidden sets it `false`. `CursorCapture::Metadata` is reported as
   unsupported on Windows until W5, with the same GUI wording the macOS M1 used.
7. **Multi-monitor / DPI:** each monitor is its own item; coordinates and sizes are physical
   pixels, which needs **Per-Monitor-V2 DPI awareness** (section 5.3). A resolution or scale
   change shows up as a `ContentSize` change; on a change `Recreate` the pool and tell the encoder
   (the reopen path exists for the portal; untested here).

**W4 as built (2026-12-05, not run on Windows hardware).** Decision 1 is implemented:
`sys/windows.rs` lists the visible top-level windows (`EnumWindows`; not cloaked, not a tool
window, not owned, not MirrorWire's own, titled, at least 32x32, minimised ones listed but not
selectable), `sys/item.rs::for_window` is `CreateForWindow`, and the neutral `window.rs`,
`target.rs` hold the model: the saved target is `monitor:<GDI name>` or `window:<class>TAB<title>`
(`settings.json` key `capture_target`); a window is found again by class and title, and if the
title changed and exactly one window of that class is open that one is used (with a note); not
found or minimised means the main monitor with a note. The list is one flat picker (monitors
first, then windows, a filter box, Refresh) in the presenter window, applied without a dialog
(the capture reopens, like the cursor setting). A minimised window shows "restore it" and pen
input pauses; a closed window ends the capture with a readable message (like a vanished
monitor). Two windows with the same class and title cannot be told apart in the saved choice
(the topmost is used). **Unverified on hardware:** whether capture continues by itself after a
minimised window is restored; what `DWMWA_EXTENDED_FRAME_BOUNDS` versus the picture size is
(5.3; the log prints both); that Windows lets `CreateForWindow` capture every listed window
(some protected or system windows may be refused: the error text is shown).

### 3.4 Backend seam (owner addition, 2026-12-04)

WGC is the only backend implemented in v1. The code is arranged so a second one, **DXGI
Desktop Duplication for borderless full-screen monitor capture** (monitor only, no window
capture), can be added later (optional milestone W8) **without restructuring**. A small internal
backend trait or enum (`CaptureBackend`: list targets, start/stop, next frame) separates:

| Backend-neutral (outside the WGC code, tested without Windows where pure) | WGC-specific (inside `sys/`) |
|---|---|
| Monitor enumeration and the target list model (monitors, later windows) | `GraphicsCaptureItem` creation, frame pool, session, `FrameArrived` |
| **Monitor identity** (stable id, rectangle, name) saved in settings, independent of the API handle | Window items (W4) and the cursor switch |
| DPI and coordinate mapping (physical pixels, 0..65535 to the virtual desktop, section 5.3) | The yellow border behaviour |
| The `ID3D11Device` and the **GPU texture to encoder handoff** (staging copy, later `VideoProcessor`; section 3.3) | |
| Content-size change handling, `FrameSource`/`RawFrame` adapter, error text for the GUI | |

A DXGI backend would produce the same `ID3D11Texture2D` into the same handoff; it needs its own
D15 addendum (`IDXGIOutputDuplication` calls, desktop-switch/`ACCESS_LOST` handling, pointer
shape) and is **not implemented now**. The Q2 border decision is "accept for now", not final.

## 4. Encoding

### 4.1 Requirements (D7, protocol.md section 3)

H.264, no B-frames, no lookahead, IDR on demand, BT.601 limited labelled, low latency.

### 4.2 Option A: FFmpeg (existing path), recommended

The shipped LGPL build already registers `h264_nvenc`, `h264_amf`, `h264_qsv`, `h264_mf` [binary].
`ffmpeg-next` 9 is what the repo uses; the new backends need entries in `EncoderBackend`
(`Nvenc`, `Amf`, `Qsv`, `MediaFoundation`), `selectable()`, `from_str`, and an `Auto` order for
Windows in `encode/mod.rs` next to the macOS arm. Each backend opens through `open_with`
(`encode/ffmpeg.rs`), fed NV12 via swscale like VAAPI/VideoToolbox.

- **Auto order on Windows: `h264_nvenc`, `h264_amf`, `h264_qsv`, `h264_mf`, FilmCraft.**
  nvenc/amf/qsv fail fast at open when the vendor runtime/driver is missing [binary: they `dlopen`
  the driver libraries], so trying all of them is cheap and vendor-neutral. `h264_mf` is the
  universal one: Media Foundation picks a hardware MFT if a driver registers one, otherwise
  Microsoft's software H.264 encoder (`Mfh264enc.dll`, Baseline/Main/High, "0: Do not use B
  frames (default)", defaults to slice (low-latency) threading in Windows 8+ [MS]). Whether it
  is fast enough in software at 1080p60 is **unmeasured**.
- **Last entry: FilmCraft** (D23), pure Rust, needs `--features filmcraft` in the Windows build
  (`build.yml` today uses `gui,ffmpeg`; W1 adds it, the decoder already ships). D8 forbids
  libx264 in our binaries; the LGPL build has none [binary].
- **`libopenh264` is the last FFmpeg entry before FilmCraft** (owner Q9; caveat in section 2). Final Windows Auto order: nvenc, amf, qsv, `h264_mf`, `libopenh264`, FilmCraft.
- **Per-backend low-latency options (to be set and measured in W1; all [unverified])**:
  `h264_nvenc` (preset/tune/`zerolatency`/`forced-idr` names exist in the DLL strings [binary]),
  `h264_amf` (`usage`, `quality`), `h264_qsv` (`async_depth`, `look_ahead`), `h264_mf`
  (`hw_encoding`, `scenario=display_remoting`, `rate_control`, `low_latency`). W1's session
  prints the opened encoder and its options in the GUI and the log (rule 1.8).
- **IDR on demand:** the existing keyframe request (`picture::Type::I`) must be verified per
  backend on hardware (nvenc `forced-idr` and `h264_mf` with `CODECAPI_AVEncVideoForceKeyFrame`
  [MS, the codec property exists]). Unverified through FFmpeg.
- **BT.601:** context labels, as for every encoder today. Hardware encoders may write VUI
  differently; verify the stream with `ffprobe` in W1.
- **Zero-copy:** not possible through FFmpeg's `h264_mf` without a D3D11 hardware frames
  context; we do not do that. CPU NV12 upload is the cost we accept in v1.

### 4.3 Option B: direct Media Foundation (W7, optional)

`MFTEnumEx` (category video encoder, hardware flag), an async hardware MFT, an
`IMFDXGIDeviceManager` (`MFCreateDXGIDeviceManager`, from `mfplat.dll`) so the MFT takes the
D3D11 texture directly [MS: the H.264 page only documents the software encoder's NV12/I420/YUY2
inputs; D3D11 input for hardware MFTs is **[unverified]** here]. `CODECAPI_AVLowLatencyMode`,
`CODECAPI_AVEncCommonRateControlMode` (CBR/peak-constrained VBR need Windows 8),
`CODECAPI_AVEncMPVDefaultBPictureCount = 0`, `CODECAPI_AVEncVideoForceKeyFrame` are all
documented [MS H.264 encoder page]. Cost: about 250 lines of `unsafe` (every `IMFTransform`
method is `unsafe fn` [crate], section 9.1), runtime loading of `mfplat.dll` (section 1.1), own
event loop for async MFTs. **Gate:** the W1 numbers on Thomas's machine show `h264_mf` or the
vendor wrappers missing the latency budget or failing IDR on demand. Own D15 report first.

### 4.4 Recommendation

Option A with the Auto order above, plus FilmCraft as software fallback. Direct MF only when
numbers say so. Error message when every backend fails: "No H.264 encoder could start" with the
list of reasons and "Update your graphics driver" (rule 1.8), like `no_encoder_message`.

## 5. Input

### 5.1 What our protocol carries today

`Pointer{phase Down/Move/Up, x, y 0..65535, pressure}`, `PenMode(bool)`, `RemoteKey`
(Right/Left/Space/Escape). Rate limit 10 key taps/s per viewer exists.

### 5.2 SendInput (v1, W2)

- `SendInput` with `INPUT_MOUSE`/`INPUT_KEYBOARD`; **min Windows 2000** [MS]. Returns the number of
  events inserted; **0 means blocked**; it "fails when it is blocked by UIPI ... neither
  GetLastError nor the return value will indicate the failure was caused by UIPI blocking"
  [MS]. "Applications are permitted to inject input only into applications that are at an equal
  or lesser integrity level" [MS].
- **UIPI consequence:** a MirrorWire at normal integrity cannot click into an elevated window
  (Task Manager as admin, an installer's UAC prompt, the secure desktop). **No `uiAccess=true`:**
  it needs a signed manifest and an install location restriction (**[unverified]**: Microsoft's
  UIAccess page was not fetched; widely known) and is a special privilege (D1, rule 1.1).
  User-visible: an orange line "Input may be blocked by a window running as administrator" when
  `SendInput` returns fewer events than sent while the foreground window belongs to a
  higher-integrity process (detection by `OpenProcessToken`/token elevation is **[unverified]**;
  v1 shows the line on any short return, labelled as a hint).
- **Pointer move and buttons:** `MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK`,
  `dx`/`dy` normalised 0..65535 "to the entire virtual desktop"; without `VIRTUALDESK` the range
  maps to the **primary monitor only** [MS MOUSEINPUT]. Left button `LEFTDOWN`/`LEFTUP` (flags
  mark *changes*, not held state [MS]).
- **Keys (protocol 14):** `KEYBDINPUT` with virtual-key codes `VK_RIGHT`, `VK_LEFT`, `VK_SPACE`,
  `VK_ESCAPE`, key down then key up (the arrows carry `KEYEVENTF_EXTENDEDKEY`: **verified in W2**, Microsoft Learn "Keyboard Input
  Overview", section "Extended-Key Flag", lists "the Insert, Delete, Home, End, Page Up, Page
  Down, and Arrow keys in the clusters to the left of the numeric keypad" as extended keys; the
  KEYBDINPUT page says the flag means the scan code is a two-byte sequence starting 0xE0, and
  that `wVk` must be 1..254; Space and Escape are not extended). The MS example for `SendInput` shows VK-based
  down/up pairs [MS]. A held modifier from the real keyboard can interfere ("does not reset the
  keyboard's current state" [MS]).
- **Foreground:** `SendInput` goes to whatever window has focus; the presenter does not move
  focus (Linux/macOS behave the same).

### 5.3 Coordinate mapping (our 0..65535 to the virtual desktop)

Pure function, tested on Linux (neutral module `coords.rs`), same discipline as
`mirrorwire-macos/src/coords.rs`:

1. Target rectangle in **physical virtual-desktop pixels**: for a monitor capture the monitor
   rectangle (`GetMonitorInfo`/`EnumDisplayMonitors`, can be negative: monitors left of or above
   the primary); for a window capture the window's current client or frame rectangle
   (**as built (W4): `DWMWA_EXTENDED_FRAME_BOUNDS`, the visible frame, with `GetWindowRect` as
   the fallback**; it must match what WGC delivers, **[unverified]** whether the border or shadow
   is included: hardware test W4, the log prints the item size and the rectangle). Input
   is screen-global (`SendInput`), so a window in front of the shared one gets the clicks;
   the window note says so.
2. `px = left + round(x * (width - 1) / 65535)`, same for y; clamp inside the rectangle (rule
   1.9, no overflow: `u32`/`i64` math).
3. Normalise for `MOUSEEVENTF_VIRTUALDESK`: origin and size from `GetSystemMetrics`
   `SM_XVIRTUALSCREEN`, `SM_YVIRTUALSCREEN`, `SM_CXVIRTUALSCREEN`, `SM_CYVIRTUALSCREEN`
   (the metrics page was fetched in W2: the virtual screen is "the bounding rectangle of all
   display monitors", and the page says `GetSystemMetrics` "is not DPI aware"). **As built, W2
   does not call `GetSystemMetrics`:** the virtual desktop is the union of our own
   `EnumDisplayMonitors` list (`coords::virtual_desktop`), which is the same rectangle and agrees
   with the monitor rectangles by construction. Normalisation `coords::normalise_virtual`: first
   pixel 0, last pixel 65535, and `n = max(round(o * 65535 / (w - 1)), ceil(o * 65536 / w))`.
   Microsoft does not document how Windows maps `n` back to a pixel; the tests check every
   pixel of five desktop sizes under both common readings (`floor(n * w / 65536)` and
   `round(n * (w - 1) / 65535)`) and the formula lands on the right pixel in both (plain
   `round(...)` alone fails the floor reading at pixel 1). **Still unverified on hardware:** the
   corner test (HANDOFF) shows which reading Windows really uses.
4. **DPI:** Per-Monitor-V2 awareness makes all of the above physical pixels. Otherwise Windows
   virtualises coordinates per monitor and 125%/150% scaling would shift the pointer.
   **Finding (W2):** `vendor/winit` calls `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)`
   (falling back to PER_MONITOR_AWARE) in `become_dpi_aware`, which `EventLoop::new` runs, so the
   **GUI path** is aware, but the **command-line path** (no event loop) was unaware, and an exe
   with no manifest starts unaware until something sets it. W2 therefore embeds a manifest
   (`crates/mirrorwire-app/windows/mirrorwire.manifest`, `dpiAwareness` PerMonitorV2 plus
   `dpiAware` true/pm for Windows 8.1 to 10 1511, `asInvoker`, `uiAccess` false, `supportedOS`
   7 to 11) with `embed-resource` 3.0.12 (MIT, build-time, Windows hosts only), per Microsoft
   Learn "Setting the default DPI awareness for a process" (manifest recommended over the API).
   winit's later call then fails harmlessly (awareness is already set). Set by an
   **application manifest** (`dpiAwareness` `PerMonitorV2`, build script with `embed-resource`
   3.0.12, MIT [crate] or `winres` 0.1.12 MIT [crate]), not by `SetProcessDpiAwarenessContext`
   (`unsafe fn` [crate]); whether `winit`/eframe already sets it is **[unverified]**; check
   first, only add the manifest if absent (it is also where "supportedOS" and no `requestedExecutionLevel
   requireAdministrator` go, section 10).
5. The captured-item change (monitor unplugged, window gone) shows a visible message and input
   is dropped, never sent to the wrong place (rule 1.9).

### 5.4 Pen pressure: honest evaluation

- API: `CreateSyntheticPointerDevice(PT_PEN, 1, mode)` then `InjectSyntheticPointerInput(device,
  &[POINTER_TYPE_INFO], 1)`; **min Windows 10 1809**, desktop apps only; for `PT_PEN` the count
  "must be 1"; `ptPixelLocation` is "relative to top left of the virtual screen" [MS].
  `POINTER_PEN_INFO.pressure` is "normalized to a range between 0 and 1024" with `penMask`
  flags for which fields are valid, plus rotation, tiltX/tiltY [MS]. Our wire pressure is
  `Option<u16>` (protocol 11): map to 0..1024.
- What is **not** known: whether Krita, Windows Ink apps (OneNote, Whiteboard) and Photoshop see
  pressure from a synthetic pen. The synthetic device generates the pointer-input stream that
  `WM_POINTER` apps read, so those should (**[unverified]**); WinTab-only apps need a tablet
  driver and will not (**[unverified]**). No privilege is documented for the call; whether UIPI
  also applies to it is **[unverified]**.
- Side effects to test: Windows may show pen visual feedback or switch UI behaviour while a pen
  device is active; `POINTER_FEEDBACK_MODE` is the third argument.
- **Recommendation:** v1 (W2) is mouse via `SendInput`. **W5 is a time-boxed Krita spike**, then
  wiring behind a setting **"Enable pen pressure", off by default**, mirrored on D26 (same
  wording, same place, no privilege prompt needed on Windows). Default flips to on only after a
  hardware run (Q3). If Krita does not see pressure, record it in the decision log and stay
  pointer-only (no fake pressure).
- Hover (pen in range, not touching): protocol 14 already sends moves without pressure; the
  injected pen needs `POINTER_FLAG_INRANGE`/`INCONTACT` states (flags documented on the
  `POINTER_INFO` page, **not fetched**, **[unverified]**).

## 6. Protocol 15 on Windows (item 4)

**State on main (2026-12-05):** `PROTOCOL_VERSION = 15`; the wire design is done (protocol.md 2a, D29: physical keys by
USB HID usage, scroll in 1/120 notches, `pointer.button`); the Windows mapping (W3) is not. Earlier text, kept for the
reasoning: protocol 15 (scroll, right/middle button, arbitrary keys) was decided in D27 and D28 (Linux + Windows first) and
not designed on the wire level: the macOS plan M3 lists the work, and the macOS presenter
(M1, M2) is on main. P15 is prioritised right after W2, and W3 is where the Windows side lands.

**Fit (no new wire message, default answer: none).** Windows maps the same messages:

| Wire (protocol 15, planned) | Windows |
|---|---|
| Scroll vertical / horizontal (step or pixel delta) | `MOUSEEVENTF_WHEEL` / `MOUSEEVENTF_HWHEEL` with `mouseData` in multiples of `WHEEL_DELTA` = 120 (positive = away from the user / to the right) [MS]. Pixel deltas are accumulated into 120-units; fractional remainder kept per axis. Both flags need no X-button flags in the same call [MS]. |
| Right / middle button | `RIGHTDOWN/UP`, `MIDDLEDOWN/UP` [MS] |
| Arbitrary keys | depends on how protocol 15 names a key. **Layout independence:** if the wire carries a *key identity* such as a USB HID usage or a physical position, map it to scan codes and send `KEYEVENTF_SCANCODE` (physical, then the presenter's layout decides the character, which is what a local keyboard does). If it carries a *character*, send `KEYEVENTF_UNICODE` (layout-independent, no modifiers semantics, a few apps ignore it, **[unverified]**) and VK codes only for non-printing keys. The choice is protocol 15's, made once for Linux (`NotifyKeyboardKeysym` is keysym-based), macOS (`CGEvent` keycodes) and Windows; the Windows mapping table is then a pure, tested function. |
| Modifiers | key-down/up of `VK_SHIFT` etc.; a modifier stuck at stream end is released when the viewer disconnects (test). |

**Owner decision (Q4, 2026-12-04, D28): (a).** Protocol 15 is done **now for Linux + Windows**
(shared milestone **P15**: proto, Linux presenter, both viewers, Windows mapping). This amends
D27's "Linux and macOS together". The macOS presenter ignores the new variants (and logs them)
until its own later milestone adds the `CGEvent` mapping; it keeps working with pointer and four
keys. D6: no compatibility code, presenter, viewers and APK update together. The four-key slide
use case works on 14 either way.

## 7. Extend mode (virtual second display)

- **What it takes [MS indirect display driver overview]:** an **indirect display driver (IDD)**
  built on IddCx, a **UMDF user-mode driver** that "runs in Session 0" and reports monitors,
  modes and receives the desktop image as a DirectX surface. Microsoft provides a sample in
  `microsoft/Windows-driver-samples` (`video/IndirectDisplay`); **not opened here**; its licence
  is **[unverified]** (believed MIT; do not rely on it) and D20 says implement from official docs.
- **Why it conflicts with the rules:** a driver must be **signed** (test signing only for
  development, needs a boot option and reboot; production needs Microsoft Partner Center
  attestation or WHQL, an organisation account and a code-signing certificate: **[unverified]**,
  not fetched), and **installing it needs administrator rights** (D1, rule 1.1, rule 1.2 spirit).
  It also needs the WDK toolchain, a second language or `windows-drivers-rs`, a second
  installer, and uninstall/upgrade handling.
- **Effort (estimate, not measured):** 4 to 8 sessions for a driver that adds a virtual monitor
  of a requested size, plus the signing and installer work that cannot be done by an agent
  alone, plus hardware rounds. **Risk: high** (driver bugs are blue screens only for kernel
  drivers; UMDF failures are contained, but a bad install can leave a phantom monitor).
- **Owner decision (Q8, 2026-12-04, D28): DEFERRED, not never.** An IddCx driver needs an admin
  install and driver signing, which conflicts with D1 today; revisit on a later owner decision
  (it would need a D1 amendment and a signing account, neither assumed). Until then the Windows
  presenter is **mirror-only**, with the Extend button disabled and the message "Extending needs
  a virtual display driver; not available on Windows. Connect a second monitor or an HDMI dummy
  plug and share that monitor." Capturing an **already extended** desktop works with the monitor
  list.

## 8. Discovery and network

- **mDNS:** `mdns-sd` 0.21.7 in the lockfile, latest 0.22.1, `Apache-2.0 OR MIT` [crate]. It
  already serves the viewer zip's browsing; the presenter advertises through the same crate. No
  new dependency. Coexistence with Windows' own mDNS responder on UDP 5353 is **[unverified]**
  (hardware test: the viewer must see the Windows presenter by name, and the manual host:port
  entry remains the fallback).
- **Windows Defender Firewall [MS rules page]:** an app that listens gets an inbound **block by
  default**; with no rule, a dialog appears "the first time the app is launched or tries to
  communicate"; "if the user has admin permissions, they're prompted. If they respond No or
  cancel the prompt, block rules are created"; **a non-admin user gets block rules whatever they
  click**; after block rules exist, "they must be deleted to generate the prompt again". The
  absence of a prompt on a non-admin account is therefore a real failure mode. The presenter
  listens on UDP 47800 (QUIC), so this is the first thing a new Windows user hits.
- **Not an app privilege:** the prompt is Windows' own and elevates only for the firewall change;
  our exe stays `asInvoker`. We do **not** create rules ourselves (no admin, D1; no
  `INetFwPolicy2` write).
- **What we build (W6):** `net/firewall.rs` on Windows reports "unknown" and the presenter shows,
  while no viewer has connected for a while, a plain paragraph: "If the viewer cannot connect,
  Windows Firewall may be blocking MirrorWire. Allow it on private networks, or run this in an
  administrator PowerShell: `netsh advfirewall firewall add rule name="MirrorWire"
  dir=in action=allow protocol=UDP localport=47800 profile=private program="<path>"`" (command
  shown, never run by us, with the undo command). Public Wi-Fi profiles are named explicitly:
  the default dialog ticks only *Private networks* [**unverified**, UI text]. Detecting the
  blocked state automatically through `INetFwPolicy2` reads is **[unverified]** whether it needs
  admin; not planned.
- **QR / `mirrorwire://`:** unchanged; clipboard handling is not part of this plan.

## 9. Crates and bindings

| Crate | Licence | Use | Verdict |
|---|---|---|---|
| `windows` 0.62.2 | MIT OR Apache-2.0 [crate] | **already locked** (wgpu-hal, gpu-allocator). Features for us: `Foundation`, `Foundation_Metadata`, `Graphics_Capture`, `Graphics_DirectX`, `Graphics_DirectX_Direct3D11`, `Win32_Graphics_Direct3D`, `Win32_Graphics_Direct3D11`, `Win32_Graphics_Dxgi`, `Win32_Graphics_Dxgi_Common`, `Win32_Graphics_Gdi`, `Win32_Graphics_Dwm`, `Win32_System_Com`, `Win32_System_WinRT`, `Win32_System_WinRT_Direct3D11`, `Win32_System_WinRT_Graphics_Capture`, `Win32_UI_Input_KeyboardAndMouse`, `Win32_UI_Input_Pointer`, `Win32_UI_Controls`, `Win32_UI_WindowsAndMessaging`, `Win32_UI_HiDpi` | **Use.** Safe: WinRT capture classes (`TryGetNextFrame`, `CreateFreeThreaded`, `StartCapture`, `SetIsCursorCaptureEnabled`, `IsSupported`, `ContentSize`, `TypedEventHandler::new`) [crate]. Unsafe fn: every Win32 function and COM method we need [crate]. Do not bump to the newer 0.10x line in this plan (crates.io shows 0.101.0, 2026-11-30): that would duplicate or force `wgpu-hal`'s version; a separate decision. |
| `windows-core` 0.62.2 | MIT OR Apache-2.0 | pulled by `windows` | Use. |
| `windows-future` 0.3.2 | MIT OR Apache-2.0 (workspace of windows-rs, already locked; licence line [unverified] here, check with `cargo deny list`) | async WinRT (`IAsyncOperation`) | Only if W4 needs async (not for the interop path). |
| `windows-capture` 2.0.1 | **MIT** [crate] | WGC wrapper; same `windows ^0.62.2`; deps `rayon`, `parking_lot`, `thiserror`, `windows-future`; README: CPU `frame.buffer()`, MP4 encoder, DXGI duplication | **Rejected for now.** It exposes a CPU buffer, not our D3D11 device and textures; pulls the Media_Transcoding/Storage features and `rayon` for features we do not use; hides unsafe in a dependency we would still have to audit, and the input, encode and mapping unsafe stays ours anyway. Its licence is fine. **Plan B:** if the W1 session finds its own WGC wrapper over about 150 `unsafe` lines, reconsider as a measured alternative (the report must say so). |
| `mdns-sd` 0.21.7 (0.22.1 exists) | Apache-2.0 OR MIT | discovery | Keep, as is. |
| `embed-resource` 3.0.12 / `winres` 0.1.12 | MIT [crate] | link the application manifest (DPI, supportedOS, version info) | One of them in `mirrorwire-app`'s `build.rs` if the DPI check says it is needed; `embed-resource` first (maintained, 2026). Build-time only. |
| `enigo` 0.6.1 | MIT [crate] | SendInput wrapper | **Rejected.** Pulls `windows ^0.61` (a duplicate of the locked 0.62.2), plus macOS and Linux backend crates in the tree; no pen; the VIRTUALDESK normalisation and the UIPI result are exactly what we need to control; our `SendInput` use is one function. |
| `rdev`, `scrap`, `captrs`, `win_desktop_duplication`, `dxgi-capture-rs` and similar | licence **not checked** | input hooks / DXGI capture | **Rejected without review** (D20: unknown licence, no code read; most are DXGI-only and old). |
| Media Foundation wrappers | none verified | MFT | **None needed** in Option A; Option B uses `windows` directly. |

All of the above must pass `deny.toml` (permissive list) and appear in `cargo deny` on the
Linux runner (no target filter, section 2). `multiple-versions = warn` makes an accidental
second `windows` a warning, not a failure; the review in each milestone prevents it.

### 9.1 D15 unsafe report (for the owner, before any implementation session writes `unsafe`)

**Nothing was added in this session.** This is where `unsafe` would be needed in **our** code
later, why, how it is contained, and what else was considered. Compared with
`mirrorwire-macos` (HANDOFF: 52 lines in 19 `unsafe { }` blocks plus 4 `unsafe impl`, all in
`sys.rs`), the Windows crate needs **more**, because the registry source of `windows` 0.62.2
shows every Win32 function and COM method we call as `pub unsafe fn` (`D3D11CreateDevice`,
`ID3D11DeviceContext::CopyResource`/`Map`, `IDXGIOutputDuplication::AcquireNextFrame`,
`SendInput`, `InjectSyntheticPointerInput`, `GetSystemMetrics`, `GetCursorPos`,
`SetProcessDpiAwarenessContext`, `RoInitialize`, `CoInitializeEx`, `MFStartup`, `MFTEnumEx`,
`IMFTransform::ProcessInput/ProcessOutput`, `IGraphicsCaptureItemInterop::CreateForMonitor/Window`,
`CreateDirect3D11DeviceFromDXGIDevice`, `IDirect3DDxgiInterfaceAccess::GetInterface`), whereas
the WinRT capture methods are safe [crate]. **I counted nothing by compiling**; the numbers
below are estimates to be replaced by exact lines in each milestone's report.

**Containment (applies to every site):** a **new crate `mirrorwire-windows`** (compiled for
`target_os = "windows"`; `#![deny(unsafe_code)]` at the root; `#[allow(unsafe_code)]` on exactly
one module tree `sys/` with small files per area), a safe public API, and the platform-neutral
logic (coordinate mapping, key mapping, wheel accumulation, version gate text, picker model,
state machine) in **separate safe modules not gated on `windows`**, so Linux CI tests them
(`cargo test -p mirrorwire-windows` on Linux compiles the neutral half only). xtask layer entry
`("mirrorwire-windows", &["mirrorwire-proto", "mirrorwire-media"])`, and `mirrorwire-app` may
depend on it, like `mirrorwire-macos`. Every block carries `// SAFETY:` (the workspace lint
`undocumented_unsafe_blocks = deny` enforces it). **Never** in `mirrorwire-proto` or
`mirrorwire-net` (D15). `Drop` guards for every resource that must be released in pairs
(`Map`/`Unmap`, `CreateSyntheticPointerDevice`/`Destroy...`, COM init). Alternative considered
and rejected: a module inside `mirrorwire-media`: it would put Windows COM `unsafe` into the
crate that already holds the FFmpeg `unsafe` and the viewer path.

| # | Where (`sys/`) | What | Why unavoidable | Containment / invariant | Safe alternative considered, why not enough | Est. unsafe lines |
|---|---|---|---|---|---|---|
| 1 | `apartment.rs` | `RoInitialize` / `CoInitializeEx` on the capture and input threads | Win32 init functions are `unsafe fn` [crate] | one RAII type, uninitialises on drop; called once per thread | none (WinRT activation needs an initialised apartment) | 4 to 8 |
| 2 | `device.rs` | `D3D11CreateDevice` (out-pointers), `CreateDirect3D11DeviceFromDXGIDevice`, QI to `IDXGIDevice` | creation functions take raw out-pointers and are `unsafe fn` [crate] | returns an owned `Device` (Direct3D + WinRT views); no raw pointers escape; feature level and BGRA-support flags checked | `windows-capture` creates the device internally but exposes only its own types (rejected, section 9) | 12 to 20 |
| 3 | `item.rs` | `IGraphicsCaptureItemInterop::CreateForMonitor/CreateForWindow` (monitor handle, `HWND`) | `unsafe fn` [crate]; takes a handle that must still be valid | `HMONITOR`/`HWND` come from our own enumeration in the same call; an invalid handle yields `Err`, never UB | the system picker returns an item without any handle but loses the `HWND` we need for input (section 3.3) | 6 to 10 |
| 4 | `copy.rs` | `IDirect3DDxgiInterfaceAccess::GetInterface::<ID3D11Texture2D>`, `CopyResource`, `Map`, `Unmap`, and the **raw slice from the mapped pointer** | the mapped memory is a raw pointer with a row pitch: creating a `&[u8]` from it is the one place the compiler cannot verify | RAII `Mapped` guard unmaps on drop; slice created only while the guard lives; length `checked_mul(row_pitch, height)` compared with the `ContentSize` and the texture description; copied into the `Vec<u8>` immediately and the slice never escapes; unit test for the length arithmetic in the neutral module | `ID3D11VideoProcessor` + readback shortens the data but not the Map; no safe CPU view of a D3D11 texture exists in `windows` | 35 to 50 |
| 5 | `monitors.rs` (W1), `windows.rs` (W4) | `EnumDisplayMonitors`/`GetMonitorInfoW`, `EnumWindows`/`GetWindowTextW`/`IsWindowVisible`/`GetWindowRect`/`DwmGetWindowAttribute` with `extern "system"` callbacks that receive a pointer | callbacks cross the FFI boundary with an `LPARAM` carrying `&mut Vec<_>` | callback only pushes into the `Vec` behind the `LPARAM`, which lives on the caller's stack for the call; bounded count and title length (rule 1.9); panics caught (`catch_unwind`) because unwinding across FFI is UB | none in `windows`; enumerating through WinRT `DisplayInformation` is UWP-only (**[unverified]**) | W1: 20 to 25 (monitors); W4: 40 to 60 |
| 6 | `input.rs` | `SendInput` with `INPUT` structs; `GetSystemMetrics` for the virtual screen | `unsafe fn` [crate] | one function `send(&[INPUT]) -> Sent` that checks `size_of::<INPUT>()` and the returned count; the `INPUT` unions are constructed with safe struct literals (writing a union field is safe in Rust); no `MapVirtualKeyW` (a static table instead) | `enigo` (rejected, section 9) | 10 to 20 (W2), 0 to 10 more in W3 |
| 7 | `pen.rs` (W5) | `CreateSyntheticPointerDevice`, `InjectSyntheticPointerInput`, `DestroySyntheticPointerDevice` | `unsafe fn` [crate] | RAII wrapper owns the handle; created and used on the **input thread only**, so no `unsafe impl Send` for a raw handle is needed | none | 15 to 25 |
| 8 | `cursor.rs` (W5, skippable) | `GetCursorInfo`, `GetIconInfo`, `GetDIBits`/`GetObject`, `DeleteObject` to turn the cursor into RGBA bytes | GDI object access is raw pointer and handle work (the macOS site 5 analogue) | RAII for every `HBITMAP`; sizes checked; falls back to `IsCursorCaptureEnabled = true` (Embedded), which removes this site | burned-in cursor | 45 to 60 |
| 9 | `dpi.rs` | none if the manifest sets Per-Monitor-V2 | `SetProcessDpiAwarenessContext` is `unsafe fn` [crate] | prefer the manifest | manifest (build script) | 0 (or 3) |
| 10 | `mf.rs` (**W7 only**, direct Media Foundation) | `MFStartup`, `MFTEnumEx`, `IMFTransform::ProcessInput/ProcessOutput`, media buffers, event queue of an async MFT, runtime loading of `mfplat.dll` | every call is `unsafe fn` [crate]; the buffers are raw memory | one `Encoder` struct with a `Drop` that shuts the MFT down; **may need `unsafe impl Send`** for COM objects handed across threads (the `windows` crate marks several interfaces `Send` itself [crate]); needs its **own fresh owner report** | the FFmpeg path (Option A) | 200 to 300 |

**No `unsafe impl Send/Sync` is planned in W1 to W6**: the `windows` crate declares the types we
move between threads (`Direct3D11CaptureFramePool`, `GraphicsCaptureItem`, `ID3D11Device`,
`ID3D11DeviceContext`) as `Send` itself [crate], and the design keeps the context, mapped
memory, synthetic pen device and COM apartment on one thread each. If the compiler or a review
demands one, that is a new D15 report (the macOS session added one `unsafe impl Send` and said
so).

**Estimate per milestone (lines of `unsafe`-adjacent code including `// SAFETY:` comments, one
module tree; replaced by exact counts in each report):**

| Milestone | Sites | Estimated lines |
|---|---|---|
| W1 capture + encode | 1, 2, 3, 4, 5 (monitors) | **80 to 130** (point estimate 110) |
| W2 input (protocol 14) | 6 | 10 to 20 |
| W3 protocol 15 | 6 (more event kinds) | 0 to 10 |
| W4 window capture + picker | 5 (windows), 3 | 40 to 60 |
| W5 pen + cursor | 7, (8) | 15 to 25 pen; 45 to 60 cursor image (optional) |
| W6 packaging/CI/docs | none | 0 |
| W7 optional direct MF | 10 | 200 to 300 |
| **Total W1 to W6** | | **about 190 to 310** (cursor image counted at the high end) |

**How to minimise further:** (a) manifest instead of `SetProcessDpiAwarenessContext`; (b) skip
site 8 by shipping the embedded cursor; (c) keep one thread per COM object so no `Send`
workaround is needed; (d) list every `unsafe fn` actually called in the W1 report, as the macOS
M1 did; (e) tests for each invariant (row-pitch arithmetic, count check of `SendInput`, drop
order of guards); (f) the plan-B crate (`windows-capture`) is the lever that would remove sites
2 to 4 from our code (rejected today, section 9); the owner can say so if fewer lines in our tree
matter more than the dependency weight.

### 9.2 W1 as built (2026-12-04): exact unsafe count (D15 report)

**56 unsafe lines in 19 sites, all in `crates/mirrorwire-windows/src/sys/`** (module-level
`#[allow(unsafe_code)]` in `lib.rs`, crate otherwise `#![deny(unsafe_code)]`), **0 `unsafe impl`**,
none in proto/net. Counted by `scripts/count-unsafe.py` (a site runs from `unsafe` to the end of
its block/statement, an `unsafe fn` counts whole). The estimate above was 80 to 130; the real
number is lower because the WinRT capture calls are safe and many D3D calls are short.

| File:line | Call | Why unavoidable | Invariant | Lines |
|---|---|---|---|---|
| `apartment.rs:17` | `RoInitialize(MULTITHREADED)` | `unsafe fn` | fresh capture thread; `RoUninitialize` in `Drop` on the same thread; type is `!Send` (PhantomData) | 1 |
| `apartment.rs:28` | `RoUninitialize` | `unsafe fn` | balances the successful `enter` | 1 |
| `device.rs:33` | `D3D11CreateDevice` (out-pointers) | raw out-pointers | out `Option`s live on the stack; no adapter/module passed; hardware first, WARP second | 13 |
| `device.rs:54` | `GetAdapter`, `GetDesc` | `unsafe fn` | live interface, description returned by value | 1 |
| `device.rs:84` | `SetMultithreadProtected` | `unsafe fn` | live interface, no pointers; result ignored | 1 |
| `device.rs:89` | `CreateDirect3D11DeviceFromDXGIDevice` | `unsafe fn` | live `IDXGIDevice`; returns an owned object | 1 |
| `item.rs:16` | `IGraphicsCaptureItemInterop::CreateForMonitor` | `unsafe fn`, takes a handle | handle from our own `EnumDisplayMonitors`; stale handle is an `Err` | 1 |
| `monitors.rs:17` | `unsafe extern "system" fn collect` + the cast of `LPARAM` to `&mut Vec` | FFI callback | `LPARAM` is the address of a `Vec` that outlives the synchronous call; only pushes, bounded at 32; no panic path | 16 |
| `monitors.rs:41` | `GetMonitorInfoW` with `MONITORINFOEXW` | `unsafe fn`, struct cast | `cbSize` set to the larger struct (documented way to get the device name) | 1 |
| `monitors.rs:54` | `GetDpiForMonitor` | `unsafe fn` | live out locals | 1 |
| `monitors.rs:74` | `EnumDisplayMonitors` | `unsafe fn` | callback type matches; `handles` outlives the call | 8 |
| `readback.rs:23` | `IDirect3DDxgiInterfaceAccess::GetInterface` | `unsafe fn` | live interface; returns an owned reference or an error | 1 |
| `readback.rs:29` | `ID3D11Texture2D::GetDesc` | `unsafe fn` | live out local | 1 |
| `readback.rs:44` | `Unmap` in `Drop` of `Mapped` | `unsafe fn` | balances the successful `Map` | 1 |
| `readback.rs:79` | `CreateTexture2D` (staging) | `unsafe fn` | initialised description, live out `Option` | 1 |
| `readback.rs:106` | `CopyResource` | `unsafe fn` | same-size, same-format live textures on this device | 1 |
| `readback.rs:109` | `Map` | `unsafe fn` | staging texture with CPU read access; unmapped by the guard | 4 |
| `readback.rs:129` | `slice::from_raw_parts` over the mapping | raw pointer + row pitch | length `(h-1)*pitch + w*4` proved by `handoff::plan_copy` (checked arithmetic, clipped to the texture, tested); slice never escapes, copied at once | 1 |
| `version.rs:16` | `RtlGetVersion` | `unsafe fn` | live struct with `dwOSVersionInfoSize` set | 1 |

Safe alternatives considered: `windows-capture` (rejected in section 9: it hides the same `unsafe`
in a dependency and does not expose our device and textures; with 56 lines, the 150-line
threshold for reconsidering it is far away). No `unsafe impl Send/Sync` was needed: every COM
object lives on the one capture thread that creates it (`screen.rs`), the `windows` crate's own
`Send` markings are not used.

### 9.2b W2 as built (2026-12-04): exact unsafe delta (D15 report)

**Before:** 56 unsafe lines in 19 sites, 0 `unsafe impl`. **After:** **57 lines in 20 sites, 0
`unsafe impl`** (delta **+1 line, +1 site**; the estimate was 10 to 20 lines). Counted by
`python3 -I scripts/count-unsafe.py`. Nothing in proto/net, nothing outside
`crates/mirrorwire-windows/src/sys/`.

| File:line | Call | Why unavoidable | Invariant | Lines |
|---|---|---|---|---|
| `sys/input.rs:81` | `SendInput(&inputs, size_of::<INPUT>())` | `unsafe fn` in `windows` 0.62.2 (takes a raw pointer internally) | `inputs` is a live slice of fully initialised `INPUT` (union member matches `type`; union field writes are safe Rust), at most 8 events, `size` is `size_of::<INPUT>()`; the call copies and keeps no pointer | 1 |

`GetSystemMetrics` is not used (the virtual desktop is computed from the monitor list), the
`INPUT` structs are built with safe struct literals, no key-code lookup (a static table). Safe
alternatives considered: `enigo` (rejected, section 9: duplicate `windows`, other platforms'
backends, and we need the short-return count for the UIPI hint).

### 9.2c W3 as built (2026-12-05): exact unsafe delta (D15 report)

**Before:** 57 unsafe lines in 20 sites, 0 `unsafe impl`. **After: 57 lines in 20 sites, 0
`unsafe impl` (delta 0).** (`python3 -I scripts/count-unsafe.py`.) The only site is still
`SendInput` at `sys/input.rs:110` (it moved from line 81 because the event conversion grew);
its `// SAFETY:` comment holds with the larger event cap (32 events: sixteen held keys and
three buttons released at once). Wheel, right/middle and scan-code keys are plain
`INPUT` struct literals (safe Rust). No new import: `SendInput` is the same `user32` function,
so `scripts/windows-import-check.py` has nothing new to see. Nothing in proto/net.

### 9.2d W4 as built (2026-12-05): exact unsafe delta (D15 report)

**Before:** 57 unsafe lines in 20 sites, 0 `unsafe impl`. **After: 112 lines in 27 sites, 0
`unsafe impl` (delta +55 lines, +7 sites)**, against the plan's estimate of 40 to 60
(`python3 -I scripts/count-unsafe.py`). Nothing in proto/net. Every new site, all calls
`unsafe fn` in `windows` 0.62.2, all inside `sys/`:

| Site | Call | Why unavoidable | Invariant (the `// SAFETY:` text) |
|---|---|---|---|
| `sys/item.rs:30` (1 line) | `IGraphicsCaptureItemInterop::CreateForWindow` | `unsafe fn`, takes a window handle | the handle came from our own `EnumWindows` list; a destroyed window gives an error code, never a dereference |
| `sys/windows.rs:29` (15) | `unsafe extern "system" fn collect` (the `EnumWindows` callback) | callback with an `LPARAM` that carries `&mut Scan` | `data` is the address of the `Scan` that `enumerate` keeps alive for the whole synchronous call; the body runs inside `catch_unwind(AssertUnwindSafe(..))`, so a panic cannot unwind into Windows (stops the scan instead); at most 512 windows collected |
| `sys/windows.rs:52` (22) | one block: `IsWindowVisible`, `GetWindowTextW`, `GetClassNameW`, `GetWindowLongW`, `GetWindow(GW_OWNER)`, `GetWindowThreadProcessId`, `DwmGetWindowAttribute(DWMWA_CLOAKED)`, `IsIconic` | each is an `unsafe fn` taking an `HWND` and/or an out-pointer | the handle came from `EnumWindows` a moment ago (a window that died since makes a call fail or return 0); buffers are live 256-unit arrays, `pid`/`cloaked` live locals of the documented size (`DWORD`); text is cut to the returned length |
| `sys/windows.rs:109` (9) | `DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)`, fallback `GetWindowRect` | out-pointer to a `RECT` | live local `RECT`, size `size_of::<RECT>()` as documented; an invalid handle returns an error |
| `sys/windows.rs:133` (1) | `GetCurrentProcessId` | `unsafe fn` (no arguments) | none needed beyond "no pointers"; used to leave our own windows out of the list |
| `sys/windows.rs:138` (6) | `EnumWindows(Some(collect), LPARAM(&mut scan))` | callback API | `collect` matches `WNDENUMPROC`; the `LPARAM` is the address of `scan`, which outlives the call; an early stop makes `EnumWindows` return an error, ignored on purpose |
| `sys/windows.rs:152` (1) | `IsWindow`, `IsIconic` on the shared window's handle | `unsafe fn` | both accept any value, including a stale handle, and only answer |

Alternatives rejected: `GraphicsCapturePicker` (no `HWND`, so no input mapping, D28 Q5); a
safe wrapper crate for window enumeration (none among the permissive crates this repo allows
without a new dependency, and `EnumWindows` still needs the callback). `unsafe impl Send/Sync`:
none, the enumeration and the state reads happen on the thread that calls them.
New imports (`scripts/windows-import-check.py`): `user32` (`EnumWindows`, `GetWindowTextW`,
`GetClassNameW`, `IsWindowVisible`, `IsIconic`, `IsWindow`, `GetWindowLongW`, `GetWindow`,
`GetWindowRect`, `GetWindowThreadProcessId`), `dwmapi` (`DwmGetWindowAttribute`), `kernel32`
(`GetCurrentProcessId`); all of them exist in Windows 10 1507 (and long before), none is on the
DENY list. The CI import check of the Build run is the proof.

### 9.2e Protocol 16 `text` on Windows (2026-12-05): unsafe delta 0 (D15 report)

**Before and after: 112 unsafe lines in 27 sites, 0 `unsafe impl`** (`python3 -I scripts/count-unsafe.py`,
delta **0**, no new site). Typed text reuses the one `SendInput` site in `sys/input.rs`
(site 6): `InputEvent::Unit` is a safe match arm that builds a `KEYBDINPUT` with
`KEYEVENTF_UNICODE` (`wVk` 0, `wScan` = one UTF-16 code unit) and the existing `// SAFETY:` text
(live slice of initialised `INPUT` structs, correct `cbSize`) still covers it. The conversion
(`input_map::text_events`) is pure and tested on Linux.

### 9.3 W1 start-up spike: PE imports (result)

* **What the crate imports.** `windows` 0.62.2 declares every Win32 function with
  `windows_link::link!("<dll>" "system" fn ...)`, which is raw-dylib: one import-table entry per
  function, DLL named as in the declaration. W1's functions come from `api-ms-win-core-winrt-l1-1-0`
  (`RoInitialize`, `RoUninitialize`), `api-ms-win-shcore-scaling-l1-1-1` (`GetDpiForMonitor`),
  `ntdll` (`RtlGetVersion`), `user32` (`EnumDisplayMonitors`, `GetMonitorInfoW`), `d3d11`
  (`D3D11CreateDevice`, `CreateDirect3D11DeviceFromDXGIDevice`) and the WinRT activation of the
  capture classes is by name at run time (`RoGetActivationFactory`), so a missing class cannot
  stop the exe loading. All of these exist on Windows 10 1507 (Windows 8 / 8.1 API sets). Declarations read in the registry source of `windows` 0.62.2 (Microsoft, MIT OR
  Apache-2.0).
* **Assertion in CI.** `scripts/windows-import-check.py` runs on the release exe in the
  `Windows viewer` job (`build.yml`), prints the table to the log and the job summary and fails on an
  unlisted DLL or a function newer than 1507 (deny list: the 1607 DPI functions, `SetThreadDescription`, the
  1809 synthetic pointer functions, the pseudo console). Tested here on two hand-built PE fixtures.
* **Result on the real exe:** see HANDOFF (filled from the CI run of the pushed commit).
* **Not shown:** that the exe starts on a real Windows 10 1507 to 1903 machine; the runner is a
  recent Windows. The gate and the viewer path on such a machine need Thomas or another tester.

## 10. Packaging

- **What exists:** zip of `mirrorwire.exe` + FFmpeg DLLs + licences + `README.txt` (section 2).
  No installer, no admin, no registry writes. That stays.
- **SmartScreen:** an unsigned, downloaded exe gets the "Windows protected your PC" page
  (More info -> Run anyway). Code signing options and costs are **[unverified]** here (no page
  fetched): an OV/EV certificate from a commercial CA (yearly fee), or Microsoft's Trusted
  Signing service (monthly fee, eligibility rules), or nothing. **Nothing is bought and no
  recommendation to buy;** the README says what the user will see and how to continue. Q6 is for
  the owner if he wants a signing trial later (like D9 on macOS; reputation builds slowly even
  when signed, **[unverified]**).
- **Admin:** none. `requestedExecutionLevel level="asInvoker"`. The Windows Firewall prompt is the
  only elevation a user may see (section 8); the README says so.
- **Manifest** (via `embed-resource`, section 5.3, only if needed): `asInvoker`, `dpiAwareness`
  `PerMonitorV2` (`<dpiAware>true/pm</dpiAware>` fallback, **[unverified]** syntax, fetch the
  application-manifest page in W6), `supportedOS` Windows 10/11 GUID, `longPathAware` optional.
  **No** `uiAccess="true"`. No `graphicsCaptureWithoutBorder` (needs a package, section 3.1).
- **README.txt wording (W6):** replace "Presenting from Windows is not supported yet." with: what
  Presenter does (shares one monitor or window, mirror only), Windows 10 build 19041+ needed,
  the yellow capture border, UAC/secure screens are not shared, input does not reach windows
  running as administrator, the firewall prompt (private networks), the SmartScreen steps, the
  encoders used (GPU first, the software fallback and its cost), and that Extend is not
  available. The viewer sentences stay.
- **Runtime gate, not a second build** (like D27): one exe; Presenter disabled with a message on
  Windows below build 19041 or when `GraphicsCaptureSession::IsSupported()` is false (also true
  on some servers/VMs without a GPU, **[unverified]**).
- **`build.yml` change (W1/W6):** features `gui,ffmpeg,filmcraft` for the zip; a PE-import
  assertion step (section 1.1); nothing else. Not edited in this plan.

## 11. CI and testing

### 11.1 What `windows-latest` can and cannot do

- **Can:** `cargo build`, `clippy`, unit tests of the neutral modules (also on Linux),
  `cargo test -p mirrorwire-windows` for compile-checked `sys` code, the PE-import assertion,
  `exe --version`, a zip build.
- **Probably cannot (honest, **[unverified]** until a run shows it):** a WGC smoke test needs an
  interactive desktop session with a display adapter; GitHub-hosted Windows runners run inside
  a service session without a user-visible display and **may have no GPU**, so
  `GraphicsCaptureSession::IsSupported()` is likely false (it "might" be true through the
  software adapter). A hardware H.264 encode there is not expected; `h264_mf` software may work.
  **W1 adds a CI step that only *prints* `IsSupported` and the list of opened encoders**
  (non-failing) to find out; do not assert on it until the result is known.
- **Needs real hardware:** capture frames, encoder latency, IDR, border behaviour, input
  accuracy, UIPI, pen, firewall prompt, mDNS behaviour, SmartScreen.

### 11.2 Tests that need no Windows (write in W1 to W5, run on Linux and Windows CI)

Coordinate mapping (monitors left/above the primary, negative origin, edges, `width = 1`),
wheel accumulation (pixel deltas to 120-units, signs, remainders), key table (VK/scan code,
extended flag), `SendInput` short-return handling with a fake sender, row-pitch/length
arithmetic, version gate text from fake `(major, build)`, picker model (refresh, vanished
target), encoder `Auto` order and the no-encoder message on Windows (like the macOS tests in
`encode/mod.rs`).

### 11.3 Hardware test steps (for later sessions; Thomas's Windows machine)

1. Download the zip artifact of the milestone's Build run, unzip, double-click `mirrorwire.exe`.
   Note the SmartScreen page and the firewall prompt: allow **Private networks**.
2. Start screen: Presenter enabled (no gate message). On a pre-19041 or unsupported system the
   message is readable.
3. Presenter on monitor 1: pairing code, pair from the Linux or Android viewer. Yellow border
   visible? Is the border visible in the viewer picture (it must not be)? Photo of the presenter
   window (encoder line: nvenc/amf/qsv/mf, hardware or software).
4. Numbers: viewer stats (`capture_to_encoded`, `capture_to_decoded`, fps, bitrate), Task
   Manager (CPU, GPU Video Encode engine), 30 and 60 fps, static screen then movement.
5. Resolution/scale change (100% -> 150%), monitor unplug/replug, display sleep/wake, a UAC
   prompt (sharing pauses with a message, resumes), lock screen.
6. Input (W2): corners and edges of the viewer surface land on the corners of the monitor on a
   scaled display and with a second monitor on the left; drag, release outside; the four keys
   in PowerPoint; an elevated window (Task Manager "run as administrator") shows the message.
7. W3 (built, steps in HANDOFF): wheel (vertical, horizontal) in a browser and Explorer,
   right click (context menu), middle click (link in a new tab), typing in Notepad with a German
   layout (z/y, umlauts, AltGr `@` `€`), Enter/Backspace/arrows/Ctrl+C/V, nothing stays pressed
   after the viewer disconnects mid-keypress.
8. W4 (built, steps in HANDOFF): pick a monitor (second monitor too) and a window from the
   list, move, resize, minimise, restore and close the window; the yellow border is on the
   window; input lands in the window.
9. W5: Krita with Windows Ink enabled: pressure curve; OneNote; with the setting off, mouse only.
   Cursor as coordinates: shape changes (I-beam, resize).
10. Other: CPU use of the presenter, mDNS name visible from the viewer, manual IP works.

**Question (Q7): which Windows machine/version does Thomas have to test on, and which GPU
(NVIDIA, AMD, Intel)?** The encoder order, the border question and the hardware numbers all
depend on it. Without an answer the plan assumes a Windows 10 22H2 or Windows 11 desktop with
a recent NVIDIA or Intel GPU.

## 12. Phases

Each milestone is a **separate fresh session**, ends green on the gates (`cargo xtask ci`,
`cargo deny`, `cargo audit`) and hands Thomas a checklist. Effort is rough (one session about 3
to 5 hours of agent work; hardware rounds extra). **No release, tag or version bump** unless
the owner says so. Protocol 14 until P15.

| M | Goal | Main files (likely) | Needs Thomas | Protocol |
|---|---|---|---|---|
| **W1** (about 2 to 3 sessions, 900 to 1400 LOC) | **Spike first:** PE-import assertion with a throwaway use of the newer Win32 imports (section 1.1) and an `IsSupported` print in CI. Then **WGC monitor capture + FFmpeg encode to an existing viewer**, mirror only: new crate `mirrorwire-windows` (`sys/` sites 1 to 5, neutral modules), `FrameSource` impl, `PRESENT_AVAILABLE` runtime gate and messages, `EncoderBackend` `Nvenc/Amf/Qsv/MediaFoundation` + Windows `Auto` order + FilmCraft in the zip, no-encoder GUI message, Extend disabled with the message, own monitor list, D15 report with the exact lines, README/docs. | new `crates/mirrorwire-windows/`; `media/src/source/mod.rs`; `media/src/encode/{config,mod,ffmpeg}.rs`; `app/src/gui/` and `presenter/`; `xtask` layers; `.github/workflows/build.yml` (flags, import check) | steps 1 to 5, the numbers (rule 1.7) | **No (14)** |
| **W1b** (optional, about 1 session, 300 to 500 LOC) | GPU `ID3D11VideoProcessor` BGRA -> NV12 with BT.601 limited, only if W1 numbers or 4K say so | `mirrorwire-windows/src/sys/convert.rs` | latency before/after | No |
| **W2 (built 2026-12-04, not run on Windows)** (about 1 session, 350 to 500 LOC) | **Input on protocol 14:** pointer move, left button, the four keys via `SendInput`; coordinate mapping (neutral, tested); UIPI hint message; DPI manifest if needed (section 5.3); `FrameSource::remote_input` channel on a dedicated thread (like `mirrorwire-input` on macOS) | `mirrorwire-windows` (`input.rs`, `coords.rs`), `app/src/presenter/`, `build.rs` | step 6 | **No (14)** |
| **P15** (**part A built 2026-12-05**: proto, net, Linux presenter, desktop viewer, protocol 15; the Windows crate only ignores and logs the new inputs; **part B (protocol 16: `text`, Android gestures/key row/soft keyboard, Linux keysym and Windows `KEYEVENTF_UNICODE` delivery) built 2026-12-05, not run on hardware**; wire design: protocol.md 2a/2b, D29/D30) (shared milestone, **prioritised now, placed right after W2**; about 2 to 3 sessions across crates, the macOS plan's M3 minus the macOS part) | **Protocol 15 on Linux + Windows:** proto variants + tests, Linux presenter portal mapping, desktop viewer and Android viewer, `protocol.md`, `CHANGELOG.md`; the Windows mapping is W3. The macOS presenter ignores the variants until its own later milestone (D28). See the macOS plan M3 for the work list. | `crates/proto`, `crates/net`, `media/src/source/remote.rs`, viewers, docs | Linux part on the T480s | **YES: 14 -> 15** (part B: 15 -> 16) |
| **W3** (about 1 session, after P15 part A, **BUILT 2026-12-05, not run on Windows hardware** (was: next): the wire is fixed, map `Key`/`Scroll`/`Pointer.button` in `input_map.rs`, HID usage -> scan code table, `ReleaseAll` for keys; `key_tap` is the four-key stopgap) | **Protocol 15 on Windows:** wheel, right/middle, arbitrary keys, per the shared wire design (section 6). The proto + Linux + viewers part is **not Windows work**; it is P15 (Q4 answered: now, Linux + Windows) | `mirrorwire-windows/input.rs`, `key_map.rs`; shared: `proto`, `net` tests, `media/source/remote.rs`, viewers, `protocol.md`, `CHANGELOG.md` | step 7 | No (15 from P15) |
| **W4 (BUILT 2026-12-05, not run on Windows hardware)** (about 1.5 sessions, 450 to 700 LOC) | **Window capture + picker** (monitor/window list in the presenter UI, refresh, saved target, "window gone/minimised" message, input mapped to the window rectangle) | `mirrorwire-windows` (`windows.rs`, neutral picker model), `app/src/gui/`, settings | step 8 | No |
| **W5** (about 1.5 sessions, 300 to 450 LOC, plus a half-session spike) | **Krita pressure spike**, then the opt-in setting; **cursor as coordinates** (`GetCursorInfo` polling, cursor image, `CursorEvent`) with the Embedded fallback | `mirrorwire-windows` (`pen.rs`, `cursor.rs`), presenter cursor wiring, GUI | step 9; Krita installed | No (`pressure` exists since protocol 11) |
| **W6** (about 1 session, 200 to 350 LOC of script/CI/docs) | **Packaging, CI, docs:** manifest, README.txt wording, firewall message and command (section 8), `testing.md`, `architecture.md`, `roadmap.md` (item 7 step 3 moved), `CHANGELOG.md`. No release | `.github/workflows/*`, `build.rs`, `README.md`, docs | end-to-end; SmartScreen photo | No |
| **W8** (optional, own milestone, only if the owner wants borderless capture; estimate 2 sessions, 400 to 600 LOC) | **Borderless full-screen via DXGI:** a second `CaptureBackend` (section 3.4) using DXGI Desktop Duplication, monitor only (no window capture), own D15 addendum, the same handoff, a GUI choice "borderless full-screen (no window capture)". | `mirrorwire-windows/src/sys/dxgi.rs`, GUI target picker | latency and border check | No |
| **W7** (optional, 2 sessions, 400 to 600 LOC, only if the W1 numbers fail the latency or IDR gate) | Direct Media Foundation encoder (section 4.3), own D15 report | `mirrorwire-windows/src/sys/mf.rs`, `media/encode` | latency A vs B | No |

Dependencies: W1 before everything; W2 after W1; **P15 after W2, W3 after P15**; W4 after W1
(independent of W2/W3 except the input mapping to a window, done in W4); W5 after W2; W6 after
W1 to W5 (the README parts can be written earlier); W7 any time after the W1 numbers. Rough
total: **8 to 11 sessions** plus hardware rounds with Thomas.

## 13. D28 (DECIDED 2026-12-04)

**D28 is decided and recorded in [decisions.md](decisions.md) (table row and decision-log entry,
owner-authorised). That file is the authority**; the earlier draft that stood here is removed so
the two cannot drift. In short: Windows 10 build 19041 minimum (runtime gate); WGC only in v1
with a backend seam for a later DXGI monitor backend (W8); mirror only, Extend deferred; FFmpeg
encoders nvenc, amf, qsv, `h264_mf`, `libopenh264` (last, patent caveat), FilmCraft; `SendInput`;
protocol 15 now for Linux + Windows (amends D27's order); window capture in v1; Krita test then
opt-in pen pressure; unsigned; contained `unsafe` crate. D16's "presenter later" step started
under D28.

## 14. Owner questions (answered by Thomas, 2026-12-04, except Q7)

| Q | Question | Answer | Recorded in |
|---|---|---|---|
| Q1 | Minimum Windows version for the Presenter | **Windows 10 version 2004 (build 19041)**, runtime gate; viewer minimum unchanged | D28, section 1.1 |
| Q2 | The yellow capture border | **Accepted for now; WGC only in v1.** Owner addition: design a backend seam so DXGI borderless full-screen monitor capture can be added later without restructuring; planned optional **W8**, not implemented | D28, section 3.4 |
| Q3 | Pen pressure | **Krita pressure test in W5** (`InjectSyntheticPointerInput`), then **opt-in, off by default**, if it works | D28, section 5.4 |
| Q4 | Protocol 15 timing | **YES, now, for Linux + Windows** (shared milestone **P15**, after W2); macOS follows later, ignores the variants until then. **Amends D27** | D28, D27 note, section 6 |
| Q5 | Window capture in v1 | **Yes**, own list/picker, not `GraphicsCapturePicker` (W4) | D28, section 3.3 |
| Q6 | Signing | **Stay unsigned, accept SmartScreen.** Nothing is bought | D28, section 10 |
| Q7 | Test machine | **Unknown; Thomas will tell later. Open, does not block** (assumed meanwhile: Windows 10 22H2 or 11 with NVIDIA or Intel) | |
| Q8 | Extend | **DEFERRED, not never:** IddCx needs admin install and signing (conflicts with D1 today); revisit later; mirror-only until then | D28, section 7 |
| Q9 | `libopenh264` | **Used as the LAST hardware-less fallback** (nvenc, amf, qsv, h264_mf, libopenh264, FilmCraft); patent caveat documented; README/licence note when it ships | D28, section 4.2 |
