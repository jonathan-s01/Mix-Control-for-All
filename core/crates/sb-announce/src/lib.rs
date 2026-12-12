// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Announcement engine (spec section 13).
//!
//! Pure logic with no clock of its own: every call takes the current time in milliseconds,
//! so tests drive it with a virtual clock. The consumer (a screen reader bridge, built-in
//! speech, or a network client) asks `poll` what to say and calls `finished` when done.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Milliseconds on whatever clock the caller uses.
pub type Millis = u64;

/// Priority. Higher interrupts lower (spec 13.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    /// Background information.
    Low,
    /// Normal.
    Normal,
    /// Important.
    High,
    /// Safety and connection problems.
    Critical,
}

/// What an announcement is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// Dangerous actions and confirmations.
    Safety,
    /// Device connection changes.
    Connection,
    /// Result of something the user did.
    Action,
    /// Preview on touch.
    Preview,
    /// A value change.
    Value,
    /// A meter reading or clip alert.
    Meter,
    /// Layer or bank change.
    Layer,
    /// Anything else.
    Info,
}

/// Who should hear it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// Every client.
    All,
    /// One client, by client ID.
    Client(String),
    /// Every device belonging to a user.
    User(String),
    /// The server's own audio output.
    ServerAudio,
}

/// An announcement record (spec 13.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Announcement {
    /// What to say.
    pub text: String,
    /// Priority.
    pub priority: Priority,
    /// Category.
    pub category: Category,
    /// Who should hear it.
    pub target: Target,
    /// Interrupt whatever is being spoken, even at equal priority.
    pub interrupt: bool,
    /// Queued items with the same key are replaced by the newest.
    pub coalesce_key: Option<String>,
    /// Drop it if it cannot be spoken within this many milliseconds.
    pub ttl_ms: Option<Millis>,
}

impl Announcement {
    /// A normal-priority announcement to everyone.
    pub fn new(text: impl Into<String>, priority: Priority, category: Category) -> Self {
        Self {
            text: text.into(),
            priority,
            category,
            target: Target::All,
            interrupt: false,
            coalesce_key: None,
            ttl_ms: None,
        }
    }

    /// Sets the coalesce key.
    pub fn coalesce(mut self, key: impl Into<String>) -> Self {
        self.coalesce_key = Some(key.into());
        self
    }

    /// Sets the time to live.
    pub fn ttl(mut self, ms: Millis) -> Self {
        self.ttl_ms = Some(ms);
        self
    }
}

/// How much to say (spec 13.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verbosity {
    /// Values only.
    Low,
    /// Name and value.
    #[default]
    Medium,
    /// Name, value and hints.
    High,
}

/// Builds value text for a verbosity level.
pub fn compose(verbosity: Verbosity, name: &str, value: &str, hint: Option<&str>) -> String {
    match (verbosity, hint) {
        (Verbosity::Low, _) => value.to_string(),
        (Verbosity::Medium, _) | (Verbosity::High, None) => format!("{name}, {value}"),
        (Verbosity::High, Some(h)) => format!("{name}, {value}. {h}"),
    }
}

/// User-adjustable timings (spec 13.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// While a value keeps changing, speak it at most this often.
    pub moving_interval_ms: Millis,
    /// Speak the final value this long after changes stop.
    pub settle_ms: Millis,
    /// At most one clip alert per channel this often.
    pub clip_interval_ms: Millis,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            moving_interval_ms: 300,
            settle_ms: 250,
            clip_interval_ms: 5000,
        }
    }
}

/// What the output should do now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Utterance {
    /// The announcement.
    pub announcement: Announcement,
    /// Stop current speech first.
    pub interrupt: bool,
}

struct Queued {
    ann: Announcement,
    at: Millis,
    seq: u64,
}

struct Moving {
    latest: Announcement,
    last_change: Millis,
    last_spoken_at: Option<Millis>,
    last_spoken_text: Option<String>,
}

/// The announcement engine for one output.
#[derive(Default)]
pub struct Engine {
    settings: Settings,
    queue: Vec<Queued>,
    speaking: Option<Announcement>,
    moving: HashMap<String, Moving>,
    clips: HashMap<String, Millis>,
    seq: u64,
}

