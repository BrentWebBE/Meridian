//! Locking the session (the ext-session-lock-v1 protocol).
//!
//! The lock screen is a separate program (`meridian-lock`). It asks us to
//! lock; from then on the compositor shows nothing but that program's
//! surfaces and sends input nowhere else, until it tells us to unlock.
//!
//! The compositor is what makes the lock trustworthy: even if the lock
//! program crashes, the session stays locked and blank. It is then started
//! again so that you can still get back in.

use std::time::{Duration, Instant};

use smithay::{
    desktop::utils::send_frames_surface_tree,
    output::Output,
    reexports::wayland_server::protocol::{wl_output::WlOutput, wl_surface::WlSurface},
    utils::{Logical, Point, SERIAL_COUNTER},
    wayland::session_lock::{LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker},
};

use crate::state::Meridian;

/// How long to wait before restarting a lock program that went away.
const RESTART_AFTER: Duration = Duration::from_secs(2);
/// How long the screen stays blank waiting for a lock program that was
/// started but has not locked yet. After that we give up and show the
/// desktop again, rather than leave the user in front of a black screen.
const PENDING_GIVE_UP: Duration = Duration::from_secs(5);

/// Lock-related state, kept in `Meridian::lock`.
#[derive(Default)]
pub struct Lock {
    /// True from the moment a lock program asks until it unlocks.
    pub locked: bool,
    /// The lock program's surface for each monitor.
    pub surfaces: Vec<(Output, LockSurface)>,
    /// When we last started the lock program, to avoid a restart loop.
    started: Option<Instant>,
    /// We started the lock program and it has not locked yet. The screen is
    /// already blank, so nothing of the desktop shows in between (for
    /// example on waking up from sleep).
    pending: bool,
}

impl Lock {
    /// Whether the desktop is hidden: locked, or a lock is on its way.
    pub fn covers_screen(&self) -> bool {
        self.locked || self.pending
    }
}

impl SessionLockHandler for Meridian {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.session_lock_state
    }

    /// A lock program wants to lock the session.
    fn lock(&mut self, confirmation: SessionLocker) {
        tracing::info!("session locked");
        self.set_overview(false);
        self.lock.locked = true;
        self.lock.pending = false;
        self.lock.surfaces.clear();
        // No window may keep receiving keys behind the lock.
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, None, SERIAL_COUNTER.next_serial());
        }
        // From the next frame on only lock surfaces are drawn, so we can
        // confirm: the client may now show its unlock dialog.
        confirmation.lock();
        self.ipc_broadcast(); // `locked` is part of the published state
        self.queue_redraw("lock");
        self.start_lock_watchdog();
        self.logind_send(crate::logind::LogindCommand::SetLockedHint(true));
    }

    fn unlock(&mut self) {
        tracing::info!("session unlocked");
        self.lock.locked = false;
        self.lock.surfaces.clear();
        let top = self.space.elements().next_back().cloned();
        self.focus_window(top.as_ref());
        self.ipc_broadcast(); // `locked` is part of the published state
        self.logind_send(crate::logind::LogindCommand::SetLockedHint(false));
        // The idle timer stops once the session is locked; start counting again.
        self.idle.last_activity = Instant::now();
        self.idle_arm_timer();
    }

    /// The lock program created its surface for one monitor.
    fn new_surface(&mut self, surface: LockSurface, wl_output: WlOutput) {
        let Some(output) = Output::from_resource(&wl_output) else { return };
        // Tell it to cover the whole monitor.
        if let Some(geometry) = self.space.output_geometry(&output) {
            surface.with_pending_state(|state| {
                state.size = Some((geometry.size.w as u32, geometry.size.h as u32).into());
            });
        }
        surface.send_configure();

        // The lock surface gets the keyboard, for the password.
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, Some(surface.wl_surface().clone()), SERIAL_COUNTER.next_serial());
        }
        self.lock.surfaces.retain(|(other, _)| *other != output);
        self.lock.surfaces.push((output, surface));
        self.queue_redraw("lock");
    }
}

impl Meridian {
    /// Start the lock program, unless the session is already locked.
    pub fn lock_session(&mut self) {
        if self.lock.covers_screen() {
            return; // locked, or a lock program is already starting
        }
        self.lock.started = Some(Instant::now());
        self.lock.pending = true;
        // Keys typed before the lock screen appears (a password typed right
        // after waking, say) must not reach the window behind it.
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, None, SERIAL_COUNTER.next_serial());
        }
        self.queue_redraw("lock");
        self.spawn("meridian-lock", &[]);

        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let armed = self.loop_handle.insert_source(Timer::from_duration(PENDING_GIVE_UP), |_, _, state| {
            if state.lock.pending {
                tracing::error!(
                    "the lock screen did not lock within {} s; showing the desktop again (run meridian-lock by hand to see why)",
                    PENDING_GIVE_UP.as_secs()
                );
                state.lock.pending = false;
                let top = state.space.elements().next_back().cloned();
                state.focus_window(top.as_ref());
                state.queue_redraw("lock");
            }
            TimeoutAction::Drop
        });
        if armed.is_err() {
            self.lock.pending = false; // never risk a screen that stays black
        }
    }

    /// True when the lock program shows a surface on every monitor.
    pub fn lock_covers_all_outputs(&self) -> bool {
        self.lock.locked
            && self.space.outputs().all(|output| {
                self.lock.surfaces.iter().any(|(candidate, surface)| candidate == output && surface.alive())
            })
    }

    /// While locked: the lock surface under `pos`, with its position.
    pub fn lock_surface_under(&self, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        let output = self.space.output_under(pos).next()?;
        let origin = self.space.output_geometry(output)?.loc;
        self.lock
            .surfaces
            .iter()
            .find(|(candidate, surface)| candidate == output && surface.alive())
            .map(|(_, surface)| (surface.wl_surface().clone(), origin.to_f64()))
    }

    /// While locked, check once a second that the lock program is still
    /// there, and bring it back if it died. A timer rather than a per-frame
    /// check, because a locked, idle screen draws no frames.
    fn start_lock_watchdog(&mut self) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let timer = Timer::from_duration(Duration::from_secs(1));
        let started = self.loop_handle.insert_source(timer, |_, _, state| {
            if !state.lock.locked {
                return TimeoutAction::Drop; // unlocked: the watchdog ends
            }
            let none_alive = !state.lock.surfaces.iter().any(|(_, surface)| surface.alive());
            let waited = state.lock.started.is_none_or(|started| started.elapsed() > RESTART_AFTER);
            if none_alive && waited {
                tracing::warn!("the lock screen is gone while the session is locked; starting it again");
                state.lock.started = Some(Instant::now());
                state.spawn("meridian-lock", &[]);
                state.queue_redraw("lock"); // show the blank backdrop meanwhile
            }
            TimeoutAction::ToDuration(Duration::from_secs(1))
        });
        if started.is_err() {
            tracing::error!("could not start the lock watchdog");
        }
    }

    /// Called after each frame: keep the lock surfaces animating.
    pub fn lock_after_frame(&mut self, output: &Output) {
        if !self.lock.locked {
            return;
        }
        let elapsed = self.start_time.elapsed();
        for (candidate, surface) in &self.lock.surfaces {
            if candidate == output && surface.alive() {
                send_frames_surface_tree(surface.wl_surface(), output, elapsed, Some(Duration::ZERO), |_, _| {
                    Some(output.clone())
                });
            }
        }
    }
}
