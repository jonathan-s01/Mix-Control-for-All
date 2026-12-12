// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! MIDI 1.0 messages: parsing a byte stream (with running status) and encoding (spec 10.6).
//! Channels are 0 to 15 here; people see them as 1 to 16.

use serde::{Deserialize, Serialize};

/// One MIDI message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MidiMsg {
    /// Note on. Velocity 0 is treated as note off when parsing.
    NoteOn {
        /// Channel 0 to 15.
        ch: u8,
        /// Note number.
        note: u8,
        /// Velocity 1 to 127.
        vel: u8,
    },
    /// Note off.
    NoteOff {
        /// Channel.
        ch: u8,
        /// Note number.
        note: u8,
    },
    /// Control change.
    Cc {
        /// Channel.
        ch: u8,
        /// Controller number.
        cc: u8,
        /// Value 0 to 127.
        val: u8,
    },
    /// Pitch bend, 0 to 16383, centre 8192.
    PitchBend {
        /// Channel.
        ch: u8,
        /// Value.
        val: u16,
    },
    /// Program change.
    Program {
        /// Channel.
        ch: u8,
        /// Program number.
        program: u8,
    },
    /// System exclusive, including the F0 and F7 bytes.
    SysEx(Vec<u8>),
}

impl MidiMsg {
    /// The bytes on the wire.
    pub fn encode(&self) -> Vec<u8> {
        match self {
            MidiMsg::NoteOn { ch, note, vel } => vec![0x90 | (ch & 15), note & 127, vel & 127],
            MidiMsg::NoteOff { ch, note } => vec![0x80 | (ch & 15), note & 127, 0],
            MidiMsg::Cc { ch, cc, val } => vec![0xB0 | (ch & 15), cc & 127, val & 127],
            MidiMsg::PitchBend { ch, val } => {
                let v = (*val).min(16383);
                vec![0xE0 | (ch & 15), (v & 127) as u8, (v >> 7) as u8]
            }
            MidiMsg::Program { ch, program } => vec![0xC0 | (ch & 15), program & 127],
            MidiMsg::SysEx(b) => b.clone(),
        }
    }
}

/// Parses a byte stream into messages. Keeps running status and partial messages between
/// calls, so platform callbacks may split messages anywhere.
#[derive(Debug, Default)]
pub struct Parser {
    status: Option<u8>,
    data: Vec<u8>,
    sysex: Option<Vec<u8>>,
}

impl Parser {
    /// A parser with no state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds bytes and returns every complete message.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<MidiMsg> {
        let mut out = Vec::new();
        for &b in bytes {
            if b >= 0xF8 {
                continue; // Real-time bytes (clock, active sensing) may appear anywhere.
            }
            if let Some(sx) = &mut self.sysex {
                if b == 0xF7 {
                    sx.push(b);
                    out.push(MidiMsg::SysEx(self.sysex.take().unwrap_or_default()));
                    continue;
                } else if b < 0x80 {
                    sx.push(b);
                    continue;
                }
                self.sysex = None; // A status byte ends an unterminated sysex.
            }
            if b == 0xF0 {
                self.sysex = Some(vec![b]);
                self.status = None;
                continue;
            }
            if b >= 0x80 {
                self.status = (b < 0xF0).then_some(b);
                self.data.clear();
                continue;
            }
            let Some(status) = self.status else { continue };
            self.data.push(b);
            let need = if matches!(status & 0xF0, 0xC0 | 0xD0) { 1 } else { 2 };
            if self.data.len() < need {
                continue;
            }
            let ch = status & 15;
            let d = std::mem::take(&mut self.data);
            match status & 0xF0 {
                0x80 => out.push(MidiMsg::NoteOff { ch, note: d[0] }),
                0x90 if d[1] == 0 => out.push(MidiMsg::NoteOff { ch, note: d[0] }),
                0x90 => out.push(MidiMsg::NoteOn {
                    ch,
                    note: d[0],
                    vel: d[1],
                }),
                0xB0 => out.push(MidiMsg::Cc {
                    ch,
                    cc: d[0],
                    val: d[1],
                }),
                0xC0 => out.push(MidiMsg::Program { ch, program: d[0] }),
                0xE0 => out.push(MidiMsg::PitchBend {
                    ch,
                    val: u16::from(d[0]) | (u16::from(d[1]) << 7),
                }),
                _ => {} // Aftertouch is not used.
            }
        }
        out
    }
}

/// Parameter MSB, parameter LSB and data MSB seen so far on one channel.
type NrpnState = (Option<u8>, Option<u8>, Option<u8>);

