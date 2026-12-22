// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A fake Behringer WING that speaks OSC on UDP the way Behringer's protocol document describes.
//!
//! A query (an address with no arguments) is answered with the text form, the raw 0 to 1 value
//! and the real value for floats (`,sff`) and ints (`,sfi`), and with just the text for strings.
//! `/*S` subscribes to changes for 10 seconds; events carry one value. Sets are not echoed to
//! the sender. The address list is written here on its own, apart from the driver's map.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rosc::{OscMessage, OscPacket, OscType};
use tokio::net::UdpSocket;
use tokio::task::JoinHandle;
use tokio::time::Instant;

/// Options for the fake console.
#[derive(Debug, Clone)]
pub struct MockWingOptions {
    /// Address to bind, for example 127.0.0.1:0 for a free port, or 0.0.0.0:2223.
    pub bind: SocketAddr,
    /// How long a `/*S` subscription lasts.
    pub subscribe_ttl: Duration,
    /// Console name reported by `/?`.
    pub name: String,
    /// Firmware reported by `/?`.
    pub firmware: String,
    /// Fill the first channel names with demo names.
    pub demo_names: bool,
}

impl Default for MockWingOptions {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:0".parse().unwrap(),
            subscribe_ttl: Duration::from_secs(10),
            name: "Mock WING".into(),
            firmware: "3.0.5".into(),
            demo_names: false,
        }
    }
}

/// A stored value, with the type the console would report.
#[derive(Debug, Clone, PartialEq)]
pub enum WingValue {
    /// Float, real units.
    F(f32),
    /// Integer.
    I(i32),
    /// Text.
    S(String),
}

struct State {
    values: HashMap<String, WingValue>,
    subscribers: HashMap<SocketAddr, Instant>,
    online: bool,
    received: Vec<OscMessage>,
    actions: Vec<String>,
}

/// A running fake WING.
pub struct MockWing {
    sock: Arc<UdpSocket>,
    state: Arc<Mutex<State>>,
    task: JoinHandle<()>,
}

fn default_values(demo: bool) -> HashMap<String, WingValue> {
    use WingValue::{F, I, S};
    let mut v = HashMap::new();
    let names = [
        "Vocal 1",
        "Vocal 2",
        "Guitar",
        "Bass",
        "Keys",
        "Kick",
        "Snare",
        "Overheads",
    ];
    for (kind, count, pan, sends) in [
        ("ch", 40, true, true),
        ("aux", 8, true, true),
        ("bus", 16, true, false),
        ("main", 4, true, false),
        ("mtx", 8, true, false),
    ] {
        for n in 1..=count {
            v.insert(format!("/{kind}/{n}/fdr"), F(0.0));
            v.insert(format!("/{kind}/{n}/mute"), I(0));
            if pan {
                v.insert(format!("/{kind}/{n}/pan"), F(0.0));
            }
            let name = if demo && kind == "ch" {
                names.get(n - 1).copied().unwrap_or("")
            } else {
                ""
            };
            v.insert(format!("/{kind}/{n}/name"), S(name.into()));
            v.insert(format!("/{kind}/{n}/col"), I(1));
            if sends {
                for b in 1..=16 {
                    v.insert(format!("/{kind}/{n}/send/{b}/lvl"), F(-144.0));
                    v.insert(format!("/{kind}/{n}/send/{b}/on"), I(0));
                }
            }
        }
    }
    for n in 1..=16 {
        v.insert(format!("/dca/{n}/fdr"), F(0.0));
        v.insert(format!("/dca/{n}/mute"), I(0));
        v.insert(format!("/dca/{n}/name"), S(String::new()));
        v.insert(format!("/dca/{n}/col"), I(1));
    }
    for n in 1..=8 {
        v.insert(format!("/mgrp/{n}/mute"), I(0));
    }
    v.insert("/$ctl/lib/$actionidx".into(), I(0));
    v.insert("/$ctl/lib/$action".into(), S("IDLE".into()));
    v
}

/// The raw 0 to 1 value the console reports for a fader in dB: the published examples are
/// -144 (off) = 0, -3 = 0.675, 0 = 0.75, 3 = 0.825, 10 = 1. This is the console's own shape in
/// the middle; the fake only needs it to be plausible because the driver ignores it.
fn raw_fader(db: f32) -> f32 {
    if db <= -144.0 {
        0.0
    } else if db >= 10.0 {
        1.0
    } else {
        (0.75 + db * 0.025).clamp(0.0, 1.0)
    }
}

fn is_fader(addr: &str) -> bool {
    addr.ends_with("/fdr") || addr.ends_with("/lvl")
}

fn query_reply(addr: &str, v: &WingValue) -> OscMessage {
    let args = match v {
        WingValue::F(f) => vec![
            OscType::String(format!("{f:.1}")),
            OscType::Float(if is_fader(addr) { raw_fader(*f) } else { 0.5 }),
            OscType::Float(*f),
        ],
        WingValue::I(i) => vec![
            OscType::String(i.to_string()),
            OscType::Float(*i as f32),
            OscType::Int(*i),
        ],
        WingValue::S(s) => vec![OscType::String(s.clone())],
    };
    OscMessage {
        addr: addr.into(),
        args,
    }
}

fn event(addr: &str, v: &WingValue) -> OscMessage {
    OscMessage {
        addr: addr.into(),
        args: vec![match v {
            WingValue::F(f) => OscType::Float(*f),
            WingValue::I(i) => OscType::Int(*i),
            WingValue::S(s) => OscType::String(s.clone()),
        }],
    }
}

