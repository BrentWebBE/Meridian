//! The bell and its panel (issue #61): recent notifications, Focus (do not
//! disturb), "Clear all". The list itself lives in meridian-notify; this asks
//! for it over D-Bus (`org.meridian.Notifications`) when the panel opens or
//! the list changes while it is open.
//!
//! The bell shows a dot while something is unread. With Focus on it shows a
//! different icon and its tooltip says so: the state is never only a colour.

use std::{cell::RefCell, rc::Rc};

use gtk::{gio, glib, prelude::*};

const NOTIFY_NAME: &str = "org.freedesktop.Notifications";
const NOTIFY_PATH: &str = "/org/meridian/Notifications";
const NOTIFY_INTERFACE: &str = "org.meridian.Notifications";
const BELL_ICON: &str = "preferences-system-notifications-symbolic";
const FOCUS_ICON: &str = "notifications-disabled-symbolic";

/// One entry as meridian-notify sends it.
type Entry = (u32, String, String, String, String, i64, bool);

struct Bell {
    button: gtk::MenuButton,
    icon: gtk::Image,
    dot: gtk::Box,
    focus: gtk::Switch,
    list: gtk::ListBox,
    empty: gtk::Label,
    clear: gtk::Button,
    bus: RefCell<Option<gio::DBusConnection>>,
    unread: std::cell::Cell<u32>,
}

pub fn bell() -> gtk::MenuButton {
    let icon = gtk::Image::from_icon_name(BELL_ICON);
    let dot = gtk::Box::builder()
        .css_classes(["unread-dot"])
        .halign(gtk::Align::End)
        .valign(gtk::Align::Start)
        .visible(false)
        .build();
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&icon));
    overlay.add_overlay(&dot);

    // ---- the panel -------------------------------------------------------
    let title = gtk::Label::builder()
        .label("Notifications")
        .css_classes(["panel-title"])
        .hexpand(true)
        .xalign(0.0)
        .build();
    let focus = gtk::Switch::builder().valign(gtk::Align::Center).build();
    let focus_label = gtk::Label::builder()
        .label("Focus")
        .css_classes(["focus-label"])
        .mnemonic_widget(&focus)
        .build();
    focus.update_property(&[gtk::accessible::Property::Label(
        "Focus: no pop-ups except critical ones",
    )]);
    let header = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .css_classes(["panel-header"])
        .build();
    header.append(&title);
    header.append(&focus_label);
    header.append(&focus);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["history"])
        .build();
    let empty = gtk::Label::builder()
        .label("No notifications")
        .css_classes(["empty"])
        .build();
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(420)
        .child(&list)
        .build();
    let clear = gtk::Button::builder()
        .label("Clear all")
        .css_classes(["clear-all"])
        .halign(gtk::Align::End)
        .build();

    let panel = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .css_classes(["notification-panel"])
        .width_request(340)
        .build();
    panel.append(&header);
    panel.append(&empty);
    panel.append(&scroller);
    panel.append(&clear);
    let popover = gtk::Popover::builder()
        .child(&panel)
        .has_arrow(false)
        .css_classes(["notification-popover"])
        .build();

    let button = gtk::MenuButton::builder()
        .child(&overlay)
        .popover(&popover)
        .css_classes(["bell"])
        .valign(gtk::Align::Center)
        .tooltip_text("No new notifications")
        .build();

    let bell = Rc::new(Bell {
        button: button.clone(),
        icon,
        dot,
        focus,
        list,
        empty,
        clear,
        bus: RefCell::new(None),
        unread: std::cell::Cell::new(0),
    });
    bell.connect();
    // The callbacks only hold weak references; this keeps `Bell` alive for
    // as long as the button exists.
    button.connect_destroy(move |_| {
        let _ = &bell;
    });
    button
}

