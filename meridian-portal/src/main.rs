//! `meridian-portal`: Terra's backend for xdg-desktop-portal (issue #59).
//!
//! It implements `org.freedesktop.impl.portal.Settings` for the
//! `org.freedesktop.appearance` namespace, which GTK 4 / libadwaita, Qt 6
//! and browsers read to pick dark or light:
//!   - `color-scheme`: 1 = dark, 2 = light, 0 = no preference;
//!   - `accent-color`: the mood's accent as (r, g, b) in 0..1;
//!   - `contrast`: 0 = normal.
//!
//! The mood comes from the compositor (the `theme` in its published state),
//! so apps change the moment Terra does. Nothing is written to gsettings or
//! dconf: another desktop of the same user keeps its own choice.
//!
//! D-Bus starts this program the first time a portal asks; it ends when the
//! compositor's IPC socket closes (the session is over).

mod scheme;

use std::{collections::HashMap, io::BufRead, os::unix::net::UnixStream};

use futures_util::StreamExt;
use meridian_common::ipc::{SOCKET_ENV, State};
use scheme::Appearance;
use zbus::{OwnedVariant as OwnedValue, Variant as Value, object_server::SignalEmitter};

const BUS_NAME: &str = "org.freedesktop.impl.portal.desktop.meridian";
const OBJECT_PATH: &str = "/org/freedesktop/portal/desktop";
const NAMESPACE: &str = "org.freedesktop.appearance";

struct Settings {
    current: std::sync::Arc<std::sync::Mutex<Appearance>>,
}

impl Settings {
    fn now(&self) -> Appearance {
        *self
            .current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Settings")]
impl Settings {
    /// Everything in the namespaces asked for. Patterns may end in `*`;
    /// an empty list means all.
    fn read_all(&self, namespaces: Vec<String>) -> HashMap<String, HashMap<String, OwnedValue>> {
        let wanted = namespaces.is_empty()
            || namespaces
                .iter()
                .any(|pattern| match pattern.strip_suffix('*') {
                    Some(prefix) => NAMESPACE.starts_with(prefix),
                    None => pattern == NAMESPACE,
                });
        let mut all = HashMap::new();
        if wanted {
            all.insert(NAMESPACE.to_string(), self.now().values());
        }
        all
    }

    fn read(&self, namespace: &str, key: &str) -> zbus::fdo::Result<OwnedValue> {
        if namespace == NAMESPACE
            && let Some(value) = self.now().values().remove(key)
        {
            return Ok(value);
        }
        Err(zbus::fdo::Error::Failed(format!(
            "no setting {namespace} {key}"
        )))
    }

    #[zbus(signal)]
    async fn setting_changed(
        emitter: &SignalEmitter<'_>,
        namespace: &str,
        key: &str,
        value: Value<'_>,
    ) -> zbus::Result<()>;

    #[zbus(property)]
    fn version(&self) -> u32 {
        2
    }
}

fn main() {
    if let Err(err) = zbus::block_on(run()) {
        eprintln!("meridian-portal: {err}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    // The compositor's state, read on a plain thread (blocking socket) and
    // handed over through a channel. The first state arrives at once.
    let socket = std::env::var_os(SOCKET_ENV)
        .ok_or("MERIDIAN_SOCKET is not set: not started in a Terra session")?;
    let stream = UnixStream::connect(socket)?;
    let (states, updates) = async_channel::unbounded::<State>();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stream).lines() {
            let Ok(line) = line else { break };
            if let Ok(state) = serde_json::from_str::<State>(&line)
                && states.send_blocking(state).is_err()
            {
                break;
            }
        }
        // The socket closed: the session is over. Closing the channel ends `run`.
    });

    let mut updates = std::pin::pin!(updates);
    let first = updates
        .next()
        .await
        .ok_or("the compositor closed its socket at once")?;
    let mut generation = first.config_generation;
    let mut current = Appearance::from_state(&first.theme);
    let shared = std::sync::Arc::new(std::sync::Mutex::new(current));
    let connection = zbus::connection::Builder::session()
        .name(BUS_NAME)
        .serve_at(
            OBJECT_PATH,
            Settings {
                current: shared.clone(),
            },
        )
        .build()
        .await?;
    let emitter = SignalEmitter::new(&connection, OBJECT_PATH)?;

    while let Some(state) = updates.next().await {
        // A new mood, or a changed config (app-color-scheme), may change it.
        if state.config_generation == generation && Appearance::from_state(&state.theme) == current
        {
            continue;
        }
        generation = state.config_generation;
        let next = Appearance::from_state(&state.theme);
        if next == current {
            continue;
        }
        *shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = next;
        let (old, new) = (current.values(), next.values());
        for (key, value) in &new {
            if old.get(key) != Some(value) {
                let value = Value::from(value.try_clone()?);
                Settings::setting_changed(&emitter, NAMESPACE, key, value).await?;
            }
        }
        current = next;
    }
    Ok(())
}
