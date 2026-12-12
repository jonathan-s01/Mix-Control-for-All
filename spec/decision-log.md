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
