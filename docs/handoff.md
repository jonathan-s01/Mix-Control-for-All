# Handoff

As of 2026-12-24, written from the repository on main (aea626b) and the project threads. Overwrite this file at the end of each session.

## Current goal

Build Switchboard, the accessibility-first control app, through the spec (spec/switchboard-spec.md). The owner wants the work to keep going without a fresh approval for work already requested.

## Done (on main)

- Milestones M0 to M8: foundations, X32 driver and mock, server and sync, iPad app, direct mode, custom panels, control surfaces, Home Assistant, DMX, Companion.
- Web client in web, with browser and accessibility tests in CI.
- Dashboards and layouts (sb-ui crate, spec/dashboards.md), layout checker and AI layout guide (docs/ai-layouts).
- AES70 and generic OSC, UDP, TCP, HTTP, MQTT and WebSocket drivers, with profiles in templates/profiles and TLS and PJLink passwords.
- Stream Deck, Companion satellite, speech, and iPad MIDI surfaces.
- Docs setup: AGENTS.md, area guides in apple and web, this handoff, docs/plans.

## In progress elsewhere

- iPad screens for adding and connecting several devices in direct mode, being built by a Mac session on branch claude/project-thread-9f01hp. Swift is uncompiled until that session reports.
- Branches claude/project-thread-kk5w9p and claude/dashboard-editor are fully merged into main (checked with git: no commits ahead of main). They can be deleted.
- Other unmerged branches, checked by git: night-trial-all and claude/project-thread-wgg487 (6 commits each), night-report and m8-companion (1 each). I did not look at what they hold.

## Next steps

- Finish the iPad direct-mode device screens and merge them.
- Decide whether to delete the merged branches and what to do with the four small unmerged ones above.
- Test against a real X32; none of it has been tested on real hardware (spec/verify.md).
- Test the iCON Platform Nano surface for verify item 17.
- Do not start Android, Windows or TV clients until the owner says so.

## Open questions

- Does the owner want to review the iPad and web UIs before the next client work?
- Is testOtherScreensAccessibilityAudit (contrast) still the only failing iPad UI test? testRules was reported failing earlier.
- Are the Apple build commands in apple/README.md still current? They were not run here.

## Files touched this session

AGENTS.md, CLAUDE.md, apple/AGENTS.md, web/AGENTS.md, docs/handoff.md, docs/plans/README.md, docs/overview.md.
