// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A fake AES70 device on localhost for tests and for trying the app without hardware.
//!
//! It speaks OCP.1 using the same codec as the driver, so it proves the driver agrees with
//! itself and nothing more. It has not been compared with a real device.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc};

use crate::Kind;
use crate::ocp1::{self, Command, Framer, Notification, Pdu, R, Response, W};

/// A value held by a fake object.
#[derive(Debug, Clone, PartialEq)]
pub enum FakeValue {
    /// A float or integer (delay in seconds, gain in dB).
    Num(f64),
    /// A state byte: mute 1 muted 2 unmuted, polarity 1 normal 2 inverted, boolean 0 or 1.
    Byte(u8),
    /// A switch position.
    Pos(u16),
    /// Text.
    Text(String),
}

/// An object in the fake device.
#[derive(Debug, Clone)]
pub struct FakeObject {
    /// Object number.
    pub ono: u32,
    /// Kind.
    pub kind: Kind,
    /// Role, as the device reports it.
    pub role: String,
    /// Label. Empty to have none.
    pub label: String,
    /// Block that holds it.
    pub container: u32,
    /// Current value.
    pub value: FakeValue,
    /// Range reported with the value.
    pub range: (f64, f64),
    /// Switch position names.
    pub positions: Vec<String>,
}

impl FakeObject {
    /// An object with defaults for its kind, in the root block.
    pub fn new(ono: u32, kind: Kind, role: &str) -> Self {
        let (value, range) = match kind {
            Kind::Gain => (FakeValue::Num(-10.0), (-80.0, 10.0)),
            Kind::Mute => (FakeValue::Byte(2), (0.0, 0.0)),
            Kind::Polarity => (FakeValue::Byte(1), (0.0, 0.0)),
            Kind::Bool => (FakeValue::Byte(0), (0.0, 0.0)),
            Kind::Switch => (FakeValue::Pos(0), (0.0, 2.0)),
            Kind::Delay => (FakeValue::Num(0.0), (0.0, 0.5)),
            Kind::Int => (FakeValue::Num(0.0), (0.0, 100.0)),
            Kind::Float | Kind::FloatSensor => (FakeValue::Num(0.0), (0.0, 1.0)),
            Kind::LevelSensor => (FakeValue::Num(-60.0), (-100.0, 0.0)),
            Kind::Text => (FakeValue::Text(String::new()), (0.0, 0.0)),
        };
        Self {
            ono,
            kind,
            role: role.into(),
            label: String::new(),
            container: crate::ROOT_BLOCK,
            value,
            range,
            positions: Vec::new(),
        }
    }

    fn value_bytes(&self) -> Vec<u8> {
        match &self.value {
            FakeValue::Num(x) => match self.kind {
                Kind::Int => W::new().i32(*x as i32).done(),
                _ => W::new().f32(*x as f32).done(),
            },
            FakeValue::Byte(b) => W::new().u8(*b).done(),
            FakeValue::Pos(p) => W::new().u16(*p).done(),
            FakeValue::Text(t) => W::new().string(t).done(),
        }
    }

    /// The reply to a get: value, then minimum and maximum where the class has them.
    fn get_reply(&self) -> (u8, Vec<u8>) {
        let mut b = self.value_bytes();
        match self.kind {
            Kind::Int => b.extend(W::new().i32(self.range.0 as i32).i32(self.range.1 as i32).done()),
            Kind::Switch => b.extend(W::new().u16(self.range.0 as u16).u16(self.range.1 as u16).done()),
            Kind::Gain | Kind::Delay | Kind::Float | Kind::FloatSensor | Kind::LevelSensor => {
                b.extend(W::new().f32(self.range.0 as f32).f32(self.range.1 as f32).done())
            }
            _ => return (1, b),
        }
        (3, b)
    }

    fn set_from(&mut self, params: &[u8]) -> bool {
        let mut r = R::new(params);
        let v = match self.kind {
            Kind::Gain | Kind::Delay | Kind::Float => r.f32().map(|x| FakeValue::Num(x as f64)),
            Kind::Int => r.i32().map(|x| FakeValue::Num(x as f64)),
            Kind::Mute | Kind::Polarity | Kind::Bool => r.u8().map(FakeValue::Byte),
            Kind::Switch => r.u16().map(FakeValue::Pos),
            Kind::Text => r.string().map(FakeValue::Text),
            Kind::LevelSensor | Kind::FloatSensor => return false,
        };
        match v {
            Ok(v) => {
                self.value = v;
                true
            }
            Err(_) => false,
        }
    }
}