/// Converts what a client sent to the type this address holds, as the console does.
fn coerce(old: &WingValue, args: &[OscType]) -> Option<WingValue> {
    let arg = args.first()?;
    let num = match arg {
        OscType::Float(f) => Some(f64::from(*f)),
        OscType::Int(i) => Some(f64::from(*i)),
        OscType::String(s) => s.trim().parse().ok(),
        _ => None,
    };
    Some(match old {
        WingValue::F(_) => WingValue::F(match arg {
            OscType::String(s) if s.contains("oo") => -144.0,
            _ => num? as f32,
        }),
        WingValue::I(_) => WingValue::I(num?.round() as i32),
        WingValue::S(_) => match arg {
            OscType::String(s) => WingValue::S(s.clone()),
            _ => return None,
        },
    })
}

fn encode(msg: OscMessage) -> Vec<u8> {
    rosc::encoder::encode(&OscPacket::Message(msg)).unwrap_or_default()
}

fn live_subscribers(st: &mut State, except: Option<SocketAddr>) -> Vec<SocketAddr> {
    let now = Instant::now();
    st.subscribers.retain(|_, exp| *exp > now);
    st.subscribers.keys().copied().filter(|a| Some(*a) != except).collect()
}

impl MockWing {
    /// Starts the fake console.
    pub async fn start(opts: MockWingOptions) -> std::io::Result<Self> {
        let sock = Arc::new(UdpSocket::bind(opts.bind).await?);
        let state = Arc::new(Mutex::new(State {
            values: default_values(opts.demo_names),
            subscribers: HashMap::new(),
            online: true,
            received: Vec::new(),
            actions: Vec::new(),
        }));
        let task = tokio::spawn(serve(sock.clone(), state.clone(), opts));
        Ok(Self { sock, state, task })
    }

    /// The address the console listens on.
    pub fn addr(&self) -> SocketAddr {
        self.sock.local_addr().expect("bound socket")
    }

    /// Current stored value for an address.
    pub fn get(&self, addr: &str) -> Option<WingValue> {
        self.state.lock().unwrap().values.get(addr).cloned()
    }

    /// Simulates someone moving a control on the console surface: stores the value and sends it
    /// to every live subscriber.
    pub async fn surface_set(&self, addr: &str, value: WingValue) {
        let targets = {
            let mut st = self.state.lock().unwrap();
            st.values.insert(addr.to_string(), value.clone());
            live_subscribers(&mut st, None)
        };
        let buf = encode(event(addr, &value));
        for t in targets {
            let _ = self.sock.send_to(&buf, t).await;
        }
    }

    /// Simulates unplugging (false) and replugging (true) the console.
    pub fn set_online(&self, online: bool) {
        let mut st = self.state.lock().unwrap();
        st.online = online;
        if !online {
            st.subscribers.clear();
        }
    }

    /// Number of clients with a live subscription.
    pub fn subscriber_count(&self) -> usize {
        let mut st = self.state.lock().unwrap();
        live_subscribers(&mut st, None).len()
    }

    /// Scene actions (GONEXT, GOPREV, ...) sent to /$ctl/lib/$action, in order.
    pub fn scene_actions(&self) -> Vec<String> {
        self.state.lock().unwrap().actions.clone()
    }

    /// Every message received, for assertions.
    pub fn received(&self) -> Vec<OscMessage> {
        self.state.lock().unwrap().received.clone()
    }
}

impl Drop for MockWing {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(sock: Arc<UdpSocket>, state: Arc<Mutex<State>>, opts: MockWingOptions) {
    let mut buf = vec![0u8; 65536];
    loop {
        let Ok((n, from)) = sock.recv_from(&mut buf).await else {
            continue;
        };
        let Ok((_, OscPacket::Message(msg))) = rosc::decoder::decode_udp(&buf[..n]) else {
            continue;
        };
        let mut replies: Vec<(SocketAddr, OscMessage)> = Vec::new();
        {
            let mut st = state.lock().unwrap();
            if !st.online {
                continue;
            }
            st.received.push(msg.clone());
            let local = sock.local_addr().map(|a| a.ip().to_string()).unwrap_or_default();
            match msg.addr.as_str() {
                "/?" => replies.push((
                    from,
                    OscMessage {
                        addr: "/?".into(),
                        args: vec![OscType::String(format!(
                            "WING,{local},{},ngc-full,NO_SERIAL,{}",
                            opts.name, opts.firmware
                        ))],
                    },
                )),
                "/*S" => {
                    st.subscribers.insert(from, Instant::now() + opts.subscribe_ttl);
                }
                addr => match st.values.get(addr).cloned() {
                    None => {
                        // Unknown nodes get an error event.
                        replies.push((
                            from,
                            OscMessage {
                                addr: "/*".into(),
                                args: vec![OscType::String("NODE NOT FOUND".into())],
                            },
                        ));
                    }
                    Some(old) if msg.args.is_empty() => replies.push((from, query_reply(addr, &old))),
                    Some(old) => {
                        if let Some(new) = coerce(&old, &msg.args) {
                            if addr == "/$ctl/lib/$action"
                                && let WingValue::S(a) = &new
                            {
                                st.actions.push(a.clone());
                            }
                            st.values.insert(addr.to_string(), new.clone());
                            // Not echoed to the sender; other subscribers hear it.
                            for t in live_subscribers(&mut st, Some(from)) {
                                replies.push((t, event(addr, &new)));
                            }
                        }
                    }
                },
            }
        }
        for (to, m) in replies {
            let _ = sock.send_to(&encode(m), to).await;
        }
    }
}
