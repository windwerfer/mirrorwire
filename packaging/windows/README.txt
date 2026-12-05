MirrorWire for Windows
======================

Run mirrorwire.exe. When Windows asks, allow it through the firewall on Private networks.
Windows may show a SmartScreen page for an unsigned program: "More info" -> "Run anyway".

Viewer: works as before.

Presenter (early, NOT TESTED ON REAL HARDWARE YET): the Presenter button shares one monitor
or one window of this PC (the "Share" list in the presenter window: pick a monitor or a window,
Refresh lists them again, the filter box narrows the windows; the choice is remembered; a
minimised window pauses until you restore it; a closed window ends the sharing). It needs Windows 10 version 2004 (build 19041) or newer; on older Windows the
button is off and says why. Mirror only (no extra virtual screen). While sharing, Windows
draws a yellow border around the shared monitor or window; that is normal and it is not in the picture
the viewer gets. The viewer's pen pointer, left, right and middle click, scroll wheel and keyboard
(with Pen on; keys are physical, so this PC's keyboard layout decides the letters) control this PC (when a window is shared they act on the screen where that window is, so a
window in front of it gets them instead), except windows that run as administrator (Task Manager as
administrator, permission prompts): Windows blocks input into them, and the window shows a
hint. Not yet tested on a real Windows PC. Pairing is the same as on
Linux (the code shown in the window, once per viewer).

Encoder (picked in this order, the first one that starts is used; the window and the log say
which): NVIDIA NVENC, AMD AMF, Intel Quick Sync, Windows Media Foundation, OpenH264, then
MirrorWire's own software encoder. The first four use your graphics driver; update it if no
hardware encoder starts.

Licences and notes
------------------
* The DLLs next to mirrorwire.exe are an unmodified LGPL FFmpeg shared build (BtbN,
  FFmpeg-LICENSE.txt); source: https://ffmpeg.org and https://github.com/BtbN/FFmpeg-Builds.
  It contains no x264.
* OpenH264 (Cisco) patent note: Cisco's patent licence for OpenH264 covers only the binaries
  that Cisco itself distributes. The OpenH264 encoder inside this third-party FFmpeg build is
  NOT covered by it. MirrorWire therefore uses it only as the last FFmpeg fallback, after the
  hardware encoders and Media Foundation. If that matters to you, install a graphics driver
  with H.264 encoding so one of the hardware encoders is used.
* MirrorWire itself: MIT OR Apache-2.0 (LICENSE-MIT, LICENSE-APACHE).
