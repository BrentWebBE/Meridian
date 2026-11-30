//! xdg_shell: application windows ("toplevels") and popups (menus, tooltips).

use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::{
    desktop::{
        PopupKeyboardGrab, PopupKind, PopupManager, PopupPointerGrab, PopupUngrabStrategy, Window,
        find_popup_root_surface, get_popup_toplevel_coords,
    },
    input::{
        Seat,
        pointer::{Focus, GrabStartData},
    },
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{
            Resource,
            protocol::{wl_seat::WlSeat, wl_surface::WlSurface},
        },
    },
    utils::Serial,
    wayland::shell::xdg::{PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState},
};

use crate::state::Meridian;

impl XdgShellHandler for Meridian {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    /// A client created a window.
    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let window = Window::new_wayland_window(surface);

        // Cascade new windows so they do not stack exactly on top of each other.
        // (A managed layout overrides this position right away.)
        let step = (self.windows.len() % 8) as i32;
        let origin = self.usable_area().map(|area| area.loc).unwrap_or_default();
        // Low enough that a title bar above the content stays below the top bar.
        let location = (origin.x + 48 + step * 32, origin.y + 64 + step * 32);

        self.space.map_element(window.clone(), location, false);
        self.ipc_register_window(&window);
        self.window_space(&window); // joins the active space
        self.windows.push(window.clone());
        self.apply_layout();
        self.focus_window(Some(&window));
    }

    /// A window was closed by its client.
    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        // `retain` keeps only the elements for which the closure returns true.
        self.windows.retain(|w| w.toplevel().is_some_and(|t| *t != surface));
        self.apply_layout();

        // Hand focus to the topmost remaining window. (`elements()` is ordered
        // bottom to top; the closed window is still listed until the next refresh.)
        let next = self
            .space
            .elements()
            .rev()
            .find(|w| w.toplevel().is_some_and(|t| *t != surface))
            .cloned();
        self.focus_window(next.as_ref());
        self.ipc_broadcast();
    }

    // The dock matches windows to apps by app id, the bar shows it.
    fn app_id_changed(&mut self, _surface: ToplevelSurface) {
        self.ipc_broadcast();
    }

    fn title_changed(&mut self, _surface: ToplevelSurface) {
        self.ipc_broadcast();
    }

    fn new_popup(&mut self, surface: PopupSurface, _positioner: PositionerState) {
        self.unconstrain_popup(&surface);
        if let Err(err) = self.popups.track_popup(PopupKind::Xdg(surface)) {
            tracing::warn!("failed to track popup: {err}");
        }
    }

    fn reposition_request(&mut self, surface: PopupSurface, positioner: PositionerState, token: u32) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        self.unconstrain_popup(&surface);
        surface.send_repositioned(token);
    }

    /// The client asks us to start moving its window: this is what happens when
    /// you drag a title bar the client drew itself (client-side decorations).
    /// The client asks us to start moving its window: this is what happens when
    /// you drag a title bar the client drew itself (client-side decorations).
    fn move_request(&mut self, surface: ToplevelSurface, seat: WlSeat, serial: Serial) {
        let Some(seat) = Seat::<Meridian>::from_resource(&seat) else { return };
        let wl_surface = surface.wl_surface();

        // Security check: only honor the request if it comes from the client
        // that was actually clicked, with the serial of that click.
        let Some(start_data) = click_start_data(&seat, wl_surface, serial) else { return };
        let Some(window) = self.window_for_surface(wl_surface) else { return };
        self.start_move(window, start_data, serial);
    }

    /// Same, for dragging a window border drawn by the client.
    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        seat: WlSeat,
        serial: Serial,
        edges: xdg_toplevel::ResizeEdge,
    ) {
        let Some(seat) = Seat::<Meridian>::from_resource(&seat) else { return };
        let wl_surface = surface.wl_surface();

        let Some(start_data) = click_start_data(&seat, wl_surface, serial) else { return };
        let Some(window) = self.window_for_surface(wl_surface) else { return };
        self.start_resize(window, edges.into(), start_data, serial);
    }

    // Clients that draw their own buttons ask us to change the window state.
    fn maximize_request(&mut self, surface: ToplevelSurface) {
        self.client_maximize(surface.wl_surface(), true);
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        self.client_maximize(surface.wl_surface(), false);
    }

    /// F11, a video's fullscreen button (issue #53).
    fn fullscreen_request(&mut self, surface: ToplevelSurface, output: Option<WlOutput>) {
        match self.window_for_surface(surface.wl_surface()) {
            Some(window) => {
                let output = output.as_ref().and_then(smithay::output::Output::from_resource);
                self.set_fullscreen(&window, true, output);
            }
            // Not mapped yet: answer; the request can be repeated once it is.
            None => {
                surface.send_configure();
            }
        }
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for_surface(surface.wl_surface()) {
            self.set_fullscreen(&window, false, None);
        }
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for_surface(surface.wl_surface()) {
            self.minimize(&window);
        }
    }

    // Popup grabs (menus that close when you click elsewhere) come later.
    /// A menu closed. If it had the keyboard, the keyboard would otherwise
    /// stay on a surface that no longer exists (found with the bar's window
    /// menu: after "Minimize" no window had focus). Give it back: to the
    /// menu's own window, or else to the top window. One step later, so the
    /// popup grab has ended and Smithay accepts the change.
    fn popup_destroyed(&mut self, surface: PopupSurface) {
        tracing::debug!("menu closed");
        let menu = surface.wl_surface().clone();
        let owner = find_popup_root_surface(&PopupKind::Xdg(surface)).ok().and_then(|root| self.window_for_surface(&root));
        self.loop_handle.insert_idle(move |state| {
            let lost = state.focused_surface.as_ref().is_none_or(|focus| *focus == menu || !focus.is_alive());
            if !lost || state.lock.covers_screen() {
                return;
            }
            // Smithay ends a popup grab only at the next input event; until
            // then it would swallow this focus change too, and the keyboard
            // would stay on the closed menu until you moved the mouse.
            if let Some(keyboard) = state.seat.get_keyboard()
                && keyboard.is_grabbed()
            {
                keyboard.unset_grab(state);
            }
            let target = owner
                .filter(|window| state.space.elements().any(|shown| shown == window))
                .or_else(|| state.space.elements().next_back().cloned());
            state.focus_window(target.as_ref());
        });
    }

    /// A menu wants the input: clicks outside it close it, keys go to it.
    ///
    /// Reference: niri 26.04 `handlers/xdg_shell.rs` (`grab`). A grab is only
    /// granted to the window that has the keyboard, or to a shell surface
    /// (bar menus); otherwise the popup is dismissed at once, so a window in
    /// the background cannot steal input by opening a menu. Never while
    /// locked. An existing grab from a different click wins.
    fn grab(&mut self, surface: PopupSurface, _seat: WlSeat, serial: Serial) {
        let popup = PopupKind::Xdg(surface);
        let Ok(root) = find_popup_root_surface(&popup) else { return };

        let allowed = !self.lock.covers_screen()
            && (self.focused_surface.as_ref() == Some(&root) || crate::protocols::is_layer_surface(self, &root));
        if !allowed {
            let _ = PopupManager::dismiss_popup(&root, &popup);
            return;
        }

        let seat = self.seat.clone();
        tracing::debug!("menu grab");
        let Ok(mut grab) = self.popups.grab_popup(root, popup, &seat, serial) else { return };

        if let Some(keyboard) = seat.get_keyboard() {
            if keyboard.is_grabbed()
                && !(keyboard.has_grab(serial) || keyboard.has_grab(grab.previous_serial().unwrap_or(serial)))
            {
                grab.ungrab(PopupUngrabStrategy::All);
                return;
            }
            keyboard.set_focus(self, grab.current_grab(), serial);
            keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        }
        if let Some(pointer) = seat.get_pointer() {
            if pointer.is_grabbed()
                && !(pointer.has_grab(serial) || pointer.has_grab(grab.previous_serial().unwrap_or_else(|| grab.serial())))
            {
                grab.ungrab(PopupUngrabStrategy::All);
                return;
            }
            pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
        }
    }
}

