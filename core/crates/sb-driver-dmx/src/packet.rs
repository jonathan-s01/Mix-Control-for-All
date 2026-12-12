// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Art-Net ArtDmx and sACN (ANSI E1.31) data packets. VERIFY against a real node (spec 21).

/// Art-Net UDP port.
pub const ARTNET_PORT: u16 = 6454;
/// sACN UDP port.
pub const SACN_PORT: u16 = 5568;

/// An ArtDmx packet for a 15-bit port address (net, sub-net and universe).
pub fn artdmx(universe: u16, sequence: u8, data: &[u8]) -> Vec<u8> {
    let len = data.len().clamp(2, 512);
    let len = len + len % 2; // Art-Net wants an even length.
    let mut p = Vec::with_capacity(18 + len);
    p.extend_from_slice(b"Art-Net\0");
    p.extend_from_slice(&0x5000u16.to_le_bytes()); // OpDmx
    p.extend_from_slice(&[0, 14]); // Protocol version 14
    p.push(sequence);
    p.push(0); // Physical
    p.push((universe & 0xFF) as u8); // SubUni
    p.push(((universe >> 8) & 0x7F) as u8); // Net
    p.extend_from_slice(&(len as u16).to_be_bytes());
    let mut d = data.to_vec();
    d.resize(len, 0);
    p.extend_from_slice(&d);
    p
}

/// An E1.31 data packet with start code 0.
pub fn e131(universe: u16, sequence: u8, cid: &[u8; 16], source: &str, priority: u8, data: &[u8]) -> Vec<u8> {
    let slots = data.len().min(512);
    let total = 126 + slots;
    let flags_len = |len: usize| (0x7000 | (len as u16 & 0x0FFF)).to_be_bytes();
    let mut p = Vec::with_capacity(total);
    // Root layer.
    p.extend_from_slice(&0x0010u16.to_be_bytes());
    p.extend_from_slice(&0u16.to_be_bytes());
    p.extend_from_slice(b"ASC-E1.17\0\0\0");
    p.extend_from_slice(&flags_len(total - 16));
    p.extend_from_slice(&4u32.to_be_bytes());
    p.extend_from_slice(cid);
    // Framing layer.
    p.extend_from_slice(&flags_len(total - 38));
    p.extend_from_slice(&2u32.to_be_bytes());
    let mut name = [0u8; 64];
    for (i, b) in source.bytes().take(63).enumerate() {
        name[i] = b;
    }
    p.extend_from_slice(&name);
    p.push(priority.min(200));
    p.extend_from_slice(&0u16.to_be_bytes()); // Sync address
    p.push(sequence);
    p.push(0); // Options
    p.extend_from_slice(&universe.to_be_bytes());
    // DMP layer.
    p.extend_from_slice(&flags_len(total - 115));
    p.push(0x02);
    p.push(0xA1);
    p.extend_from_slice(&0u16.to_be_bytes());
    p.extend_from_slice(&1u16.to_be_bytes());
    p.extend_from_slice(&((slots + 1) as u16).to_be_bytes());
    p.push(0); // Start code
    p.extend_from_slice(&data[..slots]);
    p
}

/// The sACN multicast group for a universe: 239.255.high.low.
pub fn sacn_multicast(universe: u16) -> std::net::Ipv4Addr {
    std::net::Ipv4Addr::new(239, 255, (universe >> 8) as u8, (universe & 0xFF) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artdmx_layout() {
        let p = artdmx(0x0123, 7, &[255, 128, 1]);
        assert_eq!(&p[..8], b"Art-Net\0");
        assert_eq!(&p[8..10], &[0x00, 0x50]);
        assert_eq!(&p[10..12], &[0, 14]);
        assert_eq!(p[12], 7);
        assert_eq!(&p[14..16], &[0x23, 0x01]);
        assert_eq!(&p[16..18], &[0, 4]);
        assert_eq!(&p[18..], &[255, 128, 1, 0]);
    }

    #[test]
    fn e131_layout() {
        let data = [0u8; 512];
        let p = e131(1, 9, &[7; 16], "Switchboard", 100, &data);
        assert_eq!(p.len(), 638);
        assert_eq!(&p[4..16], b"ASC-E1.17\0\0\0");
        assert_eq!(&p[16..18], &[0x72, 0x6E]);
        assert_eq!(&p[38..40], &[0x72, 0x58]);
        assert_eq!(&p[44..55], b"Switchboard");
        assert_eq!(p[108], 100);
        assert_eq!(p[111], 9);
        assert_eq!(&p[113..115], &[0, 1]);
        assert_eq!(&p[115..117], &[0x72, 0x0B]);
        assert_eq!(&p[123..125], &[0x02, 0x01]);
        assert_eq!(p[125], 0);
        assert_eq!(sacn_multicast(258), std::net::Ipv4Addr::new(239, 255, 1, 2));
    }
}
