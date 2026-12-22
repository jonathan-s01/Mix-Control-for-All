// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Behringer X32 / Midas M32 driver over OSC (spec section 7), and the Behringer X Air /
//! Midas MR family, which speaks the same OSC dialect with a different address map.

mod driver;
pub mod fader_law;
pub mod map;
pub mod xair;

pub use driver::{X32Driver, X32Info, X32Options};
pub use xair::XAirModel;
