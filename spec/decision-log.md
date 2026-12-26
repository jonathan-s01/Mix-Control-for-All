# Decision log

Every deliberate change from, or addition to, the specification is recorded here, newest last. The first entries are copied from the specification, section 19.

Each entry has a date, the decision, and the reason.

## 2026-12-08: Rust core with UniFFI
Reason: one engine for server, Apple, Android and Windows.

## 2026-12-08: X32 as first driver
Reason: documented OSC, and the owner's target console.

## 2026-12-08: Apple and iPad first
Reason: the owner's daily VoiceOver testing platform.

## 2026-12-08: List-based editing is primary
Reason: naturally accessible; a canvas editor is secondary.

## 2026-12-08: JSON config
Reason: not indentation-sensitive, and schema-validated.

## 2026-12-08: Web client is thin only
Reason: browsers cannot send UDP.

## 2026-12-08: GPL-3.0-or-later with app store exception, DCO, no CLA
Reason: openness is core; modified versions must stay open.

## 2026-12-08: Test hardware is an X32 on latest firmware and an iCON Platform Nano
Reason: the owner's equipment.

## 2026-12-12: Repository is jonathan-s01/Mix-Control-for-All; the app keeps the working name Switchboard
Reason: the owner chose the repository name. Code, crates and docs keep Switchboard until the final name is decided (open question 1).

## 2026-12-12: SPDX identifier uses the AdditionRef- prefix
The source header is `GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception`. Cargo.toml says `GPL-3.0-or-later` because Cargo only accepts standard SPDX identifiers.
Reason: SPDX requires custom exceptions to start with AdditionRef-.

## 2026-12-12: Cargo workspace at the repository root
The spec places crates under core/crates; the workspace manifest is at the root so cargo commands work from the top of the repository.
Reason: simpler for contributors and CI.

## 2026-12-12: Protocol schemas live in one file
spec/protocol/messages.schema.json has one definition per message type, selected by the type field, instead of one file per type.
Reason: shared definitions (values, announcements) are written once. Each type still has its own schema definition, and examples are test fixtures.

## 2026-12-12: Unicode-3.0 allowed in dependency licenses
Reason: it is a permissive license used by core Rust crates such as unicode-ident, and is GPLv3-compatible.

## 2026-12-12: In JSON, a level of off is null
Reason: JSON has no negative infinity. A level parameter whose value is null is off.

## 2026-12-12: Minimum Rust version is 1.88
Reason: current releases of the time crate, which rosc depends on, need Rust 1.88; older ones have a published security advisory.

## 2026-12-12: Spoken dB values keep one decimal place at every size
Spec 5.4 says one decimal place below 10 dB and whole numbers above, but its own example is "minus 12.5 dB". The core keeps one decimal place and drops a trailing ".0" at every size, so "minus 12.5 dB", "0 dB" and "plus 4 dB" all hold. Short form rounds to whole numbers and drops "dB", for example "minus 12".
Reason: matches every example in the spec. Revisit if whole numbers above 10 dB are wanted.

## 2026-12-12: Stepping up from off lands on minus 60 dB
Spec 8.4 leaves this as VERIFY between minus 90 and minus 60. Minus 60 dB is the default; each parameter can override it.
Reason: minus 90 is inaudible and needs many steps to become useful.

## 2026-12-12: Driver trait returns a tree snapshot and exposes current values
`tree()` returns `Arc<ParamTree>` instead of a reference, and drivers have `value(path)`.
Reason: the tree changes at runtime when channels are renamed, and the command-line client needs current values without its own store.

## 2026-12-12: X32 sends and toggles are named for speech
A send level is spoken as "Vocal 1 send to Bus 3 level"; its on switch speaks "send on" or "send off". Mute groups speak "muted" or "unmuted". Solo speaks "soloed" or "not soloed". Colours speak names such as "red" or "blue inverted".
Reason: semantic labels (spec 5.4); "on" is never used for a mute.

## 2026-12-12: The X32 driver detects a lost console by silence
While connected it sends /status every 2 seconds and renews /xremote every 8 seconds. If nothing arrives for 5 seconds the console is lost; it then probes with /info on the 1, 2, 5, 10 second backoff and, on any reply, renews /xremote and re-reads everything.
Reason: the console does not acknowledge /xremote, so a regular probe is needed to notice an unplug.

## 2026-12-12: Meters and discovery are not in M1
Spec 7.4 meters and 7.1 broadcast discovery are deferred; they are not in the M1 acceptance criteria. sb meter says so. Manual IP entry works.

## 2026-12-12: Pairing adds three messages
Spec 14.2 describes pairing but 14.3 has no messages for it. Added: pairing_required (server asks for the code), pair (client sends it), paired (server returns the token and role). The client then gets welcome as usual. Five wrong codes or five minutes end the attempt. The first client ever paired becomes admin; later ones are operators.
Reason: needed to implement 14.2.

## 2026-12-12: Tokens are stored as SHA-256 hashes
clients.json in the server's data folder holds only hashes, and is readable only by its owner on Linux and macOS.
Reason: a copied data folder should not let someone control the console.

