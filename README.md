# MirrorWire

<p>
  <a href="https://github.com/windwerfer/mirrorwire/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/windwerfer/mirrorwire/actions/workflows/ci.yml/badge.svg?branch=main&style=flat-square"></a>
  <a href="https://github.com/windwerfer/mirrorwire/actions/workflows/build.yml"><img alt="Build" src="https://github.com/windwerfer/mirrorwire/actions/workflows/build.yml/badge.svg?branch=main&style=flat-square"></a>
  <a href="#license"><img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue?style=flat-square"></a>
  <br>
  <a href="https://sonarcloud.io/project/overview?id=windwerfer_mirrorwire"><img alt="Scanned by SonarCloud" src="https://img.shields.io/badge/Scanned_by-SonarCloud-4b9fd5?style=flat-square&logo=sonarqubecloud&logoColor=white"></a>
  <a href="https://sonarcloud.io/summary/new_code?id=windwerfer_mirrorwire"><img alt="Quality Gate Status" src="https://sonarcloud.io/api/project_badges/measure?project=windwerfer_mirrorwire&metric=alert_status"></a>
  <a href="https://github.com/windwerfer/mirrorwire/security/code-scanning"><img alt="CodeQL" src="https://github.com/windwerfer/mirrorwire/actions/workflows/codeql.yml/badge.svg?branch=main&style=flat-square"></a>
</p>

**MirrorWire** puts one computer's screen on another device over your local network, with low
latency and no special privileges. It is one Rust binary that runs as **presenter** (captures and
encodes) or **viewer** (receives and shows), plus an Android viewer app.

<p align="center">
  <img src="docs/images/mirror.jpg" alt="Sketch: a laptop on a desk streams its screen over a dashed line to a tablet held by a person relaxing on a couch" width="48%">
  <img src="docs/images/pen.jpg" alt="Sketch: a person draws a spiral with a pen on a tablet and the same spiral appears in the drawing program on a laptop" width="48%">
</p>
<p align="center"><sub>Illustrations (AI-generated sketches, not screenshots).</sub></p>

<table>
<tr>
<td width="33%" valign="top">

### Mirror or extend

Show your Linux desktop on a Mac, an Android phone or tablet, or another Linux machine over
Wi-Fi, Ethernet or USB networking. **Mirror** shows the same screen; **Extend** asks the desktop
for a virtual monitor, if it offers one.

</td>
<td width="33%" valign="top">

### Pen and presenter remote

Turn the viewer's pen, finger or mouse into the presenter's pointer, optionally with pen
pressure for drawing programs (Linux presenter). **Pen only** ignores fingers and palms. A
no-video **Wacom pen** mode and a slide remote (Previous / Next) are included. With **Pen** on, the
desktop viewer also sends the **wheel/touchpad scroll, right and middle clicks and the keyboard**
(any key, layout independent) to a Linux presenter (protocol 16; Windows and macOS presenters map
them in later steps). The Android viewer adds two-finger scrolling, long press = right click, a key
row and the soft keyboard (typed characters go as `text`, protocol 16; not yet verified on a phone).
Keys the desktop grabs (Super, Alt+Tab) are not forwarded.

</td>
<td width="33%" valign="top">

### Low latency, encrypted

Capture through the desktop portal and PipeWire (no root, works in a Flatpak). H.264 over QUIC
datagrams with forward error correction and adaptive bitrate; hardware encode and decode where
available. TLS 1.3 with a pinned certificate and a one-time pairing code.

</td>
</tr>
</table>

## More features

- **Discovery and pairing:** mDNS plus a QR code or `mirrorwire://` link; pair once with a
  6-digit code, the presenter remembers the viewer's certificate.
