# Project overview

## What it is

Switchboard is an open-source control app for audio mixers, lighting, building automation, MIDI devices and other network devices. It is built for blind and low-vision people first, and is usable by anyone: with a screen reader, with built-in speech and no screen reader, by touch, by keyboard, and through physical control surfaces.

The first target is the Behringer X32 and Midas M32 mixer, controlled from an iPad with VoiceOver. The repository is named Mix Control for All; Switchboard is the working name and is safe to rename.

## Why

Mixer apps and hardware rely on screens, printed labels and drag gestures. Switchboard gives every control a label, a spoken value, exact typed entry and adjustable actions, so a blind engineer can run a console independently.

## Pieces

- Rust core in core/crates: parameter model, drivers (X32 and other mixers, mock, Home Assistant, DMX Art-Net and sACN, Companion, AES70, and generic OSC, UDP, TCP, HTTP, MQTT and WebSocket devices described by profiles), announcement engine, config, sync protocol, server, panels, control surfaces and an FFI layer for the app.
- iPad and iPhone app in apple: SwiftUI thin client, plus a direct mode that talks to the console itself.
- Web client (web folder): thin client served by the server, screen reader first.
- Control surfaces: MIDI and Mackie Control devices (the iCON Platform Nano is the test device), Stream Deck, and Companion bridge.
- Customizable dashboards: a no-code designer for panels with faders, knobs, buttons, displays and indicators, with themes for high contrast and light sensitivity, a traditional fader layout, and mapping files. Design in spec/dashboards.md, code in the sb-ui crate.

## Status

Milestones M0 to M8 are on main: foundations, core model and X32 driver, server and sync, iPad app, direct mode, custom panels, control surfaces, Home Assistant and lighting, Companion bridge. Channel strip controls have been added. The web client, the sb-ui crate, Stream Deck, Companion satellite, speech, iPad MIDI surfaces, and the AES70 and generic drivers with profiles are also on main. See docs/handoff.md for work in progress. Nothing has been tested against a real X32 yet; see spec/verify.md.

## Related work

The larger modular-av-and-control-system repository (jonathan-s01/modular-av-and-control-system) is related and loosely fits with this one, but the code stays separate. An accessible iOS keyboard project is a source of borrowed ideas (partial styles, spoken contrast verdicts, starter themes).

## Licence

GPL-3.0-or-later with an app store exception. See LICENSE and LICENSE-EXCEPTION.md. Contributions are signed off under the Developer Certificate of Origin; see CONTRIBUTING.md.

## Where to go next

AGENTS.md for working rules, the spec for requirements, the decision log for deviations, verify.md for unconfirmed hardware details.
