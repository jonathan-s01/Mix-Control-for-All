// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A minimal HTTP client: one request per connection, small text answers only.
//!
//! Requests are sent as HTTP/1.0, so the answer is never chunked and ends when the server
//! closes the connection.

use std::io::{Error, ErrorKind, Result};
use std::net::SocketAddr;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Longest wait for a whole request and answer.
pub const TIMEOUT: Duration = Duration::from_secs(3);
/// Largest answer accepted, headers included.
pub const MAX_ANSWER: u64 = 256 * 1024;

/// An HTTP answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// Status code, for example 200.
    pub status: u16,
    /// Body text.
    pub body: String,
}

/// Sends a request with no body and reads the answer.
pub async fn request(to: SocketAddr, method: &str, path: &str) -> Result<Answer> {
    tokio::time::timeout(TIMEOUT, async {
        let mut s = TcpStream::connect(to).await?;
        let head = format!("{method} {path} HTTP/1.0\r\nHost: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        s.write_all(head.as_bytes()).await?;
        let mut raw = Vec::new();
        s.take(MAX_ANSWER + 1).read_to_end(&mut raw).await?;
        parse(&raw)
    })
    .await
    .map_err(|_| Error::from(ErrorKind::TimedOut))?
}

fn parse(raw: &[u8]) -> Result<Answer> {
    let bad = |why: &str| Error::new(ErrorKind::InvalidData, why.to_string());
    if raw.len() as u64 > MAX_ANSWER {
        return Err(bad("the answer is too long"));
    }
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut r = httparse::Response::new(&mut headers);
    let Ok(httparse::Status::Complete(start)) = r.parse(raw) else {
        return Err(bad("the answer is not HTTP"));
    };
    let body = &raw[start..];
    let length = r
        .headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("content-length"))
        .and_then(|h| std::str::from_utf8(h.value).ok()?.trim().parse::<usize>().ok());
    if length.is_some_and(|n| body.len() < n) {
        return Err(bad("the answer was cut short"));
    }
    Ok(Answer {
        status: r.code.unwrap_or(0),
        body: String::from_utf8_lossy(&body[..length.unwrap_or(body.len())]).into_owned(),
    })
}

/// Percent-encodes one part of a URL path.
pub fn encode(part: &str) -> String {
    let mut out = String::new();
    for b in part.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_answers() {
        let a = parse(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").unwrap();
        assert_eq!((a.status, a.body.as_str()), (200, "ok"));
        assert_eq!(parse(b"HTTP/1.1 204 No Content\r\n\r\n").unwrap().status, 204);
        assert!(
            parse(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nok").is_err(),
            "cut short"
        );
        assert!(parse(b"SSH-2.0-OpenSSH").is_err());
        assert!(parse(b"").is_err());
    }

    #[test]
    fn encodes_path_parts() {
        assert_eq!(encode("My OBS/a?é"), "My%20OBS%2Fa%3F%C3%A9");
        assert_eq!(encode("stream_status-1"), "stream_status-1");
    }
}
