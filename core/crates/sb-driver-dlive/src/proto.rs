// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The dLive's MIDI messages: faders as NRPN, mutes as note on, sends, names and scenes as
//! SysEx, scenes as bank and program change. Plus a parser for the incoming stream.

const HEADER: [u8; 8] = [0xF0, 0x00, 0x00, 0x1A, 0x50, 0x10, 0x01, 0x00];

/// What a get request asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Get {
    /// A fader level.
    Fader,
    /// A mute.
    Mute,
    /// A name.
    Name,
    /// An input to mix send level.
    SendLevel {
        /// Destination MIDI channel (absolute, 0 to 15).
        to_midi: u8,
        /// Destination channel number.
        to_ch: u8,
    },
    /// An input to mix send on or off.
    SendOn {
        /// Destination MIDI channel.
        to_midi: u8,
        /// Destination channel number.
        to_ch: u8,
    },
}

/// One message, either a value (a set from a client or a report from the console) or a get.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    /// Fader level, 0 to 127.
    Fader {
        /// Absolute MIDI channel, 0 to 15.
        midi: u8,
        /// Channel number on that MIDI channel.
        ch: u8,
        /// Level value.
        lv: u8,
    },
    /// Mute on or off.
    Mute {
        /// Absolute MIDI channel.
        midi: u8,
        /// Channel number.
        ch: u8,
        /// True when muted.
        on: bool,
    },
    /// Send level, 0 to 127.
    SendLevel {
        /// Source MIDI channel.
        midi: u8,
        /// Source channel number.
        ch: u8,
        /// Destination MIDI channel.
        to_midi: u8,
        /// Destination channel number.
        to_ch: u8,
        /// Level value.
        lv: u8,
    },
    /// Send on or off.
    SendOn {
        /// Source MIDI channel.
        midi: u8,
        /// Source channel number.
        ch: u8,
        /// Destination MIDI channel.
        to_midi: u8,
        /// Destination channel number.
        to_ch: u8,
        /// True when the send is on.
        on: bool,
    },
    /// A channel name.
    Name {
        /// Absolute MIDI channel.
        midi: u8,
        /// Channel number.
        ch: u8,
        /// The name.
        text: String,
    },
    /// A scene recall, scenes numbered from 1.
    Scene {
        /// Scene number.
        scene: u16,
    },
    /// A request for a value.
    Get {
        /// Absolute MIDI channel.
        midi: u8,
        /// Channel number.
        ch: u8,
        /// What is asked for.
        what: Get,
    },
}

fn sysex(midi: u8, body: &[u8]) -> Vec<u8> {
    let mut v = HEADER.to_vec();
    v.push(midi & 0x0F);
    v.extend_from_slice(body);
    v.push(0xF7);
    v
}

/// Encodes a get request.
pub fn encode_get(midi: u8, ch: u8, what: Get) -> Vec<u8> {
    match what {
        Get::Fader => sysex(midi, &[0x05, 0x0B, 0x17, ch]),
        Get::Mute => sysex(midi, &[0x05, 0x09, ch]),
        Get::Name => sysex(midi, &[0x01, ch]),
        Get::SendLevel { to_midi, to_ch } => sysex(midi, &[0x05, 0x0F, 0x0D, ch, to_midi, to_ch]),
        Get::SendOn { to_midi, to_ch } => sysex(midi, &[0x05, 0x0F, 0x0E, ch, to_midi, to_ch]),
    }
}

/// Encodes a value message as the console wants to receive it (and as it sends it).
/// `Get` messages are encoded with `encode_get`; here they produce the same bytes.
pub fn encode_msg(m: &Msg) -> Vec<u8> {
    match m {
        Msg::Fader { midi, ch, lv } => {
            let b = 0xB0 | (midi & 0x0F);
            vec![b, 0x63, *ch, b, 0x62, 0x17, b, 0x06, *lv]
        }
        Msg::Mute { midi, ch, on } => {
            let s = 0x90 | (midi & 0x0F);
            vec![s, *ch, if *on { 0x7F } else { 0x3F }, s, *ch, 0x00]
        }
        Msg::SendLevel {
            midi,
            ch,
            to_midi,
            to_ch,
            lv,
        } => sysex(*midi, &[0x0D, *ch, *to_midi, *to_ch, *lv]),
        Msg::SendOn {
            midi,
            ch,
            to_midi,
            to_ch,
            on,
        } => sysex(*midi, &[0x0E, *ch, *to_midi, *to_ch, if *on { 0x7F } else { 0x3F }]),
        Msg::Name { midi, ch, text } => {
            let mut body = vec![0x03, *ch];
            body.extend(text.bytes().filter(|b| (0x20..0x7F).contains(b)));
            sysex(*midi, &body)
        }
        Msg::Scene { scene } => {
            // The scene change goes on the base MIDI channel, which the caller sets by
            // building the message with `encode_scene`.
            encode_scene(0, *scene)
        }
        Msg::Get { midi, ch, what } => encode_get(*midi, *ch, *what),
    }
}

