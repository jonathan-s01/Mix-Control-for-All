# Switchboard

Switchboard is an open-source control app for audio mixers, lighting, building automation, MIDI devices and other network devices. It is built to be usable by anyone, with blind and low-vision users first: with a screen reader, with built-in speech and no screen reader, by touch, by keyboard, and through physical control surfaces.

The first target is the Behringer X32 and Midas M32 mixer, controlled from an iPad with VoiceOver.

Switchboard is the working name. The repository is called Mix Control for All.

## Status

Early development. Milestones M0 (foundations), M1 (core model, X32 driver, command-line client) and M2 (server, sync protocol, announcement engine) are in place. M3 (iPad app), M4 (direct mode), M5 (custom panels), M6 (control surfaces) and M7 (Home Assistant, Art-Net and sACN) followed. Everything has been tested against the built-in fake console only, not yet a real X32 or a Raspberry Pi. Nothing here is ready for live use yet.

## Where things are

- AGENTS.md is the guide for AI sessions and new contributors, and docs/overview.md is the project overview.
- spec/switchboard-spec.md is the technical specification and the source of truth.
- spec/decision-log.md records every deliberate change from, or addition to, the spec.
- spec/config holds the JSON Schema for configuration files, with examples.
- spec/protocol holds the JSON Schema for the sync protocol between server and clients, with examples.
- core/crates holds the Rust core. Each crate has one job; the spec, section 4.3, lists them.
- apple holds the SwiftUI app for iPad. apple/README.md says how to build it.
- web holds the client for web browsers. web/README.md says how to use and test it.
- tools holds build scripts.
- templates holds panel templates.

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

## Running the server

The server holds the console connection and lets several apps share it. To try it with the fake console:

cargo run -p sb-server -- --mock

To use a real X32, give its address once; it is saved in switchboard-data/config.json:

cargo run -p sb-server -- --x32 192.168.1.50

Then connect sb to the server from the same or another computer:

cargo run -p sb-cli -- --server 192.168.1.20

The first time, the server prints a 6-digit pairing code and sb asks for it. Type the code and press Return. sb remembers the pairing, so later connections need no code. The first device ever paired becomes the admin; later ones are operators.

In sb, discover lists servers on the network, and meter ch/01 speaks a strip's peak level over the last second.

With a server, sb can also build custom panels: templates lists the built-in templates, template monitor-mix bus/03 makes a panel from one, copy NAME copies the automatic pages, and undo and redo step through edits. lock PIN panel:ID locks everything except that panel until unlock PIN. learn reports the next control moved on the console. Type help for the full list.

### Speaking from the server itself

The server can speak through its own computer's loudspeaker, with no app open. On a Mac, add --speak-command say. On Linux, install espeak-ng and add --speak-command "espeak-ng --stdin". To use another voice or speed: --speak-command "say -v Samantha -r 250".

It speaks pairing codes, and everything from a control surface whose announcer is set to server in the config. The text goes to the command's standard input, or in place of {} if the command has it, as in --speak-command "spd-say --wait {}".
### Stream Deck

An Elgato Stream Deck can control the console directly, with no Companion and no Elgato app. This has not been tried on a real one yet. Build the server with --features streamdeck, and on Linux install libudev-dev first. Quit the Elgato app, since only one program can use the deck. On Linux, let your user open it by putting this line in /etc/udev/rules.d/40-streamdeck.rules, then plug the deck in again:

SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0fd9", MODE="0660", TAG+="uaccess"

Add this to surfaces in the config, with your own device's ID:

{ "id": "deck", "name": "Stream Deck", "profile": { "type": "stream_deck" }, "device": "x32-main" }

With no layers in the config, a 15-key deck is set up like this:

- Row 1: mute, for five channels.
- Row 2: solo, for the same channels.
- Row 3: back five channels, next five, where am I, buses, and hear.

