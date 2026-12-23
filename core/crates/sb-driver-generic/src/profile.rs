// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Profiles: a device's controls in a file of their own, so one description can be shared and
//! used for many devices of the same kind. A profile is JSON text with a `name`, optional
//! `notes`, `options` and a list of `controls`, the same as in a device entry of the config.

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::spec::{ControlSpec, Options};

/// A profile read from a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Name of the device or program.
    pub name: String,
    /// Which transport it is for: osc, udp, tcp, http, mqtt or websocket.
    pub driver: String,
    /// A line on what it is and how it was written. Say plainly if it was never tried.
    #[serde(default)]
    pub notes: String,
    /// The usual port, for the person setting it up.
    #[serde(default)]
    pub port: Option<u16>,
    /// Device settings.
    #[serde(default)]
    pub options: Json,
    /// Controls.
    #[serde(default)]
    pub controls: Vec<ControlSpec>,
}

/// Profiles that come with the app, by the name used after `builtin:` in a config.
pub const BUILTIN: [(&str, &str); 7] = [
    ("qlab", include_str!("../../../../templates/profiles/qlab.json")),
    ("reaper", include_str!("../../../../templates/profiles/reaper.json")),
    ("resolume", include_str!("../../../../templates/profiles/resolume.json")),
    (
        "pjlink-projector",
        include_str!("../../../../templates/profiles/pjlink-projector.json"),
    ),
    (
        "ptz-visca-tcp",
        include_str!("../../../../templates/profiles/ptz-visca-tcp.json"),
    ),
    (
        "tasmota-plug",
        include_str!("../../../../templates/profiles/tasmota-plug.json"),
    ),
    (
        "shelly-gen1-relay",
        include_str!("../../../../templates/profiles/shelly-gen1-relay.json"),
    ),
];

impl Profile {
    /// A profile that comes with the app.
    pub fn builtin(name: &str) -> Option<Result<Profile, String>> {
        BUILTIN.iter().find(|(n, _)| *n == name).map(|(_, t)| Self::parse(t))
    }

    /// Reads a profile from text.
    pub fn parse(text: &str) -> Result<Profile, String> {
        serde_json::from_str(text).map_err(|e| format!("The profile is not valid: {e}"))
    }
}

/// Puts a profile and a device entry's own settings together. The entry's options win key by
/// key. Its controls come after the profile's, and one with the same ID replaces the profile's.
pub fn merge(
    profile: &Profile,
    options: Option<&Json>,
    controls: Option<&Json>,
) -> Result<(Options, Vec<ControlSpec>), String> {
    let mut o = match &profile.options {
        Json::Object(m) => m.clone(),
        Json::Null => serde_json::Map::new(),
        _ => return Err("The profile's options must be an object.".into()),
    };
    match options {
        Some(Json::Object(m)) => o.extend(m.clone()),
        Some(Json::Null) | None => {}
        Some(_) => return Err("Its options must be an object.".into()),
    }
    let options: Options =
        serde_json::from_value(Json::Object(o)).map_err(|e| format!("its options are not valid: {e}"))?;
    let mut list = profile.controls.clone();
    if let Some(c) = controls {
        let own: Vec<ControlSpec> =
            serde_json::from_value(c.clone()).map_err(|e| format!("its controls are not valid: {e}"))?;
        for c in own {
            match list.iter().position(|p| p.id == c.id) {
                Some(i) => list[i] = c,
                None => list.push(c),
            }
        }
    }
    Ok((options, list))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;

    use super::*;
    use crate::spec::{Transport, compile};

    fn profiles_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../templates/profiles")
    }

    #[test]
    fn every_shipped_profile_loads_and_compiles() {
        let mut n = 0;
        for e in std::fs::read_dir(profiles_dir()).expect("templates/profiles") {
            let path = e.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let name = path.display().to_string();
            let p = Profile::parse(&std::fs::read_to_string(&path).unwrap()).unwrap_or_else(|e| panic!("{name}: {e}"));
            let t = Transport::from_driver(&p.driver).unwrap_or_else(|| panic!("{name}: unknown driver"));
            let (o, c) = merge(&p, None, None).unwrap_or_else(|e| panic!("{name}: {e}"));
            compile(t, &o, &c).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!p.notes.is_empty(), "{name}: notes must say how far it was tried");
            n += 1;
        }
        assert!(n >= 5, "expected the shipped profiles, found {n}");
    }

    #[test]
    fn built_in_profiles_are_the_shipped_files() {
        for (name, _) in BUILTIN {
            let p = Profile::builtin(name)
                .expect("listed")
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!p.controls.is_empty());
        }
        let on_disk = std::fs::read_dir(profiles_dir())
            .unwrap()
            .filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "json"))
            .count();
        assert_eq!(
            on_disk,
            BUILTIN.len(),
            "a profile file is missing from BUILTIN, or the reverse"
        );
        assert!(Profile::builtin("nope").is_none());
    }

    #[test]
    fn the_entry_overrides_the_profile() {
        let p = Profile::parse(
            r#"{"name":"X","driver":"osc","options":{"poll_ms":500,"timeout_ms":1000},
                "controls":[{"id":"a","name":"A","kind":"trigger","send":"/a"},{"id":"b","name":"B","kind":"trigger","send":"/b"}]}"#,
        )
        .unwrap();
        let (o, c) = merge(
            &p,
            Some(&json!({"poll_ms": 2000})),
            Some(&json!([{"id":"b","name":"Bee","kind":"trigger","send":"/bee"},{"id":"c","name":"C","kind":"trigger","send":"/c"}])),
        )
        .unwrap();
        assert_eq!((o.poll_ms, o.timeout_ms), (2000, 1000));
        let ids: Vec<_> = c.iter().map(|c| (c.id.as_str(), c.send.as_deref().unwrap())).collect();
        assert_eq!(ids, [("a", "/a"), ("b", "/bee"), ("c", "/c")]);
    }

    #[test]
    fn a_misspelt_word_is_refused() {
        assert!(Profile::parse(r#"{"name":"X","driver":"osc","contols":[]}"#).is_err());
    }
}
