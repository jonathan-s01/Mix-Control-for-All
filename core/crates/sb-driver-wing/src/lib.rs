// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Behringer WING driver over OSC on UDP port 2223.
//!
//! Written from Behringer's "WING Remote Protocols" document (Patrick-Gilles Maillot, version
//! 3.0.5) and the property list in the libwing project. Unlike the X32, the WING speaks real
//! units: faders in dB from -144 (off) to +10, pan from -100 to +100, mutes as 0 and 1.
//! A query is an address with no arguments; the reply carries the text form, the raw 0 to 1
//! value and the real value. `/*S` subscribes to changes and must be renewed every 10 seconds.
//! Never tried on a real WING: see the WING items in spec/verify.md.

mod driver;
pub mod map;

pub use driver::{WingDriver, WingInfo, WingOptions};
/// The port the WING listens on for OSC.
pub const DEFAULT_PORT: u16 = 2223;
