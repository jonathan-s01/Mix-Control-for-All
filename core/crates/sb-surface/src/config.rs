// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Surface configuration (spec 10 and 16): which profile, which MIDI port, who hears it,
//! the bank range, and layers of bindings.

use serde::{Deserialize, Serialize};

use crate::midi::MidiMsg;

/// One physical surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurfaceConfig {
    /// Stable ID.
    pub id: String,
    /// Spoken name, for example "Platform Nano".
    pub name: String,
    /// How the surface speaks MIDI.
    #[serde(default)]
    pub profile: ProfileConfig,
    /// Part of the MIDI port name to open, matched case-insensitively. Both input and output.
    #[serde(default)]
    pub port: Option<String>,
    /// The device whose parameters the surface controls.
    pub device: String,
    /// Who hears previews and layer changes (spec 10.4).
    #[serde(default)]
    pub announcer: Announcer,
    /// Channel banking (spec 10.5).
    #[serde(default)]
    pub bank: BankConfig,
    /// Layers, lowest first. Empty means the profile's default layers.
    #[serde(default)]
    pub layers: Vec<LayerConfig>,
    /// A button that, while held, makes other buttons speak instead of act (spec 10.3).
    #[serde(default)]
    pub preview_modifier: Option<String>,
    /// A shared dashboard variable the surface sets to the channel number when a strip is
    /// touched or selected, so screens follow the surface.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publish: Option<String>,
    /// A shared dashboard variable holding a channel number. When it changes, the bank moves
    /// to show that channel, so the surface follows a screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<String>,
    /// Rules that set a control's light or display text from expressions. Every matching
    /// rule whose condition holds applies in order, so later rules win.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub feedback: Vec<FeedbackRule>,
}

/// A feedback rule (dashboards design section 8): what a control's light or text shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeedbackRule {
    /// Control ID or pattern such as `f*`.
    pub control: String,
    /// Only while this condition holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// An expression for the light: on when it is true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub led: Option<String>,
    /// Display text, with `{variables}` filled in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// The MIDI dialect of a surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProfileConfig {
    /// Mackie Control. VERIFY: message details against the device (spec 10.6).
    MackieControl {
        /// Number of channel strips (faders). The iCON Platform Nano has one.
        #[serde(default = "eight")]
        strips: u8,
        /// True if faders report touch.
        #[serde(default = "yes")]
        touch: bool,
        /// True if the surface has a master fader.
        #[serde(default)]
        master: bool,
    },
    /// An Elgato Stream Deck, over USB rather than MIDI. Its size is read from the device.
    StreamDeck {
        /// Keys in a row.
        #[serde(default = "five")]
        columns: u8,
        /// Rows of keys.
        #[serde(default = "three")]
        rows: u8,
        /// Knobs, on the Stream Deck Plus.
        #[serde(default)]
        knobs: u8,
    },
    /// A device on the custom hardware protocol (spec 11, crate sb-hardware). Its controls come
    /// from the descriptor it sends when it connects, not from a file.
    Hardware {
        /// The controls, in physical order. Empty in a config file.
        #[serde(default)]
        controls: Vec<HardwareControl>,
    },
    /// Generic MIDI: every control is listed with the message it sends.
    Generic {
        /// The controls.
        controls: Vec<GenericControl>,
    },
}

fn eight() -> u8 {
    8
}

fn five() -> u8 {
    5
}

fn three() -> u8 {
    3
}

fn yes() -> bool {
    true
}

impl Default for ProfileConfig {
    fn default() -> Self {
        ProfileConfig::MackieControl {
            strips: 8,
            touch: true,
            master: false,
        }
    }
}

/// A control on a custom hardware device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HardwareControl {
    /// Control ID.
    pub id: String,
    /// What it is.
    pub kind: ControlKind,
    /// Reports touch.
    pub touch: bool,
    /// The host can move or light it.
    pub feedback: bool,
    /// Spoken position.
    pub position: String,
}

/// A control on a generic MIDI surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GenericControl {
    /// Control ID, for example `fader1`.
    pub id: String,
    /// What it is.
    pub kind: ControlKind,
    /// Spoken position, for example "Fader 1, left section". Defaults from the ID.
    #[serde(default)]
    pub position: Option<String>,
    /// The message it sends.
    pub msg: MsgPattern,
    /// For encoders: how relative values are coded.
    #[serde(default)]
    pub relative: Option<Relative>,
    /// The note that reports touch, if it has touch sensing.
    #[serde(default)]
    pub touch_note: Option<NoteRef>,
}

/// A note on a channel (channel 1 to 16 in config).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteRef {
    /// Channel, 1 to 16.
    pub ch: u8,
    /// Note number.
    pub note: u8,
}

/// Which messages a generic control sends and receives. Channels are 1 to 16 in config.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MsgPattern {
    /// A 7-bit controller.
    Cc {
        /// Channel.
        ch: u8,
        /// Controller.
        cc: u8,
    },
    /// A 14-bit controller pair (MSB `cc`, LSB `cc + 32`).
    Cc14 {
        /// Channel.
        ch: u8,
        /// MSB controller, 0 to 31.
        cc: u8,
    },
    /// A note: press and release, or velocity as a position.
    Note {
        /// Channel.
        ch: u8,
        /// Note number.
        note: u8,
    },
    /// Pitch bend on a channel.
    PitchBend {
        /// Channel.
        ch: u8,
    },
    /// A non-registered parameter number.
    Nrpn {
        /// Channel.
        ch: u8,
        /// Parameter number.
        param: u16,
    },
    /// Program change: any program number presses the control.
    Program {
        /// Channel.
        ch: u8,
    },
}

