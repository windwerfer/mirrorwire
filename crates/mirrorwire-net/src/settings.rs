//! Small persisted settings (`settings.json` in the config dir): presenter choices and
//! the viewer's "Show statistics".

use anyhow::{Context, Result};
use mirrorwire_proto::DEFAULT_PORT;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Presenter and viewer preferences that survive a restart.
///
/// Unknown fields are ignored; a missing field takes its default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// UDP port the presenter binds and advertises. `None` means the default
    /// (`DEFAULT_PORT`, 47800). Port `0` is not stored (it is only useful as a
    /// one-shot "pick an ephemeral port" CLI choice).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Presenter cursor mode: `separate`, `embedded` or `hidden`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Presenter frame-rate cap: `30`, `60` (or another number) or `max`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<String>,
    /// What the presenter captures: `mirror` (default) or `extend` (virtual monitor).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// Forward error correction for video: `off`, `auto` or a percentage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fec: Option<String>,
    /// Adaptive bitrate: `on` or `off`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adaptive_bitrate: Option<String>,
    /// Opt-in pen pressure through a virtual uinput pen (decisions D26): `on` or `off`.
    /// Off when missing or unreadable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pen_pressure: Option<String>,
    /// GUI presenter: start with the pure-Rust FilmCraft encoder (`on`) instead of `auto`.
    /// Off when missing or unreadable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filmcraft_encoder: Option<String>,
    /// Viewer: the statistics HUD over the video, `on` or `off`. On when missing or
    /// unreadable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_stats: Option<String>,
    /// Viewer: the ☰ "Minimum bitrate" it asks the presenter for (`min_bitrate`), in kbit/s.
    /// Missing or 0 means automatic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_bitrate_kbps: Option<u32>,
    /// Viewer ☰ "PowerPoint mode" (the remote-key row), `on` or `off`. Missing or unreadable:
    /// the platform's default (on for Android, off for the desktop).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub powerpoint: Option<String>,
    /// Desktop viewer ☰ "1:1 pixel-exact display", `on` or `off`. Off when missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixel_exact: Option<String>,
    /// Desktop viewer ☰ "Fullscreen" (entered when the video starts), `on` or `off`. Off when
    /// missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fullscreen: Option<String>,
    /// Android viewer ☰ "Pen only" (while Pen is on, ignore finger touch), `on` or `off`. Off
    /// when missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pen_only: Option<String>,
    /// Windows presenter: the monitor or window being shared (W4), as written by the Windows
    /// crate (`monitor:<name>` or `window:<class><TAB><title>`). Opaque here; missing or
    /// unreadable means the main monitor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_target: Option<String>,
    /// Settings (gear) "Debug": shows developer tools such as the hardware test checklist on
    /// the start screen, `on` or `off`. Off when missing or unreadable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debug: Option<String>,
}

/// A viewer ☰ menu choice kept for the next start ([`viewer_choice_saved`]). Pen and the
/// no-video modes are not among them on purpose: they act on the presenter (a tap clicks
/// there, video stops), so every start begins without them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewerChoice {
    PowerPoint,
    PixelExact,
    Fullscreen,
    /// Pen mode forwards only the stylus (Android).
    PenOnly,
}

impl ViewerChoice {
    fn slot(self, s: &mut Settings) -> &mut Option<String> {
        match self {
            Self::PowerPoint => &mut s.powerpoint,
            Self::PixelExact => &mut s.pixel_exact,
            Self::Fullscreen => &mut s.fullscreen,
            Self::PenOnly => &mut s.pen_only,
        }
    }
}

impl Settings {
    pub fn path(dir: &Path) -> std::path::PathBuf {
        dir.join("settings.json")
    }

    pub fn load(dir: &Path) -> Self {
        let path = Self::path(dir);
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                tracing::warn!("ignoring unreadable {}: {e}", path.display());
                Self::default()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => {
                tracing::warn!("ignoring unreadable {}: {e}", path.display());
                Self::default()
            }
        }
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let path = Self::path(dir);
        let bytes = serde_json::to_vec_pretty(self)?;
        std::fs::write(&path, bytes).with_context(|| format!("writing {}", path.display()))?;
        Ok(())
    }
}

