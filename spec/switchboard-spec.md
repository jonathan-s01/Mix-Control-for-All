# Switchboard: Technical Specification v0.2

Working name: Switchboard (rename freely; search-and-replace is safe).
Status: Draft for implementation by an AI coding agent.
License: GPL-3.0-or-later with an app store exception (see section 17).
Date: 2026-12-08

This document is the source of truth. When code and spec disagree, fix one of them deliberately and record it in the decision log (section 19). Items marked VERIFY must be confirmed against real hardware or official docs before code depends on them.

---

## 1. Purpose

An open-source control app that lets anyone, especially blind and low-vision users, operate and configure audio mixers, lighting, home and building automation, MIDI devices, and arbitrary network devices. It must be usable with a screen reader, with no screen reader (spoken output via built-in text-to-speech), by touch, by keyboard, and through physical control surfaces.

It can also run as a dedicated wall or desk touch panel on a cheap tablet, replacing proprietary control panels for installs where lower reliability is acceptable.

## 2. Design principles

1. Accessibility is the core feature, not a layer. Every feature ships only when it works fully with VoiceOver on iPad.
2. Solve it once. Accessibility behaviour lives in shared controls bound to a shared parameter model, never per device.
3. Zero installer skill. A user connects a device and immediately gets a usable panel. Customization is optional, structured as lists, and fully undoable.
4. Speak what matters, when it matters. Announcements are prioritized, throttled, and never block control.
5. Safety in live use. Dangerous actions (main mute, scene recall, SSH commands) support confirmation and locking.
6. Shared core, native UI. All logic is in one Rust core. Platform apps contain only UI and OS integration.
7. Reuse before rebuild. Use existing open-source protocol libraries and projects where they fit.

## 3. Scope

### 3.1 Version 1 (first public release)

- Rust core with parameter model, driver API, announcement engine, sync protocol, config.
- Behringer X32 / Midas M32 driver over OSC.
- Headless server binary for Raspberry Pi (64-bit Raspberry Pi OS) and macOS.
- iPadOS app (SwiftUI), also running on iPhone and Mac with layout adjustments.
- Thin client mode (iPad talks to server) and thick client mode (iPad runs the core and talks to the X32 directly).
- Auto-generated X32 panel: inputs, aux ins, FX returns, buses, matrices, main, DCAs, mute groups, sends, scenes.
- Spoken meters on demand.
- Panel customization as lists, with undo.
- Performance lock and dangerous-action confirmation.
- Text command-line client (section 15) for testing and power use.

### 3.2 Later (designed for now, built later)

- MIDI control surfaces with touch preview and layers (milestone M6).
- Home Assistant, Art-Net, sACN drivers (M7).
- Bitfocus Companion bridge (M8).
- SSH, generic OSC, generic TCP/UDP/HTTP drivers.
- Custom hardware protocol (section 11).
- Web, Android, Windows, Apple TV, Android TV clients (M9).
- Other mixer families (X Air / XR, Allen & Heath, Yamaha, etc.).

### 3.3 Non-goals

- Audio processing or audio streaming. The app controls devices; it does not carry audio.
- Replacing a console's full editor in v1 (EQ curves, dynamics graphs, routing matrices). Expose these as parameters, not graphs.
- Cloud services. Everything runs on the local network.

## 4. Architecture

### 4.1 Components

