// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Snapshots and the surface setup wizard for the apps, in server mode. Both are request and
//! reply over the sync protocol: the app asks, the server answers with the same request number.
//! The event loop hands each answer to the call waiting for it, so the screens only await.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use sb_sync::Message;
use tokio::sync::oneshot;

use crate::{SwitchboardClient, on_runtime};

/// How long to wait for the server before giving up with a spoken message.
pub(crate) const REPLY_TIMEOUT: Duration = Duration::from_secs(10);

/// An answer the event loop routes to the waiting call.
#[derive(Debug)]
pub(crate) enum Routed {
    Snapshot { ok: bool, text: String, names: Vec<String> },
    Wizard(Message),
}

/// What came of waiting for an answer.
pub(crate) enum Answer {
    Got(Routed),
    TimedOut,
    Lost,
}

const SLOW: &str = "The server did not answer in time. Check the connection and try again.";

/// Calls waiting for an answer, by request number.
#[derive(Clone, Default)]
pub(crate) struct Replies {
    waiting: Arc<Mutex<HashMap<u64, oneshot::Sender<Routed>>>>,
    next: Arc<AtomicU64>,
}

impl Replies {
    fn begin(&self) -> (u64, oneshot::Receiver<Routed>) {
        let req = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = oneshot::channel();
        self.waiting.lock().unwrap().insert(req, tx);
        (req, rx)
    }

    /// Waits for the answer to `req`, giving up after `timeout`. Runs on the core's runtime, so
    /// any executor can await it. A timeout forgets the request.
    pub(crate) async fn wait(&self, req: u64, rx: oneshot::Receiver<Routed>, timeout: Duration) -> Answer {
        let replies = self.clone();
        let got = on_runtime(async move {
            let r = tokio::time::timeout(timeout, rx).await;
            if r.is_err() {
                replies.forget(req);
            }
            r
        })
        .await;
        match got {
            Ok(Ok(Ok(routed))) => Answer::Got(routed),
            Ok(Err(_)) => Answer::TimedOut,
            _ => Answer::Lost,
        }
    }

    fn forget(&self, req: u64) {
        self.waiting.lock().unwrap().remove(&req);
    }

    /// Gives an answer to whoever waits for it. Answers nobody waits for are dropped.
    pub(crate) fn deliver(&self, req: u64, routed: Routed) {
        if let Some(tx) = self.waiting.lock().unwrap().remove(&req) {
            let _ = tx.send(routed);
        }
    }
}

/// The server's answer to a snapshot command.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SnapshotReply {
    /// False if it failed.
    pub ok: bool,
    /// A sentence to show and speak.
    pub text: String,
    /// Snapshot names, for a list.
    pub names: Vec<String>,
}

/// One step of the surface setup: a question, or the finished mapping.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct WizardStep {
    /// False if the last answer was not accepted. `message` says why.
    pub ok: bool,
    /// A spoken problem, or a note about the result when done.
    pub message: String,
    /// The question to ask. Empty when done or stopped.
    pub question: String,
    /// The choices, when the question has a fixed set. Empty for typed answers.
    pub options: Vec<String>,
    /// The setup finished.
    pub done: bool,
    /// The finished mapping as text, when done.
    pub mapping: String,
}

impl WizardStep {
    fn failed(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            message: message.into(),
            question: String::new(),
            options: vec![],
            done: false,
            mapping: String::new(),
        }
    }
}

/// The scope JSON for the typed path prefixes and the names switch, or none for everything.
fn scope_json(prefixes: &[String], names: bool) -> Option<serde_json::Value> {
    let prefixes: Vec<&str> = prefixes.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect();
    if prefixes.is_empty() && !names {
        return None;
    }
    let mut o = serde_json::Map::new();
    if !prefixes.is_empty() {
        o.insert("prefixes".into(), prefixes.into());
    }
    if names {
        o.insert("names".into(), true.into());
    }
    Some(o.into())
}

