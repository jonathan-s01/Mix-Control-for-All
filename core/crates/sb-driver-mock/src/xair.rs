// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A fake Behringer X Air (XR18 by default) that speaks OSC on UDP.
//!
//! Like the fake X32 it stores values, answers queries, keeps /xremote subscriptions that
//! expire after about 10 seconds, does not echo a set back to its sender, and can inject
//! remote changes and a simulated unplug. The address list is written here on its own, apart
//! from the driver's map, so tests catch a mistake on either side. It answers `/xinfo` and
//! `/status` and, like the published protocol describes, not the X32's `/info`.
//!
//! Everything here follows Behringer's published X AIR protocol document where it says
//! anything and otherwise guesses; see spec/verify.md.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rosc::{OscMessage, OscPacket, OscType};
use tokio::net::UdpSocket;
use tokio::task::JoinHandle;
use tokio::time::Instant;

/// Options for the fake mixer.
#[derive(Debug, Clone)]
pub struct MockXAirOptions {
    /// Address to bind, for example 127.0.0.1:0 for a free port, or 0.0.0.0:10024.
    pub bind: SocketAddr,
    /// How long an /xremote subscription lasts.
    pub xremote_ttl: Duration,
    /// Model reported by /xinfo.
    pub model: String,
    /// Firmware reported by /xinfo.
    pub firmware: String,
    /// Name reported by /xinfo.
    pub name: String,
    /// Input channels (16 on XR16 and XR18, 12 on XR12).
    pub channels: usize,
    /// Mix buses (6 on XR18, 4 on XR16, 2 on XR12).
    pub buses: usize,
    /// Fill the first channel names with demo names.
    pub demo_names: bool,
}

impl Default for MockXAirOptions {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:0".parse().unwrap(),
            xremote_ttl: Duration::from_secs(10),
            model: "XR18".into(),
            firmware: "1.17".into(),
            name: "Mock XR18".into(),
            channels: 16,
            buses: 6,
            demo_names: false,
        }
    }
}

struct State {
    values: HashMap<String, Vec<OscType>>,
    subscribers: HashMap<SocketAddr, Instant>,
    online: bool,
    recalled: Vec<i32>,
    received: Vec<OscMessage>,
}

/// A running fake X Air.
pub struct MockXAir {
    sock: Arc<UdpSocket>,
    state: Arc<Mutex<State>>,
    task: JoinHandle<()>,
}

fn default_values(o: &MockXAirOptions) -> HashMap<String, Vec<OscType>> {
    let mut v = HashMap::new();
    let f = |x: f32| vec![OscType::Float(x)];
    let i = |x: i32| vec![OscType::Int(x)];
    let s = |x: &str| vec![OscType::String(x.into())];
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
    fn strip(v: &mut HashMap<String, Vec<OscType>>, base: String, pan: bool, name: &str) -> String {
        v.insert(format!("{base}/mix/fader"), vec![OscType::Float(0.75)]);
        v.insert(format!("{base}/mix/on"), vec![OscType::Int(1)]);
        if pan {
            v.insert(format!("{base}/mix/pan"), vec![OscType::Float(0.5)]);
        }
        v.insert(format!("{base}/config/name"), vec![OscType::String(name.into())]);
        v.insert(format!("{base}/config/color"), vec![OscType::Int(0)]);
        base
    }
    for n in 1..=o.channels {
        let name = if o.demo_names {
            demo.get(n - 1).copied().unwrap_or("")
        } else {
            ""
        };
        let base = strip(&mut v, format!("/ch/{n:02}"), true, name);
        // Six bus sends then four FX sends.
        for b in (1..=o.buses).chain(7..=10) {
            v.insert(format!("{base}/mix/{b:02}/level"), f(0.0));
            v.insert(format!("{base}/mix/{b:02}/on"), i(1));
        }
        v.insert(format!("/headamp/{n:02}/gain"), f(0.25));
        v.insert(format!("/headamp/{n:02}/phantom"), i(0));
    }
    strip(&mut v, "/rtn/aux".into(), true, "");
    for n in 1..=4 {
        strip(&mut v, format!("/rtn/{n}"), true, "");
        strip(&mut v, format!("/fxsend/{n}"), true, "");
    }
    for n in 1..=o.buses {
        strip(&mut v, format!("/bus/{n}"), true, "");
    }
    strip(&mut v, "/lr".into(), true, "");
    for n in 1..=4 {
        v.insert(format!("/dca/{n}/fader"), f(0.75));
        v.insert(format!("/dca/{n}/on"), i(1));
        v.insert(format!("/dca/{n}/config/name"), s(""));
        v.insert(format!("/dca/{n}/config/color"), i(0));
        v.insert(format!("/config/mute/{n}"), i(0));
    }
    for n in 1..=64 {
        let name = match (o.demo_names, n) {
            (true, 1) => "Soundcheck",
            (true, 2) => "Service",
            _ => "",
        };
        v.insert(format!("/-snap/{n:02}/name"), s(name));
    }
    v
}

