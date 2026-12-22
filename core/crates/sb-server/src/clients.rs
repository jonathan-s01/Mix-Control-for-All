// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Paired clients and their tokens (spec 14.2). Tokens are stored only as SHA-256 hashes.

use std::path::{Path, PathBuf};

use sb_sync::Role;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// One paired client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedClient {
    /// The client's own ID.
    pub client_id: String,
    /// Name the admin sees and can change.
    pub name: String,
    /// Role.
    pub role: Role,
    /// SHA-256 of the token, hex.
    pub token_sha256: String,
    /// When it was paired, milliseconds since the Unix epoch.
    pub paired_at: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    server_id: String,
    clients: Vec<PairedClient>,
}

/// The client store, saved as JSON in the data directory.
#[derive(Debug)]
pub struct ClientStore {
    path: Option<PathBuf>,
    file: File,
}

fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Random hex string with `bytes` bytes of entropy.
pub fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    getrandom::fill(&mut b).expect("system random source");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A random 6-digit code.
pub fn pairing_code() -> String {
    let mut b = [0u8; 4];
    getrandom::fill(&mut b).expect("system random source");
    format!("{:06}", u32::from_le_bytes(b) % 1_000_000)
}

impl ClientStore {
    /// An in-memory store (tests).
    pub fn in_memory() -> Self {
        Self {
            path: None,
            file: File {
                server_id: random_hex(8),
                clients: Vec::new(),
            },
        }
    }

    /// Loads from `path`, creating a new store (with a new server ID) if missing.
    pub fn open(path: &Path) -> std::io::Result<Self> {
        let file = if path.exists() {
            serde_json::from_str(&std::fs::read_to_string(path)?).map_err(std::io::Error::other)?
        } else {
            File {
                server_id: random_hex(8),
                clients: Vec::new(),
            }
        };
        let s = Self {
            path: Some(path.to_path_buf()),
            file,
        };
        s.save()?;
        Ok(s)
    }

    fn save(&self) -> std::io::Result<()> {
        let Some(p) = &self.path else { return Ok(()) };
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = p.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_string_pretty(&self.file).map_err(std::io::Error::other)? + "\n",
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(tmp, p)
    }

    /// This server's stable ID.
    pub fn server_id(&self) -> &str {
        &self.file.server_id
    }

    /// The client and role for a token, if it is valid.
    pub fn check(&self, token: &str) -> Option<&PairedClient> {
        let h = hash(token);
        self.file.clients.iter().find(|c| c.token_sha256 == h)
    }

    /// Pairs a client and returns its new token. The first client ever paired is admin.
    pub fn pair(&mut self, client_id: &str, name: &str) -> std::io::Result<(String, Role)> {
        let role = if self.file.clients.iter().any(|c| c.role == Role::Admin) {
            Role::Operator
        } else {
            Role::Admin
        };
        self.pair_as(client_id, name, role)
    }

    /// Pairs a client with a fixed role and returns its new token. Control hardware pairs as
    /// an operator and never becomes the first admin.
    pub fn pair_as(&mut self, client_id: &str, name: &str, role: Role) -> std::io::Result<(String, Role)> {
        let token = random_hex(32);
        self.file.clients.retain(|c| c.client_id != client_id);
        self.file.clients.push(PairedClient {
            client_id: client_id.into(),
            name: name.into(),
            role,
            token_sha256: hash(&token),
            paired_at: sb_sync::now_ms(),
        });
        self.save()?;
        Ok((token, role))
    }

    /// All paired clients.
    pub fn list(&self) -> &[PairedClient] {
        &self.file.clients
    }

    /// Removes a client. Returns false if there was none.
    pub fn revoke(&mut self, client_id: &str) -> std::io::Result<bool> {
        let before = self.file.clients.len();
        self.file.clients.retain(|c| c.client_id != client_id);
        self.save()?;
        Ok(self.file.clients.len() != before)
    }

    /// Renames a client. Returns false if there was none.
    pub fn rename(&mut self, client_id: &str, name: &str) -> std::io::Result<bool> {
        let found = self
            .file
            .clients
            .iter_mut()
            .find(|c| c.client_id == client_id)
            .map(|c| c.name = name.into())
            .is_some();
        self.save()?;
        Ok(found)
    }

    /// Changes a client's role. Returns false if there was none.
    pub fn set_role(&mut self, client_id: &str, role: Role) -> std::io::Result<bool> {
        let found = self
            .file
            .clients
            .iter_mut()
            .find(|c| c.client_id == client_id)
            .map(|c| c.role = role)
            .is_some();
        self.save()?;
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_and_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clients.json");
        let mut s = ClientStore::open(&path).unwrap();
        let (t1, r1) = s.pair("ipad", "Jonathan's iPad").unwrap();
        let (t2, r2) = s.pair("phone", "Phone").unwrap();
        assert_eq!((r1, r2), (Role::Admin, Role::Operator));
        assert_eq!(s.check(&t1).unwrap().client_id, "ipad");
        assert!(s.check("wrong").is_none());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains(&t1) && !text.contains(&t2),
            "tokens are not stored in plain text"
        );
        let id = s.server_id().to_string();
        let mut s = ClientStore::open(&path).unwrap();
        assert_eq!(s.server_id(), id);
        assert!(s.rename("phone", "Stage phone").unwrap());
        assert!(s.revoke("phone").unwrap());
        assert!(s.check(&t2).is_none());
        assert_eq!(pairing_code().len(), 6);
    }
}
