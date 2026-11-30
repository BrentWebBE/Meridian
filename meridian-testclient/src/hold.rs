//! `meridian-testclient hold TITLE SECONDS`: show one window with a title
//! bar drawn by the compositor (server-side decoration) and keep it open for
//! SECONDS, answering frame callbacks. Used by scripts/drag-bench.sh, which
//! drags it around by that title bar with synthetic input.

use std::{
    io::Write,
    os::fd::AsFd,
    time::{Duration, Instant},
};

use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer, wl_callback, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface,
    },
};
use wayland_protocols::xdg::{
    decoration::zv1::client::{
        zxdg_decoration_manager_v1 as deco_manager, zxdg_toplevel_decoration_v1 as deco,
    },
    shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};

use crate::Result;

#[derive(Default)]
struct Held {
    configured: bool,
}

pub fn run(title: &str, seconds: u64) -> Result<()> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Held>(&conn)?;
    let qh = queue.handle();
    let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 4..=6, ())?;
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ())?;
    let wm_base: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=6, ())?;
    let decorations: deco_manager::ZxdgDecorationManagerV1 = globals.bind(&qh, 1..=1, ())?;
    let mut held = Held::default();

    let surface = compositor.create_surface(&qh, ());
    let xdg = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_title(title.into());
    let decoration = decorations.get_toplevel_decoration(&toplevel, &qh, ());
    decoration.set_mode(deco::Mode::ServerSide);
    surface.commit();
    while !held.configured {
        queue.blocking_dispatch(&mut held)?;
    }

    const W: i32 = 480;
    const H: i32 = 320;
    let dir = std::env::var("XDG_RUNTIME_DIR")?;
    let path = format!("{dir}/meridian-testclient-hold-{}.shm", std::process::id());
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)?;
    std::fs::remove_file(&path)?;
    let pixels: Vec<u8> = std::iter::repeat_n(0xff3060c0u32.to_le_bytes(), (W * H) as usize)
        .flatten()
        .collect();
    file.write_all(&pixels)?;
    let pool = shm.create_pool(file.as_fd(), W * H * 4, &qh, ());
    let buffer = pool.create_buffer(0, W, H, W * 4, wl_shm::Format::Argb8888, &qh, ());
    surface.attach(Some(&buffer), 0, 0);
    surface.damage_buffer(0, 0, W, H);
    surface.commit();
    println!("window {title:?} shown for {seconds} s");

    let end = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < end {
        conn.flush()?;
        queue.dispatch_pending(&mut held)?;
        if let Some(guard) = conn.prepare_read() {
            let _ = guard.read();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Held {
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

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Held {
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

impl Dispatch<xdg_surface::XdgSurface, ()> for Held {
    fn event(
        held: &mut Self,
        xdg: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
            held.configured = true;
        }
    }
}

delegate_noop!(Held: ignore wl_compositor::WlCompositor);
delegate_noop!(Held: ignore wl_surface::WlSurface);
delegate_noop!(Held: ignore wl_shm::WlShm);
delegate_noop!(Held: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Held: ignore wl_buffer::WlBuffer);
delegate_noop!(Held: ignore wl_callback::WlCallback);
delegate_noop!(Held: ignore xdg_toplevel::XdgToplevel);
delegate_noop!(Held: ignore deco_manager::ZxdgDecorationManagerV1);
delegate_noop!(Held: ignore deco::ZxdgToplevelDecorationV1);
