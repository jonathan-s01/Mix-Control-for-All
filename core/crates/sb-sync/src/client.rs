// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A sync protocol client: handshake, pairing, a local copy of trees and values, change
//! events, and request/response for sets and triggers.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sb_model::{MeterHistory, ParamTree};
use serde_json::Value as Json;
use tokio::sync::{mpsc, oneshot};

use crate::transport::{self, Connection, TransportError};
use crate::{
    Caps, ChangeSource, DeviceInfo, HealthState, Message, MeterFrame, NudgeSize, PROTOCOL_VERSION, Role,
    WireAnnouncement,
};

/// How long to wait for a reply.
pub const REPLY_TIMEOUT: Duration = Duration::from_secs(3);

/// Client errors. Messages are speakable.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// Transport failure.
    #[error(transparent)]
    Transport(#[from] TransportError),
    /// The server said no.
    #[error("{0}")]
    Server(String),
    /// No reply in time.
    #[error("The server did not reply in time.")]
    Timeout,
    /// The connection closed.
    #[error("The connection to the server closed.")]
    Closed,
}

/// Connection settings.
#[derive(Debug, Clone)]
pub struct ClientOptions {
    /// Server URL, for example ws://192.168.1.20:8650.
    pub url: String,
    /// This client's stable ID.
    pub client_id: String,
    /// Name shown on the server.
    pub device_name: String,
    /// Token from an earlier pairing.
    pub token: Option<String>,
    /// Capabilities.
    pub caps: Caps,
}

/// Things that happened on the server.
#[derive(Debug, Clone, PartialEq)]
pub enum ClientEvent {
    /// A value changed, not by this client.
    Value {
        /// Parameter ID.
        param: String,
        /// New value.
        value: Json,
        /// Where it came from.
        source: ChangeSource,
    },
    /// A device's tree was replaced (for example a channel was renamed).
    TreeChanged(String),
    /// Device health changed.
    Health {
        /// Device ID.
        device: String,
        /// State.
        state: HealthState,
    },
    /// Something to say.
    Announce(WireAnnouncement),
    /// Meter levels arrived (only while watching meters).
    Meters(Vec<MeterFrame>),
    /// The config, in reply to `config_get`.
    Config {
        /// Config document.
        config: Json,
        /// Revision.
        rev: u64,
    },
    /// Panels were edited (by anyone). Fetch the config to see them.
    ConfigChanged {
        /// New revision.
        rev: u64,
        /// The operations applied.
        ops: Vec<Json>,
    },
    /// Shared dashboard variables arrived (all, or only the changed ones).
    Vars(std::collections::BTreeMap<String, Json>),
    /// The answer to a surface setup step (a `WizardReply` message).
    Wizard(crate::Message),
    /// The answer to a snapshot command.
    Snapshot {
        /// The request number it answers.
        req: u64,
        /// False if it failed.
        ok: bool,
        /// A sentence to speak.
        text: String,
        /// Snapshot names, for a list.
        names: Vec<String>,
    },
    /// The performance lock changed.
    LockState {
        /// Locked.
        locked: bool,
        /// What still works.
        allow: Vec<String>,
    },
    /// Learn mode caught a parameter.
    Learned {
        /// Parameter ID.
        param: String,
        /// Its name.
        name: String,
    },
    /// An error not tied to a request.
    Error(String),
    /// The connection closed.
    Disconnected,
}

/// Reply to a request.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// The value the device now holds.
    Applied(Json),
    /// A trigger ran.
    Done,
    /// Dangerous: repeat with this token to confirm.
    NeedsConfirm {
        /// Token.
        token: String,
        /// Speakable prompt.
        text: String,
    },
}

#[derive(Default)]
struct State {
    devices: Vec<DeviceInfo>,
    trees: BTreeMap<String, Arc<ParamTree>>,
    values: HashMap<String, Json>,
    meters: HashMap<String, MeterHistory>,
    config: Option<(Json, u64)>,
}

/// Milliseconds since the first call, on a steady clock.
fn now_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

type Waiting = Arc<Mutex<HashMap<String, oneshot::Sender<Message>>>>;

/// A connected, subscribed client.
pub struct SyncClient {
    tx: mpsc::UnboundedSender<Message>,
    state: Arc<Mutex<State>>,
    waiting: Waiting,
    next_txn: AtomicU64,
    role: Role,
    server_id: String,
}