## 2026-12-12: Dangerous actions are confirmed by the server
set, nudge and trigger accept confirm_token. A dangerous action without a valid token gets confirm_required with a new token, valid for 3 seconds and for the same parameter and value only. Clients cannot skip this.
Reason: spec 12, enforced in one place so every client behaves the same.

## 2026-12-12: Requests carry a transaction ID and get a direct reply
A set or nudge is answered with a delta to that client carrying its txn; errors and confirm_required carry it too. A trigger is answered with an announcement whose coalesce key is the txn. Other clients get the change in their normal coalesced deltas; the setter does not get it twice.
Reason: clients need to know the result of their own action, and the value the device actually holds after quantizing.

## 2026-12-12: Sets go before bulk reads in the X32 driver
The driver keeps two outgoing queues. Sets, actions and keep-alives go first; queries for a refresh go after.
Reason: during a full refresh (about 2,100 values), a user's change must not wait several seconds.

## 2026-12-12: The config schema validates every load and save, with backups
Saving keeps the previous file in a backups folder (last 50). config_apply, undo and redo from clients answer not_supported until the panel editor in M5.

## 2026-12-12: Speaking the pairing code through the server's own audio is not built yet
The server prints the code with spaces between the digits so screen readers read them one at a time. Local speech output comes later.

## 2026-12-12: The iPad app is a thin client over the Rust core through UniFFI
sb-ffi wraps the sync client with UniFFI 0.33 (proc-macro bindings) and builds an XCFramework. The app gets pages, strip state, spoken values, value entry parsing and stepping from the core. Swift only draws and handles accessibility.
Reason: spec 2 and 4.1, one source of behaviour and wording for every platform.

## 2026-12-12: Auto-panel pages are built in the core
sb-ffi builds the pages: Inputs, Aux and FX, Buses, Matrix, Main, DCAs, Mute groups, then one "Sends to" page per bus. A strip's state comes with its accessibility label and value already worded.
Reason: spec 9.4. Other clients can reuse the same pages later.

## 2026-12-12: Swiping a fader changes it locally first
adjust steps the value in the core's local copy and returns straight away, then sends it in order in the background. VoiceOver reads the new value right after the swipe. The server's reply corrects the value if the console quantised it. Dangerous parameters are refused by adjust and go through the confirmed path instead.
Reason: waiting for a network round trip before VoiceOver reads the value felt slow and could read the old value.

## 2026-12-12: The Scene record is called SceneEntry in the bindings
Reason: Scene clashes with SwiftUI's Scene protocol.

## 2026-12-12: sb-server has a hidden --test-pairing-code flag
It fixes the pairing code so automated UI tests can pair. It prints a warning and is not shown in help.
Reason: UI tests cannot read the server's console.

## 2026-12-12: In the compact strip, double tap opens details
Double tap does not toggle mute, so a stray double tap cannot silence a channel. Mute is a custom action.

## 2026-12-12: Step buttons in the expanded layout are visible to assistive technology
The plus, minus and pan buttons have labels such as "Level up" and "Pan left" and are no longer hidden from VoiceOver.
Reason: Full Keyboard Access and Switch Control users need to reach them. VoiceOver users who want one item per strip use the compact layout.

## 2026-12-12: Section headings and notes use full-contrast text
The default grey section headers failed Xcode's contrast audit. Low-vision users are a first audience.

## 2026-12-12: Meters are keyed by strip and watched with a new meter_watch message
A meter ID is the strip's group path, for example x32-main:ch/01, not a separate parameter in the tree. Clients send meter_watch with the strips they want (an empty list stops). The server keeps meters streaming from a device only while some client watches it, and sends each client at most 10 frames a second carrying the peak since the last frame.
Reason: spec 14.3 lists meters on or off under subscribe, but a subscribe also resends the whole snapshot. A separate message keeps meter requests cheap.

## 2026-12-12: Spoken meters use whole decibels
"Vocal 1, peak minus 18", or "no signal" below -90 dBFS, and "clipping" at -0.5 dBFS or above. The first request takes about a second while levels arrive; meters keep streaming 10 seconds after the last request, so repeats answer at once.

## 2026-12-12: Direct mode runs a private server inside the app
In direct mode (M4) the app starts the engine, the X32 driver and a server bound to 127.0.0.1 on a free port, pairs itself in advance as admin, and connects to it like any other server. A built-in demo console (the mock X32) can stand in for a real one.
Reason: one code path in the app for both modes, so the UI and its accessibility behave the same. The cost, a loopback WebSocket, is small.

## 2026-12-12: Panels live in the config; edits are operations with inverses
sb-panel holds the panel model (panels, pages, sections, controls with bindings and step overrides) and 17 list operations (add, remove, rename and move for each level, set binding, set step). Each operation returns its inverse and a spoken description, such as "Added Lead vocal to Vocals, position 1 of 3." config_apply applies a batch all or nothing, against the current revision only. History is unlimited in a session and the last 200 operations are saved in edit-history.json beside the config.
Reason: spec 9.2. Speaking every edit lets a screen reader user confirm it without re-reading the panel.

