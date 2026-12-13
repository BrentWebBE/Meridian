//! `meridian-testclient snap` (issue #63): window snapping from the
//! client's side. A window with a compositor-drawn title bar is dragged by
//! that title bar with synthetic input (development builds of the
//! compositor only) to the left edge, a corner and the top edge, and back
//! out; then the keyboard actions snap-left, snap-right, maximize and
//! restore are sent over IPC. After each step the size and states the
//! compositor configures are checked.
//!
//! Needs a nested compositor without bar or dock (`autostart = []`), so
//! the usable area is the whole monitor.

use std::{
    io::Write,
    os::{fd::AsFd, unix::net::UnixStream},
    time::{Duration, Instant},
};

use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_buffer, wl_compositor, wl_output, wl_registry, wl_shm, wl_shm_pool, wl_surface},
};
use wayland_protocols::xdg::{
    decoration::zv1::client::{zxdg_decoration_manager_v1 as deco_manager, zxdg_toplevel_decoration_v1 as deco},
    shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};

use crate::Result;

const TITLE: &str = "snap-test";
/// The compositor's title bar height (`decorations::TITLE_HEIGHT`).
const TITLE_HEIGHT: i32 = 42;
/// The window's own size before any snapping.
const NORMAL: (i32, i32) = (400, 300);
const BTN_LEFT: u32 = 0x110;

// xdg_toplevel.state values.
const MAXIMIZED: u32 = 1;
const TILED_LEFT: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Seen {
    size: (i32, i32),
    maximized: bool,
    tiled: bool,
}

#[derive(Default)]
struct Snap {
    /// The latest toplevel configure, applied with the xdg_surface
    /// configure that follows it.
    pending: Seen,
    current: Option<Seen>,
    configures: u32,
    output_size: Option<(i32, i32)>,
}

struct Env {
    conn: Connection,
    queue: EventQueue<Snap>,
    qh: QueueHandle<Snap>,
    snap: Snap,
    shm: wl_shm::WlShm,
    surface: wl_surface::WlSurface,
    ipc: UnixStream,
}

