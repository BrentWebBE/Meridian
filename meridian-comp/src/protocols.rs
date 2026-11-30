//! Smaller Wayland protocols added in stabilization step 6. Each one is a
//! Smithay state object (which advertises the global and parses requests)
//! plus a short handler here that applies our policy.
//!
//! - xdg-activation-v1: one app hands focus to another (a link opening in
//!   the browser, a notification click).
//! - cursor-shape-v1: apps name a cursor instead of drawing one.
//! - pointer-constraints-v1 + relative-pointer-v1: pointer lock for games,
//!   3D tools, VMs and the browser pointer-lock API.
//! - keyboard-shortcuts-inhibit-v1: VMs and remote desktops get every key.
//! - text-input-v3 + input-method-v2: input methods (fcitx5, ibus).
//! - xdg-foreign-v2: portals parent their dialogs to the app's window.
//! - single-pixel-buffer-v1: cheap solid-colour surfaces (GTK uses them).
//! - security-context-v1: sandboxes (Flatpak) get their own socket, and
//!   clients on it do not see privileged protocols (see `is_privileged_ok`).
//!
//! Reference for the activation policy: niri 26.04 `handlers/mod.rs`
//! (`token_created`, `request_activation`): a token counts only if it was
//! made in response to recent input in that app, and only for a short time.

use std::{
    sync::Arc,
    time::Duration,
};

use smithay::{
    desktop::{PopupKind, PopupManager, WindowSurfaceType, layer_map_for_output},
    input::{Seat, pointer::PointerHandle},
    reexports::wayland_server::{Client, protocol::wl_surface::WlSurface},
    utils::{Logical, Point, Rectangle},
    wayland::{
        input_method::{InputMethodHandler, PopupSurface as ImePopupSurface},
        keyboard_shortcuts_inhibit::{
            KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState, KeyboardShortcutsInhibitor,
            KeyboardShortcutsInhibitorSeat,
        },
        pointer_constraints::{PointerConstraintsHandler, with_pointer_constraint},
        security_context::{SecurityContext, SecurityContextHandler, SecurityContextListenerSource},
        xdg_activation::{XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData},
        xdg_foreign::{XdgForeignHandler, XdgForeignState},
    },
};

use crate::state::{ClientState, Meridian};

/// An activation token is honoured for this long after it was made.
const ACTIVATION_TOKEN_TIMEOUT: Duration = Duration::from_secs(10);

/// Global filter for privileged protocols (layer shell, session lock,
/// clipboard managers, input methods, creating security contexts): only
/// clients that did not come in through a sandbox's security context.
pub fn is_privileged_ok(client: &Client) -> bool {
    client
        .get_data::<ClientState>()
        .is_none_or(|data| data.security_context.is_none())
}

// ---- xdg-activation ----------------------------------------------------------

impl XdgActivationHandler for Meridian {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.activation_state
    }

    /// Accept a token only if the app asked in response to input it really
    /// got: the serial must be no older than when it last received keyboard
    /// or pointer focus. Tokens without a serial only mean "urgent", which
    /// we cannot show yet, so they are refused.
    fn token_created(&mut self, _token: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        let Some((serial, seat)) = data.serial else { return false };
        let Some(seat) = Seat::<Meridian>::from_resource(&seat) else { return false };
        let keyboard_ok = seat
            .get_keyboard()
            .and_then(|keyboard| keyboard.last_enter())
            .is_some_and(|enter| serial.is_no_older_than(&enter));
        let pointer_ok = seat
            .get_pointer()
            .and_then(|pointer| pointer.last_enter())
            .is_some_and(|enter| serial.is_no_older_than(&enter));
        keyboard_ok || pointer_ok
    }

    fn request_activation(&mut self, token: XdgActivationToken, data: XdgActivationTokenData, surface: WlSurface) {
        if data.timestamp.elapsed() < ACTIVATION_TOKEN_TIMEOUT
            && !self.lock.covers_screen()
            && let Some(window) = self.window_for_surface(&surface)
        {
            self.focus_window(Some(&window));
            self.queue_redraw("activation");
        }
        self.activation_state.remove_token(&token);
    }
}

// ---- pointer constraints -----------------------------------------------------

impl PointerConstraintsHandler for Meridian {
    fn new_constraint(&mut self, surface: &WlSurface, pointer: &PointerHandle<Self>) {
        // If the pointer is already over that surface, the lock starts now;
        // otherwise when the pointer enters it (`move_pointer`).
        self.maybe_activate_constraint(surface, pointer);
    }

    fn cursor_position_hint(
        &mut self,
        _surface: &WlSurface,
        _pointer: &PointerHandle<Self>,
        _location: Point<f64, Logical>,
    ) {
        // Where the app would like the pointer when it unlocks. We leave the
        // pointer where it was locked, which is also allowed.
    }
}

impl Meridian {
    /// Activate a pending constraint on `surface` if the pointer is over it
    /// (and inside its region, when one is set).
    pub fn maybe_activate_constraint(&mut self, surface: &WlSurface, pointer: &PointerHandle<Self>) {
        if self.lock.covers_screen() {
            return;
        }
        // Only the window with the keyboard may hold the pointer.
        let mut root = surface.clone();
        while let Some(parent) = smithay::wayland::compositor::get_parent(&root) {
            root = parent;
        }
        if self.focused_surface.as_ref() != Some(&root) {
            return;
        }
        let Some((focus, origin)) = pointer.current_focus().zip(self.surface_under(pointer.current_location()).map(|(_, loc)| loc)) else {
            return;
        };
        if focus != *surface {
            return;
        }
        let local = (pointer.current_location() - origin).to_i32_round();
        with_pointer_constraint(surface, pointer, |constraint| {
            if let Some(constraint) = constraint
                && !constraint.is_active()
                && constraint.region().is_none_or(|region| region.contains(local))
            {
                constraint.activate();
            }
        });
    }
}

