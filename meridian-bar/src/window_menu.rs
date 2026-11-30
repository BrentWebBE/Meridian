//! The window menu: the focused app's name in the bar, and on click a menu of
//! things Terra can do to that window for any app.
//!
//! This replaces a fake "File Edit View Window" strip. Showing an app's own
//! menus there is not possible for GTK 4 apps (they no longer publish them),
//! so the menu offers window actions instead, which work for every app.
//!
//! Every action names its window by id (`Request::Window`). By the time an
//! item is clicked the keyboard is on the menu, so "the focused window"
//! would be the wrong target.

use std::{cell::RefCell, rc::Rc};

use gtk::{gdk, gio, glib, prelude::*};
use meridian_common::ipc::{Request, State, WindowAction, WindowInfo};

/// What the menu acts on, refreshed from every compositor state.
#[derive(Default)]
struct Target {
    id: Option<u32>,
    app_id: String,
    /// The app's desktop file, when it has one.
    app: Option<gio_unix::DesktopAppInfo>,
}

/// Cheap to clone: every field is a reference-counted handle.
#[derive(Clone)]
pub struct WindowMenu {
    pub button: gtk::MenuButton,
    label: gtk::Label,
    target: Rc<RefCell<Target>>,
    /// A state that arrived while the menu was open, applied once it closes.
    /// Rebuilding an open menu (say right after "Minimize") kept GTK from
    /// finishing the close, which left the menu holding the keyboard.
    pending: Rc<RefCell<Option<(State, String)>>>,
}

impl WindowMenu {
    pub fn new(send: fn(&Request)) -> Self {
        let label = gtk::Label::builder().label("Desktop").css_classes(["app-name"]).build();
        let arrow = gtk::Image::from_icon_name("pan-down-symbolic");
        arrow.add_css_class("arrow");
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        content.append(&label);
        content.append(&arrow);

        let popover = gtk::PopoverMenu::builder().has_arrow(false).css_classes(["window-menu"]).build();
        if meridian_common::shell::reduced_motion() {
            popover.add_css_class("no-motion");
        }
        let button = gtk::MenuButton::builder()
            .child(&content)
            .popover(&popover)
            .css_classes(["window-menu-button"])
            .valign(gtk::Align::Center)
            .tooltip_text("Window menu")
            .sensitive(false)
            .build();
        button.set_cursor(gdk::Cursor::from_name("pointer", None).as_ref());

        let target = Rc::new(RefCell::new(Target::default()));
        button.insert_action_group("win", Some(&actions(&target, send)));
        let menu = Self { button, label, target, pending: Rc::new(RefCell::new(None)) };

        let after_close = menu.clone();
        popover.connect_closed(move |_| {
            let pending = after_close.pending.borrow_mut().take();
            if let Some((state, app_name)) = pending {
                after_close.apply(&state, &app_name);
            }
        });
        menu
    }

    /// Follow the compositor: which app is focused, is it maximized, which
    /// space is it on. Waits while the menu is open.
    pub fn update(&self, state: &State, app_name: &str) {
        if self.button.popover().is_some_and(|popover| popover.is_visible()) {
            *self.pending.borrow_mut() = Some((state.clone(), app_name.to_string()));
            return;
        }
        self.apply(state, app_name);
    }

    fn apply(&self, state: &State, app_name: &str) {
        self.label.set_label(app_name);
        let focused = state.windows.iter().find(|window| window.focused);
        self.button.set_sensitive(focused.is_some());
        let Some(window) = focused else {
            *self.target.borrow_mut() = Target::default();
            return;
        };

        let mut target = self.target.borrow_mut();
        if target.app_id != window.app_id {
            target.app = gio_unix::DesktopAppInfo::new(&format!("{}.desktop", window.app_id));
            target.app_id = window.app_id.clone();
        }
        target.id = Some(window.id);
        let can_open_new = target.app.as_ref().is_some_and(|app| app.list_actions().iter().any(|a| a == "new-window"));
        drop(target);

        if let Some(popover) = self.button.popover().and_downcast::<gtk::PopoverMenu>() {
            popover.set_menu_model(Some(&model(window, state, app_name, can_open_new)));
        }
    }
}

/// The menu's items, for the window as it is now.
fn model(window: &WindowInfo, state: &State, app_name: &str, can_open_new: bool) -> gio::Menu {
    let menu = gio::Menu::new();

    if can_open_new {
        let section = gio::Menu::new();
        section.append(Some(&format!("New {app_name} Window")), Some("win.new-window"));
        menu.append_section(None, &section);
    }

    let size = gio::Menu::new();
    size.append(Some("Minimize"), Some("win.minimize"));
    size.append(Some(if window.maximized { "Restore" } else { "Maximize" }), Some("win.toggle-maximize"));
    size.append(Some(if window.fullscreen { "Leave Full Screen" } else { "Full Screen" }), Some("win.toggle-fullscreen"));
    menu.append_section(None, &size);

    // Only the other spaces: moving to the one it is on would do nothing.
    let spaces = gio::Menu::new();
    for number in 1..=state.space_count {
        if number - 1 != window.space {
            let item = gio::MenuItem::new(Some(&format!("Space {number}")), None);
            item.set_action_and_target_value(Some("win.move-to-space"), Some(&(number as i32).to_variant()));
            spaces.append_item(&item);
        }
    }
    let moving = gio::Menu::new();
    moving.append_submenu(Some("Move to Space"), &spaces);
    menu.append_section(None, &moving);

    let closing = gio::Menu::new();
    closing.append(Some("Close"), Some("win.close"));
    menu.append_section(None, &closing);
    menu
}

/// The actions behind the items. Each reads the current target when run.
fn actions(target: &Rc<RefCell<Target>>, send: fn(&Request)) -> gio::SimpleActionGroup {
    let group = gio::SimpleActionGroup::new();

    for (name, action) in [
        ("minimize", WindowAction::Minimize),
        ("toggle-maximize", WindowAction::ToggleMaximize),
        ("toggle-fullscreen", WindowAction::ToggleFullscreen),
        ("close", WindowAction::Close),
    ] {
        let simple = gio::SimpleAction::new(name, None);
        let target = target.clone();
        simple.connect_activate(move |_, _| {
            if let Some(id) = target.borrow().id {
                send(&Request::Window { id, action });
            }
        });
        group.add_action(&simple);
    }

    let move_to = gio::SimpleAction::new("move-to-space", Some(glib::VariantTy::INT32));
    let move_target = target.clone();
    move_to.connect_activate(move |_, parameter| {
        let number = parameter.and_then(|p| p.get::<i32>()).unwrap_or(0);
        if let (Some(id), Ok(number)) = (move_target.borrow().id, u8::try_from(number)) {
            send(&Request::Window { id, action: WindowAction::MoveToSpace(number) });
        }
    });
    group.add_action(&move_to);

    // "New window" asks the app itself, through its desktop file's
    // new-window action, with a launch context so the new window may take
    // focus (xdg-activation).
    let new_window = gio::SimpleAction::new("new-window", None);
    let new_target = target.clone();
    new_window.connect_activate(move |_, _| {
        let Some(app) = new_target.borrow().app.clone() else { return };
        let context = gdk::Display::default().map(|display| display.app_launch_context());
        app.launch_action("new-window", context.as_ref());
    });
    group.add_action(&new_window);

    group
}