impl Bell {
    fn connect(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        gio::bus_get(
            gio::BusType::Session,
            gio::Cancellable::NONE,
            move |result| {
                let (Some(this), Ok(bus)) = (this.upgrade(), result) else {
                    return;
                };
                this.subscribe(&bus);
                *this.bus.borrow_mut() = Some(bus);
                this.call("GetFocus", None, {
                    let this = Rc::downgrade(&this);
                    move |reply| {
                        if let (Some(this), Some((on,))) =
                            (this.upgrade(), reply.and_then(|r| r.get::<(bool,)>()))
                        {
                            this.show_focus(on);
                        }
                    }
                });
            },
        );

        // Opening the panel: everything is read now, and fetch the list.
        let this = Rc::downgrade(self);
        self.button.connect_active_notify(move |button| {
            if let Some(this) = this.upgrade()
                && button.is_active()
            {
                this.call("MarkRead", None, |_| {});
                this.refresh();
            }
        });

        let this = Rc::downgrade(self);
        self.focus.connect_state_set(move |_, on| {
            if let Some(this) = this.upgrade() {
                this.call("SetFocus", Some((on,).to_variant()), |_| {});
            }
            glib::Propagation::Proceed
        });

        let this = Rc::downgrade(self);
        self.clear.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.call("ClearHistory", None, |_| {});
            }
        });
    }

    fn subscribe(self: &Rc<Self>, bus: &gio::DBusConnection) {
        for member in ["UnreadChanged", "HistoryChanged", "FocusChanged"] {
            let this = Rc::downgrade(self);
            #[allow(deprecated)] // the replacement API is newer than our minimum GLib
            let _subscription = bus.signal_subscribe(
                None,
                Some(NOTIFY_INTERFACE),
                Some(member),
                Some(NOTIFY_PATH),
                None,
                gio::DBusSignalFlags::NONE,
                move |_, _, _, _, member, parameters| {
                    let Some(this) = this.upgrade() else { return };
                    match member {
                        "UnreadChanged" => {
                            this.unread
                                .set(parameters.get::<(u32,)>().map_or(0, |(count,)| count));
                            this.update_bell();
                        }
                        "FocusChanged" => {
                            if let Some((on,)) = parameters.get::<(bool,)>() {
                                this.show_focus(on);
                            }
                        }
                        _ if this.button.is_active() => this.refresh(),
                        _ => {}
                    }
                },
            );
        }
    }

    /// Call a method of meridian-notify; `done` gets the reply, if any.
    fn call(
        &self,
        method: &str,
        args: Option<glib::Variant>,
        done: impl FnOnce(Option<glib::Variant>) + 'static,
    ) {
        let Some(bus) = self.bus.borrow().clone() else {
            return;
        };
        bus.call(
            Some(NOTIFY_NAME),
            NOTIFY_PATH,
            NOTIFY_INTERFACE,
            method,
            args.as_ref(),
            None,
            gio::DBusCallFlags::NONE,
            1000,
            gio::Cancellable::NONE,
            move |reply| done(reply.ok()),
        );
    }

    fn show_focus(&self, on: bool) {
        if self.focus.is_active() != on {
            self.focus.set_active(on);
        }
        self.update_bell();
    }

    fn update_bell(&self) {
        let focus = self.focus.is_active();
        self.icon
            .set_icon_name(Some(if focus { FOCUS_ICON } else { BELL_ICON }));
        self.dot.set_visible(self.unread.get() > 0);
        self.button
            .set_tooltip_text(Some(&bell_tooltip(focus, self.unread.get())));
    }

    /// Fetch the list and rebuild the rows.
    fn refresh(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        self.call("GetHistory", None, move |reply| {
            let Some(this) = this.upgrade() else { return };
            let entries: Vec<Entry> = reply
                .and_then(|r| r.get::<(Vec<Entry>,)>())
                .map(|(e,)| e)
                .unwrap_or_default();
            while let Some(row) = this.list.first_child() {
                this.list.remove(&row);
            }
            this.empty.set_visible(entries.is_empty());
            this.clear.set_sensitive(!entries.is_empty());
            for entry in entries {
                this.list.append(&this.row(entry));
            }
        });
    }

    fn row(self: &Rc<Self>, (id, app, summary, body, icon, time, critical): Entry) -> gtk::Box {
        let image = if icon.starts_with('/') {
            gtk::Image::from_file(&icon)
        } else if icon.is_empty() {
            gtk::Image::from_icon_name(BELL_ICON)
        } else {
            gtk::Image::from_icon_name(&icon)
        };
        image.set_pixel_size(24);
        image.set_valign(gtk::Align::Start);

        let label = |text: &str, class: &str, lines: i32| {
            gtk::Label::builder()
                .label(text)
                .css_classes([class])
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .lines(lines)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(32)
                .build()
        };
        let meta = format!(
            "{}{}",
            if app.is_empty() {
                String::new()
            } else {
                format!("{app} · ")
            },
            clock(time)
        );
        let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text.set_hexpand(true);
        text.append(&label(&meta, "meta", 1));
        text.append(&label(&summary, "summary", 2));
        if !body.is_empty() {
            text.append(&label(&body, "body", 3));
        }

        let dismiss = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .css_classes(["dismiss"])
            .valign(gtk::Align::Start)
            .tooltip_text("Dismiss")
            .build();
        dismiss.update_property(&[gtk::accessible::Property::Label(&format!(
            "Dismiss: {summary}"
        ))]);
        let this = Rc::downgrade(self);
        dismiss.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.call("Dismiss", Some((id,).to_variant()), |_| {});
            }
        });

        let row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(10)
            .css_classes(["entry"])
            .build();
        if critical {
            row.add_css_class("critical");
        }
        row.append(&image);
        row.append(&text);
        row.append(&dismiss);
        row
    }
}

fn bell_tooltip(focus: bool, unread: u32) -> String {
    let count = match unread {
        0 => "no new notifications".to_string(),
        1 => "1 new notification".to_string(),
        n => format!("{n} new notifications"),
    };
    if focus {
        format!("Focus on: {count}")
    } else {
        let mut text = count;
        text[..1].make_ascii_uppercase();
        text
    }
}

/// "14:05" for today's time stamps, "30 Nov 14:05" for older ones.
fn clock(time: i64) -> String {
    let Ok(when) = glib::DateTime::from_unix_local(time) else {
        return String::new();
    };
    let today = glib::DateTime::now_local()
        .ok()
        .map(|now| (now.year(), now.day_of_year()));
    let format = if today == Some((when.year(), when.day_of_year())) {
        "%H:%M"
    } else {
        "%-e %b %H:%M"
    };
    when.format(format)
        .map(|text| text.to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tooltip_says_focus_in_words() {
        assert_eq!(bell_tooltip(false, 0), "No new notifications");
        assert_eq!(bell_tooltip(false, 2), "2 new notifications");
        assert_eq!(bell_tooltip(true, 1), "Focus on: 1 new notification");
    }
}
