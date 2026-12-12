# Switchboard

Switchboard is an open-source control app for audio mixers, lighting, building automation, MIDI devices and other network devices. It is built to be usable by anyone, with blind and low-vision users first: with a screen reader, with built-in speech and no screen reader, by touch, by keyboard, and through physical control surfaces.

The first target is the Behringer X32 and Midas M32 mixer, controlled from an iPad with VoiceOver.

Switchboard is the working name. The repository is called Mix Control for All.

## Status

Early development. Milestone M0 (repository foundations) and milestone M1 (core model, X32 driver, command-line client) are in place. M1 has been tested against the built-in fake console only, not yet a real X32. Nothing here is ready for live use yet.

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

## Trying it without a console

The command-line client, sb, can start a fake X32 for you:

cargo run -p sb-cli -- --mock

Then type help. A few things to try, one per line:

- ls ch
- get ch/01
- set ch/01/fader -6
- set ch/01/pan L30
- mute ch/01
- down ch/01 2 coarse
- scenes

To talk to a real console, give its address instead: cargo run -p sb-cli -- --x32 192.168.1.50

To run one command and exit, put it at the end: cargo run -p sb-cli -- --x32 192.168.1.50 get ch/01/fader

To watch another client's changes, run the fake console on its own with cargo run -p sb-driver-mock --bin sb-mock-x32, then connect two copies of sb to 127.0.0.1 and use watch in one of them.

Output is plain text, one fact per line, written to read well with a screen reader.

## Related project

Switchboard will later fit into a larger project, [Modular AV and Control System](https://github.com/jonathan-s01/modular-av-and-control-system), which has a much wider scope. The two are developed separately.

## Contributing

Read CONTRIBUTING.md. Every change to the user interface must be tested with a screen reader before it is merged. Commits must be signed off under the Developer Certificate of Origin.

## License

Code is licensed under the GNU General Public License, version 3 or any later version, with an additional permission that allows distribution through app stores. See LICENSE and LICENSE-EXCEPTION.md. Documentation, templates and icons are licensed under Creative Commons Attribution-ShareAlike 4.0; see LICENSE-ASSETS.