- **Platforms:** presenter on Linux (Wayland-first; Flatpak and AppImage) and on **macOS 12.3+**
  (mirror only; pen pointer, left click and the four remote keys need the Accessibility
  permission; new and not yet tested on a Mac) and, in an early form, on **Windows 10 2004
  (build 19041) or newer** (one monitor or one window, picked from a list in the presenter
  window, via Windows.Graphics.Capture, mirror only, yellow border while sharing; pen
  pointer, clicks, scroll and keys work except into windows running as
  administrator, and with a shared window they act on the screen where the window is; built in CI, not yet tested on a real Windows PC). Viewer on Linux,
  macOS 10.13+ (Intel and Apple Silicon), Windows 10 (zip from the Build workflow) and Android 8+
  (arm64). A browser viewer is planned.
- **Cursor as coordinates:** the cursor is sent separately and drawn by the viewer, so it moves
  faster than the video; in pen mode the viewer also draws its own pen dot at once.
- **No-video modes:** Wacom pen and PowerPoint-remote-only, where the presenter sends no video.
- **Minimum bitrate:** a viewer slider for a sharper picture when adaptive bitrate is too careful.
- **Reconnect:** a viewer that comes back stays paired, and its pen mode and minimum bitrate are sent again.
- **Android screen as a source (Miracast-compatible):** view an Android "Wireless display" cast on
  the Linux desktop (Wi-Fi Direct through NetworkManager; not Wi-Fi Alliance certified).
- **FilmCraft:** an optional pure-Rust H.264 encoder and decoder, also the software decoder on
  Android without a hardware one.
- **Diagnostics in the window:** stats overlay, firewall hint with an **Open port for me…**
  button, copyable connection log.
- **Reproducible Android APK:** pinned toolchain, F-Droid and IzzyOnDroid notes in
  [packaging/fdroid/README.md](packaging/fdroid/README.md).

