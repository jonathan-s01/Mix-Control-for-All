//! OSC over a TCP stream. TCP has no message boundaries, so OSC says how to mark them:
//! OSC 1.0 puts the size in front (four bytes, big-endian), OSC 1.1 wraps each packet in
//! SLIP (END bytes, with END and ESC inside the packet escaped). Devices differ, so the
//! device entry says which one (osc_framing: "size" or "slip").

const END: u8 = 0xC0;
const ESC: u8 = 0xDB;
const ESC_END: u8 = 0xDC;
const ESC_ESC: u8 = 0xDD;
/// Bigger than this is a broken stream, not an OSC packet.
const MAX_PACKET: usize = 1 << 20;

/// How packets are marked on a TCP stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framing {
    /// OSC 1.0: a four-byte length in front.
    Size,
    /// OSC 1.1: SLIP.
    Slip,
}

impl Framing {
    /// "size" or "slip".
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "size" => Some(Self::Size),
            "slip" => Some(Self::Slip),
            _ => None,
        }
    }
}

/// Wraps one OSC packet for the wire.
pub fn frame(f: Framing, packet: &[u8]) -> Vec<u8> {
    match f {
        Framing::Size => {
            let mut v = (packet.len() as u32).to_be_bytes().to_vec();
            v.extend_from_slice(packet);
            v
        }
        Framing::Slip => {
            let mut v = Vec::with_capacity(packet.len() + 2);
            v.push(END);
            for &b in packet {
                match b {
                    END => v.extend_from_slice(&[ESC, ESC_END]),
                    ESC => v.extend_from_slice(&[ESC, ESC_ESC]),
                    b => v.push(b),
                }
            }
            v.push(END);
            v
        }
    }
}

/// Takes bytes as they arrive and gives back whole packets.
pub struct Decoder {
    f: Framing,
    buf: Vec<u8>,
}

impl Decoder {
    /// A decoder for this framing.
    pub fn new(f: Framing) -> Self {
        Self { f, buf: Vec::new() }
    }

    /// Adds bytes and returns the packets they completed. A stream that cannot be right
    /// (a size past the limit) is dropped and decoding starts again from what comes next.
    pub fn push(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        match self.f {
            Framing::Size => {
                self.buf.extend_from_slice(data);
                loop {
                    if self.buf.len() < 4 {
                        break;
                    }
                    let n = u32::from_be_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]) as usize;
                    if n > MAX_PACKET {
                        self.buf.clear();
                        break;
                    }
                    if self.buf.len() < 4 + n {
                        break;
                    }
                    out.push(self.buf[4..4 + n].to_vec());
                    self.buf.drain(..4 + n);
                }
            }
            Framing::Slip => {
                for &b in data {
                    if b == END {
                        if !self.buf.is_empty() {
                            out.push(unescape(&std::mem::take(&mut self.buf)));
                        }
                    } else if self.buf.len() < 2 * MAX_PACKET {
                        self.buf.push(b);
                    } else {
                        self.buf.clear();
                    }
                }
            }
        }
        out
    }
}

fn unescape(raw: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(raw.len());
    let mut it = raw.iter();
    while let Some(&b) = it.next() {
        if b == ESC {
            match it.next() {
                Some(&ESC_END) => v.push(END),
                Some(&ESC_ESC) => v.push(ESC),
                Some(&o) => v.push(o),
                None => {}
            }
        } else {
            v.push(b);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_framing_round_trips_across_chunks() {
        let a = frame(Framing::Size, b"/a\0\0,\0\0\0");
        let b = frame(Framing::Size, b"/b\0\0");
        let all = [a, b].concat();
        let mut d = Decoder::new(Framing::Size);
        let mut got = Vec::new();
        for c in all.chunks(3) {
            got.extend(d.push(c));
        }
        assert_eq!(got, vec![b"/a\0\0,\0\0\0".to_vec(), b"/b\0\0".to_vec()]);
    }

    #[test]
    fn slip_escapes_end_and_esc_and_ignores_empty_frames() {
        let packet = vec![1, END, 2, ESC, 3];
        let wire = frame(Framing::Slip, &packet);
        assert_eq!(wire, vec![END, 1, ESC, ESC_END, 2, ESC, ESC_ESC, 3, END]);
        let mut d = Decoder::new(Framing::Slip);
        let mut got = d.push(&[END, END]);
        for c in wire.chunks(2) {
            got.extend(d.push(c));
        }
        assert_eq!(got, vec![packet]);
    }

    #[test]
    fn an_impossible_size_resets_instead_of_waiting_forever() {
        let mut d = Decoder::new(Framing::Size);
        assert!(d.push(&[0xFF, 0xFF, 0xFF, 0xFF, 1, 2]).is_empty());
        assert_eq!(d.push(&frame(Framing::Size, b"/x\0\0")), vec![b"/x\0\0".to_vec()]);
    }
}
