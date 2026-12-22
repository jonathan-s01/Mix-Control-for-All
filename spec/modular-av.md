# Switchboard and the modular AV and control system

Source: CONCEPT.md in github.com/jonathan-s01/modular-av-and-control-system (published 13 November 2026). That repo is the overarching idea: modular audio, video, lighting and control hardware, plus a modular control surface. Switchboard is the software part that works with real devices today. The code stays in this repo. The modular repo is read-only reference.

Note: the modular repo contains no Switchboard spec of its own. Switchboard spec v0.2 (spec/switchboard-spec.md) is the only Switchboard spec.

## How they connect

- Switchboard is the control app and server for the modular system, and it works with other gear too.
- The modular hub serves its own web interface and speaks OSC and AES70. Switchboard talks to modules as a device driver (later).
- The modular control surface is a hardware device. Switchboard is its host: it receives touch, value and button events and sends feedback. This is spec section 11, the custom hardware protocol.
- Home Assistant, Companion, DMX and MIDI drivers already cover the "third-party control" ideas in modular section 4.4.

## Ideas that fit, in order of value

1. Custom hardware protocol (modular 6.1 to 6.5, spec 11). Built: crate sb-hardware. Descriptor of blocks in physical order, touch mandatory on every control, CBOR with length framing, unknown messages ignored, conversion to surface events and feedback, and fault reports by physical position.
2. Touch to identify (modular 6.4). Already in Switchboard as preview on touch (spec 10.3). The modular idea of selecting a channel by touching any control of it matches the surface follow feature; no new work.
3. Faults by physical position (modular 4.6). Built in sb-hardware as Liveness. Not yet spoken through the announcement engine.
4. Mapping logic: banks, layers, modes, focus, groups, snapshots (modular section 7). Banks, layers, focus and shared variables exist. Whole-system snapshots are built as crate sb-snapshot (see below).
5. Three ways to configure: node editor, text file, wizard (modular 7). Switchboard has the list-based editor. Text files belong to the spec-gaps work. The guided wizard is built (see below).
6. AES70 and mDNS discovery of modules (modular 4.4). Needs a real hub to test; not started.

## Not built, and why

- Modules, hubs, PTP, AES67 and video are hardware and audio transport. Switchboard does not carry audio (spec 3.3).
- Nothing was tested against real blocks; none exist yet.

## Hardware protocol status

Built and tested against a simulated device only:
- The surface runtime accepts a hardware profile. Controls are numbered by kind across the whole device in physical order (fader1, fader2, button1), so faders in different blocks run on in channel order.
- The server listens on TCP for devices (surface config with profile type "hardware"; the port field is the address to listen on, default 127.0.0.1:7340). Touch previews, fader moves and motor feedback work through the normal surface code.
- Devices must pair before anything they send counts. The server shows a code (the same one apps use, with the same limits on wrong codes), the device sends it back, receives a token and sends it in every later hello. A made-up token is treated as no token. Hardware pairs as an operator, never as an admin, and an admin can revoke it like any paired device.
- A block that stops sending is spoken by position, for example "Column 1, block 2 stopped responding, between block 1 and block 3".

Still to do:
- USB serial transport.
- Moving the surface's layers and bank to follow blocks that are added or removed while connected.

## Whole-system snapshots (sb-snapshot)

Save the values of chosen parameters across any number of devices, then recall them together. Tested against the mock X32 only.
- A scope limits a snapshot by device and by path prefix, for example only buses. Names and colours are included only if asked for. Meters and triggers are never saved.
- Recall is two steps: plan the changes, speak a summary such as "14 changes: x32-main ch 8, x32-main bus 4", then apply.
- Dangerous parameters (main mute, for one) are never changed by a recall. They are reported by name so the person can confirm them one at a time.
- Snapshots are JSON files, one per name, written so a crash cannot leave half a file.

Available through the sync protocol (snapshot_cmd and snapshot_reply, stored in a snapshots folder beside the server config) and the command line (snapshot list, save, plan, recall, delete NAME). Recall is refused while the performance lock is on. Web screen: Snapshots in the navigation. Not yet done: iPad screens (the iPad core ignores the reply for now). The scene-recall button on the mixer itself is separate and unchanged.

## Guided surface setup (wizard)

The third way to configure, beside the JSON file and the text mapping file. It lives in sb-surface (module wizard) and is a plain state machine, so any client can drive it: ask for the question, show or speak it, pass the answer back.
- Questions are one sentence with numbered options. A wrong answer gets a spoken reason and the same question again. Back and start again both work.
- It covers Mackie Control surfaces (faders, touch, master), Stream Decks and modular control columns. It asks for a preview button only when the surface cannot sense touch.
- It never opens a column to the network unless that is chosen.
- In the command line: setup surface. It ends by printing a text mapping file, or JSON for a column.
- Web: Set up a control surface, on the Devices screen. The server keeps each person's setup in progress and, for an admin, saves the finished mapping in a surfaces folder beside the config. Not done: iPad screen, and describing a layout in plain language (modular section 7, optional idea).
