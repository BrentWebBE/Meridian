//! The on-screen display for volume, microphone and brightness keys (plan
//! item 2). The compositor does the change and publishes the new level in
//! its state (`State::osd`); this shows it for a moment near the bottom of
//! the screen.
//!
//! The window is made once and only shown or hidden: no animation, so it
//! draws nothing while hidden and reduced motion needs no special case.
//! The level is written out as text too ("45%", "Muted"), not only as a bar.

use std::{cell::Cell, rc::Rc, time::Duration};

use gtk::{glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use meridian_common::ipc::{Osd, OsdKind};

const SHOWN_FOR: Duration = Duration::from_millis(1500);

pub struct OsdWindow {
    window: gtk::Window,
    icon: gtk::Image,
    level: gtk::LevelBar,
    text: gtk::Label,
    /// The last `seq` seen (`None`: no display yet), and whether any state
    /// arrived at all. A new `seq` after the first state means a key press.
    seen: Cell<Option<u32>>,
    connected: Cell<bool>,
    /// Bumped on every show; a hide timer only acts if it is still current.
    generation: Cell<u64>,
}

impl OsdWindow {
    pub fn new(app: &gtk::Application) -> Rc<Self> {
        let window = gtk::Window::builder()
            .application(app)
            .css_classes(["osd-window"])
            .build();
        window.init_layer_shell();
        window.set_namespace(Some("meridian-osd"));
        window.set_layer(Layer::Overlay);
        window.set_anchor(Edge::Bottom, true);
        window.set_margin(Edge::Bottom, 96);
        window.set_keyboard_mode(KeyboardMode::None);

        let icon = gtk::Image::builder().pixel_size(20).build();
        let level = gtk::LevelBar::builder()
            .min_value(0.0)
            .max_value(1.0)
            .width_request(180)
            .valign(gtk::Align::Center)
            .build();
        let text = gtk::Label::builder()
            .css_classes(["osd-text"])
            .width_chars(6)
            .xalign(1.0)
            .build();
        let pill = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .css_classes(["osd"])
            .build();
        pill.append(&icon);
        pill.append(&level);
        pill.append(&text);
        window.set_child(Some(&pill));

        Rc::new(Self {
            window,
            icon,
            level,
            text,
            seen: Cell::new(None),
            connected: Cell::new(false),
            generation: Cell::new(0),
        })
    }

    /// Called with every state from the compositor.
    pub fn update(self: &Rc<Self>, osd: Option<&Osd>) {
        let first = !self.connected.replace(true);
        let previous = self.seen.replace(osd.map(|osd| osd.seq));
        let Some(osd) = osd else { return };
        if !is_new_press(first, previous, osd.seq) {
            return;
        }
        let (icon, text) = describe(osd);
        self.icon.set_icon_name(Some(icon));
        self.level
            .set_value(if osd.muted { 0.0 } else { osd.level });
        self.text.set_label(&text);
        self.window.set_visible(true);

        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        let this = Rc::downgrade(self);
        glib::timeout_add_local_once(SHOWN_FOR, move || {
            if let Some(this) = this.upgrade()
                && this.generation.get() == generation
            {
                this.window.set_visible(false);
            }
        });
    }
}

/// Show only for a press made while we were connected: the first state
/// after (re)connecting just says where things are.
fn is_new_press(first_state: bool, previous: Option<u32>, seq: u32) -> bool {
    !first_state && previous != Some(seq)
}

/// Icon name and text for a level.
fn describe(osd: &Osd) -> (&'static str, String) {
    let percent = format!("{}%", (osd.level * 100.0).round() as u32);
    match osd.kind {
        OsdKind::Volume => (
            crate::tray::volume_icon(osd.level, osd.muted),
            if osd.muted { "Muted".into() } else { percent },
        ),
        OsdKind::Microphone if osd.muted => {
            ("microphone-sensitivity-muted-symbolic", "Mic off".into())
        }
        OsdKind::Microphone => ("audio-input-microphone-symbolic", "Mic on".into()),
        OsdKind::Brightness => ("display-brightness-symbolic", percent),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn osd(kind: OsdKind, level: f64, muted: bool) -> Osd {
        Osd {
            seq: 1,
            kind,
            level,
            muted,
        }
    }

    #[test]
    fn only_presses_made_while_connected_show() {
        assert!(!is_new_press(true, None, 7), "first state after connecting");
        assert!(is_new_press(false, None, 1), "first press of the session");
        assert!(is_new_press(false, Some(1), 2), "next press");
        assert!(
            !is_new_press(false, Some(2), 2),
            "a state change that is not a press"
        );
    }

    #[test]
    fn levels_are_written_out_not_only_drawn() {
        assert_eq!(describe(&osd(OsdKind::Volume, 0.45, false)).1, "45%");
        assert_eq!(
            describe(&osd(OsdKind::Volume, 0.45, true)),
            ("audio-volume-muted-symbolic", "Muted".to_string())
        );
        assert_eq!(describe(&osd(OsdKind::Brightness, 1.0, false)).1, "100%");
        assert_eq!(describe(&osd(OsdKind::Microphone, 1.0, true)).1, "Mic off");
    }
}
