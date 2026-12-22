# Specification

- switchboard-spec.md is the technical specification, version 0.2. It is the source of truth.
- decision-log.md records decisions and changes since the spec.
- verify.md lists VERIFY items and assumptions still to be checked on real hardware.
- config/config.schema.json is the JSON Schema for configuration files (spec section 16). Files in config/examples must validate against it.
- protocol/messages.schema.json is the JSON Schema for every sync protocol message (spec section 14). Files in protocol/examples must validate against it.

The examples are test fixtures: cargo test checks them against the schemas.
- modular-av.md says how Switchboard relates to the modular AV and control system and which of its ideas are built.
- dashboards.md is the design for dashboards, layouts, themes, rules and variables (the no-code UI designer). ui/dashboard.schema.json and ui/operation.schema.json are generated from the Rust model in sb-ui (regenerate with `SB_UPDATE_SCHEMAS=1 cargo test -p sb-ui schema`); a test fails if they are out of date.
