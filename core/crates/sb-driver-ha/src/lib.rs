// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Home Assistant driver (spec M7): the WebSocket API with a long-lived access token. Reads
//! every state, follows `state_changed` events, and sets values by calling services. Entities
//! map to parameters by domain (see [`map`]).

pub mod fake;
pub mod map;
pub mod tls;

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use sb_driver_api::{
    Capabilities, DeviceConfig, Driver, DriverError, DriverEvent, EventSink, Health, MeterRequest, RefreshScope,
    Result, Source,
};
use sb_model::{ParamTree, Value};
use serde_json::{Value as Json, json};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message as Frame;
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream, client_async_tls_with_config};

use crate::tls::Tls;

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;
type Reply = oneshot::Sender<std::result::Result<Json, String>>;

const TOKEN_REFUSED: &str = "Home Assistant refused the access token";

/// Home Assistant's default port.
pub const DEFAULT_PORT: u16 = 8123;

/// Driver options.
#[derive(Debug, Clone)]
pub struct HaOptions {
    /// A long-lived access token, made in the Home Assistant user profile.
    pub token: String,
    /// WebSocket path.
    pub path: String,
    /// Set to use an encrypted connection (wss).
    pub tls: Option<Tls>,
    /// How long to wait for connecting, signing in and each reply.
    pub timeout: Duration,
    /// Reconnect backoff steps; the last one repeats.
    pub backoff: Vec<Duration>,
}

impl HaOptions {
    /// Options with this token and the usual defaults.
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            token: token.into(),
            path: "/api/websocket".into(),
            tls: None,
            timeout: Duration::from_secs(5),
            backoff: [1, 2, 5, 10, 30].map(Duration::from_secs).to_vec(),
        }
    }
}

struct Shared {
    tree: RwLock<Arc<ParamTree>>,
    values: Mutex<BTreeMap<String, Value>>,
    states: Mutex<HashMap<String, Json>>,
    sink: EventSink,
}

impl Shared {
    fn load(&self, states: Vec<Json>) {
        let (tree, values) = map::build(&states);
        *self.tree.write().unwrap() = Arc::new(tree);
        let old = std::mem::replace(&mut *self.values.lock().unwrap(), values.clone());
        let mut map = self.states.lock().unwrap();
        map.clear();
        for s in states {
            if let Some(id) = s.get("entity_id").and_then(Json::as_str) {
                map.insert(id.to_string(), s.clone());
            }
        }
        drop(map);
        let _ = self.sink.send(DriverEvent::TreeChanged);
        if old.is_empty() {
            return; // First load: listeners read the values with the tree.
        }
        for (path, v) in values {
            if old.get(&path) != Some(&v) {
                let _ = self.sink.send(DriverEvent::ValueChanged {
                    path,
                    value: v,
                    source: Source::Device,
                });
            }
        }
    }

    /// A `state_changed` event's new state (null when the entity was removed).
    fn state_changed(&self, entity: &str, new: Option<Json>) {
        let old = {
            let mut states = self.states.lock().unwrap();
            match &new {
                Some(s) => states.insert(entity.to_string(), s.clone()),
                None => states.remove(entity),
            }
        };
        let before = old.as_ref().map(map::entity_params).unwrap_or_default();
        let after = new.as_ref().map(map::entity_params).unwrap_or_default();
        let shape = |p: &[(sb_model::ParamDef, Option<Value>)]| p.iter().map(|(d, _)| d.clone()).collect::<Vec<_>>();
        let renamed = match (&old, &new) {
            (Some(o), Some(n)) => o.pointer("/attributes/friendly_name") != n.pointer("/attributes/friendly_name"),
            _ => true,
        };
        if renamed || shape(&before) != shape(&after) {
            // New, removed or renamed: rebuild the tree.
            let all: Vec<Json> = self.states.lock().unwrap().values().cloned().collect();
            self.load(all);
            return;
        }
        let mut values = self.values.lock().unwrap();
        for (d, v) in after {
            let Some(v) = v else { continue };
            if values.get(&d.path) != Some(&v) {
                values.insert(d.path.clone(), v.clone());
                let _ = self.sink.send(DriverEvent::ValueChanged {
                    path: d.path,
                    value: v,
                    source: Source::Device,
                });
            }
        }
    }
}