impl MsgPattern {
    /// Whether a raw message belongs to this pattern (14-bit and NRPN are matched after
    /// combining, so they never match here).
    pub fn matches(&self, m: &MidiMsg) -> bool {
        match (*self, m) {
            (MsgPattern::Cc { ch, cc }, MidiMsg::Cc { ch: c, cc: n, .. }) => ch.wrapping_sub(1) == *c && cc == *n,
            (
                MsgPattern::Note { ch, note },
                MidiMsg::NoteOn { ch: c, note: n, .. } | MidiMsg::NoteOff { ch: c, note: n },
            ) => ch.wrapping_sub(1) == *c && note == *n,
            (MsgPattern::PitchBend { ch }, MidiMsg::PitchBend { ch: c, .. }) => ch.wrapping_sub(1) == *c,
            (MsgPattern::Program { ch }, MidiMsg::Program { ch: c, .. }) => ch.wrapping_sub(1) == *c,
            _ => false,
        }
    }
}

/// How an encoder codes relative movement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relative {
    /// Bit 6 is the direction (set means down), bits 0 to 5 the amount. Mackie Control uses this.
    #[default]
    SignMagnitude,
    /// 1 to 63 up, 65 to 127 down (127 is minus 1).
    TwosComplement,
    /// 64 is still; above is up, below is down.
    Offset64,
}

impl Relative {
    /// Steps from a 7-bit value.
    pub fn decode(self, v: u8) -> i32 {
        let v = i32::from(v & 127);
        match self {
            Relative::SignMagnitude if v & 64 != 0 => -(v & 63),
            Relative::SignMagnitude => v & 63,
            Relative::TwosComplement if v >= 64 => v - 128,
            Relative::TwosComplement => v,
            Relative::Offset64 => v - 64,
        }
    }
}

/// What kind of physical control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlKind {
    /// A fader, motorised or not.
    Fader,
    /// An absolute knob.
    Knob,
    /// An endless encoder.
    Encoder,
    /// A button.
    Button,
    /// A jog wheel (relative).
    Jog,
}

/// Who hears a surface (spec 10.4).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Announcer {
    /// One client device, by client ID.
    Client(String),
    /// Every device of a user.
    User(String),
    /// The server's own audio output.
    Server,
    /// Every connected client.
    #[default]
    All,
}

/// Banking: which channels the strips show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankConfig {
    /// How many channels there are to bank across.
    #[serde(default = "thirty_two")]
    pub count: u32,
    /// Spoken word for one channel, for example "channel".
    #[serde(default = "channel_word")]
    pub noun: String,
}

fn thirty_two() -> u32 {
    32
}

fn channel_word() -> String {
    "channel".into()
}

impl Default for BankConfig {
    fn default() -> Self {
        Self {
            count: 32,
            noun: channel_word(),
        }
    }
}

/// A layer of bindings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerConfig {
    /// Stable ID.
    pub id: String,
    /// Spoken name, for example "Aux sends".
    pub name: String,
    /// How the layer becomes active.
    #[serde(default)]
    pub mode: LayerMode,
    /// For overlays: the button that switches it.
    #[serde(default)]
    pub key: Option<String>,
    /// What the strips bank across on this layer, if not the surface's own channels, for example
    /// 16 buses. The layer then keeps its own place, and is named by its own noun.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bank: Option<BankConfig>,
    /// A condition (dashboard expression). The layer is off while it is false, whatever its
    /// key does. A change is announced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// Bindings. A control unbound here falls through to the layer below.
    #[serde(default)]
    pub bindings: Vec<SurfaceBinding>,
}

/// How a layer becomes active (spec 10.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerMode {
    /// Always active, at the bottom.
    #[default]
    Base,
    /// Active while its key is held.
    Momentary,
    /// Its key switches it on and off.
    Latching,
}

/// One binding: a control (or every numbered control, with `*`) and what it does.
///
/// `control` may end in `*`, for example `fader*`: it then matches `fader1`, `fader2` and so on,
/// and in the target `${n}` is the channel that strip shows (bank start plus strip number) and
/// `${nn}` the same with two digits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurfaceBinding {
    /// Control ID or pattern.
    pub control: String,
    /// The strip this binding counts as, instead of the number at the end of the control's ID.
    /// For example a top knob on a one-fader surface can act on the fader's channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strip: Option<u32>,
    /// A condition (a dashboard expression such as `mode == "show"`). The binding applies only
    /// while it is true; otherwise the control falls through to the next binding or layer below.
    /// Names are shared variables, `bank.start`, `layer.<id>` (true while a layer is active), or
    /// a parameter of the surface's device written `device:path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// What it does.
    #[serde(flatten)]
    pub action: Action,
}

/// What a bound control does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    /// Controls a parameter: faders and knobs set it, encoders step it, buttons toggle or
    /// trigger it, and touch previews it.
    Param {
        /// Parameter path on the surface's device, with placeholders.
        target: String,
    },
    /// Controls whatever a dashboard component is bound to right now (its first target), so a
    /// surface follows a screen's selection. Needs the server to have the dashboard loaded.
    Component {
        /// The node ID in the dashboard.
        id: String,
    },
    /// Speaks a parameter without changing it.
    Speak {
        /// Parameter path, with placeholders.
        target: String,
    },
    /// Moves the bank by this many channels.
    Bank {
        /// Channels, negative for down.
        by: i32,
    },
    /// Speaks the active layers and bank.
    WhereAmI,
    /// Sets a shared dashboard variable when pressed. In `value`, `${n}` is the strip's channel.
    SetVar {
        /// Variable name.
        name: String,
        /// New value: a number, true or false, or text.
        value: String,
    },
}
