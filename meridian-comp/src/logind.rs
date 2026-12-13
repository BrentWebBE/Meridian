//! Talking to systemd-logind: lock before sleep, `loginctl lock-session`,
//! and the session's `LockedHint`.
//!
//! D-Bus calls can block, so they never run on the compositor's main loop.
//! A worker thread owns the system-bus connection; it sends events to the
//! main loop through a calloop channel and takes commands back through an
//! async channel.
//!
//! Sleep works like this. At startup we take a "delay" inhibitor: logind
//! then waits (up to `InhibitDelayMaxSec`, 5 s by default) before suspending,
//! until we close the file descriptor it gave us. When `PrepareForSleep(true)`
//! arrives we start the lock screen, wait until it covers every monitor, and
//! only then close the descriptor. After waking (`PrepareForSleep(false)`) we
//! take a new inhibitor for the next time.
//!
//! Reference: cosmic-comp 1.11 does not handle `PrepareForSleep` (its open
//! issue #2078 describes NVIDIA suspend failures and a 60 s freeze from
//! that), and neither does niri 26.04, which leaves it to swayidle. We do it
//! in the compositor because the compositor is what decides what is on screen.

use std::os::fd::OwnedFd;

use futures_util::StreamExt;
use smithay::reexports::calloop::channel::{self, Sender};

/// What the worker tells the main loop.
#[derive(Debug)]
pub enum LogindEvent {
    /// A new sleep delay inhibitor; dropping it lets the system sleep.
    Inhibitor(OwnedFd),
    /// `true`: the system is about to sleep. `false`: it just woke up.
    PrepareForSleep(bool),
    /// Someone ran `loginctl lock-session` (or the equivalent).
    Lock,
    /// logind could not be reached; the reason is logged once.
    Unavailable(String),
}

/// What the main loop asks of the worker.
#[derive(Debug)]
pub enum LogindCommand {
    /// Take a new sleep delay inhibitor (after waking up).
    TakeInhibitor,
    /// Tell logind whether the session is locked (`SetLockedHint`).
    SetLockedHint(bool),
}

/// Start the worker. Returns the channel the main loop reads events from
/// and the sender for commands.
pub fn start() -> std::io::Result<(channel::Channel<LogindEvent>, async_channel::Sender<LogindCommand>)> {
    let (events, event_source) = channel::channel();
    let (commands, command_source) = async_channel::unbounded();
    std::thread::Builder::new()
        .name("logind".into())
        .spawn(move || {
            if let Err(err) = zbus::block_on(run(events.clone(), command_source)) {
                let _ = events.send(LogindEvent::Unavailable(err.to_string()));
            }
        })?;
    Ok((event_source, commands))
}

/// The signals and commands the worker reacts to, merged into one stream.
enum Input {
    PrepareForSleep(zbus::Message),
    Lock,
    Command(LogindCommand),
}

async fn run(events: Sender<LogindEvent>, commands: async_channel::Receiver<LogindCommand>) -> zbus::Result<()> {
    let connection = zbus::Connection::system().await?;
    let manager = zbus::Proxy::new(
        &connection,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .await?;

    // Subscribe before taking the inhibitor, so no signal is missed.
    let sleep_signals = manager.receive_signal("PrepareForSleep").await?;

    // Our session: from the environment if the display manager set it,
    // otherwise the session our process belongs to.
    let session_path: zbus::OwnedObjectPath = match std::env::var("XDG_SESSION_ID") {
        Ok(id) if !id.is_empty() => manager.call("GetSession", &(id,)).await?,
        _ => manager.call("GetSessionByPID", &(std::process::id(),)).await?,
    };
    let session = zbus::Proxy::new(
        &connection,
        "org.freedesktop.login1",
        session_path,
        "org.freedesktop.login1.Session",
    )
    .await?;
    let lock_signals = session.receive_signal("Lock").await?;

    take_inhibitor(&manager, &events).await;

    let inputs = futures_util::stream::select(
        futures_util::stream::select(
            sleep_signals.map(Input::PrepareForSleep),
            lock_signals.map(|_| Input::Lock),
        ),
        commands.map(Input::Command),
    );
    // The channel receiver must not move once polled, so pin the stream.
    let mut inputs = std::pin::pin!(inputs);
    while let Some(input) = inputs.next().await {
        match input {
            Input::PrepareForSleep(message) => {
                if let Ok(going_to_sleep) = message.body().deserialize::<bool>() {
                    let _ = events.send(LogindEvent::PrepareForSleep(going_to_sleep));
                }
            }
            Input::Lock => {
                let _ = events.send(LogindEvent::Lock);
            }
            Input::Command(LogindCommand::TakeInhibitor) => take_inhibitor(&manager, &events).await,
            Input::Command(LogindCommand::SetLockedHint(locked)) => {
                if let Err(err) = session.call_method("SetLockedHint", &(locked,)).await {
                    tracing::warn!("could not tell logind the session is {}: {err}", if locked { "locked" } else { "unlocked" });
                }
            }
        }
    }
    Ok(())
}

async fn take_inhibitor(manager: &zbus::Proxy<'_>, events: &Sender<LogindEvent>) {
    let reply: zbus::Result<zbus::OwnedFd> = manager
        .call("Inhibit", &("sleep", "Meridian", "Lock the screen before sleeping", "delay"))
        .await;
    match reply {
        Ok(fd) => {
            let _ = events.send(LogindEvent::Inhibitor(fd.into()));
        }
        Err(err) => tracing::warn!("could not delay sleep, so the lock screen may appear only after waking: {err}"),
    }
}
