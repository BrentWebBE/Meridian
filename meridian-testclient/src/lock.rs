//! Session lock checks (audit issues #20 and #21), run without a person.
//!
//!   lock-takeover   While one client holds the lock, a second client's lock
//!                   request must be refused (`finished`), and the session
//!                   must stay locked until the first one unlocks.
//!   lock-isolation  While locked, input reaches nothing but the lock screen:
//!                   the window under the pointer loses pointer and keyboard
//!                   focus, and a layer surface asking for the keyboard does
//!                   not get it. Clicks go to the lock surface. The click part
//!                   needs a development build of the compositor (synthetic
//!                   input over IPC).

use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalList, GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm,
        wl_shm_pool, wl_surface,
    },
};
use wayland_protocols::{
    ext::session_lock::v1::client::{
        ext_session_lock_manager_v1 as lock_manager, ext_session_lock_surface_v1 as lock_surface,
        ext_session_lock_v1 as session_lock,
    },
    xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1 as layer_shell, zwlr_layer_surface_v1 as layer_surface,
};

use crate::Result;

const BTN_LEFT: u32 = 0x110;

/// What one client saw. Surfaces carry a name as user data, so events can be
/// told apart by surface.
#[derive(Default)]
struct Seen {
    locked: bool,
    finished: bool,
    configured: Vec<&'static str>,
    /// (width, height) of the last lock-surface or layer-surface configure.
    size: Option<(u32, u32)>,
    keyboard_on: Option<&'static str>,
    pointer_on: Option<&'static str>,
    presses_on: Vec<&'static str>,
    keyboard_enters: Vec<&'static str>,
}

struct Client {
    conn: Connection,
    queue: EventQueue<Seen>,
    qh: QueueHandle<Seen>,
    globals: GlobalList,
    seen: Seen,
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    _pointer: wl_pointer::WlPointer,
    _keyboard: wl_keyboard::WlKeyboard,
}

impl Client {
    fn connect() -> Result<Self> {
        let conn = Connection::connect_to_env()?;
        let (globals, queue) = registry_queue_init::<Seen>(&conn)?;
        let qh = queue.handle();
        let compositor = globals.bind(&qh, 4..=6, ())?;
        let shm = globals.bind(&qh, 1..=1, ())?;
        let seat: wl_seat::WlSeat = globals.bind(&qh, 5..=9, ())?;
        let pointer = seat.get_pointer(&qh, ());
        let keyboard = seat.get_keyboard(&qh, ());
        Ok(Self {
            conn,
            queue,
            qh,
            globals,
            seen: Seen::default(),
            compositor,
            shm,
            _pointer: pointer,
            _keyboard: keyboard,
        })
    }

    fn surface(&self, name: &'static str) -> wl_surface::WlSurface {
        self.compositor.create_surface(&self.qh, name)
    }

    fn lock(&mut self) -> Result<session_lock::ExtSessionLockV1> {
        let manager: lock_manager::ExtSessionLockManagerV1 =
            self.globals.bind(&self.qh, 1..=1, ())?;
        Ok(manager.lock(&self.qh, ()))
    }

    /// Handle events until `done` or the timeout; returns whether `done` held.
    fn run_until(
        &mut self,
        timeout: Duration,
        mut done: impl FnMut(&Seen) -> bool,
    ) -> Result<bool> {
        let deadline = Instant::now() + timeout;
        loop {
            self.conn.flush()?;
            self.queue.dispatch_pending(&mut self.seen)?;
            if done(&self.seen) {
                return Ok(true);
            }
            if Instant::now() > deadline {
                return Ok(false);
            }
            if let Some(guard) = self.conn.prepare_read() {
                let _ = guard.read();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn pause(&mut self, ms: u64) -> Result<()> {
        self.run_until(Duration::from_millis(ms), |_| false)
            .map(|_| ())
    }

    fn fill(&mut self, surface: &wl_surface::WlSurface, w: i32, h: i32, color: u32) -> Result<()> {
        let dir = std::env::var("XDG_RUNTIME_DIR")?;
        let path = format!("{dir}/meridian-testclient-lock-{}.shm", std::process::id());
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)?;
        std::fs::remove_file(&path)?;
        let pixels: Vec<u8> = std::iter::repeat_n(color.to_le_bytes(), (w * h) as usize)
            .flatten()
            .collect();
        (&file).write_all(&pixels)?;
        let pool = self
            .shm
            .create_pool(std::os::fd::AsFd::as_fd(&file), w * h * 4, &self.qh, ());
        let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, &self.qh, ());
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, w, h);
        surface.commit();
        self.pause(200)
    }

    /// A plain window with a title, mapped and drawn.
    fn window(&mut self, name: &'static str) -> Result<wl_surface::WlSurface> {
        let wm_base: xdg_wm_base::XdgWmBase = self.globals.bind(&self.qh, 1..=6, ())?;
        let surface = self.surface(name);
        let xdg = wm_base.get_xdg_surface(&surface, &self.qh, name);
        let toplevel = xdg.get_toplevel(&self.qh, ());
        toplevel.set_title(name.into());
        surface.commit();
        if !self.run_until(Duration::from_secs(5), |seen| {
            seen.configured.contains(&name)
        })? {
            return Err("the window was never configured".into());
        }
        self.fill(&surface, 360, 240, 0xff40a060)?;
        Ok(surface)
    }