fn encode(msg: OscMessage) -> Vec<u8> {
    rosc::encoder::encode(&OscPacket::Message(msg)).unwrap_or_default()
}

fn live_subscribers(st: &mut State, except: Option<SocketAddr>) -> Vec<SocketAddr> {
    let now = Instant::now();
    st.subscribers.retain(|_, exp| *exp > now);
    st.subscribers.keys().copied().filter(|a| Some(*a) != except).collect()
}

impl MockXAir {
    /// Starts the fake mixer.
    pub async fn start(opts: MockXAirOptions) -> std::io::Result<Self> {
        let sock = Arc::new(UdpSocket::bind(opts.bind).await?);
        let state = Arc::new(Mutex::new(State {
            values: default_values(&opts),
            subscribers: HashMap::new(),
            online: true,
            recalled: Vec::new(),
            received: Vec::new(),
        }));
        let task = tokio::spawn(serve(sock.clone(), state.clone(), opts));
        Ok(Self { sock, state, task })
    }

    /// The address the mixer listens on.
    pub fn addr(&self) -> SocketAddr {
        self.sock.local_addr().expect("bound socket")
    }

    /// Current stored arguments for an address.
    pub fn get(&self, addr: &str) -> Option<Vec<OscType>> {
        self.state.lock().unwrap().values.get(addr).cloned()
    }

    /// Simulates someone moving a control on the mixer's own app: stores the value and sends it
    /// to every live subscriber.
    pub async fn surface_set(&self, addr: &str, args: Vec<OscType>) {
        let targets = {
            let mut st = self.state.lock().unwrap();
            st.values.insert(addr.to_string(), args.clone());
            live_subscribers(&mut st, None)
        };
        let buf = encode(OscMessage {
            addr: addr.into(),
            args,
        });
        for t in targets {
            let _ = self.sock.send_to(&buf, t).await;
        }
    }

    /// Simulates unplugging (false) and replugging (true) the mixer.
    pub fn set_online(&self, online: bool) {
        let mut st = self.state.lock().unwrap();
        st.online = online;
        if !online {
            st.subscribers.clear();
        }
    }

    /// Number of clients with a live /xremote subscription.
    pub fn subscriber_count(&self) -> usize {
        let mut st = self.state.lock().unwrap();
        live_subscribers(&mut st, None).len()
    }

    /// Snapshot numbers recalled with /-snap/load, in order.
    pub fn recalled_scenes(&self) -> Vec<i32> {
        self.state.lock().unwrap().recalled.clone()
    }

    /// Every message received, for assertions.
    pub fn received(&self) -> Vec<OscMessage> {
        self.state.lock().unwrap().received.clone()
    }
}

impl Drop for MockXAir {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(sock: Arc<UdpSocket>, state: Arc<Mutex<State>>, opts: MockXAirOptions) {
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
            let s = |x: &str| OscType::String(x.to_string());
            match msg.addr.as_str() {
                "/xremote" => {
                    st.subscribers.insert(from, Instant::now() + opts.xremote_ttl);
                }
                "/xinfo" => replies.push((
                    from,
                    OscMessage {
                        addr: "/xinfo".into(),
                        args: vec![s(&local), s(&opts.name), s(&opts.model), s(&opts.firmware)],
                    },
                )),
                "/status" => replies.push((
                    from,
                    OscMessage {
                        addr: "/status".into(),
                        args: vec![s("active"), s(&local), s(&opts.name)],
                    },
                )),
                "/-snap/load" => {
                    if let Some(OscType::Int(i)) = msg.args.first() {
                        st.recalled.push(*i);
                    }
                }
                addr => {
                    if !st.values.contains_key(addr) {
                        // The mixer ignores addresses it does not have.
                    } else if msg.args.is_empty() {
                        let args = st.values[addr].clone();
                        replies.push((
                            from,
                            OscMessage {
                                addr: addr.into(),
                                args,
                            },
                        ));
                    } else {
                        st.values.insert(addr.to_string(), msg.args.clone());
                        for t in live_subscribers(&mut st, Some(from)) {
                            replies.push((t, msg.clone()));
                        }
                    }
                }
            }
        }
        for (to, m) in replies {
            let _ = sock.send_to(&encode(m), to).await;
        }
    }
}
