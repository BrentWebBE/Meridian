//! The notification list behind the bar's bell, and the Focus rule
//! (issue #61). Kept in memory only: nothing here is written to disk.

use std::collections::VecDeque;

use crate::server::{Notification, Urgency};

/// One remembered notification.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: u32,
    pub app_name: String,
    pub summary: String,
    pub body: String,
    pub icon: String,
    /// Seconds since 1970, when it arrived.
    pub time: i64,
    pub critical: bool,
}

/// The most recent notifications, newest first.
#[derive(Debug, Default)]
pub struct History {
    limit: usize,
    entries: VecDeque<Entry>,
}

impl History {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            entries: VecDeque::new(),
        }
    }

    /// Remember a notification. One that replaces an earlier id (a
    /// download's progress, say) takes that entry's place at the top.
    pub fn push(&mut self, notification: &Notification, time: i64) {
        self.entries.retain(|entry| entry.id != notification.id);
        if self.limit == 0 {
            return;
        }
        self.entries.push_front(Entry {
            id: notification.id,
            app_name: notification.app_name.clone(),
            summary: notification.summary.clone(),
            body: notification.body.clone(),
            icon: notification.icon.clone(),
            time,
            critical: notification.urgency == Urgency::Critical,
        });
        self.entries.truncate(self.limit);
    }

    pub fn dismiss(&mut self, id: u32) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        self.entries.len() != before
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        self.entries.truncate(limit);
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }
}

/// Focus hides pop-ups, except critical ones (a low battery, say): those
/// matter more than not being disturbed. Everything goes into the list.
pub fn pops_up(focus: bool, urgency: Urgency) -> bool {
    !focus || urgency == Urgency::Critical
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u32, summary: &str, urgency: Urgency) -> Notification {
        Notification {
            id,
            app_name: "App".into(),
            icon: String::new(),
            summary: summary.into(),
            body: String::new(),
            expire_timeout: -1,
            actions: Vec::new(),
            urgency,
        }
    }

    fn summaries(history: &History) -> Vec<&str> {
        history
            .entries()
            .map(|entry| entry.summary.as_str())
            .collect()
    }

    #[test]
    fn newest_first_and_limited() {
        let mut history = History::new(2);
        history.push(&note(1, "one", Urgency::Normal), 10);
        history.push(&note(2, "two", Urgency::Normal), 11);
        history.push(&note(3, "three", Urgency::Normal), 12);
        assert_eq!(summaries(&history), ["three", "two"]);
    }

    #[test]
    fn a_replacement_moves_to_the_top() {
        let mut history = History::new(10);
        history.push(&note(1, "download 10%", Urgency::Normal), 10);
        history.push(&note(2, "mail", Urgency::Normal), 11);
        history.push(&note(1, "download done", Urgency::Normal), 12);
        assert_eq!(summaries(&history), ["download done", "mail"]);
    }

    #[test]
    fn dismiss_clear_and_no_list() {
        let mut history = History::new(10);
        history.push(&note(1, "one", Urgency::Normal), 10);
        history.push(&note(2, "two", Urgency::Normal), 11);
        assert!(history.dismiss(1));
        assert!(!history.dismiss(1));
        assert_eq!(summaries(&history), ["two"]);
        history.clear();
        assert!(summaries(&history).is_empty());

        let mut none = History::new(0);
        none.push(&note(1, "one", Urgency::Normal), 10);
        assert!(summaries(&none).is_empty(), "history = 0 keeps nothing");
    }

    #[test]
    fn focus_lets_only_critical_ones_pop_up() {
        assert!(pops_up(false, Urgency::Normal));
        assert!(!pops_up(true, Urgency::Normal));
        assert!(!pops_up(true, Urgency::Low));
        assert!(pops_up(true, Urgency::Critical));
    }
}
