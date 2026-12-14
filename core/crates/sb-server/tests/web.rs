// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The web client's files and the sync protocol on one port (milestone M9).

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use sb_engine::Engine;
use sb_server::{ClientStore, Server};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

async fn server() -> SocketAddr {
    let s = Server::new(
        Engine::new(),
        ClientStore::in_memory(),
        "Test",
        Arc::new(|_: &str, _: &str| {}),
    );
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(s.serve(l));
    addr
}

async fn ask(addr: SocketAddr, parts: &[&str]) -> String {
    let mut s = TcpStream::connect(addr).await.unwrap();
    for p in parts {
        s.write_all(p.as_bytes()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let mut out = vec![0; 200_000];
    let mut n = 0;
    // A WebSocket stays open, so stop at the end of the headers there.
    loop {
        let r = tokio::time::timeout(Duration::from_secs(5), s.read(&mut out[n..])).await;
        match r.expect("an answer").unwrap() {
            0 => break,
            k => n += k,
        }
        if out.starts_with(b"HTTP/1.1 101") {
            break;
        }
    }
    String::from_utf8(out[..n].to_vec()).unwrap()
}

#[tokio::test]
async fn serves_the_page_and_its_files() {
    let addr = server().await;
    let a = ask(addr, &["GET / HTTP/1.1\r\nHost: x\r\n\r\n"]).await;
    assert!(a.starts_with("HTTP/1.1 200 OK"), "{a}");
    assert!(a.contains("text/html") && a.contains("Content-Security-Policy") && a.contains("<title>"));
    // A request that arrives in pieces, with a query.
    let a = ask(addr, &["GET /js/main.js?x=1 HT", "TP/1.1\r\nHost: x\r\n", "\r\n"]).await;
    assert!(a.contains("text/javascript"), "{a}");
    let a = ask(addr, &["HEAD / HTTP/1.1\r\n\r\n"]).await;
    assert!(a.starts_with("HTTP/1.1 200") && a.ends_with("\r\n\r\n"));
    for path in ["/../Cargo.toml", "/config.json", "/js/"] {
        let a = ask(addr, &[&format!("GET {path} HTTP/1.1\r\n\r\n")]).await;
        assert!(a.starts_with("HTTP/1.1 404"), "{path}: {a}");
    }
    let a = ask(addr, &["POST / HTTP/1.1\r\n\r\n"]).await;
    assert!(a.starts_with("HTTP/1.1 405"), "{a}");
}

#[tokio::test]
async fn other_websites_cannot_open_a_connection() {
    let addr = server().await;
    let shake = |origin: &str| {
        format!(
            "GET / HTTP/1.1\r\nHost: {addr}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nOrigin: {origin}\r\n\
             Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
        )
    };
    let a = ask(addr, &[&shake("https://example.com")]).await;
    assert!(a.starts_with("HTTP/1.1 403"), "{a}");
    let a = ask(addr, &[&shake(&format!("http://{addr}"))]).await;
    assert!(a.starts_with("HTTP/1.1 101"), "{a}");
}
