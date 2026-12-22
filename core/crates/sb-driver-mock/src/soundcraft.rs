// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A fake Soundcraft Ui24R: a WebSocket carrying `3:::` text lines.
//!
//! On connecting it sends its whole state, one `SETD^key^value` or `SETS^key^value` line per
//! value. It stores sets, forwards them to the other connected clients (not back to the
//! sender), counts `ALIVE` lines, can inject a change as if made on another client, and can drop
//! every connection to simulate an unplug. Its key list is written here on its own, apart from
//! the driver, which learns the channel counts from the dump.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message as Frame;

/// Options for the fake mixer.
#[derive(Debug, Clone)]
pub struct MockSoundcraftOptions {
    /// Address to bind, for example 127.0.0.1:0 for a free port, or 0.0.0.0:80.
    pub bind: SocketAddr,
    /// Inputs (24 on a Ui24R, 16 on a Ui16, 12 on a Ui12).
    pub inputs: usize,
    /// Aux buses.
    pub auxes: usize,
    /// Fill the first input names with demo names.
    pub demo_names: bool,
}

impl Default for MockSoundcraftOptions {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:0".parse().unwrap(),
            inputs: 24,
            auxes: 10,
            demo_names: false,
        }
    }
}

struct State {
    values: BTreeMap<String, (bool, String)>,
    clients: Vec<(u64, mpsc::UnboundedSender<String>)>,
    next_id: u64,
    online: bool,
    alive: usize,
    received: Vec<String>,
}

/// A running fake Ui mixer.
pub struct MockSoundcraft {
    addr: SocketAddr,
    state: Arc<Mutex<State>>,
    task: JoinHandle<()>,
}

fn default_state(o: &MockSoundcraftOptions) -> BTreeMap<String, (bool, String)> {
    let mut v = BTreeMap::new();
    let mut set = |k: String, s: &str| {
        v.insert(k, (false, s.to_string()));
    };
    let demo = [
        "Vocal 1",
        "Vocal 2",
        "Guitar",
        "Bass",
        "Keys",
        "Kick",
        "Snare",
        "Overheads",
    ];
    for n in 0..o.inputs {
        set(format!("i.{n}.mix"), "0.75");
        set(format!("i.{n}.mute"), "0");
        set(format!("i.{n}.pan"), "0.5");
        set(format!("i.{n}.solo"), "0");
        for a in 0..o.auxes {
            set(format!("i.{n}.aux.{a}.value"), "0");
        }
        for f in 0..4 {
            set(format!("i.{n}.fx.{f}.value"), "0");
        }
    }
    for n in 0..2 {
        set(format!("l.{n}.mix"), "0.75");
        set(format!("l.{n}.mute"), "0");
        set(format!("l.{n}.pan"), "0.5");
        set(format!("p.{n}.mix"), "0.75");
        set(format!("p.{n}.mute"), "0");
    }
    for n in 0..o.auxes {
        set(format!("a.{n}.mix"), "0.75");
        set(format!("a.{n}.mute"), "0");
        set(format!("a.{n}.pan"), "0.5");
    }
    for n in 0..4 {
        set(format!("f.{n}.mix"), "0.75");
        set(format!("f.{n}.mute"), "0");
    }
    for n in 0..6 {
        set(format!("s.{n}.mix"), "0.75");
        set(format!("s.{n}.mute"), "0");
        set(format!("v.{n}.mix"), "0.75");
        set(format!("v.{n}.mute"), "0");
    }
    set("m.mix".into(), "0.75");
    set("m.pan".into(), "0.5");
    set("mgmask".into(), "0");
    // Names and identity are strings.
    let mut s = |k: String, x: &str| {
        v.insert(k, (true, x.to_string()));
    };
    s("model".into(), "ui24");
    s("firmware".into(), "1.5.5");
    for n in 0..o.inputs {
        let name = if o.demo_names {
            demo.get(n).copied().unwrap_or("")
        } else {
            ""
        };
        s(format!("i.{n}.name"), name);
    }
    for (prefix, count) in [("l", 2), ("p", 2), ("f", 4), ("s", 6), ("a", o.auxes), ("v", 6)] {
        for n in 0..count {
            v.insert(format!("{prefix}.{n}.name"), (true, String::new()));
        }
    }
    v
}

