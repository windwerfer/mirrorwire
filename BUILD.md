# Building, running and development

Everything that used to sit in the middle of the README: how MirrorWire works inside, the
repository layout, building from source, command-line options, the usage details of the apps,
testing, status and known limitations. The short overview is in [README.md](README.md).

## How it works

Low-latency screen mirroring over a LAN, written in Rust. One binary (`mirrorwire`) runs in
**presenter** mode (captures and encodes the screen) or **viewer** mode
(receives, decodes and shows it).

- Capture: xdg-desktop-portal ScreenCast + PipeWire. No root, no `setcap`,
  works in a Flatpak sandbox. The portal restore token is saved, so the
  "share screen" dialog appears only once.
- Encode: H.264 through FFmpeg with low-latency settings (no B-frames, no
  lookahead, IDR on demand, optional intra refresh, High profile). The default
  output size is the native capture size (the portal's 1920×1080 is no longer
  scaled to 2000×1000). Default rate control is 40 Mbit/s CBR with a 2-second
  VBV, using wall-clock PTS so a static desktop still gets enough bits per
  frame. CQP/ICQ and a live bitrate control are available. VAAPI is tried first on
  Linux, VideoToolbox on macOS, and x264 (`ultrafast` + `zerolatency`) is the fallback.
  Colour conversion (BGRx→NV12) uses VAAPI VPP (`hwupload` + `scale_vaapi`) when
  present, otherwise CPU swscale.
- Transport: QUIC (`quinn`). Video goes as unreliable datagrams (frames are
  fragmented, reassembled, and loss is detected per frame). A reliable control
  stream carries hello/pairing, keyframe requests, and clock pings.
- Security: each install generates a self-signed certificate once. The viewer
  pins the presenter's SHA-256 fingerprint (from the QR code or mDNS). The
  presenter only streams to viewers that have shown the pairing code once; it
  remembers their certificate after that (`paired_viewers.json`).
- Discovery: mDNS (`_mirrorwire._udp.local.`) plus a QR code with a
  `mirrorwire://ip:port?fp=…&code=…&name=…` URI.
- Viewer UI: eframe/egui on wgpu (Metal on macOS, Vulkan/GL on Linux), with a list
  of discovered presenters, a box to paste a URI, the video, and a stats overlay.

## Android build

`packaging/android/build-apk.sh` builds the APK reproducibly (pinned toolchain,
versionCode from the version: 0.3.0 is 3000). F-Droid and IzzyOnDroid notes:
[packaging/fdroid/README.md](packaging/fdroid/README.md).

## Layout

```
crates/
  mirrorwire-proto   wire format: datagram fragmentation/reassembly, control messages,
                 clock-offset estimation, latency statistics (no I/O)
  mirrorwire-media   frame sources (test pattern, portal/PipeWire), H.264 encoder and
                 decoder (FFmpeg, VAAPI/VideoToolbox/x264), capture->encode pipeline
                 and the VideoSink trait
  mirrorwire-net     identity/certificates, pinned TLS, QUIC presenter/viewer sessions,
                 mDNS, QR/URI pairing
  mirrorwire-app     the `mirrorwire` binary: CLI, presenter, headless viewer, egui viewer
scripts/
  loopback-test.sh   test pattern -> QUIC -> headless viewer on localhost
  android-wifi-run.sh  test pattern -> real Wi-Fi -> Android viewer via adb (one run)
  run-stats.py       one summary row per presenter log (video, cuts, queue, loss)
packaging/
  build-ffmpeg.sh    minimal static FFmpeg (+ x264 on Linux) used by all release builds
  macos/             .app bundling and UDZO DMG (Info.plist, icon, ad-hoc signing)
  flatpak/           Flatpak manifest
  appimage/          AppImage packaging (linuxdeploy)
  linux/, icons/     desktop entry, AppStream metainfo, icon
.github/workflows/
  ci.yml             clippy, unit tests, loopback test, supply-chain audit, SonarCloud
  audit.yml          cargo audit and cargo-deny (also a weekly scheduled run)
  sonarcloud.yml     CI SonarCloud scan (clippy report + lcov); also called from Build on tags
  codeql.yml         GitHub CodeQL (Rust + Actions); also called from Build on tags
  build.yml          macOS universal DMG, Flatpak, AppImage, APK; Release on v* tags
.github/dependabot.yml  weekly updates for Actions SHA pins and Cargo
```

