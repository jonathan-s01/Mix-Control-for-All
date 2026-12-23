// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Config schema, load, save, migrate and validate (spec section 16).
//!
//! Files are pretty-printed JSON with a fixed key order so diffs are readable. Every load is
//! validated against spec/config/config.schema.json, and every save keeps a backup of the
//! previous file (the last 50 are kept).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

/// Current config format version.
pub const CONFIG_VERSION: u32 = 1;
/// Number of backups to keep.
pub const BACKUPS_KEPT: usize = 50;

/// The JSON Schema, built into the binary.
pub const SCHEMA: &str = include_str!("../../../../spec/config/config.schema.json");

/// Config errors. Messages are speakable.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// File could not be read or written.
    #[error("Could not use the config file {path}: {source}")]
    Io {
        /// File.
        path: String,
        /// Cause.
        source: std::io::Error,
    },
    /// Not valid JSON.
    #[error("The config file {path} is not valid JSON. {message}")]
    Json {
        /// File.
        path: String,
        /// Parser message, with line and column.
        message: String,
    },
    /// Fails the schema.
    #[error("The config file {path} has problems. {problems}")]
    Invalid {
        /// File.
        path: String,
        /// One sentence per problem.
        problems: String,
    },
    /// Written by a newer version.
    #[error("The config file is version {0}, which is newer than this program understands. Update Switchboard.")]
    TooNew(u32),
}

/// A device entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceEntry {
    /// Device ID slug.
    pub id: String,
    /// Driver kind, for example x32.
    pub driver: String,
    /// Name.
    pub name: String,
    /// Host name or IP address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Outgoing rate limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_messages_per_second: Option<u32>,
    /// Home Assistant: a file holding the long-lived access token, relative to the data
    /// folder. The token itself is never kept in the config, because clients can read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_file: Option<String>,
    /// Home Assistant: use an encrypted connection (wss). The host must then be the name the
    /// certificate is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<bool>,
    /// Home Assistant with `tls`: a PEM file with its own certificate, relative to the data
    /// folder, if it is not one the computer already trusts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert_file: Option<String>,
    /// Art-Net and sACN: fixtures as simple channel groups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixtures: Option<Json>,
    /// sACN: send to each universe's multicast group instead of the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multicast: Option<bool>,
    /// Companion: buttons, by page, row and column, with spoken names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buttons: Option<Json>,
    /// Companion: variables to read, as connection:name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variables: Option<Json>,
    /// Companion: milliseconds between reads of the variables.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll_ms: Option<u64>,
    /// Companion buttons: pages to follow. Page 1 if left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<Vec<u32>>,
    /// Companion buttons: rows on a page. 4 if left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u32>,
    /// Companion buttons: columns on a page. 8 if left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<u32>,
    /// Mixers that come in sizes (X Air: xr12, xr16 or xr18; Wing: wing, compact, rack): which
    /// one. When left out the biggest is assumed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Settings that belong to one driver (AES70, generic drivers), as a JSON object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Json>,
    /// Generic drivers (osc, udp, tcp, http, mqtt, websocket): the controls, each with how to
    /// send and read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls: Option<Json>,
    /// Generic drivers: a profile file (relative to the data folder) holding the controls for a
    /// kind of device. Controls and options written in the entry are added to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

/// The whole config. Sections not used yet are kept as raw JSON so they survive a save.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// Format version.
    pub version: u32,
    /// Devices.
    pub devices: Vec<DeviceEntry>,
    /// Panels (M5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panels: Option<Json>,
    /// Surfaces (M6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surfaces: Option<Json>,
    /// Layers (M6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layers: Option<Json>,
    /// Bindings (M5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bindings: Option<Json>,
    /// Users and roles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub users: Option<Json>,
    /// Announcement settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub announcements: Option<Json>,
    /// Safety settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safety: Option<Json>,
    /// Dashboard files (JSON paths) the server reads, so surfaces can map to their components.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dashboards: Option<Json>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            devices: Vec::new(),
            panels: None,
            surfaces: None,
            layers: None,
            bindings: None,
            users: None,
            announcements: None,
            safety: None,
            dashboards: None,
        }
    }
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> ConfigError + '_ {
    move |source| ConfigError::Io {
        path: path.display().to_string(),
        source,
    }
}

/// Validates JSON against the schema, returning speakable problems.
pub fn validate(doc: &Json) -> Result<(), String> {
    let schema: Json = serde_json::from_str(SCHEMA).expect("built-in schema is valid JSON");
    let v = jsonschema::validator_for(&schema).expect("built-in schema compiles");
    let problems: Vec<String> = v
        .iter_errors(doc)
        .map(|e| {
            let at = e.instance_path().to_string();
            if at.is_empty() {
                format!("{e}.")
            } else {
                format!("At {at}: {e}.")
            }
        })
        .collect();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join(" "))
    }
}

/// Parses and validates config text.
pub fn parse(text: &str, path: &Path) -> Result<Config, ConfigError> {
    let doc: Json = serde_json::from_str(text).map_err(|e| ConfigError::Json {
        path: path.display().to_string(),
        message: format!("Line {}, column {}: {e}.", e.line(), e.column()),
    })?;
    if let Some(v) = doc.get("version").and_then(Json::as_u64)
        && v > u64::from(CONFIG_VERSION)
    {
        return Err(ConfigError::TooNew(v as u32));
    }
    let doc = migrate(doc);
    validate(&doc).map_err(|problems| ConfigError::Invalid {
        path: path.display().to_string(),
        problems,
    })?;
    serde_json::from_value(doc).map_err(|e| ConfigError::Invalid {
        path: path.display().to_string(),
        problems: e.to_string(),
    })
}

