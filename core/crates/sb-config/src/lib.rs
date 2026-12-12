// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Config schema, load, save, migrate and validate (spec section 16).
//!
//! M0 ships the schema in spec/config and tests that every example validates. Loading,
//! saving and migrations arrive with the server in milestone M2.

/// Current config format version.
pub const CONFIG_VERSION: u32 = 1;

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    fn spec_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec")
    }

    fn read(p: &Path) -> serde_json::Value {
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
    fn config_examples_validate() {
        assert!(check_examples("config/config.schema.json", "config/examples") > 0);
    }

    #[test]
    fn protocol_examples_validate() {
        assert!(check_examples("protocol/messages.schema.json", "protocol/examples") >= 8);
    }

    #[test]
    fn protocol_schema_rejects_bad_messages() {
        let schema = read(&spec_dir().join("protocol/messages.schema.json"));
        let v = jsonschema::validator_for(&schema).unwrap();
        assert!(!v.is_valid(&serde_json::json!({"type": "set", "param": "no-colon", "value": 1})));
        assert!(!v.is_valid(&serde_json::json!({"type": "unknown"})));
        assert!(v.is_valid(&serde_json::json!({"type": "undo"})));
    }
}