Hold hear, the last key, and press another to find out what it does without using it. Each key shows its channel and state in large text, yellow when on. Smaller decks have fewer rows, and on the Stream Deck Plus the knobs are faders. A one-row deck, such as the Pedal, only speaks until you give it layers.

Keys are named key1, key2 and so on in reading order, for your own layers. With more than one deck, sb-server decks lists serial numbers; put one in port.
### In a web browser

The server also serves a web client. Open the address it prints, or http://localhost:8650 on the same computer, and type the pairing code. web/README.md says what it can do.

### Home Assistant and lighting

The server can also control Home Assistant and send Art-Net or sACN to lighting. spec/config/examples/x32-home-assistant-lights-companion.json shows both.

It can also read out the buttons of Bitfocus Companion, with their own labels and colours, and press them. In Companion 4.3 or later, open Settings, then Satellite, and turn on Button Subscriptions API. This also lets anything else on the network press any Companion button, so only do it on a network you trust. Then see spec/config/examples/companion-buttons.json.

For Home Assistant, make a long-lived access token in your Home Assistant profile, save it in a text file in the data folder, and name that file in token_file. The token never goes in config.json, because apps can read the config. Lights, switches, toggles, fans, blinds, locks, media players, thermostats, numbers, scenes, scripts and sensors appear as parameters, grouped by kind and named by their friendly names. Locks, and garage doors, gates and doors that move, ask for a second press.

If your Home Assistant uses https, add "tls": true and give the host as the name its certificate is for, such as home.example.com. If it uses a home-made certificate, also save that certificate in the data folder, as a PEM file, and name it in cert_file. The certificate is always checked; there is no option to skip that, because the token would go to whoever answered.

For lighting, list fixtures as simple channel groups: a name, a universe, a start address and channel names such as Dimmer, Red, Green, Blue. Each channel is a percentage. A master level and a blackout cover the whole device. There is no fixture library.

### Control surfaces

The server can drive MIDI control surfaces: Mackie Control surfaces such as the iCON Platform Nano, and generic MIDI controllers. Touching a fader speaks what it controls without changing anything, for example "Fader, Vocal 1, minus 6 dB, muted". Bank and channel buttons move through the channels and say where you are, motor faders and button lights follow the console, and layers switch what the controls do. Previews go to the device you choose, such as your iPad.

MIDI needs the server built with the midi feature. On Linux, install the ALSA headers first (libasound2-dev). To list ports, run:

cargo run -p sb-server --features midi -- midi-ports

Add the surface to switchboard-data/config.json; spec/config/examples/x32-with-surfaces.json shows a Mackie Control surface and a generic one. The Mackie Control details are not yet checked on a real device, so treat them as a first try.

To manage paired devices on the server, run one of these:

- cargo run -p sb-server -- clients list
- cargo run -p sb-server -- clients rename CLIENT-ID NAME
- cargo run -p sb-server -- clients role CLIENT-ID viewer
- cargo run -p sb-server -- clients revoke CLIENT-ID

The connection between apps and the server is not encrypted yet, so use it on a trusted network. The X32 itself has no password; anyone on the same network can control it.

## The iPad app

The iPad app connects to a server, or straight to the console with no server, and has a demo console built in. Building it needs a Mac with Xcode. apple/README.md has the steps.

## Related project

Switchboard will later fit into a larger project, [Modular AV and Control System](https://github.com/jonathan-s01/modular-av-and-control-system), which has a much wider scope. The two are developed separately.

## Contributing

Read CONTRIBUTING.md. Every change to the user interface must be tested with a screen reader before it is merged. Commits must be signed off under the Developer Certificate of Origin.

## License

Code is licensed under the GNU General Public License, version 3 or any later version, with an additional permission that allows distribution through app stores. See LICENSE and LICENSE-EXCEPTION.md. Documentation, templates and icons are licensed under Creative Commons Attribution-ShareAlike 4.0; see LICENSE-ASSETS.
