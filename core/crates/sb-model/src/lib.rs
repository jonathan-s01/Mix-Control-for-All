// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Switchboard parameter model.
//!
//! Everything controllable or readable is a parameter (spec section 5). Controls bind to
//! parameters, never to device addresses. This crate holds the definitions, typed values,
//! spoken formatting (5.4), typed value entry (8.3) and stepping (8.4). It has no I/O.

mod entry;
mod export;
mod format;
mod id;
mod meter;
mod param;
mod position;
mod step;
mod strip;
mod tree;
mod value;

pub use entry::{EntryError, parse_entry};
pub use export::param_list;
pub use format::{FormatOptions, speak_db, speak_pan, speak_value};
pub use id::{IdError, ParamId};
pub use meter::{CLIP_DBFS, MeterHistory, SILENCE_DBFS, speak_meter};
pub use param::{Danger, EnumOption, ParamDef, ParamKind, Range, Steps, ToggleLabels, Unit};
pub use position::{law_db, law_position, position_of, value_at};
pub use step::{StepSize, step_value};
pub use strip::{
    Choices, Compressor, DynCaps, EqBand, EqCaps, EqKind, Gate, GateCaps, NumSpec, PreampCaps, StripCaps,
    band_response_db, compressor_out_db, eq_curve, gate_out_db, transfer_curve,
};
pub use tree::{Group, GroupKind, ParamTree, Role};
pub use value::Value;
