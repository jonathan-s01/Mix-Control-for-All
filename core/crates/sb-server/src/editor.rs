// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Panel editing, undo and redo on the server (spec 9.2 and 14.4), and the performance lock
//! (spec 12). The server is the single writer: every edit names the revision it was made
//! against, and a stale one is refused so the client refetches.

use std::path::PathBuf;

use sb_panel::{History, Op, Panel};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};

/// Where editing state is saved. None keeps everything in memory (tests, direct mode).
#[derive(Debug, Clone, Default)]
pub struct Files {
    /// The config file.
    pub config: Option<PathBuf>,
    /// Edit history, beside the config.
    pub history: Option<PathBuf>,
    /// Lock state, beside the config.
    pub lock: Option<PathBuf>,
}

impl Files {
    /// Files in a data folder beside config.json.
    pub fn beside(config: PathBuf) -> Self {
        let dir = config.parent().map(PathBuf::from).unwrap_or_default();
        Self {
            history: Some(dir.join("edit-history.json")),
            lock: Some(dir.join("lock.json")),
            config: Some(config),
        }
    }
}

/// The performance lock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lock {
    /// SHA-256 of the PIN.
    pub pin_sha256: String,
    /// What still works: parameter IDs, group IDs, or panel:ID as given.
    pub allow: Vec<String>,
    /// The allow list expanded to parameter and group IDs.
    pub expanded: Vec<String>,
}