## Using the apps

**Android viewer.** Install the APK, open MirrorWire, and either tap a presenter in the
list (same Wi-Fi), type the 6-digit pairing code on the keypad the first time, or scan the
presenter's QR code with the phone's camera app: the `mirrorwire://` link opens MirrorWire
and connects. Over the video, the top-right corner always shows three icons: the menu
(☰), **Pen** and **Disconnect**. The menu has Pen, PowerPoint mode (the Previous / Next /
Click / Escape row at the bottom, on by default), **Show statistics** (on by default), the two
no-video modes and a **Minimum bitrate** slider
(see the desktop viewer below). **Pen only (ignore fingers)** (off by default): with Pen on,
only the stylus draws; a finger or a resting palm is ignored (the corner icons and the open menu
still take a finger). PowerPoint mode, Show statistics, Pen only and Minimum bitrate are saved in
`settings.json` for the next start; Pen and the no-video modes start off every time. Outside pen mode, a tap on the video also hides or shows
the stats and the row. In pen mode the viewer draws its own pen dot at the stylus at once (the presenter's cursor, dimmed, follows later). Warnings about a stalled or stale picture stay visible either way. The stats say
which decoder the phone uses (`hardware decoder …`, or `SOFTWARE decoder FilmCraft (pure Rust)`
when no hardware decoder works, with the reason a hardware one was skipped, and `GPU output` or `CPU copy` for how pictures reach the screen),
the decode time, and `in / decoded / shown fps`; if the picture
stops while frames still arrive, a red line names the stuck step. The switch
**Software decoder (FilmCraft)** in Settings (⚙, top right of the home screen) skips the hardware decoder, for comparison. Logs:
`adb logcat -s mirrorwire`.

Launching the app without arguments opens a start screen with **Present this screen**
and **View**. Present starts capture and the pairing window (Linux, and macOS 12.3 or newer; below that
the button is disabled with a message and the Mac is a viewer only). The presenter window shows the pairing
code and QR, the viewer status, a short firewall note, a live quality panel (bitrate,
CBR/VBR/CQP/ICQ, keyint) and a collapsed **Details** section (encoder, capture path,
FEC, frame rate, connection attempts); the window scrolls on small screens. The default port is
UDP 47800; it can be changed in Settings (⚙, top right of the start screen; saved for next time), with
`--port`, or with `MIRRORWIRE_PORT`. The mDNS announcement and the QR/link already
include the port, so the viewer finds it automatically. Settings also has
**Use the FilmCraft encoder** (saved in `settings.json`): the presenter
then starts with FilmCraft instead of VAAPI/x264. It is always on, and greyed out, in a
build without FFmpeg. Settings › **Debug** (off by default) adds a **Hardware tests** button at the bottom of the
start screen: the owner's checklist from `docs/agents/hardware-tests.md`, filtered to this OS,
with results saved in `hardware-tests.json` in the config directory. Firewall handling is described
under [Firewall](README.md#firewall). **View** lists
presenters and, while connecting, a staged status (handshake, certificate, pairing,
first frame) plus a copyable log. After a timeout it shows the same short firewall
guide. The CLI subcommands (`present`, `view`,
`discover`) still work, including headless tests.

The presenter shows its **Capture path**: `dmabuf-zero-copy` (compositor GPU buffer
straight into the VAAPI encoder, no CPU copy) or `shm+upload (…)` (shared memory, with
the reason DMA-BUF was turned off), plus the real capture fps and the repeats sent while
the screen is still. Both windows show the window system in the footer
(`Wayland (native)` or `X11 via XWayland`); Linux is Wayland-first. **Copy** buttons use
the Wayland clipboard (the text stays selectable if pasting fails).

Logs are written to `~/Library/Logs/MirrorWire/mirrorwire.log` on macOS and to
`$XDG_STATE_HOME/mirrorwire/mirrorwire.log` on Linux (under
`~/.var/app/io.github.windwerfer.MirrorWire/` for the Flatpak). The path is shown
in the window, with a **Copy log** button.

**Renderer.** The viewer uses wgpu (Metal on macOS, Vulkan/GL on Linux) by default,
except on macOS x86_64, where it uses OpenGL (`glow`) because older Intel Macs have
no Metal. If wgpu fails to start, the app retries with OpenGL. Override with
`--renderer gl|wgpu|auto` or `MIRRORWIRE_RENDERER`. Video is converted YUV→RGBA on
the CPU (swscale) before it is uploaded as an egui texture, so the OpenGL path does
not need a wgpu shader. Hardware H.264 decode (on by default; the View checkbox or
`--software-decode` turns it off) uses VideoToolbox or VAAPI when present, and falls back
to software with a log line if the device is missing or later fails. The software decoder is FilmCraft's pure-Rust
decoder on Linux and Windows and FFmpeg on macOS; `--software-decoder ffmpeg|filmcraft`
overrides it (on a fast desktop FFmpeg's is ~3× quicker, FilmCraft has no SIMD yet).

The presenter can also be started from a terminal:

```sh
flatpak run io.github.windwerfer.MirrorWire present     # Flatpak
./MirrorWire-x86_64.AppImage present                     # AppImage
/Applications/MirrorWire.app/Contents/MacOS/mirrorwire view   # Mac viewer from a terminal
```

**Flatpak permissions:** `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc`
(for X11 only), `--share=network` (QUIC and mDNS), `--device=dri` (VAAPI and GPU
rendering), `--system-talk-name=org.fedoraproject.FirewallD1` (so the presenter
can see whether firewalld runs and, only after you click **Open port for me…**, ask it
to open the UDP port; that click shows one password dialog),
`--system-talk-name=org.freedesktop.NetworkManager` (Wi-Fi Direct for **View your Android
device (Miracast-compatible)**: find the device, create a temporary connection, remove it
again; NetworkManager's own Polkit rules apply), and
`--system-talk-name=org.freedesktop.hostname1` (read-only: the pretty and static hostname,
to show the name Android lists for this computer on that screen).
There is no host filesystem access. Screen capture goes through the
ScreenCast portal, which needs no extra permission. Settings live in
`~/.var/app/io.github.windwerfer.MirrorWire/config/mirrorwire`. The optional pen pressure
(below) is **not** a manifest permission: it needs `/dev/uinput`, which the sandbox only
shows after you add `flatpak override --user --device=all io.github.windwerfer.MirrorWire`
yourself (the app shows the command and how to undo it).

`mirrorwire-media` does not depend on `mirrorwire-net`. The presenter pushes encoded frames
into a `VideoSink`; the QUIC transport is one implementation, and a Miracast/RTSP
sink can be added next to it later.

## Build and run: presenter on Fedora KDE (Wayland)

```sh
# Full FFmpeg and Intel's VAAPI driver come from RPM Fusion (Fedora's ffmpeg-free lacks H.264 encoding)
sudo dnf install https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm
sudo dnf swap ffmpeg-free ffmpeg --allowerasing
sudo dnf swap libva-intel-media-driver intel-media-driver --allowerasing
sudo dnf install ffmpeg-devel clang clang-devel pkgconf pipewire-devel libva-devel \
    dbus-devel libxkbcommon-devel wayland-devel libva-utils
vainfo | grep -i enc          # expect H264 VAEntrypointEncSlice lines

curl https://sh.rustup.rs -sSf | sh     # if Rust is not installed yet
cargo build --release
./target/release/mirrorwire present          # portal dialog appears once, then a QR code
```

Useful presenter options: `--fps 30|60|max` (frame-rate cap asked of the compositor; default
60, `max` = the display refresh rate; also `MIRRORWIRE_FPS`), `--mode mirror|extend` (extend = a virtual monitor, if the desktop offers one; also `MIRRORWIRE_MODE`), `--cursor separate|embedded|hidden`
(default `separate`, also `MIRRORWIRE_CURSOR`), `--fec auto|off|20` (forward error
correction, default `auto`; also `MIRRORWIRE_FEC`), `--adaptive-bitrate on|off` (default on;
also `MIRRORWIRE_ADAPTIVE_BITRATE`), `--bitrate-kbps 40000` (or `--bitrate-mbps 40`; the maximum when adaptive),
`--rc auto|cbr|vbr|cqp|icq` (cqp/icq hold a fixed quality: the adaptive bitrate does not change
the encoder's rate in those modes), `--qp 18`, `--keyint` (frames; 0 = 10 s),
`--encoder auto|vaapi|x264|filmcraft`, `--intra-refresh`, `--source test`, `--no-pairing`,
`--port` (or `MIRRORWIRE_PORT`; the GUI also saves the port in `settings.json`),
`--no-dmabuf` (capture through shared memory instead of zero-copy GPU buffers).
`filmcraft` is an optional pure-Rust H.264 encoder for comparison (built into the Flatpak
and AppImage; from source add `--features filmcraft`). It does not scale: omit `--size`. A build without FFmpeg (`--no-default-features --features gui,filmcraft`) has only this encoder and FilmCraft's decoder. It can also be switched live in the
presenter window under Quality › Encoder, or chosen for every start in Settings (⚙ on the
start screen) (useful when the default encoder fails before the presenter window opens). FFmpeg (VAAPI, then x264) stays the default.
The default size is the native capture. `--size 1920x1080` (or `--width` / `--height`)
overrides it and scales.

**Cursor as coordinates.** With `--cursor separate` (the default) the compositor leaves the
mouse cursor out of the video and reports its position and shape separately; the presenter
sends each move as a tiny datagram, and the viewer draws the cursor itself on top of the
video. The cursor then moves as fast as the network allows instead of waiting for the next
encoded frame. No extra permission is needed anywhere: the viewer only draws inside its own
window. It falls back to `embedded` (cursor drawn into the video, the old way) when the
screen-cast portal offers no metadata cursor.
The presenter window shows the active mode under *Cursor*; the viewer overlay shows
`cursor separate (N updates/s)` or `cursor embedded (in video)`. Cursor and *Max fps* can be
changed in the presenter's Quality panel (saved in `settings.json`; the capture restarts
without a dialog). Typing still goes through the video, so only 60 fps helps there.

**Forward error correction.** Video packets carry Reed-Solomon parity, so a frame survives a
few lost Wi-Fi packets without waiting for a keyframe. The viewer rebuilds a frame as soon as
enough packets of it have arrived, with no round trip. With `--fec auto` (the default) parity is
10 % of a delta frame's packets and 25 % of a keyframe's at no loss, and rises with the loss the
viewer reports, and further while frames still can't be rebuilt (bursts; up to 35 % and 60 %). `--fec 20` fixes it at 20 % (30 % for keyframes); `--fec off`
sends no parity. Parity is paid from the bitrate (the encoder gets the rest).
FEC can be changed live in the presenter's Quality panel (saved in `settings.json`). The presenter
window shows `FEC: auto · parity +N% delta / +M% keyframes · viewer loss … · rebuilt … packets/s ·
unrecoverable frames …`; the viewer overlay shows `fec +N%  rebuilt N/s  loss N%  unrecoverable frames N`,
and with a current viewer `queue N ms (max N, +N ms/s)`: how long video packets waited in a queue
on the way (Wi-Fi, router), and whether that queue is growing.

**Adaptive bitrate** (default on; `--adaptive-bitrate on|off`, `MIRRORWIRE_ADAPTIVE_BITRATE`,
a checkbox in the Quality panel, saved in `settings.json`). The bitrate setting is the maximum.
The viewer measures how long video packets wait in a queue on the way; when that queue starts
to build (before packets are lost), the presenter lowers the rate (down to 3 Mbit/s). Loss
while the queue stays flat is random Wi-Fi loss: FEC covers it and the rate stays; heavy loss (or the presenter's own send queue filling up)
also lowers it. On a clean link the rate rises again slowly. A new viewer starts at 10 Mbit/s and the rate grows quickly (×1.25 per second)
until the link pushes back, and it only grows while the stream actually uses it, so a quiet
screen does not leave a budget the link can't carry. A viewer that reconnects within 10 minutes
over the same path (same viewer certificate, same address) and whose link failed before starts
at the rate it left with, at most 60 % of what failed, instead of 10 Mbit/s: a slow link is not
overrun at connect, and the old limit is approached slowly. This is kept in memory only; Stop
in the presenter forgets it. The window then shows `resumed: this link failed at X Mbit/s last
time` until the first cut. Near the rate where the link failed last, the rate first rises by
extra FEC parity only (up to 3 % above the video) and the video follows after 3 s without loss
or a queue; the window shows `probing: +X Mbit/s extra parity before more video` meanwhile. If
the link can't carry the step, the loss lands on a stream with more parity and a video that
already fit. FEC parity is counted inside that budget, so more parity never pushes the
stream above what the link can carry. x264 changes rate without a keyframe; VAAPI has to be
reopened (one keyframe): a lower rate at most every second, a higher one at most every 5 s.
Keyframes (2–5 normal frames) are not sent in one burst but spread over up to 100 ms at a
little above the budget, so a router or USB link with a small buffer does not drop their tail
(which froze the picture until the next keyframe got through). The viewer asks for a 4 MB UDP receive
buffer (the kernel may grant less: `net.core.rmem_max`), because a fast link such as USB
tethering or Ethernet delivers a keyframe within milliseconds and the 224 KB default on Android
overflowed, which the presenter read as congestion. If the viewer sends nothing for 1.5 s (it
pings every 250 ms; an Android app that is killed sends no goodbye), the presenter pauses the
video and the window says `The viewer has not responded for N s`; the next message from the
viewer gets a keyframe, and after 10 s of silence the connection ends. The presenter window shows
`Bitrate: target X of max Y Mbit/s (adaptive)`. After a cut it adds why, e.g.
`last cut: queue 64 ms (max 112, +121 ms/s)`, `loss 5.2 % (background 1.8 %)` or
`send queue full, 3 frames dropped`, and the status line shows the viewer's latest `viewer queue …`; the log has one
`adaptive bitrate: cut …` line per cut. x264 no longer pads frames to the bitrate
(`nal-hrd=cbr` filler is gone), so a simple screen sends less than the setting.

## Pen pressure (optional, Linux presenter)

Off by default. The RemoteDesktop portal has no pen device, so the normal **Pen** mode is a
plain pointer without pressure. For drawing apps such as Krita, the presenter can instead
create a virtual tablet ("MirrorWire virtual pen") through the kernel's uinput
(decision D26). On the presenter screen, open **Pen pressure** and click **Check pen pressure
support on my system**: it tries to open `/dev/uinput` for writing (no root, no prompt). Only
when that passes can you tick **Enable pen pressure** (saved in `settings.json`).

If the check fails, the window shows the commands to copy. For native builds and the AppImage:

```sh
echo 'KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput"' | sudo tee /etc/udev/rules.d/70-mirrorwire-uinput.rules
sudo udevadm control --reload
sudo udevadm trigger --action=change --sysname-match=uinput
```

(`sudo modprobe uinput` and `/etc/modules-load.d/mirrorwire-uinput.conf` are added when the
module is missing.) The Flatpak additionally needs
`flatpak override --user --device=all io.github.windwerfer.MirrorWire` and a restart; Flatpak
has no permission for `/dev/uinput` alone.

**Warning:** the permission is not limited to MirrorWire. Every program running as your user
can then create virtual input devices, including keyboards and mice, so it could type or click
for you. In the Flatpak, `--device=all` also opens your other devices (e.g. webcams) to
MirrorWire. Only do this on a computer you trust. **Undo:**
`sudo rm -f /etc/udev/rules.d/70-mirrorwire-uinput.rules`, then the two `udevadm` commands
above, and `flatpak override --user --reset io.github.windwerfer.MirrorWire` (or
`--nodevice=all`). The viewer sends the pressure its pen or touch screen reports (protocol 11);
a mouse sends none, which the virtual pen treats as full pressure. With several screens, map
"MirrorWire virtual pen" to the shared screen in the desktop's tablet settings. Untested on
hardware so far.

## Presenter on macOS (12.3 or newer, mirror only)

The macOS app can also present: it captures the main display with ScreenCaptureKit and encodes
with VideoToolbox (hardware, then Apple's software encoder, then the pure-Rust FilmCraft
encoder). Needs **macOS 12.3 or newer**; on older systems (10.13 / 11 / 12.0 to 12.2) the same
app starts as a viewer and the Presenter button says so.

- **Screen Recording permission:** the first Presenter press shows the system alert. Switch
  MirrorWire on in System Settings > Privacy & Security > Screen Recording, then **quit and
  reopen** MirrorWire (macOS applies the grant only to a process that starts afterwards). The
  window shows this text until it works. Because the app is ad-hoc signed (D9), an update can
  ask again.
- **Mirror only:** Extend is disabled (there is no public API for a virtual display).
- **Picture size:** ScreenCaptureKit scales the display to at most 2560x1440 (same aspect), so
  a 5K iMac does not copy 59 MB per frame. The cursor is drawn into the video by default on macOS
  (`--cursor embedded`; a separate cursor comes in a later milestone). No window capture yet.
- **Pen and remote keys (Accessibility permission):** when a viewer switches **Pen** on (or taps
  a remote key), MirrorWire asks for the **Accessibility** permission, never at startup. Switch
  MirrorWire on in System Settings > Privacy & Security > Accessibility; if input still does not
  arrive, quit and reopen MirrorWire. Until then pen and key input is dropped (video is
  unaffected) and the presenter window says so. An ad-hoc signed update can reset the grant.
  Supported now: pointer move, left click and drag, and the four remote keys (Right, Left,
  Space, Escape) on the captured display; scroll, right click and arbitrary keys come with
  protocol 15 (M3). Pressure is not sent on macOS.
- Not built here: nothing in this section has run on a Mac yet; see HANDOFF.md for the test
  steps and `docs/agents/macos-presenter-plan.md` for the plan.

## Build and run: viewer on macOS

```sh
brew install ffmpeg pkg-config
curl https://sh.rustup.rs -sSf | sh
cargo build --release -p mirrorwire-app --no-default-features --features gui
./target/release/mirrorwire view              # pick a discovered presenter, enter pairing code once
./target/release/mirrorwire view 'mirrorwire://192.168.1.20:47800?fp=…&code=…'
```

The viewer defaults to hardware decode (VideoToolbox on macOS, VAAPI on Linux) and falls
back to software (`--software-decode` forces it). A 2011 HD 6770M on
OCLP may not expose VT H.264. The OpenGL (glow) path converts YUV→RGB in a
shader instead of CPU swscale. On an old Intel Mac without Metal, the viewer defaults to OpenGL;
`--renderer wgpu` tries Metal first.
 The top-right corner of the video always shows three icons, the same as on Android:
the menu (☰), **Pen** and **Disconnect**. The menu holds Pen, PowerPoint mode, Show
statistics, **Wacom pen (no video)** (an empty surface in the presenter's aspect ratio stands for its whole screen; the pen is on), **PowerPoint remote only (no video)** (four large remote buttons; in both no-video modes the presenter encodes and sends no video until you switch back), 1:1 pixel-exact display, Fullscreen and a **Minimum bitrate** slider (Esc or a click outside closes it). The slider goes from **Auto** (the presenter's adaptive bitrate decides alone, down to 3 Mbit/s) to the presenter's bitrate setting: the adaptive bitrate never cuts below the chosen value, for a sharper picture when it is too careful on your Wi-Fi; set it too high for the network and you get stutter and lost frames instead. It is saved in `settings.json` (`min_bitrate_kbps`) and sent again after every reconnect; the presenter window's bitrate line shows `viewer minimum N Mbit/s`. No effect when the presenter's adaptive bitrate is off. Keys in
the viewer: `F` or double-click (not in pen mode)
for fullscreen, `S` toggles stats (on by default; the choice is saved in `settings.json`), `R` toggles PowerPoint mode, the presenter-remote buttons (Previous / Next / Click / Escape: the Linux presenter taps Left / Right / Space / Esc through the RemoteDesktop portal and asks for keyboard permission on the first tap). PowerPoint mode, Show statistics, 1:1 pixel-exact display, Fullscreen (entered again when the next video starts) and Minimum bitrate are saved in `settings.json` for the next start; Pen and the two no-video modes start off every time, since they act on the presenter. The **Pen** icon turns your pen, finger or mouse into the presenter's pointer (press = left button, drag = drag; Mirror and Extend: the presenter starts with screen sharing only; when the viewer switches its pen on, the presenter reopens the capture as one portal session with keyboard and pointer, so the desktop asks for that permission only then, and the presenter window shows a dialog meanwhile (the picture pauses for a moment); if that combined session is refused, pen/touch falls back to a separate session and works in Mirror mode only; input never holds up the video). Tick "Allow restoring" in KDE's dialog to be asked only once: later starts then include the pen without a dialog, and the **pencil** next to the Presenter button on the start screen turns green; click it for details and **Forget the pen and keys permission** (deletes MirrorWire's restore tokens; the portal has no call to revoke the desktop's own record), `1` toggles 1:1 pixel-exact display (nearest
neighbour, one stream pixel = one framebuffer pixel, taking `pixels_per_point`
into account), `Esc` disconnects (or only closes the menu when it is open). The stats overlay shows native resolution,
source fps (portal may send only damage, so this can be well below the configured
fps), bitrate, decode time, and the window/texture scale factor. The video texture
is the stream's native size; fit-to-window uses linear filtering.

4:4:4 chroma is not used: Intel UHD 620 VAAPI and VideoToolbox H.264 decode are
4:2:0-only, so a 4:4:4 encode would not decode in hardware on the iMac.

Homebrew only supports
recent macOS versions; on an older Mac, build FFmpeg from MacPorts instead and
point `PKG_CONFIG_PATH` at it.

## Testing without a screen

```sh
scripts/loopback-test.sh 10 --encoder x264            # 10 s, native test pattern 1920x1080@60, 40 Mbit/s
scripts/loopback-test.sh 10 --intra-refresh -- --simulate-loss 0.5
scripts/loopback-test.sh 10 --encoder x264 --fec auto -- --simulate-loss 5 --simulate-burst 4
MIRRORWIRE_FEATURES=filmcraft scripts/loopback-test.sh 10 --encoder filmcraft
mirrorwire view --headless --duration 10 '<uri>'          # against a real presenter
mirrorwire discover                                       # list presenters via mDNS
```

The test pattern writes its frame number into the image as black/white blocks.
The viewer reads them back from the decoded picture and counts mismatches. That
proves the frame decoded is the frame sent.

Latency stages reported (ms, mean/p50/p95/max):
`capture_to_encoded` (presenter: capture, colour conversion, encode),
`encoded_to_sent`, `network` (clock-offset corrected), `reassembly`, `decode`,
`convert` (YUV->RGBA, GUI only) and `capture_to_decoded` end to end. The GUI
overlay also shows capture->texture.

Hostile-input checks: a nightly CI job (`fuzz.yml`) runs the media tests under AddressSanitizer
and short `cargo-fuzz` runs of the H.264 decoder and the wire parsers (`fuzz/`, outside the
workspace). Nightly Rust is used only there; everything else, including releases, is stable.

## Status

Tested on a Debian 13 VM (8 vCPU Xeon, no GPU), loopback (x264 software):

| run | fps | bitrate | capture_to_encoded mean / p95 | capture->decoded mean / p95 | network mean | lost |
|---|---|---|---|---|---|---|
| before: 2000×1000@60, 20 Mbit/s cap, 8 s | 59.9 | 14.35 Mbit/s | 6.04 / 6.30 ms | 7.03 / 7.44 ms | 0.23 ms | 0 |
| after: 1920×1080@60, 40 Mbit/s CBR, 8 s | 59.9 | 37.42 Mbit/s | 6.79 / 8.36 ms | 8.20 / 9.77 ms | 0.29 ms | 0 |

Most of the time is x264 software encoding on the VM CPU. Network plus reassembly
on loopback is about 0.4 ms, decode about 0.9 ms. On real hardware (T480s VAAPI
presenter, 2011 iMac viewer) the picture was previously scaled from a 1920×1080
portal to 2000×1000 (wrong aspect, blur) and the bitrate collapsed to ~2.3 Mbit/s
when the portal only sent 6.8 fps, because PTS advanced by 1/60 s per frame.

| part | state |
|---|---|
| proto (fragmentation, reassembly, loss detection, clock sync) | unit-tested, loopback-tested |
| x264 encode, software H.264 decode, RGBA conversion | loopback-tested |
| QUIC datagram transport, control stream, keyframe recovery | loopback-tested, including simulated loss |
| Forward error correction (Reed-Solomon, adaptive) | unit-tested, loopback-tested with simulated random and bursty loss; not tried on real Wi-Fi |
| pinned TLS, pairing code, paired-viewer memory | tested: wrong fingerprint and missing code are rejected |
| mDNS announce/browse | tested on one host |
| egui viewer | runs on the VM (llvmpipe, X11) and on a 2011 iMac (OpenGL / glow, macOS 15 via OCLP) |
| portal + PipeWire capture | tested on Fedora KDE (T480s, 1920×1080), shared memory; DMA-BUF zero-copy built, untested on hardware |
| VAAPI encode | tested on T480s UHD 620 (`h264_vaapi`); default is now 40 Mbit/s CBR, High profile, native size |
| VAAPI decode | compiles, unused on the iMac (software H.264 there) |
| VideoToolbox encode/decode, macOS build | software H.264 decode works on the 2011 iMac |
| Flatpak, AppImage, macOS .app / DMG builds | built in CI; Flatpak presenter and Intel DMG viewer start on the real machines |
| camera QR scanning | Linux desktop viewer: "Scan QR with camera" button (portal + PipeWire); not yet run on a real camera |
| Android viewer (APK) | built: arm64-v8a, Android 8+, MediaCodec decode (hardware first). First phone test froze after one picture; fixed, emulator-tested, device retest pending |
| Android screen in the viewer (Miracast-compatible) | Start screen button "View your Android device (Miracast-compatible)" (or `mirrorwire view --miracast [--miracast-peer NAME]`); on by default in Linux builds (feature `miracast`). Supports the Miracast™ protocol (not Wi-Fi Alliance certified). Miracast is a trademark of Wi-Fi Alliance. (Linux, NetworkManager Wi-Fi Direct, no root). An Android "Wireless display"/Cast source shows in the normal video view, decoded by the app's decoder at the size from the stream's SPS. The screen shows the name Android most likely lists for this computer (estimated from the hostname); when none is set, an ℹ explains how to set one with `hostnamectl`. Localhost end-to-end test with real H.264 (FilmCraft) passes; the T480s + TB336FU sink path is hardware-tested in the demo binary; details in [docs/agents/miracast.md](docs/agents/miracast.md) |
| Android presenter | later (MediaProjection) |
| Browser viewer (WebAssembly) | planned (WebTransport + WebCodecs); details in [docs/agents/roadmap.md](docs/agents/roadmap.md) |
| Phone/tablet as input device (remote, pointer, drawing, touchpad, pen tablet) | idea, parked until mirroring is solid and a UI sketch arrives; see [docs/agents/roadmap.md](docs/agents/roadmap.md#future-phonetablet-as-input-device) |

## Known limitations and next steps

1. Re-test on the T480s + iMac after this quality/diagnostics build (40 Mbit/s,
   native 1920×1080, firewall hint, GPU convert when VPP is in the runtime).
2. Forward error correction (Reed-Solomon parity per frame) so single packet
   losses on Wi-Fi do not cost a keyframe or artifacts.
3. Zero-copy on the viewer: VideoToolbox -> texture, YUV->RGB in a wgpu shader
   (the presenter's PipeWire DMA-BUF -> VAAPI path is built; the presenter shows
   "Capture path: dmabuf-zero-copy" when it is active).
4. Adaptive bitrate: built (AIMD on queueing delay and loss, FEC inside the budget); tune on real Wi-Fi.
5. Vendor cargo sources (flatpak-cargo-generator) for a Flathub submission; notarized Mac builds.
6. QR scanning with the viewer's camera, virtual-monitor (extend) mode via portal.
7. Optional Miracast sink as a second `VideoSink`.
8. The Android APK is a viewer only, signed with the release key (a build without the CI secrets uses a throwaway debug key: uninstall the old
   one before installing a newer build). No browser viewer yet.
