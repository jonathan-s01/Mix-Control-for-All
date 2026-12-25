# Apple app

The SwiftUI app for iPad (spec section 4.1). It is a thin client: it talks to the Switchboard server, and all parsing, stepping and spoken wording come from the Rust core through UniFFI bindings, so every client says the same thing.

It needs iPadOS 17 or later. It also runs on iPhone, but the layout is designed for iPad first.

## Building

You need a Mac with Xcode, rustup, and XcodeGen (brew install xcodegen).

1. Add the iOS Rust targets once: rustup target add aarch64-apple-ios aarch64-apple-ios-sim
2. From the repository root, build the core and the Swift bindings: tools/build-apple-core.sh
3. Generate the Xcode project: cd apple, then xcodegen generate
4. Open apple/Switchboard.xcodeproj in Xcode, or build from Terminal:
   xcodebuild -project apple/Switchboard.xcodeproj -scheme Switchboard -destination 'platform=iOS Simulator,name=iPad Pro 13-inch (M5)' build

If xcode-select points at the Command Line Tools, set DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer for the script and xcodebuild.

The generated project, bindings and framework are not checked in. Run steps 2 and 3 again after changing the Rust core or project.yml.

## Trying it

Start a server with the fake console on the Mac: cargo run -p sb-server -- --mock

In the simulator, type 127.0.0.1 as the address and select Connect. On a real iPad, use the Mac's address, or pick the server from the list of servers on the network. Type the pairing code the server prints.

## Without a server

Under "Without a server", type the console's address and select Connect to console. The app then talks to the X32 itself, with the Switchboard core built in. Other apps will not see your changes as they happen, so use a server when more than one device controls the desk.

Try the demo console starts a fake X32 inside the app, so you can try everything without a mixer or a server.

## How it works with VoiceOver

- Each page (Inputs, Buses and so on) is a list of strips. The rotor has Channels, Muted channels and Soloed channels.
- In the compact layout, the default with VoiceOver, each strip is one item. Its label is the name and number, and its value is the level, then muted or soloed. Swipe up or down to change the level by one step. The actions rotor has toggle mute, toggle solo, set exact level, coarse step up and down, pan left and right, speak pan, speak meter, open sends, open details, and reset to 0 dB. Double tap opens the details.
- Speak meter reads the strip's peak over the last second, for example "Vocal 1, peak minus 18". The first time takes about a second.
- In the expanded layout, the level, mute, solo, pan and meter are separate items. The plus, minus and pan arrow buttons have labels, so keyboard and switch users can reach them too.
- Main mute and scene recall ask for confirmation. Activate again within 3 seconds, or use the Confirm button.
- Settings has the strip layout, where announcements go, short values, announcing changes made elsewhere, and keeping the screen on.

## Tests

testDemoConsoleWithoutServer needs no server. The other UI tests connect to a local server and run Xcode's accessibility audit on every main screen. The config adds pretend lights, sent only to this Mac, to test a device that is not a mixer. Start the server with a fixed pairing code first:

mkdir -p target/ui-test && cp apple/SwitchboardUITests/server-config.json target/ui-test/config.json

cargo run -p sb-server -- --mock --no-mdns --test-pairing-code 246810 --data-dir target/ui-test

Then run: xcodebuild -project apple/Switchboard.xcodeproj -scheme Switchboard -destination 'platform=iOS Simulator,name=iPad Pro 13-inch (M5)' -test-timeouts-enabled YES test

`-test-timeouts-enabled YES` makes Xcode stop a test that runs past its limit (360 s, set in each test class) and attach a spindump and a screen recording. Without it a test stuck on "App animations complete notification not received" waits 60 s at every step and can run for 20 minutes. It is a time limit, not a retry.

The fixed code is for testing only. Never use it on a shared network.

## Devices that are not mixers

Home Assistant, lighting and Companion get a page for each of their groups, under Pages. Each kind of control is what you would expect: lights are switches, brightness is adjustable, and Companion buttons are buttons. With more than one device, choose between them under Server in the sidebar.

## Custom panels

Under Custom panels in the sidebar, Manage panels makes a panel from a template (monitor mix, front of house, meeting room) or copies the automatic pages. On a panel, an admin device has Edit: each control then has the actions Move up, Move down, Rename and Remove, and each section has "Add a control", where you can pick a strip or move a control on the console to learn it. Undo and Redo are in the toolbar, also Command-Z and Shift-Command-Z.

Lock controls locks every device on the server with a PIN, except the panel you choose. Settings has Test mode, where actions say what they would do without doing it.