## 2026-12-12: Templates are JSON with placeholders and foreach
Templates live in templates/ (CC BY-SA 4.0). They name groups by category, never fixed addresses: ${bus}, ${bus.name}, ${bus.n}, and foreach over categories with an optional limit. Controls whose target the device lacks are left out. Shipped: monitor mix for one musician, front of house basics, meeting room.
Reason: spec 9.5. Tags are not in the parameter model yet, so categories stand in for them.

## 2026-12-12: The performance lock is server-wide and survives restarts
lock takes a PIN (at least 4 characters) and an allow list of parameter IDs, group IDs or panel:ID. While locked, every client's changes outside the list are refused with a spoken reason, and parameters marked lockable are always refused. The PIN is stored as a SHA-256 hash in lock.json, so a kiosk that reboots stays locked. An admin can unlock without the PIN.
Reason: spec 12. A lock that a power cut clears would not protect a service.

## 2026-12-12: Learn mode reports the next change from the device itself
learn on makes the server send learned with the next parameter that changes at the console, then turns off. Changes from other apps do not count.

## 2026-12-12: Surfaces are a pure runtime plus a thin MIDI layer
sb-surface holds the MIDI parser, the profiles and a runtime that takes inputs and parameter changes and returns effects (set, trigger, say, feedback). The server opens ports with midir behind the midi cargo feature, because Linux builds need the ALSA headers. Apps will open ports through the platform (CoreMIDI) and feed the same runtime.
Reason: spec 10 and 4.4. Pure logic can be tested without hardware, and the same code runs on the server and in apps.

## 2026-12-12: Layers and bindings live inside each surface for now
Each surface in the config has its own layers. A binding names a control, or every numbered control with a trailing *, so fader* binds all faders; ${n} and ${nn} in a target are the strip's channel after banking. The number at the end of a control ID is its strip. With no layers, Mackie Control gets Channels (faders, mutes, solos, pans, select speaks the strip, record and global view speak where-am-I, bank and channel buttons) and a latching Buses layer on Flip. The top-level layers and bindings arrays stay reserved.
Reason: spec 10.5. One block per surface is easier to read and edit in a list than cross-references.

## 2026-12-12: Surface behaviour details
A strip whose target does not exist (bus 17 on a 16-bus layer) is silent rather than falling through, so the same fader never jumps between kinds of thing. Encoders speak their new value, since they have no touch. Buttons on confirm-mode parameters need a second press within 3 seconds, counted on the surface. Previews and layer changes interrupt the surface's previous preview and coalesce by surface. Announcements now carry a target, and the server sends surface speech only to the announcer client; a user target reaches every client until users are tied to clients. Surfaces with no touch sensing say so when they connect.
Reason: spec 10.3 to 10.5 and 12.

## 2026-12-12: The Platform Nano is an 8-strip Mackie Control surface
Testing the Nano showed it keeps a current strip among 8, moves its one fader to it, and reports moves as select N plus a touch on fader N. So it is configured with 8 strips: banks move by 8, and the channel buttons are handled by the Nano itself. Knobs and strip buttons are read for all 8 strips whatever the number of faders. The surface remembers the strip last selected or touched and where-am-I names it. A press on a button with no binding says its name and "not used", so a blind user knows the press arrived. A binding may set strip to act on another strip's channel.
Reason: spec 10.6, from hardware testing.

## 2026-12-13: Home Assistant over its WebSocket API, token in a file
sb-driver-ha signs in with a long-lived token, reads get_states, follows state_changed and sets through call_service. Paths are domain/object_id/leaf, for example light/kitchen/brightness. Mapped domains: light (power, brightness unless on/off only), switch, input_boolean, fan, cover (position, open, close, stop), lock, media_player (power, volume, mute), climate (target temperature), input_number, scene, script, sensor and binary_sensor (read only, with words from the device class: a lock sensor that is on is unlocked). Unavailable entities stay listed with no value; jammed or moving locks have no value. Locks, and garage, gate and door covers (except stop), are confirm mode. A refused token stops retries, because Home Assistant bans addresses after repeated failures. The token lives in a file named by token_file, never in config.json, which clients can read. Plain ws only for now; wss is not supported yet.
Reason: spec M7 and section 12. Several edge cases came from a review on Jonathan's Mac.

## 2026-12-13: Art-Net and sACN written in-house, fixtures as channel groups
sb-driver-dmx builds ArtDmx and E1.31 data packets itself rather than using a crate, since both are a few dozen bytes of header. Fixtures are a name, universe, start address and channel names; each channel is a percentage, scaled by a master level and cut by a blackout. Frames go out on change, at most 40 a second, and every second regardless. sACN can go to each universe's multicast group. Overlapping fixtures and out-of-range addresses are refused with the fixtures named.
Reason: spec M7 and 4.4. No fixture library in v1.