struct State {
    objects: Mutex<Vec<FakeObject>>,
    /// Blocks other than the root: object number, container, role.
    blocks: Mutex<Vec<(u32, u32, String)>>,
    subscribed: Mutex<HashSet<u32>>,
    clients: Mutex<Vec<mpsc::UnboundedSender<Vec<u8>>>>,
    sets: Mutex<Vec<(u32, Vec<u8>)>>,
    refuse_v2: AtomicBool,
    refuse_all_subscriptions: AtomicBool,
    silent: AtomicBool,
    open: std::sync::atomic::AtomicUsize,
    kill: broadcast::Sender<()>,
}

/// A fake AES70 device.
pub struct FakeAes70 {
    addr: SocketAddr,
    state: Arc<State>,
    task: tokio::task::JoinHandle<()>,
}

impl FakeAes70 {
    /// Starts a device on a free port with these objects and blocks (object number, container,
    /// role). The root block is object 100.
    pub async fn start(objects: Vec<FakeObject>, blocks: Vec<(u32, u32, String)>) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let state = Arc::new(State {
            objects: Mutex::new(objects),
            blocks: Mutex::new(blocks),
            subscribed: Mutex::default(),
            clients: Mutex::default(),
            sets: Mutex::default(),
            refuse_v2: AtomicBool::new(false),
            refuse_all_subscriptions: AtomicBool::new(false),
            silent: AtomicBool::new(false),
            open: std::sync::atomic::AtomicUsize::new(0),
            kill: broadcast::channel(4).0,
        });
        let s = state.clone();
        let task = tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                tokio::spawn(client(s.clone(), sock));
            }
        });
        Ok(Self { addr, state, task })
    }

    /// Where it listens.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Changes an object as if someone used the device itself, and tells subscribers.
    pub fn inject(&self, ono: u32, value: FakeValue) {
        let (level, bytes) = {
            let mut objs = self.state.objects.lock().unwrap();
            let Some(o) = objs.iter_mut().find(|o| o.ono == ono) else {
                return;
            };
            o.value = value;
            (crate::Kind::level(o.kind), o.value_bytes())
        };
        if !self.state.subscribed.lock().unwrap().contains(&ono) {
            return;
        }
        let data = W::new()
            .u16(level)
            .u16(1)
            .done()
            .into_iter()
            .chain(bytes)
            .chain([1])
            .collect();
        let m = ocp1::encode_notification(&Notification {
            target: 1055,
            level: 1,
            index: 1,
            context: vec![],
            emitter: ono,
            event_level: 1,
            event_index: 1,
            data,
        });
        for c in self.state.clients.lock().unwrap().iter() {
            let _ = c.send(m.clone());
        }
    }

    /// The value of an object now.
    pub fn value(&self, ono: u32) -> Option<FakeValue> {
        self.state
            .objects
            .lock()
            .unwrap()
            .iter()
            .find(|o| o.ono == ono)
            .map(|o| o.value.clone())
    }

    /// Every set received: object number and raw parameters.
    pub fn sets(&self) -> Vec<(u32, Vec<u8>)> {
        self.state.sets.lock().unwrap().clone()
    }

    /// Closes every connection, as if the cable was pulled. New connections are accepted.
    pub fn drop_connections(&self) {
        let _ = self.state.kill.send(());
        self.state.clients.lock().unwrap().clear();
        self.state.subscribed.lock().unwrap().clear();
    }

    /// Makes the newer subscription call fail, as older devices do.
    pub fn refuse_v2_subscriptions(&self, yes: bool) {
        self.state.refuse_v2.store(yes, Ordering::SeqCst);
    }

    /// While on, the device reads commands but never answers, like one that has hung.
    pub fn go_silent(&self, yes: bool) {
        self.state.silent.store(yes, Ordering::SeqCst);
    }

    /// How many connections from controllers are open right now.
    pub fn open_connections(&self) -> usize {
        self.state.open.load(Ordering::SeqCst)
    }

    /// Makes every subscription fail, so the driver has to poll.
    pub fn refuse_all_subscriptions(&self, yes: bool) {
        self.state.refuse_all_subscriptions.store(yes, Ordering::SeqCst);
    }
}

impl Drop for FakeAes70 {
    fn drop(&mut self) {
        self.task.abort();
        let _ = self.state.kill.send(());
    }
}

