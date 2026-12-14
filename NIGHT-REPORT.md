# Night report, 13 to 14 December 2026

Seven pieces of work are ready to review. Each is on its own branch with a draft pull request. Nothing has been merged, and main has not changed.

Nothing here has been used with a real mixer, Stream Deck, Home Assistant or Companion, and nobody has listened to it with VoiceOver. Only pretend devices were used overnight.

## Start here

1. Try the web version. The Mac already has it open in Projects/Mix-Control-for-All. In Terminal, go to that folder and run: cargo run -p sb-server -- --mock
2. Open http://localhost:8650 in Safari and type the pairing code from Terminal.
3. Follow the VoiceOver checklist in web/README.md.

## Questions for Jonathan

1. Companion: reading its button labels needs a setting called Button Subscriptions API. Companion warns that the setting lets anything on the network press any Companion button, without its PIN lock. Is that acceptable on your network?
2. Nano: when you have time, please repeat the mute and solo test with Lock off.
3. Do you have a Stream Deck to try? If so, which model?

## The web version

Branch m9-web, pull request 6.

What it does: the server now has a web page, so a phone, tablet or computer can control the mixer with nothing to install. It has faders, mute, solo, pan, sends, scenes, meters on request, and typed values.

Tests: 24 unit tests and 61 browser tests pass, including automatic accessibility checks on every kind of screen. All 143 Rust tests pass.

Not checked: VoiceOver, Safari, Firefox, or a real console.

To undo: git revert e0f8e67

## Nano fixes

Branch night-nano-fixes, pull request 2.

What it does: the Buses layer now says buses, has 16 of them, and stops at the last one. The server now also writes down any press that does nothing.

About mute and solo: in the last live test, no mute or solo press seems to have reached the server. Lock was probably on. This comes from reading the log and the code, not from repeating the test.

Tests: all 139 Rust tests pass. One timing test failed once on GitHub's slow Mac and passed when run again. This branch does not touch that code.

Not checked: the Nano itself.

To undo: git revert 9a5f13f

## The server speaks by itself

Branch night-speak, pull request 3.

What it does: the server can speak through the computer's own loudspeaker, including pairing codes. On a Mac, add --speak-command say

Tests: all 143 Rust tests pass. The Mac's say command accepts the text.

Not checked: nobody has listened to it. Linux voices are untried.

To undo: git revert 60f396b

## Home Assistant over a secure connection

Branch night-ha-tls, pull request 4.

What it does: the server can reach Home Assistant over an encrypted connection, including one with a home-made certificate.

Tests: all 140 Rust tests pass at the end of the branch.

A mistake of mine: the first of the two commits does not build by itself. The second fixes it. They must be merged and undone together.

Not checked: a real Home Assistant, or a public certificate.

To undo: git revert f14304c fbdfdfd

## Stream Deck

Branch night-streamdeck, pull request 5.

What it does: a Stream Deck plugged into the server works as a control surface, with large clear key pictures and spoken feedback. Hold the preview key to hear what a key does without pressing it.

Tests: all 144 Rust tests pass. I looked at sample key pictures and they were readable.

Not checked: a real Stream Deck.

To undo: git revert d8f5e0b

## Companion button labels

Branch night-satellite, pull request 7.

What it does: reads Companion's buttons by their own labels and colours, for example Start stream, red, and presses them. A press always goes to the button that was read out, even if someone turns the page. It needs Companion 4.3 or later, and the setting in question 1.

Tests: all 147 Rust tests pass, ten of them new, against a pretend Companion written from Companion's source code.

Not checked: a real Companion. A button that flashes slowly may be announced again and again.

To undo: git revert 52d4729

## iPad app

Branch night-ipad, pull request 8.

What it does: lights, Home Assistant and Companion now have pages in the iPad app. Before, they showed nothing. It also fixes the strip details screen at the largest text size, where Solo was cut off.

Tests: all ten iPad tests pass in the simulator, three of them new. All 138 Rust tests pass.

Not checked: VoiceOver, or a real iPad. At the largest text sizes, the system still shortens two menu values on screen. VoiceOver is given the full text.

To undo: git revert c0eab4e

## What the local model wrote

Nothing that is used. It was given one job, the rules for speaking and reading values on the web page. After 18 minutes it had written no code, so I stopped it and wrote them myself.

## For whoever merges

I merged all seven branches together in a local test copy. Everything passed there: 172 Rust tests, 24 web unit tests, 61 browser tests and the licence check. That copy is on the Mac in Projects/switchboard-night/trial, on the branch night-trial-all. It is not on GitHub. The iPad tests were run on night-ipad alone, not on the combination.

Most clashes are in spec/decision-log.md, spec/verify.md and README.md, where each branch adds text at the same place. Keep both sides. Two entries in spec/verify.md may then have the same number.

Pull requests 2 and 5 clash for real, in three places. The trial copy has the answers.

1. Cargo.lock: keep either side and build again.
2. core/crates/sb-server/src/surfaces.rs: keep the new match on Incoming, and put the logging of presses that did nothing inside its Bytes case.
3. core/crates/sb-surface/src/deck.rs: git does not report this one, but the build fails. Both layers need the new bank field: none for Channels, and 16 with the noun bus for Buses.

## Other things I noticed

1. Some local checks overnight shared one build folder, which could mix code from different branches. I found this at the end. GitHub's own fresh builds pass for every pull request, and I repeated the checks on the iPad branch and the combined copy with separate folders.
2. The settings token_file and cert_file accept any path, so an admin app that can edit the config might point them at other files. I have not checked whether an app can do that, and changed nothing.
3. Pull request 1, the old Companion one, is no longer needed. Jonathan can close it.

## Tidying up later

The extra copies of the project in Projects/switchboard-night can be removed once everything is merged. They take up disk space but do no harm.