- Core (Rust library): everything that is not UI.
- Server (Rust binary): the core in server mode plus a WebSocket listener and optional local speech output.
- Apple app (SwiftUI): links the core through UniFFI bindings in an XCFramework.
- Future clients: Android (Kotlin via UniFFI), Windows (C# via uniffi-bindgen-cs, VERIFY maturity), web (plain HTML/JS, thin client only).

### 4.2 Runtime modes

The same core runs in three modes. Mode is a setting, not a build variant.

| Mode | Holds device connections | Serves other clients | Typical use |
|---|---|---|---|
| Server | Yes | Yes | Pi in a rack or wall install |
| Thin client | No | No | Tablets and phones connected to a server |
| Thick client | Yes | Optional | iPad alone with a mixer; laptop as a server |

Rules:
- When a server is present on the network and configured, it owns config and device connections. Thick clients must not connect to the same device as a server unless the user explicitly allows it.
- A thick client with "serve other clients" enabled behaves exactly like a server.
- Web clients are always thin. Browsers cannot send UDP, so they cannot reach the X32 directly.

### 4.3 Rust workspace layout

```
core/
  crates/
    sb-model         Parameter model, values, units, formatting
    sb-driver-api    Driver trait, capabilities, discovery types
    sb-driver-x32    X32/M32 OSC driver
    sb-driver-mock   Deterministic fake devices for tests and demos
    sb-engine        Registry, bindings, layers, mappings, safety, undo
    sb-announce      Announcement engine
    sb-sync          Sync protocol types, WebSocket server and client
    sb-config        Config schema, load, save, migrate, validate
    sb-ffi           UniFFI exports for Swift and Kotlin
    sb-server        Server binary
    sb-cli           Text client (section 15)
apple/               Xcode project, SwiftUI app
spec/                This document, JSON Schemas, protocol examples
tools/               Build scripts, XCFramework packaging
```

### 4.4 Suggested libraries (VERIFY current versions and maintenance status)

- Async runtime: tokio.
- OSC: rosc.
- WebSocket: tokio-tungstenite or axum.
- Serialization: serde, serde_json; ciborium for CBOR.
- Discovery: mdns-sd.
- MIDI (desktop and server): midir. On iOS, Android and Windows, MIDI is provided by the platform layer through a core callback interface (section 10.6).
- Art-Net / sACN (later): an Art-Net crate and the sacn crate, or OLA on the Pi.
- SSH (later): russh.
- FFI: UniFFI.

### 4.5 Platform build notes

- Apple targets: aarch64-apple-ios, aarch64-apple-ios-sim, aarch64-apple-darwin, x86_64-apple-darwin, packaged as an XCFramework.
- tvOS is a tier 3 Rust target and needs nightly plus build-std. VERIFY before starting the TV client. If it is impractical, the tvOS app runs as a thin client written in pure Swift against the sync protocol.
- Core must compile without any OS audio or UI dependencies.

## 5. Parameter model

Everything controllable or readable is a parameter. Controls bind to parameters, never to device addresses.

### 5.1 Parameter ID

Format: `{device_id}:{path}`
- device_id: stable, user-renamable slug, for example `x32-main`.
- path: driver-defined, slash-separated, stable across sessions, for example `ch/01/fader`.

Example: `x32-main:ch/01/fader`.

### 5.2 Parameter definition

| Field | Type | Notes |
|---|---|---|
| id | string | Section 5.1 |
| kind | enum | level, number, toggle, enum, text, trigger, color, meter |
| name | string | Short spoken name, for example "Vocal 1 fader" |
| group | string | Path of the containing group, for example `ch/01` |
| unit | enum | db, percent, hz, ms, pan, none |
| range | min, max | For level and number |
| steps | fine, coarse | Default step sizes in display units, user-overridable |
| options | list | For enum: value and spoken label |
| readonly | bool | |
| dangerous | enum | none, confirm, lockable. See section 12 |
| format | template | How the value is spoken and shown (section 5.4) |
| description | string | Optional longer hint, spoken on request |
| tags | list | For example `mute`, `fader`, `send`, `main` |

Values are typed: number (f64 in display units), bool, enum key, string, color (named palette for the X32), trigger (no value).

Drivers convert between device-native values and display units. Example: the X32 fader float 0.0 to 1.0 becomes dB in the model.

### 5.3 Groups and the parameter tree

Drivers expose a tree of groups. A group has an ID path, a name, a kind (channel, bus, dca, main, scene-list, device), and child groups and parameters. Auto-panels (section 9.4) are built from this tree.

Channel-like groups declare well-known roles so generic UI can find them: `role:fader`, `role:mute`, `role:solo`, `role:pan`, `role:name`, `role:meter`, `role:color`, `role:sends`.

### 5.4 Spoken formatting

- Levels: "minus 12.5 dB", "0 dB", "plus 4 dB", "off" for negative infinity. One decimal place for dB values below 10 in magnitude, whole numbers otherwise. User setting for "short form" (for example "minus 12").
- Toggles: use semantic labels, not on/off. A mute parameter speaks "muted" or "unmuted" even though the X32 stores "on".
- Pan: "centre", "left 30", "right 100".
- Enums: the option's spoken label.
- All strings come from a localization table keyed by ID. English first.

## 6. Driver interface

### 6.1 Responsibilities

A driver:
- discovers devices (optional),
- connects, keeps the connection alive, and reconnects,
- publishes its parameter tree and current values,
- applies set requests,
- reports changes made elsewhere (by the console surface or other apps),
- streams meters when requested,
- reports health.

### 6.2 Trait sketch (Rust, illustrative)

```rust
#[async_trait]
pub trait Driver: Send + Sync {
    fn kind(&self) -> &'static str;              // "x32"
    fn capabilities(&self) -> Capabilities;      // discovery, meters, scenes, ...
    async fn connect(&mut self, cfg: &DeviceConfig, sink: EventSink) -> Result<()>;
    async fn disconnect(&mut self) -> Result<()>;
    fn tree(&self) -> &ParamTree;
    async fn set(&self, id: &ParamPath, value: Value) -> Result<()>;
    async fn trigger(&self, id: &ParamPath) -> Result<()>;
    async fn refresh(&self, scope: RefreshScope) -> Result<()>;
    async fn meters(&self, req: MeterRequest) -> Result<()>;   // start, stop, set rate
}

pub trait DiscoveryProvider {
    async fn discover(&self, timeout: Duration) -> Vec<DiscoveredDevice>;
}
```

EventSink receives: ValueChanged, TreeChanged, MeterFrame, Health(connected, degraded, lost), Log.

### 6.3 Behaviour rules

- set() updates the model optimistically and emits ValueChanged with source = local. If the device later reports a different value, the device wins.
- Drivers must rate-limit outgoing messages to what the device tolerates and coalesce rapid sets to the same parameter (latest value wins).
- Connection loss raises a critical announcement once, then retries with backoff (1 s, 2 s, 5 s, then every 10 s). Reconnection is announced. After reconnect, the driver does a full refresh.
- Drivers never block the engine. All I/O is async.

## 7. X32 / M32 driver

Primary reference: Patrick-Gilles Maillot's unofficial X32/M32 OSC protocol document. Behringer does not publish a complete official spec. Every address and range below is VERIFY against that document and a real console or emulator.

### 7.1 Transport

- OSC over UDP, console port 10023. (X Air / XR mixers use 10024 and a different address map; separate driver later.)
- Subscribe to remote updates by sending `/xremote` at least every 9 seconds. The subscription expires after about 10 seconds.
- Device info: `/info`, `/xinfo`, `/status`.
- Discovery: send `/xinfo` to the broadcast address on port 10023 and collect replies (IP, name, model, firmware). On iOS this needs the multicast networking entitlement (section 13.4). Manual IP entry must always be available.
- The console does not reliably echo a set back to the sender. Treat optimistic local updates as truth until a remote update arrives.
- Bulk initial read: query each needed address, paced (for example 200 to 500 messages per second maximum, tune on hardware), or use `/node` queries for groups. VERIFY the fastest reliable approach.

### 7.2 Fader law (float to dB)

The X32 fader float f in 0.0 to 1.0 maps to dB in four linear segments:

- f >= 0.5: dB = 40f - 30
- 0.25 <= f < 0.5: dB = 80f - 50
- 0.0625 <= f < 0.25: dB = 160f - 70
- 0 < f < 0.0625: dB = 480f - 90
- f = 0: negative infinity (spoken "off")

Inverse for sending:

- dB >= -10: f = (dB + 30) / 40
- -30 <= dB < -10: f = (dB + 50) / 80
- -60 <= dB < -30: f = (dB + 70) / 160
- -90 < dB < -60: f = (dB + 90) / 480

Quantize to 1024 steps: f = round(f × 1023) / 1023. Range: off to +10 dB. Send levels use the same law. Unit tests must cover every segment boundary and round-trip stability.

### 7.3 Address map (v1)

nn = two-digit, zero-padded index. DCAs and mute groups use single digits.

| Group | Count | Fader | On (mute) | Name | Notes |
|---|---|---|---|---|---|
| Input channel | 32 | /ch/nn/mix/fader | /ch/nn/mix/on | /ch/nn/config/name | Pan /ch/nn/mix/pan, colour /ch/nn/config/color |
| Aux in | 8 | /auxin/nn/mix/fader | /auxin/nn/mix/on | /auxin/nn/config/name | |
| FX return | 8 | /fxrtn/nn/mix/fader | /fxrtn/nn/mix/on | /fxrtn/nn/config/name | |
| Mix bus | 16 | /bus/nn/mix/fader | /bus/nn/mix/on | /bus/nn/config/name | |
| Matrix | 6 | /mtx/nn/mix/fader | /mtx/nn/mix/on | /mtx/nn/config/name | |
| Main stereo | 1 | /main/st/mix/fader | /main/st/mix/on | /main/st/config/name | dangerous: confirm on mute |
| Main mono | 1 | /main/m/mix/fader | /main/m/mix/on | /main/m/config/name | |
| DCA | 8 | /dca/n/fader | /dca/n/on | /dca/n/config/name | |
| Mute group | 6 | | /config/mute/n | | value 1 = group engaged |

Sends: `/ch/nn/mix/BB/level` (send level to bus BB, fader law), `/ch/nn/mix/BB/on`. Same pattern for auxin and fxrtn. Bus pairs can be linked on the console; VERIFY how linked sends and pan appear and handle stereo pairs as one logical send in the model.

Mute polarity: `mix/on` = 1 means the channel is passing audio (unmuted). The model exposes a `mute` toggle that is the inverse. Never expose "on" to users.

Pan: float 0.0 to 1.0 maps to left 100 through right 100, 0.5 = centre.

Solo: `/-stat/solosw/NN` with a combined index across channel types (01 to 32 inputs, then aux in, FX returns, buses, matrices, main, mono, DCAs). VERIFY exact index ranges.

Scenes: recall with `/-action/goscene` and an integer index; scene names under `/-show/showfile/scene/NNN/name`. VERIFY. Scene recall is dangerous: confirm by default.

### 7.4 Meters

- Request with `/meters` and a meter bank path (for example `/meters/1` for input channels). The console replies with an OSC blob of little-endian floats at about 50 ms intervals for about 10 seconds; renew to continue. VERIFY bank contents and value scale (expected linear, 1.0 = 0 dBFS).
- Meters stream only while some client needs them (panel visible with meters enabled, or a spoken-meter request).
- The model converts to dBFS and tracks peak hold (default 2 seconds) and clip (any frame at or above -0.5 dBFS, VERIFY threshold).
- "Speak level" reads the peak over the last 1 second, for example "Vocal 1, peak minus 18".

### 7.5 Testing without a console

- sb-driver-mock includes a fake X32 that speaks the same OSC on localhost, implements /xremote expiry, stores values, and can inject remote changes and packet loss. All driver tests run against it in CI.
- Also test against Maillot's X32 emulator where available (VERIFY current availability), then a real console before each release.

## 8. Controls (widgets)

A control is a UI element bound to one or more parameters. Control types are defined once in the core (behaviour, step logic, speech) and rendered natively per platform.

### 8.1 Control types

| Control | Binds to | Screen reader behaviour (VoiceOver) |
|---|---|---|
| Fader | level or number | Adjustable: swipe up/down = one step. Custom actions: fine step, coarse step, set exact value, reset to 0 dB, speak level |
| Knob | number, pan | Same as fader |
| Toggle | toggle | Button with selected state; label speaks the semantic state |
| Button | trigger | Button; dangerous triggers ask for confirmation |
| Selector | enum | Adjustable through options, or a picker |
| Meter | meter | Static text; value read on demand; never announces automatically except clip alerts if enabled |
| Label | text | Static text |
| Scene list | scene group | List of buttons; recall needs confirmation |
| Strip | channel group | See section 8.2 |
| Container | controls | Grouping with a heading; becomes a rotor stop |

### 8.2 Channel strip

Two user-selectable presentations:

1. Compact (default for screen reader users): the whole strip is one element. Label: name and number. Value: fader level, then "muted" if muted. Swipe up/down adjusts the fader. Custom actions: toggle mute, toggle solo, speak meter, pan left, pan right, open sends, open details, set exact level. One swipe per channel makes scanning a 32-channel console fast.
2. Expanded: each part (fader, mute, solo, pan, meter) is its own element. Better for touch and sighted users.

### 8.3 Value entry

Every numeric control supports typing an exact value ("-6", "-6 dB", "off", "centre", "L30"). Parsing is in the core so every platform behaves the same. Invalid input speaks the allowed range.

### 8.4 Step sizes

- Each parameter kind has default fine and coarse steps (level: 0.5 dB fine, 3 dB coarse).
- Users can change the default step per control, per panel, or globally.
- Fader steps snap to the device's resolution and step across negative infinity predictably (stepping down from the lowest dB value goes to off; stepping up from off goes to -90 dB, VERIFY a sensible value, possibly -60 dB).

### 8.5 Bindings

A binding maps a control to a parameter, with optional transforms:
- invert (toggles),
- scale or limit range (for example a fader limited to -20 to 0 dB for a volunteer),
- multi-target (one toggle mutes several channels; state shown as "mixed" if they disagree),
- action sequence (a button that runs several sets and triggers, a macro).

## 9. Panels and programming

### 9.1 Panel model

A panel is an ordered tree: pages, then sections, then controls. Order is the reading order for screen readers. Sighted layout (grid positions, sizes) is optional metadata; when missing, platforms lay out automatically from order.

### 9.2 Editing is list-based

- Primary editor: a list of pages, sections and controls. Every edit is a list operation: add, remove, rename, move up/down, move to section, change binding, change step size.
- "Add control" flow: pick a device, pick a group (searchable by name), pick a parameter, and the control type is suggested from the parameter kind.
- Learn mode: start learn, move something (a console fader, a MIDI control), and the app selects that parameter or control. Announce what was learned.
- Every edit is undoable and redoable without limit within a session. Edit history persists across restarts (last 200 operations).
- Test mode: actions speak what they would do instead of doing it.

### 9.3 Edit permissions

Roles per client: admin (edit config), operator (use panels), viewer (read only). A kiosk device is normally operator.

### 9.4 Auto-panels

When a device connects, the app generates a default panel from its tree. For the X32: pages for Inputs, Aux and FX, Buses, Matrix, Main, DCAs, Mute groups, Scenes, and a Sends page per bus (sends-on-fader view: every input's send to that bus as a strip). Auto-panels update when channel names change. A user can "copy to custom panel" to start editing.

### 9.5 Templates

Shipped templates (JSON) such as "Monitor mix for one musician" (one bus's sends plus the bus master), "Church service", "Meeting room". A template refers to roles and tags, not fixed addresses, so it adapts to the connected device.

## 10. Physical control surfaces and layers

### 10.1 Surface model

A surface is a device with physical controls. Each control has an ID, a type (fader, encoder, button, touch strip, jog), capabilities (touch sensing, motor, LED, display, colour), and a position description (spoken, for example "fader 3, left section").

### 10.2 Events

Every physical control can produce:
- touch (finger on, without moving),
- value (absolute or relative),
- release (finger off),
- press and release for buttons.

### 10.3 Preview

On touch, the engine resolves the binding for the current layer and sends a preview announcement: control name, parameter name, current value. For example: "Fader 3, Vocal 1, minus 6 dB, muted". No value is changed. On buttons without touch sensing, an optional "preview button" modifier (hold it and press any button) speaks without acting.

### 10.4 Announcer device

Each surface is assigned an announcer: a specific client device (for example the user's iPad), any device belonging to the user, or the server's local audio output. Preview and surface announcements route there.

### 10.5 Layers

- Layer stack per surface: a base layer plus overlays.
- Banks: shift a range of controls across channels (channels 1 to 8, 9 to 16, etc.).
- Modifiers: momentary (shift held) and latching.
- Each layer has its own bindings; a control unbound in an overlay falls through to the layer below.
- Layer or bank changes are announced: "Layer 2, aux sends, channels 9 to 16".
- A "where am I" action (bindable to any button or gesture) speaks the active layers and bank.
- Feedback: when a bound parameter changes, the surface output updates (motor position, LED, display text). While a control is touched, motor feedback for that control is suppressed to avoid fighting the user.
- Echo suppression: values received from a surface are not sent back to the same surface control.

### 10.6 MIDI

- Generic MIDI: CC, note, pitch bend, program change, 14-bit CC, NRPN. Learn mode supported.
- Mackie Control / HUI profile: fader touch arrives as note-on messages, fader position as per-channel pitch bend, plus scribble strips and LEDs. VERIFY exact messages against device docs. The reference test device is the iCON Platform Nano (one touch-sensitive motorized fader, 4 + 1 push encoders, mute/solo/record buttons, bank and track buttons, jog wheel, backlit LCD, Mackie Control and HUI). Because it has one fader, its default X32 profile banks one channel at a time, with bank buttons moving 8. Test its MC mode first; VERIFY its touch, LCD and encoder messages with a MIDI monitor and the iCON manual. A multi-fader surface (for example a Behringer X-Touch) is a later test target for 8-fader banks.
- Platform MIDI access: the core defines a MidiPort callback interface; each platform implements it (CoreMIDI on Apple, android.media.midi, Windows MIDI Services). The server uses midir.
- Surfaces without touch sensing: preview only by modifier, and document this in the UI when the surface is added.

## 11. Custom hardware protocol (placeholder)

Requirements only; the full spec is written before any firmware.
- Transport: USB CDC serial and TCP. Messages CBOR-encoded, length-prefixed.
- On connect, the device sends a descriptor: model, firmware, controls with type, capabilities, position names.
- Touch is mandatory on every fader, knob and button.
- Host to device: feedback (motor, LED, colour, display text), haptic pulses if supported.
- Versioned; unknown message types are ignored.
- MIDI 2.0 Property Exchange remains an alternative; reassess when the spec is written.

## 12. Safety

- Dangerous parameters and actions have a mode:
  - confirm: needs a second activation within 3 seconds, or a confirmation dialog. Spoken: "Main mute. Activate again to confirm."
  - lockable: blocked while performance lock is on.
- Performance lock: per device or panel. Only controls on an allow-list work. Unlock with a PIN or a deliberate gesture configured by the admin.
- Defaults for the X32: main stereo mute = confirm, scene recall = confirm, DCA and mute group = none.
- SSH commands are always confirm unless the admin changes them.

## 13. Announcement engine

### 13.1 Announcement record

```
{ text, priority, category, target, interrupt, coalesce_key, ttl_ms }
```
- priority: critical, high, normal, low.
- category: safety, connection, action, preview, value, meter, layer, info.
- target: a specific client, a user's devices, server audio, or all.

### 13.2 Rules

- Higher priority interrupts lower. Equal priority queues, except items with the same coalesce key, where the newest replaces the queued one.
- Continuous value changes (fader drag, encoder spin, motor moves from the console): speak at most every 300 ms while moving, then the final value 250 ms after movement stops. Both numbers are user settings.
- Remote changes (someone else moves a fader) are silent by default; user can enable for watched parameters ("tell me if the main mix changes").
- Clip alerts: off by default, per channel opt-in, rate-limited to one per channel per 5 seconds.
- ttl: drop announcements that are stale before they can be spoken.
- Verbosity: low (values only), medium (name and value), high (name, value, and hints). Default medium.

### 13.3 Output routing per device

- Screen reader running: send to the screen reader (iOS: AccessibilityNotification.Announcement with announcement priority; Android: announceForAccessibility or live regions; Windows: UIA notification events; web: aria-live regions).
- No screen reader running, and speech enabled for the device: speak with built-in text-to-speech (AVSpeechSynthesizer, Android TextToSpeech, Windows OneCore). Voice and rate are settings.
- Admin setting per device: auto, screen reader only, built-in speech only, silent.
- Optional earcons (short sounds) for state changes such as mute and clip. Later milestone.

### 13.4 iOS specifics

- Use accessibilityAdjustableAction, accessibilityActions (custom actions), accessibilityRotor for "Channels", "Muted channels", "Sections", accessibilityValue, and accessibility representation where custom drawing is used.
- Minimum iPadOS version: 17, for announcement priority support. VERIFY APIs used against the current SDK.
- Local network: NSLocalNetworkUsageDescription and NSBonjourServices for `_switchboard._tcp`.
- Broadcast or multicast (X32 discovery, sACN, Art-Net broadcast) needs Apple's multicast networking entitlement, which must be requested from Apple. Until granted, discovery uses mDNS for servers and manual IP for consoles.
- Kiosk: Guided Access, or Single App Mode through MDM. Keep the screen awake while a panel is open (setting).
- Full Keyboard Access and hardware keyboard shortcuts for every action.

## 14. Sync protocol

### 14.1 Transport

- WebSocket over TCP, default port 8650 (configurable). mDNS service `_switchboard._tcp`.
- JSON text frames for v1. Meter frames may use binary CBOR frames later.
- Optional TLS (wss) with a self-signed certificate pinned at pairing. v1 can ship without TLS on trusted LANs, with this stated in the docs.
- Protocol version in every hello; server rejects incompatible major versions with a clear, spoken error.

### 14.2 Pairing and auth

- First connection: the server shows, and speaks through its own audio if available, a 6-digit pairing code. The client enters it. The server returns a long-lived client token tied to a role.
- Admin can list, rename and revoke clients.
- Note in docs: the X32 itself has no OSC authentication; anyone on the network can control it.

### 14.3 Messages

Client to server:

| type | fields | purpose |
|---|---|---|
| hello | protocol, client_id, device_name, token, caps | caps: screen_reader_active, tts_available, platform |
| subscribe | scopes | for example device IDs, panel IDs, meters on/off |
| set | param, value, txn | change a value |
| nudge | param, steps | relative change by fine or coarse steps |
| trigger | param or action, confirm_token | |
| preview | param | ask for a preview announcement |
| where_am_i | surface or panel | |
| config_get | | |
| config_apply | ops, base_rev | list of edit operations |
| undo / redo | | |
| caps_update | caps | screen reader turned on or off |

Server to client:

| type | fields | purpose |
|---|---|---|
| welcome | server_id, protocol, role, config_rev | |
| snapshot | devices, trees, values, config | full state after subscribe |
| delta | changes: list of param, value, source, ts | value updates |
| meters | frames | throttled, droppable |
| announce | announcement record | client speaks or forwards to screen reader |
| confirm_required | action, confirm_token, text | dangerous action handshake |
| config_changed | rev, ops | |
| health | device, state | |
| error | code, message | message is speakable |

### 14.4 Rules

- Deltas are coalesced per parameter at up to 30 updates per second per client. Meters are separate and dropped first under load.
- config_apply with a stale base_rev is rejected; the client refetches and retries. Server is the single writer.
- Every message type has a JSON Schema in spec/protocol/, and example messages used as test fixtures.

## 15. Text command-line client (sb-cli)

A line-based client that connects to a server or runs the core locally. Purpose: fully accessible testing from a terminal from day one, and scripting.

Examples:
```
sb connect 192.168.1.50
sb ls x32-main:ch
sb get x32-main:ch/01/fader
sb set x32-main:ch/01/fader -6
sb mute x32-main:ch/01
sb watch x32-main:main/st
sb meter x32-main:ch/01
sb scenes x32-main
```
Output is plain text, one fact per line, no tables drawn with characters, no colour codes unless requested.

## 16. Config

- Format: JSON, pretty-printed with stable key order so diffs are readable. JSON over YAML because indentation-sensitive formats are harder to edit by ear and easier to break.
- Validated against a JSON Schema in spec/config/. Versioned with automatic migrations.
- Contents: devices, panels, surfaces, layers, bindings, users and roles, announcement settings, safety settings.
- Location: server data directory; thick clients store their own when no server is configured.
- The app is the primary editor. Hand or AI edits are supported; the server reloads on file change and reports validation errors as speakable messages.
- Backups: automatic snapshot before every config_apply batch, last 50 kept.

## 17. Licensing and project

- License: GPL-3.0-or-later for all project code, with an additional permission under GPLv3 section 7 that allows distribution through app stores (Apple App Store, Google Play, Microsoft Store) whose terms add usage restrictions. Openness is a core goal: every distributed modified version must ship its source under the same terms.
- Exception text lives in LICENSE-EXCEPTION.md and is referenced from every source file header (SPDX: `GPL-3.0-or-later WITH Switchboard-AppStore-exception`, custom identifier). Have the final wording reviewed before the first release; VERIFY against existing examples of GPLv3 app store exceptions.
- The exception covers only code whose copyright holders granted it. Therefore: no third-party GPL code without the same exception may be linked into the apps. Dependencies must be permissive (MIT, Apache-2.0, BSD, ISC, Zlib) or MPL-2.0, which are all GPLv3-compatible. CI runs cargo-deny (and the equivalent for Swift and Kotlin packages) to block other licenses.
- Contributions: Developer Certificate of Origin (signed-off commits). No CLA, so no single party can ever relicense the project as closed source. Contributors license their work under the same GPL plus exception.
- Network use: the server is normally distributed on a Pi or as a download, which already triggers GPL source obligations. If later you want to cover modified servers offered as a hosted service without distribution, the server crate can move to AGPL-3.0-or-later; decide before outside contributions start, because relicensing later needs every contributor's agreement.
- Project assets (docs, templates, icons): CC BY-SA 4.0.
- Companion bridge talks to Companion over its network APIs, so Companion module licenses do not mix into this codebase.
- Repo includes: CONTRIBUTING (accessibility testing is required for UI PRs), CODE_OF_CONDUCT, an accessibility statement, and issue templates that ask for screen reader and version.

## 18. Milestones and acceptance criteria

Each milestone is done only when its criteria pass, including VoiceOver testing by a blind user where UI is involved.

M0. Repo and foundations
- Workspace builds on macOS and Linux (Pi) in CI. Lint, format, unit tests run on every push.
- Spec, schemas and decision log committed.

M1. Core and X32 driver
- Parameter model, fader law with full unit tests.
- X32 driver connects, keeps /xremote alive, loads all v1 parameters, applies sets, receives remote changes, reconnects after the console is unplugged and replugged.
- Mock X32 in CI covers all of the above.
- sb-cli can list, get, set, mute, watch against the mock and a real console.

M2. Server and sync protocol
- Server runs on a Pi, advertises over mDNS, pairs clients, serves snapshot and deltas.
- Two sb-cli clients see each other's changes within 100 ms on a LAN.
- Announcement engine produces announcements with correct priority, throttling and coalescing (unit tested with a virtual clock).

M3. iPad thin client
- Pair with server, auto-panel for the X32, compact and expanded strips, sends-on-fader pages, scenes with confirmation, spoken meters on demand, typed value entry, fine and coarse steps.
- Every screen passes a VoiceOver checklist: every element labelled, logical order, rotors work, no unlabelled buttons, all actions reachable without drag gestures, works with Full Keyboard Access, Dynamic Type at largest sizes, Bold Text, Increase Contrast, Reduce Motion.
- Speech works with VoiceOver off (built-in TTS mode).

M4. iPad thick client
- Core embedded via XCFramework; iPad connects directly to the X32 without a server. Same UI.

M5. Customization
- List-based panel editor, learn mode from console moves, undo/redo, templates, performance lock, roles.

M6. Physical surfaces
- Generic MIDI and Mackie Control profile, layers, banks, modifiers, preview on touch through the announcer device, motor and LED feedback, where-am-I.

M7. More drivers
- Home Assistant (WebSocket API with long-lived token: get states, subscribe to entity changes, call services; entities map to parameters by domain).
- Art-Net and sACN output (universes, channels, fixtures as simple channel groups; no fixture library in v1).

M8. Companion bridge
- Run Companion alongside the server; expose its buttons as triggers and its variables as read-only parameters. VERIFY which Companion APIs fit best.

M9. Other platforms
- Web thin client, then Android (Compose), then Windows (WPF, test NVDA and JAWS slider and list behaviour first), then TV clients.

## 19. Decision log

| Date | Decision | Reason |
|---|---|---|
| 2026-12-08 | Rust core with UniFFI | One engine for server, Apple, Android, Windows |
| 2026-12-08 | X32 as first driver | Documented OSC, owner's target console |
| 2026-12-08 | Apple/iPad first | Owner's daily VoiceOver testing platform |
| 2026-12-08 | List-based editing primary | Naturally accessible; canvas is secondary |
| 2026-12-08 | JSON config | Not indentation-sensitive; schema-validated |
| 2026-12-08 | Web client thin only | Browsers cannot send UDP |
| 2026-12-08 | GPL-3.0-or-later with app store exception, DCO, no CLA | Openness is core; modified versions must stay open |
| 2026-12-08 | Test hardware: X32 on latest firmware, iCON Platform Nano | Owner's equipment |

## 20. Open questions

1. Final project name.
2. Minimum iPadOS version: 17, or newer to use newer accessibility APIs?
3. Should remote-change announcements for watched parameters be in v1 or later?
4. AGPL for the server crate: yes or no (decide before outside contributions).

## 21. Test hardware

- Mixer: Behringer X32 on the latest firmware. Sources disagree on the current version (v4.13 and v4.15 both reported in 2026), so the driver reads the version from /info at connect, logs it, and tests record it. The driver must not hard-code a version. Behringer also sells an X32 V2 (MKII) said to be fully compatible; treat it as the same protocol until tested.
- Surface: iCON Platform Nano (Mackie Control mode).