/// Encodes a scene recall on a MIDI channel. Scenes are numbered from 1; 128 to a bank.
pub fn encode_scene(midi: u8, scene: u16) -> Vec<u8> {
    let n = scene.saturating_sub(1);
    let b = 0xB0 | (midi & 0x0F);
    vec![b, 0x00, (n / 128) as u8, 0xC0 | (midi & 0x0F), (n % 128) as u8]
}

/// The console's own replies use the same forms, except a name reply (id 02).
fn decode_sysex(body: &[u8]) -> Option<Msg> {
    let rest = body.strip_prefix(&HEADER[1..])?;
    let (&n, rest) = rest.split_first()?;
    let midi = n & 0x0F;
    match rest {
        [0x05, 0x0B, 0x17, ch] => Some(Msg::Get {
            midi,
            ch: *ch,
            what: Get::Fader,
        }),
        [0x05, 0x09, ch] => Some(Msg::Get {
            midi,
            ch: *ch,
            what: Get::Mute,
        }),
        [0x01, ch] => Some(Msg::Get {
            midi,
            ch: *ch,
            what: Get::Name,
        }),
        [0x05, 0x0F, 0x0D, ch, tm, tc] => Some(Msg::Get {
            midi,
            ch: *ch,
            what: Get::SendLevel {
                to_midi: *tm,
                to_ch: *tc,
            },
        }),
        [0x05, 0x0F, 0x0E, ch, tm, tc] => Some(Msg::Get {
            midi,
            ch: *ch,
            what: Get::SendOn {
                to_midi: *tm,
                to_ch: *tc,
            },
        }),
        [0x0D, ch, tm, tc, lv] => Some(Msg::SendLevel {
            midi,
            ch: *ch,
            to_midi: *tm,
            to_ch: *tc,
            lv: *lv,
        }),
        [0x0E, ch, tm, tc, v] => Some(Msg::SendOn {
            midi,
            ch: *ch,
            to_midi: *tm,
            to_ch: *tc,
            on: *v >= 0x40,
        }),
        [0x02 | 0x03, ch, name @ ..] => Some(Msg::Name {
            midi,
            ch: *ch,
            text: name.iter().map(|&b| b as char).collect(),
        }),
        _ => None,
    }
}

/// Reads a MIDI byte stream with running status and reports the messages it understands.
#[derive(Debug, Default)]
pub struct Parser {
    status: u8,
    data: [u8; 2],
    have: usize,
    sysex: Option<Vec<u8>>,
    msb: [u8; 16],
    lsb: [u8; 16],
    bank: [u8; 16],
}

