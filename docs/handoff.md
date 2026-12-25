# Handoff

As of 2026-12-25, after the second reliability review and the iPad test fixes (main f213d8d). Overwrite this file at the end of each session.

## Current goal

Build Switchboard, the accessibility-first control app, through the spec (spec/switchboard-spec.md). The owner wants the work to keep going without a fresh approval for work already requested.

## Done (on main)

- Milestones M0 to M8: foundations, X32 driver and mock, server and sync, iPad app, direct mode, custom panels, control surfaces, Home Assistant, DMX, Companion.
- Web client in web, with browser and accessibility tests in CI.
- Dashboards and layouts (sb-ui crate, spec/dashboards.md), layout checker and AI layout guide (docs/ai-layouts).
- AES70 and generic OSC, UDP, TCP, HTTP, MQTT and WebSocket drivers, with profiles in templates/profiles and TLS and PJLink passwords.
- Stream Deck, Companion satellite, speech, and iPad MIDI surfaces.
- Docs setup: AGENTS.md, area guides in apple and web, this handoff, docs/plans.

- iPad devices without a server: several at once, any driver, own controls, pasted device profiles and mappings.
- Reliability review of the above. Fixed: replies that crashed or hung the HTTP driver, MQTT with many topics, PJLink passwords, devices that go silent, sockets left open, layout file names, saved device lists, and pasted profiles losing scale and similar fields.

## In progress elsewhere

- iPad editor for driver options (timeouts, headers, TLS, MQTT user name), then AES70 discovery, in the protocols thread. It holds sb-driver-generic, sb-driver-aes70, DirectDevices.swift and DirectControls.swift.

## Next steps

- Test against a real X32, and any real AES70, MQTT, PJLink or HTTP device; so far everything was tested against pretend ones (spec/verify.md).
- Test the iCON Platform Nano surface for verify item 17.
- Decide whether to delete old branches. Checked by content: night-trial-all, claude/project-thread-wgg487 and m8-companion hold nothing that main lacks, except lines main has since replaced. night-report holds only the overnight report of 14 December. claude/project-thread-kk5w9p and claude/dashboard-editor are fully merged.
- Do not start Android, Windows or TV clients until the owner says so.

## Open questions

- Why did two iPad device tests once take 1107 and 578 seconds? In the first, each step from typing the address onward waited 60 seconds for "App animations complete". Nothing in the app was found to animate there, the Mac was awake, and it did not happen again in 12 single runs, 4 runs of the whole class and 2 full runs. UI tests now have a 6 minute limit; run them with -test-timeouts-enabled YES so that a stuck test stops and leaves a spindump.
- The lowest rows of the iPad sidebar are checked to grow with large text, but not for clipped text at that size.
- Settled on 25 December: the contrast failures in testVariablesInEditor and testOtherScreensAccessibilityAudit came from how the audit ran, not from the app. Contrast now runs as its own pass, and testSidebarAccessibilityAudit checks the sidebar row by row.

## Files touched this session

core/crates/sb-engine, core/crates/sb-ffi/src/dashboard.rs, apple/Switchboard/DashboardStore.swift, DirectControls.swift, DirectDevices.swift, Keychain.swift, apple/SwitchboardUITests, docs/handoff.md.
