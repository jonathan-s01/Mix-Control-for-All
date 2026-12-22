// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Whole-system snapshots over the sync protocol (spec/modular-av.md). The server keeps the
//! files beside its config; clients send snapshot_cmd and speak the snapshot_reply.

use sb_snapshot::{Scope, Store, capture, plan, recall, summarize};
use sb_sync::Message;
use serde_json::Value as Json;

use crate::Server;

impl Server {
    /// Where finished surface setups are saved: beside the config file.
    pub(crate) fn surfaces_dir(&self) -> Option<std::path::PathBuf> {
        self.snapshots_dir
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|d| d.parent().map(|p| p.join("surfaces")))
    }

    fn snapshot_store(&self) -> Option<Store> {
        self.snapshots_dir.lock().unwrap().as_ref().map(Store::new)
    }

    /// Carries out one snapshot command. Problems come back as a spoken reply, never a panic.
    pub(crate) async fn snapshot_cmd(&self, req: u64, action: &str, name: &str, scope: Option<Json>) -> Message {
        let reply = |ok: bool, text: String, names: Vec<String>| Message::SnapshotReply { req, ok, text, names };
        let Some(store) = self.snapshot_store() else {
            return reply(
                false,
                "Snapshots need the server to have a config file to keep them beside.".into(),
                vec![],
            );
        };
        let scope = match scope.map(serde_json::from_value::<Scope>).transpose() {
            Ok(s) => s.unwrap_or_default(),
            Err(e) => return reply(false, format!("The snapshot scope is not valid: {e}"), vec![]),
        };
        if action != "list" && name.trim().is_empty() {
            return reply(false, "Say which snapshot.".into(), vec![]);
        }
        match action {
            "list" => {
                let names = store.list();
                let text = match names.len() {
                    0 => "There are no snapshots.".to_string(),
                    1 => format!("One snapshot: {}.", names[0]),
                    n => format!("{n} snapshots: {}.", names.join(", ")),
                };
                reply(true, text, names)
            }
            "save" => {
                let snap = capture(&self.engine, name.trim(), sb_sync::now_ms(), &scope);
                let n = snap.values.len();
                match store.save(&snap) {
                    Ok(()) => reply(true, format!("Saved {} with {n} settings.", snap.name), vec![]),
                    Err(e) => reply(false, e.to_string(), vec![]),
                }
            }
            "plan" | "recall" => match store.load(name.trim()) {
                Err(e) => reply(false, e.to_string(), vec![]),
                Ok(snap) => {
                    let changes = plan(&self.engine, &snap, &scope);
                    if action == "plan" {
                        return reply(true, summarize(&changes), vec![]);
                    }
                    if let Some(why) = self.snapshot_locked() {
                        return reply(false, why, vec![]);
                    }
                    let report = recall(&self.engine, &changes).await;
                    reply(true, format!("Recalled {}. {}", snap.name, report.spoken()), vec![])
                }
            },
            "delete" => match store.delete(name.trim()) {
                Ok(()) => reply(true, format!("Deleted {}.", name.trim()), vec![]),
                Err(e) => reply(false, e.to_string(), vec![]),
            },
            other => reply(false, format!("Unknown snapshot action {other}."), vec![]),
        }
    }

    /// A recall changes many parameters, so it is refused while the performance lock is on.
    fn snapshot_locked(&self) -> Option<String> {
        let locked = self.editor.lock().unwrap().lock_state().0;
        locked.then(|| "Locked. Snapshots cannot be recalled until the controls are unlocked.".into())
    }
}