async fn client(state: Arc<State>, sock: tokio::net::TcpStream) {
    let (mut rd, mut wr) = sock.into_split();
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
    state.clients.lock().unwrap().push(tx.clone());
    let mut kill = state.kill.subscribe();
    state.open.fetch_add(1, Ordering::SeqCst);
    let writer = tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            if wr.write_all(&m).await.is_err() {
                break;
            }
        }
    });
    let mut framer = Framer::default();
    let mut buf = [0u8; 4096];
    'conn: loop {
        let n = tokio::select! {
            r = rd.read(&mut buf) => match r { Ok(0) | Err(_) => break, Ok(n) => n },
            _ = kill.recv() => break,
        };
        framer.push(&buf[..n]);
        loop {
            match framer.next_message() {
                Ok(None) => break,
                Ok(Some(pdus)) => {
                    for p in pdus {
                        if let Pdu::Command(c) = p {
                            if state.silent.load(Ordering::SeqCst) {
                                continue;
                            }
                            let r = handle(&state, &c);
                            let _ = tx.send(ocp1::encode_response(&r));
                        }
                    }
                }
                Err(_) => break 'conn,
            }
        }
    }
    writer.abort();
    state.open.fetch_sub(1, Ordering::SeqCst);
}

fn ok(handle: u32, count: u8, params: Vec<u8>) -> Response {
    Response {
        handle,
        status: 0,
        count,
        params,
    }
}

fn err(handle: u32, status: u8) -> Response {
    Response {
        handle,
        status,
        count: 0,
        params: vec![],
    }
}

fn handle(state: &State, c: &Command) -> Response {
    let h = c.handle;
    let key = (c.target, c.level, c.index);
    // The block listing.
    if key == (crate::ROOT_BLOCK, 3, 6) {
        let objs = state.objects.lock().unwrap();
        let blocks = state.blocks.lock().unwrap();
        let mut w = W::new().u16((objs.len() + blocks.len()) as u16);
        for (ono, container, _) in blocks.iter() {
            w = member(w, *ono, crate::BLOCK, *container);
        }
        for o in objs.iter() {
            w = member(w, o.ono, o.kind.class_id(), o.container);
        }
        return ok(h, 1, w.done());
    }
    if c.target == 4 {
        if state.refuse_all_subscriptions.load(Ordering::SeqCst) {
            return err(h, 7);
        }
        return match c.index {
            8 | 1 if c.level == 3 => {
                if c.index == 8 && state.refuse_v2.load(Ordering::SeqCst) {
                    return err(h, 7);
                }
                let mut r = R::new(&c.params);
                match r.u32() {
                    Ok(emitter) => {
                        state.subscribed.lock().unwrap().insert(emitter);
                        ok(h, 0, vec![])
                    }
                    Err(_) => err(h, 4),
                }
            }
            _ => err(h, 7),
        };
    }
    let mut objs = state.objects.lock().unwrap();
    let blocks = state.blocks.lock().unwrap();
    // Roles and labels, which blocks have too.
    if let Some((_, _, role)) = blocks.iter().find(|b| b.0 == c.target) {
        return match (c.level, c.index) {
            (1, 5) => ok(h, 1, W::new().string(role).done()),
            (2, 8) => ok(h, 1, W::new().string("").done()),
            _ => err(h, 7),
        };
    }
    let Some(o) = objs.iter_mut().find(|o| o.ono == c.target) else {
        return err(h, 6);
    };
    match (c.level, c.index) {
        (1, 5) => ok(h, 1, W::new().string(&o.role).done()),
        (2, 8) => ok(h, 1, W::new().string(&o.label).done()),
        (4, 5) if o.kind == Kind::Switch => {
            let mut w = W::new().u16(o.positions.len() as u16);
            for p in &o.positions {
                w = w.string(p);
            }
            ok(h, 1, w.done())
        }
        (l, 1) if l == o.kind.level() => {
            let (n, b) = o.get_reply();
            ok(h, n, b)
        }
        (l, 2) if l == o.kind.level() => {
            if o.set_from(&c.params) {
                state.sets.lock().unwrap().push((o.ono, c.params.clone()));
                ok(h, 0, vec![])
            } else {
                err(h, 8)
            }
        }
        _ => err(h, 7),
    }
}

fn member(w: W, ono: u32, class: &[u16], container: u32) -> W {
    let mut w = w.u32(ono).u16(class.len() as u16);
    for c in class {
        w = w.u16(*c);
    }
    w.u16(1).u32(container)
}
