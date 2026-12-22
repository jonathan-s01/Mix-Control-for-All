// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A fake Allen and Heath dLive: MIDI over TCP with NRPN faders, note on mutes, and SysEx
//! names, sends and gets.
//!
//! It keeps values by (MIDI channel, channel number), answers gets, tells every other connected
//! client about a set (it does not echo to the sender), can inject changes as if made on the
//! console, and can drop all connections to simulate an unplug. Its MIDI reader is written apart
//! from the driver's. Defaults: faders at 0 dB, mutes off, sends at minus infinity and off,
//! names empty. MIDI channels here are absolute (0 to 15).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const HEADER: [u8; 8] = [0xF0, 0x00, 0x00, 0x1A, 0x50, 0x10, 0x01, 0x00];
const ZERO_DB: u8 = 107;

/// Options for the fake console.
#[derive(Debug, Clone)]
pub struct MockDliveOptions {
    /// Address to bind, for example 127.0.0.1:0 for a free port, or 0.0.0.0:51325.
    pub bind: SocketAddr,
}

impl Default for MockDliveOptions {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:0".parse().unwrap(),
        }
    }
}

type Send = (u8, u8, u8, u8);

#[derive(Default)]
struct State {
    faders: HashMap<(u8, u8), u8>,
    mutes: HashMap<(u8, u8), bool>,
    names: HashMap<(u8, u8), String>,
    send_lv: HashMap<Send, u8>,
    send_on: HashMap<Send, bool>,
    clients: Vec<(u64, mpsc::UnboundedSender<Vec<u8>>)>,
    next_id: u64,
    online: bool,
    scenes: Vec<u16>,
    gets: usize,
}

/// A running fake dLive.
pub struct MockDlive {
    addr: SocketAddr,
    state: Arc<Mutex<State>>,
    task: JoinHandle<()>,
}

fn sysex(midi: u8, body: &[u8]) -> Vec<u8> {
    let mut v = HEADER.to_vec();
    v.push(midi);
    v.extend_from_slice(body);
    v.push(0xF7);
    v
}

fn fader_msg(midi: u8, ch: u8, lv: u8) -> Vec<u8> {
    let b = 0xB0 | midi;
    vec![b, 0x63, ch, b, 0x62, 0x17, b, 0x06, lv]
}

fn mute_msg(midi: u8, ch: u8, on: bool) -> Vec<u8> {
    let s = 0x90 | midi;
    vec![s, ch, if on { 0x7F } else { 0x3F }, s, ch, 0]
}

enum Got {
    Fader(u8, u8, u8),
    Mute(u8, u8, bool),
    Raw(Vec<u8>),
    Scene(u16),
}

#[derive(Default)]
struct Reader {
    status: u8,
    data: Vec<u8>,
    sysex: Option<Vec<u8>>,
    ch: [(u8, u8, u8); 16], // msb, lsb, bank
}

impl Reader {
    fn feed(&mut self, bytes: &[u8]) -> Vec<Got> {
        let mut out = Vec::new();
        for &b in bytes {
            if b >= 0xF8 {
                continue;
            }
            if b == 0xF0 {
                self.sysex = Some(vec![b]);
                continue;
            }
            if let Some(s) = &mut self.sysex {
                s.push(b);
                if b == 0xF7 {
                    out.push(Got::Raw(self.sysex.take().unwrap()));
                }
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
                (0xB0, 0x00) => self.ch[c].2 = d1,
                (0xB0, 0x06) if self.ch[c].1 == 0x17 => out.push(Got::Fader(c as u8, self.ch[c].0, d1)),
                (0x90, note) if d1 != 0 => out.push(Got::Mute(c as u8, note, d1 >= 0x40)),
                (0xC0, p) => out.push(Got::Scene(u16::from(self.ch[c].2) * 128 + u16::from(p) + 1)),
                _ => {}
            }
        }
        out
    }
}

