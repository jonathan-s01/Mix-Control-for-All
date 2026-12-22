// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The MIDI messages the SQ uses: NRPN sets, gets, and scene changes, plus a stream parser.
//!
//! A set is four control changes: BN 63 MSB, BN 62 LSB, BN 06 coarse, BN 26 fine (N is the MIDI
//! channel). A get is BN 63 MSB, BN 62 LSB, BN 60 7F. A scene change is BN 00 bank then CN program.

/// A parameter number: the NRPN most and least significant bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Nrpn {
    /// Most significant byte (7 bits).
    pub msb: u8,
    /// Least significant byte (7 bits).
    pub lsb: u8,
}

/// Encodes a set of an NRPN to a 14-bit value: coarse is the top 7 bits, fine the bottom 7.
pub fn encode_set(channel: u8, p: Nrpn, value: u16) -> Vec<u8> {
    let b = 0xB0 | (channel & 0x0F);
    let v = value.min(0x3FFF);
    vec![
        b,
        0x63,
        p.msb,
        b,
        0x62,
        p.lsb,
        b,
        0x06,
        (v >> 7) as u8,
        b,
        0x26,
        (v & 0x7F) as u8,
    ]
}

/// Encodes a get request for an NRPN.
pub fn encode_get(channel: u8, p: Nrpn) -> Vec<u8> {
    let b = 0xB0 | (channel & 0x0F);
    vec![b, 0x63, p.msb, b, 0x62, p.lsb, b, 0x60, 0x7F]
}

/// Encodes a scene recall. Scenes are numbered from 1; banks hold 128 scenes each.
pub fn encode_scene(channel: u8, scene: u16) -> Vec<u8> {
    let n = scene.saturating_sub(1);
    let b = 0xB0 | (channel & 0x0F);
    vec![b, 0x00, (n / 128) as u8, 0xC0 | (channel & 0x0F), (n % 128) as u8]
}

/// What the parser found in the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// A parameter reported or set, with its 14-bit value.
    Value {
        /// MIDI channel, 0 to 15.
        channel: u8,
        /// Parameter number.
        param: Nrpn,
        /// 14-bit value.
        value: u16,
    },
    /// A get request for a parameter (used by the fake console).
    Get {
        /// MIDI channel, 0 to 15.
        channel: u8,
        /// Parameter number.
        param: Nrpn,
    },
    /// A scene change, scenes numbered from 1.
    Scene {
        /// MIDI channel, 0 to 15.
        channel: u8,
        /// Scene number.
        scene: u16,
    },
}

#[derive(Debug, Clone, Copy, Default)]
struct ChannelState {
    msb: u8,
    lsb: u8,
    coarse: u8,
    bank: u8,
    have_param: u8,
}

/// Reads MIDI bytes from a stream, with running status, and reports events. Bytes it does not
/// use (active sensing, clock, notes, sysex) are skipped.
#[derive(Debug, Default)]
pub struct Parser {
    status: u8,
    data: [u8; 2],
    have: usize,
    in_sysex: bool,
    chans: [ChannelState; 16],
}