/// A ready client plus its events.
pub struct Ready {
    /// The client.
    pub client: SyncClient,
    /// Events from the server.
    pub events: mpsc::UnboundedReceiver<ClientEvent>,
    /// A new token, if this connection just paired. Save it.
    pub new_token: Option<String>,
}

/// A connection waiting for the pairing code.
pub struct Pairing {
    conn: Connection,
    /// What the server asked, to show or speak.
    pub text: String,
}

/// Result of connecting.
pub enum Handshake {
    /// Connected and subscribed.
    Ready(Ready),
    /// The server needs a pairing code.
    NeedsPairing(Pairing),
}

async fn next(conn: &mut Connection) -> Result<Message, ClientError> {
    match tokio::time::timeout(REPLY_TIMEOUT * 2, conn.rx.recv()).await {
        Err(_) => Err(ClientError::Timeout),
        Ok(None) => Err(ClientError::Closed),
        Ok(Some(Err(e))) => Err(ClientError::Server(e)),
        Ok(Some(Ok(m))) => Ok(m),
    }
}

impl SyncClient {
    /// Connects and says hello.
    pub async fn connect(opts: ClientOptions) -> Result<Handshake, ClientError> {
        let mut conn = transport::connect(&opts.url).await?;
        let _ = conn.tx.send(Message::Hello {
            protocol: PROTOCOL_VERSION.into(),
            client_id: opts.client_id,
            device_name: opts.device_name,
            token: opts.token,
            caps: Some(opts.caps),
        });
        match next(&mut conn).await? {
            Message::Welcome { server_id, role, .. } => {
                Ok(Handshake::Ready(Self::subscribe(conn, server_id, role, None).await?))
            }
            Message::PairingRequired { text } => Ok(Handshake::NeedsPairing(Pairing { conn, text })),
            Message::Error { message, .. } => Err(ClientError::Server(message)),
            _ => Err(ClientError::Server("The server sent something unexpected.".into())),
        }
    }

    async fn subscribe(
        mut conn: Connection,
        server_id: String,
        role: Role,
        new_token: Option<String>,
    ) -> Result<Ready, ClientError> {
        let _ = conn.tx.send(Message::Subscribe { scopes: vec![] });
        let state = Arc::new(Mutex::new(State::default()));
        loop {
            if let Message::Snapshot {
                devices, trees, values, ..
            } = next(&mut conn).await?
            {
                apply_snapshot(&mut state.lock().unwrap(), devices, trees, values);
                break;
            }
        }
        let waiting: Waiting = Arc::default();
        let (ev_tx, ev_rx) = mpsc::unbounded_channel();
        let Connection { tx, rx } = conn;
        tokio::spawn(background(rx, state.clone(), waiting.clone(), ev_tx));
        Ok(Ready {
            client: SyncClient {
                tx,
                state,
                waiting,
                next_txn: AtomicU64::new(1),
                role,
                server_id,
            },
            events: ev_rx,
            new_token,
        })
    }

    /// This client's role.
    pub fn role(&self) -> Role {
        self.role
    }

    /// The server's ID.
    pub fn server_id(&self) -> &str {
        &self.server_id
    }

    /// Devices on the server.
    pub fn devices(&self) -> Vec<DeviceInfo> {
        self.state.lock().unwrap().devices.clone()
    }

    /// A device's tree.
    pub fn tree(&self, device: &str) -> Option<Arc<ParamTree>> {
        self.state.lock().unwrap().trees.get(device).cloned()
    }

    /// A value, by full parameter ID.
    pub fn value(&self, param: &str) -> Option<Json> {
        self.state.lock().unwrap().values.get(param).cloned()
    }

    /// Updates the local copy straight away, before the server confirms. The server's
    /// reply, or a later change, replaces it.
    pub fn set_local(&self, param: &str, value: Json) {
        self.state.lock().unwrap().values.insert(param.to_string(), value);
    }

    /// The last config received with its revision, if any. Send `config_get` to refresh.
    pub fn config(&self) -> Option<(Json, u64)> {
        self.state.lock().unwrap().config.clone()
    }

    /// Sends any client message, for requests without a direct reply (config, lock, learn).
    /// Results arrive as events.
    pub fn send(&self, m: Message) -> Result<(), ClientError> {
        self.tx.send(m).map_err(|_| ClientError::Closed)
    }

