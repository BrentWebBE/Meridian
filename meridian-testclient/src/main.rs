//! Checks compositor protocols from the client side.
//!
//!   meridian-testclient security-context
//!       Creates a sandbox socket through wp-security-context-v1, connects
//!       through it like a Flatpak app would, and checks that privileged
//!       protocols are hidden there but visible on the normal socket.
//!   meridian-testclient presentation
//!       Shows a small window and asks wp-presentation when each of 5 frames
//!       reached the screen.
//!   meridian-testclient fullscreen
//!       Fullscreen request, leaving it, and the toggle-fullscreen action.
//!   meridian-testclient snap
//!       Window snapping: drags by the title bar (synthetic input, so a
//!       development build of the compositor) and the snap keyboard actions.
//!   meridian-testclient hold TITLE SECONDS
//!       One window with a server-side title bar, kept open (drag-bench.sh).
//!   meridian-testclient activation | shortcuts | pointer-lock
//!       Interactive: open coloured windows and tell you what to click or
//!       press (see interactive.rs).
//!
//! Exit status 0 means every check passed. Run it against a nested
//! compositor (`WAYLAND_DISPLAY=wayland-1`), see scripts/protocol-check.sh.

use std::{
    io::Write,
    os::{
        fd::AsFd,
        unix::net::{UnixListener, UnixStream},
    },
    time::{Duration, Instant},
};

use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface},
};
use wayland_protocols::{
    wp::{
        presentation_time::client::{wp_presentation, wp_presentation_feedback},
        security_context::v1::client::{wp_security_context_manager_v1, wp_security_context_v1},
    },
    xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};

/// Protocols a sandboxed client must not see.
const PRIVILEGED: &[&str] = &[
    "zwlr_layer_shell_v1",
    "ext_session_lock_manager_v1",
    "zwlr_data_control_manager_v1",
    "ext_data_control_manager_v1",
    "zwp_input_method_manager_v2",
    "wp_security_context_manager_v1",
];

#[derive(Default)]
struct State {
    configured: Option<u32>,
    /// One entry per frame: `Some(refresh in ns)` if presented, `None` if discarded.
    feedback: Vec<Option<u32>>,
}

mod fullscreen;
mod hold;
mod interactive;
mod snap;

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    let result = match mode.as_str() {
        "security-context" => security_context(),
        "presentation" => presentation(),
        "fullscreen" => fullscreen::run(),
        "snap" => snap::run(),
        "hold" => {
            let title = std::env::args().nth(2).unwrap_or_else(|| "hold".into());
            let seconds = std::env::args().nth(3).and_then(|s| s.parse().ok()).unwrap_or(30);
            hold::run(&title, seconds)
        }
        other => interactive::run(other).unwrap_or_else(|| {
            Err("usage: meridian-testclient security-context | presentation | activation | shortcuts | pointer-lock".into())
        }),
    };
    match result {
        Ok(()) => println!("PASS"),
        Err(err) => {
            println!("FAIL: {err}");
            std::process::exit(1);
        }
    }
}

pub(crate) type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn global_names(conn: &Connection) -> Result<Vec<String>> {
    let (globals, _queue) = registry_queue_init::<State>(conn)?;
    Ok(globals.contents().clone_list().into_iter().map(|global| global.interface).collect())
}