/// The Home Assistant driver.
pub struct HaDriver {
    opts: HaOptions,
    shared: Option<Arc<Shared>>,
    cmds: Option<mpsc::UnboundedSender<(Json, Reply)>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl HaDriver {
    /// A driver with these options.
    pub fn new(opts: HaOptions) -> Self {
        Self {
            opts,
            shared: None,
            cmds: None,
            task: None,
        }
    }

    async fn call(&self, cmd: Json) -> Result<Json> {
        let tx = self.cmds.as_ref().ok_or(DriverError::NotConnected)?;
        let (reply, rx) = oneshot::channel();
        tx.send((cmd, reply)).map_err(|_| DriverError::NotConnected)?;
        match tokio::time::timeout(self.opts.timeout, rx).await {
            Ok(Ok(Ok(v))) => Ok(v),
            Ok(Ok(Err(e))) => Err(DriverError::BadValue(format!("Home Assistant said: {e}"))),
            Ok(Err(_)) => Err(DriverError::NotConnected),
            Err(_) => Err(DriverError::BadValue("Home Assistant did not answer in time.".into())),
        }
    }
}

async fn recv_json(ws: &mut Ws, timeout: Duration) -> std::result::Result<Json, String> {
    loop {
        let frame = tokio::time::timeout(timeout, ws.next())
            .await
            .map_err(|_| "Home Assistant did not answer in time.".to_string())?;
        match frame {
            Some(Ok(Frame::Text(t))) => return serde_json::from_str(&t).map_err(|e| e.to_string()),
            Some(Ok(Frame::Close(_))) | None => return Err("Home Assistant closed the connection.".into()),
            Some(Err(e)) => return Err(e.to_string()),
            Some(Ok(_)) => {}
        }
    }
}

async fn send_json(ws: &mut Ws, v: &Json) -> std::result::Result<(), String> {
    ws.send(Frame::text(v.to_string())).await.map_err(|e| e.to_string())
}

/// Opens the WebSocket. Errors are speakable.
async fn dial(address: SocketAddr, opts: &HaOptions) -> std::result::Result<Ws, String> {
    let (url, connector) = match &opts.tls {
        None => (format!("ws://{address}{}", opts.path), Connector::Plain),
        Some(t) => (
            format!("wss://{}:{}{}", t.host, address.port(), opts.path),
            Connector::Rustls(tls::client_config(t.cert_file.as_deref())?),
        ),
    };
    let stream = TcpStream::connect(address)
        .await
        .map_err(|e| format!("Could not reach Home Assistant: {e}"))?;
    match client_async_tls_with_config(url, stream, None, Some(connector)).await {
        Ok((ws, _)) => Ok(ws),
        Err(e) if e.to_string().contains("certificate") => Err(format!(
            "Home Assistant's certificate is not trusted: {e}. If it is a home-made one, name it in cert_file."
        )),
        Err(e) => Err(format!("Could not reach Home Assistant: {e}")),
    }
}

/// Connects, signs in and reads every state. Errors are speakable.
async fn open(address: SocketAddr, opts: &HaOptions) -> std::result::Result<(Ws, Vec<Json>), String> {
    let mut ws = tokio::time::timeout(opts.timeout, dial(address, opts))
        .await
        .map_err(|_| "Home Assistant did not answer in time.".to_string())??;
    let hello = recv_json(&mut ws, opts.timeout).await?;
    if hello["type"] != "auth_required" {
        return Err("That does not look like Home Assistant.".into());
    }
    send_json(&mut ws, &json!({"type": "auth", "access_token": opts.token})).await?;
    let auth = recv_json(&mut ws, opts.timeout).await?;
    if auth["type"] != "auth_ok" {
        return Err(format!(
            "{TOKEN_REFUSED}. Make a new long-lived token in your Home Assistant profile."
        ));
    }
    send_json(&mut ws, &json!({"id": 1, "type": "get_states"})).await?;
    loop {
        let m = recv_json(&mut ws, opts.timeout).await?;
        if m["id"] == 1 {
            if m["success"] != true {
                return Err(format!(
                    "Home Assistant could not list states: {}",
                    m["error"]["message"]
                ));
            }
            let states = m["result"].as_array().cloned().unwrap_or_default();
            return Ok((ws, states));
        }
    }
}

/// Runs one connection until it fails.
async fn run(mut ws: Ws, shared: &Shared, cmds: &mut mpsc::UnboundedReceiver<(Json, Reply)>) -> String {
    if let Err(e) = send_json(
        &mut ws,
        &json!({"id": 2, "type": "subscribe_events", "event_type": "state_changed"}),
    )
    .await
    {
        return e;
    }
    let mut next_id: u64 = 3;
    let mut pending: HashMap<u64, Reply> = HashMap::new();
    loop {
        tokio::select! {
            frame = ws.next() => {
                let text = match frame {
                    Some(Ok(Frame::Text(t))) => t,
                    Some(Ok(Frame::Close(_))) | None => return "Home Assistant closed the connection.".into(),
                    Some(Err(e)) => return e.to_string(),
                    Some(Ok(_)) => continue,
                };
                let Ok(m) = serde_json::from_str::<Json>(&text) else { continue };
                match m["type"].as_str() {
                    Some("event") => {
                        let data = &m["event"]["data"];
                        if let Some(entity) = data["entity_id"].as_str() {
                            let new = Some(data["new_state"].clone()).filter(|s| !s.is_null());
                            shared.state_changed(entity, new);
                        }
                    }
                    Some("result") => {
                        if let Some(reply) = m["id"].as_u64().and_then(|id| pending.remove(&id)) {
                            let r = if m["success"] == true {
                                Ok(m["result"].clone())
                            } else {
                                Err(m["error"]["message"].as_str().unwrap_or("unknown error").to_string())
                            };
                            let _ = reply.send(r);
                        }
                    }
                    _ => {}
                }
            }
            cmd = cmds.recv() => {
                let Some((mut cmd, reply)) = cmd else { return "stopped".into() };
                cmd["id"] = json!(next_id);
                pending.insert(next_id, reply);
                next_id += 1;
                if let Err(e) = send_json(&mut ws, &cmd).await {
                    return e;
                }
            }
        }
    }
}

async fn supervise(
    address: SocketAddr,
    opts: HaOptions,
    shared: Arc<Shared>,
    ws: Ws,
    mut cmds: mpsc::UnboundedReceiver<(Json, Reply)>,
) {
    let mut ws = Some(ws);
    let mut attempt = 0usize;
    loop {
        if let Some(conn) = ws.take() {
            attempt = 0;
            let why = run(conn, &shared, &mut cmds).await;
            if why == "stopped" {
                return;
            }
            let _ = shared.sink.send(DriverEvent::Health(Health::Lost));
            let _ = shared.sink.send(DriverEvent::Log(
                sb_driver_api::LogLevel::Warn,
                format!("Lost Home Assistant: {why}"),
            ));
        }
        let wait = opts.backoff[attempt.min(opts.backoff.len().saturating_sub(1))];
        attempt += 1;
        // Commands while disconnected fail at once rather than wait.
        let deadline = tokio::time::Instant::now() + wait;
        while let Ok(Some((_, reply))) = tokio::time::timeout_at(deadline, cmds.recv()).await {
            let _ = reply.send(Err("not connected".into()));
        }
        match open(address, &opts).await {
            Ok((conn, states)) => {
                shared.load(states);
                let _ = shared.sink.send(DriverEvent::Health(Health::Connected));
                ws = Some(conn);
            }
            Err(e) if e.contains(TOKEN_REFUSED) => {
                // Home Assistant bans addresses after repeated failed sign-ins: stop trying.
                let _ = shared.sink.send(DriverEvent::Log(sb_driver_api::LogLevel::Error, e));
                while let Some((_, reply)) = cmds.recv().await {
                    let _ = reply.send(Err("the access token was refused".into()));
                }
                return;
            }
            Err(_) => {}
        }
    }
}

#[async_trait]
impl Driver for HaDriver {
    fn kind(&self) -> &'static str {
        "home_assistant"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            scenes: true,
            ..Capabilities::default()
        }
    }

    async fn connect(&mut self, cfg: &DeviceConfig, sink: EventSink) -> Result<()> {
        let (ws, states) = open(cfg.address, &self.opts).await.map_err(DriverError::BadValue)?;
        let shared = Arc::new(Shared {
            tree: RwLock::new(Arc::new(ParamTree::new())),
            values: Mutex::new(BTreeMap::new()),
            states: Mutex::new(HashMap::new()),
            sink,
        });
        shared.load(states);
        let (tx, rx) = mpsc::unbounded_channel();
        self.task = Some(tokio::spawn(supervise(
            cfg.address,
            self.opts.clone(),
            shared.clone(),
            ws,
            rx,
        )));
        let _ = shared.sink.send(DriverEvent::Health(Health::Connected));
        self.cmds = Some(tx);
        self.shared = Some(shared);
        Ok(())
    }

    async fn disconnect(&mut self) -> Result<()> {
        self.cmds = None;
        if let Some(t) = self.task.take() {
            t.abort();
        }
        self.shared = None;
        Ok(())
    }

    fn tree(&self) -> Arc<ParamTree> {
        self.shared
            .as_ref()
            .map_or_else(|| Arc::new(ParamTree::new()), |s| s.tree.read().unwrap().clone())
    }

    fn value(&self, path: &str) -> Option<Value> {
        self.shared.as_ref()?.values.lock().unwrap().get(path).cloned()
    }

    async fn set(&self, path: &str, value: Value) -> Result<()> {
        let s = self.shared.as_ref().ok_or(DriverError::NotConnected)?;
        let def = s
            .tree
            .read()
            .unwrap()
            .param(path)
            .cloned()
            .ok_or_else(|| DriverError::UnknownParam(path.into()))?;
        if def.readonly {
            return Err(DriverError::ReadOnly(def.name));
        }
        let call = map::call_for(path, &value).map_err(DriverError::BadValue)?;
        self.call(call.command()).await?;
        Ok(())
    }

    async fn trigger(&self, path: &str) -> Result<()> {
        let call = map::trigger_for(path).map_err(DriverError::BadValue)?;
        self.call(call.command()).await?;
        Ok(())
    }

    async fn refresh(&self, _scope: RefreshScope) -> Result<()> {
        let states = self.call(json!({"type": "get_states"})).await?;
        if let (Some(s), Some(list)) = (&self.shared, states.as_array()) {
            s.load(list.clone());
        }
        Ok(())
    }

    async fn meters(&self, _req: MeterRequest) -> Result<()> {
        Err(DriverError::Unsupported("meters"))
    }
}

impl Drop for HaDriver {
    fn drop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
    }
}

#[cfg(test)]
mod tests;