/// Upgrades older config formats. Version 1 is the first, so nothing to do yet.
pub fn migrate(doc: Json) -> Json {
    doc
}

/// Loads and validates a config file.
pub fn load(path: &Path) -> Result<Config, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(io(path))?;
    parse(&text, path)
}

/// Pretty JSON with a trailing newline.
pub fn to_text(cfg: &Config) -> String {
    let mut s = serde_json::to_string_pretty(cfg).expect("config serializes");
    s.push('\n');
    s
}

/// Saves a config, first backing up the existing file into a `backups` folder beside it.
pub fn save(path: &Path, cfg: &Config) -> Result<(), ConfigError> {
    let doc = serde_json::to_value(cfg).expect("config serializes");
    validate(&doc).map_err(|problems| ConfigError::Invalid {
        path: path.display().to_string(),
        problems,
    })?;
    let dir = path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    std::fs::create_dir_all(&dir).map_err(io(&dir))?;
    if path.exists() {
        backup(path, &dir.join("backups"))?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, to_text(cfg)).map_err(io(&tmp))?;
    std::fs::rename(&tmp, path).map_err(io(path))
}

fn backup(path: &Path, dir: &Path) -> Result<(), ConfigError> {
    std::fs::create_dir_all(dir).map_err(io(dir))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let name = format!("config-{stamp:015}.json");
    std::fs::copy(path, dir.join(name)).map_err(io(path))?;
    let mut old: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(io(dir))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("config-"))
        })
        .collect();
    old.sort();
    while old.len() > BACKUPS_KEPT {
        let p = old.remove(0);
        let _ = std::fs::remove_file(p);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec")
    }

    fn read(p: &Path) -> Json {
        let text = std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
    }

    fn check_examples(schema: &str, examples: &str) -> usize {
        let dir = spec_dir();
        let schema = read(&dir.join(schema));
        let validator = jsonschema::validator_for(&schema).expect("schema compiles");
        let mut count = 0;
        for entry in std::fs::read_dir(dir.join(examples)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let doc = read(&path);
            let errors: Vec<String> = validator.iter_errors(&doc).map(|e| e.to_string()).collect();
            assert!(
                errors.is_empty(),
                "{} is invalid: {}",
                path.display(),
                errors.join("; ")
            );
            count += 1;
        }
        count
    }

    #[test]
    fn config_examples_validate_and_load() {
        assert!(check_examples("config/config.schema.json", "config/examples") > 0);
        let cfg = load(&spec_dir().join("config/examples/x32-basic.json")).unwrap();
        assert_eq!(cfg.devices[0].id, "x32-main");
        assert!(cfg.safety.is_some());
    }

    #[test]
    fn protocol_examples_validate() {
        assert!(check_examples("protocol/messages.schema.json", "protocol/examples") >= 10);
    }

    #[test]
    fn protocol_schema_rejects_bad_messages() {
        let schema = read(&spec_dir().join("protocol/messages.schema.json"));
        let v = jsonschema::validator_for(&schema).unwrap();
        assert!(!v.is_valid(&serde_json::json!({"type": "set", "param": "no-colon", "value": 1})));
        assert!(!v.is_valid(&serde_json::json!({"type": "unknown"})));
        assert!(v.is_valid(&serde_json::json!({"type": "undo"})));
    }

    #[test]
    fn bad_files_give_speakable_errors() {
        let p = Path::new("config.json");
        let e = parse("{ \"version\": 1, ", p).unwrap_err().to_string();
        assert!(e.contains("not valid JSON") && e.contains("Line 1"), "{e}");
        let e = parse(
            r#"{"version": 1, "devices": [{"id": "Bad Id", "driver": "x32", "name": "A"}]}"#,
            p,
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("has problems") && e.contains("/devices/0/id"), "{e}");
        let e = parse(r#"{"version": 9, "devices": []}"#, p).unwrap_err().to_string();
        assert!(e.contains("newer"), "{e}");
    }

    #[test]
    fn save_is_stable_and_keeps_backups() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut cfg = Config::default();
        cfg.devices.push(DeviceEntry {
            id: "x32-main".into(),
            driver: "x32".into(),
            name: "Main".into(),
            host: Some("10.0.0.5".into()),
            port: None,
            max_messages_per_second: None,
            token_file: None,
            tls: None,
            cert_file: None,
            fixtures: None,
            multicast: None,
            buttons: None,
            variables: None,
            poll_ms: None,
            pages: None,
            rows: None,
            columns: None,
            model: None,
            options: None,
            controls: None,
            profile: None,
        });
        save(&path, &cfg).unwrap();
        let first = std::fs::read_to_string(&path).unwrap();
        save(&path, &cfg).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), first, "stable output");
        assert!(first.find("\"version\"").unwrap() < first.find("\"devices\"").unwrap());
        assert_eq!(std::fs::read_dir(dir.path().join("backups")).unwrap().count(), 1);
        assert_eq!(load(&path).unwrap(), cfg);
    }
}