/// Combines 14-bit controller pairs and NRPN sequences into single values.
#[derive(Debug, Default)]
pub struct Combiner {
    msb: std::collections::HashMap<(u8, u8), u8>,
    nrpn: std::collections::HashMap<u8, NrpnState>,
}

/// A combined high-resolution value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wide {
    /// A 14-bit controller: MSB on `cc`, LSB on `cc + 32`. Value 0 to 16383.
    Cc14 {
        /// Channel.
        ch: u8,
        /// The MSB controller number (0 to 31).
        cc: u8,
        /// Value.
        val: u16,
    },
    /// An NRPN data entry. Value 0 to 16383 (7-bit senders give MSB only, scaled).
    Nrpn {
        /// Channel.
        ch: u8,
        /// Parameter number 0 to 16383.
        param: u16,
        /// Value.
        val: u16,
    },
}

impl Combiner {
    /// A combiner with no state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Looks at a controller message. Returns a wide value when one completes.
    pub fn feed(&mut self, ch: u8, cc: u8, val: u8) -> Option<Wide> {
        match cc {
            99 => {
                self.nrpn.insert(ch, (Some(val), None, None));
                None
            }
            98 => {
                let e = self.nrpn.entry(ch).or_default();
                e.1 = Some(val);
                e.2 = None;
                None
            }
            6 | 38 => {
                let e = self.nrpn.get_mut(&ch)?;
                let (Some(pm), Some(pl)) = (e.0, e.1) else { return None };
                let param = (u16::from(pm) << 7) | u16::from(pl);
                if cc == 6 {
                    e.2 = Some(val);
                    Some(Wide::Nrpn {
                        ch,
                        param,
                        val: u16::from(val) << 7,
                    })
                } else {
                    let msb = e.2.unwrap_or(0);
                    Some(Wide::Nrpn {
                        ch,
                        param,
                        val: (u16::from(msb) << 7) | u16::from(val),
                    })
                }
            }
            0..=31 => {
                self.msb.insert((ch, cc), val);
                Some(Wide::Cc14 {
                    ch,
                    cc,
                    val: u16::from(val) << 7,
                })
            }
            32..=63 => {
                let msb = *self.msb.get(&(ch, cc - 32))?;
                Some(Wide::Cc14 {
                    ch,
                    cc: cc - 32,
                    val: (u16::from(msb) << 7) | u16::from(val),
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_running_status_split_messages_and_sysex() {
        let mut p = Parser::new();
        assert_eq!(p.feed(&[0x90, 60]), vec![]);
        assert_eq!(
            p.feed(&[100, 62, 0, 0xF8, 0xE1, 0x00, 0x40]),
            vec![
                MidiMsg::NoteOn {
                    ch: 0,
                    note: 60,
                    vel: 100
                },
                MidiMsg::NoteOff { ch: 0, note: 62 },
                MidiMsg::PitchBend { ch: 1, val: 8192 },
            ]
        );
        let sx = [0xF0, 0x00, 0x00, 0x66, 0x14, 0x12, 0x00, b'H', 0xF7];
        assert_eq!(p.feed(&sx), vec![MidiMsg::SysEx(sx.to_vec())]);
        assert_eq!(p.feed(&[0xB2, 7, 127]), vec![MidiMsg::Cc { ch: 2, cc: 7, val: 127 }]);
    }

    #[test]
    fn encodes_round_trip() {
        let msgs = [
            MidiMsg::NoteOn {
                ch: 3,
                note: 104,
                vel: 127,
            },
            MidiMsg::Cc { ch: 0, cc: 16, val: 65 },
            MidiMsg::PitchBend { ch: 7, val: 12000 },
            MidiMsg::Program { ch: 9, program: 5 },
        ];
        let mut p = Parser::new();
        for m in msgs {
            assert_eq!(p.feed(&m.encode()), vec![m]);
        }
    }

    #[test]
    fn combines_14_bit_and_nrpn() {
        let mut c = Combiner::new();
        assert_eq!(
            c.feed(0, 7, 64),
            Some(Wide::Cc14 {
                ch: 0,
                cc: 7,
                val: 8192
            })
        );
        assert_eq!(
            c.feed(0, 39, 1),
            Some(Wide::Cc14 {
                ch: 0,
                cc: 7,
                val: 8193
            })
        );
        assert_eq!(c.feed(1, 99, 1), None);
        assert_eq!(c.feed(1, 98, 2), None);
        assert_eq!(
            c.feed(1, 6, 10),
            Some(Wide::Nrpn {
                ch: 1,
                param: 130,
                val: 1280
            })
        );
        assert_eq!(
            c.feed(1, 38, 3),
            Some(Wide::Nrpn {
                ch: 1,
                param: 130,
                val: 1283
            })
        );
    }
}
