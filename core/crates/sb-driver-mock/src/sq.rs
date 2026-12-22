// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A fake Allen and Heath SQ: MIDI over TCP, NRPN sets and gets, and scene changes.
//!
//! It keeps a value per (MSB, LSB) pair, answers a get with the same four control changes a set
//! uses, tells every other connected client about a set (it does not echo to the sender), can
//! inject a change as if made on the console, and can drop all connections to simulate an
//! unplug. Its own small MIDI reader is written apart from the driver's, so a mistake on either
//! side shows up in tests. Defaults: levels at 0 dB for the main sends and minus infinity for
//! the rest, pans centred, mutes off.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// Options for the fake console.
#[derive(Debug, Clone)]
pub struct MockSqOptions {
    /// Address to bind, for example 127.0.0.1:0 for a free port, or 0.0.0.0:51325.
    pub bind: SocketAddr,
}

impl Default for MockSqOptions {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:0".parse().unwrap(),
        }
    }
}

struct State {
    values: HashMap<(u8, u8), u16>,
    clients: Vec<(u64, mpsc::UnboundedSender<Vec<u8>>)>,
    next_id: u64,
    online: bool,
    scenes: Vec<u16>,
    received: Vec<Vec<u8>>,
}

/// A running fake SQ.
pub struct MockSq {
    addr: SocketAddr,
    state: Arc<Mutex<State>>,
    task: JoinHandle<()>,
}

/// The value a parameter holds before anything sets it.
fn default_value(msb: u8, lsb: u8) -> u16 {
    match msb {
        // Mutes.
        0x00 | 0x02 | 0x04 => 0,
        // Input, group and FX return level to LR: 0 dB. Everything else: minus infinity.
        0x40 if lsb < 0x44 => (0x76 << 7) | 0x5C,
        0x4F => (0x76 << 7) | 0x5C,
        0x40..=0x4E => 0,
        // Pans: centre.
        0x50..=0x5F => (0x3F << 7) | 0x7F,
        _ => 0,
    }
}

fn nrpn_message(channel: u8, msb: u8, lsb: u8, value: u16) -> Vec<u8> {
    let b = 0xB0 | channel;
    vec![
        b,
        0x63,
        msb,
        b,
        0x62,
        lsb,
        b,
        0x06,
        (value >> 7) as u8,
        b,
        0x26,
        (value & 0x7F) as u8,
    ]
}

#[derive(Default)]
struct Reader {
    status: u8,
    data: Vec<u8>,
    ch: [(u8, u8, u8, u8); 16], // msb, lsb, coarse, bank
}

enum Got {
    Set(u8, u8, u8, u16),
    Get(u8, u8, u8),
    Scene(u16),
}

impl Reader {
    fn feed(&mut self, bytes: &[u8]) -> Vec<Got> {
        let mut out = Vec::new();
        for &b in bytes {
            if b >= 0xF8 {
                continue;
            }
            if b & 0x80 != 0 {
                self.status = b;
                self.data.clear();
                continue;
            }
            let need = if self.status & 0xF0 == 0xC0 { 1 } else { 2 };
            self.data.push(b);
            if self.data.len() < need {
                continue;
            }
            let (d0, d1) = (self.data[0], *self.data.get(1).unwrap_or(&0));
            self.data.clear();
            let c = (self.status & 0x0F) as usize;
            match (self.status & 0xF0, d0) {
                (0xB0, 0x63) => self.ch[c].0 = d1,
                (0xB0, 0x62) => self.ch[c].1 = d1,
                (0xB0, 0x06) => self.ch[c].2 = d1,
                (0xB0, 0x00) => self.ch[c].3 = d1,
                (0xB0, 0x26) => out.push(Got::Set(
                    c as u8,
                    self.ch[c].0,
                    self.ch[c].1,
                    (u16::from(self.ch[c].2) << 7) | u16::from(d1),
                )),
                (0xB0, 0x60) if d1 == 0x7F => out.push(Got::Get(c as u8, self.ch[c].0, self.ch[c].1)),
                (0xC0, p) => out.push(Got::Scene(u16::from(self.ch[c].3) * 128 + u16::from(p) + 1)),
                _ => {}
            }
        }
        out
    }
}

impl MockSq {
    /// Starts the fake console.
    pub async fn start(opts: MockSqOptions) -> std::io::Result<Self> {
        let listener = TcpListener::bind(opts.bind).await?;
        let addr = listener.local_addr()?;
        let state = Arc::new(Mutex::new(State {
            values: HashMap::new(),
            clients: Vec::new(),
            next_id: 0,
            online: true,
            scenes: Vec::new(),
            received: Vec::new(),
        }));
        let st = state.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                if !st.lock().unwrap().online {
                    continue; // dropped at once, like an unplugged console
                }
                tokio::spawn(serve(stream, st.clone()));
            }
        });
        Ok(Self { addr, state, task })
    }

    /// The address the console listens on.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Current 14-bit value for a parameter number.
    pub fn get(&self, msb: u8, lsb: u8) -> u16 {
        let st = self.state.lock().unwrap();
        st.values
            .get(&(msb, lsb))
            .copied()
            .unwrap_or_else(|| default_value(msb, lsb))
    }

    /// Simulates someone moving a control on the console surface: stores the value and tells
    /// every connected client.
    pub fn surface_set(&self, msb: u8, lsb: u8, value: u16) {
        let mut st = self.state.lock().unwrap();
        st.values.insert((msb, lsb), value);
        let msg = nrpn_message(0, msb, lsb, value);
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
            st.clients.clear(); // dropping the senders ends each connection
        }
    }

    /// Number of connected clients.
    pub fn client_count(&self) -> usize {
        self.state.lock().unwrap().clients.len()
    }

    /// Scenes recalled, in order (numbered from 1).
    pub fn recalled_scenes(&self) -> Vec<u16> {
        self.state.lock().unwrap().scenes.clone()
    }

    /// Raw bytes of every chunk received, for assertions.
    pub fn received(&self) -> Vec<Vec<u8>> {
        self.state.lock().unwrap().received.clone()
    }
}

impl Drop for MockSq {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(stream: TcpStream, state: Arc<Mutex<State>>) {
    let (mut rd, mut wr) = stream.into_split();
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let id = {
        let mut st = state.lock().unwrap();
        st.next_id += 1;
        let id = st.next_id;
        st.clients.push((id, tx.clone()));
        id
    };
    let writer = tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            if wr.write_all(&m).await.is_err() {
                break;
            }
        }
    });
    let mut reader = Reader::default();
    let mut buf = [0u8; 4096];
    while let Ok(n) = rd.read(&mut buf).await {
        if n == 0 || !state.lock().unwrap().clients.iter().any(|(i, _)| *i == id) {
            break;
        }
        let mut st = state.lock().unwrap();
        st.received.push(buf[..n].to_vec());
        for g in reader.feed(&buf[..n]) {
            match g {
                Got::Get(c, msb, lsb) => {
                    let v = st
                        .values
                        .get(&(msb, lsb))
                        .copied()
                        .unwrap_or_else(|| default_value(msb, lsb));
                    let _ = tx.send(nrpn_message(c, msb, lsb, v));
                }
                Got::Set(c, msb, lsb, v) => {
                    st.values.insert((msb, lsb), v);
                    let msg = nrpn_message(c, msb, lsb, v);
                    for (other, t) in &st.clients {
                        if *other != id {
                            let _ = t.send(msg.clone());
                        }
                    }
                }
                Got::Scene(s) => st.scenes.push(s),
            }
        }
    }
    state.lock().unwrap().clients.retain(|(i, _)| *i != id);
    writer.abort();
}