impl Engine {
    /// An engine with the given settings.
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            ..Default::default()
        }
    }

    /// Changes settings.
    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings;
    }

    /// Adds an announcement. Same coalesce key replaces the queued one (newest wins).
    pub fn push(&mut self, ann: Announcement, now: Millis) {
        if let Some(key) = &ann.coalesce_key {
            self.queue.retain(|q| q.ann.coalesce_key.as_ref() != Some(key));
        }
        self.seq += 1;
        self.queue.push(Queued {
            ann,
            at: now,
            seq: self.seq,
        });
    }

    /// A continuous value change, such as a fader drag. `key` identifies the control.
    /// Speaks at most every `moving_interval_ms` while moving; `tick` speaks the final value.
    pub fn value_changed(&mut self, key: &str, ann: Announcement, now: Millis) {
        let interval = self.settings.moving_interval_ms;
        let m = self.moving.entry(key.to_string()).or_insert_with(|| Moving {
            latest: ann.clone(),
            last_change: now,
            last_spoken_at: None,
            last_spoken_text: None,
        });
        m.latest = ann;
        m.last_change = now;
        let due = m.last_spoken_at.is_none_or(|t| now.saturating_sub(t) >= interval);
        if due {
            m.last_spoken_at = Some(now);
            m.last_spoken_text = Some(m.latest.text.clone());
            let a = m.latest.clone().coalesce(format!("moving:{key}"));
            self.push(a, now);
        }
    }

    /// A clip alert. Rate-limited per key (spec 13.2). Returns true if it was queued.
    pub fn clip(&mut self, key: &str, ann: Announcement, now: Millis) -> bool {
        if let Some(&last) = self.clips.get(key)
            && now.saturating_sub(last) < self.settings.clip_interval_ms
        {
            return false;
        }
        self.clips.insert(key.to_string(), now);
        self.push(ann, now);
        true
    }

    /// Advances time: speaks moving values that are due and final values that settled.
    pub fn tick(&mut self, now: Millis) {
        let interval = self.settings.moving_interval_ms;
        let settle = self.settings.settle_ms;
        let mut to_push = Vec::new();
        self.moving.retain(|key, m| {
            let changed_since_spoken = m.last_spoken_text.as_deref() != Some(m.latest.text.as_str());
            if now.saturating_sub(m.last_change) >= settle {
                if changed_since_spoken {
                    to_push.push(m.latest.clone().coalesce(format!("moving:{key}")));
                }
                return false;
            }
            if changed_since_spoken && m.last_spoken_at.is_none_or(|t| now.saturating_sub(t) >= interval) {
                m.last_spoken_at = Some(now);
                m.last_spoken_text = Some(m.latest.text.clone());
                to_push.push(m.latest.clone().coalesce(format!("moving:{key}")));
            }
            true
        });
        for a in to_push {
            self.push(a, now);
        }
    }

    /// What to say now, if anything. While something is being spoken, only an
    /// announcement that may interrupt it is returned.
    pub fn poll(&mut self, now: Millis) -> Option<Utterance> {
        self.tick(now);
        self.queue
            .retain(|q| q.ann.ttl_ms.is_none_or(|ttl| now.saturating_sub(q.at) <= ttl));
        // Highest priority first, then oldest.
        let best = self
            .queue
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.ann.priority.cmp(&b.ann.priority).then(b.seq.cmp(&a.seq)))
            .map(|(i, _)| i)?;
        let interrupt = match &self.speaking {
            None => false,
            Some(cur) => {
                let q = &self.queue[best].ann;
                if q.priority > cur.priority || q.interrupt {
                    true
                } else {
                    return None;
                }
            }
        };
        let q = self.queue.remove(best);
        self.speaking = Some(q.ann.clone());
        Some(Utterance {
            announcement: q.ann,
            interrupt,
        })
    }

    /// The output finished speaking.
    pub fn finished(&mut self) {
        self.speaking = None;
    }

    /// Number of queued announcements.
    pub fn queued(&self) -> usize {
        self.queue.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(text: &str, p: Priority) -> Announcement {
        Announcement::new(text, p, Category::Info)
    }

    fn say(e: &mut Engine, now: Millis) -> Option<String> {
        let u = e.poll(now)?;
        e.finished();
        Some(u.announcement.text)
    }

    #[test]
    fn higher_priority_interrupts_lower() {
        let mut e = Engine::default();
        e.push(a("channel list", Priority::Low), 0);
        assert!(!e.poll(0).unwrap().interrupt);
        e.push(a("other info", Priority::Low), 10);
        assert_eq!(e.poll(10), None, "equal priority waits");
        e.push(a("Lost contact", Priority::Critical), 20);
        let u = e.poll(20).unwrap();
        assert!(u.interrupt);
        assert_eq!(u.announcement.text, "Lost contact");
        e.finished();
        assert_eq!(say(&mut e, 30).as_deref(), Some("other info"));
    }

    #[test]
    fn equal_priority_queues_in_order_and_priority_jumps_queue() {
        let mut e = Engine::default();
        e.push(a("one", Priority::Normal), 0);
        e.push(a("two", Priority::Normal), 1);
        e.push(a("urgent", Priority::High), 2);
        assert_eq!(say(&mut e, 3).as_deref(), Some("urgent"));
        assert_eq!(say(&mut e, 3).as_deref(), Some("one"));
        assert_eq!(say(&mut e, 3).as_deref(), Some("two"));
        assert_eq!(say(&mut e, 3), None);
    }

    #[test]
    fn interrupt_flag_cuts_in_at_equal_priority() {
        let mut e = Engine::default();
        e.push(a("long text", Priority::Normal), 0);
        e.poll(0).unwrap();
        let mut b = a("now", Priority::Normal);
        b.interrupt = true;
        e.push(b, 5);
        assert!(e.poll(5).unwrap().interrupt);
    }

    #[test]
    fn same_coalesce_key_keeps_newest() {
        let mut e = Engine::default();
        e.push(a("busy", Priority::High), 0);
        e.poll(0).unwrap();
        e.push(a("fader minus 10", Priority::Normal).coalesce("ch1"), 1);
        e.push(a("other", Priority::Normal), 2);
        e.push(a("fader minus 8", Priority::Normal).coalesce("ch1"), 3);
        assert_eq!(e.queued(), 2);
        e.finished();
        assert_eq!(say(&mut e, 4).as_deref(), Some("other"));
        assert_eq!(say(&mut e, 4).as_deref(), Some("fader minus 8"));
    }

    #[test]
    fn stale_announcements_are_dropped() {
        let mut e = Engine::default();
        e.push(a("busy", Priority::High), 0);
        e.poll(0).unwrap();
        e.push(a("old news", Priority::Normal).ttl(500), 0);
        e.push(a("keeps", Priority::Normal), 0);
        e.finished();
        assert_eq!(say(&mut e, 600).as_deref(), Some("keeps"));
        assert_eq!(e.queued(), 0);
    }

    /// Drives a fader moving every 50 ms for one second, then stopping.
    #[test]
    fn moving_values_are_throttled_and_final_value_spoken() {
        let mut e = Engine::default();
        let mut spoken = Vec::new();
        let mut t = 0;
        for step in 0..=20 {
            let text = format!("minus {}", 40 - step);
            e.value_changed("ch1", a(&text, Priority::Normal), t);
            if let Some(s) = say(&mut e, t) {
                spoken.push((t, s));
            }
            t += 50;
        }
        // Movement stopped at t = 1000. Keep ticking.
        while t <= 1600 {
            if let Some(s) = say(&mut e, t) {
                spoken.push((t, s));
            }
            t += 10;
        }
        // While moving: at most one every 300 ms.
        for w in spoken.windows(2) {
            assert!(w[1].0 - w[0].0 >= 250, "too close: {spoken:?}");
        }
        let (last_t, last) = spoken.last().unwrap();
        assert_eq!(last, "minus 20", "final value spoken: {spoken:?}");
        // The final value is spoken no later than 250 ms after movement stops (sooner if
        // the 300 ms cadence reaches it first), and never twice.
        assert!(
            *last_t > 1000 && *last_t <= 1000 + 260,
            "final value timing: {spoken:?}"
        );
        assert_eq!(spoken.iter().filter(|(_, s)| s == "minus 20").count(), 1);
        assert!(spoken.len() <= 6, "{spoken:?}");
        // Changes between cadence points: the latest is spoken at the next cadence point.
        let mut e = Engine::default();
        e.value_changed("ch2", a("minus 1", Priority::Normal), 0);
        assert_eq!(say(&mut e, 0).as_deref(), Some("minus 1"));
        e.value_changed("ch2", a("minus 2", Priority::Normal), 100);
        e.value_changed("ch2", a("minus 3", Priority::Normal), 120);
        assert_eq!(say(&mut e, 200), None);
        assert_eq!(say(&mut e, 300).as_deref(), Some("minus 3"));
        assert_eq!(say(&mut e, 600), None);
        assert_eq!(spoken[0], (0, "minus 40".to_string()));
    }

    #[test]
    fn final_value_not_repeated_if_already_spoken() {
        let mut e = Engine::default();
        e.value_changed("ch1", a("minus 6", Priority::Normal), 0);
        assert_eq!(say(&mut e, 0).as_deref(), Some("minus 6"));
        assert_eq!(say(&mut e, 1000), None);
    }

    #[test]
    fn clip_alerts_are_rate_limited_per_channel() {
        let mut e = Engine::default();
        assert!(e.clip("ch1", a("Vocal 1 clip", Priority::High), 0));
        assert!(!e.clip("ch1", a("Vocal 1 clip", Priority::High), 4000));
        assert!(e.clip("ch2", a("Guitar clip", Priority::High), 4000));
        assert!(e.clip("ch1", a("Vocal 1 clip", Priority::High), 5000));
    }

    #[test]
    fn verbosity() {
        assert_eq!(
            compose(Verbosity::Low, "Vocal 1 fader", "minus 6 dB", None),
            "minus 6 dB"
        );
        assert_eq!(
            compose(Verbosity::Medium, "Vocal 1 fader", "minus 6 dB", Some("h")),
            "Vocal 1 fader, minus 6 dB"
        );
        assert_eq!(
            compose(Verbosity::High, "Vocal 1 fader", "minus 6 dB", Some("Swipe to adjust")),
            "Vocal 1 fader, minus 6 dB. Swipe to adjust"
        );
    }
}