impl Env {
    fn pump(&mut self, timeout: Duration, mut done: impl FnMut(&Snap) -> bool) -> Result<bool> {
        let deadline = Instant::now() + timeout;
        loop {
            self.conn.flush()?;
            self.queue.dispatch_pending(&mut self.snap)?;
            if done(&self.snap) {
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

    /// Show a buffer of `size` (a configure size of 0 means "your choice").
    fn draw(&mut self, (w, h): (i32, i32)) -> Result<()> {
        let (w, h) = (if w > 0 { w } else { NORMAL.0 }, if h > 0 { h } else { NORMAL.1 });
        let dir = std::env::var("XDG_RUNTIME_DIR")?;
        let path = format!("{dir}/meridian-testclient-snap-{}.shm", std::process::id());
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)?;
        std::fs::remove_file(&path)?;
        let pixels: Vec<u8> = std::iter::repeat_n(0xff4a8a5cu32.to_le_bytes(), (w * h) as usize)
            .flatten()
            .collect();
        file.write_all(&pixels)?;
        let pool = self.shm.create_pool(file.as_fd(), w * h * 4, &self.qh, ());
        let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, &self.qh, ());
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage_buffer(0, 0, w, h);
        self.surface.commit();
        self.pump(Duration::from_millis(150), |_| false)?;
        Ok(())
    }

    /// Wait for a configure that `wanted` accepts, draw at its size, and
    /// return it. On a timeout, the last configure is in the error.
    fn expect(&mut self, what: &str, wanted: impl Fn(Seen) -> bool) -> Result<Seen> {
        let ok = self.pump(Duration::from_secs(3), |snap| snap.current.is_some_and(&wanted))?;
        let seen = self.snap.current.ok_or("no configure at all")?;
        if !ok {
            return Err(format!("{what}: last configure was {seen:?}").into());
        }
        self.draw(seen.size)?;
        Ok(seen)
    }

    fn send(&mut self, line: &str) -> Result<()> {
        writeln!(self.ipc, "{line}")?;
        // Let the compositor handle it before the next step.
        self.pump(Duration::from_millis(40), |_| false)?;
        Ok(())
    }

    /// Synthetic pointer: `on_window` true means coordinates relative to
    /// the window's content, false means screen coordinates.
    fn pointer(&mut self, on_window: bool, x: i32, y: i32, button: Option<(u32, bool)>) -> Result<()> {
        let title = if on_window { TITLE } else { "" };
        let (button, pressed) = match button {
            Some((button, pressed)) => (button.to_string(), pressed),
            None => ("null".into(), false),
        };
        self.send(&format!(
            r#"{{"debug-pointer":{{"title":"{title}","x":{x},"y":{y},"button":{button},"pressed":{pressed}}}}}"#
        ))
    }

    /// Press on the title bar, move to (x, y) on the screen in a few steps,
    /// release there.
    fn drag_title_bar_to(&mut self, x: i32, y: i32) -> Result<()> {
        let grab = (60, -TITLE_HEIGHT / 2);
        self.pointer(true, grab.0, grab.1, None)?;
        self.pointer(true, grab.0, grab.1, Some((BTN_LEFT, true)))?;
        // Start from wherever that put the pointer on the screen: the
        // window's place is not known here, so move in screen steps from a
        // middle point to the target.
        let (mid_x, mid_y) = ((x + 400) / 2, (y + 300) / 2);
        for (step_x, step_y) in [(mid_x, mid_y), (x + (mid_x - x) / 4, y + (mid_y - y) / 4), (x, y)] {
            self.pointer(false, step_x, step_y, None)?;
        }
        self.pointer(false, x, y, Some((BTN_LEFT, false)))?;
        Ok(())
    }

    fn action(&mut self, action: &str) -> Result<()> {
        self.send(&format!(r#"{{"action":"{action}"}}"#))
    }
}

pub fn run() -> Result<()> {
    let conn = Connection::connect_to_env()?;
    let (globals, queue) = registry_queue_init::<Snap>(&conn)?;
    let qh = queue.handle();
    let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 4..=6, ())?;
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ())?;
    let wm_base: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=6, ())?;
    let decorations: deco_manager::ZxdgDecorationManagerV1 = globals.bind(&qh, 1..=1, ())?;
    let _output: wl_output::WlOutput = globals.bind(&qh, 1..=4, ())?;

    let dir = std::env::var("XDG_RUNTIME_DIR")?;
    let display = std::env::var("WAYLAND_DISPLAY")?;
    let ipc = UnixStream::connect(format!("{dir}/meridian-{display}.sock"))?;

    let surface = compositor.create_surface(&qh, ());
    let xdg = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_title(TITLE.into());
    // A title bar drawn by the compositor, to drag it by.
    let decoration = decorations.get_toplevel_decoration(&toplevel, &qh, ());
    decoration.set_mode(deco::Mode::ServerSide);
    surface.commit();

    let mut env = Env {
        conn,
        queue,
        qh,
        snap: Snap::default(),
        shm,
        surface,
        ipc,
    };
    env.expect("first configure", |_| true)?;
    env.draw(NORMAL)?;
    let (w, h) = env.snap.output_size.ok_or("the output never said its size")?;
    let left_w = w / 2;
    let right_w = w - left_w;
    let normal = |seen: Seen| seen.size == NORMAL && !seen.maximized && !seen.tiled;

    // 1. Drag to the left edge, halfway down: the left half.
    env.drag_title_bar_to(0, h / 2)?;
    env.expect("left edge -> left half", |seen| {
        seen.size == (left_w, h - TITLE_HEIGHT) && seen.tiled && !seen.maximized
    })?;
    println!("ok: dragged to the left edge, configured to the left half {left_w}x{}", h - TITLE_HEIGHT);

