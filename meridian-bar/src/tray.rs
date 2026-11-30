//! The tray at the right of the bar: network, volume and the notification bell.
//! (The battery lives in main.rs; it only reads two small files.)
//!
//! Nothing here may block the UI: slow sources are asked asynchronously.


use gtk::{gio, glib, prelude::*};

// ---- network ---------------------------------------------------------------

/// Keep the network icon current: Wi-Fi, wired or offline.
pub fn watch_network(image: &gtk::Image) {
    // GIO watches the kernel's network state and tells us when it changes.
    let monitor = gio::NetworkMonitor::default();
    update_network(image, monitor.is_network_available());
    monitor.connect_network_changed(glib::clone!(
        #[weak]
        image,
        move |_, available| update_network(&image, available)
    ));
    // The monitor is a process-wide singleton, so the handler stays alive.
}

fn update_network(image: &gtk::Image, available: bool) {
    let (icon, text) = match (available, wireless_is_up()) {
        (false, _) => ("network-offline-symbolic", "Offline"),
        (true, true) => ("network-wireless-signal-good-symbolic", "Wi-Fi connected"),
        (true, false) => ("network-wired-symbolic", "Wired network"),
    };
    image.set_icon_name(Some(icon));
    image.set_tooltip_text(Some(text));
}

/// True if a Wi-Fi interface is up. Wireless interfaces have a `wireless`
/// directory in sysfs.
fn wireless_is_up() -> bool {
    let Ok(interfaces) = std::fs::read_dir("/sys/class/net") else {
        return false;
    };
    interfaces.flatten().any(|entry| {
        let path = entry.path();
        path.join("wireless").exists()
            && std::fs::read_to_string(path.join("operstate")).is_ok_and(|state| state.trim() == "up")
    })
}

// ---- volume ----------------------------------------------------------------

/// Show the output volume, asking PipeWire's `wpctl` every few seconds.
/// Hidden if `wpctl` is not installed.
pub fn watch_volume(image: &gtk::Image) {
    let image = image.clone();
    // An async block on the GTK main loop: `await` waits without freezing the UI.
    glib::spawn_future_local(async move {
        loop {
            match read_volume().await {
                Some((level, muted)) => {
                    image.set_icon_name(Some(volume_icon(level, muted)));
                    let percent = (level * 100.0).round() as u32;
                    image.set_tooltip_text(Some(&if muted {
                        "Muted".to_string()
                    } else {
                        format!("Volume {percent}%")
                    }));
                    image.set_visible(true);
                }
                None => image.set_visible(false),
            }
            glib::timeout_future_seconds(3).await;
        }
    });
}

async fn read_volume() -> Option<(f64, bool)> {
    let process = gio::Subprocess::newv(
        &["wpctl".as_ref(), "get-volume".as_ref(), "@DEFAULT_AUDIO_SINK@".as_ref()],
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    )
    .ok()?;
    let (stdout, _) = process.communicate_utf8_future(None).await.ok()?;
    meridian_common::audio::parse_volume(&stdout?)
}

pub fn volume_icon(level: f64, muted: bool) -> &'static str {
    if muted || level <= 0.0 {
        "audio-volume-muted-symbolic"
    } else if level < 0.34 {
        "audio-volume-low-symbolic"
    } else if level < 0.67 {
        "audio-volume-medium-symbolic"
    } else {
        "audio-volume-high-symbolic"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_icon_follows_level() {
        assert_eq!(volume_icon(0.9, false), "audio-volume-high-symbolic");
        assert_eq!(volume_icon(0.5, false), "audio-volume-medium-symbolic");
        assert_eq!(volume_icon(0.1, false), "audio-volume-low-symbolic");
        assert_eq!(volume_icon(0.9, true), "audio-volume-muted-symbolic");
    }
}
