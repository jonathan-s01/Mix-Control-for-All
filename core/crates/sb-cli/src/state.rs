// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The client's saved state: its own ID and pairing tokens for each server.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Serialize, Deserialize)]
struct Data {
    client_id: String,
    #[serde(default)]
    device_name: Option<String>,
    #[serde(default)]
    servers: BTreeMap<String, String>,
}

/// Saved client state.
#[derive(Debug)]
pub struct StateFile {
    path: Option<PathBuf>,
    data: Data,
}

fn new_id() -> String {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("system random source");
    format!("sb-cli-{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>())
}

impl StateFile {
    /// Not saved anywhere (tests).
    pub fn in_memory() -> Self {
        Self {
            path: None,
            data: Data {
                client_id: new_id(),
                ..Default::default()
            },
        }
    }

    /// The default location: $XDG_CONFIG_HOME/switchboard/sb-cli.json, or
    /// ~/.config/switchboard/sb-cli.json.
    pub fn default_path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("switchboard").join("sb-cli.json"))
    }

    /// Loads, or starts fresh if the file is missing or unreadable.
    pub fn open(path: &Path) -> Self {
        let data = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str::<Data>(&t).ok())
            .filter(|d| !d.client_id.is_empty())
            .unwrap_or_else(|| Data {
                client_id: new_id(),
                ..Default::default()
            });
        Self {
            path: Some(path.to_path_buf()),
            data,
        }
    }

    /// This client's ID.
    pub fn client_id(&self) -> &str {
        &self.data.client_id
    }

    /// Name shown on the server.
    pub fn device_name(&self) -> String {
        self.data.device_name.clone().unwrap_or_else(|| {
            let host = hostname::get()
                .ok()
                .and_then(|h| h.into_string().ok())
                .unwrap_or_else(|| "computer".into());
            format!("sb on {host}")
        })
    }

    /// Saved token for a server URL.
    pub fn token(&self, url: &str) -> Option<String> {
        self.data.servers.get(url).cloned()
    }

    /// Saves a token for a server URL.
    pub fn set_token(&mut self, url: &str, token: &str) -> std::io::Result<()> {
        self.data.servers.insert(url.into(), token.into());
        let Some(p) = &self.path else { return Ok(()) };
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        // Write a temporary file and rename it, so a crash never leaves half a file.
        let tmp = p.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_string_pretty(&self.data).map_err(std::io::Error::other)? + "\n",
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&tmp, p)
    }
}
