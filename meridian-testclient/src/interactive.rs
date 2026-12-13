//! Tests that need one simple action from a person (a click, a key press).
//! Each opens coloured windows, prints what to do, and prints PASS or FAIL.
//! Run them inside `scripts/nested-session.sh` or a real Meridian session.

use std::time::{Duration, Instant};

use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalList, GlobalListContents, registry_queue_init},
    protocol::{wl_buffer, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface},
};
use wayland_protocols::{
    wp::{
        keyboard_shortcuts_inhibit::zv1::client::{
            zwp_keyboard_shortcuts_inhibit_manager_v1 as inhibit_manager, zwp_keyboard_shortcuts_inhibitor_v1 as inhibitor,
        },
        pointer_constraints::zv1::client::{zwp_locked_pointer_v1 as locked_pointer, zwp_pointer_constraints_v1 as constraints},
        relative_pointer::zv1::client::{zwp_relative_pointer_manager_v1 as relative_manager, zwp_relative_pointer_v1 as relative},
    },
    xdg::{
        activation::v1::client::{xdg_activation_token_v1 as token, xdg_activation_v1 as activation},
        shell::client::{xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base},
    },
};

use crate::Result;

const KEY_Q: u32 = 16;
const KEY_LEFTALT: u32 = 56;
const KEY_RIGHTALT: u32 = 100;
const BTN_PRESSED: u32 = 1;

const ORANGE: u32 = 0xffe08030;
const BLUE: u32 = 0xff3060c0;
const GREEN: u32 = 0xff40a060;
const PURPLE: u32 = 0xff8050b0;

#[derive(Default)]
struct Ui {
    configured: Vec<wl_surface::WlSurface>,
    keyboard_focus: Option<wl_surface::WlSurface>,
    pointer_focus: Option<wl_surface::WlSurface>,
    /// The latest button press: serial and the surface it landed on.
    click: Option<(u32, wl_surface::WlSurface)>,
    alt_down: bool,
    alt_q: bool,
    close_requested: bool,
    inhibitor_active: bool,
    locked: bool,
    unlocked: bool,
    motions: u32,
    relative_motions: u32,
    token: Option<String>,
    /// Where the compositor placed the popup (x, y, width, height), relative to its parent.
    popup_placed: Option<(i32, i32, i32, i32)>,
    popup_done: bool,
    /// Pointer events per surface, for the menu test.
    enters: Vec<wl_surface::WlSurface>,
    motions_on: Vec<wl_surface::WlSurface>,
    presses_on: Vec<wl_surface::WlSurface>,
}

struct Env {
    conn: Connection,
    queue: EventQueue<Ui>,
    qh: QueueHandle<Ui>,
    globals: GlobalList,
    ui: Ui,
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    wm_base: xdg_wm_base::XdgWmBase,
    seat: wl_seat::WlSeat,
    pointer: wl_pointer::WlPointer,
    _keyboard: wl_keyboard::WlKeyboard,
    xdg_surfaces: Vec<(wl_surface::WlSurface, xdg_surface::XdgSurface)>,
}

impl Env {
    fn new() -> Result<Self> {
        let conn = Connection::connect_to_env()?;
        let (globals, queue) = registry_queue_init::<Ui>(&conn)?;
        let qh = queue.handle();
        let compositor = globals.bind(&qh, 4..=6, ())?;
        let shm = globals.bind(&qh, 1..=1, ())?;
        let wm_base = globals.bind(&qh, 1..=6, ())?;
        let seat: wl_seat::WlSeat = globals.bind(&qh, 5..=9, ())?;
        let pointer = seat.get_pointer(&qh, ());
        let keyboard = seat.get_keyboard(&qh, ());
        Ok(Self {
            conn,
            queue,
            qh,
            globals,
            ui: Ui::default(),
            compositor,
            shm,
            wm_base,
            seat,
            pointer,
            _keyboard: keyboard,
            xdg_surfaces: Vec::new(),
        })
    }

    /// A window filled with one colour, shown once the compositor configured it.
    fn window(&mut self, title: &str, color: u32) -> Result<wl_surface::WlSurface> {
        const W: i32 = 360;
        const H: i32 = 240;
        let surface = self.compositor.create_surface(&self.qh, ());
        let xdg = self.wm_base.get_xdg_surface(&surface, &self.qh, surface.clone());
        let toplevel = xdg.get_toplevel(&self.qh, ());
        toplevel.set_title(title.into());
        self.xdg_surfaces.push((surface.clone(), xdg));
        surface.commit();
        self.run_until(Duration::from_secs(5), |ui| ui.configured.contains(&surface))?;
        self.fill(&surface, W, H, color)?;
        Ok(surface)
    }

