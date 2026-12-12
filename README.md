# Switchboard

Switchboard is an open-source control app for audio mixers, lighting, building automation, MIDI devices and other network devices. It is built to be usable by anyone, with blind and low-vision users first: with a screen reader, with built-in speech and no screen reader, by touch, by keyboard, and through physical control surfaces.

The first target is the Behringer X32 and Midas M32 mixer, controlled from an iPad with VoiceOver.

Switchboard is the working name. The repository is called Mix Control for All.

## Status

Early development. Milestone M0 (repository foundations) is in place. Milestone M1 (core model, X32 driver, command-line client) is next. Nothing here is ready for live use yet.

## Where things are

- spec/switchboard-spec.md is the technical specification and the source of truth.
- spec/decision-log.md records every deliberate change from, or addition to, the spec.
- spec/config holds the JSON Schema for configuration files, with examples.
- spec/protocol holds the JSON Schema for the sync protocol between server and clients, with examples.
- core/crates holds the Rust core. Each crate has one job; the spec, section 4.3, lists them.
- apple will hold the SwiftUI app for iPad, iPhone and Mac.
- tools will hold build and packaging scripts.

## Building

You need a stable Rust toolchain, from rustup.rs.

To build everything, run: cargo build --workspace

To run the tests, run: cargo test --workspace

## Related project

Switchboard will later fit into a larger project, [Modular AV and Control System](https://github.com/jonathan-s01/modular-av-and-control-system), which has a much wider scope. The two are developed separately.

## Contributing

Read CONTRIBUTING.md. Every change to the user interface must be tested with a screen reader before it is merged. Commits must be signed off under the Developer Certificate of Origin.

## License

Code is licensed under the GNU General Public License, version 3 or any later version, with an additional permission that allows distribution through app stores. See LICENSE and LICENSE-EXCEPTION.md. Documentation, templates and icons are licensed under Creative Commons Attribution-ShareAlike 4.0; see LICENSE-ASSETS.