impl Parser {
    /// A parser with no state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds bytes and returns the events they complete.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Event> {
        let mut out = Vec::new();
        for &b in bytes {
            if b >= 0xF8 {
                continue; // real-time bytes can appear anywhere
            }
            if b == 0xF0 {
                self.in_sysex = true;
                self.status = 0;
                continue;
            }
            if b == 0xF7 {
                self.in_sysex = false;
                continue;
            }
            if self.in_sysex {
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
            let need = match self.status & 0xF0 {
                0xC0 | 0xD0 => 1,
                _ => 2,
            };
            self.data[self.have] = b;
            self.have += 1;
            if self.have < need {
                continue;
            }
            self.have = 0;
            let ch = self.status & 0x0F;
            let st = &mut self.chans[ch as usize];
            match (self.status & 0xF0, self.data[0], self.data[1]) {
                (0xB0, 0x63, v) => {
                    st.msb = v;
                    st.have_param = 1;
                }
                (0xB0, 0x62, v) => {
                    st.lsb = v;
                    st.have_param |= 2;
                    st.coarse = 0;
                }
                (0xB0, 0x06, v) => st.coarse = v,
                (0xB0, 0x26, v) if st.have_param == 3 => out.push(Event::Value {
                    channel: ch,
                    param: Nrpn {
                        msb: st.msb,
                        lsb: st.lsb,
                    },
                    value: (u16::from(st.coarse) << 7) | u16::from(v),
                }),
                (0xB0, 0x60, 0x7F) if st.have_param == 3 => out.push(Event::Get {
                    channel: ch,
                    param: Nrpn {
                        msb: st.msb,
                        lsb: st.lsb,
                    },
                }),
                (0xB0, 0x00, v) => st.bank = v,
                (0xC0, p, _) => out.push(Event::Scene {
                    channel: ch,
                    scene: u16::from(st.bank) * 128 + u16::from(p) + 1,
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
    fn encodes_the_documented_examples() {
        // Ip1 to LR, 0 dB, channel 1: B0 63 40 B0 62 00 B0 06 76 B0 26 5C
        assert_eq!(
            encode_set(0, Nrpn { msb: 0x40, lsb: 0x00 }, (0x76 << 7) | 0x5C),
            [0xB0, 0x63, 0x40, 0xB0, 0x62, 0x00, 0xB0, 0x06, 0x76, 0xB0, 0x26, 0x5C]
        );
        // Mute group 4 on, channel 7: B6 63 04 B6 62 03 B6 06 00 B6 26 01
        assert_eq!(
            encode_set(6, Nrpn { msb: 0x04, lsb: 0x03 }, 1),
            [0xB6, 0x63, 0x04, 0xB6, 0x62, 0x03, 0xB6, 0x06, 0x00, 0xB6, 0x26, 0x01]
        );
        // Get LR mute, channel 1: B0 63 00 B0 62 44 B0 60 7F
        assert_eq!(
            encode_get(0, Nrpn { msb: 0x00, lsb: 0x44 }),
            [0xB0, 0x63, 0x00, 0xB0, 0x62, 0x44, 0xB0, 0x60, 0x7F]
        );
        // Scene 156 on channel 3: B2 00 01 C2 1B
        assert_eq!(encode_scene(2, 156), [0xB2, 0x00, 0x01, 0xC2, 0x1B]);
        assert_eq!(encode_scene(0, 7), [0xB0, 0x00, 0x00, 0xC0, 0x06]);
        assert_eq!(encode_scene(0, 120), [0xB0, 0x00, 0x00, 0xC0, 0x77]);
    }

    #[test]
    fn parses_across_chunks_with_running_status_and_noise() {
        let mut p = Parser::new();
        let mut msg = encode_set(0, Nrpn { msb: 0x40, lsb: 0x01 }, 15196);
        // Real-time byte in the middle, and a note on from another source before it.
        msg.insert(5, 0xFE);
        let mut bytes = vec![0x90, 0x3C, 0x40];
        bytes.extend(&msg);
        let (a, b) = bytes.split_at(7);
        let mut ev = p.feed(a);
        ev.extend(p.feed(b));
        assert_eq!(
            ev,
            vec![Event::Value {
                channel: 0,
                param: Nrpn { msb: 0x40, lsb: 0x01 },
                value: 15196
            }]
        );
        // Running status: after a first full control change, later ones omit the status byte.
        let ev = p.feed(&[0xB1, 0x63, 0x00, 0x62, 0x44, 0x06, 0x00, 0x26, 0x01]);
        assert_eq!(
            ev,
            vec![Event::Value {
                channel: 1,
                param: Nrpn { msb: 0x00, lsb: 0x44 },
                value: 1
            }]
        );
    }

    #[test]
    fn parses_gets_scenes_and_skips_sysex() {
        let mut p = Parser::new();
        let mut bytes = vec![0xF0, 0x00, 0x00, 0x1A, 0x50, 0xF7];
        bytes.extend(encode_get(3, Nrpn { msb: 0x4F, lsb: 0x21 }));
        bytes.extend(encode_scene(0, 156));
        let ev = p.feed(&bytes);
        assert_eq!(
            ev,
            vec![
                Event::Get {
                    channel: 3,
                    param: Nrpn { msb: 0x4F, lsb: 0x21 }
                },
                Event::Scene { channel: 0, scene: 156 }
            ]
        );
    }
}