fn pin_hash(pin: &str) -> String {
    Sha256::digest(pin.trim().as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Editing state.
#[derive(Debug, Default)]
pub struct Editor {
    /// Config revision.
    pub rev: u64,
    /// Undo and redo.
    pub history: History,
    /// Performance lock, if on.
    pub lock: Option<Lock>,
    /// Files.
    pub files: Files,
}

/// The panels in a config document.
pub fn panels_of(config: &Json) -> Result<Vec<Panel>, String> {
    match config.get("panels") {
        None | Some(Json::Null) => Ok(Vec::new()),
        Some(p) => serde_json::from_value(p.clone()).map_err(|e| format!("The saved panels could not be read. {e}")),
    }
}

impl Editor {
    /// Loads history and lock from files, if present.
    pub fn open(files: Files) -> Self {
        let read = |p: &Option<PathBuf>| p.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let history = read(&files.history)
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let lock = read(&files.lock).and_then(|t| serde_json::from_str(&t).ok());
        Self {
            rev: 0,
            history,
            lock,
            files,
        }
    }

    fn save_history(&self) {
        if let Some(p) = &self.files.history
            && let Ok(t) = serde_json::to_string(&self.history.trimmed())
        {
            let _ = std::fs::write(p, t);
        }
    }

    fn save_lock(&self) {
        if let Some(p) = &self.files.lock {
            match &self.lock {
                Some(l) => {
                    let _ = std::fs::write(p, serde_json::to_string(l).unwrap_or_default());
                }
                None => {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }

    fn commit(&mut self, config: &mut Json, panels: Vec<Panel>) -> Result<(), String> {
        let mut next = config.clone();
        if let Some(obj) = next.as_object_mut() {
            obj.insert(
                "panels".into(),
                serde_json::to_value(&panels).map_err(|e| e.to_string())?,
            );
            obj.entry("version").or_insert(Json::from(sb_config::CONFIG_VERSION));
            obj.entry("devices").or_insert(Json::Array(vec![]));
        }
        sb_config::validate(&next)?;
        if let Some(path) = &self.files.config {
            let cfg: sb_config::Config = serde_json::from_value(next.clone()).map_err(|e| e.to_string())?;
            sb_config::save(path, &cfg).map_err(|e| e.to_string())?;
        }
        *config = next;
        self.rev += 1;
        self.save_history();
        Ok(())
    }

    /// Applies a batch of edits made against `base_rev`. Returns the new revision, the ops as
    /// applied, and what to say.
    pub fn apply(
        &mut self,
        config: &mut Json,
        ops: Vec<Json>,
        base_rev: u64,
    ) -> Result<(u64, Vec<Json>, String), (&'static str, String)> {
        if base_rev != self.rev {
            return Err((
                "stale_rev",
                "The panels were changed on another device. Fetch them again and retry.".into(),
            ));
        }
        let ops: Vec<Op> = ops
            .into_iter()
            .map(serde_json::from_value)
            .collect::<Result<_, _>>()
            .map_err(|e| ("bad_request", format!("That edit is not understood. {e}")))?;
        let mut panels = panels_of(config).map_err(|e| ("bad_config", e))?;
        let before = self.history.clone();
        let change = self.history.edit(&mut panels, ops).map_err(|e| ("bad_request", e))?;
        if let Err(e) = self.commit(config, panels) {
            self.history = before;
            return Err(("bad_request", e));
        }
        Ok((self.rev, to_json(&change.ops), change.spoken))
    }

    /// Undoes or redoes the last batch.
    pub fn undo_redo(
        &mut self,
        config: &mut Json,
        redo: bool,
    ) -> Result<(u64, Vec<Json>, String), (&'static str, String)> {
        let mut panels = panels_of(config).map_err(|e| ("bad_config", e))?;
        let before = self.history.clone();
        let change = if redo {
            self.history.redo(&mut panels)
        } else {
            self.history.undo(&mut panels)
        }
        .map_err(|e| ("nothing_to_do", e))?;
        if let Err(e) = self.commit(config, panels) {
            self.history = before;
            return Err(("bad_request", e));
        }
        Ok((self.rev, to_json(&change.ops), change.spoken))
    }

    /// Turns the lock on. `allow` entries of the form panel:ID expand to that panel's targets.
    pub fn lock(&mut self, config: &Json, pin: &str, allow: Vec<String>) -> Result<String, String> {
        if pin.trim().chars().count() < 4 {
            return Err("Choose a PIN of at least 4 characters.".into());
        }
        let panels = panels_of(config)?;
        let mut expanded = Vec::new();
        for a in &allow {
            match a.strip_prefix("panel:") {
                Some(id) => {
                    let p = panels
                        .iter()
                        .find(|p| p.id == id)
                        .ok_or_else(|| format!("There is no panel called {id}."))?;
                    expanded.extend(p.targets());
                }
                None => expanded.push(a.clone()),
            }
        }
        self.lock = Some(Lock {
            pin_sha256: pin_hash(pin),
            allow,
            expanded,
        });
        self.save_lock();
        Ok(if self.lock.as_ref().is_some_and(|l| l.expanded.is_empty()) {
            "Locked. Nothing can be changed until it is unlocked.".into()
        } else {
            "Locked. Only the allowed controls work until it is unlocked.".into()
        })
    }

    /// Turns the lock off. An admin may skip the PIN.
    pub fn unlock(&mut self, pin: &str, admin: bool) -> Result<String, String> {
        let Some(l) = &self.lock else {
            return Ok("It is not locked.".into());
        };
        if !admin && l.pin_sha256 != pin_hash(pin) {
            return Err("That PIN is not right.".into());
        }
        self.lock = None;
        self.save_lock();
        Ok("Unlocked.".into())
    }

    /// True if the lock lets this parameter change. `lockable` parameters never do while locked.
    pub fn allows(&self, param: &str, lockable: bool) -> bool {
        let Some(l) = &self.lock else { return true };
        if lockable {
            return false;
        }
        l.expanded
            .iter()
            .any(|a| param == a || param.starts_with(&format!("{a}/")))
    }

    /// The lock state message fields.
    pub fn lock_state(&self) -> (bool, Vec<String>) {
        match &self.lock {
            Some(l) => (true, l.allow.clone()),
            None => (false, Vec::new()),
        }
    }
}

fn to_json(ops: &[Op]) -> Vec<Json> {
    ops.iter().filter_map(|o| serde_json::to_value(o).ok()).collect()
}
