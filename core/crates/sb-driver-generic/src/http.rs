// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A small HTTP/1.1 client: one request per connection, plain text only (no TLS yet).

use std::net::SocketAddr;
use std::time::Duration;

use std::sync::Arc;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

/// An answer.
pub struct Answer {
    /// Status code.
    pub status: u16,
    /// Body.
    pub body: Vec<u8>,
}

fn decode_chunked(mut b: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = b.windows(2).position(|w| w == b"\r\n")?;
        let size =
            usize::from_str_radix(std::str::from_utf8(&b[..line_end]).ok()?.split(';').next()?.trim(), 16).ok()?;
        b = &b[line_end + 2..];
        if size == 0 {
            return Some(out);
        }
        if b.len() < size + 2 {
            return None;
        }
        out.extend_from_slice(&b[..size]);
        b = &b[size + 2..];
    }
}

/// Sends one request. `host` goes in the Host header, and is the name the certificate must be
/// for when `tls` is given.
#[allow(clippy::too_many_arguments)]
pub async fn request(
    address: SocketAddr,
    host: &str,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    timeout: Duration,
    tls: Option<Arc<rustls::ClientConfig>>,
) -> std::io::Result<Answer> {
    let io = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
    if method.contains([' ', '\r', '\n']) || path.contains([' ', '\r', '\n']) {
        return Err(io("The request has a space or line break where it cannot be."));
    }
    let work = async {
        let tcp = TcpStream::connect(address).await?;
        match tls {
            None => exchange(tcp, host, method, path, headers, body).await,
            Some(cfg) => {
                let name = rustls::pki_types::ServerName::try_from(host.to_string())
                    .map_err(|_| io("The host name is not usable for an encrypted connection."))?;
                let s = tokio_rustls::TlsConnector::from(cfg)
                    .connect(name, tcp)
                    .await
                    .map_err(|e| {
                        if e.to_string().contains("certificate") {
                            io("The device's certificate is not trusted. If it is home-made, name it in cert_file.")
                        } else {
                            e
                        }
                    })?;
                exchange(s, host, method, path, headers, body).await
            }
        }
    };
    tokio::time::timeout(timeout, work)
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "no answer"))?
}

async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    mut s: S,
    host: &str,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
) -> std::io::Result<Answer> {
    let io = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
    {
        let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAccept: */*\r\n");
        for (k, v) in headers {
            if k.contains(['\r', '\n', ':']) || v.contains(['\r', '\n']) {
                return Err(io("A header has a line break in it."));
            }
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        if let Some(b) = body {
            head.push_str(&format!("Content-Length: {}\r\n", b.len()));
        }
        head.push_str("\r\n");
        s.write_all(head.as_bytes()).await?;
        if let Some(b) = body {
            s.write_all(b).await?;
        }
        let mut raw = Vec::new();
        // Small devices often close an encrypted link without the closing notice. What was read
        // is still used; a cut-short answer is caught below.
        if let Err(e) = s.take(4 << 20).read_to_end(&mut raw).await
            && raw.is_empty()
        {
            return Err(e);
        }
        let mut h = [httparse::EMPTY_HEADER; 64];
        let mut r = httparse::Response::new(&mut h);
        let off = match r.parse(&raw).map_err(|_| io("The device did not answer in HTTP."))? {
            httparse::Status::Complete(n) => n,
            httparse::Status::Partial => return Err(io("The device's answer was cut short.")),
        };
        let chunked = r
            .headers
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("transfer-encoding") && h.value.eq_ignore_ascii_case(b"chunked"));
        let rest = &raw[off..];
        let body = if chunked {
            decode_chunked(rest).ok_or_else(|| io("The device's answer was cut short."))?
        } else {
            rest.to_vec()
        };
        Ok(Answer {
            status: r.code.unwrap_or(0),
            body,
        })
    }
}
