//! The xdg-desktop-portal RemoteDesktop calls behind the separate input injector in
//! `remote.rs`: open a session (with its permission dialog), send one input. They need a
//! running portal and a user session, so they are not unit-tested; the decisions around them
//! (`Policy`, pointer mapping) stay in `remote.rs` and are.

use super::keymap::evdev;
use super::{button_code, INPUT_TIMEOUT};
use anyhow::{anyhow, bail, Context, Result};
use ashpd::desktop::remote_desktop::{
    Axis, DeviceType, KeyState, RemoteDesktop, SelectDevicesOptions,
};
use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
use ashpd::desktop::{PersistMode, Session};
use mirrorwire_proto::control::{pointer_to_stream, PointerPhase, RemoteInput};
use mirrorwire_proto::input::{KeyPhase, NotchAccumulator};
use std::path::Path;

/// An open RemoteDesktop session. `stream` is the (node id, size) pointer motion is addressed
/// to; `None` for a key-only session.
pub(super) struct Remote {
    pub(super) proxy: RemoteDesktop,
    pub(super) session: Session<RemoteDesktop>,
    pub(super) stream: Option<(u32, (i32, i32))>,
    /// What this session has pressed (released again by `ReleaseAll` and before a reopen).
    pub(super) held: Held,
}

/// What an open session holds down, and the scroll remainders: only what was pressed through
/// this session is ever released (a key the user holds on the real keyboard is not ours).
#[derive(Default)]
pub(in crate::source) struct Held {
    /// evdev key codes.
    keys: Vec<u16>,
    /// evdev button codes.
    buttons: Vec<i32>,
    scroll_x: NotchAccumulator,
    scroll_y: NotchAccumulator,
}

impl Held {
    /// Release every key and button this session pressed. Tries all, returns the first error.
    pub(in crate::source) async fn release_all(
        &mut self,
        proxy: &RemoteDesktop,
        session: &Session<RemoteDesktop>,
    ) -> Result<()> {
        let mut first = Ok(());
        for code in std::mem::take(&mut self.keys) {
            let r = proxy
                .notify_keyboard_keycode(
                    session,
                    i32::from(code),
                    KeyState::Released,
                    Default::default(),
                )
                .await;
            first = first.and(r.map_err(Into::into));
        }
        for code in std::mem::take(&mut self.buttons) {
            let r = proxy
                .notify_pointer_button(session, code, KeyState::Released, Default::default())
                .await;
            first = first.and(r.map_err(Into::into));
        }
        first
    }
}

pub(super) async fn open_session(token_path: &Path, pointer: bool) -> Result<Remote> {
    let proxy = RemoteDesktop::new()
        .await
        .context("the desktop has no RemoteDesktop portal")?;
    let available = proxy.available_device_types().await.unwrap_or_default();
    if !available.contains(DeviceType::KEYBOARD) {
        bail!("the RemoteDesktop portal offers no keyboard");
    }
    if pointer && !available.contains(DeviceType::POINTER) {
        bail!("the RemoteDesktop portal offers no pointer");
    }
    let session = proxy.create_session(Default::default()).await?;
    match set_up(&proxy, &session, token_path, pointer).await {
        Ok(stream) => Ok(Remote {
            proxy,
            session,
            stream,
            held: Held::default(),
        }),
        Err(e) => {
            // Never leave a half-set-up session behind on the desktop.
            let _ = tokio::time::timeout(INPUT_TIMEOUT, session.close()).await;
            Err(e)
        }
    }
}

/// SelectDevices (+ SelectSources for the pointer), Start, and keep the restore token.
async fn set_up(
    proxy: &RemoteDesktop,
    session: &Session<RemoteDesktop>,
    token_path: &Path,
    pointer: bool,
) -> Result<Option<(u32, (i32, i32))>> {
    let token = tokio::fs::read_to_string(token_path)
        .await
        .ok()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty());
    let devices = if pointer {
        DeviceType::KEYBOARD | DeviceType::POINTER
    } else {
        DeviceType::KEYBOARD
    };
    proxy
        .select_devices(
            session,
            SelectDevicesOptions::default()
                .set_devices(devices)
                .set_persist_mode(PersistMode::ExplicitlyRevoked)
                .set_restore_token(token.as_deref()),
        )
        .await?
        .response()?;
    if pointer {
        // Absolute motion is addressed to a screen-cast stream of this same session.
        let cast = Screencast::new()
            .await
            .context("connecting to ScreenCast portal")?;
        // No persist_mode / restore_token here: on a RemoteDesktop session persistence is
        // SelectDevices' job only (ScreenCast spec; KDE: "Remote desktop sessions cannot
        // persist").
        cast.select_sources(
            session,
            SelectSourcesOptions::default()
                .set_cursor_mode(CursorMode::HIDDEN)
                .set_sources(SourceType::MONITOR)
                .set_multiple(false),
        )
        .await?
        .response()?;
    }
    let started = proxy
        .start(session, None, Default::default())
        .await?
        .response()
        .context("remote access was cancelled or denied")?;
    if !started.devices().contains(DeviceType::KEYBOARD) {
        bail!("keyboard access was not granted");
    }
    let stream = if pointer {
        if !started.devices().contains(DeviceType::POINTER) {
            bail!("pointer access was not granted");
        }
        let st = started
            .streams()
            .first()
            .ok_or_else(|| anyhow!("the portal returned no screen to point at"))?;
        let size = st
            .size()
            .ok_or_else(|| anyhow!("the portal did not tell the screen size"))?;
        Some((st.pipe_wire_node_id(), size))
    } else {
        None
    };
    if let Some(t) = started.restore_token() {
        if let Some(dir) = token_path.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        tokio::fs::write(token_path, t).await?;
    }
    Ok(stream)
}