/// Persist the presenter's cursor mode, frame-rate cap and FEC setting for
/// the next start.
pub fn save_capture(
    config_dir: &Path,
    mode: &str,
    cursor: &str,
    fps: &str,
    fec: &str,
    adaptive: bool,
) -> Result<()> {
    let mut settings = Settings::load(config_dir);
    let adaptive = if adaptive { "on" } else { "off" };
    if settings.mode.as_deref() == Some(mode)
        && settings.cursor.as_deref() == Some(cursor)
        && settings.fps.as_deref() == Some(fps)
        && settings.fec.as_deref() == Some(fec)
        && settings.adaptive_bitrate.as_deref() == Some(adaptive)
    {
        return Ok(());
    }
    settings.mode = Some(mode.to_owned());
    settings.cursor = Some(cursor.to_owned());
    settings.fps = Some(fps.to_owned());
    settings.fec = Some(fec.to_owned());
    settings.adaptive_bitrate = Some(adaptive.to_owned());
    settings.save(config_dir)
}

/// The saved Windows presenter target (monitor or window), `None` when nothing is saved.
pub fn capture_target_saved(config_dir: &Path) -> Option<String> {
    Settings::load(config_dir).capture_target
}

/// Persist the Windows presenter target (`None` forgets it), keeping every other setting.
pub fn save_capture_target(config_dir: &Path, target: Option<&str>) -> Result<()> {
    let mut settings = Settings::load(config_dir);
    let value = target.map(str::to_owned);
    if settings.capture_target == value {
        return Ok(());
    }
    settings.capture_target = value;
    settings.save(config_dir)
}

/// The saved "Enable pen pressure" choice (D26). Off unless `settings.json` says `on`
/// (missing, junk or an unreadable file all mean off).
pub fn pen_pressure_saved(config_dir: &Path) -> bool {
    Settings::load(config_dir).pen_pressure.as_deref() == Some("on")
}

/// Persist the "Enable pen pressure" choice, keeping every other setting.
pub fn save_pen_pressure(config_dir: &Path, on: bool) -> Result<()> {
    let mut settings = Settings::load(config_dir);
    let value = if on { "on" } else { "off" };
    if settings.pen_pressure.as_deref() == Some(value) {
        return Ok(());
    }
    settings.pen_pressure = Some(value.to_owned());
    settings.save(config_dir)
}

/// The saved "Use the FilmCraft encoder" choice. Off unless `settings.json` says `on`
/// (missing, junk or an unreadable file all mean off).
pub fn filmcraft_encoder_saved(config_dir: &Path) -> bool {
    Settings::load(config_dir).filmcraft_encoder.as_deref() == Some("on")
}

/// Persist the "Use the FilmCraft encoder" choice, keeping every other setting.
pub fn save_filmcraft_encoder(config_dir: &Path, on: bool) -> Result<()> {
    let mut settings = Settings::load(config_dir);
    let value = if on { "on" } else { "off" };
    if settings.filmcraft_encoder.as_deref() == Some(value) {
        return Ok(());
    }
    settings.filmcraft_encoder = Some(value.to_owned());
    settings.save(config_dir)
}

/// The saved Settings "Debug" toggle. Off unless `settings.json` says `on`.
pub fn debug_saved(config_dir: &Path) -> bool {
    Settings::load(config_dir).debug.as_deref() == Some("on")
}

/// Persist the Settings "Debug" toggle, keeping every other setting.
pub fn save_debug(config_dir: &Path, on: bool) -> Result<()> {
    let mut settings = Settings::load(config_dir);
    let value = if on { "on" } else { "off" };
    if settings.debug.as_deref() == Some(value) {
        return Ok(());
    }
    settings.debug = Some(value.to_owned());
    settings.save(config_dir)
}

/// The viewer's saved "Show statistics" choice. On unless `settings.json` says `off`
/// (missing, junk or an unreadable file all mean on).
pub fn show_stats_saved(config_dir: &Path) -> bool {
    Settings::load(config_dir).show_stats.as_deref() != Some("off")
}

/// Persist the viewer's "Show statistics" choice, keeping every other setting.
pub fn save_show_stats(config_dir: &Path, on: bool) -> Result<()> {
    let mut settings = Settings::load(config_dir);
    let value = if on { "on" } else { "off" };
    if settings.show_stats.as_deref() == Some(value) {
        return Ok(());
    }
    settings.show_stats = Some(value.to_owned());
    settings.save(config_dir)
}

/// A saved viewer choice: `on`/`off`, or `default` when missing or unreadable.
pub fn viewer_choice_saved(config_dir: &Path, choice: ViewerChoice, default: bool) -> bool {
    match choice.slot(&mut Settings::load(config_dir)).as_deref() {
        Some("on") => true,
        Some("off") => false,
        _ => default,
    }
}

