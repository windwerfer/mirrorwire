# Hardware test checklist (open items)

Collected 2026-12-07 from `HANDOFF.md` (every section since release 0.3.0, plus the macOS and
Windows milestones). Everything here is **built and green in CI but has never run on real
hardware**. Tick a box when it is done; write the result (or "FAIL: …") after it. Delete a
section once all its boxes are ticked and any failures have their own task.

## How to use this list

- **One build for everything.** Protocol 16 is breaking: presenter, desktop viewer and APK must
  all come from the **same Build run** (GitHub > Actions > Build > newest green run on `main` >
  Artifacts: `MirrorWire-arm64-v8a.apk`, `MirrorWire-x86_64.AppImage` / `.flatpak`,
  `MirrorWire-windows.zip`, `MirrorWire-<sha>-macos-universal.dmg`). Write the SHA here:
  `SHA: ________`
- **Q = quick check.** Look and tick: it works or it doesn't. On a failure, a photo of the
  window plus the log lines named in the step is enough; no debugging on the spot.
- **C = Claude on the machine.** The outcome is uncertain or the step exists to *find out*
  something (a sign, an offset, which encoder option is accepted). Best run with Claude Code
  started on that machine (or on the T480s with `adb` for Android), so it can read logs,
  change one thing, rebuild and retry in the same sitting.
- Logs: Linux `journalctl --user -b --since "-10min" | grep -iE "kwin|mirrorwire|portal"`
  and the app log; Windows `%LOCALAPPDATA%\mirrorwire\mirrorwire.log`; macOS
  `~/Library/Logs/MirrorWire/mirrorwire.log`; Android `adb logcat | grep -i mirrorwire`.
- **In the app:** Settings (gear) > Debug on, then "Hardware tests" on the start screen
  lists the steps for the OS it runs on (the `Platforms:` line under each heading; keep that
  format: `- [ ] Q  1.2 text`). Results are saved on the device; "Copy report" gives the
  summary to paste to Claude, who then ticks the boxes here.
- **Builds:** older SHAs in `HANDOFF.md` are superseded; use the build above for every row.

## Devices

| Id | Device | OS | Role in these tests |
|---|---|---|---|
| L | ThinkPad T480s (Intel UHD 620, VAAPI) | Fedora KDE, Wayland | Linux presenter; also the desktop viewer against W and M |
| T | Lenovo TB336FU tablet (MTK, stylus) | Android | Android viewer (pen, decoder) |
| P | Android phone | Android | Android viewer (finger gestures, soft keyboard) |
| D | A second desktop (any Linux/macOS with the desktop viewer) | any | Desktop viewer against L |
| W | Windows PC (**still unknown, Q7**; ideally 2 monitors, a known GPU) | Windows 10 2004+ / 11 | Windows presenter |
| M | iMac 2017 | macOS Ventura 13.7.8 | macOS presenter |
| O | iMac 2011 (OCLP, macOS 15) | patched macOS | Viewer only (unsupported as presenter, D-decision 2026-12-04) |

Info needed about **W** before its first run: `winver` build, GPU + driver, CPU, monitors
(resolution, scaling, arrangement), laptop with hybrid graphics?, N edition?

## Combinations at a glance

| # | Presenter → Viewer | What it covers | Open steps |
|---|---|---|---|
| 1 | L → P | Protocol 16: Android gestures, key row, soft keyboard | 12 |
| 2 | L → T | Android pen, reconnect, MTK decoder | 9 |
| 3 | L → D | Protocol 15 keys/scroll/buttons, reconnect state, portal Stop, cursor, fringes | 14 |
| 4 | W → D (and W → P) | Windows presenter W1–W4 + protocol 15/16 on Windows | 32 |
| 5 | M → D | macOS presenter M1/M2 | 14 |
| 6 | any → O | Old iMac still works as a viewer | 2 |

---

## 1. Linux presenter (L) → Android phone (P): protocol 16

Platforms: linux, android

Setup: APK on P, AppImage/Flatpak on L, same build. Phone menu (top right) > **Pen** on;
accept KDE's RemoteDesktop dialog on L.