## 2026-12-13: Companion is reached over its HTTP remote control API
sb-driver-companion presses buttons with POST /api/location/PAGE/ROW/COLUMN/press and reads variables with GET /api/variable/CONNECTION/NAME/value, or /api/custom-variable/NAME/value for custom ones. Companion offers four ways in:
- HTTP remote control: on by default, needs no login, confirms each press, and reads both kinds of variable. Chosen.
- TCP and UDP commands: the port must be turned on first, and only custom variables can be read.
- The REST API new in 5.1: off by default, needs a token, and covers connections and surfaces rather than buttons and variables.
- Satellite: made for button surfaces. It would push button text and colours as they change, so it is worth another look if polling proves too slow or if button state should be spoken.
Reason: spec M8. It works with no setup in Companion and can tell a press that worked from one that found no button.

## 2026-12-13: Companion buttons and variables are named in the config
The HTTP API cannot list buttons or push changes. So the config lists each button (page, row, column and spoken name) and each variable (connection:name and spoken name), and variables are polled once a second, and straight after a press. A variable that is missing or empty reads "not available". A button can ask for confirmation first. A press that fails is reported and never retried, because pressing twice can do harm.
Reason: spec M8. Companion's grid means nothing without sight of it, so a spoken name is required for every button.

## 2026-12-13: A surface layer can bank across its own things
A layer may have a bank of its own, with a count and a noun. It then keeps its own place, says its own noun ("Buses 9 to 16"), and stops at its own last one. A layer without one uses the bank of the layer below. The built-in Buses layer has 16 buses. A control that falls through to a lower layer uses that layer's bank. Before this, the last live test could reach "Buses, over Channels. Channels 17 to 24", where no strip had anything on it.
Reason: spec 10.5, from hardware testing.

## 2026-12-13: No mute or solo was announced in the last Nano test
The log of the live test has no mute or solo line. The likely cause is that no mute or solo press reached the server:
- Every mute or solo press that arrives is announced and logged, whatever the layer, bank or value. A test now feeds all 16 buttons as the raw messages the Nano sent in the earlier capture.
- A press on a button with no use is logged as "not used", and there is no such line for an unknown button.
- Jonathan said the Nano's Lock may have been on during that test.
This is a conclusion from the log and the code, not a repeat of the test. So the next test can settle it, the server now logs any press that does nothing, with its raw bytes.
Reason: spec 10.6. Still to check on the Nano with Lock off: VERIFY item 17.
## 2026-12-13: The server speaks by running a command
With --speak-command, announcements for the server's own audio are spoken by a command the user names, such as say on a Mac or espeak-ng --stdin on Linux. Text goes to the command's standard input, or in place of {}. No shell runs, and text starting with a hyphen gets a space first, so names from a console can never become commands or options. The announcement engine decides order and what interrupts, and interrupting stops the running command. A command still running after 30 seconds is stopped. It is a command-line option, not part of config.json, because apps can edit the config and must not be able to choose a program to run. Pairing codes are spoken too, digit by digit and twice, which completes spec 14.2.
Reason: spec 13.1 and 14.2. No audio library to build, and each system's own voices work.
## 2026-12-13: Home Assistant over wss
A Home Assistant device may set tls, and cert_file for a home-made certificate. This replaces "plain ws only" in the earlier entry. It uses rustls through tokio-tungstenite, the WebSocket library already in use, with aws-lc-rs for the cryptography; rustls has marked its ring option as deprecated. The computer's own trusted certificates are used, rather than a bundled list, whose licence (CDLA-Permissive-2.0) is not on the allowed list. cargo deny passes. The cost is about 30 more packages and some C code to compile, in the server only: the iPad app does not include this driver.
A certificate in cert_file is accepted if the server sends exactly that one, whatever name it has, and otherwise as an authority. The exact match is needed because certificates made with the usual openssl command are marked as authorities, which rustls refuses from a server. There is no way to turn checking off.
Reason: spec M7 and 14.4. The token controls the whole house, so it must not cross a network in the open.
## 2026-12-13: Stream Decks are control surfaces
A surface's profile can be stream_deck. It uses the same layers, banks, bindings, announcer and preview modifier as MIDI surfaces, but its input arrives as events rather than MIDI bytes. The elgato-streamdeck library (MPL-2.0) talks to it, behind a cargo feature named streamdeck, and its size is read from the device. Keys are named in reading order and spoken by row and column.
A deck cannot feel a finger, so the default layout gives its last key to the preview modifier, and the surface says so when it connects. Key pictures are white on black, and black on yellow when on, with the text as large as fits. The font comes from the system, so none is bundled. A bound Speak button now follows its value's changes, so its key stays right.
A one-row deck such as the Pedal only speaks by default, so a foot cannot mute a channel before someone has chosen that.
Reason: Jonathan asked for direct input from a Stream Deck with accessibility added. Companion's own support for decks has no speech.
## 2026-12-15: Dashboards are a general UI designer, not a fixed fader view
spec/dashboards.md (v0.2) replaces the three-file split with one node-tree model: dashboard, screens, views, containers (stack, grid, flow, canvas, scroll, pager, tabs, layer, group) and a fixed palette of real components. Controls carry their own bindings; sb-panel panels convert to dashboards. Styles are partial, with ordered selector rules and a cascade (borrowed from the accessible iOS keyboard project), plus themes, variables and selection, safe expressions and rules, reusable components, hardware mapping and HUD, kiosk mode. Extensibility in three rungs: compose, formulas, then sandboxed plugins (last). JSON stays (spec 16). Build starts with the sb-ui crate.
Reason: Jonathan wants anyone to rebuild any mixer app or make their own, for audio, lighting, home and MIDI, mapped to hardware, installable on a wall, and 110% accessible.