    fn xdg_of(&self, surface: &wl_surface::WlSurface) -> Option<xdg_surface::XdgSurface> {
        self.xdg_surfaces.iter().find(|(s, _)| s == surface).map(|(_, xdg)| xdg.clone())
    }

    /// Give `surface` a buffer of one colour and show it.
    fn fill(&mut self, surface: &wl_surface::WlSurface, w: i32, h: i32, color: u32) -> Result<()> {
        let bytes = (w * h * 4) as usize;
        let dir = std::env::var("XDG_RUNTIME_DIR")?;
        let path = format!("{dir}/meridian-testclient-{}.shm", std::process::id());
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path)?;
        std::fs::remove_file(&path)?;
        let pixels: Vec<u8> = std::iter::repeat_n(color.to_le_bytes(), w as usize * h as usize).flatten().collect();
        std::io::Write::write_all(&mut &file, &pixels)?;
        let pool = self.shm.create_pool(std::os::fd::AsFd::as_fd(&file), bytes as i32, &self.qh, ());
        let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, &self.qh, ());
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, w, h);
        surface.commit();
        self.run_until(Duration::from_millis(300), |_| false)?;
        Ok(())
    }

    /// Handle events until `done` says so or `timeout` passes. Returns
    /// whether `done` became true.
    fn run_until(&mut self, timeout: Duration, mut done: impl FnMut(&Ui) -> bool) -> Result<bool> {
        let deadline = Instant::now() + timeout;
        loop {
            self.conn.flush()?;
            self.queue.dispatch_pending(&mut self.ui)?;
            if done(&self.ui) {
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

    /// Ask for an activation token, with or without the serial of a click.
    fn token(&mut self, serial: Option<u32>, surface: &wl_surface::WlSurface) -> Result<String> {
        let manager: activation::XdgActivationV1 = self.globals.bind(&self.qh, 1..=1, ())?;
        let request = manager.get_activation_token(&self.qh, ());
        if let Some(serial) = serial {
            request.set_serial(serial, &self.seat);
        }
        request.set_surface(surface);
        request.commit();
        self.ui.token = None;
        self.run_until(Duration::from_secs(3), |ui| ui.token.is_some())?;
        self.ui.token.take().ok_or_else(|| "no activation token came back".into())
    }

    fn activate(&mut self, token: String, surface: &wl_surface::WlSurface) -> Result<()> {
        let manager: activation::XdgActivationV1 = self.globals.bind(&self.qh, 1..=1, ())?;
        manager.activate(token, surface);
        Ok(())
    }
}

/// Focus hand-over: a click in one window may bring another to the front;
/// a window nobody clicked may not.
pub fn activation() -> Result<()> {
    let mut env = Env::new()?;
    let blue = env.window("blue", BLUE)?;
    let orange = env.window("orange", ORANGE)?;
    env.run_until(Duration::from_secs(2), |ui| ui.keyboard_focus.as_ref() == Some(&orange))?;

    // 1. Without a click: the blue window tries to take focus by itself.
    let sneaky = env.token(None, &blue)?;
    env.activate(sneaky, &blue)?;
    let stolen = env.run_until(Duration::from_millis(1500), |ui| ui.keyboard_focus.as_ref() == Some(&blue))?;
    if stolen {
        return Err("the blue window took focus without any click (focus stealing)".into());
    }
    println!("ok: the blue window could not take focus by itself");

    // 2. With a click.
    println!("\n>>> Click once inside the ORANGE window (within 30 s).");
    env.ui.click = None;
    let clicked = env.run_until(Duration::from_secs(30), |ui| ui.click.as_ref().is_some_and(|(_, s)| *s == orange))?;
    if !clicked {
        return Err("no click in the orange window within 30 s".into());
    }
    let serial = env.ui.click.as_ref().map(|(serial, _)| *serial);
    let token = env.token(serial, &orange)?;
    env.activate(token, &blue)?;
    let focused = env.run_until(Duration::from_secs(2), |ui| ui.keyboard_focus.as_ref() == Some(&blue))?;
    if !focused {
        return Err("after your click the orange window asked to hand focus to the blue one, but nothing happened".into());
    }
    println!("ok: your click let the orange window bring the blue one to the front");
    Ok(())
}

/// A VM or remote desktop asks for every key, including the compositor's.
pub fn shortcuts() -> Result<()> {
    let mut env = Env::new()?;
    let green = env.window("green", GREEN)?;
    let manager: inhibit_manager::ZwpKeyboardShortcutsInhibitManagerV1 = env.globals.bind(&env.qh, 1..=1, ())?;
    let _inhibitor = manager.inhibit_shortcuts(&green, &env.seat, &env.qh, ());

    println!(
        ">>> Click the GREEN window, then press Alt+Q (within 30 s).\n    \
         (Nested, Alt is the Mod key and Alt+Q would normally close the window;\n    \
         in a real session press Super+Q instead.)"
    );
    let done = env.run_until(Duration::from_secs(30), |ui| ui.alt_q || ui.close_requested)?;
    if env.ui.close_requested {
        return Err("the compositor used the key as its own shortcut and asked the window to close".into());
    }
    if !done {
        return Err("no Alt+Q arrived within 30 s".into());
    }
    if !env.ui.inhibitor_active {
        return Err("the key arrived, but the compositor never said the inhibitor was active".into());
    }
    println!("ok: Alt+Q went to the window and the window stayed open");
    Ok(())
}

/// Games and 3D tools lock the pointer in place and read raw motion.
pub fn pointer_lock() -> Result<()> {
    let mut env = Env::new()?;
    let purple = env.window("purple", PURPLE)?;
    let constraints: constraints::ZwpPointerConstraintsV1 = env.globals.bind(&env.qh, 1..=1, ())?;
    let relative: relative_manager::ZwpRelativePointerManagerV1 = env.globals.bind(&env.qh, 1..=1, ())?;
    let _relative = relative.get_relative_pointer(&env.pointer, &env.qh, ());

    println!(">>> Click inside the PURPLE window (within 30 s).");
    let clicked = env.run_until(Duration::from_secs(30), |ui| ui.click.as_ref().is_some_and(|(_, s)| *s == purple))?;
    if !clicked {
        return Err("no click in the purple window within 30 s".into());
    }
    let lock = constraints.lock_pointer(&purple, &env.pointer, None, constraints::Lifetime::Persistent, &env.qh, ());
    if !env.run_until(Duration::from_secs(2), |ui| ui.locked)? {
        return Err("the compositor did not lock the pointer".into());
    }
    println!(">>> Locked. Now move the mouse around INSIDE the nested window for 4 seconds.");
    env.ui.motions = 0;
    env.run_until(Duration::from_secs(4), |_| false)?;
    let (motions, raw) = (env.ui.motions, env.ui.relative_motions);
    lock.destroy();
    env.run_until(Duration::from_millis(300), |_| false)?;

    println!("raw motion events while locked: {raw} (0 is expected nested; a real session sends them)");
    if motions > 0 {
        return Err(format!("the pointer moved {motions} times while it was locked").into());
    }
    println!("ok: the pointer stayed in place while locked (if you did move the mouse); the lock is released now");
    Ok(())
}

/// Sends synthetic pointer events through the compositor's IPC socket, over
/// one connection kept open. Only development builds of the compositor act
/// on them.
struct Mouse(std::os::unix::net::UnixStream);

impl Mouse {
    fn connect() -> Result<Self> {
        let dir = std::env::var("XDG_RUNTIME_DIR")?;
        let display = std::env::var("WAYLAND_DISPLAY")?;
        Ok(Self(std::os::unix::net::UnixStream::connect(format!("{dir}/meridian-{display}.sock"))?))
    }

    /// Move to (x, y) relative to the window titled `title`, then press or
    /// release `button` if given.
    fn send(&mut self, title: &str, x: i32, y: i32, button: Option<u32>, pressed: bool) -> Result<()> {
        use std::io::Write as _;
        let button = button.map_or("null".to_string(), |b| b.to_string());
        writeln!(
            self.0,
            r#"{{"debug-pointer":{{"title":"{title}","x":{x},"y":{y},"button":{button},"pressed":{pressed}}}}}"#
        )?;
        Ok(())
    }
}

/// App menus, end to end and without a person: right-click opens a menu with
/// a grab; hovering and clicking must reach the menu; a click outside must
/// close it. Needs a development (debug) build of the compositor.
pub fn menu() -> Result<()> {
    const BTN_LEFT: u32 = 0x110;
    const BTN_RIGHT: u32 = 0x111;
    let mut env = Env::new()?;
    let parent = env.window("menu-parent", GREEN)?;
    let pause = |env: &mut Env, ms| env.run_until(Duration::from_millis(ms), |_| false);
    let mut mouse = Mouse::connect()?;
    let mut debug_pointer = |title: &str, x, y, button, pressed| mouse.send(title, x, y, button, pressed);

    // 1. Right-click at (40, 40) in the window.
    debug_pointer("menu-parent", 40, 40, None, false)?;
    pause(&mut env, 200)?;
    debug_pointer("menu-parent", 40, 40, Some(BTN_RIGHT), true)?;
    if !env.run_until(Duration::from_secs(2), |ui| ui.click.as_ref().is_some_and(|(_, s)| *s == parent))? {
        return Err("the right-click never reached the window (is this a debug build of meridian-comp?)".into());
    }
    let serial = env.ui.click.as_ref().map(|(serial, _)| *serial).unwrap_or_default();
    debug_pointer("menu-parent", 40, 40, Some(BTN_RIGHT), false)?;
    println!("ok: right-click reached the window");

    // 2. Open a 160x120 menu at the click, with a grab, like GTK does.
    let positioner = env.wm_base.create_positioner(&env.qh, ());
    positioner.set_size(160, 120);
    positioner.set_anchor_rect(40, 40, 1, 1);
    positioner.set_anchor(xdg_positioner::Anchor::TopLeft);
    positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
    let menu = env.compositor.create_surface(&env.qh, ());
    let xdg = env.wm_base.get_xdg_surface(&menu, &env.qh, menu.clone());
    let parent_xdg = env.xdg_of(&parent).ok_or("no xdg_surface for the parent")?;
    let popup = xdg.get_popup(Some(&parent_xdg), &positioner, &env.qh, ());
    popup.grab(&env.seat, serial);
    menu.commit();
    if !env.run_until(Duration::from_secs(2), |ui| ui.configured.contains(&menu))? {
        return Err(if env.ui.popup_done {
            "the compositor closed the menu at once (grab refused)".into()
        } else {
            "the menu was never configured".into()
        });
    }
    env.fill(&menu, 160, 120, PURPLE)?;
    let placed = env.ui.popup_placed.ok_or("no popup position from the compositor")?;
    println!("ok: menu opened at {:?} relative to the window", (placed.0, placed.1));

    // 3. Hover the middle of the menu.
    let (mx, my) = (placed.0 + 80, placed.1 + 60);
    debug_pointer("menu-parent", mx, my, None, false)?;
    let hovered = env.run_until(Duration::from_secs(2), |ui| ui.motions_on.contains(&menu) || ui.enters.contains(&menu))?;
    if !hovered {
        let on = env.ui.pointer_focus.as_ref().map(|s| if *s == parent { "the window behind it" } else { "something else" });
        return Err(format!("hovering the menu did not reach it (pointer focus: {})", on.unwrap_or("nothing")).into());
    }
    println!("ok: hovering the menu reaches it");

    // 4. Click inside the menu.
    debug_pointer("menu-parent", mx, my, Some(BTN_LEFT), true)?;
    debug_pointer("menu-parent", mx, my, Some(BTN_LEFT), false)?;
    if !env.run_until(Duration::from_secs(2), |ui| ui.presses_on.contains(&menu))? {
        return Err("a click inside the menu did not reach it".into());
    }
    if env.ui.popup_done {
        return Err("a click inside the menu closed it".into());
    }
    println!("ok: a click inside the menu reaches it and keeps it open");

    // 5. Click on the empty desktop, outside the app. (A click elsewhere in
    // the app's own window goes to the app, which closes its own menu: that
    // is how the protocol divides the work.)
    debug_pointer("menu-parent", 500, 300, Some(BTN_LEFT), true)?;
    debug_pointer("menu-parent", 500, 300, Some(BTN_LEFT), false)?;
    if !env.run_until(Duration::from_secs(2), |ui| ui.popup_done)? {
        return Err("a click on the desktop, outside the app, did not close the menu".into());
    }
    println!("ok: a click outside the app closes the menu");
    Ok(())
}

/// Entry point for `meridian-testclient <mode>`.
pub fn run(mode: &str) -> Option<Result<()>> {
    Some(match mode {
        "activation" => activation(),
        "shortcuts" => shortcuts(),
        "pointer-lock" => pointer_lock(),
        "menu" => menu(),
        _ => return None,
    })
}

// ---- event handling -----------------------------------------------------------

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Ui {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Ui {
    fn event(_: &mut Self, base: &xdg_wm_base::XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, wl_surface::WlSurface> for Ui {
    fn event(ui: &mut Self, xdg: &xdg_surface::XdgSurface, event: xdg_surface::Event, surface: &wl_surface::WlSurface, _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
            if !ui.configured.contains(surface) {
                ui.configured.push(surface.clone());
            }
        }
    }
}

impl Dispatch<xdg_popup::XdgPopup, ()> for Ui {
    fn event(ui: &mut Self, _: &xdg_popup::XdgPopup, event: xdg_popup::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            xdg_popup::Event::Configure { x, y, width, height } => ui.popup_placed = Some((x, y, width, height)),
            xdg_popup::Event::PopupDone => ui.popup_done = true,
            _ => {}
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Ui {
    fn event(ui: &mut Self, _: &xdg_toplevel::XdgToplevel, event: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_toplevel::Event::Close = event {
            ui.close_requested = true;
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Ui {
    fn event(ui: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_keyboard::Event::Enter { surface, .. } => ui.keyboard_focus = Some(surface),
            wl_keyboard::Event::Leave { .. } => {
                ui.keyboard_focus = None;
                ui.alt_down = false;
            }
            wl_keyboard::Event::Key { key, state, .. } => {
                let pressed = matches!(state, WEnum::Value(wl_keyboard::KeyState::Pressed));
                if key == KEY_LEFTALT || key == KEY_RIGHTALT {
                    ui.alt_down = pressed;
                } else if key == KEY_Q && pressed && ui.alt_down {
                    ui.alt_q = true;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Ui {
    fn event(ui: &mut Self, _: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_pointer::Event::Enter { surface, .. } => {
                ui.enters.push(surface.clone());
                ui.pointer_focus = Some(surface);
            }
            wl_pointer::Event::Leave { .. } => ui.pointer_focus = None,
            wl_pointer::Event::Motion { .. } => {
                ui.motions += 1;
                if let Some(surface) = ui.pointer_focus.clone() {
                    ui.motions_on.push(surface);
                }
            }
            wl_pointer::Event::Button { serial, state: WEnum::Value(state), .. } if state as u32 == BTN_PRESSED => {
                if let Some(surface) = ui.pointer_focus.clone() {
                    ui.presses_on.push(surface.clone());
                    ui.click = Some((serial, surface));
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<token::XdgActivationTokenV1, ()> for Ui {
    fn event(ui: &mut Self, _: &token::XdgActivationTokenV1, event: token::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let token::Event::Done { token } = event {
            ui.token = Some(token);
        }
    }
}

impl Dispatch<inhibitor::ZwpKeyboardShortcutsInhibitorV1, ()> for Ui {
    fn event(ui: &mut Self, _: &inhibitor::ZwpKeyboardShortcutsInhibitorV1, event: inhibitor::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            inhibitor::Event::Active => ui.inhibitor_active = true,
            inhibitor::Event::Inactive => ui.inhibitor_active = false,
            _ => {}
        }
    }
}

impl Dispatch<locked_pointer::ZwpLockedPointerV1, ()> for Ui {
    fn event(ui: &mut Self, _: &locked_pointer::ZwpLockedPointerV1, event: locked_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            locked_pointer::Event::Locked => ui.locked = true,
            locked_pointer::Event::Unlocked => ui.unlocked = true,
            _ => {}
        }
    }
}

impl Dispatch<relative::ZwpRelativePointerV1, ()> for Ui {
    fn event(ui: &mut Self, _: &relative::ZwpRelativePointerV1, _: relative::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        ui.relative_motions += 1;
    }
}

delegate_noop!(Ui: ignore wl_compositor::WlCompositor);
delegate_noop!(Ui: ignore wl_surface::WlSurface);
delegate_noop!(Ui: ignore wl_shm::WlShm);
delegate_noop!(Ui: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Ui: ignore wl_buffer::WlBuffer);
delegate_noop!(Ui: ignore wl_seat::WlSeat);
delegate_noop!(Ui: ignore xdg_positioner::XdgPositioner);
delegate_noop!(Ui: ignore activation::XdgActivationV1);
delegate_noop!(Ui: ignore inhibit_manager::ZwpKeyboardShortcutsInhibitManagerV1);
delegate_noop!(Ui: ignore constraints::ZwpPointerConstraintsV1);
delegate_noop!(Ui: ignore relative_manager::ZwpRelativePointerManagerV1);