    /// Streams meters for these strips (for example `x32-main:ch/01`), or stops with an
    /// empty list. Levels arrive as `ClientEvent::Meters` and feed `meter_peak`.
    pub fn watch_meters(&self, params: Vec<String>) -> Result<(), ClientError> {
        if params.is_empty() {
            self.state.lock().unwrap().meters.clear();
        }
        self.tx
            .send(Message::MeterWatch { params })
            .map_err(|_| ClientError::Closed)
    }

    /// The meter peak over the last `window`. Outer None: no levels arrived in that time.
    pub fn meter_peak(&self, param: &str, window: Duration) -> Option<Option<f64>> {
        let st = self.state.lock().unwrap();
        st.meters.get(param)?.peak(now_ms(), window.as_millis() as u64)
    }

    /// Number of known values.
    pub fn value_count(&self) -> usize {
        self.state.lock().unwrap().values.len()
    }

    async fn request(&self, make: impl FnOnce(String) -> Message) -> Result<Reply, ClientError> {
        let txn = self.next_txn.fetch_add(1, Ordering::Relaxed).to_string();
        let (tx, rx) = oneshot::channel();
        self.waiting.lock().unwrap().insert(txn.clone(), tx);
        self.tx.send(make(txn.clone())).map_err(|_| ClientError::Closed)?;
        let reply = tokio::time::timeout(REPLY_TIMEOUT, rx).await;
        self.waiting.lock().unwrap().remove(&txn);
        match reply {
            Err(_) => Err(ClientError::Timeout),
            Ok(Err(_)) => Err(ClientError::Closed),
            Ok(Ok(Message::Delta { changes })) => Ok(Reply::Applied(
                changes.into_iter().next().map(|c| c.value).unwrap_or(Json::Null),
            )),
            Ok(Ok(Message::ConfirmRequired {
                confirm_token, text, ..
            })) => Ok(Reply::NeedsConfirm {
                token: confirm_token,
                text,
            }),
            Ok(Ok(Message::Error { message, .. })) => Err(ClientError::Server(message)),
            Ok(Ok(_)) => Ok(Reply::Done),
        }
    }

    /// Sets a value.
    pub async fn set(&self, param: &str, value: Json, confirm_token: Option<String>) -> Result<Reply, ClientError> {
        self.request(|txn| Message::Set {
            param: param.into(),
            value,
            txn: Some(txn),
            confirm_token,
        })
        .await
    }

    /// Steps a value.
    pub async fn nudge(
        &self,
        param: &str,
        steps: i32,
        size: NudgeSize,
        confirm_token: Option<String>,
    ) -> Result<Reply, ClientError> {
        self.request(|txn| Message::Nudge {
            param: param.into(),
            steps,
            size: Some(size),
            txn: Some(txn),
            confirm_token,
        })
        .await
    }

    /// Fires a trigger.
    pub async fn trigger(&self, param: &str, confirm_token: Option<String>) -> Result<Reply, ClientError> {
        self.request(|txn| Message::Trigger {
            param: Some(param.into()),
            action: None,
            confirm_token,
            txn: Some(txn),
        })
        .await
    }
}

impl Pairing {
    /// Sends the code. On a wrong code, the pairing comes back so the user can try again.
    pub async fn pair(mut self, code: &str) -> Result<Ready, (Option<Pairing>, ClientError)> {
        let _ = self.conn.tx.send(Message::Pair {
            code: code.trim().replace(' ', ""),
        });
        let token = loop {
            match next(&mut self.conn).await {
                Ok(Message::Paired { token, .. }) => break token,
                Ok(Message::Error { code, message, .. }) if code == "bad_code" => {
                    return Err((Some(self), ClientError::Server(message)));
                }
                Ok(Message::Error { message, .. }) => return Err((None, ClientError::Server(message))),
                Ok(_) => continue,
                Err(e) => return Err((None, e)),
            }
        };
        loop {
            match next(&mut self.conn).await {
                Ok(Message::Welcome { server_id, role, .. }) => {
                    return SyncClient::subscribe(self.conn, server_id, role, Some(token))
                        .await
                        .map_err(|e| (None, e));
                }
                Ok(_) => continue,
                Err(e) => return Err((None, e)),
            }
        }
    }
}

