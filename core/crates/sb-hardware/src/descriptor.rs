// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! What a device is: blocks in physical order, each with controls (spec 11).

use sb_surface::{ControlInfo, ControlKind, HardwareControl, ProfileConfig};
use serde::{Deserialize, Serialize};

/// The protocol version this crate speaks. DRAFT.
pub const PROTOCOL_VERSION: u32 = 1;

/// The kind of a physical control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlType {
    /// A fader.
    Fader,
    /// An absolute knob.
    Knob,
    /// An endless encoder.
    Encoder,
    /// A button.
    Button,
    /// A jog wheel.
    Jog,
}

impl ControlType {
    fn spoken(self) -> &'static str {
        match self {
            Self::Fader => "fader",
            Self::Knob => "knob",
            Self::Encoder => "encoder",
            Self::Button => "button",
            Self::Jog => "jog wheel",
        }
    }

    fn id_prefix(self) -> &'static str {
        match self {
            Self::Fader => "fader",
            Self::Knob => "knob",
            Self::Encoder => "encoder",
            Self::Button => "button",
            Self::Jog => "jog",
        }
    }

    fn kind(self) -> ControlKind {
        match self {
            Self::Fader => ControlKind::Fader,
            Self::Knob => ControlKind::Knob,
            Self::Encoder => ControlKind::Encoder,
            Self::Button => ControlKind::Button,
            Self::Jog => ControlKind::Jog,
        }
    }
}

/// One control on a block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlDesc {
    /// ID, unique within the block.
    pub id: String,
    /// Kind.
    #[serde(rename = "type")]
    pub kind: ControlType,
    /// True if it senses touch. Mandatory on faders, knobs, encoders and buttons.
    pub touch: bool,
    /// True if the host can move or light it (motor, LED ring, button light).
    #[serde(default)]
    pub feedback: bool,
    /// True if it has display text.
    #[serde(default)]
    pub display: bool,
    /// Optional spoken position inside the block, for example "left".
    #[serde(default)]
    pub place: Option<String>,
}

/// One block: a unit of controls in a column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockDesc {
    /// Unique serial number, reported during discovery.
    pub serial: String,
    /// Kind name, for example "4 motorised faders".
    pub name: String,
    /// Controls, in order.
    pub controls: Vec<ControlDesc>,
}

/// What a whole device reports when it connects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Descriptor {
    /// Protocol version.
    pub version: u32,
    /// Model name.
    pub model: String,
    /// Firmware version text.
    pub firmware: String,
    /// Column number for each block's position, starting at 1. One entry per column, giving
    /// the blocks in physical order from the first block.
    pub columns: Vec<Vec<BlockDesc>>,
}

/// A descriptor that breaks the rules.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DescriptorError {
    /// Wrong protocol version.
    #[error("protocol version {0} is not supported")]
    Version(u32),
    /// A control that must sense touch does not.
    #[error("{0} cannot sense touch, which every fader, knob, encoder and button must")]
    NoTouch(String),
    /// Two controls share an ID.
    #[error("duplicate control {0}")]
    Duplicate(String),
    /// A block has no controls.
    #[error("{0} has no controls")]
    Empty(String),
}

impl Descriptor {
    /// Check the descriptor (spec 11: touch is mandatory).
    pub fn validate(&self) -> Result<(), DescriptorError> {
        if self.version != PROTOCOL_VERSION {
            return Err(DescriptorError::Version(self.version));
        }
        let mut seen = std::collections::HashSet::new();
        for (c, col) in self.columns.iter().enumerate() {
            for (b, block) in col.iter().enumerate() {
                if block.controls.is_empty() {
                    return Err(DescriptorError::Empty(Self::block_position(c, b, &block.name)));
                }
                for ctl in &block.controls {
                    let id = control_id(c, b, &ctl.id);
                    if !ctl.touch {
                        return Err(DescriptorError::NoTouch(id));
                    }
                    if !seen.insert(id.clone()) {
                        return Err(DescriptorError::Duplicate(id));
                    }
                }
            }
        }
        Ok(())
    }

    /// The spoken position of a block, one-based, for example "Column 1, block 3, 4 faders".
    pub fn block_position(column: usize, block: usize, name: &str) -> String {
        format!("Column {}, block {}, {}", column + 1, block + 1, name)
    }

    /// Every control as a surface control, with the wire ID the device uses for it.
    ///
    /// Surface IDs count each kind across the whole device in physical order: `fader1`,
    /// `fader2`, `button1`, `knob1`. That is the convention the surface layers use, so a block
    /// of faders in the middle of a column simply carries on the numbering. The spoken position
    /// comes from the physical order, for example "Column 1, block 2, fader 3".
    pub fn mapping(&self) -> Vec<(String, ControlInfo)> {
        let mut out = Vec::new();
        let mut counts = std::collections::HashMap::new();
        for (c, col) in self.columns.iter().enumerate() {
            for (b, block) in col.iter().enumerate() {
                let totals = |t: ControlType| block.controls.iter().filter(|x| x.kind == t).count();
                let mut local = std::collections::HashMap::new();
                for ctl in &block.controls {
                    let n = counts.entry(ctl.kind as u8).or_insert(0usize);
                    *n += 1;
                    let l = local.entry(ctl.kind as u8).or_insert(0usize);
                    *l += 1;
                    let ordinal = if totals(ctl.kind) > 1 {
                        format!(" {l}")
                    } else {
                        String::new()
                    };
                    let place = ctl.place.as_deref().map(|p| format!(", {p}")).unwrap_or_default();
                    out.push((
                        control_id(c, b, &ctl.id),
                        ControlInfo {
                            id: format!("{}{n}", ctl.kind.id_prefix()),
                            kind: ctl.kind.kind(),
                            touch: ctl.touch,
                            feedback: ctl.feedback,
                            position: format!(
                                "Column {}, block {}, {}{ordinal}{place}",
                                c + 1,
                                b + 1,
                                ctl.kind.spoken()
                            ),
                        },
                    ));
                }
            }
        }
        out
    }

    /// The serial of the block that owns each wire control ID. Anything a block sends shows it
    /// is alive.
    pub fn owners(&self) -> std::collections::HashMap<String, String> {
        let mut m = std::collections::HashMap::new();
        for (c, col) in self.columns.iter().enumerate() {
            for (b, block) in col.iter().enumerate() {
                for ctl in &block.controls {
                    m.insert(control_id(c, b, &ctl.id), block.serial.clone());
                }
            }
        }
        m
    }

    /// The surface profile for this device.
    pub fn profile(&self) -> ProfileConfig {
        ProfileConfig::Hardware {
            controls: self
                .controls()
                .into_iter()
                .map(|c| HardwareControl {
                    id: c.id,
                    kind: c.kind,
                    touch: c.touch,
                    feedback: c.feedback,
                    position: c.position,
                })
                .collect(),
        }
    }

    /// The surface controls only.
    pub fn controls(&self) -> Vec<ControlInfo> {
        self.mapping().into_iter().map(|(_, c)| c).collect()
    }

    /// Spoken positions of all blocks in physical order, with their serial numbers.
    pub fn blocks(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (c, col) in self.columns.iter().enumerate() {
            for (b, block) in col.iter().enumerate() {
                out.push((block.serial.clone(), Self::block_position(c, b, &block.name)));
            }
        }
        out
    }
}

/// The wire ID of a control: column, block and the block's own ID.
pub fn control_id(column: usize, block: usize, id: &str) -> String {
    format!("c{}b{}.{id}", column + 1, block + 1)
}
