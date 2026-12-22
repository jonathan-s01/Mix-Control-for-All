// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Allen and Heath dLive driver, from the "dLive MIDI Over TCP Protocol" (firmware V1.9 and
//! later). MIDI travels over a TCP connection to port 51325. Mock-tested only; open points are
//! in spec/verify.md (items DL1 and onwards).

mod driver;
mod map;
mod proto;

pub use driver::{DliveDriver, DliveOptions};
pub use map::{Layout, db_from_wire, db_to_wire};
pub use proto::{Get, Msg, Parser, encode_get, encode_msg};

/// The dLive's unencrypted MIDI port.
pub const DEFAULT_PORT: u16 = 51325;
