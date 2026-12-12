// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A fake X32 that speaks the same OSC on UDP.
//!
//! It stores values, answers queries, implements /xremote subscriptions that expire after
//! about 10 seconds, does not echo a set back to its sender, and can inject remote changes,
//! packet loss and a simulated unplug. Its address list is written independently of the
//! driver's map so tests catch mistakes on either side.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rosc::{OscMessage, OscPacket, OscType};

/// OSC argument type, re-exported for tests that inspect stored values.
pub use rosc::OscType as OscArg;
use tokio::net::UdpSocket;
use tokio::task::JoinHandle;
use tokio::time::Instant;

/// Options for the fake console.
#[derive(Debug, Clone)]
pub struct MockX32Options {
    /// Address to bind, for example 127.0.0.1:0 for a free port, or 0.0.0.0:10023.
    pub bind: SocketAddr,
    /// How long an /xremote subscription lasts.
    pub xremote_ttl: Duration,
    /// Firmware version reported by /info.
    pub firmware: String,
    /// Console name reported by /info.
    pub name: String,
    /// Fill channel names with demo names such as "Vocal 1".
    pub demo_names: bool,
}

impl Default for MockX32Options {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:0".parse().unwrap(),
            xremote_ttl: Duration::from_secs(10),
            firmware: "4.13".into(),
            name: "Mock X32".into(),
            demo_names: false,
        }
    }
}

struct State {
    values: HashMap<String, Vec<OscType>>,
    subscribers: HashMap<SocketAddr, Instant>,
    online: bool,
    /// Drop one in every N incoming packets (0 = no loss). Deterministic.
    drop_every: u32,
    packet_count: u32,
    recalled: Vec<i32>,
    received: Vec<OscMessage>,
}

/// A running fake X32.
pub struct MockX32 {
    sock: Arc<UdpSocket>,
    state: Arc<Mutex<State>>,
    opts: MockX32Options,
    task: JoinHandle<()>,
}

fn default_values(demo_names: bool) -> HashMap<String, Vec<OscType>> {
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
    let strips: [(&str, usize, bool); 7] = [
        ("ch", 32, true),
        ("auxin", 8, true),
        ("fxrtn", 8, true),
        ("bus", 16, false),
        ("mtx", 6, false),
        ("main/st", 1, false),
        ("main/m", 1, false),
    ];
    for (kind, count, sends) in strips {
        for n in 1..=count {
            let base = if kind.starts_with("main") {
                format!("/{kind}")
            } else {
                format!("/{kind}/{n:02}")
            };
            v.insert(format!("{base}/mix/fader"), f(0.75));
            v.insert(format!("{base}/mix/on"), i(1));
            if kind != "main/m" {
                v.insert(format!("{base}/mix/pan"), f(0.5));
            }
            let name = if demo_names && kind == "ch" {
                demo.get(n - 1).copied().unwrap_or("")
            } else {
                ""
            };
            v.insert(format!("{base}/config/name"), s(name));
            v.insert(format!("{base}/config/color"), i(0));
            if sends {
                for b in 1..=16 {
                    v.insert(format!("{base}/mix/{b:02}/level"), f(0.0));
                    v.insert(format!("{base}/mix/{b:02}/on"), i(1));
                }
            }
        }
    }
    for n in 1..=8 {
        v.insert(format!("/dca/{n}/fader"), f(0.75));
        v.insert(format!("/dca/{n}/on"), i(1));
        v.insert(format!("/dca/{n}/config/name"), s(""));
        v.insert(format!("/dca/{n}/config/color"), i(0));
    }
    for n in 1..=6 {
        v.insert(format!("/config/mute/{n}"), i(0));
    }
    for n in 1..=80 {
        v.insert(format!("/-stat/solosw/{n:02}"), i(0));
    }
    for n in 0..100 {
        let name = match (demo_names, n) {
            (true, 0) => "Soundcheck",
            (true, 1) => "Service",
            _ => "",
        };
        v.insert(format!("/-show/showfile/scene/{n:03}/name"), s(name));
    }
    v
}

