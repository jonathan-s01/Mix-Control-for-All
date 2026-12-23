// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! OCP.1, the AES70 wire format on TCP, as far as a controller needs it.
//!
//! Written from the public AES70-3 layout as read through the open source reference
//! implementation AES70.js (GPL-2.0; read only to learn the layout, no code taken). Nothing here has
//! been checked against a real device: see spec/verify.md, items A70-1 onward.
//!
//! All numbers are big endian. A message is a 10 byte header followed by one or more PDUs of
//! the same type:
//! sync byte 0x3B, protocol version u16, size u32 (everything after the sync byte), PDU type
//! u8, PDU count u16.

/// First byte of every message.
pub const SYNC: u8 = 0x3B;
/// Protocol version this driver sends (the 2015 edition, which every device should accept).
pub const PROTOCOL_VERSION: u16 = 1;
/// Size of the message header.
pub const HEADER: usize = 10;

/// PDU type: command, no response wanted.
pub const T_COMMAND: u8 = 0;
/// PDU type: command, response required.
pub const T_COMMAND_RRQ: u8 = 1;
/// PDU type: notification (an event).
pub const T_NOTIFICATION: u8 = 2;
/// PDU type: response.
pub const T_RESPONSE: u8 = 3;
/// PDU type: keep alive.
pub const T_KEEPALIVE: u8 = 4;

/// A command from a controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// Matches the response to the command.
    pub handle: u32,
    /// Object number the command goes to.
    pub target: u32,
    /// Level of the class that defines the method.
    pub level: u16,
    /// Index of the method within that level.
    pub index: u16,
    /// Number of parameters.
    pub count: u8,
    /// Encoded parameters.
    pub params: Vec<u8>,
}

/// A response from a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// Handle of the command answered.
    pub handle: u32,
    /// Status: 0 is OK.
    pub status: u8,
    /// Number of parameters.
    pub count: u8,
    /// Encoded parameters.
    pub params: Vec<u8>,
}

/// An event from a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    /// Object number of the subscriber the event is delivered to.
    pub target: u32,
    /// Method level delivered to.
    pub level: u16,
    /// Method index delivered to.
    pub index: u16,
    /// Context given when subscribing.
    pub context: Vec<u8>,
    /// Object that emitted the event.
    pub emitter: u32,
    /// Level of the class that defines the event.
    pub event_level: u16,
    /// Index of the event.
    pub event_index: u16,
    /// Event data.
    pub data: Vec<u8>,
}

/// One PDU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pdu {
    /// A command (either kind).
    Command(Command),
    /// A response.
    Response(Response),
    /// An event.
    Notification(Notification),
    /// A keep alive, with the heartbeat time in milliseconds.
    KeepAlive(u32),
}

/// Writes parameters.
#[derive(Debug, Default, Clone)]
pub struct W(pub Vec<u8>);

impl W {
    /// An empty writer.
    pub fn new() -> Self {
        Self::default()
    }
    /// Writes one byte.
    pub fn u8(mut self, v: u8) -> Self {
        self.0.push(v);
        self
    }
    /// Writes a 16 bit number.
    pub fn u16(mut self, v: u16) -> Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    /// Writes a 32 bit number.
    pub fn u32(mut self, v: u32) -> Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    /// Writes a signed 32 bit number.
    pub fn i32(mut self, v: i32) -> Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    /// Writes a 32 bit float.
    pub fn f32(mut self, v: f32) -> Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    /// Writes an OcaString: character count, then UTF-8.
    pub fn string(mut self, s: &str) -> Self {
        self.0
            .extend_from_slice(&(s.chars().count().min(0xFFFF) as u16).to_be_bytes());
        self.0.extend_from_slice(s.as_bytes());
        self
    }
    /// Writes an empty OcaBlob.
    pub fn empty_blob(self) -> Self {
        self.u16(0)
    }
    /// Writes an OcaEvent: emitter, event level, event index.
    pub fn event(self, emitter: u32, level: u16, index: u16) -> Self {
        self.u32(emitter).u16(level).u16(index)
    }
    /// The bytes.
    pub fn done(self) -> Vec<u8> {
        self.0
    }
}