- [ ] Q  1.1 An APK of an **older** build connecting to this presenter shows "update both devices" (not a timeout).
- [ ] C  1.2 **Two-finger scroll** on a long page: the page follows the fingers like a phone, vertical and sideways. Report if the direction is reversed and whether the speed feels right. *(The Linux portal scroll sign is unverified since protocol 15; if wrong, it is a one-line sign fix plus a test.)*
- [ ] Q  1.3 **Long press** (one finger still, ~0.5 s) opens a context menu on L.
- [ ] Q  1.4 **Tap** = left click; **drag** = drag/select text; a two-finger scroll never clicks.
- [ ] Q  1.5 Menu > **Key row and keyboard**: the row appears, PowerPoint buttons move above it.
- [ ] Q  1.6 Key row in a text field on L: Esc, Tab, arrows, Enter, Bksp all act.
- [ ] Q  1.7 **Ctrl** (shows selected) > Keyboard > type `a`: Ctrl+A selects all; Ctrl deselects afterwards.
- [ ] Q  1.8 Soft keyboard: `hello world` arrives.
- [ ] C  1.9 Soft keyboard: `Grüße äöü ß`, then an emoji. **Report exactly what arrives.** *(Biggest open risk of protocol 16: NativeActivity may only deliver ASCII. If umlauts/emoji fail, Claude should check with `adb logcat` whether the phone sends key events or IME commits, and whether L's KWin types the keysym; the fix could be GameActivity / an InputConnection shell, which is an owner decision.)*
- [ ] Q  1.10 Soft keyboard's own Backspace and Enter work in a text editor on L.
- [ ] Q  1.11 Stylus (if the phone has one) still moves the pointer immediately; PowerPoint buttons still Next/Previous.
- [ ] Q  1.12 Journal after the run: no `typed text refused` / `remote input failed` lines (send them if present).

## 2. Linux presenter (L) → Android tablet (T): pen, reconnect, decoder

Platforms: linux, android

- [ ] Q  2.1 **Local pen dot:** Pen on, hover the stylus: white dot with dark ring follows at once; while drawing the dot leads, the line and the dimmed remote cursor follow. Also in "Wacom pen (no video)" and "Pen only". Pen off: no dot, remote cursor full brightness.
- [ ] Q  2.2 **Pen only (ignore fingers):** palm and fingers do not move or click on L; stylus hover and drawing still work with the palm down. Holding a finger then switching the option on leaves no button pressed.
- [ ] Q  2.3 **PhotoCraft tool buttons:** quick stylus taps (and finger taps) select each tool.
- [ ] Q  2.4 **Reconnect:** stop and start the presenter: tablet shows the dimmed last frame with "Reconnecting …" and comes back by itself (accept the dialog on L).
- [ ] Q  2.5 After that reconnect, with Pen on, the **first stroke works without toggling Pen** (state is re-sent; accept the pointer dialog on L).
- [ ] Q  2.6 Stop and wait > 5 min: error panel "did not come back"; "Disconnect" during the overlay ends it.
- [ ] Q  2.7 Hover moves smoothly with tiny moves and stops at the right place.
- [ ] C  2.8 **MTK decoder:** HUD shows `hardware decoder c2.mtk.avc.decoder, GPU output`; let it run 3+ minutes with moving content. *(Open: `lost`/`unrecoverable frames` climbed to 433 in 2.5 min at 0 % loss with `waiting key` stretches up to 5 s; nobody has looked into it. Claude with `adb logcat` + presenter log should find out whether it is the network, the reassembler or the decoder.)*
- [ ] C  2.9 The "keyframe request right after an IDR is dropped" fix (2026-11-17): no freeze at encoder reopens with VAAPI (`h264_vaapi`, adaptive bitrate) over a few minutes.

## 3. Linux presenter (L) → desktop viewer (D): protocol 15, presenter fixes

Platforms: linux

Pen on in the viewer for 3.1–3.8 (keys/scroll/extra buttons only flow with Pen on).

- [ ] Q  3.1 First Pen on: KDE's remote-control dialog appears once; allow it. Journal shows no input errors.
- [ ] C  3.2 **Scroll** with wheel/touchpad, vertical and horizontal: wheel down = page down; speed OK. *(Same unverified sign as 1.2.)*
- [ ] Q  3.3 **Right click** opens the context menu at the pointer; **middle click** opens a link in a new tab and pastes the selection in a text field.
- [ ] Q  3.4 **Keys** in an editor on L: letters, Enter, Backspace, arrows, Tab, F-keys, Ctrl+A, Ctrl+C/V, Shift+arrows (Alt+Tab is expected NOT to work).
- [ ] Q  3.5 **German layout** both sides: z/y, ä ö ü ß, `@` (AltGr+Q), `<>|`. Different layouts: the presenter's layout wins.
- [ ] Q  3.6 **Stuck keys:** hold Shift (and separately the right mouse button), kill the viewer / pull the cable: nothing stays pressed on L; log says "left with input still held … releasing it".
- [ ] Q  3.7 While Pen is on, F/S/R/1/Esc go to L; Pen off and they work in the viewer again; PowerPoint buttons still work.
- [ ] Q  3.8 Protocol 16 desktop viewer: keys and scroll with Pen on still work (regression check after the `text` change).
- [ ] Q  3.9 **Reconnect keeps choices:** viewer with Pen on, "Wacom pen (no video)", "PowerPoint remote only" and a Minimum bitrate; restart the presenter, accept dialogs: first stroke works, no-video stays no-video, bitrate floor applied.
- [ ] Q  3.10 **Stop cancels the portal dialog:** Start, leave the share dialog open, press Stop: dialog disappears, window shows stopped; Start again opens a new dialog at once. Once more with pen mode on (combined dialog). Journal: no leftover sessions.
- [ ] Q  3.11 Start screen: Viewer button is as big as Presenter.
- [ ] C  3.12 **Cursor rate:** presenter at fps 60, then 30; still picture, move L's cursor in circles: viewer stats "cursor separate (N updates/s)" ≈ 60 (≈ 30). *(If N is low the compositor is the limit; Claude with `RUST_LOG=mirrorwire=debug` decides between KWin, network and viewer repaint.)*
- [ ] Q  3.13 **Colour fringes, x264:** Zed dark and light theme, viewer 1:1 and scaled: coloured edges clearly fainter than in 0.3.0. With KDE grayscale antialiasing they should be gone.
- [ ] C  3.14 **Colour fringes, VAAPI:** same as 3.13 with VAAPI, then once with `--encoder x264` side by side. *(Possible ~0.5 px chroma shift from the iHD driver; a fix needs measuring photos, not guessing.)*

## 4. Windows presenter (W) → desktop viewer (D), then → phone (P)

Platforms: windows

Unzip `MirrorWire-windows.zip`, run `mirrorwire.exe` (SmartScreen: More info > Run anyway;
firewall: Private networks). Pair from D. Grep the log for `monitor:`, `capture:`, `encoder`,
`input:`, `window capture:`.

### 4a. Start, capture, encode (W1)

- [ ] Q  4.1 Start screen: Presenter enabled, no gate message. (Pre-2004 Windows 10 PC, if one exists: Presenter greyed with the build number, viewer still works.)
- [ ] C  4.2 Press Presenter, pair: picture arrives. **Which encoder** does the window show (nvenc/amf/qsv/mf/openh264/filmcraft) and why earlier ones failed? *(AMF option names, qsv `look_ahead`/`profile`, openh264 `rc_mode` are unverified, and whether each encoder makes an IDR on request. Claude on W can read the FFmpeg errors and fix the options.)*
- [ ] Q  4.3 Yellow border visible on W around the shared monitor, **not** in the viewer picture; cursor visible.
- [ ] C  4.4 Numbers: viewer stats `capture_to_encoded`, `capture_to_decoded`, fps, bitrate; Task Manager CPU and GPU "Video Encode"; 30 and 60 fps; still then moving window; text sharpness. *(Needed for the "measure, don't guess" rule; one staging-texture readback may be too slow at 4K.)*
- [ ] Q  4.5 Resolution / scaling change (100 → 150 %) while sharing: picture follows or a message appears.
- [ ] Q  4.6 Turn off / unplug the shared monitor: "The monitor being shared was turned off …".
- [ ] Q  4.7 UAC prompt and lock screen: viewer freezes or goes black, and resumes afterwards (report which).

### 4b. Pointer and four keys (W2)

- [ ] C  4.8 **Pointer accuracy:** corners and centre at 100 %, 125 %, 150 % scaling (restart MirrorWire after each change); photo per corner. 1 px off at the far edge tells which inverse mapping Windows uses. *(Claude can adjust the formula if needed.)*
- [ ] Q  4.9 Second monitor left of / above the primary: pointer never leaves the shared monitor.
- [ ] Q  4.10 Click and drag in Paint and Explorer; double-click by two taps; release outside the surface and Pen off mid-drag both release the button.
- [ ] Q  4.11 Arrows act as arrows (not numpad 4/6), Space, Escape.
- [ ] Q  4.12 **UIPI hint:** admin Task Manager in front: orange "Hint: input may be blocked …" line appears, goes away after clicking a normal window. Also with a UAC prompt.
- [ ] Q  4.13 (optional) CLI `mirrorwire.exe present …` at 150 %: corners still correct (manifest DPI awareness).

### 4c. Protocol 15 input (W3)

- [ ] Q  4.14 **Wheel:** browser and Explorer, vertical and horizontal; slow touchpad still moves after a bit. Report the direction if wrong.
- [ ] Q  4.15 Right click opens the context menu; middle click opens a link in a new tab; left drag still works.
- [ ] C  4.16 **German layout on W**, Notepad: `zyZY`, `ä ö ü ß`, `@` (AltGr+Q), `€` (AltGr+E), `<>|`, `^` then `a`, digits, shifted digits, Enter, Backspace, Tab, arrows, Home/End, Delete, Ctrl+A/C/V, Shift+arrows. Then an English layout on W. Photo of the text. *(Scan-code table from docs only; Claude can fix single keys from the log.)*
- [ ] Q  4.17 **Stuck keys:** hold Shift / Ctrl / right button, kill the viewer or pull the cable: nothing stuck on W. Pen off while holding Shift releases it. Disconnect while holding an arrow: repeat stops.
- [ ] Q  4.18 Extras (report only): F1–F12, Home/End/PgUp/PgDn, keypad, Caps Lock LED, Pause, Num Lock, Print Screen, Menu key, Win key opens Start; Alt+Tab and Win+R probably refused.
- [ ] Q  4.19 UIPI hint also appears for keys and scroll.

### 4d. Monitor / window list and window capture (W4)

- [ ] Q  4.20 **Share** list: `Monitor DISPLAY1 …` (and `DISPLAY2`), then open windows; MirrorWire's own window is not listed. Photo.
- [ ] Q  4.21 Click the second monitor: viewer switches without a dialog; back again. Restart the presenter: last choice used. Pen corners still on the right monitor.
- [ ] C  4.22 **Pick Notepad:** viewer shows only that window; yellow border on W, not in the picture. Report the log line `window capture: item WxH, window rectangle WxH at x,y`: same size? *(Unverified border/shadow offset.)*
- [ ] C  4.23 Pen on, click and type into the shared Notepad; pointer to the four corners of the picture reaches the window's corners. Pixels off on which sides? *(Same open question as 4.22; Claude can correct the rectangle.)*
- [ ] Q  4.24 Move the window (also to the second monitor): picture and pen follow. Resize, maximise, restore: picture size and pen mapping follow.
- [ ] C  4.25 **Minimise:** orange "shared window is minimised" line, pen paused. **Restore:** line goes and video continues **by itself**? *(Unverified whether WGC resumes.)*
- [ ] Q  4.26 Close the window: "The window being shared was closed …"; Presenter again offers the list.
- [ ] Q  4.27 Saved window: close Notepad, restart presenter: main monitor shared with a "not open" note. Reopen Notepad, pick it, restart: found again. Title change ("Untitled" → a file): followed with a note if it is the only Notepad.
- [ ] Q  4.28 Another window in front of part of the shared one: clicks there go to the front window (expected). Is that a problem for you?
- [ ] Q  4.29 Refresh shows a newly opened window; the filter works; a minimised window is grey and not selectable.

### 4e. Protocol 16 on Windows (W → P)

Platforms: windows, android

- [ ] Q  4.30 Phone: two-finger scroll, long-press right click, tap/drag on W.
- [ ] Q  4.31 Key row (Esc, Tab, arrows, Enter, Bksp, Ctrl+A) in Notepad.
- [ ] C  4.32 Soft keyboard `Grüße äöü ß` and an emoji into Notepad (`SendInput` Unicode). An app that ignores it is a finding; note which.

### 4f. Not built yet (for planning only, no box)

- W5: Krita pressure spike (`InjectSyntheticPointerInput`) and cursor as coordinates: needs Krita on W and a Claude session on W.

## 5. macOS presenter (M, iMac 2017) → desktop viewer (D)

Platforms: macos

Install the DMG, drag to Applications, start **from Finder** (right-click > Open the first time).

### 5a. Capture (M1)

- [ ] Q  5.1 Start screen: Presenter enabled, no gate message; Extend disabled with a message.
- [ ] C  5.2 Press Presenter: Screen Recording alert + in-window message; allow in System Settings, quit and reopen, Presenter again: pairing code. *(If it fails with -3802 again: Claude on M reads `grep -E "ScreenCaptureKit start|start failed|capture attempt|capture gave up|capture runs" ~/Library/Logs/MirrorWire/mirrorwire.log`; first try removing MirrorWire from Screen Recording with "-" and re-adding.)*
- [ ] Q  5.3 Switch the permission off: the message (and Details) is readable.
- [ ] C  5.4 Pair, 60 and 30 fps: picture shows; encoder line says VideoToolbox (hardware or software?); viewer stats `capture_to_encoded`, `capture_to_decoded`, fps; CPU in Activity Monitor.
- [ ] Q  5.5 Colours against a known sRGB image; still then moving; sleep/wake; resolution change.
- [ ] Q  5.6 Cursor: the default shows the Mac cursor in the video. Keep or revert?
- [ ] Q  5.7 (optional) macOS firewall on/off: still connects.

### 5b. Input (M2)

- [ ] Q  5.8 Before granting Accessibility: no prompt at startup or while only viewing.
- [ ] Q  5.9 Pen on in the viewer: Accessibility prompt once, orange message, input does nothing, video keeps running.
- [ ] C  5.10 Enable MirrorWire in Accessibility: does input start within ~1 s without restart, or only after reopening? Orange line goes? *(Unverified; decides the message text.)*
- [ ] Q  5.11 Pointer follows, click, drag a window and a selection, release outside the surface.
- [ ] Q  5.12 The four keys in Keynote/PowerPoint or TextEdit; corners and edges reachable on the Retina display, also at a scaled resolution.
- [ ] Q  5.13 Second display (if any): input stays on the captured main display.
- [ ] Q  5.14 Remove Accessibility while streaming: message within ~1 s; re-add works. After installing a newer ad-hoc build: did the grant survive?

Protocol 15/16 input on macOS is not built (macOS ignores scroll, right/middle, other keys and
`text`); nothing to test there yet.

## 6. Any presenter → iMac 2011 (O) as viewer

Platforms: macos

- [ ] Q  6.1 The DMG opens. Pressing Presenter shows the readable "screen capture could not start on this Mac (unsupported or patched hardware …)" message, not a crash. (It runs macOS 15 via OCLP, so the 12.3 gate does not grey the button.)
- [ ] C  6.2 Viewer connects to L. *(Earlier log: `videotoolbox did not produce a hardware frame … using software pixels` and network ~500 ms at 2.9 ms RTT; nobody has looked at this. Claude on O or with its log.)*

---

## Not hardware tests, but also waiting on the owner

- Real Android screenshots in `fastlane/.../phoneScreenshots/`, the fdroiddata MR and the IzzyOnDroid request (since 0.3.0).
- F-Droid reproducibility recheck at the next release (APK code changed).
- mdns-sd 0.22 upgrade (needs a discovery run on Mac, Android, Fedora when done).
