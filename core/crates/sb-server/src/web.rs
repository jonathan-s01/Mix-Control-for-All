// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The web client (spec M9), served on the same port as the sync protocol: a WebSocket
//! handshake goes on to the sync server, and any other request gets a file from the web
//! folder, which is built into the program.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Longest wait for a request's headers.
const HEAD_TIMEOUT: Duration = Duration::from_secs(5);
/// Largest request head accepted.
const MAX_HEAD: usize = 16 * 1024;
/// The page runs only its own scripts and cannot be put in a frame on another site.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; \
    connect-src 'self' ws: wss:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

macro_rules! files {
    ($($path:literal: $kind:literal),* $(,)?) => {
        /// URL path, content type and contents of every file served.
        pub const FILES: &[(&str, &str, &str)] = &[
            $((concat!("/", $path), $kind, include_str!(concat!("../../../../web/", $path)))),*
        ];
    };
}

files! {
    "index.html": "text/html; charset=utf-8",
    "style.css": "text/css; charset=utf-8",
    "icon.svg": "image/svg+xml",
    "js/announcer.js": "text/javascript; charset=utf-8",
    "js/client.js": "text/javascript; charset=utf-8",
    "js/controls.js": "text/javascript; charset=utf-8",
    "js/kiosk.js": "text/javascript; charset=utf-8",
    "js/editor.js": "text/javascript; charset=utf-8",
    "js/graphs.js": "text/javascript; charset=utf-8",
    "js/dashboard.js": "text/javascript; charset=utf-8",
    "js/dashlayout.js": "text/javascript; charset=utf-8",
    "js/main.js": "text/javascript; charset=utf-8",
    "js/pages.js": "text/javascript; charset=utf-8",
    "js/snapshots.js": "text/javascript; charset=utf-8",
    "js/wizard.js": "text/javascript; charset=utf-8",
    "js/values.js": "text/javascript; charset=utf-8",
}

/// Answers a web request. Returns the stream untouched if it is a WebSocket handshake that
/// may go ahead, or None once the request is dealt with.
pub async fn route(mut stream: TcpStream) -> Option<TcpStream> {
    let head = tokio::time::timeout(HEAD_TIMEOUT, peek_head(&stream)).await.ok()??;
    let mut headers = [httparse::EMPTY_HEADER; 100];
    let mut r = httparse::Request::new(&mut headers);
    if r.parse(&head).is_err() {
        return None;
    }
    let header = |name: &str| {
        r.headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .and_then(|h| std::str::from_utf8(h.value).ok())
    };
    let answer = if header("upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket")) {
        if same_site(header("origin"), header("host")) {
            return Some(stream);
        }
        tracing::warn!("Refused a connection from the web page {:?}.", header("origin"));
        respond(
            "403 Forbidden",
            "text/plain",
            "Another website cannot connect here.",
            true,
        )
    } else {
        let method = r.method.unwrap_or("");
        let path = r.path.unwrap_or("").split('?').next().unwrap_or("");
        let path = if path == "/" { "/index.html" } else { path };
        match FILES.iter().find(|f| f.0 == path) {
            _ if !matches!(method, "GET" | "HEAD") => {
                respond("405 Method Not Allowed", "text/plain", "Only GET works here.", true)
            }
            Some((_, kind, text)) => respond("200 OK", kind, text, method == "GET"),
            None => respond("404 Not Found", "text/plain", "There is no such page.", method == "GET"),
        }
    };
    // Read what was only peeked at: closing with unread data would cut the answer off.
    let mut seen = vec![0; head.len()];
    let _ = stream.read_exact(&mut seen).await;
    let _ = stream.write_all(answer.as_bytes()).await;
    let _ = stream.shutdown().await;
    None
}

/// Waits for the whole request head without taking it off the stream.
async fn peek_head(stream: &TcpStream) -> Option<Vec<u8>> {
    let mut buf = vec![0; MAX_HEAD];
    loop {
        let n = stream.peek(&mut buf).await.ok()?;
        if let Some(end) = buf[..n].windows(4).position(|w| w == b"\r\n\r\n") {
            buf.truncate(end + 4);
            return Some(buf);
        }
        if n == 0 || n == MAX_HEAD {
            return None;
        }
        // Peeking again returns the same bytes at once, so give the rest time to arrive.
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Browsers say which site a page came from. Only our own page may connect; apps send no
/// origin. Without this, any website open on this network could try to pair.
fn same_site(origin: Option<&str>, host: Option<&str>) -> bool {
    let Some(origin) = origin else { return true };
    match (origin.split_once("://"), host) {
        (Some((_, o)), Some(h)) => o.eq_ignore_ascii_case(h),
        _ => false,
    }
}

fn respond(status: &str, kind: &str, body: &str, with_body: bool) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\
         Cache-Control: no-cache\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\
         Content-Security-Policy: {POLICY}\r\n\r\n{}",
        body.len(),
        if with_body { body } else { "" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_script_is_served() {
        let web = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../web/js");
        for e in std::fs::read_dir(web).unwrap() {
            let name = format!("/js/{}", e.unwrap().file_name().to_string_lossy());
            assert!(FILES.iter().any(|f| f.0 == name), "{name} is missing from FILES");
        }
    }

    #[test]
    fn only_our_own_page_or_an_app_may_connect() {
        let host = Some("192.168.1.20:8650");
        assert!(same_site(None, host));
        assert!(same_site(Some("http://192.168.1.20:8650"), host));
        assert!(!same_site(Some("http://192.168.1.20"), host));
        assert!(!same_site(Some("https://example.com"), host));
        assert!(!same_site(Some("null"), host));
        assert!(!same_site(Some("http://a"), None));
    }
}