fn line(is_str: bool, key: &str, value: &str) -> String {
    format!("{}^{key}^{value}", if is_str { "SETS" } else { "SETD" })
}

impl MockSoundcraft {
    /// Starts the fake mixer.
    pub async fn start(opts: MockSoundcraftOptions) -> std::io::Result<Self> {
        let listener = TcpListener::bind(opts.bind).await?;
        let addr = listener.local_addr()?;
        let state = Arc::new(Mutex::new(State {
            values: default_state(&opts),
            clients: Vec::new(),
            next_id: 0,
            online: true,
            alive: 0,
            received: Vec::new(),
        }));
        let st = state.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                if st.lock().unwrap().online {
                    tokio::spawn(serve(stream, st.clone()));
                }
            }
        });
        Ok(Self { addr, state, task })
    }

    /// The address the mixer listens on.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Current stored text for a key.
    pub fn get(&self, key: &str) -> Option<String> {
        self.state.lock().unwrap().values.get(key).map(|(_, v)| v.clone())
    }

    /// Simulates another client changing a value: stores it and tells every connected client.
    pub fn surface_set(&self, key: &str, value: &str) {
        let mut st = self.state.lock().unwrap();
        let is_str = st.values.get(key).is_some_and(|(s, _)| *s);
        st.values.insert(key.to_string(), (is_str, value.to_string()));
        let msg = format!("3:::{}", line(is_str, key, value));
        for (_, tx) in &st.clients {
            let _ = tx.send(msg.clone());
        }
    }

    /// Simulates unplugging (false) and replugging (true): going offline drops every connection
    /// and refuses new ones.
    pub fn set_online(&self, online: bool) {
        let mut st = self.state.lock().unwrap();
        st.online = online;
        if !online {
            st.clients.clear();
        }
    }

    /// Number of connected clients.
    pub fn client_count(&self) -> usize {
        self.state.lock().unwrap().clients.len()
    }

    /// Number of `ALIVE` lines received.
    pub fn alive_count(&self) -> usize {
        self.state.lock().unwrap().alive
    }

    /// Every set line received (`SETD^key^value`), in order.
    pub fn received(&self) -> Vec<String> {
        self.state.lock().unwrap().received.clone()
    }
}

impl Drop for MockSoundcraft {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(stream: TcpStream, state: Arc<Mutex<State>>) {
    let Ok(ws) = accept_async(stream).await else { return };
    let (mut sink, mut source) = ws.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let id = {
        let mut st = state.lock().unwrap();
        st.next_id += 1;
        let id = st.next_id;
        // The whole state, a few lines to a frame, as the real mixer sends it.
        let all: Vec<String> = st.values.iter().map(|(k, (s, v))| line(*s, k, v)).collect();
        for chunk in all.chunks(40) {
            let _ = tx.send(format!("3:::{}", chunk.join("\n")));
        }
        st.clients.push((id, tx.clone()));
        id
    };
    let writer = tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            if sink.send(Frame::Text(m.into())).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });
    while let Some(Ok(frame)) = source.next().await {
        let Frame::Text(t) = frame else { continue };
        let mut st = state.lock().unwrap();
        if !st.clients.iter().any(|(i, _)| *i == id) {
            break;
        }
        let Some(body) = t.as_str().strip_prefix("3:::") else {
            continue;
        };
        for l in body.split('\n') {
            if l == "ALIVE" {
                st.alive += 1;
                continue;
            }
            let mut p = l.splitn(3, '^');
            if let (Some(cmd @ ("SETD" | "SETS")), Some(k), Some(v)) = (p.next(), p.next(), p.next()) {
                st.received.push(l.to_string());
                st.values.insert(k.to_string(), (cmd == "SETS", v.to_string()));
                let msg = format!("3:::{l}");
                for (other, t) in &st.clients {
                    if *other != id {
                        let _ = t.send(msg.clone());
                    }
                }
            }
        }
    }
    state.lock().unwrap().clients.retain(|(i, _)| *i != id);
    writer.abort();
}
