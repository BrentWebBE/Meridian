//! Locking the session (the ext-session-lock-v1 protocol).
//!
//! The lock screen is a separate program (`meridian-lock`). It asks us to
//! lock; from then on the compositor shows nothing but that program's
//! surfaces and sends input nowhere else, until it tells us to unlock.
//!
//! The compositor is what makes the lock trustworthy:
//! - one lock at a time: while a lock program holds the lock, another
//!   client's lock request is refused, so nobody else can take it over and
//!   end it (audit #20);
//! - entering the lock takes every input route away from the desktop: grabs,
//!   menus, pointer focus and pointer locks (audit #21);
//! - it fails closed: if the lock program crashes or never starts, the
//!   session stays locked and blank, the program is started again with
//!   growing pauses, and a message says how to get in from a console (#22).

use std::time::{Duration, Instant};

use smithay::reexports::wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1;
use smithay::{
    backend::input::InputTime,
    desktop::{PopupManager, utils::send_frames_surface_tree},
    input::pointer::MotionEvent,
    output::Output,
    reexports::wayland_server::{
        Resource,
        protocol::{wl_output::WlOutput, wl_surface::WlSurface},
    },
    utils::{Logical, Point, SERIAL_COUNTER},
    wayland::{
        pointer_constraints::with_pointer_constraint,
        session_lock::{LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker},
    },
};

use crate::state::Meridian;

/// How long a started lock program may take to lock before it counts as
/// failed and is started again. The screen stays blank meanwhile.
const START_TIMEOUT: Duration = Duration::from_secs(5);
/// Pause before the first restart; doubled after each failure up to the max.
const FIRST_RETRY: Duration = Duration::from_secs(1);
const MAX_RETRY: Duration = Duration::from_secs(30);
/// How often the watchdog looks. A timer, not a per-frame check, because a
/// locked idle screen draws no frames.
const WATCHDOG_TICK: Duration = Duration::from_secs(1);

/// Shown on the blank screen once the lock program has failed.
const FAILED_HINT: &str = "The lock screen did not start. The session stays locked.\nTo get in, press Ctrl+Alt+F3 and log in on the console.";

/// Lock-related state, kept in `Meridian::lock`.
#[derive(Default)]
pub struct Lock {
    /// True from the moment a lock program locks until it unlocks.
    pub locked: bool,
    /// The lock program's surface for each monitor.
    pub surfaces: Vec<(Output, LockSurface)>,
    /// The lock object that holds the lock. Only it can unlock (Smithay
    /// checks that); while it is alive, nobody else may lock.
    owner: Option<ExtSessionLockV1>,
    /// We started the lock program and it has not locked yet. The screen is
    /// already blank, so nothing of the desktop shows in between (for
    /// example on waking up from sleep).
    pending: bool,
    /// Process ids of the lock programs we started. When the owner is gone
    /// (crashed), only one of these may take the lock over.
    our_programs: Vec<u32>,
    /// When we last started the lock program.
    started: Option<Instant>,
    /// Consecutive failures of the lock program; sets the retry pause and
    /// whether the hint is shown. Reset when a lock program locks.
    failures: u32,
    watchdog_running: bool,
    /// The hint text, painted once.
    hint: Option<crate::decorations::Message>,
}

impl Lock {
    /// Whether the desktop is hidden: locked, or a lock is on its way.
    pub fn covers_screen(&self) -> bool {
        self.locked || self.pending
    }

    /// The "lock screen failed" message, when it should be shown.
    pub fn hint(&self) -> Option<&crate::decorations::Message> {
        if self.failures > 0 {
            self.hint.as_ref()
        } else {
            None
        }
    }
}

/// Pause before restart number `failures` (1, 2, 4 ... 30 s).
fn retry_pause(failures: u32) -> Duration {
    let doubled = FIRST_RETRY.saturating_mul(1 << failures.saturating_sub(1).min(16));
    doubled.min(MAX_RETRY)
}

