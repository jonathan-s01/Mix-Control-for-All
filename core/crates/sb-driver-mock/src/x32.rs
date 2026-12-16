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
    /// How long a /meters request streams.
    pub meter_ttl: Duration,
    /// Time between meter frames.
    pub meter_interval: Duration,
}

impl Default for MockX32Options {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:0".parse().unwrap(),
            xremote_ttl: Duration::from_secs(10),
            firmware: "4.13".into(),
            name: "Mock X32".into(),
            demo_names: false,
            meter_ttl: Duration::from_secs(10),
            meter_interval: Duration::from_millis(50),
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
    /// Linear meter levels for /meters/1, 1.0 = 0 dBFS.
    meters: Vec<f32>,
    meter_subscribers: HashMap<SocketAddr, Instant>,
}

/// Number of floats in a /meters/1 frame. VERIFY against a real console.
pub const METER_COUNT: usize = 73;

/// A running fake X32.
pub struct MockX32 {
    sock: Arc<UdpSocket>,
    state: Arc<Mutex<State>>,
    opts: MockX32Options,
    task: JoinHandle<()>,
    meter_task: JoinHandle<()>,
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
    // Channel strip defaults, as a freshly reset console would hold them.
    let mut strip = |base: &str, preamp: bool, gate: bool, dyn_: bool, bands: usize| {
        if preamp {
            v.insert(format!("{base}/preamp/trim"), f(0.5));
            v.insert(format!("{base}/preamp/invert"), i(0));
        }
        if gate {
            v.insert(format!("{base}/preamp/hpon"), i(0));
            v.insert(format!("{base}/preamp/hpf"), f(0.3));
            v.insert(format!("{base}/gate/on"), i(0));
            for (k, x) in [
                ("thr", 0.4),
                ("range", 0.5),
                ("attack", 0.1),
                ("hold", 0.5),
                ("release", 0.5),
            ] {
                v.insert(format!("{base}/gate/{k}"), f(x));
            }
        }
        if dyn_ {
            v.insert(format!("{base}/dyn/on"), i(0));
            v.insert(format!("{base}/dyn/ratio"), i(6));
            v.insert(format!("{base}/dyn/auto"), i(0));
            for (k, x) in [
                ("thr", 0.5),
                ("knee", 0.2),
                ("mgain", 0.0),
                ("attack", 0.2),
                ("hold", 0.4),
                ("release", 0.5),
                ("mix", 1.0),
            ] {
                v.insert(format!("{base}/dyn/{k}"), f(x));
            }
        }
        v.insert(format!("{base}/eq/on"), i(0));
        for b in 1..=bands {
            v.insert(format!("{base}/eq/{b}/type"), i(2));
            v.insert(format!("{base}/eq/{b}/f"), f([0.2, 0.4, 0.6, 0.8, 0.9, 0.95][b - 1]));
            v.insert(format!("{base}/eq/{b}/g"), f(0.5));
            v.insert(format!("{base}/eq/{b}/q"), f(0.5));
        }
    };
    for n in 1..=32 {
        strip(&format!("/ch/{n:02}"), true, true, true, 4);
    }
    for n in 1..=8 {
        strip(&format!("/auxin/{n:02}"), true, false, false, 4);
        strip(&format!("/fxrtn/{n:02}"), false, false, false, 4);
    }
    for n in 1..=16 {
        strip(&format!("/bus/{n:02}"), false, false, true, 6);
    }
    for n in 1..=6 {
        strip(&format!("/mtx/{n:02}"), false, false, true, 6);
    }
    strip("/main/st", false, false, true, 6);
    strip("/main/m", false, false, true, 6);
    for n in 0..32 {
        v.insert(format!("/headamp/{n:03}/gain"), f(0.25));
        v.insert(format!("/headamp/{n:03}/phantom"), i(0));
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
            meters: demo_meters(opts.demo_names),
            meter_subscribers: HashMap::new(),
        }));
        let task = tokio::spawn(serve(sock.clone(), state.clone(), opts.clone()));
        let meter_task = tokio::spawn(stream_meters(sock.clone(), state.clone(), opts.meter_interval));
        Ok(Self {
            sock,
            state,
            opts,
            task,
            meter_task,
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

    /// Sets one meter level (linear, 1.0 = 0 dBFS) by its index in /meters/1.
    pub fn set_meter(&self, index: usize, linear: f32) {
        if let Some(m) = self.state.lock().unwrap().meters.get_mut(index) {
            *m = linear;
        }
    }

    /// Options the console was started with.
    pub fn options(&self) -> &MockX32Options {
        &self.opts
    }
}

impl Drop for MockX32 {
    fn drop(&mut self) {
        self.task.abort();
        self.meter_task.abort();
    }
}

/// Demo levels: with demo names, channel 1 sits near -18 dBFS and channel 2 near -30.
fn demo_meters(demo: bool) -> Vec<f32> {
    let mut m = vec![0.0; METER_COUNT];
    if demo {
        m[0] = 0.125;
        m[1] = 0.0316;
    }
    m
}

/// Encodes a meter blob: little-endian int32 count, then little-endian floats. VERIFY.
pub fn meter_blob(levels: &[f32]) -> Vec<u8> {
    let mut b = (levels.len() as i32).to_le_bytes().to_vec();
    for l in levels {
        b.extend(l.to_le_bytes());
    }
    b
}

async fn stream_meters(sock: Arc<UdpSocket>, state: Arc<Mutex<State>>, every: Duration) {
    let mut tick = tokio::time::interval(every);
    loop {
        tick.tick().await;
        let (targets, levels) = {
            let mut st = state.lock().unwrap();
            if !st.online {
                continue;
            }
            let now = Instant::now();
            st.meter_subscribers.retain(|_, exp| *exp > now);
            (
                st.meter_subscribers.keys().copied().collect::<Vec<_>>(),
                st.meters.clone(),
            )
        };
        if targets.is_empty() {
            continue;
        }
        let buf = encode(OscMessage {
            addr: "/meters/1".into(),
            args: vec![OscType::Blob(meter_blob(&levels))],
        });
        for t in targets {
            let _ = sock.send_to(&buf, t).await;
        }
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
                "/meters" => {
                    if matches!(msg.args.first(), Some(OscType::String(b)) if b == "/meters/1") {
                        st.meter_subscribers.insert(from, Instant::now() + opts.meter_ttl);
                    }
                }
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
