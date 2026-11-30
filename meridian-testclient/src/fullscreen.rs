//! `meridian-testclient fullscreen` (issue #53): a window asks for
//! fullscreen and must be configured to the monitor's size with the
//! Fullscreen state; leaving it must bring back the old size. The same
//! through the compositor's `toggle-fullscreen` action (Mod+F).

use std::{
    io::{BufRead, BufReader, Write},
    os::{fd::AsFd, unix::net::UnixStream},
    time::{Duration, Instant},
};

use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_buffer, wl_compositor, wl_output, wl_registry, wl_shm, wl_shm_pool, wl_surface},
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use crate::Result;

const FULLSCREEN: u32 = 2; // xdg_toplevel.state.fullscreen

#[derive(Default)]
struct Fs {
    /// Size and states of the latest toplevel configure, applied on the
    /// xdg_surface configure that follows it.
    pending: Option<((i32, i32), bool)>,
    current: Option<((i32, i32), bool)>,
    configures: u32,
    output_size: Option<(i32, i32)>,
}

struct Env {
    conn: Connection,
    queue: EventQueue<Fs>,
    qh: QueueHandle<Fs>,
    fs: Fs,
    shm: wl_shm::WlShm,
}

impl Env {
    fn run_until(&mut self, timeout: Duration, mut done: impl FnMut(&Fs) -> bool) -> Result<bool> {
        let deadline = Instant::now() + timeout;
        loop {
            self.conn.flush()?;
            self.queue.dispatch_pending(&mut self.fs)?;
            if done(&self.fs) {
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

    fn draw(&mut self, surface: &wl_surface::WlSurface, (w, h): (i32, i32)) -> Result<()> {
        let dir = std::env::var("XDG_RUNTIME_DIR")?;
        let path = format!("{dir}/meridian-testclient-fs-{}.shm", std::process::id());
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)?;
        std::fs::remove_file(&path)?;
        file.write_all(&vec![0x80; (w * h * 4) as usize])?;
        let pool = self.shm.create_pool(file.as_fd(), w * h * 4, &self.qh, ());
        let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, &self.qh, ());
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, w, h);
        surface.commit();
        self.run_until(Duration::from_millis(200), |_| false)?;
        Ok(())
    }

    /// Wait for a configure with (or without) the Fullscreen state.
    fn expect(&mut self, fullscreen: bool) -> Result<(i32, i32)> {
        let seen = self.fs.configures;
        let ok = self.run_until(Duration::from_secs(3), |fs| {
            fs.configures > seen && fs.current.is_some_and(|(_, state)| state == fullscreen)
        })?;
        let (size, _) = self.fs.current.ok_or("no configure at all")?;
        if !ok {
            return Err(
                format!("no configure with fullscreen={fullscreen} (last size {size:?})").into(),
            );
        }
        Ok(size)
    }
}

fn ipc_window_fullscreen(title: &str) -> Result<bool> {
    let dir = std::env::var("XDG_RUNTIME_DIR")?;
    let display = std::env::var("WAYLAND_DISPLAY")?;
    let stream = UnixStream::connect(format!("{dir}/meridian-{display}.sock"))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let line = BufReader::new(stream)
        .lines()
        .next()
        .ok_or("no state on the IPC socket")??;
    // The window list is JSON; find our window's entry and its flag.
    let entry = line
        .split("},{")
        .find(|part| part.contains(&format!("\"title\":\"{title}\"")))
        .ok_or("window not in the IPC state")?;
    Ok(entry.contains("\"fullscreen\":true"))
}

