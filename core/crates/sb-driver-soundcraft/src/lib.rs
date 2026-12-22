// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Soundcraft Ui12, Ui16 and Ui24R driver over the mixer's WebSocket.
//!
//! Soundcraft has not published a specification. This follows the open source
//! soundcraft-ui-connection library (version 4), which copies what the mixer's own web page
//! does: a WebSocket to port 80 carrying text lines prefixed `3:::`, such as `SETD^i.0.mix^0.5`.
//! On connecting the mixer sends its whole state, so the driver builds the parameter tree from
//! the keys it receives instead of assuming channel counts. Never tried on a real mixer: see the
//! Soundcraft items in spec/verify.md.

mod driver;
pub mod map;

pub use driver::{SoundcraftDriver, SoundcraftOptions};

/// The port the mixer's web server and WebSocket listen on.
pub const DEFAULT_PORT: u16 = 80;
