// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Snapshots as JSON files in a folder, one file each.

use std::path::{Path, PathBuf};

use crate::Snapshot;

/// A store failure, in words.
#[derive(Debug, PartialEq, Eq)]
pub enum StoreError {
    /// No such snapshot.
    Missing(String),
    /// The folder or file could not be used.
    Io(String),
}

impl std::error::Error for StoreError {}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(n) => write!(f, "There is no snapshot called {n}."),
            Self::Io(e) => write!(f, "Snapshots could not be read or written: {e}"),
        }
    }
}

/// A folder of snapshots.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

/// The file name for a snapshot name: lower case letters and digits, with dashes.
fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "snapshot".into() } else { s }
}

impl Store {
    /// A store in `dir`, created when first saved to.
    pub fn new(dir: impl AsRef<Path>) -> Self {
        Self {
            dir: dir.as_ref().to_path_buf(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{}.json", slug(name)))
    }

    /// Saves, replacing a snapshot of the same name. Written to a temporary file first so a
    /// crash cannot leave half a snapshot.
    pub fn save(&self, s: &Snapshot) -> Result<(), StoreError> {
        let io = |e: std::io::Error| StoreError::Io(e.to_string());
        std::fs::create_dir_all(&self.dir).map_err(io)?;
        let text = serde_json::to_string_pretty(s).map_err(|e| StoreError::Io(e.to_string()))?;
        let path = self.path(&s.name);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(io)?;
        std::fs::rename(&tmp, &path).map_err(io)
    }

    /// Loads by name.
    pub fn load(&self, name: &str) -> Result<Snapshot, StoreError> {
        let text = std::fs::read_to_string(self.path(name)).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => StoreError::Missing(name.into()),
            _ => StoreError::Io(e.to_string()),
        })?;
        serde_json::from_str(&text).map_err(|e| StoreError::Io(format!("{name}: {e}")))
    }

    /// The names of all snapshots, in alphabetical order.
    pub fn list(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                (p.extension()? == "json").then(|| std::fs::read_to_string(&p).ok())?
            })
            .filter_map(|t| serde_json::from_str::<Snapshot>(&t).ok().map(|s| s.name))
            .collect();
        v.sort();
        v
    }

    /// Deletes by name. Missing is fine.
    pub fn delete(&self, name: &str) -> Result<(), StoreError> {
        match std::fs::remove_file(self.path(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(StoreError::Io(e.to_string())),
            _ => Ok(()),
        }
    }
}
