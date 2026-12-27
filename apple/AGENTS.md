# Apple app rules

SwiftUI iPad and iPhone thin client over the Rust core (through sb-ffi). Full build steps are in apple/README.md.

## Build and test

- Swift only builds on a Mac with Xcode. If xcode-select points at the Command Line Tools, set DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer.
- tools/build-apple-core.sh builds the core and bindings; cd apple && xcodegen generate makes the project. Rerun both after changing the Rust core or project.yml.
- Build: xcodebuild -project apple/Switchboard.xcodeproj -scheme Switchboard -destination 'platform=iOS Simulator,name=iPad Pro 13-inch (M5)' build
- UI tests need a server: sb-server --mock --no-mdns --test-pairing-code 246810. Use your own fresh server on a free port and pass it with TEST_RUNNER_SWITCHBOARD_TEST_ADDRESS, because an old server on 8650 pollutes results.
- The Mac's Rust is newer than CI's: run cargo clippy there too.
- Run the UI tests with -test-timeouts-enabled YES, so a stuck test stops after 360 s with a spindump instead of waiting for many minutes (see README).
- testRules was reported failing earlier and may be fixed; check.

## Audit lessons (Xcode accessibility audits)

- Give sidebar rows an opaque listRowBackground.
- Use Color(uiColor: .label), not .primary, in list headers.
- Use plain Text in sidebar rows, not SF Symbol Labels (flagged as clipped).
- Do not use LabeledContent for values (grey); use ValueRow.
- Use list rows, not toolbar buttons (they fail Dynamic Type).
- Menu pickers shorten long values at the largest text sizes ("Compact, o...tem per strip"). Use .pickerStyle(.inline) in its own Section with a SectionHeader for a few choices, and ChoiceLink for long or user-named ones. Do not use .pickerStyle(.navigationLink): it draws the value in grey and fails contrast.
