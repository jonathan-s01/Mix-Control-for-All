# Agent guide

Read this first if you are an AI coding session (or a new human) working in this repository. Keep it short and current; update it when something here stops being true.

## What this is

Switchboard (working name; the repo is Mix Control for All) is an open-source, accessibility-first control app for audio mixers (Behringer X32 / Midas M32 first), lighting, Home Assistant, MIDI and other network devices. See docs/overview.md for the big picture.

## Who it is for

The owner, Jonathan, is blind or low vision and uses a screen reader. The app must work for anyone, with the screen reader experience first.

- Never ask him to identify things by printed labels on hardware or by how something looks. Describe things by function, position or sound.
- Keep messages, docs and issue text screen-reader friendly: plain sentences, no ASCII art, no tables that depend on layout, no emoji used as meaning.
- Accessibility is a requirement, not polish. See ACCESSIBILITY.md. A UI feature is not done until it works with VoiceOver, supports Dynamic Type, and has every action reachable without drag gestures.

## Where to look

- spec/switchboard-spec.md: the specification (v0.2). Source of truth.
- spec/decision-log.md: every deliberate deviation from the spec. Add an entry when you deviate.
- spec/verify.md: things guessed or unverified against real hardware (VERIFY items). Flag new guesses there; never present a guess as fact.
- spec/config, spec/protocol: JSON Schemas and examples for config and sync protocol.
- spec/generic-drivers.md: the AES70 driver and the generic OSC, UDP, TCP, HTTP, MQTT and WebSocket drivers, with how to write a device profile (templates/profiles).
- spec/modular-av.md: how this fits the modular AV concept repo, and the hardware protocol crate sb-hardware.
- spec/dashboards.md (when present): design for the customizable dashboard and theme designer.
- core/crates: Rust workspace, one crate per job (model, drivers sb-driver-*, engine, server, sync, surface, panel, announce, ffi, cli). Spec section 4.3 lists them.
- apple: SwiftUI iPad/iPhone app (see apple/README.md). Thin client over the Rust core.
- web: web thin client, on the m9-web branch until merged.
- templates: panel templates. tools: build scripts.
- docs/overview.md: project overview and status.
- docs/ai-layouts: guide and examples for having an AI write a layout file. Check a file with: sb check-layout FILE. List a device's parameters for the AI with: sb params.

## Architecture in one paragraph

A Rust core holds device connections (drivers), a model of parameters, an announcement/speech engine, and a server that syncs state to thin clients. The iPad app (SwiftUI) can also run direct mode using the core through sb-ffi. Clients, control surfaces (MIDI, Stream Deck) and automation all go through the same model.

## Build and test

- Rust: cargo build --workspace; cargo test --workspace; cargo clippy --workspace. Linux needs libudev-dev (hidapi). Try without hardware: cargo run -p sb-cli -- --mock, or cargo run -p sb-server -- --mock.
- Swift only builds on Jonathan's Mac. The cloud container cannot compile it. Swift changes must be built and tested on the Mac (a Remote Control session or the Mac "local model" session, project at ~/Projects/Mix-Control-for-All; Xcode at /Applications/Xcode.app, so set DEVELOPER_DIR; xcodegen generates the project; simulator "iPad Pro 13-inch (M5)"). UI tests need: sb-server --mock --no-mdns --test-pairing-code 246810. Say clearly when Swift code is uncompiled.
- The Mac's Rust is newer than the cloud's, so run clippy there too.
- Apple audit lessons: opaque listRowBackground in sidebar rows; Color(uiColor: .label) not .primary in list headers; plain Text rather than SF Symbol Labels in sidebar rows; no LabeledContent for values; list rows rather than toolbar buttons.

## Workflow rules

- Merge straight to main. Jonathan has approved this; do not open a PR and wait, and do not ask before merging. Run the checks first and make sure CI is green. If you use a branch, fast-forward or merge it into main yourself.
- Commit and push when work is done without asking.
- Every commit needs a DCO sign-off (git commit -s, Signed-off-by line) and, when AI wrote it, a Co-Authored-By line. Commits are authored as jonathan-s01 with the noreply address.
- Other threads may be working on other branches at the same time (for example the dashboards editor on claude/project-thread-kk5w9p). Fetch before starting and keep to your own area to avoid conflicts.
- Do not start Android, Windows or TV clients until Jonathan says to; he wants to review the iPad and web UIs first.
- Nothing is tested against a real X32 yet; everything uses the mock. Do not claim otherwise.

## Project memory

Decisions and build progress also live in the Claude project memory (switchboard-build notes), which is outside the repo. The repo is the durable record; put lasting decisions in spec/decision-log.md.
