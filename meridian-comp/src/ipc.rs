//! The compositor side of Meridian's IPC socket (protocol: meridian_common::ipc).
//!
//! Shell programs connect here to learn about windows and to send requests.

use std::os::unix::net::UnixListener;

use anyhow::Context;
use meridian_common::ipc::{self, Connection, Request, State, WindowAction, WindowInfo};
use smithay::{
    desktop::Window,
    reexports::calloop::{Interest, Mode, PostAction, generic::Generic},
    wayland::{compositor::with_states, shell::xdg::XdgToplevelSurfaceData},
};

use crate::state::Meridian;

#[derive(Default)]
pub struct IpcServer {
    /// Connected clients, each with an id so its event source can find it.
    clients: Vec<(u32, Connection)>,
    next_client_id: u32,
    /// The last snapshot we sent, to avoid repeating identical ones.
    last_state: Option<State>,
}

/// Stored in each window's user data.
struct WindowId(u32);

impl Meridian {
    /// Create the socket and start accepting clients. Returns its path.
    pub fn init_ipc(&mut self) -> anyhow::Result<std::path::PathBuf> {
        let path = ipc::socket_path(&self.socket_name.to_string_lossy())
            .context("XDG_RUNTIME_DIR is not set")?;
        // A stale socket file from a crashed run would block `bind`.
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).with_context(|| format!("cannot create {}", path.display()))?;
        listener.set_nonblocking(true)?;

        // `Generic` turns any file descriptor into an event source: the
        // callback runs whenever the listener has a pending connection.
        self.loop_handle
            .insert_source(Generic::new(listener, Interest::READ, Mode::Level), |_, listener, state| {
                while let Ok((stream, _)) = listener.accept() {
                    if let Ok(connection) = Connection::from_stream(stream) {
                        state.ipc_add_client(connection);
                    }
                }
                Ok(PostAction::Continue)
            })
            .map_err(|err| anyhow::anyhow!("cannot watch the IPC socket: {err}"))?;