fn encode(msg: OscMessage) -> Vec<u8> {
    rosc::encoder::encode(&OscPacket::Message(msg)).unwrap_or_default()
}

impl MockX32 {
    /// Starts the fake console.
    pub async fn start(opts: MockX32Options) -> std::io::Result<Self> {
        let sock = Arc::new(UdpSocket::bind(opts.bind).await?);
        let state = Arc::new(Mutex::new(State {
            values: default_values(opts.demo_names),
            subscribers: HashMap::new(),
            online: true,
            drop_every: 0,
            packet_count: 0,
            recalled: Vec::new(),
            received: Vec::new(),
        }));
        let task = tokio::spawn(serve(sock.clone(), state.clone(), opts.clone()));
        Ok(Self {
            sock,
            state,
            opts,
            task,
        })
    }

    /// The address the console listens on.
    pub fn addr(&self) -> SocketAddr {
        self.sock.local_addr().expect("bound socket")
    }

    /// Current stored arguments for an address.
    pub fn get(&self, addr: &str) -> Option<Vec<OscType>> {
        self.state.lock().unwrap().values.get(addr).cloned()
    }

    /// Simulates someone moving a control on the console surface: stores the value and sends
    /// it to every live subscriber.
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

    /// Simulates unplugging (false) and replugging (true) the console. While offline it
    /// ignores everything and sends nothing. Unplugging also forgets subscriptions.
    pub fn set_online(&self, online: bool) {
        let mut st = self.state.lock().unwrap();
        st.online = online;
        if !online {
            st.subscribers.clear();
        }
    }

    /// Drops one in every `n` incoming packets (0 turns loss off). Deterministic.
    pub fn set_drop_every(&self, n: u32) {
        let mut st = self.state.lock().unwrap();
        st.drop_every = n;
        st.packet_count = 0;
    }

    /// Number of clients with a live /xremote subscription.
    pub fn subscriber_count(&self) -> usize {
        let mut st = self.state.lock().unwrap();
        live_subscribers(&mut st, None).len()
    }

    /// Scene indexes recalled with /-action/goscene, in order.
    pub fn recalled_scenes(&self) -> Vec<i32> {
        self.state.lock().unwrap().recalled.clone()
    }

    /// Every message received (after simulated loss), for assertions.
    pub fn received(&self) -> Vec<OscMessage> {
        self.state.lock().unwrap().received.clone()
    }

    /// Options the console was started with.
    pub fn options(&self) -> &MockX32Options {
        &self.opts
    }
}