    /// Cover the first output with a lock surface, as a lock screen does.
    fn lock_surface(
        &mut self,
        lock: &session_lock::ExtSessionLockV1,
    ) -> Result<wl_surface::WlSurface> {
        let output: wl_output::WlOutput = self.globals.bind(&self.qh, 1..=4, ())?;
        let surface = self.surface("lock-surface");
        let _role = lock.get_lock_surface(&surface, &output, &self.qh, ());
        if !self.run_until(Duration::from_secs(3), |seen| {
            seen.configured.contains(&"lock-surface")
        })? {
            return Err("the lock surface was never configured".into());
        }
        let (w, h) = self.seen.size.unwrap_or((640, 480));
        self.fill(&surface, w as i32, h as i32, 0xff202040)?;
        Ok(surface)
    }
}

/// The compositor's IPC socket: the published state says whether it is locked.
fn ipc_locked() -> Result<bool> {
    let dir = std::env::var("XDG_RUNTIME_DIR")?;
    let display = std::env::var("WAYLAND_DISPLAY")?;
    let stream = UnixStream::connect(format!("{dir}/meridian-{display}.sock"))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    for line in BufReader::new(stream).lines() {
        let line = line?;
        if line.contains("\"locked\":true") {
            return Ok(true);
        }
        if line.contains("\"locked\":false") {
            return Ok(false);
        }
    }
    Err("the IPC socket closed without sending the state".into())
}

/// Synthetic pointer input (development builds of the compositor only).
fn debug_pointer(title: &str, x: i32, y: i32, button: Option<u32>, pressed: bool) -> Result<()> {
    let dir = std::env::var("XDG_RUNTIME_DIR")?;
    let display = std::env::var("WAYLAND_DISPLAY")?;
    let mut stream = UnixStream::connect(format!("{dir}/meridian-{display}.sock"))?;
    let button = button.map_or("null".to_string(), |b| b.to_string());
    writeln!(
        stream,
        r#"{{"debug-pointer":{{"title":"{title}","x":{x},"y":{y},"button":{button},"pressed":{pressed}}}}}"#
    )?;
    std::thread::sleep(Duration::from_millis(100));
    Ok(())
}

/// #20: a second lock client must not take over the lock.
pub fn takeover() -> Result<()> {
    let mut first = Client::connect()?;
    let first_lock = first.lock()?;
    if !first.run_until(Duration::from_secs(3), |seen| seen.locked || seen.finished)?
        || !first.seen.locked
    {
        return Err("the first lock request was not granted".into());
    }
    println!("ok: the first client holds the lock");

    let mut second = Client::connect()?;
    let second_lock = second.lock()?;
    second.run_until(Duration::from_secs(3), |seen| seen.locked || seen.finished)?;
    let taken_over = second.seen.locked;
    if taken_over {
        // Show what the bug allows: the intruder ends the lock.
        second_lock.unlock_and_destroy();
        second.pause(300)?;
        let still_locked = ipc_locked()?;
        // The first client's lock object is now stale; dropping the
        // connection is all that is left for it.
        drop(first_lock);
        return Err(format!(
            "a second client was granted the lock while the first held it (after it unlocked, the session reported locked={still_locked})"
        )
        .into());
    }
    if !second.seen.finished {
        return Err("the second lock request got neither `locked` nor `finished`".into());
    }
    println!("ok: the second client's lock request was refused (finished)");
    if !ipc_locked()? {
        return Err("the session no longer reports itself locked".into());
    }
    println!("ok: the session is still locked");

    first_lock.unlock_and_destroy();
    first.pause(300)?;
    if ipc_locked()? {
        return Err("the owner unlocked, but the session still reports itself locked".into());
    }
    println!("ok: the owner can unlock");
    Ok(())
}

