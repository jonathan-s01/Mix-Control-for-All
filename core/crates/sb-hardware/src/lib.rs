// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The custom hardware protocol (spec 11), shaped by the modular control surface in the
//! modular AV and control system concept (sections 6.1 to 6.5 there).
//!
//! A device says what it is with a [`Descriptor`], then sends touch, value and button events
//! and receives feedback. Messages are CBOR with a four byte length in front ([`frame`]).
//! Unknown message types are ignored so old hosts work with new devices. A [`Liveness`]
//! tracker turns missing heartbeats into faults named by physical position.
//!
//! A device must pair before the server accepts anything from it: `Host::PairRequired`, then
//! `Device::Pair` with the code shown at the server, then `Host::Paired` with a token to send in
//! every later `Device::Hello`.
//!
//! Nothing here has been tried against real hardware: no block exists yet. Every wire detail
//! is a draft listed in spec/verify.md.

pub mod descriptor;
pub mod frame;
pub mod liveness;
pub mod message;
pub mod session;

pub use descriptor::{BlockDesc, ControlDesc, ControlType, Descriptor, DescriptorError, PROTOCOL_VERSION};
pub use frame::{Decoder, FrameError, encode};
pub use liveness::{Fault, Liveness};
pub use message::{Device, Host, WireInput, WireOut};
pub use session::{Output, SILENT_MS, Session};

#[cfg(test)]
mod tests;