/// Persist a viewer choice, keeping every other setting.
pub fn save_viewer_choice(config_dir: &Path, choice: ViewerChoice, on: bool) -> Result<()> {
    let mut settings = Settings::load(config_dir);
    let value = if on { "on" } else { "off" };
    let slot = choice.slot(&mut settings);
    if slot.as_deref() == Some(value) {
        return Ok(());
    }
    *slot = Some(value.to_owned());
    settings.save(config_dir)
}

/// The viewer's saved "Minimum bitrate" (kbit/s, 0 = automatic).
pub fn min_bitrate_saved(config_dir: &Path) -> u32 {
    Settings::load(config_dir).min_bitrate_kbps.unwrap_or(0)
}

/// Persist the viewer's "Minimum bitrate" (0 = automatic, stored as missing), keeping every
/// other setting.
pub fn save_min_bitrate(config_dir: &Path, kbps: u32) -> Result<()> {
    let mut settings = Settings::load(config_dir);
    let value = (kbps > 0).then_some(kbps);
    if settings.min_bitrate_kbps == value {
        return Ok(());
    }
    settings.min_bitrate_kbps = value;
    settings.save(config_dir)
}

/// `MIRRORWIRE_PORT` when it is set to a valid `u16` (including `0`).
pub fn port_from_env() -> Option<u16> {
    let raw = std::env::var("MIRRORWIRE_PORT").ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.parse::<u16>() {
        Ok(port) => Some(port),
        Err(_) => {
            tracing::warn!("invalid MIRRORWIRE_PORT={raw:?}, ignoring");
            None
        }
    }
}

/// Resolve the presenter UDP port.
///
/// Precedence: `cli` (including `--port 0` for an ephemeral bind), then
/// `MIRRORWIRE_PORT`, then `settings.json`, then [`DEFAULT_PORT`].
pub fn resolve_port(cli: Option<u16>, config_dir: &Path) -> u16 {
    if let Some(port) = cli {
        return port;
    }
    if let Some(port) = port_from_env() {
        return port;
    }
    match Settings::load(config_dir).port {
        Some(0) => {
            tracing::warn!("ignoring saved port 0; using the default {DEFAULT_PORT}");
            DEFAULT_PORT
        }
        Some(port) => port,
        None => DEFAULT_PORT,
    }
}

