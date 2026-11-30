//! Idle handling: screens off and lock after a time without input, apps that
//! hold that off (video players), and what happens around sleep.
//!
//! Cost when idle is the main design constraint. Input only stores a
//! timestamp; a single timer is armed for the next deadline (screens off or
//! lock) and, when it fires, checks the timestamp and re-arms itself. Once
//! both have happened the timer is dropped, so a locked, dark machine does
//! not wake up at all until the next key press.
//!
//! Two Wayland protocols are offered to clients:
//! - `ext-idle-notify-v1`, so programs can learn when the user is away;
//! - `zwp-idle-inhibit-v1`, so a video player can keep the screens on.
//!
//! Reference: niri 26.04 (`Niri::notify_activity`) tells idle-notify clients
//! about activity at most once per event-loop pass instead of once per input
//! event, and powers screens off by clearing the DRM surfaces so that the
//! next frame turns them on again in one atomic commit. We do the same.

use std::{
    os::fd::OwnedFd,
    time::{Duration, Instant},
};

use smithay::{
    reexports::{
        calloop::{
            RegistrationToken,
            timer::{TimeoutAction, Timer},
        },
        wayland_server::{Resource, protocol::wl_surface::WlSurface},
    },
    wayland::{
        idle_inhibit::IdleInhibitHandler,
        idle_notify::{IdleNotifierHandler, IdleNotifierState},
    },
};

use crate::{
    logind::{LogindCommand, LogindEvent},
    state::Meridian,
};

/// While an app inhibits idling, check this often whether it still does
/// (inhibiting surfaces can die without saying so).
const INHIBITED_RECHECK: Duration = Duration::from_secs(30);
/// Longest we hold off sleep waiting for the lock screen. logind's own
/// limit (`InhibitDelayMaxSec`) is 5 s by default.
const SLEEP_LOCK_WAIT: Duration = Duration::from_secs(3);

/// Idle state, kept in `Meridian::idle`.
pub struct Idle {
    /// The last keyboard, pointer or touch input.
    pub last_activity: Instant,
    /// Input arrived during this event-loop pass; tell idle-notify clients
    /// once at the end of the pass.
    activity_pending: bool,
    /// Surfaces of apps asking us not to go idle.
    inhibitors: Vec<WlSurface>,
    /// True while the screens are off because of inactivity.
    pub screens_off: bool,
    /// The idle timer, when armed.
    timer: Option<RegistrationToken>,
    /// logind's sleep delay lock; dropping it lets the system sleep.
    sleep_inhibitor: Option<OwnedFd>,
    /// Commands to the logind worker, when it runs (real session only).
    logind: Option<async_channel::Sender<LogindCommand>>,
    /// logind could not be reached; said once in the log.
    logind_failed: bool,
}

/// The next moment something is due: screens off or lock, whichever comes
/// first of those not done yet. `None` when nothing is left to do.
fn next_deadline(
    config: meridian_common::config::Idle,
    last_activity: Instant,
    now: Instant,
    screens_off: bool,
    locked: bool,
) -> Option<Instant> {
    let screens = (config.screen_off_after > 0 && !screens_off)
        .then(|| last_activity + Duration::from_secs(config.screen_off_after));
    let lock = (config.lock_after > 0 && !locked).then(|| last_activity + Duration::from_secs(config.lock_after));
    let next = [screens, lock].into_iter().flatten().min()?;
    Some(next.max(now)) // overdue: right away
}

impl Default for Idle {
    fn default() -> Self {
        Self {
            last_activity: Instant::now(),
            activity_pending: false,
            inhibitors: Vec::new(),
            screens_off: false,
            timer: None,
            sleep_inhibitor: None,
            logind: None,
            logind_failed: false,
        }
    }
}

impl IdleNotifierHandler for Meridian {
    fn idle_notifier_state(&mut self) -> &mut IdleNotifierState<Self> {
        &mut self.idle_notifier_state
    }
}

