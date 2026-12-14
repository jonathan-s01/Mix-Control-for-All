// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A fake Home Assistant WebSocket server for tests and demos. It signs in with one token,
//! answers `get_states`, sends `state_changed` events, and carries out the service calls the
//! driver makes (turning things on and off, brightness, volume, cover position).

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value as Json, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message as Frame;

/// A running fake Home Assistant.
pub struct FakeHa {
    addr: SocketAddr,
    states: Arc<Mutex<BTreeMap<String, Json>>>,
    events: broadcast::Sender<Json>,
    calls: Arc<Mutex<Vec<Json>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeHa {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeHa {
    /// Starts on a free local port with these states, accepting only `token`.
    pub async fn start(token: &str, states: Vec<Json>) -> std::io::Result<Self> {
        Self::start_with(token, states, |s| async { Some(s) }).await
    }

    /// Like `start`, but `wrap` first turns each connection into the stream to use, for example
    /// an encrypted one. None drops the connection.
    pub async fn start_with<S, F>(
        token: &str,
        states: Vec<Json>,
        wrap: impl Fn(TcpStream) -> F + Send + Sync + 'static,
    ) -> std::io::Result<Self>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
        F: Future<Output = Option<S>> + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let map: BTreeMap<String, Json> = states
            .into_iter()
            .filter_map(|s| Some((s["entity_id"].as_str()?.to_string(), s)))
            .collect();
        let states = Arc::new(Mutex::new(map));
        let (events, _) = broadcast::channel(256);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (s, e, c, token) = (states.clone(), events.clone(), calls.clone(), token.to_string());
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (s, e, c, token) = (s.clone(), e.clone(), c.clone(), token.clone());
                let stream = wrap(stream);
                tokio::spawn(async move {
                    let Some(stream) = stream.await else { return };
                    if let Ok(ws) = accept_async(stream).await {
                        serve(ws, &token, s, e, c).await;
                    }
                });
            }
        });
        Ok(Self {
            addr,
            states,
            events,
            calls,
            task,
        })
    }

    /// Where it listens.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Changes an entity as if someone used it in Home Assistant.
    pub fn set_state(&self, state: Json) {
        set(&self.states, &self.events, state);
    }

    /// An entity's state now.
    pub fn state(&self, entity: &str) -> Option<Json> {
        self.states.lock().unwrap().get(entity).cloned()
    }

    /// Every service call received, as sent.
    pub fn calls(&self) -> Vec<Json> {
        self.calls.lock().unwrap().clone()
    }
}

fn set(states: &Mutex<BTreeMap<String, Json>>, events: &broadcast::Sender<Json>, state: Json) {
    let Some(id) = state["entity_id"].as_str().map(str::to_string) else {
        return;
    };
    let old = states.lock().unwrap().insert(id.clone(), state.clone());
    let _ = events.send(json!({
        "event_type": "state_changed",
        "data": {"entity_id": id, "old_state": old, "new_state": state},
    }));
}

fn apply(states: &Mutex<BTreeMap<String, Json>>, events: &broadcast::Sender<Json>, call: &Json) -> Result<(), String> {
    let entity = call["target"]["entity_id"].as_str().ok_or("no target")?;
    let mut s = states.lock().unwrap().get(entity).cloned().ok_or("Entity not found")?;
    let data = &call["service_data"];
    match call["service"].as_str().unwrap_or("") {
        "turn_on" => {
            if !entity.starts_with("scene.") && !entity.starts_with("script.") {
                s["state"] = json!("on");
            }
            if let Some(p) = data["brightness_pct"].as_f64() {
                s["attributes"]["brightness"] = json!((p / 100.0 * 255.0).round());
            }
        }
        "turn_off" => s["state"] = json!("off"),
        "volume_set" => s["attributes"]["volume_level"] = data["volume_level"].clone(),
        "volume_mute" => s["attributes"]["is_volume_muted"] = data["is_volume_muted"].clone(),
        "set_cover_position" => s["attributes"]["current_position"] = data["position"].clone(),
        "set_value" => s["state"] = json!(data["value"].to_string()),
        "set_temperature" => s["attributes"]["temperature"] = data["temperature"].clone(),
        "open_cover" | "close_cover" | "stop_cover" => {}
        other => return Err(format!("Service {other} not found")),
    }
    set(states, events, s);
    Ok(())
}

async fn serve(
    mut ws: tokio_tungstenite::WebSocketStream<impl AsyncRead + AsyncWrite + Unpin>,
    token: &str,
    states: Arc<Mutex<BTreeMap<String, Json>>>,
    events: broadcast::Sender<Json>,
    calls: Arc<Mutex<Vec<Json>>>,
) {
    let send = |v: Json| Frame::text(v.to_string());
    if ws
        .send(send(json!({"type": "auth_required", "ha_version": "fake"})))
        .await
        .is_err()
    {
        return;
    }
    let Some(Ok(Frame::Text(t))) = ws.next().await else {
        return;
    };
    let auth: Json = serde_json::from_str(&t).unwrap_or_default();
    if auth["access_token"] != token {
        let _ = ws
            .send(send(json!({"type": "auth_invalid", "message": "Invalid access token"})))
            .await;
        return;
    }
    let _ = ws.send(send(json!({"type": "auth_ok"}))).await;
    let mut rx = events.subscribe();
    let mut sub: Option<u64> = None;
    loop {
        tokio::select! {
            m = ws.next() => {
                let Some(Ok(Frame::Text(t))) = m else { return };
                let m: Json = serde_json::from_str(&t).unwrap_or_default();
                let id = m["id"].as_u64().unwrap_or(0);
                let reply = match m["type"].as_str().unwrap_or("") {
                    "get_states" => {
                        let all: Vec<Json> = states.lock().unwrap().values().cloned().collect();
                        json!({"id": id, "type": "result", "success": true, "result": all})
                    }
                    "subscribe_events" => {
                        sub = Some(id);
                        json!({"id": id, "type": "result", "success": true, "result": null})
                    }
                    "call_service" => {
                        calls.lock().unwrap().push(m.clone());
                        match apply(&states, &events, &m) {
                            Ok(()) => json!({"id": id, "type": "result", "success": true, "result": {"context": {}}}),
                            Err(e) => json!({"id": id, "type": "result", "success": false, "error": {"code": "not_found", "message": e}}),
                        }
                    }
                    _ => json!({"id": id, "type": "result", "success": false, "error": {"code": "unknown_command", "message": "Unknown command."}}),
                };
                if ws.send(send(reply)).await.is_err() {
                    return;
                }
            }
            e = rx.recv() => {
                if let (Ok(event), Some(id)) = (e, sub)
                    && ws.send(send(json!({"id": id, "type": "event", "event": event}))).await.is_err()
                {
                    return;
                }
            }
        }
    }
}