/// Reads parameters. Every read fails with a message instead of panicking on short data.
#[derive(Debug, Clone)]
pub struct R<'a> {
    b: &'a [u8],
    pos: usize,
}

/// Result of a read.
pub type RResult<T> = Result<T, String>;

impl<'a> R<'a> {
    /// A reader over these bytes.
    pub fn new(b: &'a [u8]) -> Self {
        Self { b, pos: 0 }
    }
    /// Bytes not yet read.
    pub fn rest(&self) -> &'a [u8] {
        &self.b[self.pos..]
    }
    fn take(&mut self, n: usize) -> RResult<&'a [u8]> {
        let end = self.pos.checked_add(n).filter(|e| *e <= self.b.len());
        let end = end.ok_or_else(|| "The device sent a reply that was too short.".to_string())?;
        let s = &self.b[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    /// Reads one byte.
    pub fn u8(&mut self) -> RResult<u8> {
        Ok(self.take(1)?[0])
    }
    /// Reads a 16 bit number.
    pub fn u16(&mut self) -> RResult<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    /// Reads a 32 bit number.
    pub fn u32(&mut self) -> RResult<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    /// Reads a signed 32 bit number.
    pub fn i32(&mut self) -> RResult<i32> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    /// Reads a 32 bit float.
    pub fn f32(&mut self) -> RResult<f32> {
        Ok(f32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    /// Reads an OcaString.
    pub fn string(&mut self) -> RResult<String> {
        let chars = self.u16()? as usize;
        // The count is characters, not bytes: walk the UTF-8 to find where the text ends.
        let rest = self.rest();
        let mut end = 0;
        for _ in 0..chars {
            let first = *rest.get(end).ok_or("The device sent a text that was too short.")?;
            end += match first {
                0..=0x7F => 1,
                0xC0..=0xDF => 2,
                0xE0..=0xEF => 3,
                _ => 4,
            };
        }
        let bytes = self.take(end)?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }
    /// Reads a class ID: count, then that many 16 bit numbers.
    pub fn class_id(&mut self) -> RResult<Vec<u16>> {
        let n = self.u16()? as usize;
        (0..n).map(|_| self.u16()).collect()
    }
    /// Reads an OcaBlob and returns its bytes.
    pub fn blob(&mut self) -> RResult<&'a [u8]> {
        let n = self.u16()? as usize;
        self.take(n)
    }
}

fn message(kind: u8, count: u16, body: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(HEADER + body.len());
    m.push(SYNC);
    m.extend_from_slice(&PROTOCOL_VERSION.to_be_bytes());
    m.extend_from_slice(&((9 + body.len()) as u32).to_be_bytes());
    m.push(kind);
    m.extend_from_slice(&count.to_be_bytes());
    m.extend_from_slice(body);
    m
}

/// A message holding one command that wants a response.
pub fn encode_command(c: &Command) -> Vec<u8> {
    let mut b = Vec::with_capacity(17 + c.params.len());
    b.extend_from_slice(&((17 + c.params.len()) as u32).to_be_bytes());
    b.extend_from_slice(&c.handle.to_be_bytes());
    b.extend_from_slice(&c.target.to_be_bytes());
    b.extend_from_slice(&c.level.to_be_bytes());
    b.extend_from_slice(&c.index.to_be_bytes());
    b.push(c.count);
    b.extend_from_slice(&c.params);
    message(T_COMMAND_RRQ, 1, &b)
}

/// A message holding one response.
pub fn encode_response(r: &Response) -> Vec<u8> {
    let mut b = Vec::with_capacity(10 + r.params.len());
    b.extend_from_slice(&((10 + r.params.len()) as u32).to_be_bytes());
    b.extend_from_slice(&r.handle.to_be_bytes());
    b.push(r.status);
    b.push(r.count);
    b.extend_from_slice(&r.params);
    message(T_RESPONSE, 1, &b)
}

/// A message holding one notification.
pub fn encode_notification(n: &Notification) -> Vec<u8> {
    let size = 23 + n.context.len() + n.data.len();
    let mut b = Vec::with_capacity(size);
    b.extend_from_slice(&(size as u32).to_be_bytes());
    b.extend_from_slice(&n.target.to_be_bytes());
    b.extend_from_slice(&n.level.to_be_bytes());
    b.extend_from_slice(&n.index.to_be_bytes());
    b.push(2);
    b.extend_from_slice(&(n.context.len() as u16).to_be_bytes());
    b.extend_from_slice(&n.context);
    b.extend_from_slice(&n.emitter.to_be_bytes());
    b.extend_from_slice(&n.event_level.to_be_bytes());
    b.extend_from_slice(&n.event_index.to_be_bytes());
    b.extend_from_slice(&n.data);
    message(T_NOTIFICATION, 1, &b)
}

/// A keep alive message. Whole seconds use the short form.
#[allow(unknown_lints, clippy::manual_is_multiple_of)]
pub fn encode_keepalive(millis: u32) -> Vec<u8> {
    if millis % 1000 == 0 {
        message(T_KEEPALIVE, 1, &((millis / 1000) as u16).to_be_bytes())
    } else {
        message(T_KEEPALIVE, 1, &millis.to_be_bytes())
    }
}

/// Splits a byte stream into messages.
#[derive(Debug, Default)]
pub struct Framer {
    buf: Vec<u8>,
}

impl Framer {
    /// Adds bytes read from the connection.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// The next whole message as its PDUs, `Ok(None)` if more bytes are needed, or an error
    /// if the stream is not OCP.1 (the connection should then be closed).
    pub fn next_message(&mut self) -> Result<Option<Vec<Pdu>>, String> {
        if self.buf.len() < HEADER {
            return Ok(None);
        }
        if self.buf[0] != SYNC {
            return Err("The device sent something that is not AES70.".into());
        }
        let size = u32::from_be_bytes(self.buf[3..7].try_into().unwrap()) as usize;
        if !(9..=1 << 22).contains(&size) {
            return Err("The device sent a message of an impossible size.".into());
        }
        let total = size + 1;
        if self.buf.len() < total {
            return Ok(None);
        }
        let kind = self.buf[7];
        let count = u16::from_be_bytes(self.buf[8..10].try_into().unwrap()) as usize;
        let body: Vec<u8> = self.buf[HEADER..total].to_vec();
        self.buf.drain(..total);
        decode_pdus(kind, count, &body).map(Some)
    }
}

fn decode_pdus(kind: u8, count: usize, body: &[u8]) -> Result<Vec<Pdu>, String> {
    let mut out = Vec::with_capacity(count);
    let mut r = R::new(body);
    if kind == T_KEEPALIVE {
        let ms = match body.len() {
            2 => r.u16()? as u32 * 1000,
            4 => r.u32()?,
            _ => return Err("The device sent a bad keep alive.".into()),
        };
        return Ok(vec![Pdu::KeepAlive(ms)]);
    }
    for _ in 0..count {
        let size = r.u32()? as usize;
        let rest = size.checked_sub(4).ok_or("A message part had an impossible size.")?;
        let part = r.take(rest)?;
        let mut p = R::new(part);
        out.push(match kind {
            T_COMMAND | T_COMMAND_RRQ => {
                let handle = p.u32()?;
                let target = p.u32()?;
                let level = p.u16()?;
                let index = p.u16()?;
                let n = p.u8()?;
                Pdu::Command(Command {
                    handle,
                    target,
                    level,
                    index,
                    count: n,
                    params: p.rest().to_vec(),
                })
            }
            T_RESPONSE => {
                let handle = p.u32()?;
                let status = p.u8()?;
                let n = p.u8()?;
                Pdu::Response(Response {
                    handle,
                    status,
                    count: n,
                    params: p.rest().to_vec(),
                })
            }
            T_NOTIFICATION => {
                let target = p.u32()?;
                let level = p.u16()?;
                let index = p.u16()?;
                let _count = p.u8()?;
                let context = p.blob()?.to_vec();
                let emitter = p.u32()?;
                let event_level = p.u16()?;
                let event_index = p.u16()?;
                Pdu::Notification(Notification {
                    target,
                    level,
                    index,
                    context,
                    emitter,
                    event_level,
                    event_index,
                    data: p.rest().to_vec(),
                })
            }
            _ => return Err("The device sent a message type this driver does not know.".into()),
        });
    }
    Ok(out)
}

/// What a status code means, in words fit to be spoken. Codes are from the AES70 status list.
pub fn status_text(code: u8) -> String {
    let what = match code {
        1 => "the device does not support that",
        2 => "the device is not ready",
        3 => "the device timed out",
        4 => "the device reported a bad format",
        5 => "the device is not reachable",
        6 => "the device does not know that object",
        7 => "the device does not know that method",
        8 => "a parameter was the wrong type",
        9 => "a parameter was out of range",
        10 => "the object is locked",
        11 => "the device is read only",
        12 => "the device rejected the command",
        13 => "the device refused because of its state",
        14 => "the device does not have the object",
        15 => "the device has no permission for that",
        _ => "the device reported an error",
    };
    format!("AES70 error {code}: {what}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_round_trip() {
        let c = Command {
            handle: 7,
            target: 0x1234,
            level: 4,
            index: 2,
            count: 1,
            params: W::new().f32(-6.5).done(),
        };
        let mut f = Framer::default();
        let m = encode_command(&c);
        // Split the bytes to prove partial reads wait.
        f.push(&m[..5]);
        assert_eq!(f.next_message().unwrap(), None);
        f.push(&m[5..]);
        assert_eq!(f.next_message().unwrap(), Some(vec![Pdu::Command(c)]));
        assert_eq!(f.next_message().unwrap(), None);
    }

    #[test]
    fn header_layout_is_as_documented() {
        let m = encode_command(&Command {
            handle: 1,
            target: 100,
            level: 3,
            index: 6,
            count: 0,
            params: vec![],
        });
        assert_eq!(m[0], 0x3B);
        assert_eq!(&m[1..3], &[0, 1]);
        // Size counts everything after the sync byte: 9 header bytes plus the 17 byte command.
        assert_eq!(u32::from_be_bytes(m[3..7].try_into().unwrap()), 26);
        assert_eq!(m[7], T_COMMAND_RRQ);
        assert_eq!(m.len(), 27);
    }

    #[test]
    fn response_and_notification_round_trip() {
        let r = Response {
            handle: 9,
            status: 0,
            count: 1,
            params: W::new().u8(2).done(),
        };
        let n = Notification {
            target: 1055,
            level: 1,
            index: 1,
            context: vec![],
            emitter: 42,
            event_level: 1,
            event_index: 1,
            data: W::new().u16(4).u16(1).f32(3.0).u8(1).done(),
        };
        let mut f = Framer::default();
        f.push(&encode_response(&r));
        f.push(&encode_notification(&n));
        f.push(&encode_keepalive(5000));
        assert_eq!(f.next_message().unwrap(), Some(vec![Pdu::Response(r)]));
        assert_eq!(f.next_message().unwrap(), Some(vec![Pdu::Notification(n)]));
        assert_eq!(f.next_message().unwrap(), Some(vec![Pdu::KeepAlive(5000)]));
    }

    #[test]
    fn strings_count_characters_not_bytes() {
        let bytes = W::new().string("Kick é").u8(9).done();
        let mut r = R::new(&bytes);
        assert_eq!(r.string().unwrap(), "Kick é");
        assert_eq!(r.u8().unwrap(), 9);
    }

    #[test]
    fn short_data_is_an_error_not_a_panic() {
        assert!(R::new(&[1]).u32().is_err());
        assert!(R::new(&[0, 5, b'a']).string().is_err());
        let mut f = Framer::default();
        f.push(&[0x00; 12]);
        assert!(f.next_message().is_err());
    }
}