impl MockDlive {
    /// Starts the fake console.
    pub async fn start(opts: MockDliveOptions) -> std::io::Result<Self> {
        let listener = TcpListener::bind(opts.bind).await?;
        let addr = listener.local_addr()?;
        let state = Arc::new(Mutex::new(State {
            online: true,
            ..Default::default()
        }));
        let st = state.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                if !st.lock().unwrap().online {
                    continue;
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

    /// Fader value (0 to 127) of a channel.
    pub fn fader(&self, midi: u8, ch: u8) -> u8 {
        *self.state.lock().unwrap().faders.get(&(midi, ch)).unwrap_or(&ZERO_DB)
    }

    /// Mute state of a channel.
    pub fn mute(&self, midi: u8, ch: u8) -> bool {
        *self.state.lock().unwrap().mutes.get(&(midi, ch)).unwrap_or(&false)
    }

    /// Name of a channel.
    pub fn name(&self, midi: u8, ch: u8) -> String {
        self.state
            .lock()
            .unwrap()
            .names
            .get(&(midi, ch))
            .cloned()
            .unwrap_or_default()
    }

    /// Send level (0 to 127) from a channel to a destination.
    pub fn send_level(&self, midi: u8, ch: u8, to_midi: u8, to_ch: u8) -> u8 {
        *self
            .state
            .lock()
            .unwrap()
            .send_lv
            .get(&(midi, ch, to_midi, to_ch))
            .unwrap_or(&0)
    }

    /// Send on state.
    pub fn send_on(&self, midi: u8, ch: u8, to_midi: u8, to_ch: u8) -> bool {
        *self
            .state
            .lock()
            .unwrap()
            .send_on
            .get(&(midi, ch, to_midi, to_ch))
            .unwrap_or(&false)
    }

    fn tell(&self, msg: Vec<u8>) {
        let st = self.state.lock().unwrap();
        for (_, tx) in &st.clients {
            let _ = tx.send(msg.clone());
        }
    }

    /// Simulates someone moving a fader on the console.
    pub fn surface_fader(&self, midi: u8, ch: u8, lv: u8) {
        self.state.lock().unwrap().faders.insert((midi, ch), lv);
        self.tell(fader_msg(midi, ch, lv));
    }

    /// Simulates someone pressing a mute key on the console.
    pub fn surface_mute(&self, midi: u8, ch: u8, on: bool) {
        self.state.lock().unwrap().mutes.insert((midi, ch), on);
        self.tell(mute_msg(midi, ch, on));
    }

    /// Simulates a channel being renamed on the console.
    pub fn surface_name(&self, midi: u8, ch: u8, name: &str) {
        self.state.lock().unwrap().names.insert((midi, ch), name.to_string());
        let mut body = vec![0x02, ch];
        body.extend(name.bytes());
        self.tell(sysex(midi, &body));
    }

    /// Simulates unplugging (false) and replugging (true).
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

    /// Scenes recalled, in order (numbered from 1).
    pub fn recalled_scenes(&self) -> Vec<u16> {
        self.state.lock().unwrap().scenes.clone()
    }

    /// Number of get requests answered.
    pub fn gets(&self) -> usize {
        self.state.lock().unwrap().gets
    }
}

impl Drop for MockDlive {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Handles one SysEx message from a client. Returns a reply for gets, or a message to pass on.
fn sysex_in(st: &mut State, raw: &[u8]) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let Some(rest) = raw.strip_prefix(&HEADER[..]) else {
        return (None, None);
    };
    let rest = rest.strip_suffix(&[0xF7]).unwrap_or(rest);
    let Some((&midi, body)) = rest.split_first() else {
        return (None, None);
    };
    let midi = midi & 0x0F;
    let pass = Some(raw.to_vec());
    match body {
        [0x05, 0x0B, 0x17, ch] => {
            st.gets += 1;
            let lv = *st.faders.get(&(midi, *ch)).unwrap_or(&ZERO_DB);
            (Some(fader_msg(midi, *ch, lv)), None)
        }
        [0x05, 0x09, ch] => {
            st.gets += 1;
            let on = *st.mutes.get(&(midi, *ch)).unwrap_or(&false);
            (Some(mute_msg(midi, *ch, on)), None)
        }
        [0x01, ch] => {
            st.gets += 1;
            let mut b = vec![0x02, *ch];
            b.extend(st.names.get(&(midi, *ch)).cloned().unwrap_or_default().bytes());
            (Some(sysex(midi, &b)), None)
        }
        [0x05, 0x0F, 0x0D, ch, tm, tc] => {
            st.gets += 1;
            let lv = *st.send_lv.get(&(midi, *ch, *tm, *tc)).unwrap_or(&0);
            (Some(sysex(midi, &[0x0D, *ch, *tm, *tc, lv])), None)
        }
        [0x05, 0x0F, 0x0E, ch, tm, tc] => {
            st.gets += 1;
            let on = *st.send_on.get(&(midi, *ch, *tm, *tc)).unwrap_or(&false);
            (
                Some(sysex(midi, &[0x0E, *ch, *tm, *tc, if on { 0x7F } else { 0 }])),
                None,
            )
        }
        [0x0D, ch, tm, tc, lv] => {
            st.send_lv.insert((midi, *ch, *tm, *tc), *lv);
            (None, pass)
        }
        [0x0E, ch, tm, tc, v] => {
            st.send_on.insert((midi, *ch, *tm, *tc), *v >= 0x40);
            (None, pass)
        }
        [0x03, ch, name @ ..] => {
            st.names.insert((midi, *ch), name.iter().map(|&b| b as char).collect());
            // A rename is reported with the reply form (id 02).
            let mut b = vec![0x02, *ch];
            b.extend_from_slice(name);
            (None, Some(sysex(midi, &b)))
        }
        _ => (None, None),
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
        for g in reader.feed(&buf[..n]) {
            let (reply, pass) = match g {
                Got::Fader(m, c, lv) => {
                    st.faders.insert((m, c), lv);
                    (None, Some(fader_msg(m, c, lv)))
                }
                Got::Mute(m, c, on) => {
                    st.mutes.insert((m, c), on);
                    (None, Some(mute_msg(m, c, on)))
                }
                Got::Raw(raw) => sysex_in(&mut st, &raw),
                Got::Scene(s) => {
                    st.scenes.push(s);
                    (None, None)
                }
            };
            if let Some(r) = reply {
                let _ = tx.send(r);
            }
            if let Some(p) = pass {
                for (other, t) in &st.clients {
                    if *other != id {
                        let _ = t.send(p.clone());
                    }
                }
            }
        }
    }
    state.lock().unwrap().clients.retain(|(i, _)| *i != id);
    writer.abort();
}