#[uniffi::export]
impl SwitchboardClient {
    /// Runs a snapshot command on the server: list, save, plan, recall or delete. `prefixes` and
    /// `names` limit save, plan and recall. Never throws: a problem comes back with ok false and
    /// a sentence to speak.
    pub async fn snapshot_command(
        &self,
        action: String,
        name: String,
        prefixes: Vec<String>,
        names: bool,
    ) -> SnapshotReply {
        let fail = |text: &str| SnapshotReply {
            ok: false,
            text: text.into(),
            names: vec![],
        };
        let (req, rx) = self.replies.begin();
        let msg = Message::SnapshotCmd {
            req,
            action,
            name,
            scope: scope_json(&prefixes, names),
        };
        if self.inner.send(msg).is_err() {
            self.replies.forget(req);
            return fail("The connection to the server is closed.");
        }
        let got = self.replies.wait(req, rx, REPLY_TIMEOUT).await;
        match got {
            Answer::Got(Routed::Snapshot { ok, text, names }) => SnapshotReply { ok, text, names },
            Answer::TimedOut => fail(SLOW),
            _ => fail("Something went wrong with the snapshot request."),
        }
    }

    /// Runs one step of the guided surface setup: start, answer, back or cancel. `text` is the
    /// answer, or the number of the chosen option. Never throws.
    pub async fn wizard_command(&self, action: String, text: String) -> WizardStep {
        let (req, rx) = self.replies.begin();
        if self.inner.send(Message::WizardCmd { req, action, text }).is_err() {
            self.replies.forget(req);
            return WizardStep::failed("The connection to the server is closed.");
        }
        let got = self.replies.wait(req, rx, REPLY_TIMEOUT).await;
        match got {
            Answer::Got(Routed::Wizard(Message::WizardReply {
                ok,
                message,
                question,
                options,
                done,
                mapping,
                ..
            })) => WizardStep {
                ok,
                message,
                question,
                options,
                done,
                mapping,
            },
            Answer::TimedOut => WizardStep::failed(SLOW),
            _ => WizardStep::failed("Something went wrong with the setup request."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope() {
        assert_eq!(scope_json(&[], false), None);
        assert_eq!(scope_json(&[" ".into()], false), None);
        assert_eq!(
            scope_json(&["bus/".into(), " ch/01 ".into()], true)
                .unwrap()
                .to_string(),
            r#"{"names":true,"prefixes":["bus/","ch/01"]}"#
        );
    }

    #[test]
    fn a_silent_server_times_out_and_is_forgotten() {
        let r = Replies::default();
        let (req, rx) = r.begin();
        let a = crate::RUNTIME.block_on(r.wait(req, rx, Duration::from_millis(20)));
        assert!(matches!(a, Answer::TimedOut));
        // A late answer finds nobody waiting and is dropped.
        r.deliver(
            req,
            Routed::Snapshot {
                ok: true,
                text: "late".into(),
                names: vec![],
            },
        );
        assert!(r.waiting.lock().unwrap().is_empty());
    }

    #[test]
    fn an_answer_in_time_is_returned() {
        let r = Replies::default();
        let (req, rx) = r.begin();
        r.deliver(
            req,
            Routed::Snapshot {
                ok: true,
                text: "hi".into(),
                names: vec![],
            },
        );
        let a = crate::RUNTIME.block_on(r.wait(req, rx, Duration::from_secs(5)));
        assert!(matches!(a, Answer::Got(Routed::Snapshot { text, .. }) if text == "hi"));
    }

    #[test]
    fn delivery_goes_to_the_waiting_call() {
        let r = Replies::default();
        let (a, mut rx_a) = r.begin();
        let (b, mut rx_b) = r.begin();
        assert_ne!(a, b);
        r.deliver(
            b,
            Routed::Snapshot {
                ok: true,
                text: "b".into(),
                names: vec![],
            },
        );
        r.deliver(
            99,
            Routed::Snapshot {
                ok: true,
                text: "nobody".into(),
                names: vec![],
            },
        );
        assert!(rx_a.try_recv().is_err());
        assert!(matches!(rx_b.try_recv(), Ok(Routed::Snapshot { text, .. }) if text == "b"));
        r.forget(a);
        assert!(rx_a.try_recv().is_err());
    }
}
