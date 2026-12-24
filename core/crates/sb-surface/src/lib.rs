// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Physical control surfaces (spec 10): MIDI parsing, the generic MIDI and Mackie Control
//! profiles, and the surface runtime with layers, banks, modifiers, preview on touch, motor and
//! LED feedback, echo suppression and where-am-I.

pub mod config;
mod deck;
pub mod midi;
pub mod profile;
mod report;
mod runtime;
pub mod text;
pub mod wizard;

pub use config::{
    Action, Announcer, BankConfig, ControlKind, FeedbackRule, HardwareControl, LayerConfig, LayerMode, ProfileConfig,
    SurfaceBinding, SurfaceConfig,
};
pub use profile::{ControlInfo, Feedback, Input, InputEvent, Out, Profile};
pub use report::mapping_report;
pub use runtime::{CONFIRM_MS, Effect, SayKind, Surface, World};

#[cfg(test)]
mod tests;