/// Persist a UI-chosen port for the next start (not `0`).
pub fn save_port(config_dir: &Path, port: u16) -> Result<()> {
    if port == 0 {
        anyhow::bail!("port 0 is not saved; it only means 'pick an ephemeral port' for this run");
    }
    let mut settings = Settings::load(config_dir);
    if settings.port == Some(port) {
        return Ok(());
    }
    settings.port = Some(port);
    settings.save(config_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Env mutations in this module must be serial: cargo can run tests in parallel.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn temp_dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mirrorwire-settings-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn with_env<T>(value: Option<&str>, f: impl FnOnce() -> T) -> T {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("MIRRORWIRE_PORT").ok();
        match value {
            Some(v) => std::env::set_var("MIRRORWIRE_PORT", v),
            None => std::env::remove_var("MIRRORWIRE_PORT"),
        }
        let result = f();
        match prev {
            Some(v) => std::env::set_var("MIRRORWIRE_PORT", v),
            None => std::env::remove_var("MIRRORWIRE_PORT"),
        }
        result
    }

    #[test]
    fn missing_file_is_default() {
        let dir = temp_dir();
        assert_eq!(Settings::load(&dir), Settings::default());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = temp_dir();
        let settings = Settings {
            port: Some(47901),
            mode: Some("extend".into()),
            cursor: Some("embedded".into()),
            fps: Some("max".into()),
            fec: Some("20%".into()),
            adaptive_bitrate: Some("on".into()),
            pen_pressure: Some("on".into()),
            filmcraft_encoder: Some("on".into()),
            show_stats: Some("off".into()),
            min_bitrate_kbps: Some(12_000),
            powerpoint: Some("on".into()),
            pixel_exact: Some("off".into()),
            fullscreen: Some("on".into()),
            pen_only: Some("on".into()),
            capture_target: Some("window:Notepad\tUntitled - Notepad".into()),
            debug: Some("on".into()),
        };
        settings.save(&dir).unwrap();
        assert_eq!(Settings::load(&dir), settings);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ignores_unknown_fields() {
        let dir = temp_dir();
        std::fs::write(Settings::path(&dir), r#"{"port": 47001, "future": true}"#).unwrap();
        assert_eq!(Settings::load(&dir).port, Some(47001));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn capture_settings_keep_the_port() {
        let dir = temp_dir();
        save_port(&dir, 47555).unwrap();
        save_capture(&dir, "extend", "separate", "60", "auto", false).unwrap();
        let s = Settings::load(&dir);
        assert_eq!(
            (s.port, s.cursor.as_deref(), s.fps.as_deref()),
            (Some(47555), Some("separate"), Some("60"))
        );
        assert_eq!(s.mode.as_deref(), Some("extend"));
        assert_eq!(s.fec.as_deref(), Some("auto"));
        assert_eq!(s.adaptive_bitrate.as_deref(), Some("off"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn pen_pressure_is_off_by_default_and_persists() {
        let dir = temp_dir();
        assert!(!pen_pressure_saved(&dir));
        save_port(&dir, 47555).unwrap();
        save_pen_pressure(&dir, true).unwrap();
        assert!(pen_pressure_saved(&dir));
        // Other settings survive, and saving capture settings keeps the pen choice.
        save_capture(&dir, "mirror", "separate", "60", "auto", true).unwrap();
        let s = Settings::load(&dir);
        assert_eq!(s.port, Some(47555));
        assert_eq!(s.pen_pressure.as_deref(), Some("on"));
        save_pen_pressure(&dir, false).unwrap();
        assert!(!pen_pressure_saved(&dir));
        // Junk or a broken file means off, never a crash.
        std::fs::write(Settings::path(&dir), r#"{"pen_pressure": "maybe"}"#).unwrap();
        assert!(!pen_pressure_saved(&dir));
        std::fs::write(Settings::path(&dir), b"{not json").unwrap();
        assert!(!pen_pressure_saved(&dir));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn debug_is_off_by_default_and_persists() {
        let dir = temp_dir();
        assert!(!debug_saved(&dir));
        save_port(&dir, 47556).unwrap();
        save_debug(&dir, true).unwrap();
        assert!(debug_saved(&dir));
        assert_eq!(Settings::load(&dir).port, Some(47556));
        save_debug(&dir, false).unwrap();
        assert!(!debug_saved(&dir));
        std::fs::write(Settings::path(&dir), r#"{"debug": 1}"#).unwrap();
        assert!(!debug_saved(&dir));
    }

    #[test]
    fn filmcraft_encoder_is_off_by_default_and_persists() {
        let dir = temp_dir();
        assert!(!filmcraft_encoder_saved(&dir));
        save_port(&dir, 47555).unwrap();
        save_filmcraft_encoder(&dir, true).unwrap();
        assert!(filmcraft_encoder_saved(&dir));
        // Other settings survive, and saving capture settings keeps the encoder choice.
        save_capture(&dir, "mirror", "separate", "60", "auto", true).unwrap();
        let s = Settings::load(&dir);
        assert_eq!(s.port, Some(47555));
        assert_eq!(s.filmcraft_encoder.as_deref(), Some("on"));
        save_filmcraft_encoder(&dir, false).unwrap();
        assert!(!filmcraft_encoder_saved(&dir));
        // Junk or a broken file means off, never a crash.
        std::fs::write(Settings::path(&dir), r#"{"filmcraft_encoder": 7}"#).unwrap();
        assert!(!filmcraft_encoder_saved(&dir));
        std::fs::write(Settings::path(&dir), b"{not json").unwrap();
        assert!(!filmcraft_encoder_saved(&dir));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn viewer_choices_keep_their_default_until_saved() {
        let dir = temp_dir();
        use ViewerChoice::*;
        assert!(viewer_choice_saved(&dir, PowerPoint, true));
        assert!(!viewer_choice_saved(&dir, PowerPoint, false));
        save_min_bitrate(&dir, 9_000).unwrap();
        save_viewer_choice(&dir, PowerPoint, false).unwrap();
        save_viewer_choice(&dir, PixelExact, true).unwrap();
        save_viewer_choice(&dir, Fullscreen, true).unwrap();
        assert!(!viewer_choice_saved(&dir, PowerPoint, true));
        assert!(viewer_choice_saved(&dir, PixelExact, false));
        assert!(viewer_choice_saved(&dir, Fullscreen, false));
        assert!(!viewer_choice_saved(&dir, PenOnly, false), "off by default");
        save_viewer_choice(&dir, PenOnly, true).unwrap();
        assert!(viewer_choice_saved(&dir, PenOnly, false), "remembered");
        assert!(viewer_choice_saved(&dir, Fullscreen, false), "others stay");
        save_viewer_choice(&dir, PenOnly, false).unwrap();
        assert!(!viewer_choice_saved(&dir, PenOnly, true));
        assert_eq!(min_bitrate_saved(&dir), 9_000, "other settings survive");
        save_viewer_choice(&dir, Fullscreen, false).unwrap();
        assert!(!viewer_choice_saved(&dir, Fullscreen, true));
        // Junk means the default, never a crash.
        std::fs::write(Settings::path(&dir), r#"{"powerpoint": "maybe"}"#).unwrap();
        assert!(viewer_choice_saved(&dir, PowerPoint, true));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn min_bitrate_is_automatic_by_default_and_persists() {
        let dir = temp_dir();
        assert_eq!(min_bitrate_saved(&dir), 0);
        save_show_stats(&dir, false).unwrap();
        save_min_bitrate(&dir, 15_000).unwrap();
        assert_eq!(min_bitrate_saved(&dir), 15_000);
        assert!(!show_stats_saved(&dir), "other settings survive");
        save_min_bitrate(&dir, 0).unwrap();
        assert_eq!(Settings::load(&dir).min_bitrate_kbps, None);
        // A broken file means automatic, never a crash.
        std::fs::write(Settings::path(&dir), r#"{"min_bitrate_kbps": -5}"#).unwrap();
        assert_eq!(min_bitrate_saved(&dir), 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn show_stats_is_on_by_default_and_persists() {
        let dir = temp_dir();
        assert!(show_stats_saved(&dir));
        save_port(&dir, 47555).unwrap();
        save_pen_pressure(&dir, true).unwrap();
        save_capture(&dir, "extend", "embedded", "30", "auto", true).unwrap();
        save_show_stats(&dir, false).unwrap();
        assert!(!show_stats_saved(&dir));
        // Other settings survive the stats choice, and the stats choice survives them.
        let s = Settings::load(&dir);
        assert_eq!(s.port, Some(47555));
        assert_eq!(s.pen_pressure.as_deref(), Some("on"));
        assert_eq!(s.mode.as_deref(), Some("extend"));
        assert_eq!(s.cursor.as_deref(), Some("embedded"));
        save_pen_pressure(&dir, false).unwrap();
        assert!(!show_stats_saved(&dir));
        save_show_stats(&dir, true).unwrap();
        assert!(show_stats_saved(&dir));
        assert_eq!(Settings::load(&dir).show_stats.as_deref(), Some("on"));
        assert_eq!(Settings::load(&dir).port, Some(47555));
        // Junk, a wrong type, or a broken file means on, never a crash.
        std::fs::write(Settings::path(&dir), r#"{"show_stats": "maybe"}"#).unwrap();
        assert!(show_stats_saved(&dir));
        std::fs::write(Settings::path(&dir), r#"{"show_stats": false}"#).unwrap();
        assert!(show_stats_saved(&dir));
        std::fs::write(Settings::path(&dir), b"{not json").unwrap();
        assert!(show_stats_saved(&dir));
        std::fs::remove_file(Settings::path(&dir)).unwrap();
        assert!(show_stats_saved(&dir));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn resolve_precedence() {
        let dir = temp_dir();
        save_port(&dir, 47100).unwrap();
        with_env(None, || {
            assert_eq!(resolve_port(Some(0), &dir), 0);
            assert_eq!(resolve_port(Some(47200), &dir), 47200);
        });
        with_env(Some("47300"), || {
            assert_eq!(resolve_port(None, &dir), 47300);
            assert_eq!(resolve_port(Some(47400), &dir), 47400);
        });
        with_env(None, || {
            assert_eq!(resolve_port(None, &dir), 47100);
        });
        with_env(Some("not-a-port"), || {
            assert_eq!(resolve_port(None, &dir), 47100);
        });
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn resolve_default_when_nothing_is_set() {
        let dir = temp_dir();
        with_env(None, || {
            assert_eq!(resolve_port(None, &dir), DEFAULT_PORT);
        });
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn saved_zero_is_ignored() {
        let dir = temp_dir();
        Settings {
            port: Some(0),
            ..Default::default()
        }
        .save(&dir)
        .unwrap();
        with_env(None, || {
            assert_eq!(resolve_port(None, &dir), DEFAULT_PORT);
        });
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_capture_target_is_saved_alone_and_forgotten_with_none() {
        let dir = temp_dir();
        save_capture_target(&dir, Some("monitor:\\\\.\\DISPLAY2")).unwrap();
        save_min_bitrate(&dir, 5000).unwrap();
        assert_eq!(
            capture_target_saved(&dir).as_deref(),
            Some("monitor:\\\\.\\DISPLAY2")
        );
        assert_eq!(min_bitrate_saved(&dir), 5000);
        save_capture_target(&dir, None).unwrap();
        assert_eq!(capture_target_saved(&dir), None);
        assert_eq!(min_bitrate_saved(&dir), 5000);
        std::fs::remove_dir_all(&dir).ok();
    }
}