        Ok(path)
    }

    fn ipc_add_client(&mut self, mut connection: Connection) {
        let id = self.ipc.next_client_id;
        self.ipc.next_client_id += 1;

        // Greet the client with the current state. If that fails the client
        // may already have written a request and closed (a one-shot command);
        // its request is still read below, then the close removes it.
        let _ = connection.send(&self.ipc_state());

        // Watch a duplicate of the socket for incoming requests. The
        // `Connection` itself stays in `self.ipc.clients` so we can write to it.
        let Ok(fd) = connection.as_fd_owned() else { return };
        let watching = self
            .loop_handle
            .insert_source(Generic::new(fd, Interest::READ, Mode::Level), move |_, _, state| {
                Ok(state.ipc_client_readable(id))
            });
        if watching.is_ok() {
            self.ipc.clients.push((id, connection));
        }
    }

    /// Read and run a client's requests. Returns `Remove` once it disconnects.
    fn ipc_client_readable(&mut self, id: u32) -> PostAction {
        let Some(index) = self.ipc.clients.iter().position(|(client_id, _)| *client_id == id) else {
            return PostAction::Remove;
        };

        match self.ipc.clients[index].1.receive::<Request>() {
            Ok(requests) => {
                for request in requests {
                    self.ipc_handle(request);
                }
                PostAction::Continue
            }
            Err(_) => {
                self.ipc.clients.remove(index);
                PostAction::Remove
            }
        }
    }

    fn ipc_handle(&mut self, request: Request) {
        // While locked, other programs cannot steer the desktop.
        // (`run_action` applies the same rule to actions.)
        if self.lock.covers_screen() && !matches!(request, Request::Action(_)) {
            return;
        }
        match request {
            Request::FocusWindow { id } => {
                let window = self.windows.iter().find(|w| window_id(w) == Some(id)).cloned();
                if let Some(window) = window {
                    // It may be on another space, or hidden behind the overview.
                    self.set_overview(false);
                    self.show_window(&window);
                }
            }
            Request::Action(action) => self.run_action(action),
            Request::ReloadConfig => self.reload_config(),
            Request::ReturnFocus => {
                let top = self.space.elements().next_back().cloned();
                self.focus_window(top.as_ref());
            }
            Request::DebugPointer { title, x, y, button, pressed } => self.debug_pointer(&title, x, y, button, pressed),
            #[cfg(any(debug_assertions, feature = "synthetic-input"))]
            Request::DebugRecord { path, fps, seconds } => self.debug_record(path, fps, seconds),
            #[cfg(not(any(debug_assertions, feature = "synthetic-input")))]
            Request::DebugRecord { .. } => {
                tracing::warn!("debug-record ignored: only development builds can record the screen")
            }
            Request::Window { id, action } => {
                let Some(window) = self.windows.iter().find(|w| window_id(w) == Some(id)).cloned() else { return };
                tracing::info!("window {id}: {action:?} (requested over IPC)");
                match action {
                    WindowAction::Close => {
                        if let Some(toplevel) = window.toplevel() {
                            toplevel.send_close();
                        }
                    }
                    WindowAction::Minimize => self.minimize(&window),
                    WindowAction::ToggleMaximize => self.toggle_maximize(&window),
                    WindowAction::ToggleFullscreen => self.toggle_fullscreen(&window),
                    WindowAction::MoveToSpace(number) => {
                        self.move_window_to_space(&window, (number as usize).saturating_sub(1))
                    }
                }
                self.ipc_broadcast();
            }
        }
    }

    /// Synthetic pointer input for tests, through the same code as a real
    /// mouse. Compiled into development builds only (and release builds made
    /// with the `synthetic-input` feature for benchmarks): in a packaged
    /// build a program on the IPC socket must never be able to click for you.
    #[cfg(any(debug_assertions, feature = "synthetic-input"))]
    fn debug_pointer(&mut self, title: &str, x: i32, y: i32, button: Option<u32>, pressed: bool) {
        use smithay::backend::input::{ButtonState, InputTime};
        let window = self.windows.iter().find(|window| {
            window.toplevel().is_some_and(|toplevel| {
                with_states(toplevel.wl_surface(), |states| {
                    states
                        .data_map
                        .get::<XdgToplevelSurfaceData>()
                        .and_then(|data| data.lock().ok().and_then(|data| data.title.clone()))
                        .is_some_and(|t| t == title)
                })
            })
        });
        // An empty title means screen coordinates (for the bar, dock, Find).
        let origin = if title.is_empty() {
            Some(smithay::utils::Point::from((0, 0)))
        } else {
            window.cloned().and_then(|window| self.space.element_location(&window))
        };
        let Some(origin) = origin else {
            tracing::warn!("debug-pointer: no window titled {title:?}");
            return;
        };
        let time = InputTime::now();
        // Debug level: benchmarks send hundreds of these per second.
        tracing::debug!("debug-pointer {title:?} at {x},{y} button {button:?} pressed {pressed} (window at {origin:?})");
        self.idle_note_activity();
        let target: smithay::utils::Point<i32, smithay::utils::Logical> = origin + smithay::utils::Point::from((x, y));
        self.move_pointer(target.to_f64(), time);
        if let Some(button) = button {
            let state = if pressed { ButtonState::Pressed } else { ButtonState::Released };
            self.pointer_button(button, state, time);
        }
        self.queue_redraw("input");
    }

    #[cfg(not(any(debug_assertions, feature = "synthetic-input")))]
    fn debug_pointer(&mut self, _title: &str, _x: i32, _y: i32, _button: Option<u32>, _pressed: bool) {
        tracing::warn!("debug-pointer ignored: only development builds accept synthetic input");
    }

    /// Give a new window its id.
    pub fn ipc_register_window(&mut self, window: &Window) {
        let id = self.next_window_id;
        self.next_window_id += 1;
        window.user_data().insert_if_missing(|| WindowId(id));
    }

    fn ipc_state(&self) -> State {
        let focused = self.focused_window();
        let windows = self
            .windows
            .iter()
            .filter_map(|window| {
                let toplevel = window.toplevel()?;
                // Title and app id are stored by Smithay on the surface.
                let (app_id, title) = with_states(toplevel.wl_surface(), |states| {
                    let data = states.data_map.get::<XdgToplevelSurfaceData>()?.lock().ok()?;
                    Some((data.app_id.clone().unwrap_or_default(), data.title.clone().unwrap_or_default()))
                })?;
                Some(WindowInfo {
                    id: window_id(window)?,
                    space: self.window_space(window) as u32,
                    app_id,
                    title,
                    focused: focused.as_ref() == Some(window),
                    maximized: self.is_maximized(window),
                    fullscreen: crate::fullscreen::is_fullscreen(window),
                })
            })
            .collect();

        State {
            windows,
            layout: self.layout.kind(),
            active_space: self.active_space as u32,
            space_count: crate::overview::SPACE_COUNT as u32,
            overview: self.overview,
            theme: self.effects.theme().mood.name().to_string(),
            config_generation: self.config_generation,
            locked: self.lock.covers_screen(),
            nested: matches!(self.backend, crate::backend::Backend::Winit(_)),
            osd: self.osd.clone(),
        }
    }

    /// Tell all clients about the current state, if it changed.
    /// Call this after anything that affects windows, focus or layout.
    pub fn ipc_broadcast(&mut self) {
        // Everything that calls this changed something visible (focus,
        // windows, layout, mood, overview), so it is also the place to ask
        // for a redraw.
        self.queue_redraw("state");
        let state = self.ipc_state();
        if self.ipc.last_state.as_ref() == Some(&state) {
            return;
        }
        // A client that cannot be written to is dropped; its event source
        // notices on the next read and removes itself.
        self.ipc.clients.retain_mut(|(_, connection)| connection.send(&state).is_ok());
        self.ipc.last_state = Some(state);
    }
}

fn window_id(window: &Window) -> Option<u32> {
    window.user_data().get::<WindowId>().map(|id| id.0)
}