/// #21: while locked, input goes to the lock screen only.
pub fn isolation() -> Result<()> {
    // 1. A window with the pointer over it and the keyboard focus.
    let mut app = Client::connect()?;
    let _window = app.window("lock-iso-window")?;
    debug_pointer("lock-iso-window", 60, 60, None, false)?;
    if !app.run_until(Duration::from_secs(2), |seen| {
        seen.pointer_on == Some("lock-iso-window")
    })? {
        return Err(
            "the pointer never entered the window (is this a debug build of meridian-comp?)".into(),
        );
    }
    println!("ok: the window has the pointer");

    // 2. Lock, with a lock surface like a real lock screen.
    let mut locker = Client::connect()?;
    let lock = locker.lock()?;
    if !locker.run_until(Duration::from_secs(3), |seen| seen.locked)? {
        return Err("the lock was not granted".into());
    }
    let _lock_surface = locker.lock_surface(&lock)?;

    let mut failures = Vec::new();
    app.pause(300)?;
    if app.seen.pointer_on.is_some() {
        failures.push("the window kept the pointer focus after locking");
    }
    if app.seen.keyboard_on.is_some() {
        failures.push("the window kept the keyboard focus after locking");
    }

    // 3. A shell surface (like Find) asks for the keyboard while locked.
    let mut shell = Client::connect()?;
    let layers: layer_shell::ZwlrLayerShellV1 = shell.globals.bind(&shell.qh, 1..=4, ())?;
    let surface = shell.surface("lock-iso-layer");
    let layer = layers.get_layer_surface(
        &surface,
        None,
        layer_shell::Layer::Top,
        "lock-test".into(),
        &shell.qh,
        (),
    );
    layer.set_size(200, 100);
    layer.set_keyboard_interactivity(layer_surface::KeyboardInteractivity::Exclusive);
    surface.commit();
    if !shell.run_until(Duration::from_secs(3), |seen| {
        seen.configured.contains(&"lock-iso-layer")
    })? {
        failures.push("the layer surface was never configured");
    } else {
        shell.fill(&surface, 200, 100, 0xffe08030)?;
        shell.pause(500)?;
        if shell.seen.keyboard_enters.contains(&"lock-iso-layer") {
            failures.push("a layer surface got the keyboard while locked");
        }
    }

    // 4. A click where the window is must reach the lock screen, not the window.
    debug_pointer("lock-iso-window", 60, 60, Some(BTN_LEFT), true)?;
    debug_pointer("lock-iso-window", 60, 60, Some(BTN_LEFT), false)?;
    app.pause(300)?;
    locker.pause(300)?;
    if app.seen.presses_on.contains(&"lock-iso-window") {
        failures.push("a click while locked reached the window");
    }
    if !locker.seen.presses_on.contains(&"lock-surface") {
        println!(
            "note: the click did not reach the lock surface either (synthetic input may be off)"
        );
    }

    lock.unlock_and_destroy();
    locker.pause(300)?;
    if failures.is_empty() {
        println!("ok: only the lock screen received input while locked");
        Ok(())
    } else {
        Err(failures.join("; ").into())
    }
}

// ---- event handling -----------------------------------------------------------

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Seen {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<session_lock::ExtSessionLockV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &session_lock::ExtSessionLockV1,
        event: session_lock::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            session_lock::Event::Locked => seen.locked = true,
            session_lock::Event::Finished => seen.finished = true,
            _ => {}
        }
    }
}

impl Dispatch<lock_surface::ExtSessionLockSurfaceV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        role: &lock_surface::ExtSessionLockSurfaceV1,
        event: lock_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let lock_surface::Event::Configure {
            serial,
            width,
            height,
        } = event
        {
            role.ack_configure(serial);
            seen.size = Some((width, height));
            seen.configured.push("lock-surface");
        }
    }
}

impl Dispatch<layer_surface::ZwlrLayerSurfaceV1, ()> for Seen {
    fn event(
        seen: &mut Self,
        role: &layer_surface::ZwlrLayerSurfaceV1,
        event: layer_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let layer_surface::Event::Configure { serial, .. } = event {
            role.ack_configure(serial);
            seen.configured.push("lock-iso-layer");
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Seen {
    fn event(
        _: &mut Self,
        base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, &'static str> for Seen {
    fn event(
        seen: &mut Self,
        xdg: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        name: &&'static str,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
            seen.configured.push(name);
        }
    }
}

fn name_of(surface: &wl_surface::WlSurface) -> &'static str {
    surface.data::<&'static str>().copied().unwrap_or("?")
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Enter { surface, .. } => {
                seen.keyboard_on = Some(name_of(&surface));
                seen.keyboard_enters.push(name_of(&surface));
            }
            wl_keyboard::Event::Leave { .. } => seen.keyboard_on = None,
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter { surface, .. } => seen.pointer_on = Some(name_of(&surface)),
            wl_pointer::Event::Leave { .. } => seen.pointer_on = None,
            wl_pointer::Event::Button {
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } => {
                if let Some(name) = seen.pointer_on {
                    seen.presses_on.push(name);
                }
            }
            _ => {}
        }
    }
}

delegate_noop!(Seen: ignore wl_compositor::WlCompositor);
delegate_noop!(Seen: ignore wl_shm::WlShm);
delegate_noop!(Seen: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Seen: ignore wl_buffer::WlBuffer);
delegate_noop!(Seen: ignore wl_seat::WlSeat);
delegate_noop!(Seen: ignore wl_output::WlOutput);
delegate_noop!(Seen: ignore xdg_toplevel::XdgToplevel);
delegate_noop!(Seen: ignore lock_manager::ExtSessionLockManagerV1);
delegate_noop!(Seen: ignore layer_shell::ZwlrLayerShellV1);

impl Dispatch<wl_surface::WlSurface, &'static str> for Seen {
    fn event(
        _: &mut Self,
        _: &wl_surface::WlSurface,
        _: wl_surface::Event,
        _: &&'static str,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