## 2026-12-15: sb-ui crate holds the dashboard model, themes, expressions and checker
Step 1 of the dashboards build order. Partial styles with ordered selector rules (the newest rule is updated in place, as in the accessible iOS keyboard project), a cascade, ten built-in themes whose text, muted text and outline reach 7 to 1 and every other pair 4.5 to 1 (tested), spoken contrast verdicts rounded down, a safe expression language with variables written in braces (so parameter IDs like x32-main:ch/01/fader need no escaping), the node tree, and a checker whose findings are sentences. Missing labels, duplicate IDs and unreadable expressions are errors; small text, small targets and low contrast are warnings. The built-in traditional faders dashboard passes the checker. No JSON Schema file yet: serde with deny_unknown_fields validates structure, and the schema will be generated once the model settles. Nothing renders it yet.
Reason: spec/dashboards.md section 14, step 1.

## 2026-12-16: Rules run in the core and return effects
sb-ui RuleEngine evaluates node rules each tick. Styles last while the condition holds. Everything else (announce, set variable, go to view, set theme, set parameter) fires once when the condition has held for for_ms, and not again until it has gone false and the cooldown is over. A condition that cannot be read or reads a variable with no value counts as false. The engine changes nothing itself: the app carries out the effects, and set_param goes through the normal safety checks (spec 12), so a rule cannot bypass confirm mode. Rules on repeated nodes run once, not per item. Action shapes: style, announce, set, go_to_view, set_theme, set_param; the checker rejects anything else with a sentence.
Reason: spec/dashboards.md section 6.3; Jonathan wants views and controls to change on any input.

## 2026-12-16: Variables are declared, each with its own reach
Jonathan chose "choose per variable". A dashboard declares its variables (name, spoken label, starting value) with a scope: shared (one value for every screen and surface), screen (default, each screen keeps its own) or client (each device keeps its own across screens). The built-in Traditional faders declares sel.channel as screen. The checker warns about undeclared variables, and errors on duplicates and starting values that are not a number, true or false, or text. Shared variables need the server to hold the value and tell every client; that is not built yet, so shared currently behaves like client.
Reason: spec/dashboards.md section 6.1 and 8, hardware mapping and wall panels.

## 2026-12-16: Shared variables live on the server
New protocol messages var_set (client to server) and vars (server to client, spec/protocol). The server keeps shared variable values in memory (not saved across restarts yet), sends all of them to a client when it subscribes, and sends only changed ones to everyone afterwards. Viewers cannot set them; names cannot hold spaces, braces or colons; values are numbers, true or false, or text. Apps merge them over their own variables for variables declared with scope shared. Screen and client scope stay on the device. Surfaces will set them from the server side next.
Reason: Jonathan chose reach per variable; wall panels and surfaces must follow a shared selection.

