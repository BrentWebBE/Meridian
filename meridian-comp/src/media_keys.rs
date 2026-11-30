//! Volume, microphone, brightness and media player keys (plan item 2).
//!
//! Everything here can block (a process to start, D-Bus calls), so none of
//! it runs on the compositor's main loop. One worker thread takes actions
//! from a channel and sends the new level back through a calloop channel;
//! the main loop puts it in the published state, and the bar shows it as
//! the on-screen display.
//!
//! - volume and microphone: PipeWire's `wpctl` (already used by the bar);
//! - brightness: read from /sys/class/backlight, set through logind's
//!   `Session.SetBrightness`, which needs no root;
//! - play/pause, next, previous: the MPRIS D-Bus interface of whichever
//!   player is playing (or else the first one found).

use std::{path::Path, process::Command, sync::mpsc};

use meridian_common::{config::Action, ipc::OsdKind};
use smithay::reexports::calloop::channel;

/// A new level to show: kind, 0.0..=1.0, muted.
pub type Level = (OsdKind, f64, bool);

/// Volume and brightness change by this fraction per key press.
const STEP: f64 = 0.05;

/// Start the worker. The main loop sends actions on the returned sender and
/// reads levels from the channel.
pub fn start() -> std::io::Result<(channel::Channel<Level>, mpsc::Sender<Action>)> {
    let (levels, level_source) = channel::channel();
    let (actions, action_source) = mpsc::channel::<Action>();
    std::thread::Builder::new()
        .name("media-keys".into())
        .spawn(move || {
            let mut buses = Buses::default();
            while let Ok(action) = action_source.recv() {
                if let Some(level) = run(&action, &mut buses) {
                    let _ = levels.send(level);
                }
            }
        })?;
    Ok((level_source, actions))
}

/// D-Bus connections, made on first use and kept.
#[derive(Default)]
struct Buses {
    system: Option<zbus::Connection>,
    session: Option<zbus::Connection>,
}

fn run(action: &Action, buses: &mut Buses) -> Option<Level> {
    let percent = format!("{}%", (STEP * 100.0) as u32);
    match action {
        Action::VolumeUp => volume(
            "@DEFAULT_AUDIO_SINK@",
            &[
                "set-volume",
                "-l",
                "1.0",
                "@DEFAULT_AUDIO_SINK@",
                &format!("{percent}+"),
            ],
            OsdKind::Volume,
        ),
        Action::VolumeDown => volume(
            "@DEFAULT_AUDIO_SINK@",
            &["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{percent}-")],
            OsdKind::Volume,
        ),
        Action::VolumeMute => volume(
            "@DEFAULT_AUDIO_SINK@",
            &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"],
            OsdKind::Volume,
        ),
        Action::MicMute => volume(
            "@DEFAULT_AUDIO_SOURCE@",
            &["set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle"],
            OsdKind::Microphone,
        ),
        Action::BrightnessUp => brightness(true, buses),
        Action::BrightnessDown => brightness(false, buses),
        Action::MediaPlayPause => media("PlayPause", buses),
        Action::MediaNext => media("Next", buses),
        Action::MediaPrevious => media("Previous", buses),
        _ => None,
    }
}

// ---- volume ------------------------------------------------------------------

fn volume(device: &str, change: &[&str], kind: OsdKind) -> Option<Level> {
    match Command::new("wpctl").args(change).status() {
        Ok(status) if status.success() => {}
        Ok(status) => {
            tracing::warn!("wpctl {change:?} failed ({status})");
            return None;
        }
        Err(err) => {
            tracing::warn!("volume keys need wpctl (WirePlumber): {err}");
            return None;
        }
    }
    let output = Command::new("wpctl")
        .args(["get-volume", device])
        .output()
        .ok()?;
    let (level, muted) =
        meridian_common::audio::parse_volume(&String::from_utf8_lossy(&output.stdout))?;
    Some((kind, level.clamp(0.0, 1.0), muted))
}

// ---- brightness ----------------------------------------------------------------

/// The new raw brightness one step up or down. Never 0: a black screen is
/// not "dim", and it would look like the computer died.
pub fn brightness_step(current: u32, max: u32, up: bool) -> u32 {
    if max == 0 {
        return 0;
    }
    let step = ((max as f64 * STEP).round() as u32).max(1);
    let next = if up {
        current.saturating_add(step)
    } else {
        current.saturating_sub(step)
    };
    next.clamp(1, max)
}

/// Which backlight to use: the kernel calls GPU-driver ones "raw", then
/// "platform", then "firmware". Prefer them in that order; ties by name.
pub fn pick_backlight(devices: &[(String, String)]) -> Option<String> {
    let rank = |kind: &str| match kind {
        "raw" => 0,
        "platform" => 1,
        "firmware" => 2,
        _ => 3,
    };
    devices
        .iter()
        .min_by(|a, b| rank(&a.1).cmp(&rank(&b.1)).then(a.0.cmp(&b.0)))
        .map(|(name, _)| name.clone())
}