impl SessionLockHandler for Meridian {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.session_lock_state
    }

    /// A client wants to lock the session.
    fn lock(&mut self, confirmation: SessionLocker) {
        let request = confirmation.ext_session_lock().clone();
        let pid = request
            .client()
            .and_then(|client| client.get_credentials(&self.display_handle).ok())
            .map(|credentials| credentials.pid as u32);
        let ours = pid.is_some_and(|pid| self.lock.our_programs.contains(&pid));

        if self.lock.locked {
            let owner_alive = self
                .lock
                .owner
                .as_ref()
                .is_some_and(|owner| owner.is_alive());
            if owner_alive || !ours {
                // Dropping the locker answers `finished`: the request failed.
                tracing::warn!(
                    "refused a lock request from pid {pid:?}: the session is already locked"
                );
                return;
            }
            tracing::info!("the restarted lock screen takes over the lock");
        } else if self.lock.pending && !ours {
            // We are waiting for our own lock screen (after idle or before
            // sleep); another program must not slip in and then unlock.
            tracing::warn!(
                "refused a lock request from pid {pid:?}: waiting for the lock screen we started"
            );
            return;
        }

        tracing::info!("session locked");
        self.lock.locked = true;
        self.lock.pending = false;
        self.enter_lock();
        self.lock.failures = 0;
        self.lock.owner = Some(request);
        self.lock.surfaces.clear();
        // From the next frame on only lock surfaces are drawn, so we can
        // confirm: the client may now show its unlock dialog.
        confirmation.lock();
        self.ipc_broadcast(); // `locked` is part of the published state
        self.queue_redraw("lock");
        self.logind_send(crate::logind::LogindCommand::SetLockedHint(true));
    }

    fn unlock(&mut self) {
        tracing::info!("session unlocked");
        self.lock.locked = false;
        self.lock.pending = false;
        self.lock.owner = None;
        self.lock.failures = 0;
        self.lock.surfaces.clear();
        self.lock.our_programs.clear();
        let top = self.space.elements().next_back().cloned();
        self.focus_window(top.as_ref());
        self.ipc_broadcast(); // `locked` is part of the published state
        self.logind_send(crate::logind::LogindCommand::SetLockedHint(false));
        // The idle timer stops once the session is locked; start counting again.
        self.idle.last_activity = std::time::Instant::now();
        self.idle_arm_timer();
        self.queue_redraw("lock");
    }

    /// The lock program created its surface for one monitor.
    fn new_surface(&mut self, surface: LockSurface, wl_output: WlOutput) {
        // Smithay reports surfaces of every lock object, including refused
        // ones that have not been told yet; only the owner's count.
        if self.lock.owner.as_ref() != Some(surface.ext_session_lock()) {
            return;
        }
        let Some(output) = Output::from_resource(&wl_output) else {
            return;
        };
        // Tell it to cover the whole monitor.
        if let Some(geometry) = self.space.output_geometry(&output) {
            surface.with_pending_state(|state| {
                state.size = Some((geometry.size.w as u32, geometry.size.h as u32).into());
            });
        }
        surface.send_configure();

        // The lock surface gets the keyboard, for the password.
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(
                self,
                Some(surface.wl_surface().clone()),
                SERIAL_COUNTER.next_serial(),
            );
        }
        self.lock.surfaces.retain(|(other, _)| *other != output);
        self.lock.surfaces.push((output, surface));
        self.queue_redraw("lock");
        // The pointer may already be over this monitor.
        self.lock_refresh_pointer_focus();
    }
}

impl Meridian {
    /// Start the lock program, unless the session is already locked.
    pub fn lock_session(&mut self) {
        if self.lock.covers_screen() {
            return; // locked, or a lock program is already starting
        }
        self.lock.pending = true;
        self.enter_lock();
        self.ipc_broadcast();
        self.start_lock_program();
    }

    /// Everything that hides the desktop and takes input away from it.
    /// Runs when a lock is requested and again when it is granted, so that
    /// nothing from before the lock keeps a route to the keyboard or pointer.
    fn enter_lock(&mut self) {
        self.set_overview(false);
        let serial = SERIAL_COUNTER.next_serial();

        // Menus close: their grabs would otherwise keep the input.
        let roots: Vec<WlSurface> = self
            .space
            .elements()
            .filter_map(|window| {
                window
                    .toplevel()
                    .map(|toplevel| toplevel.wl_surface().clone())
            })
            .chain(self.space.outputs().flat_map(|output| {
                smithay::desktop::layer_map_for_output(output)
                    .layers()
                    .map(|layer| layer.wl_surface().clone())
                    .collect::<Vec<_>>()
            }))
            .collect();
        for root in &roots {
            let popups: Vec<_> = PopupManager::popups_for_surface(root)
                .map(|(popup, _)| popup)
                .collect();
            for popup in popups {
                let _ = PopupManager::dismiss_popup(root, &popup);
            }
        }

        if let Some(keyboard) = self.seat.get_keyboard() {
            if keyboard.is_grabbed() {
                keyboard.unset_grab(self);
            }
            // Keys typed before the lock screen appears (a password typed
            // right after waking, say) must not reach the window behind it.
            keyboard.set_focus(self, None, serial);
        }
        if let Some(pointer) = self.seat.get_pointer() {
            if pointer.is_grabbed() {
                pointer.unset_grab(self, serial, InputTime::now());
            }
            // A pointer lock (game, VM) would keep the pointer on the app.
            if let Some(focus) = pointer.current_focus() {
                with_pointer_constraint(&focus, &pointer, |constraint| {
                    if let Some(constraint) = constraint
                        && constraint.is_active()
                    {
                        constraint.deactivate();
                    }
                });
            }
        }
        self.queue_redraw("lock");
        // Callers set `pending` or `locked` first, so this finds the lock
        // surface or nothing. Done again when the lock surface arrives.
        self.lock_refresh_pointer_focus();
    }