impl Drop for MockX32 {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn live_subscribers(st: &mut State, except: Option<SocketAddr>) -> Vec<SocketAddr> {
    let now = Instant::now();
    st.subscribers.retain(|_, exp| *exp > now);
    st.subscribers.keys().copied().filter(|a| Some(*a) != except).collect()
}

async fn serve(sock: Arc<UdpSocket>, state: Arc<Mutex<State>>, opts: MockX32Options) {
    let mut buf = vec![0u8; 65536];
    loop {
        let Ok((n, from)) = sock.recv_from(&mut buf).await else {
            continue;
        };
        let Ok((_, packet)) = rosc::decoder::decode_udp(&buf[..n]) else {
            continue;
        };
        let OscPacket::Message(msg) = packet else { continue };
        let mut replies: Vec<(SocketAddr, OscMessage)> = Vec::new();
        {
            let mut st = state.lock().unwrap();
            if !st.online {
                continue;
            }
            st.packet_count += 1;
            if st.drop_every > 0 && st.packet_count.is_multiple_of(st.drop_every) {
                continue;
            }
            st.received.push(msg.clone());
            let local = sock.local_addr().map(|a| a.ip().to_string()).unwrap_or_default();
            let s = |x: &str| OscType::String(x.to_string());
            match msg.addr.as_str() {
                "/xremote" => {
                    st.subscribers.insert(from, Instant::now() + opts.xremote_ttl);
                }
                // VERIFY: reply formats for /info, /xinfo and /status.
                "/info" => replies.push((
                    from,
                    OscMessage {
                        addr: "/info".into(),
                        args: vec![s("V2.07"), s(&opts.name), s("X32"), s(&opts.firmware)],
                    },
                )),
                "/xinfo" => replies.push((
                    from,
                    OscMessage {
                        addr: "/xinfo".into(),
                        args: vec![s(&local), s(&opts.name), s("X32"), s(&opts.firmware)],
                    },
                )),
                "/status" => replies.push((
                    from,
                    OscMessage {
                        addr: "/status".into(),
                        args: vec![s("active"), s(&local), s(&opts.name)],
                    },
                )),
                "/-action/goscene" => {
                    if let Some(OscType::Int(i)) = msg.args.first() {
                        st.recalled.push(*i);
                        for t in live_subscribers(&mut st, None) {
                            replies.push((
                                t,
                                OscMessage {
                                    addr: "/-show/prepos/current".into(),
                                    args: vec![OscType::Int(*i)],
                                },
                            ));
                        }
                    }
                }
                addr => {
                    if !st.values.contains_key(addr) {
                        // The console ignores unknown addresses.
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
                        // Not echoed to the sender (spec 7.1); other subscribers hear it.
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

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::timeout;

    async fn ask(sock: &UdpSocket, to: SocketAddr, addr: &str, args: Vec<OscType>) {
        sock.send_to(
            &encode(OscMessage {
                addr: addr.into(),
                args,
            }),
            to,
        )
        .await
        .unwrap();
    }

    async fn next(sock: &UdpSocket) -> Option<OscMessage> {
        let mut buf = vec![0u8; 65536];
        let (n, _) = timeout(Duration::from_millis(300), sock.recv_from(&mut buf))
            .await
            .ok()?
            .ok()?;
        match rosc::decoder::decode_udp(&buf[..n]).ok()?.1 {
            OscPacket::Message(m) => Some(m),
            _ => None,
        }
    }

    #[tokio::test]
    async fn answers_queries_and_info() {
        let m = MockX32::start(MockX32Options::default()).await.unwrap();
        let c = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        ask(&c, m.addr(), "/ch/01/mix/fader", vec![]).await;
        assert_eq!(next(&c).await.unwrap().args, vec![OscType::Float(0.75)]);
        ask(&c, m.addr(), "/info", vec![]).await;
        assert_eq!(next(&c).await.unwrap().args[3], OscType::String("4.13".into()));
        ask(&c, m.addr(), "/nonsense", vec![]).await;
        assert!(next(&c).await.is_none());
    }

    #[tokio::test]
    async fn sets_go_to_other_subscribers_only() {
        let opts = MockX32Options {
            xremote_ttl: Duration::from_millis(400),
            ..Default::default()
        };
        let m = MockX32::start(opts).await.unwrap();
        let a = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let b = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        ask(&a, m.addr(), "/xremote", vec![]).await;
        ask(&b, m.addr(), "/xremote", vec![]).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        ask(&a, m.addr(), "/ch/02/mix/on", vec![OscType::Int(0)]).await;
        assert_eq!(next(&b).await.unwrap().addr, "/ch/02/mix/on");
        assert!(next(&a).await.is_none(), "no echo to sender");
        assert_eq!(m.get("/ch/02/mix/on"), Some(vec![OscType::Int(0)]));
        // Subscriptions expire.
        tokio::time::sleep(Duration::from_millis(450)).await;
        assert_eq!(m.subscriber_count(), 0);
    }

    #[tokio::test]
    async fn offline_and_loss() {
        let m = MockX32::start(MockX32Options::default()).await.unwrap();
        let c = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        m.set_online(false);
        ask(&c, m.addr(), "/info", vec![]).await;
        assert!(next(&c).await.is_none());
        m.set_online(true);
        m.set_drop_every(2);
        ask(&c, m.addr(), "/info", vec![]).await;
        assert!(next(&c).await.is_some());
        ask(&c, m.addr(), "/info", vec![]).await;
        assert!(next(&c).await.is_none(), "second packet dropped");
    }
}