impl Parser {
    /// A parser with no state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds bytes and returns the messages they complete.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Msg> {
        let mut out = Vec::new();
        for &b in bytes {
            if b >= 0xF8 {
                continue;
            }
            if b == 0xF0 {
                self.sysex = Some(Vec::new());
                self.status = 0;
                continue;
            }
            if b == 0xF7 {
                if let Some(body) = self.sysex.take()
                    && let Some(m) = decode_sysex(&body)
                {
                    out.push(m);
                }
                continue;
            }
            if let Some(s) = &mut self.sysex {
                s.push(b);
                continue;
            }
            if b & 0x80 != 0 {
                self.status = b;
                self.have = 0;
                continue;
            }
            if self.status == 0 {
                continue;
            }
            let need = if matches!(self.status & 0xF0, 0xC0 | 0xD0) {
                1
            } else {
                2
            };
            self.data[self.have] = b;
            self.have += 1;
            if self.have < need {
                continue;
            }
            self.have = 0;
            let ch = (self.status & 0x0F) as usize;
            match self.status & 0xF0 {
                0x90 => {
                    let (note, vel) = (self.data[0], self.data[1]);
                    // Velocity 0 is a note off. 1 to 3F is off, 40 to 7F is on.
                    if vel != 0 {
                        out.push(Msg::Mute {
                            midi: ch as u8,
                            ch: note,
                            on: vel >= 0x40,
                        });
                    }
                }
                0xB0 => match self.data[0] {
                    0x63 => self.msb[ch] = self.data[1],
                    0x62 => self.lsb[ch] = self.data[1],
                    0x00 => self.bank[ch] = self.data[1],
                    0x06 if self.lsb[ch] == 0x17 => out.push(Msg::Fader {
                        midi: ch as u8,
                        ch: self.msb[ch],
                        lv: self.data[1],
                    }),
                    _ => {}
                },
                0xC0 => out.push(Msg::Scene {
                    scene: u16::from(self.bank[ch]) * 128 + u16::from(self.data[0]) + 1,
                }),
                _ => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fader_and_mute_bytes_match_the_document() {
        assert_eq!(
            encode_msg(&Msg::Fader {
                midi: 11,
                ch: 5,
                lv: 0x6B
            }),
            vec![0xBB, 0x63, 5, 0xBB, 0x62, 0x17, 0xBB, 0x06, 0x6B]
        );
        assert_eq!(
            encode_msg(&Msg::Mute {
                midi: 11,
                ch: 0,
                on: true
            }),
            vec![0x9B, 0, 0x7F, 0x9B, 0, 0]
        );
        assert_eq!(
            encode_msg(&Msg::Mute {
                midi: 11,
                ch: 0,
                on: false
            }),
            vec![0x9B, 0, 0x3F, 0x9B, 0, 0]
        );
    }

    #[test]
    fn gets_have_the_documented_form() {
        assert_eq!(
            encode_get(11, 3, Get::Mute),
            vec![0xF0, 0, 0, 0x1A, 0x50, 0x10, 1, 0, 0x0B, 5, 9, 3, 0xF7]
        );
        assert_eq!(
            encode_get(0, 3, Get::Fader),
            vec![0xF0, 0, 0, 0x1A, 0x50, 0x10, 1, 0, 0, 5, 0x0B, 0x17, 3, 0xF7]
        );
    }

    #[test]
    fn the_parser_reads_every_form_with_running_status() {
        let mut p = Parser::new();
        let mut bytes = Vec::new();
        bytes.extend(encode_msg(&Msg::Fader {
            midi: 0,
            ch: 1,
            lv: 100,
        }));
        // Running status: mutes for inputs 1, 2 and 3 as in the document.
        bytes.extend([0x9B, 0x00, 0x7F, 0x01, 0x7F, 0x02, 0x3F, 0x02, 0x00]);
        bytes.extend(encode_msg(&Msg::Name {
            midi: 0,
            ch: 4,
            text: "Kick".into(),
        }));
        bytes.extend(encode_scene(0, 130));
        let got = p.feed(&bytes);
        assert_eq!(
            got[0],
            Msg::Fader {
                midi: 0,
                ch: 1,
                lv: 100
            }
        );
        assert_eq!(
            got[1],
            Msg::Mute {
                midi: 11,
                ch: 0,
                on: true
            }
        );
        assert_eq!(
            got[2],
            Msg::Mute {
                midi: 11,
                ch: 1,
                on: true
            }
        );
        assert_eq!(
            got[3],
            Msg::Mute {
                midi: 11,
                ch: 2,
                on: false
            }
        );
        assert_eq!(
            got[4],
            Msg::Name {
                midi: 0,
                ch: 4,
                text: "Kick".into()
            }
        );
        assert_eq!(got[5], Msg::Scene { scene: 130 });
        assert_eq!(got.len(), 6);
    }

    #[test]
    fn bytes_split_anywhere_still_parse() {
        let bytes = encode_get(2, 7, Get::SendLevel { to_midi: 2, to_ch: 3 });
        let mut p = Parser::new();
        let mut got = Vec::new();
        for b in &bytes {
            got.extend(p.feed(&[*b]));
        }
        assert_eq!(got.len(), 1);
    }
}
