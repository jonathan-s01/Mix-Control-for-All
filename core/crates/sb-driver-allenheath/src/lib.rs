// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Allen and Heath SQ driver: MIDI over a TCP connection to port 51325.
//!
//! Written from Allen and Heath's "SQ MIDI Protocol" document (Issue 5). Parameters are NRPN
//! control changes with a published parameter number table; a "get" request makes the console
//! report one value. The protocol carries no names or colours, so strips are spoken by position
//! ("Input 7"). Never tried on a real SQ: see the SQ items in spec/verify.md. The Qu, Avantis,
//! dLive, GLD and CQ families use the same transport with different tables and are not built.

mod driver;
pub mod map;
pub mod midi;

pub use driver::{SqDriver, SqOptions};

/// The port the SQ listens on for MIDI over TCP.
pub const DEFAULT_PORT: u16 = 51325;