## 2026-12-16: Surfaces publish and follow shared variables
A surface config can name a shared variable to publish (set to the channel number when a strip is touched or selected, so screens follow the surface) and one to follow (when it changes, the bank moves to the page holding that channel, announced, and does nothing if the channel is already on the strips, so nothing loops). A binding can also set any shared variable (action set_var, with ${n} for the strip's channel). The server wires both through its shared variable store. This gives the four sync modes in spec/dashboards.md section 8: set neither (independent), publish only (surface leads), follow only (screen leads), both.
Reason: Jonathan wants hardware mapped to the dashboard, independent or synced with the iPad's screen.

## 2026-12-16: Five built-in dashboards
Traditional faders, Focus (one channel, everything, very large), Sends on fader (every input's send to the bus chosen by bus.n), Scenes and cues, and Surface HUD (large readout of the channel a surface publishes). All are ordinary dashboards that pass the checker; copy one to change it. sb-ffi lists them with builtin_dashboards().
Reason: spec/dashboards.md section 10.

## 2026-12-13: The web client is plain JavaScript, built into the server
web holds a page of plain HTML, CSS and JavaScript modules with no framework, no dependencies and no build step. sb-server builds the files in and serves them on the sync port: a request to upgrade to WebSocket goes to the sync server, and anything else gets a file or an error. Only the listed files can be fetched, so no path reaches the disk. Node packages are used for tests only.
Reason: spec M9 and line 66. One address to remember, nothing to install, and nothing to keep up to date.

## 2026-12-13: Other websites cannot connect to the server
A WebSocket request that says it comes from a web page is accepted only if that page came from this server. Apps and sb send no origin and are not affected. The page itself may load only its own files and cannot be put in a frame.
Reason: spec 14.4. Without this, any website open in a browser on the network could try pairing codes. It does not stop a site that points its own name at the server's address (DNS rebinding); there the pairing code, with its five tries, is the protection.

## 2026-12-13: The web client has its own copy of the value rules, checked against the core
Spec 8.3 puts parsing in the core so every platform behaves the same. The web client cannot link the core without WebAssembly and a build step, so js/values.js repeats the rules for speaking, reading and stepping values. A Rust test writes spec/vectors/values.json from the core and fails if it is out of date, and the web tests run every case in it. Other clients that cannot link the core can use the same file.
Reason: spec 8.3. Typing errors are spoken at once, and the copies cannot drift apart unnoticed.

## 2026-12-13: Full strips are the web client's default
Compact strips, the iPad default for screen reader users (spec 8.2), depend on custom actions, which browsers do not have. On the web they need a keyboard, so full strips are the default and compact is a setting. A browser also cannot tell whether a screen reader is running, so speaking aloud is a setting, off at first, rather than automatic (spec 13.3). Home and End do nothing on a level, because one key should not send a channel to full.
Reason: spec 8.2 and 13.3.

## 2026-12-13: A number with no range is refused with "Enter a number."
Before this, typing a wrong value for a number with no range named the largest number a computer can hold, which is 309 digits read aloud. Found while making the shared value cases.
Reason: spec 8.3.
## 2026-12-13: Companion's button labels and colours are read over its Satellite API
A second driver, companion_buttons, follows whole Companion pages. Each button with text is a trigger named after its text, with a read-only state beside it: the background colour in words, and "pressed" while it is held. Colour is how Companion shows that something is on, live or wrong, so this is what a sighted operator sees at a glance.
- It uses Satellite subscriptions, not a pretend button surface. A surface shows whichever page someone last turned to, so a press could land on a different button from the one that was read out. A subscription is tied to a page, row and column.
- The cost is a setting: Button Subscriptions API, under Satellite in Companion's settings, which is off at first. Companion warns that it lets any Satellite client on the network press any button, without its PIN lock. Without it, the driver says what to turn on. It needs Companion 4.3 or later.
- A button with no text is left out, since an empty place and one with only a picture look the same without fetching pictures. Giving it a name in the config shows it. The config can also ask for confirmation.
- Two buttons on a page with the same text also get their row and column. A label that keeps changing, such as a clock, is read as the state and its button is named by its place, so that names stay put.
- Changes are passed on about three times a second at most. A button that goes back and forth between two colours is announced once, as "flashing red and black", and again when it stops (added 2026-12-26; before that, a slow flash was announced at every change).
- The companion driver stays as it is. It needs no setup and is the only one that reads variables.
Reason: spec M8, and Companion's grid means nothing without sight of it.
## 2026-12-13: The iPad app shows devices that are not mixers
Home Assistant, lighting and Companion showed nothing in the iPad app except on a custom panel. The core now gives one page for each top-level group that the strip pages and the scene list do not cover, and the app draws each control as what it is: an adjustable value, a switch, a button, a choice, text or a reading. A control that is alone in its group goes under the page's own title, so a list of plugs is not a list of headings. Groups with several controls get a heading each. With several devices, the app opens on the first one that is a mixer, and switching device opens that device's first page.
Reason: spec 9.4.

## 2026-12-20: Describe mode also covers moved faders and turned knobs

Spec 10.3 had the preview button only for button presses. While the preview button is held, moving a fader or turning an encoder now speaks what the control is (once per control until another is moved) and changes nothing. This makes surfaces without touch sensing fully explorable. Any button can be the describe button through the preview_modifier setting. Not yet built: the same hold-to-describe for on-screen controls in the iPad app.

## 2026-12-20: A mixer in DAW mode is treated as an ordinary Mackie Control surface
No new code. The existing surface runtime already speaks the host side of Mackie Control, which is what a mixer in DAW remote mode expects. DAW mode cannot control the same mixer's own mix, so direct USB control of an SQ would be a separate NRPN driver, not built yet. See docs/daw-mode.md.
Reason: reuse, and honesty about what DAW mode can do.

- 2026-12-22: Wrote spec/modular-av.md linking the modular AV concept to Switchboard. Added crate sb-hardware as the first draft of spec section 11. It reuses sb-surface control and event types and is not yet wired into the surface runtime.
## 2026-12-22: Conditional bindings and text mapping files
A surface binding can carry a condition, `when`, written in the dashboard expression language (variables in braces, for example `{mode} == "show"`). It applies only while true; otherwise the control falls through to the next binding in the layer, then to the layers below. Conditions can read shared variables, `bank.start`, `layer.<id>` and device parameters (`{device:path}`). A condition that fails to parse or evaluate counts as false, and the text mapping reader and spec/config schema report it. The server refreshes surface feedback when shared variables change. Layer-level conditions are not built: put the condition on each binding.
Text mapping files (spec/mappings, crate sb-surface module text) are a plain-text form of a surface config: lines such as `fader* -> param ch/${nn}/fader when {mode} != "locked"`. They read into and write back from the same config as the JSON form, with errors that name the line. A surface in the server config can be `{"mapping_file": "path"}`. Generic MIDI profiles stay JSON only.
Reason: spec/dashboards.md section 8, and a no-code way to share and read mappings aloud. Not tested on real hardware; the logic is tested against the X32 mock tree only.

## 2026-12-22: Feedback rules for surface lights and text
A surface config can list feedback rules: `feedback f1 led {mode} == "show"` and `feedback f1 text Mode {mode}`, each with an optional `when`. Matching rules apply in order and override the profile's own light and text for that control. Parameter changes and shared variable changes refresh controls that have rules. Not tested on a real surface.

## 2026-12-22: Dashboards in the web client are resolved by the server, not compiled to WebAssembly
The open question in spec/dashboards.md was how the browser gets resolved layouts, themes and rules. Chosen: the server resolves, using the same sb-ui code as the apps. A web client sends dash_view (which dashboard, screen and view, its own local variables, the page of each paged repeat, an optional theme) and gets back the resolved tree, what its rules just did, the checker's sentences and an outline (screens, views, theme colours, declared variables). It draws the tree and operates the controls; values on controls still come live from its own copy of the console state.
- Why not WebAssembly: the build needs the wasm target and a bundler or bindgen step, and the compiled file would have to be kept in the repo or built by CI before the server compiles, which the cloud sessions and the Mac do not do today. The browser would also need its own copy of group membership, parameter values and the rule clock, which the server already has. One code path for apps and web means a fix is made once.
- Cost: a layout that depends on a value (a label with a value in it, a rule, a hidden node) changes up to about 0.4 seconds after the value, and rules are checked twice a second, because each is a round trip. Values on controls are not affected. Offline, a page that was already drawn stays drawn but does not update its layout. If a wall panel later needs to work with the server down, compiling sb-ui to WebAssembly is still open, and the tree format would not change.
- New protocol messages dash_list, dash_items, dash_view and dash_resolved (spec/protocol). Dashboard files live in a dashboards folder beside the server's config file and are read on each request, so they reload live. File names are plain names ending in .json; nothing outside the folder can be read.
- The server keeps one rule engine per connection, so hold times and cooldowns carry on between requests. Announcements from rules are spoken by the server to that client. Parameter changes from rules are returned as effects and the web client sends them as ordinary sets, so confirm mode and the lock still apply.
- Duplication to remove later: the server's list of group members for the repeat (inputs, aux and FX, buses, matrix, main, DCAs, mute groups, sends to each bus) copies sb-ffi's auto-panel pages, because sb-server cannot depend on sb-ffi. If they drift, move the page builder into sb-panel.
- Drawing differences from the iPad: faders and knobs are real sliders with step buttons and typed entry, not drag tracks. XY pads are shown as their settings with exact entry. EQ and dynamics graphs were first shown the same way and are now drawn (see the entry on web graphs). Meters are a button that speaks the peak, as on the other web pages. Canvas layouts are drawn as a flow in reading order. Pictures show their name.
- Not built for the web: the editor, kiosk mode, and hardware mapping.
Reason: spec/dashboards.md 14 step 6, and the owner's request for the same layouts, themes and rules in the browser.
- 2026-12-22: Added sb-snapshot (whole-system snapshots across devices, spec/modular-av.md). Not yet exposed through server, CLI or apps.

## 2026-12-22: Surface bindings can follow a dashboard component
A binding `fader1 -> component strip-fader` controls whatever the dashboard node with that ID is bound to right now (its first target, with variables such as the selected channel filled in), so a surface follows a screen's selection with no copy of the mapping. The server reads the dashboards listed under `dashboards` in its config; a variable change refreshes the surface. Only the first target is used, and only the server's surfaces use it (the iPad's direct mode does not load dashboards into the surface yet). Sync between surface and screen: publish and follow already give independent, surface leads, screen leads and both.

## 2026-12-22: Layers can have a condition
A layer takes `when`, like a binding. While it is false the layer is off, even if latched or held, and the surface says "Sends layer unavailable" or "available" when it changes. Conditions are re-read on each input and whenever a parameter or shared variable changes. A layer that is off falls through to the layers below.
- 2026-12-22: Added a guided surface setup wizard (sb-surface wizard module, CLI command setup surface) and snapshot commands over sync (snapshot_cmd, snapshot_reply).


## 2026-12-22: Web dashboard editor and kiosk mode
The iPad app draws real EQ and dynamics graphs (DashGraphs.swift). An earlier line in this log said the iPad shows only placeholders for them; that was wrong and has been corrected. The web client now draws them too (see the entry on web graphs).
- Editor: the file lives on the server, so the editing session does too. The server holds an sb-ui Editor per connection, applies the same operations the apps use (spec/protocol dash_edit and dash_edited), and saves after each change into the dashboards folder. Only admin devices can edit. Built-in dashboards are never edited: "Make my own copy" writes a file first. The outline's spoken rows moved from sb-ffi into sb-ui (outline, kinds, new_node, new_view, new_screen) so the apps and the web say the same words; the apps' behaviour is unchanged.
- A change that leaves the dashboard with errors (for example a control with no label) is kept in the session and can be undone, but is not written to the file, and the spoken answer says "Not saved yet". Warnings do not block saving. The first save of a session copies the old file into dashboards/backups. If the connection drops, unsaved work with errors is lost.
- The web editor edits by form fields and buttons, with a spoken result for each change: label, size, binding, visibility, style, settings, rules, position, adding, moving, duplicating, removing, views, screens, variables and theme. There is no canvas and no drag. Editing the dashboard's own name and selector rules (style rules) is not in the web editor yet.
- Kiosk mode: set up under Settings, Kiosk mode setup. It chooses one dashboard, a first screen and a home view, idle seconds (0 never) and whether to dim, and a PIN of 4 to 12 digits. While on, only that dashboard can be shown (any other address returns to it), navigation is hidden, touch targets are at least 56 points, idle returns to the home view and dims, the first touch on a dim panel only wakes it, and the page asks the browser to keep the screen on where it allows. Leaving needs the PIN. The settings live in the browser (localStorage), and the PIN is stored salted and hashed with a SHA-256 written in the page, because plain http has no crypto.subtle. This keeps people from wandering off by accident; it is not a security boundary, so the device should also be locked to the browser (Guided Access, or the browser's own kiosk mode). The PIN is per browser, so a panel is set up on the panel.
- Not done, by the plan: hardware mapping (another thread).
Reason: spec/dashboards.md 11 and 14 step 6.
- 2026-12-22: Hardware devices must pair (code plus token, operator role) before the server accepts input from them.

## Web EQ and dynamics graphs (2026-12-22)

The web client draws EQ, compressor and gate graphs in dashboards, with the same spoken summary and per-band control as the iPad. The builders for the strip sections, the EQ view and the dynamics view moved from sb-ffi into sb-panel (graphs.rs), so the server and the iPad core share one implementation; the iPad's types and Swift API did not change, sb-ffi wraps them. The server answers a new message pair, dash_graph and dash_graphed, with the view as JSON, and the web draws it as SVG. A graph is one slider (arrow keys move the chosen band's gain and frequency, comma and full stop its width, brackets choose the band, O turns it on or off, Enter types an exact gain), its aria-valuetext is the whole spoken summary, and each band has a details section with ordinary controls, so nothing depends on seeing or dragging the picture. The drawing is hidden from screen readers because the sentence and controls say everything it shows. Colours come from the theme, the off state is a dashed line, and forced colours mode is handled. Tested only against the mock console and with axe, not with a real screen reader.

## Renaming a dashboard and style rules in the web editor (2026-12-22)

Two new editing operations in sb-ui, both undoable and spoken like the others: set_name renames the dashboard (not its file, so links keep working) and remove_style_rule removes one rule from a container by its number. The generated operation schema in spec/ui was regenerated. The web editor's Whole dashboard section has a name field, and a container's panel has a style rules form (every item, a kind, a tag, an ID, a row, a column, every other row or column, or a chessboard) that lists the existing rules in words with a remove button for each. The same choice as the newest rule updates it, as on the iPad. The SwiftUI editor does not use these two operations yet; it needs a Mac build to add them.


## AES70 and generic drivers (2026-12-23)

- AES70 is written here, not taken from a Rust crate. The Rust crates found (aes70-ocp1 and related, MPL-2.0, version 0.1.0 alpha, announced as never checked against the standard or a real device) are young and have an API that changes. The protocol parts a controller needs are small, and writing them means they are tested here against a fake device. Revisit if a crate becomes stable. AES70.js (GPL-2.0) was read only to learn the wire layout; no code was copied.
- One generic crate for OSC, UDP, TCP, HTTP, MQTT and WebSocket, configured by controls in text, instead of a crate per protocol. Reason: most devices of this kind need only "send this text, find the value in that reply", and the descriptions can be shared as profile files. The device entry gained options, controls and profile fields.
- MQTT uses the rumqttc library (Apache-2.0) (TLS added later the same day), rather than a hand written client, because reconnects and packet handling are easy to get wrong.
- The generic HTTP client is hand written and small, with TLS through rustls using the certificate handling already in sb-driver-ha (tls module). The generic crate therefore depends on sb-driver-ha; move that module to a shared crate if more drivers need it. REAPER's built-in profile was deleted because its addresses could not be confirmed from the vendor's documents.driver-ha. Revisit by moving tls.rs somewhere shared.
- A set while a TCP, WebSocket or MQTT link is down fails with a spoken error instead of being queued, because a queued "fire" or "power off" arriving a minute late is worse than an error.

## 2026-12-24: CDLA-Permissive-2.0 is an allowed licence
Reason: the owner chose to allow it when the licence check began to fail. The check rejects webpki-root-certs, a list of web certificates that rustls-platform-verifier uses only in web browser (wasm32) builds, which we do not make. The other option was to limit the check to the platforms we build for. This changes the allowed list described in the Home Assistant encryption entry above; the computer's own trusted certificates are still the ones used.
