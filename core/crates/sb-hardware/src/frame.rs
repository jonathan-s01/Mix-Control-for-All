// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Length-prefixed CBOR framing (spec 11): four bytes big-endian length, then the message.

use serde::{Serialize, de::DeserializeOwned};

/// The largest message accepted, to stop a bad device filling memory.
pub const MAX_FRAME: usize = 64 * 1024;

/// A framing failure.
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    /// The length is over the limit.
    #[error("message of {0} bytes is too large")]
    TooLarge(usize),
    /// The bytes are not valid CBOR for the message.
    #[error("bad message: {0}")]
    Bad(String),
}

/// Encode one message with its length.
pub fn encode<T: Serialize>(msg: &T) -> Result<Vec<u8>, FrameError> {
    let mut body = Vec::new();
    ciborium::into_writer(msg, &mut body).map_err(|e| FrameError::Bad(e.to_string()))?;
    if body.len() > MAX_FRAME {
        return Err(FrameError::TooLarge(body.len()));
    }
    let mut out = (body.len() as u32).to_be_bytes().to_vec();
    out.extend(body);
    Ok(out)
}

/// Collects bytes as they arrive and yields whole messages.
#[derive(Debug, Default)]
pub struct Decoder {
    buf: Vec<u8>,
}

impl Decoder {
    /// A new decoder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add bytes. Returns every complete message, in order. A message that fails to decode is
    /// returned as an error and skipped; an oversize length is fatal and clears the buffer.
    pub fn push<T: DeserializeOwned>(&mut self, bytes: &[u8]) -> Vec<Result<T, FrameError>> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        loop {
            if self.buf.len() < 4 {
                break;
            }
            let len = u32::from_be_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]) as usize;
            if len > MAX_FRAME {
                self.buf.clear();
                out.push(Err(FrameError::TooLarge(len)));
                break;
            }
            if self.buf.len() < 4 + len {
                break;
            }
            let body: Vec<u8> = self.buf.drain(..4 + len).skip(4).collect();
            out.push(ciborium::from_reader(body.as_slice()).map_err(|e| FrameError::Bad(e.to_string())));
        }
        out
    }
}
