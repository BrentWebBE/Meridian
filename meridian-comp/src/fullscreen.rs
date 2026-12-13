//! Fullscreen windows (issue #53): F11 in a browser, a video's fullscreen
//! button, or Mod+F.
//!
//! A fullscreen window covers its whole monitor. While it is the topmost
//! window on that monitor, the bar and dock (the Top layer) are drawn below
//! it; notifications (Overlay) and the lock screen stay above. It has no
//! title bar, corners or shadow, and the tiling layout leaves it alone.
//! Leaving fullscreen brings back the size and place from before.

use std::cell::Cell;

use smithay::{
    desktop::{Space, Window},
    output::Output,
    reexports::wayland_protocols::xdg::shell::server::xdg_toplevel,
    utils::{Logical, Point},
};

use crate::{layout::Rect, state::Meridian};

/// Kept in the window's user data. `Some` while fullscreen: where the
/// window was before (content rectangle).
#[derive(Default)]
struct Fullscreen(Cell<Option<Rect>>);

fn marker(window: &Window) -> &Fullscreen {
    window.user_data().get_or_insert(Fullscreen::default)
}

pub fn is_fullscreen(window: &Window) -> bool {
    window
        .user_data()
        .get::<Fullscreen>()
        .is_some_and(|flag| flag.0.get().is_some())
}

/// The restore rule, apart from Smithay so it can be tested: entering keeps
/// the first "before" (entering twice must not forget it), leaving hands it
/// back once.
fn enter(saved: Option<Rect>, current: Rect) -> Rect {
    saved.unwrap_or(current)
}

impl Meridian {
    /// The monitor a window is on (the one holding most of it), or the first.
    pub fn window_output(&self, window: &Window) -> Option<Output> {
        self.space
            .outputs_for_element(window)
            .into_iter()
            .next()
            .or_else(|| self.space.outputs().next().cloned())
    }

    /// Make `window` fullscreen on `output` (its own monitor when `None`),
    /// or bring it back.
    pub fn set_fullscreen(&mut self, window: &Window, on: bool, output: Option<Output>) {
        let Some(toplevel) = window.toplevel() else {
            return;
        };
        let flag = marker(window);
        if on == flag.0.get().is_some() {
            toplevel.send_configure(); // the protocol wants an answer anyway
            return;
        }

        if on {
            let Some(output) = output.or_else(|| self.window_output(window)) else {
                return;
            };
            let Some(area) = self.space.output_geometry(&output) else {
                return;
            };
            let current = Rect::new(
                self.space.element_location(window).unwrap_or(area.loc),
                window.geometry().size,
            );
            flag.0.set(Some(enter(flag.0.get(), current)));
            toplevel.with_pending_state(|state| {
                state.size = Some(area.size);
                state.states.set(xdg_toplevel::State::Fullscreen);
            });
            // An app that starts fullscreen (a game, `mpv --fs`) asks before
            // its first frame: the initial configure, sent on its first
            // commit, carries the state then.
            if !toplevel.is_initial_configure_sent() {
                self.space.map_element(window.clone(), area.loc, true);
                self.ipc_broadcast();
                return;
            }
            toplevel.send_pending_configure();
            self.space.map_element(window.clone(), area.loc, true);
            tracing::info!("window fullscreen on {}", output.name());
        } else {
            let before = flag.0.take();
            toplevel.with_pending_state(|state| {
                state.states.unset(xdg_toplevel::State::Fullscreen);
                state.size = before.map(|rect| rect.size);
            });
            toplevel.send_pending_configure();
            if let Some(before) = before {
                self.space.map_element(window.clone(), before.loc, true);
            }
            tracing::info!("window left fullscreen");
        }
        self.focus_window(Some(window));
        self.apply_layout();
        self.ipc_broadcast();
        self.queue_redraw("fullscreen");
    }

    pub fn toggle_fullscreen(&mut self, window: &Window) {
        let on = !is_fullscreen(window);
        self.set_fullscreen(window, on, None);
    }

    /// `on_top`, for a point on the screen (pointer input).
    pub fn fullscreen_on_top_at(&self, pos: Point<f64, Logical>) -> bool {
        !self.overview
            && self
                .space
                .output_under(pos)
                .next()
                .is_some_and(|output| on_top(&self.space, output))
    }
}

/// True when the topmost window on `output` is fullscreen: then the bar and
/// dock go below the windows there. Drawing and clicks both ask this, so
/// they always agree.
pub fn on_top(space: &Space<Window>, output: &Output) -> bool {
    space
        .elements()
        .rev()
        .find(|window| space.outputs_for_element(window).contains(output))
        .is_some_and(is_fullscreen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entering_twice_keeps_the_first_place() {
        let first = Rect::new((100, 80).into(), (360, 240).into());
        let full = Rect::new((0, 0).into(), (1280, 800).into());
        let saved = enter(None, first);
        assert_eq!(saved, first);
        // A second request while already fullscreen must not save the
        // fullscreen rectangle as "before".
        assert_eq!(enter(Some(saved), full), first);
    }
}