fn security_context() -> Result<()> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
    let qh = queue.handle();
    let manager: wp_security_context_manager_v1::WpSecurityContextManagerV1 = globals.bind(&qh, 1..=1, ())?;

    let normal = global_names(&conn)?;
    let missing_normally: Vec<_> = PRIVILEGED.iter().filter(|name| !normal.iter().any(|n| n == *name)).collect();
    if !missing_normally.is_empty() {
        return Err(format!("not advertised even on the normal socket: {missing_normally:?}").into());
    }

    // The sandbox socket, and a pipe whose other end we keep: closing it
    // would tell the compositor to stop listening.
    let dir = std::env::var("XDG_RUNTIME_DIR")?;
    let path = format!("{dir}/meridian-testclient-{}.sock", std::process::id());
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    let (close_read, _close_write) = std::io::pipe()?;

    let context = manager.create_listener(listener.as_fd(), close_read.as_fd(), &qh, ());
    context.set_sandbox_engine("meridian-testclient".into());
    context.set_app_id("org.meridian.TestClient".into());
    context.set_instance_id("1".into());
    context.commit();
    queue.roundtrip(&mut State::default())?;

    let sandboxed = Connection::from_socket(UnixStream::connect(&path)?)?;
    let names = global_names(&sandboxed)?;
    let _ = std::fs::remove_file(&path);

    println!("sandboxed client sees {} globals (normal socket: {})", names.len(), normal.len());
    let leaked: Vec<_> = PRIVILEGED.iter().filter(|name| names.iter().any(|n| n == *name)).collect();
    if !leaked.is_empty() {
        return Err(format!("sandboxed client can see {leaked:?}").into());
    }
    if !names.iter().any(|n| n == "wl_compositor") {
        return Err("sandboxed client cannot see wl_compositor at all".into());
    }
    Ok(())
}

fn presentation() -> Result<()> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
    let qh = queue.handle();
    let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 4..=6, ())?;
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ())?;
    let wm_base: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=6, ())?;
    let presentation: wp_presentation::WpPresentation = globals.bind(&qh, 1..=2, ())?;
    let mut state = State::default();

    let surface = compositor.create_surface(&qh, ());
    let xdg = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_title("meridian-testclient".into());
    surface.commit();
    while state.configured.is_none() {
        queue.blocking_dispatch(&mut state)?;
    }

    // Two 64x64 buffers in shared memory, alternated each frame.
    const SIZE: i32 = 64;
    let bytes = (SIZE * SIZE * 4) as usize;
    let dir = std::env::var("XDG_RUNTIME_DIR")?;
    let path = format!("{dir}/meridian-testclient-{}.shm", std::process::id());
    let mut file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path)?;
    std::fs::remove_file(&path)?;
    file.write_all(&vec![0x80; bytes * 2])?;
    let pool = shm.create_pool(file.as_fd(), (bytes * 2) as i32, &qh, ());
    let buffers = [0, bytes as i32].map(|offset| {
        pool.create_buffer(offset, SIZE, SIZE, SIZE * 4, wl_shm::Format::Argb8888, &qh, ())
    });

    for frame in 0..5 {
        let _feedback = presentation.feedback(&surface, &qh, ());
        surface.attach(Some(&buffers[frame % 2]), 0, 0);
        surface.damage_buffer(0, 0, SIZE, SIZE);
        surface.commit();
        let deadline = Instant::now() + Duration::from_secs(5);
        while state.feedback.len() <= frame {
            if Instant::now() > deadline {
                return Err(format!("frame {}: no presented or discarded event within 5 s", frame + 1).into());
            }
            conn.flush()?;
            queue.dispatch_pending(&mut state)?;
            if let Some(guard) = conn.prepare_read() {
                let _ = guard.read();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    let presented = state.feedback.iter().filter(|f| f.is_some()).count();
    println!(
        "frames presented: {presented}/5, refresh reported: {:?} ns",
        state.feedback.iter().flatten().next()
    );
    if presented == 0 {
        return Err("every frame was discarded".into());
    }
    Ok(())
}

// ---- event handling -----------------------------------------------------------

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for State {
    fn event(_: &mut Self, base: &xdg_wm_base::XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for State {
    fn event(state: &mut Self, xdg: &xdg_surface::XdgSurface, event: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
            state.configured = Some(serial);
        }
    }
}

impl Dispatch<wp_presentation_feedback::WpPresentationFeedback, ()> for State {
    fn event(
        state: &mut Self,
        _: &wp_presentation_feedback::WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wp_presentation_feedback::Event::Presented { refresh, .. } => state.feedback.push(Some(refresh)),
            wp_presentation_feedback::Event::Discarded => state.feedback.push(None),
            _ => {}
        }
    }
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);
delegate_noop!(State: ignore xdg_toplevel::XdgToplevel);
delegate_noop!(State: ignore wp_presentation::WpPresentation);
delegate_noop!(State: ignore wp_security_context_manager_v1::WpSecurityContextManagerV1);
delegate_noop!(State: ignore wp_security_context_v1::WpSecurityContextV1);
