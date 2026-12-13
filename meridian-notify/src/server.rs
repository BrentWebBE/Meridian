//! The D-Bus side: the `org.freedesktop.Notifications` interface from the
//! Desktop Notifications Specification, implemented with zbus.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

use zbus::{Connection, OwnedVariant, message::Header};

const BUS_NAME: &str = "org.freedesktop.Notifications";
const OBJECT_PATH: &str = "/org/freedesktop/Notifications";

// Any app may send notifications, so everything it sends is bounded
// (issue #28). Lengths are in characters; longer text is cut with "…".
const MAX_APP_NAME: usize = 64;
const MAX_SUMMARY: usize = 256;
const MAX_BODY: usize = 2048;
/// Markup is stripped from at most this much of the body.
const MAX_BODY_INPUT: usize = 16 * 1024;
const MAX_ACTIONS: usize = 6;
const MAX_ACTION_TEXT: usize = 64;
/// Icon names and paths longer than this are ignored.
const MAX_ICON: usize = 4096;
/// How many recent notification ids we remember the sender of.
const MAX_OWNERS: usize = 1024;

/// One notification, as received from an application.
#[derive(Debug, Clone)]
pub struct Notification {
    pub id: u32,
    pub app_name: String,
    /// An icon name from the icon theme, or an absolute file path, or empty.
    pub icon: String,
    pub summary: String,
    pub body: String,
    /// Milliseconds; 0 = never expire, -1 = let the daemon decide.
    pub expire_timeout: i32,
    /// Buttons the application offers: (key, label). The key "default" is
    /// not a button; it is what clicking the notification itself means.
    pub actions: Vec<(String, String)>,
    pub urgency: Urgency,
}

/// How important the application says a notification is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urgency {
    Low,
    Normal,
    /// Stays until dismissed, whatever timeout was asked for.
    Critical,
}

/// What the D-Bus thread tells the GTK thread.
#[derive(Debug)]
pub enum Event {
    Show(Notification),
    Close(u32),
    /// The bar's bell was clicked: nothing is unread any more.
    MarkRead,
}

/// Why a notification went away; the numbers are fixed by the specification.
#[derive(Debug, Clone, Copy)]
pub enum CloseReason {
    Expired = 1,
    Dismissed = 2,
    ClosedByCall = 3,
}

struct Server {
    /// `AtomicU32`: a counter that is safe to change from any thread.
    next_id: AtomicU32,
    /// Which app sent each recent notification. Only that app may replace
    /// or close it (see `may_change`).
    owners: Mutex<Owners>,
    events: async_channel::Sender<Event>,
}

/// Who sent a notification: the unique bus name of the connection (such as
/// ":1.42", never reused within a session) and the app name it gave.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Owner {
    sender: String,
    app_name: String,
}

/// Recent notification ids and their senders, oldest dropped first.
#[derive(Default)]
struct Owners(BTreeMap<u32, Owner>);

impl Owners {
    fn get(&self, id: u32) -> Option<Owner> {
        self.0.get(&id).cloned()
    }

    fn insert(&mut self, id: u32, owner: Owner) {
        self.0.insert(id, owner);
        // Our ids only grow, so the smallest is the oldest.
        while self.0.len() > MAX_OWNERS {
            self.0.pop_first();
        }
    }
}

/// How an app relates to the sender of an existing notification.
#[derive(Debug, PartialEq, Eq)]
enum Claim {
    /// The same connection sent it: allowed.
    Same,
    /// Another connection with the same app name: allowed only if the
    /// original sender has left the bus. That is the case of scripts that
    /// run `notify-send -r ID` again (each run is a new connection).
    SameAppName,
    /// Unknown id or another app: refused.
    None,
}

fn claim(owner: Option<&Owner>, sender: &str, app_name: &str) -> Claim {
    match owner {
        Some(owner) if owner.sender == sender => Claim::Same,
        Some(owner) if owner.app_name == app_name => Claim::SameAppName,
        _ => Claim::None,
    }
}

/// May `sender` (calling itself `app_name`) replace or close notification `id`?
async fn may_change(owners: &Mutex<Owners>, connection: &Connection, id: u32, sender: &str, app_name: &str) -> bool {
    let owner = owners.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(id);
    match claim(owner.as_ref(), sender, app_name) {
        Claim::Same => true,
        Claim::None => false,
        Claim::SameAppName => {
            let Some(owner) = owner else { return false };
            let Ok(name) = zbus::names::BusName::try_from(owner.sender.as_str()) else {
                return true; // no valid sender recorded: nothing to protect
            };
            let still_there = match zbus::fdo::DBusProxy::new(connection).await {
                Ok(bus) => bus.name_has_owner(name).await.unwrap_or(true),
                Err(_) => true,
            };
            !still_there
        }
    }
}