impl Meridian {
    /// Release an active pointer lock or confinement, unless it belongs to
    /// `keep` (the window about to get keyboard focus).
    pub fn release_pointer_constraint_unless(&mut self, keep: Option<&WlSurface>) {
        let Some(pointer) = self.seat.get_pointer() else { return };
        let Some(current) = pointer.current_focus() else { return };
        if keep == Some(&current) {
            return;
        }
        with_pointer_constraint(&current, &pointer, |constraint| {
            if let Some(constraint) = constraint
                && constraint.is_active()
            {
                constraint.deactivate();
            }
        });
    }
}

// ---- keyboard shortcuts inhibit ----------------------------------------------

impl KeyboardShortcutsInhibitHandler for Meridian {
    fn keyboard_shortcuts_inhibit_state(&mut self) -> &mut KeyboardShortcutsInhibitState {
        &mut self.shortcuts_inhibit_state
    }

    /// Granted at once, as niri and cosmic-comp do. Ctrl+Alt+F-keys (VT
    /// switch) still work while inhibited, so you can always get out.
    fn new_inhibitor(&mut self, inhibitor: KeyboardShortcutsInhibitor) {
        inhibitor.activate();
    }
}

impl Meridian {
    /// Whether the focused surface asked for every key, including ours.
    pub fn shortcuts_inhibited(&self) -> bool {
        self.focused_surface.as_ref().is_some_and(|surface| {
            self.seat
                .keyboard_shortcuts_inhibitor_for_surface(surface)
                .is_some_and(|inhibitor| inhibitor.is_active())
        })
    }
}

// ---- input method --------------------------------------------------------------

impl InputMethodHandler for Meridian {
    fn new_popup(&mut self, surface: ImePopupSurface) {
        if let Err(err) = self.popups.track_popup(PopupKind::from(surface)) {
            tracing::warn!("failed to track an input-method popup: {err}");
        }
    }

    fn dismiss_popup(&mut self, surface: ImePopupSurface) {
        if let Some(parent) = surface.get_parent().map(|parent| parent.surface.clone()) {
            let _ = PopupManager::dismiss_popup(&parent, &PopupKind::from(surface));
        }
    }

    fn popup_repositioned(&mut self, _surface: ImePopupSurface) {}

    /// Where the text field's window is, so the candidate list can be
    /// placed next to the cursor.
    fn parent_geometry(&self, parent: &WlSurface) -> Rectangle<i32, Logical> {
        self.windows
            .iter()
            .find(|window| window.toplevel().is_some_and(|toplevel| toplevel.wl_surface() == parent))
            .map(|window| window.geometry())
            .unwrap_or_default()
    }
}

// ---- text input ------------------------------------------------------------------

// Smithay sends text-input focus along with keyboard focus; nothing to add.
impl smithay::wayland::text_input::TextInputActivation for Meridian {}

// cursor-shape-v1 also covers drawing tablets, which need a focus type.
// Tablets are not supported yet, so this only satisfies the protocol.
impl smithay::input::tablet::TabletSeatHandler for Meridian {
    type ToolFocus = WlSurface;
}

// ---- xdg-foreign ---------------------------------------------------------------

impl XdgForeignHandler for Meridian {
    fn xdg_foreign_state(&mut self) -> &mut XdgForeignState {
        &mut self.foreign_state
    }
}

// ---- security context ------------------------------------------------------------

impl SecurityContextHandler for Meridian {
    /// A sandbox (Flatpak) made a socket for its app. Clients connecting
    /// through it are tagged with the context, which hides privileged
    /// protocols from them.
    fn context_created(&mut self, source: SecurityContextListenerSource, context: SecurityContext) {
        tracing::info!(
            "security context for {} ({})",
            context.app_id.as_deref().unwrap_or("unknown app"),
            context.sandbox_engine.as_deref().unwrap_or("unknown sandbox")
        );
        let inserted = self.loop_handle.insert_source(source, move |client_stream, _, state| {
            let data = ClientState {
                security_context: Some(context.clone()),
                ..ClientState::default()
            };
            if let Err(err) = state.display_handle.insert_client(client_stream, Arc::new(data)) {
                tracing::warn!("failed to add a sandboxed client: {err}");
            }
        });
        if let Err(err) = inserted {
            tracing::warn!("could not listen on a security-context socket: {err}");
        }
    }
}

impl Meridian {
    /// Whether `surface` is a bar or dock that never takes keyboard input.
    pub fn is_layer_without_keyboard(&self, surface: &WlSurface) -> bool {
        use smithay::wayland::shell::wlr_layer::KeyboardInteractivity;
        self.space.outputs().any(|output| {
            layer_map_for_output(output)
                .layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
                .is_some_and(|layer| layer.cached_state().keyboard_interactivity == KeyboardInteractivity::None)
        })
    }
}

/// Whether `surface` belongs to a layer surface (bar, dock, Find) on any output.
pub fn is_layer_surface(state: &Meridian, surface: &WlSurface) -> bool {
    state.space.outputs().any(|output| {
        layer_map_for_output(output)
            .layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
            .is_some()
    })
}