fn apply_snapshot(
    st: &mut State,
    devices: Vec<DeviceInfo>,
    trees: BTreeMap<String, ParamTree>,
    values: BTreeMap<String, Json>,
) {
    for d in devices {
        let prefix = format!("{}:", d.id);
        st.values.retain(|k, _| !k.starts_with(&prefix));
        st.devices.retain(|x| x.id != d.id);
        st.devices.push(d);
    }
    for (id, t) in trees {
        st.trees.insert(id, Arc::new(t));
    }
    st.values.extend(values);
}

async fn background(
    mut rx: mpsc::UnboundedReceiver<Result<Message, String>>,
    state: Arc<Mutex<State>>,
    waiting: Waiting,
    events: mpsc::UnboundedSender<ClientEvent>,
) {
    let route = |txn: &Option<String>, m: &Message| -> bool {
        let Some(t) = txn else { return false };
        match waiting.lock().unwrap().remove(t) {
            Some(w) => {
                let _ = w.send(m.clone());
                true
            }
            None => false,
        }
    };
    while let Some(m) = rx.recv().await {
        let Ok(m) = m else { continue };
        match &m {
            Message::Snapshot {
                devices, trees, values, ..
            } => {
                let ids: Vec<String> = trees.keys().cloned().collect();
                apply_snapshot(
                    &mut state.lock().unwrap(),
                    devices.clone(),
                    trees.clone(),
                    values.clone(),
                );
                for id in ids {
                    let _ = events.send(ClientEvent::TreeChanged(id));
                }
            }
            Message::Delta { changes } => {
                {
                    let mut st = state.lock().unwrap();
                    for c in changes {
                        st.values.insert(c.param.clone(), c.value.clone());
                    }
                }
                let txn = changes.iter().find_map(|c| c.txn.clone());
                if !route(&txn, &m) {
                    for c in changes {
                        let _ = events.send(ClientEvent::Value {
                            param: c.param.clone(),
                            value: c.value.clone(),
                            source: c.source,
                        });
                    }
                }
            }
            Message::ConfirmRequired { txn, .. } => {
                route(txn, &m);
            }
            Message::Error { txn, message, .. } => {
                if !route(txn, &m) {
                    let _ = events.send(ClientEvent::Error(message.clone()));
                }
            }
            Message::Announce { announcement } => {
                if !route(&announcement.coalesce_key, &m) {
                    let _ = events.send(ClientEvent::Announce(announcement.clone()));
                }
            }
            Message::Config { config, rev } => {
                state.lock().unwrap().config = Some((config.clone(), *rev));
                let _ = events.send(ClientEvent::Config {
                    config: config.clone(),
                    rev: *rev,
                });
            }
            Message::ConfigChanged { rev, ops } => {
                let _ = events.send(ClientEvent::ConfigChanged {
                    rev: *rev,
                    ops: ops.clone(),
                });
            }
            Message::Vars { values } => {
                let _ = events.send(ClientEvent::Vars(values.clone()));
            }
            Message::WizardReply { .. } => {
                let _ = events.send(ClientEvent::Wizard(m.clone()));
            }
            Message::SnapshotReply { req, ok, text, names } => {
                let _ = events.send(ClientEvent::Snapshot {
                    req: *req,
                    ok: *ok,
                    text: text.clone(),
                    names: names.clone(),
                });
            }
            Message::LockState { locked, allow } => {
                let _ = events.send(ClientEvent::LockState {
                    locked: *locked,
                    allow: allow.clone(),
                });
            }
            Message::Learned { param, name } => {
                let _ = events.send(ClientEvent::Learned {
                    param: param.clone(),
                    name: name.clone(),
                });
            }
            Message::Meters { frames } => {
                {
                    let mut st = state.lock().unwrap();
                    let t = now_ms();
                    for f in frames {
                        st.meters.entry(f.param.clone()).or_default().push(t, f.db);
                    }
                }
                let _ = events.send(ClientEvent::Meters(frames.clone()));
            }
            Message::Health { device, state: h } => {
                if let Some(d) = state.lock().unwrap().devices.iter_mut().find(|d| &d.id == device) {
                    d.health = *h;
                }
                let _ = events.send(ClientEvent::Health {
                    device: device.clone(),
                    state: *h,
                });
            }
            _ => {}
        }
    }
    let _ = events.send(ClientEvent::Disconnected);
}