fn ipc_action(action: &str) -> Result<()> {
    let dir = std::env::var("XDG_RUNTIME_DIR")?;
    let display = std::env::var("WAYLAND_DISPLAY")?;
    let mut stream = UnixStream::connect(format!("{dir}/meridian-{display}.sock"))?;
    writeln!(stream, r#"{{"action":"{action}"}}"#)?;
    std::thread::sleep(Duration::from_millis(100));
    Ok(())
}

pub fn run() -> Result<()> {
    let conn = Connection::connect_to_env()?;
    let (globals, queue) = registry_queue_init::<Fs>(&conn)?;
    let qh = queue.handle();
    let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 4..=6, ())?;
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ())?;
    let wm_base: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=6, ())?;
    let _output: wl_output::WlOutput = globals.bind(&qh, 1..=4, ())?;
    let mut env = Env {
        conn,
        queue,
        qh: qh.clone(),
        fs: Fs::default(),
        shm,
    };

    // 0. An app that starts fullscreen asks before its first commit; the
    // initial configure must already be fullscreen.
    {
        let early = compositor.create_surface(&qh, ());
        let early_xdg = wm_base.get_xdg_surface(&early, &qh, ());
        let early_top = early_xdg.get_toplevel(&qh, ());
        early_top.set_title("fs-early".into());
        early_top.set_fullscreen(None);
        early.commit();
        let size = env.expect(true)?;
        let output = env.fs.output_size.ok_or("the output never said its size")?;
        if size != output {
            return Err(format!(
                "starting fullscreen gives {size:?}, but the monitor is {output:?}"
            )
            .into());
        }
        println!("ok: a window that starts fullscreen is configured fullscreen at {size:?}");
        early_top.destroy();
        early_xdg.destroy();
        early.destroy();
        env.fs.current = None;
    }

    let surface = compositor.create_surface(&qh, ());
    let xdg = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_title("fs-test".into());
    surface.commit();
    env.expect(false)?;
    env.draw(&surface, (360, 240))?;
    let output = env.fs.output_size.ok_or("the output never said its size")?;

    // 1. The app asks for fullscreen (F11).
    toplevel.set_fullscreen(None);
    let size = env.expect(true)?;
    if size != output {
        return Err(format!("fullscreen size {size:?}, but the monitor is {output:?}").into());
    }
    env.draw(&surface, size)?;
    println!("ok: fullscreen request gives the monitor's size {size:?}");
    if !ipc_window_fullscreen("fs-test")? {
        return Err("the IPC state does not say the window is fullscreen".into());
    }
    println!("ok: the IPC state says fullscreen");

    // 2. And leaves it.
    toplevel.unset_fullscreen();
    let size = env.expect(false)?;
    if size != (360, 240) {
        return Err(
            format!("after leaving fullscreen the size is {size:?}, not the old 360x240").into(),
        );
    }
    env.draw(&surface, size)?;
    println!("ok: leaving fullscreen brings back 360x240");

    // 3. The compositor's own toggle (Mod+F) on the focused window.
    ipc_action("toggle-fullscreen")?;
    let size = env.expect(true)?;
    env.draw(&surface, size)?;
    ipc_action("toggle-fullscreen")?;
    let size = env.expect(false)?;
    if size != (360, 240) {
        return Err(format!("toggle-fullscreen twice gives {size:?}, not 360x240").into());
    }
    println!("ok: toggle-fullscreen goes in and out");
    Ok(())
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Fs {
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

impl Dispatch<wl_output::WlOutput, ()> for Fs {
    fn event(
        fs: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Mode {
            flags: WEnum::Value(flags),
            width,
            height,
            ..
        } = event
            && flags.contains(wl_output::Mode::Current)
        {
            fs.output_size = Some((width, height));
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Fs {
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

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Fs {
    fn event(
        fs: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Configure {
            width,
            height,
            states,
        } = event
        {
            let fullscreen = states
                .chunks_exact(4)
                .any(|s| u32::from_ne_bytes([s[0], s[1], s[2], s[3]]) == FULLSCREEN);
            fs.pending = Some(((width, height), fullscreen));
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Fs {
    fn event(
        fs: &mut Self,
        xdg: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
            if let Some(((w, h), fullscreen)) = fs.pending.take() {
                // 0x0 means "pick your own size": keep what we draw.
                let size = if w == 0 || h == 0 {
                    fs.current.map_or((360, 240), |(size, _)| size)
                } else {
                    (w, h)
                };
                fs.current = Some((size, fullscreen));
            }
            fs.configures += 1;
        }
    }
}

delegate_noop!(Fs: ignore wl_compositor::WlCompositor);
delegate_noop!(Fs: ignore wl_surface::WlSurface);
delegate_noop!(Fs: ignore wl_shm::WlShm);
delegate_noop!(Fs: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Fs: ignore wl_buffer::WlBuffer);
