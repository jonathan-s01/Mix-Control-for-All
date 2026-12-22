// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Deterministic fake devices for tests and demos (spec section 7.5).

pub mod dlive;
pub mod soundcraft;
pub mod sq;
pub mod wing;
pub mod x32;
pub mod xair;

pub use dlive::{MockDlive, MockDliveOptions};
pub use soundcraft::{MockSoundcraft, MockSoundcraftOptions};
pub use sq::{MockSq, MockSqOptions};
pub use wing::{MockWing, MockWingOptions, WingValue};
pub use x32::{MockX32, MockX32Options};
pub use xair::{MockXAir, MockXAirOptions};
