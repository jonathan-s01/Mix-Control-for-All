# Specification

- switchboard-spec.md is the technical specification, version 0.2. It is the source of truth.
- decision-log.md records decisions and changes since the spec.
- verify.md lists VERIFY items and assumptions still to be checked on real hardware.
- config/config.schema.json is the JSON Schema for configuration files (spec section 16). Files in config/examples must validate against it.
- protocol/messages.schema.json is the JSON Schema for every sync protocol message (spec section 14). Files in protocol/examples must validate against it.

The examples are test fixtures: cargo test checks them against the schemas.
