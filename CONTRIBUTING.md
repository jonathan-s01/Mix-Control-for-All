# Contributing to Switchboard

Thank you for helping. Accessibility is the core feature of this project, not an extra layer, so a few rules are stricter than in most projects.

## Ground rules

- The specification in spec/switchboard-spec.md is the source of truth. If your change disagrees with it, change one of them on purpose and add a line to spec/decision-log.md.
- Items marked VERIFY in the spec must be confirmed against real hardware or official documentation before code depends on them. If you confirm one, say how in the decision log.
- Every pull request that touches user interface must be tested with at least one screen reader (VoiceOver on iPad is the primary target). Say in the pull request which screen reader, which version, and what you tested.
- Command-line output is plain text: one fact per line, no tables drawn with characters, no colour unless asked for.
- New dependencies must use a permissive license (MIT, Apache-2.0, BSD, ISC, Zlib) or MPL-2.0. Continuous integration checks this with cargo-deny.

## Sign your commits (Developer Certificate of Origin)

This project uses the Developer Certificate of Origin, version 1.1, from developercertificate.org, instead of a contributor license agreement. By adding a Signed-off-by line to each commit you certify that you wrote the change or otherwise have the right to submit it under the project's license.

To add the line, commit with: git commit -s

There is no contributor license agreement, so no single party can ever relicense the project as closed source. You license your contribution under GPL-3.0-or-later with the Switchboard App Store Exception, and documentation or assets under CC BY-SA 4.0.

## Source file headers

Every source file starts with:

SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

## Before you open a pull request

Run these and make sure they pass:

- cargo fmt --all
- cargo clippy --workspace --all-targets -- -D warnings
- cargo test --workspace