fn read_number(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn brightness(up: bool, buses: &mut Buses) -> Option<Level> {
    let root = Path::new("/sys/class/backlight");
    let devices: Vec<(String, String)> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = std::fs::read_to_string(entry.path().join("type"))
                .unwrap_or_default()
                .trim()
                .to_string();
            (name, kind)
        })
        .collect();
    let Some(name) = pick_backlight(&devices) else {
        tracing::info!("brightness keys: no backlight (an external monitor, or nested)");
        return None;
    };
    let current = read_number(&root.join(&name).join("brightness"))?;
    let max = read_number(&root.join(&name).join("max_brightness"))?;
    let next = brightness_step(current, max, up);

    let set = zbus::block_on(async {
        if buses.system.is_none() {
            buses.system = Some(zbus::Connection::system().await?);
        }
        let Some(bus) = &buses.system else {
            unreachable!()
        };
        // "auto" is the session of the caller: ours.
        bus.call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1/session/auto",
            Some("org.freedesktop.login1.Session"),
            "SetBrightness",
            &("backlight", name.as_str(), next),
        )
        .await
        .map(|_| ())
    });
    if let Err(err) = set {
        tracing::warn!("logind did not set the brightness: {err}");
        return None;
    }
    Some((OsdKind::Brightness, next as f64 / max as f64, false))
}

// ---- media players -------------------------------------------------------------

/// The player to steer: the one playing, else a paused one, else the first.
pub fn pick_player(players: &[(String, String)]) -> Option<&str> {
    let with = |status: &str| players.iter().find(|(_, s)| s == status);
    with("Playing")
        .or_else(|| with("Paused"))
        .or_else(|| players.first())
        .map(|(name, _)| name.as_str())
}

fn media(method: &str, buses: &mut Buses) -> Option<Level> {
    let result: zbus::Result<()> = zbus::block_on(async {
        if buses.session.is_none() {
            buses.session = Some(zbus::Connection::session().await?);
        }
        let Some(bus) = &buses.session else {
            unreachable!()
        };
        let dbus = zbus::fdo::DBusProxy::new(bus).await?;
        let mut players = Vec::new();
        for name in dbus.list_names().await? {
            if !name.starts_with("org.mpris.MediaPlayer2.") {
                continue;
            }
            let status = zbus::Proxy::new(
                bus,
                name.to_string(),
                "/org/mpris/MediaPlayer2",
                "org.mpris.MediaPlayer2.Player",
            )
            .await?
            .get_property::<String>("PlaybackStatus")
            .await
            .unwrap_or_default();
            players.push((name.to_string(), status));
        }
        let Some(player) = pick_player(&players) else {
            tracing::info!("media keys: no media player is running");
            return Ok(());
        };
        bus.call_method(
            Some(player),
            "/org/mpris/MediaPlayer2",
            Some("org.mpris.MediaPlayer2.Player"),
            method,
            &(),
        )
        .await
        .map(|_| ())
    });
    if let Err(err) = result {
        tracing::warn!("media key {method}: {err}");
    }
    None // no on-screen display for these
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brightness_moves_five_percent_and_never_reaches_black() {
        assert_eq!(brightness_step(500, 1000, true), 550);
        assert_eq!(brightness_step(500, 1000, false), 450);
        assert_eq!(
            brightness_step(980, 1000, true),
            1000,
            "stops at the maximum"
        );
        assert_eq!(brightness_step(30, 1000, false), 1, "never 0");
        assert_eq!(
            brightness_step(3, 10, true),
            4,
            "at least one step on coarse panels"
        );
        assert_eq!(brightness_step(0, 0, true), 0);
    }

    #[test]
    fn gpu_backlight_wins_over_firmware() {
        let devices = vec![
            ("acpi_video0".to_string(), "firmware".to_string()),
            ("amdgpu_bl1".to_string(), "raw".to_string()),
        ];
        assert_eq!(pick_backlight(&devices).as_deref(), Some("amdgpu_bl1"));
        assert_eq!(pick_backlight(&[]), None);
    }

    #[test]
    fn the_playing_player_gets_the_key() {
        let players = vec![
            (
                "org.mpris.MediaPlayer2.firefox".to_string(),
                "Paused".to_string(),
            ),
            (
                "org.mpris.MediaPlayer2.spotify".to_string(),
                "Playing".to_string(),
            ),
        ];
        assert_eq!(
            pick_player(&players),
            Some("org.mpris.MediaPlayer2.spotify")
        );
        let none_playing = vec![
            (
                "org.mpris.MediaPlayer2.a".to_string(),
                "Stopped".to_string(),
            ),
            ("org.mpris.MediaPlayer2.b".to_string(), "Paused".to_string()),
        ];
        assert_eq!(pick_player(&none_playing), Some("org.mpris.MediaPlayer2.b"));
        assert_eq!(pick_player(&[]), None);
    }
}