/// Hand an event to the GTK thread without ever waiting. The channel is
/// bounded: if the GTK thread is stuck, new events are dropped instead of
/// piling up in memory.
fn send(events: &async_channel::Sender<Event>, event: Event) {
    if events.try_send(event).is_err() {
        eprintln!("meridian-notify: too many notifications at once, one was dropped");
    }
}

// This attribute generates the D-Bus plumbing. Each method becomes a D-Bus
// method with its name in CamelCase (`notify` is called as `Notify`).
#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    /// Which optional features we support: body text, action buttons,
    /// and icons given as a name or file.
    fn get_capabilities(&self) -> Vec<&'static str> {
        vec!["body", "actions", "icon-static"]
    }

    #[allow(clippy::too_many_arguments)] // the argument list is fixed by the specification
    async fn notify(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedVariant>,
        expire_timeout: i32,
    ) -> u32 {
        let sender = header.sender().map(|name| name.to_string()).unwrap_or_default();
        let app_name = truncate(&app_name, MAX_APP_NAME);
        // 0 means "new notification"; anything else updates an existing one,
        // but only one this app sent (see `may_change`). Another id gets a
        // new number, so an app can neither replace another app's
        // notification nor choose its own ids.
        let replace =
            replaces_id != 0 && may_change(&self.owners, connection, replaces_id, &sender, &app_name).await;
        let id = if replace { replaces_id } else { self.next_id.fetch_add(1, Ordering::Relaxed) };
        self.owners
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id, Owner { sender, app_name: app_name.clone() });

        // Applications may pass the icon as an argument or as a "hint".
        let hint_icon = ["image-path", "image_path"]
            .iter()
            .find_map(|key| hints.get(*key))
            .and_then(|value| value.downcast_ref::<&str>().ok())
            .map(str::to_string);
        let icon = if app_icon.is_empty() { hint_icon.unwrap_or_default() } else { app_icon };
        let icon = icon.strip_prefix("file://").map(str::to_string).unwrap_or(icon);
        let icon = if icon.len() > MAX_ICON { String::new() } else { icon };

        // The "urgency" hint is a byte: 0 low, 1 normal, 2 critical.
        let urgency = match hints.get("urgency").and_then(|value| value.downcast_ref::<u8>().ok()) {
            Some(0) => Urgency::Low,
            Some(2) => Urgency::Critical,
            _ => Urgency::Normal,
        };

        let notification = Notification {
            id,
            app_name,
            actions: pair_actions(&actions),
            urgency,
            icon,
            summary: truncate(&summary, MAX_SUMMARY),
            body: truncate(&strip_markup(&truncate(&body, MAX_BODY_INPUT)), MAX_BODY),
            expire_timeout,
        };
        send(&self.events, Event::Show(notification));
        id
    }

    /// An app closes one of its own notifications. Ids of other apps are
    /// ignored. (The method has no app name, so only the same connection,
    /// or anyone once the sender has left, may close it.)
    async fn close_notification(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        id: u32,
    ) {
        let sender = header.sender().map(|name| name.to_string()).unwrap_or_default();
        let owner = self.owners.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(id);
        let app_name = owner.map(|owner| owner.app_name).unwrap_or_default();
        if may_change(&self.owners, connection, id, &sender, &app_name).await {
            send(&self.events, Event::Close(id));
        }
    }

    /// Name, vendor, version, and the specification version we implement.
    fn get_server_information(&self) -> (&'static str, &'static str, &'static str, &'static str) {
        ("Meridian", "Meridian", env!("CARGO_PKG_VERSION"), "1.2")
    }
}

/// Our own small interface next to the standard one. The bar uses it to
/// show a dot on its bell while there are unseen notifications.
pub const STATUS_PATH: &str = "/org/meridian/Notifications";
pub const STATUS_INTERFACE: &str = "org.meridian.Notifications";

struct Status {
    events: async_channel::Sender<Event>,
}

#[zbus::interface(name = "org.meridian.Notifications")]
impl Status {
    fn mark_read(&self) {
        send(&self.events, Event::MarkRead);
    }
}

/// Tell listeners (the bar) how many notifications went unseen.
pub async fn emit_unread(connection: Connection, unread: u32) {
    let result = connection
        .emit_signal(None::<&str>, STATUS_PATH, STATUS_INTERFACE, "UnreadChanged", &(unread,))
        .await;
    if let Err(err) = result {
        eprintln!("meridian-notify: could not send UnreadChanged: {err}");
    }
}

/// Connect to the session bus and claim the notifications name.
/// Fails if another notification daemon already owns it.
pub fn start(events: async_channel::Sender<Event>) -> zbus::Result<Connection> {
    let status = Status { events: events.clone() };
    let server = Server {
        next_id: AtomicU32::new(1),
        owners: Mutex::new(Owners::default()),
        events,
    };
    // zbus is async: `build()` returns a future. `block_on` runs it to
    // completion right here, which is fine once at startup. Afterwards zbus
    // serves the connection from its own background thread.
    zbus::block_on(
        zbus::connection::Builder::session()
            .name(BUS_NAME)
            .serve_at(OBJECT_PATH, server)
            .serve_at(STATUS_PATH, status)
            .build(),
    )
}

