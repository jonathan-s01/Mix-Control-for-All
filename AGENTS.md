# Agent guide

## What this is

Switchboard (working name; the repo is Mix Control for All) is an open-source, accessibility-first control app for audio mixers (Behringer X32 and Midas M32 first), lighting, Home Assistant, MIDI and other network devices. It has a Rust core in core/crates, a SwiftUI iPad and iPhone app in apple, and a web client in web. Overview: docs/overview.md.

## Build and test

Rust, from the repo root (the same steps as .github/workflows/ci.yml):
- cargo fmt --all --check
- cargo clippy --workspace --all-targets --all-features
- cargo test --workspace --all-features
- Try without hardware: cargo run -p sb-server -- --mock
- Linux needs libasound2-dev and libudev-dev.

Web and Apple commands are in web/AGENTS.md and apple/AGENTS.md. Swift cannot be built in the Linux cloud container; say clearly when Swift code is uncompiled.

## Always-on rules

- Accessibility is a requirement. A UI feature is not done until it works with VoiceOver, supports Dynamic Type, and every action is reachable without drag gestures. See ACCESSIBILITY.md.
- Keep docs, messages and issue text screen-reader friendly: plain sentences, no ASCII art, no layout-dependent tables, no emoji as meaning.
- Never describe hardware by printed labels or looks. Use function, position or sound.
- Nothing is tested against a real X32 yet; everything uses the mock. Do not claim otherwise. Record guesses in spec/verify.md.
- Every commit needs a DCO sign-off (git commit -s) and, when Claude wrote or helped write it, a Co-Authored-By line crediting Claude.
- Do not start Android, Windows or TV clients until the owner says so.
- Other branches are worked on at the same time. Fetch first and stay in your own area.

## Where things are

- Full spec: spec/README.md (index); spec/switchboard-spec.md is v0.2, the source of truth.
- Decisions: spec/decision-log.md (dated, with reasons). Add an entry when you deviate from the spec or settle a design question.
- Current work: docs/handoff.md
- Plans: docs/plans/
- Unconfirmed hardware details: spec/verify.md
- Drivers and profiles: spec/generic-drivers.md, templates/profiles
- Dashboards design: spec/dashboards.md
- AI-written layouts, mappings and device profiles: docs/ai-layouts, docs/ai-mappings, docs/ai-profiles (each README is the guide to give an AI). Check a file with sb check-layout, sb check-mapping or sb check-profile FILE; list a device's parameters with sb params.

## Working rules

- Before any medium or large change that the owner has not already asked for, write a plan to docs/plans/<short-name>.md and wait for approval. Work the owner has already asked for does not need a second approval.
- When a design decision is settled, add a dated entry with the reason to spec/decision-log.md.
- At the end of a session, or when asked for a handoff, overwrite docs/handoff.md with: current goal, done, in progress, next steps, open questions, files touched.
- After a change, run the relevant tests or build and report the result before saying the work is done.
- Never invent facts about this project. If something is unknown, ask.
- Never put account, credential, token or personal-workflow rules in this file or any project file.
