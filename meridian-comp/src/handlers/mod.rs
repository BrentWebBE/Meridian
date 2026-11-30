//! Protocol handlers. Smithay implements the Wayland protocols; for each one it
//! asks us to implement a small trait so it can reach our state and tell us
//! what clients requested.

mod compositor;
mod layer_shell;
mod xdg_shell;

use smithay::{
    backend::{allocator::dmabuf::Dmabuf, renderer::ImportDma},
    input::{
        Seat, SeatHandler, SeatState,
        dnd::{DnDGrab, DndGrabHandler, GrabType, Source},
        pointer::{CursorImageStatus, Focus},
    },
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::Serial,
    wayland::{
        dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
        output::OutputHandler,
        selection::{
            SelectionHandler,
            data_device::{DataDeviceHandler, DataDeviceState, WaylandDndGrabHandler, set_data_device_focus},
            primary_selection::{PrimarySelectionHandler, PrimarySelectionState, set_primary_focus},
        },
    },
};

use crate::state::Meridian;

impl SeatHandler for Meridian {
    // What can hold focus. For now only plain surfaces; later also our own UI.
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Meridian> {
        &mut self.seat_state
    }

    // Clients ask for a cursor shape here. The real-session backend draws it;
    // nested, the host desktop draws the cursor, so we pass the shape on.
    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        self.backend.show_cursor(&image);
        self.cursor_status = image;
        self.queue_redraw("cursor");
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&WlSurface>) {
        // Only the focused client may read the clipboard.
        let dh = &self.display_handle;
        let client = focused.and_then(|surface| dh.get_client(surface.id()).ok());
        set_data_device_focus(dh, seat, client.clone());
        set_primary_focus(dh, seat, client);

        // Note: the keyboard is locked during this call. Do not call
        // `seat.get_keyboard()` methods from here.
        self.focused_surface = focused.cloned();
        tracing::debug!(
            "keyboard focus: {}",
            match focused {
                None => "nothing",
                Some(s) if self.window_for_surface(s).is_some() => "a window",
                Some(s) if self.popups.find_popup(s).is_some() => "a menu",
                Some(s) if crate::protocols::is_layer_surface(self, s) => "a shell surface",
                Some(_) => "another surface",
            }
        );
        if let Some(window) = focused.and_then(|surface| self.window_for_surface(surface)) {
            self.last_focused_window = Some(window);
        }
        // The keyboard landed on the bar or dock, which never type: this is
        // what happens when one of their menus closes (the popup grab hands
        // the keyboard back to its parent). Give it to the top window
        // instead, one step later, because the keyboard is locked right now.
        if let Some(surface) = focused.filter(|surface| self.is_layer_without_keyboard(surface)).cloned() {
            self.loop_handle.insert_idle(move |state| {
                if state.focused_surface.as_ref() == Some(&surface) && !state.lock.covers_screen() {
                    let top = state.space.elements().next_back().cloned();
                    state.focus_window(top.as_ref());
                }
            });
        }
        // The bar shows the focused app.
        self.ipc_broadcast();
    }
}

// Clipboard and drag-and-drop.
impl SelectionHandler for Meridian {
    type SelectionUserData = ();
}

impl DataDeviceHandler for Meridian {
    fn data_device_state(&mut self) -> &mut DataDeviceState {
        &mut self.data_device_state
    }
}

impl PrimarySelectionHandler for Meridian {
    fn primary_selection_state(&mut self) -> &mut PrimarySelectionState {
        &mut self.primary_selection_state
    }
}

// Clipboard managers. The two versions of the protocol have traits of the
// same name, hence the paths.
impl smithay::wayland::selection::wlr_data_control::DataControlHandler for Meridian {
    fn data_control_state(&mut self) -> &mut smithay::wayland::selection::wlr_data_control::DataControlState {
        &mut self.wlr_data_control_state
    }
}

impl smithay::wayland::selection::ext_data_control::DataControlHandler for Meridian {
    fn data_control_state(&mut self) -> &mut smithay::wayland::selection::ext_data_control::DataControlState {
        &mut self.ext_data_control_state
    }
}

impl DndGrabHandler for Meridian {}

impl WaylandDndGrabHandler for Meridian {
    fn dnd_requested<S: Source>(
        &mut self,
        source: S,
        _icon: Option<WlSurface>,
        seat: Seat<Self>,
        serial: Serial,
        type_: GrabType,
    ) {
        let pointer = seat.get_pointer();
        let start_data = pointer.as_ref().and_then(|p| p.grab_start_data());

        match (type_, pointer, start_data) {
            (GrabType::Pointer, Some(pointer), Some(start_data)) => {
                let grab = DnDGrab::new_pointer(&self.display_handle, start_data, source, seat);
                pointer.set_grab(self, grab, serial, Focus::Keep);
            }
            _ => source.cancel(), // no touch support yet
        }
    }
}

impl OutputHandler for Meridian {}

// GPU buffers: a client hands us a dmabuf, we check that our renderer can use it.
impl DmabufHandler for Meridian {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf_state
    }

    fn dmabuf_imported(&mut self, _global: &DmabufGlobal, dmabuf: Dmabuf, notifier: ImportNotifier) {
        if self.backend.renderer().import_dmabuf(&dmabuf, None).is_ok() {
            let _ = notifier.successful::<Meridian>();
        } else {
            notifier.failed();
        }
    }
}

// Generates the glue that routes incoming Wayland requests for every protocol
// above to Smithay's implementation, with `Meridian` as the state type.
smithay::delegate_dispatch2!(Meridian);
