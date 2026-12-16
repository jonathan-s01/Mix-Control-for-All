// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Conversion between plain MIDI 1.0 bytes and Universal MIDI Packets (MIDI 1.0 in UMP), which
//! the current CoreMIDI API speaks. The core only understands bytes, so the app converts here.

/// Words in a UMP, by message type (0 to 15).
const WORDS: [usize; 16] = [1, 1, 1, 2, 2, 4, 1, 1, 2, 2, 2, 3, 3, 4, 4, 4];

/// UMP words from the surface into plain MIDI bytes. Unknown message types are skipped.
#[uniffi::export]
pub fn ump_to_midi(words: Vec<u32>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        let ty = (w >> 28) as usize;
        let n = WORDS[ty];
        match ty {
            1 => {
                let status = (w >> 16) as u8;
                out.push(status);
                match status {
                    0xF1 | 0xF3 => out.push((w >> 8) as u8),
                    0xF2 => out.extend([(w >> 8) as u8, w as u8]),
                    _ => {}
                }
            }
            2 => {
                let status = (w >> 16) as u8;
                out.push(status);
                out.push((w >> 8) as u8);
                if !matches!(status & 0xF0, 0xC0 | 0xD0) {
                    out.push(w as u8);
                }
            }
            3 if i + 1 < words.len() => {
                let state = (w >> 20) & 0xF;
                let count = (((w >> 16) & 0xF) as usize).min(6);
                if state == 0 || state == 1 {
                    out.push(0xF0);
                }
                let data = [
                    (w >> 8) as u8,
                    w as u8,
                    (words[i + 1] >> 24) as u8,
                    (words[i + 1] >> 16) as u8,
                    (words[i + 1] >> 8) as u8,
                    words[i + 1] as u8,
                ];
                out.extend_from_slice(&data[..count]);
                if state == 0 || state == 3 {
                    out.push(0xF7);
                }
            }
            _ => {}
        }
        i += n;
    }
    out
}

/// Plain MIDI bytes for the surface into UMP words, on group 0.
#[uniffi::export]
pub fn midi_to_ump(bytes: Vec<u8>) -> Vec<u32> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let at = |k: usize| u32::from(bytes.get(i + k).copied().unwrap_or(0) & 0x7F);
        match b {
            0xF0 => {
                let end = bytes[i..].iter().position(|&x| x == 0xF7).map(|p| i + p);
                let data: Vec<u8> = bytes[i + 1..end.unwrap_or(bytes.len())].to_vec();
                let chunks: Vec<&[u8]> = if data.is_empty() {
                    vec![&[][..]]
                } else {
                    data.chunks(6).collect()
                };
                let last = chunks.len() - 1;
                for (k, c) in chunks.iter().enumerate() {
                    let state: u32 = match (k == 0, k == last) {
                        (true, true) => 0,
                        (true, false) => 1,
                        (false, false) => 2,
                        (false, true) => 3,
                    };
                    let d = |j: usize| u32::from(c.get(j).copied().unwrap_or(0));
                    out.push(0x3000_0000 | state << 20 | (c.len() as u32) << 16 | d(0) << 8 | d(1));
                    out.push(d(2) << 24 | d(3) << 16 | d(4) << 8 | d(5));
                }
                i = end.map_or(bytes.len(), |e| e + 1);
            }
            0x80..=0xEF => {
                let len = if matches!(b & 0xF0, 0xC0 | 0xD0) { 2 } else { 3 };
                out.push(0x2000_0000 | u32::from(b) << 16 | at(1) << 8 | if len == 3 { at(2) } else { 0 });
                i += len;
            }
            0xF1 | 0xF3 => {
                out.push(0x1000_0000 | u32::from(b) << 16 | at(1) << 8);
                i += 2;
            }
            0xF2 => {
                out.push(0x1000_0000 | u32::from(b) << 16 | at(1) << 8 | at(2));
                i += 3;
            }
            0xF6 | 0xF8..=0xFF => {
                out.push(0x1000_0000 | u32::from(b) << 16);
                i += 1;
            }
            _ => i += 1,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_messages_round_trip() {
        for m in [
            vec![0x90u8, 104, 127],
            vec![0xB0, 16, 65],
            vec![0xE3, 0, 64],
            vec![0xC1, 5],
            vec![0xD0, 9],
        ] {
            assert_eq!(ump_to_midi(midi_to_ump(m.clone())), m);
        }
        assert_eq!(midi_to_ump(vec![0x90, 104, 127]), vec![0x2090_687F]);
    }

    #[test]
    fn long_sysex_round_trips_in_pieces() {
        let mut m = vec![0xF0];
        m.extend(1..=20u8);
        m.push(0xF7);
        let u = midi_to_ump(m.clone());
        assert_eq!(u.len(), 8);
        assert_eq!(ump_to_midi(u), m);
        let short = vec![0xF0, 0x00, 0x00, 0x66, 0x14, 0xF7];
        assert_eq!(ump_to_midi(midi_to_ump(short.clone())), short);
    }

    #[test]
    fn several_messages_and_realtime() {
        let m = vec![0x90, 1, 2, 0xF8, 0x80, 1, 0];
        assert_eq!(ump_to_midi(midi_to_ump(m.clone())), m);
    }
}