/// Send the `NotificationClosed` signal.
pub async fn emit_closed(connection: Connection, id: u32, reason: CloseReason) {
    let result = connection
        .emit_signal(
            None::<&str>, // broadcast to everyone
            OBJECT_PATH,
            BUS_NAME,
            "NotificationClosed",
            &(id, reason as u32),
        )
        .await;
    if let Err(err) = result {
        eprintln!("meridian-notify: could not send NotificationClosed: {err}");
    }
}

/// Tell the application that the user chose one of its actions.
pub async fn emit_action(connection: Connection, id: u32, key: String) {
    let result = connection
        .emit_signal(None::<&str>, OBJECT_PATH, BUS_NAME, "ActionInvoked", &(id, key))
        .await;
    if let Err(err) = result {
        eprintln!("meridian-notify: could not send ActionInvoked: {err}");
    }
}

/// Actions arrive as a flat list: key, label, key, label, ...
/// A trailing key without a label is ignored, and so are actions beyond
/// the first few.
fn pair_actions(flat: &[String]) -> Vec<(String, String)> {
    flat.chunks_exact(2)
        .take(MAX_ACTIONS)
        .map(|pair| (truncate(&pair[0], MAX_ACTION_TEXT), truncate(&pair[1], MAX_ACTION_TEXT)))
        .collect()
}

/// At most `max` characters; text that was cut ends in "…".
fn truncate(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        None => text.to_string(),
        Some((end, _)) => {
            let mut cut = text[..end].to_string();
            cut.pop();
            cut.push('…');
            cut
        }
    }
}

/// Bodies may contain simple markup such as `<b>`. We show plain text, so
/// drop the tags and decode the few entities the specification allows.
fn strip_markup(body: &str) -> String {
    let mut text = String::with_capacity(body.len());
    let mut in_tag = false;
    for ch in body.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => text.push(ch),
            _ => {}
        }
    }
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::{Claim, MAX_ACTIONS, MAX_OWNERS, Owner, Owners, claim, pair_actions, strip_markup, truncate};

    #[test]
    fn actions_are_paired() {
        let flat: Vec<String> = ["default", "Open", "reply", "Reply", "dangling"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            pair_actions(&flat),
            vec![("default".to_string(), "Open".to_string()), ("reply".to_string(), "Reply".to_string())]
        );
        assert!(pair_actions(&[]).is_empty());
    }

    #[test]
    fn actions_are_capped() {
        let flat: Vec<String> = (0..100).map(|n| "x".repeat(n)).collect();
        let actions = pair_actions(&flat);
        assert_eq!(actions.len(), MAX_ACTIONS);
        assert!(actions.iter().all(|(key, label)| key.chars().count() <= 64 && label.chars().count() <= 64));
    }

    #[test]
    fn long_text_is_cut() {
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("exactly10!", 10), "exactly10!");
        assert_eq!(truncate("one more char", 12), "one more ch…");
        assert_eq!(truncate("ééééé", 3), "éé…", "cut at characters, not bytes");
        assert_eq!(truncate(&"x".repeat(1_000_000), 256).chars().count(), 256);
    }

    #[test]
    fn only_the_sender_owns_a_notification() {
        let owner = |sender: &str, app: &str| Owner { sender: sender.into(), app_name: app.into() };
        let mut owners = Owners::default();
        owners.insert(7, owner(":1.10", "mail"));
        assert_eq!(claim(owners.get(7).as_ref(), ":1.10", "mail"), Claim::Same);
        assert_eq!(claim(owners.get(7).as_ref(), ":1.11", "chat"), Claim::None, "another app");
        assert_eq!(claim(owners.get(7).as_ref(), ":1.12", "mail"), Claim::SameAppName, "notify-send -r");
        assert_eq!(claim(owners.get(8).as_ref(), ":1.10", "mail"), Claim::None, "an id never given out");
        for id in 100..100 + MAX_OWNERS as u32 {
            owners.insert(id, owner(":1.10", "mail"));
        }
        assert_eq!(owners.get(7), None, "the oldest ids are forgotten");
        assert_eq!(owners.0.len(), MAX_OWNERS);
    }

    #[test]
    fn markup_is_removed() {
        assert_eq!(strip_markup("Build <b>finished</b> in 3 s"), "Build finished in 3 s");
        assert_eq!(strip_markup("a &lt; b &amp;&amp; c"), "a < b && c");
        assert_eq!(strip_markup("plain"), "plain");
    }
}
