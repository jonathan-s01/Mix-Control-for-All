// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Behringer X32 / Midas M32 driver over OSC (spec section 7).

mod driver;
pub mod fader_law;
pub mod map;

pub use driver::{X32Driver, X32Info, X32Options};