impl IdleInhibitHandler for Meridian {
    fn inhibit(&mut self, surface: WlSurface) {
        self.idle.inhibitors.push(surface);
        self.idle_inhibitors_changed();
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        self.idle.inhibitors.retain(|other| *other != surface);
        self.idle_inhibitors_changed();
    }
}

impl Meridian {
    /// Called for every input event that a person caused.
    pub fn idle_note_activity(&mut self) {
        self.idle.last_activity = Instant::now();
        self.idle.activity_pending = true;
        if self.idle.screens_off {
            self.set_screens_on(true);
        }
        if self.idle.timer.is_none() {
            self.idle_arm_timer();
        }
    }

    /// Called once after every pass of the event loop.
    pub fn idle_flush(&mut self) {
        if self.idle.activity_pending {
            self.idle.activity_pending = false;
            self.idle_notifier_state.notify_activity(&self.seat);
        }
    }

    /// Whether any live app currently asks us not to go idle.
    fn idle_inhibited(&mut self) -> bool {
        self.idle.inhibitors.retain(|surface| surface.is_alive());
        !self.idle.inhibitors.is_empty()
    }

    fn idle_inhibitors_changed(&mut self) {
        let inhibited = self.idle_inhibited();
        self.idle_notifier_state.set_is_inhibited(inhibited);
        if !inhibited {
            // Count from when the video stopped, not from the last key press
            // an hour ago: otherwise the screen would go dark right away.
            self.idle.last_activity = Instant::now();
        }
        self.idle_arm_timer();
    }

    /// (Re)start the idle timer for the next deadline. Also called after a
    /// config reload.
    pub fn idle_arm_timer(&mut self) {
        if let Some(token) = self.idle.timer.take() {
            self.loop_handle.remove(token);
        }
        let Some(deadline) = self.idle_next_deadline() else { return };
        let inserted = self.loop_handle.insert_source(Timer::from_deadline(deadline), |_, _, state| {
            state.idle_check();
            match state.idle_next_deadline() {
                Some(deadline) => TimeoutAction::ToInstant(deadline),
                None => {
                    state.idle.timer = None;
                    TimeoutAction::Drop
                }
            }
        });
        match inserted {
            Ok(token) => self.idle.timer = Some(token),
            Err(err) => tracing::error!("could not arm the idle timer: {err}"),
        }
    }

    /// When the timer should next look, or `None` if nothing is left to do.
    fn idle_next_deadline(&mut self) -> Option<Instant> {
        if self.idle_inhibited() {
            return Some(Instant::now() + INHIBITED_RECHECK);
        }
        next_deadline(
            self.config.idle,
            self.idle.last_activity,
            Instant::now(),
            self.idle.screens_off,
            self.lock.covers_screen(),
        )
    }

    /// The timer fired: act on whatever deadline has passed.
    fn idle_check(&mut self) {
        if self.idle_inhibited() {
            return;
        }
        let config = self.config.idle;
        let idle_for = self.idle.last_activity.elapsed();
        if config.lock_after > 0 && idle_for >= Duration::from_secs(config.lock_after) && !self.lock.covers_screen() {
            tracing::info!("idle for {} s: locking", idle_for.as_secs());
            self.lock_session();
        }
        if config.screen_off_after > 0 && idle_for >= Duration::from_secs(config.screen_off_after) && !self.idle.screens_off {
            tracing::info!("idle for {} s: turning the screens off", idle_for.as_secs());
            self.set_screens_on(false);
        }
    }

    /// Turn all screens off or back on.
    pub fn set_screens_on(&mut self, on: bool) {
        if self.idle.screens_off != on {
            return; // already in that state
        }
        self.idle.screens_off = !on;
        self.backend_set_screens_on(on);
        if on {
            self.queue_redraw("screens on");
        }
    }

    // ---- logind ------------------------------------------------------------