    /// Point the pointer at what is under it now: while locked that is the
    /// lock surface or nothing, never the window that was under it.
    fn lock_refresh_pointer_focus(&mut self) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let location = pointer.current_location();
        let under = if self.lock.covers_screen() {
            self.lock_surface_under(location)
        } else {
            self.surface_under(location)
        };
        pointer.motion(
            self,
            under,
            &MotionEvent {
                location,
                serial: SERIAL_COUNTER.next_serial(),
                time: InputTime::now(),
            },
        );
        pointer.frame(self);
    }

    /// Start `meridian-lock` and watch it.
    fn start_lock_program(&mut self) {
        self.lock.started = Some(Instant::now());
        if let Some(pid) = self.spawn_child("meridian-lock", &[]) {
            self.lock.our_programs.push(pid);
        }
        self.queue_redraw("lock"); // show the blank backdrop meanwhile
        self.start_lock_watchdog();
    }

    /// True when the lock program shows a surface on every monitor.
    pub fn lock_covers_all_outputs(&self) -> bool {
        self.lock.locked
            && self.space.outputs().all(|output| {
                self.lock
                    .surfaces
                    .iter()
                    .any(|(candidate, surface)| candidate == output && surface.alive())
            })
    }

    /// While locked: the lock surface under `pos`, with its position.
    pub fn lock_surface_under(
        &self,
        pos: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let output = self.space.output_under(pos).next()?;
        let origin = self.space.output_geometry(output)?.loc;
        self.lock
            .surfaces
            .iter()
            .find(|(candidate, surface)| candidate == output && surface.alive())
            .map(|(_, surface)| (surface.wl_surface().clone(), origin.to_f64()))
    }

    /// One watchdog for as long as the screen is covered. It restarts the
    /// lock program when it died or never locked, with growing pauses.
    fn start_lock_watchdog(&mut self) {
        if self.lock.watchdog_running {
            return;
        }
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let inserted =
            self.loop_handle
                .insert_source(Timer::from_duration(WATCHDOG_TICK), |_, _, state| {
                    if !state.lock.covers_screen() {
                        state.lock.watchdog_running = false;
                        return TimeoutAction::Drop; // unlocked: the watchdog ends
                    }
                    state.lock_watchdog_tick();
                    TimeoutAction::ToDuration(WATCHDOG_TICK)
                });
        match inserted {
            Ok(_) => self.lock.watchdog_running = true,
            // Without a watchdog a crashed lock screen leaves a blank screen
            // with no way back but the console. Say so loudly.
            Err(_) => tracing::error!(
                "could not start the lock watchdog; if the lock screen fails, use Ctrl+Alt+F3"
            ),
        }
    }

    fn lock_watchdog_tick(&mut self) {
        let since_start = self
            .lock
            .started
            .map_or(Duration::MAX, |started| started.elapsed());
        let failed = if self.lock.locked {
            // Locked, but the lock program is gone (crashed or killed). While
            // it is still connected nobody else could take over anyway.
            !self
                .lock
                .owner
                .as_ref()
                .is_some_and(|owner| owner.is_alive())
        } else {
            // Waiting for a lock program that has not locked.
            since_start > START_TIMEOUT
        };
        if !failed || since_start < retry_pause(self.lock.failures + 1) {
            return;
        }
        self.lock.failures += 1;
        if self.lock.hint.is_none() {
            self.lock.hint = crate::decorations::paint_message(FAILED_HINT, self.effects.theme());
        }
        tracing::error!(
            "the lock screen is not running (failure {}); the session stays locked, starting it again (next try in {} s if it fails)",
            self.lock.failures,
            retry_pause(self.lock.failures + 1).as_secs()
        );
        self.start_lock_program();
    }

    /// Called after each frame: keep the lock surfaces animating.
    pub fn lock_after_frame(&mut self, output: &Output) {
        if !self.lock.locked {
            return;
        }
        let elapsed = self.start_time.elapsed();
        for (candidate, surface) in &self.lock.surfaces {
            if candidate == output && surface.alive() {
                send_frames_surface_tree(
                    surface.wl_surface(),
                    output,
                    elapsed,
                    Some(Duration::ZERO),
                    |_, _| Some(output.clone()),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_pauses_grow_and_stop_at_the_maximum() {
        assert_eq!(retry_pause(1), Duration::from_secs(1));
        assert_eq!(retry_pause(2), Duration::from_secs(2));
        assert_eq!(retry_pause(3), Duration::from_secs(4));
        assert_eq!(retry_pause(6), Duration::from_secs(30));
        assert_eq!(retry_pause(1000), MAX_RETRY);
    }

    #[test]
    fn hint_only_after_a_failure() {
        let mut lock = Lock::default();
        assert!(lock.hint().is_none());
        lock.failures = 1;
        assert!(lock.hint().is_none(), "nothing painted yet");
    }
}