    // 2. Drag it back out: its own size again.
    env.drag_title_bar_to(w / 2, h / 2)?;
    env.expect("dragged out of the half -> old size", normal)?;
    println!("ok: dragged out again, back to {}x{}", NORMAL.0, NORMAL.1);

    // 3. A corner: the top-left quarter.
    env.drag_title_bar_to(0, 2)?;
    env.expect("top-left corner -> quarter", |seen| {
        seen.size == (left_w, h / 2 - TITLE_HEIGHT) && seen.tiled
    })?;
    println!("ok: dragged to the top-left corner, configured to a quarter");

    // 4. The top edge from the quarter: maximized, and the size before the
    // first snap is still the one to come back to.
    env.drag_title_bar_to(w / 2, 0)?;
    env.expect("top edge -> maximized", |seen| {
        seen.size == (w, h - TITLE_HEIGHT) && seen.maximized && !seen.tiled
    })?;
    println!("ok: dragged to the top edge, maximized");
    env.action("restore")?;
    env.expect("restore after maximize -> old size", normal)?;
    println!("ok: restore brings back {}x{}", NORMAL.0, NORMAL.1);

    // 5. Keys: snap-left, snap-right, maximize, restore.
    env.action("snap-left")?;
    env.expect("snap-left", |seen| seen.size.0 == left_w && seen.tiled)?;
    env.action("snap-right")?;
    env.expect("snap-right", |seen| seen.size.0 == right_w && seen.tiled)?;
    env.action("maximize")?;
    env.expect("maximize", |seen| seen.size.0 == w && seen.maximized)?;
    env.action("restore")?;
    env.expect("restore", normal)?;
    println!("ok: snap-left, snap-right, maximize and restore from the keyboard actions");

    // 6. A short click on the title bar of a snapped window must not
    // unsnap it.
    env.action("snap-left")?;
    env.expect("snap-left again", |seen| seen.size.0 == left_w && seen.tiled)?;
    env.pointer(true, 60, -TITLE_HEIGHT / 2, None)?;
    env.pointer(true, 60, -TITLE_HEIGHT / 2, Some((BTN_LEFT, true)))?;
    env.pointer(true, 62, -TITLE_HEIGHT / 2 + 1, None)?;
    env.pointer(true, 62, -TITLE_HEIGHT / 2 + 1, Some((BTN_LEFT, false)))?;
    env.pump(Duration::from_millis(300), |_| false)?;
    let seen = env.snap.current.ok_or("no configure")?;
    if !(seen.size.0 == left_w && seen.tiled) {
        return Err(format!("a click on the title bar unsnapped the window: {seen:?}").into());
    }
    println!("ok: a click on a snapped window's title bar leaves it snapped");

    toplevel.destroy();
    Ok(())
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Snap {
    fn event(
        snap: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Configure { width, height, states } = event {
            let states: Vec<u32> = states
                .chunks_exact(4)
                .map(|bytes| u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
                .collect();
            snap.pending = Seen {
                size: (width, height),
                maximized: states.contains(&MAXIMIZED),
                tiled: states.contains(&TILED_LEFT) || states.iter().any(|state| (6..=8).contains(state)),
            };
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Snap {
    fn event(
        snap: &mut Self,
        xdg: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
            snap.current = Some(snap.pending);
            snap.configures += 1;
        }
    }
}

impl Dispatch<wl_output::WlOutput, ()> for Snap {
    fn event(
        snap: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Mode { flags: WEnum::Value(flags), width, height, .. } = event
            && flags.contains(wl_output::Mode::Current)
        {
            snap.output_size = Some((width, height));
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Snap {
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

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Snap {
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

delegate_noop!(Snap: ignore wl_compositor::WlCompositor);
delegate_noop!(Snap: ignore wl_surface::WlSurface);
delegate_noop!(Snap: ignore wl_shm::WlShm);
delegate_noop!(Snap: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Snap: ignore wl_buffer::WlBuffer);
delegate_noop!(Snap: ignore deco_manager::ZxdgDecorationManagerV1);
delegate_noop!(Snap: ignore deco::ZxdgToplevelDecorationV1);