/// Returns the data of the click identified by `serial`, if that click landed
/// on a surface of the same client as `surface`.
fn click_start_data(seat: &Seat<Meridian>, surface: &WlSurface, serial: Serial) -> Option<GrabStartData<Meridian>> {
    let pointer = seat.get_pointer()?;
    if !pointer.has_grab(serial) {
        return None;
    }
    let start_data = pointer.grab_start_data()?;
    let (focus, _) = start_data.focus.as_ref()?;
    focus.id().same_client_as(&surface.id()).then_some(start_data)
}

/// Called on every surface commit (see handlers/compositor.rs).
pub fn handle_commit(state: &mut Meridian, surface: &WlSurface) {
    // xdg_shell handshake: after a client's first (empty) commit we must send
    // a "configure" event; only then may it attach a buffer and become visible.
    if let Some(toplevel) = state.window_for_surface(surface).as_ref().and_then(|w| w.toplevel())
        && !toplevel.is_initial_configure_sent()
    {
        toplevel.send_configure();
    }

    state.popups.commit(surface);
    if let Some(PopupKind::Xdg(popup)) = state.popups.find_popup(surface)
        && !popup.is_initial_configure_sent()
    {
        // The initial configure is always allowed, so this cannot fail.
        let _ = popup.send_configure();
    }
}

impl Meridian {
    /// Keep a menu on screen: slide or flip it (as its positioner allows)
    /// so it fits on the monitor its window or shell surface is on.
    pub fn unconstrain_popup(&self, popup: &PopupSurface) {
        let kind = PopupKind::Xdg(popup.clone());
        let Ok(root) = find_popup_root_surface(&kind) else { return };

        // Where the root surface is, in global coordinates, and its monitor.
        let (root_loc, output_geo) = if let Some(window) = self.window_for_surface(&root) {
            let Some(window_geo) = self.space.element_geometry(&window) else { return };
            // The monitor the window is mostly on, not simply the first one.
            let output = self.space.outputs_for_element(&window).into_iter().next().or_else(|| self.space.outputs().next().cloned());
            let Some(output_geo) = output.and_then(|output| self.space.output_geometry(&output)) else { return };
            (window_geo.loc, output_geo)
        } else {
            // A bar, dock or Find menu: the layer surface's own monitor.
            let found = self.space.outputs().find_map(|output| {
                let map = smithay::desktop::layer_map_for_output(output);
                let layer = map.layer_for_surface(&root, smithay::desktop::WindowSurfaceType::TOPLEVEL)?;
                let layer_geo = map.layer_geometry(layer)?;
                let output_geo = self.space.output_geometry(output)?;
                Some((output_geo.loc + layer_geo.loc, output_geo))
            });
            let Some(found) = found else { return };
            found
        };

        // The allowed area, expressed relative to the popup's parent.
        let mut target = output_geo;
        target.loc -= get_popup_toplevel_coords(&kind);
        target.loc -= root_loc;

        popup.with_pending_state(|state| {
            state.geometry = state.positioner.get_unconstrained_geometry(target);
        });
    }
}