How to use each part (start screen, viewer menu, options, pen pressure setup, Flatpak
permissions) is in [BUILD.md](BUILD.md#using-the-apps).

## Downloads

Every push to `main` builds these in GitHub Actions (Actions tab, then the run,
then Artifacts). A `v*` tag also attaches them to a GitHub Release:

| artifact | for | notes |
|---|---|---|
| `MirrorWire-<ver>-macos-universal.dmg` | Intel Macs (macOS 10.13+) and Apple Silicon (macOS 11+) | one app for both, FFmpeg statically linked, no Homebrew needed |
| `MirrorWire-x86_64.flatpak` | Linux (Fedora, …) | `flatpak install --user MirrorWire-x86_64.flatpak` |
| `MirrorWire-x86_64.AppImage` | Linux, glibc 2.39 or newer (Fedora 40+, Ubuntu 24.04+) | needs `libva` and `libpipewire` from the system |
| `MirrorWire-arm64-v8a.apk` | Android 8+ phones and tablets (64-bit ARM), **viewer only** | signed with the release key (v2+v3 signatures, reproducible build): allow "install unknown apps"; updates install over older releases |

`<ver>` is the version on a tagged release, or the short commit SHA on a
`main`-branch build. Each artifact is a single file (not a zip).

**Use the same build on both sides.** MirrorWire is in development and does not keep
compatibility between versions: a presenter and a viewer of different protocol versions
refuse to connect, and the viewer shows `version mismatch: the presenter speaks protocol N, the
viewer M; update the viewer …` (or presenter). Update both from the same `main` build.

**Opening the unsigned Mac app.** The builds are ad-hoc signed, not notarized.
Open the DMG, drag `MirrorWire.app` to Applications, then right-click it and
choose **Open**, then **Open** again. On macOS 15 or newer, double-click once,
then go to System Settings, Privacy & Security, and click **Open Anyway**. If
Gatekeeper still blocks it, run
`xattr -dr com.apple.quarantine /Applications/MirrorWire.app`. When asked, allow
MirrorWire to find devices on your local network.

## Security

SonarQube Cloud analysis runs from GitHub Actions on `main` and on pull
requests from this repository (clippy report and unit-test coverage are
uploaded with the scan) once the repository variable `SONAR_CI_ANALYSIS` is
`true`; until then the CI scan is skipped and Automatic Analysis does the scanning. Fork pull requests skip the upload, because GitHub
does not pass `SONAR_TOKEN`. Automatic Analysis on the SonarCloud project
must stay off, or the CI upload is rejected. GitHub CodeQL also runs on
`main`, on pull requests, and on a weekly schedule (Rust and GitHub Actions,
`build-mode: none`); results appear under Security › Code scanning. Default
setup for CodeQL must stay off, or this advanced workflow is rejected.
`cargo audit` and `cargo deny` run on every
push and pull request, and again on a weekly schedule; the Build workflow
waits for those checks and will not publish artifacts if they fail. GitHub
Actions are pinned to full commit SHAs and updated by Dependabot. Downloads
in the packaging scripts are fetched over HTTPS and checked against pinned
SHA-256 digests.

The transport is QUIC with TLS 1.3: each install generates a self-signed
certificate, the viewer pins the presenter's SHA-256 fingerprint, and the
presenter only streams to a viewer that has shown the pairing code once.
macOS builds are ad-hoc signed and not notarized, so Gatekeeper will warn
on first launch (see [Downloads](#downloads)).

To report a vulnerability, see [SECURITY.md](SECURITY.md).

## License

The source is MIT OR Apache-2.0. The Linux release builds statically link x264
(GPL-2.0-or-later), so those binaries are distributed under the GPL. The macOS
builds use only FFmpeg's LGPL parts plus VideoToolbox.

## Firewall

MirrorWire never asks for an admin password on its own. When presenting starts it only
asks firewalld things that need no authorization (is it running, which zones are
active). Reading the zone rules needs admin rights on Fedora's default polkit policy,
so the app reads them only if polkit already allows it without a dialog; otherwise
the port state is "unknown".

- **Port open, or a viewer has reached the presenter:** a quiet "Firewall OK".
- **Port blocked or unknown:** a note that the firewall may block UDP 47800 (or your
  port), the command to run with a **Copy command** button, and, when firewalld is
  reachable, an **Open port for me…** button. That button says that it asks for your
  admin password, and it is the only thing that can cause a password dialog: one click
  shows at most one dialog (runtime and permanent rule for the active zones). If you
  cancel, nothing changes, the app says so, and it does not ask again unless you click
  the button again.

## Troubleshooting

**A viewer lists the presenter but cannot connect** (it sits on "connecting…", then times out).
The presenter is visible via mDNS, but the QUIC packets on the presenter UDP port
(default 47800, or the port shown in the presenter window and in the link) are
probably being dropped by a firewall. On the presenter, run the command shown in the
firewall note, or click **Open port for me…** if it is offered (it asks for your
admin password once). The commands:

```
On Fedora: sudo firewall-cmd --add-port=47800/udp
To keep it after a reboot: sudo firewall-cmd --permanent --add-port=47800/udp && sudo firewall-cmd --reload
Ubuntu with ufw: sudo ufw allow 47800/udp
```

If you use another Linux distribution, look up how to allow a UDP port in its firewall.
Replace `47800` with the port shown in the presenter if you changed it. A firewalld
service file (`mirrorwire.xml`, UDP 47800 only) is shipped in the AppImage and Flatpak
under `share/firewalld/services/`; it only takes effect if it is installed on the host
(`sudo firewall-cmd --permanent --add-service=mirrorwire && sudo firewall-cmd --reload`).
See [packaging/linux/README-firewalld.md](packaging/linux/README-firewalld.md).

## Building and development

Build from source (Fedora presenter, macOS viewer, Android APK), command-line options, the
repository layout, tests, status and known limitations are in **[BUILD.md](BUILD.md)**.
Quick check: `cargo build --release && scripts/loopback-test.sh 10 --encoder x264`.

## Contributing

Humans and AI agents: read [AGENTS.md](AGENTS.md) first (rules and fixed decisions), then
[CONTRIBUTING.md](CONTRIBUTING.md) and the maps in [docs/agents/](docs/agents/README.md).