/// Send one input through an open RemoteDesktop session. `stream` is the (node id, size) of
/// the screen-cast stream pointer motion is addressed to. Shared with the combined
/// capture + input session in `portal.rs`.
pub(in crate::source) async fn inject(
    proxy: &RemoteDesktop,
    session: &Session<RemoteDesktop>,
    stream: Option<(u32, (i32, i32))>,
    held: &mut Held,
    input: RemoteInput,
) -> Result<()> {
    match input {
        RemoteInput::Key { phase, key } => {
            let Some(code) = evdev(key) else {
                return Ok(());
            };
            let state = match phase {
                KeyPhase::Down => {
                    if !held.keys.contains(&code) {
                        held.keys.push(code);
                    }
                    KeyState::Pressed
                }
                KeyPhase::Up => {
                    // Only what we pressed: a stray release must not let go of a key the user
                    // holds on the presenter's own keyboard.
                    if !held.keys.contains(&code) {
                        return Ok(());
                    }
                    held.keys.retain(|k| *k != code);
                    KeyState::Released
                }
            };
            proxy
                .notify_keyboard_keycode(session, i32::from(code), state, Default::default())
                .await?;
            Ok(())
        }
        RemoteInput::Text(text) => {
            // `NotifyKeyboardKeysym`: one press and one release per character (the portal
            // has no text call). Nothing stays held, so there is nothing for `ReleaseAll`.
            for keysym in crate::keysym::keysyms(text.as_str()) {
                for state in [KeyState::Pressed, KeyState::Released] {
                    proxy
                        .notify_keyboard_keysym(session, keysym, state, Default::default())
                        .await?;
                }
            }
            Ok(())
        }
        RemoteInput::Scroll { dx, dy } => {
            // Whole notches only (`NotifyPointerAxisDiscrete`, positive = down / right like
            // the wire); the rest waits in the accumulator.
            for (axis, steps) in [
                (Axis::Vertical, held.scroll_y.push(dy)),
                (Axis::Horizontal, held.scroll_x.push(dx)),
            ] {
                if steps != 0 {
                    proxy
                        .notify_pointer_axis_discrete(session, axis, steps, Default::default())
                        .await?;
                }
            }
            Ok(())
        }
        RemoteInput::ReleaseAll => held.release_all(proxy, session).await,
        // Handled by the app's input route (it reopens the capture with input); nothing to
        // inject.
        RemoteInput::PenMode(_) => Ok(()),
        // The portal has no pressure (no tablet device type); `pressure` goes to the opt-in
        // uinput pen in the app instead (D26).
        RemoteInput::Pointer {
            phase,
            button,
            x,
            y,
            ..
        } => {
            let Some((node, size)) = stream else {
                return Ok(());
            };
            let Some((px, py)) = pointer_to_stream(x, y, size) else {
                return Ok(());
            };
            proxy
                .notify_pointer_motion_absolute(session, node, px, py, Default::default())
                .await?;
            let code = button_code(button);
            let state = match phase {
                PointerPhase::Move => return Ok(()),
                PointerPhase::Down => {
                    if !held.buttons.contains(&code) {
                        held.buttons.push(code);
                    }
                    KeyState::Pressed
                }
                PointerPhase::Up => {
                    if !held.buttons.contains(&code) {
                        return Ok(());
                    }
                    held.buttons.retain(|b| *b != code);
                    KeyState::Released
                }
            };
            proxy
                .notify_pointer_button(session, code, state, Default::default())
                .await?;
            Ok(())
        }
    }
}