    /// Start the logind worker. Only in the real session: nested, it would
    /// react to the host computer's sleep and lock requests.
    pub fn start_logind(&mut self) {
        match crate::logind::start() {
            Ok((events, commands)) => {
                let inserted = self.loop_handle.insert_source(events, |event, _, state| {
                    if let smithay::reexports::calloop::channel::Event::Msg(event) = event {
                        state.on_logind_event(event);
                    }
                });
                if inserted.is_err() {
                    tracing::error!("could not listen to logind; no lock before sleep");
                    return;
                }
                self.idle.logind = Some(commands);
            }
            Err(err) => tracing::error!("could not start the logind thread; no lock before sleep: {err}"),
        }
    }

    pub fn logind_send(&self, command: LogindCommand) {
        if let Some(logind) = &self.idle.logind {
            let _ = logind.try_send(command);
        }
    }

    fn on_logind_event(&mut self, event: LogindEvent) {
        match event {
            LogindEvent::Inhibitor(fd) => self.idle.sleep_inhibitor = Some(fd),
            LogindEvent::PrepareForSleep(true) => self.before_sleep(),
            LogindEvent::PrepareForSleep(false) => self.after_wake(),
            LogindEvent::Lock => {
                tracing::info!("logind asked to lock the session");
                self.lock_session();
            }
            LogindEvent::Unavailable(reason) => {
                if !self.idle.logind_failed {
                    self.idle.logind_failed = true;
                    tracing::warn!("logind is unavailable, so there is no lock before sleep: {reason}");
                }
            }
        }
    }

    /// The system is about to sleep. Lock first, then let it sleep once the
    /// lock screen covers every monitor (or after `SLEEP_LOCK_WAIT`).
    fn before_sleep(&mut self) {
        tracing::info!("the system is going to sleep");
        if !self.config.idle.lock_before_sleep {
            self.idle.sleep_inhibitor = None;
            return;
        }
        self.lock_session();
        let started = Instant::now();
        let inserted = self.loop_handle.insert_source(Timer::immediate(), move |_, _, state| {
            if state.lock_covers_all_outputs() || started.elapsed() > SLEEP_LOCK_WAIT {
                if !state.lock_covers_all_outputs() {
                    // The screen is blank and stays locked (the lock fails
                    // closed), so sleeping now is safe.
                    tracing::warn!("the lock screen did not appear in time; sleeping with the screen blanked and locked");
                }
                state.idle.sleep_inhibitor = None; // closing the fd lets logind continue
                TimeoutAction::Drop
            } else {
                TimeoutAction::ToDuration(Duration::from_millis(50))
            }
        });
        if inserted.is_err() {
            self.idle.sleep_inhibitor = None;
        }
    }

    /// The system just woke up.
    fn after_wake(&mut self) {
        tracing::info!("the system woke up");
        self.logind_send(LogindCommand::TakeInhibitor);
        self.idle.last_activity = Instant::now();
        self.set_screens_on(true);
        // A VBlank that was pending when the system slept never arrives, so
        // reset every monitor's draw cycle instead of waiting for it.
        // (cosmic-comp issue #2096: a blank lock screen after resume because
        // frame callbacks stopped.)
        self.backend_reset_after_wake();
        self.idle_arm_timer();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meridian_common::config::Idle as Config;

    const CONFIG: Config = Config { screen_off_after: 600, lock_after: 900, lock_before_sleep: true };

    #[test]
    fn earliest_pending_deadline_wins() {
        let t = Instant::now();
        let s = Duration::from_secs;
        assert_eq!(next_deadline(CONFIG, t, t, false, false), Some(t + s(600)));
        // Screens already off: the lock is next.
        assert_eq!(next_deadline(CONFIG, t, t, true, false), Some(t + s(900)));
        // Both done: no timer at all, so a dark, locked machine never wakes.
        assert_eq!(next_deadline(CONFIG, t, t, true, true), None);
    }

    #[test]
    fn zero_means_never_and_overdue_means_now() {
        let t = Instant::now();
        let never = Config { screen_off_after: 0, lock_after: 0, lock_before_sleep: true };
        assert_eq!(next_deadline(never, t, t, false, false), None);
        let later = t + Duration::from_secs(1000);
        assert_eq!(next_deadline(CONFIG, t, later, false, false), Some(later));
    }
}
