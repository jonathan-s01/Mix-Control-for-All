// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Physical surfaces on the server (spec 10): opens each surface's MIDI port, runs its
//! [`Surface`], carries out its effects through the engine, and speaks through its announcer.

use std::sync::Arc;
use std::time::Duration;

use sb_announce::{Announcement, Category, Priority, Target};
use sb_engine::{EngineEvent, Outcome};
use sb_model::{ParamId, ParamTree, Value};
use sb_surface::{Announcer, Effect, Feedback, InputEvent, ProfileConfig, SayKind, Surface, SurfaceConfig, World};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;

use crate::Server;

/// How long to wait before looking for a missing surface again.
pub const PORT_RETRY: Duration = Duration::from_secs(5);

/// Both directions of one MIDI connection, as raw bytes.
pub struct MidiLink {
    /// Bytes to the surface. A plain channel, so a platform thread can own the port.
    pub to_surface: std::sync::mpsc::Sender<Vec<u8>>,
    /// Bytes from the surface.
    pub from_surface: mpsc::UnboundedReceiver<Vec<u8>>,
}

/// A way to open MIDI ports by name.
pub trait MidiBackend: Send + Sync {
    /// Input and output port names, for listing.
    fn ports(&self) -> Vec<String>;
    /// Opens the first input and output whose names contain `hint` (case-insensitive).
    fn open(&self, hint: &str) -> Result<MidiLink, String>;
}

/// Both directions of one Stream Deck.
pub struct DeckLink {
    /// Keys in a row, rows of keys, and knobs.
    pub size: (u8, u8, u8),
    /// What to show on keys and beside knobs.
    pub to_deck: std::sync::mpsc::Sender<Feedback>,
    /// What was pressed and turned.
    pub from_deck: mpsc::UnboundedReceiver<InputEvent>,
}

/// A way to open Stream Decks.
pub trait DeckBackend: Send + Sync {
    /// Opens the deck whose serial number contains `serial`, or the first one found.
    fn open(&self, serial: Option<&str>) -> Result<DeckLink, String>;
}

/// An open surface of either kind.
pub enum Link {
    /// Over MIDI.
    Midi(MidiLink),
    /// A Stream Deck.
    Deck(DeckLink),
}

impl From<MidiLink> for Link {
    fn from(l: MidiLink) -> Self {
        Link::Midi(l)
    }
}

impl From<DeckLink> for Link {
    fn from(l: DeckLink) -> Self {
        Link::Deck(l)
    }
}

enum Incoming {
    Bytes(Vec<u8>),
    Event(InputEvent),
}

impl Link {
    /// The next input, or None once the surface has gone.
    async fn recv(&mut self) -> Option<Incoming> {
        match self {
            Link::Midi(l) => l.from_surface.recv().await.map(Incoming::Bytes),
            Link::Deck(l) => l.from_deck.recv().await.map(Incoming::Event),
        }
    }

    /// Sends feedback. False if the surface has gone.
    fn send(&self, surface: &Surface, f: Feedback) -> bool {
        match self {
            Link::Midi(l) => {
                let bytes = surface.midi_for(&f);
                bytes.is_empty() || l.to_surface.send(bytes).is_ok()
            }
            Link::Deck(l) => l.to_deck.send(f).is_ok(),
        }
    }
}

/// Reads surfaces from the config's `surfaces` array. Bad entries are reported and skipped.
pub fn from_config(config: &serde_json::Value) -> (Vec<SurfaceConfig>, Vec<String>) {
    let mut ok = Vec::new();
    let mut errors = Vec::new();
    for (i, v) in config
        .get("surfaces")
        .and_then(|s| s.as_array())
        .into_iter()
        .flatten()
        .enumerate()
    {
        // A surface can be written inline, or as a text mapping file: {"mapping_file": "nano.map"}.
        if let Some(path) = v.get("mapping_file").and_then(|p| p.as_str()) {
            match std::fs::read_to_string(path) {
                Ok(text) => match sb_surface::text::parse(&text) {
                    Ok(s) => ok.push(s),
                    Err(es) => errors.extend(es.into_iter().map(|e| format!("Mapping file {path}: {e}"))),
                },
                Err(e) => errors.push(format!("Mapping file {path} could not be read: {e}")),
            }
            continue;
        }
        match serde_json::from_value::<SurfaceConfig>(v.clone()) {
            Ok(s) => ok.push(s),
            Err(e) => errors.push(format!("Surface {} is not valid: {e}", i + 1)),
        }
    }
    (ok, errors)
}

struct EngineWorld<'a> {
    server: &'a Server,
    device: &'a str,
    tree: Arc<ParamTree>,
}

impl World for EngineWorld<'_> {
    fn tree(&self) -> &ParamTree {
        &self.tree
    }

    fn value(&self, path: &str) -> Option<Value> {
        let id = ParamId::new(self.device, path).ok()?;
        self.server.engine.value(&id)
    }

    fn component_target(&self, id: &str) -> Option<String> {
        struct VarEnv<'a>(&'a Server);
        impl sb_ui::Env for VarEnv<'_> {
            fn get(&self, name: &str) -> Option<sb_ui::Value> {
                Some(match self.0.vars.lock().unwrap().get(name)? {
                    serde_json::Value::Bool(b) => sb_ui::Value::Bool(*b),
                    serde_json::Value::Number(n) => sb_ui::Value::Num(n.as_f64()?),
                    serde_json::Value::String(t) => sb_ui::Value::Text(t.clone()),
                    _ => return None,
                })
            }
        }
        let first = self
            .server
            .dashboards
            .lock()
            .unwrap()
            .iter()
            .find_map(|d| d.component_targets(id, &VarEnv(self.server)))?
            .into_iter()
            .next()?;
        let prefix = format!("{}:", self.device);
        Some(first.strip_prefix(&prefix).map_or(first.clone(), String::from))
    }

    fn var(&self, name: &str) -> Option<Value> {
        Some(match self.server.vars.lock().unwrap().get(name)? {
            serde_json::Value::Bool(b) => Value::Bool(*b),
            serde_json::Value::Number(n) => Value::Number(n.as_f64()?),
            serde_json::Value::String(t) => Value::Text(t.clone()),
            _ => return None,
        })
    }
}

fn world<'a>(server: &'a Server, device: &'a str) -> Option<EngineWorld<'a>> {
    Some(EngineWorld {
        server,
        device,
        tree: server.engine.tree(device).ok()?,
    })
}

fn now_ms() -> u64 {
    sb_sync::now_ms()
}

/// Runs a surface on a backend: opens its port (retrying while it is missing) and runs it
/// until the port closes, then looks for it again. Never returns.
pub async fn keep_running(server: Arc<Server>, config: SurfaceConfig, backend: Arc<dyn MidiBackend>) {
    let hint = config.port.clone().unwrap_or_else(|| config.name.clone());
    retry(server, config, |c| Ok((backend.open(&hint)?.into(), c))).await;
}

/// Like [`keep_running`], for a Stream Deck. Its `port` is part of a serial number, needed
/// only with more than one deck.
pub async fn keep_running_deck(server: Arc<Server>, config: SurfaceConfig, backend: Arc<dyn DeckBackend>) {
    retry(server, config, |c| {
        let link = backend.open(c.port.as_deref())?;
        let config = sized(&link, c);
        Ok((link.into(), config))
    })
    .await;
}

/// The config with the size the deck really has.
pub fn sized(link: &DeckLink, mut config: SurfaceConfig) -> SurfaceConfig {
    let (columns, rows, knobs) = link.size;
    config.profile = ProfileConfig::StreamDeck { columns, rows, knobs };
    config
}

async fn retry(
    server: Arc<Server>,
    config: SurfaceConfig,
    open: impl Fn(SurfaceConfig) -> Result<(Link, SurfaceConfig), String>,
) {
    let mut warned = false;
    loop {
        match open(config.clone()) {
            Ok((link, config)) => {
                warned = false;
                tracing::info!("Surface {} connected.", config.name);
                run(server.clone(), config.clone(), link).await;
                say(
                    &server,
                    &config,
                    format!("{} disconnected.", config.name),
                    SayKind::Action,
                );
            }
            Err(e) if !warned => {
                tracing::warn!(
                    "Surface {}: {e}. Retrying every {} seconds.",
                    config.name,
                    PORT_RETRY.as_secs()
                );
                warned = true;
            }
            Err(_) => {}
        }
        tokio::time::sleep(PORT_RETRY).await;
    }
}

/// Runs one surface on an open link until the link closes.
pub async fn run(server: Arc<Server>, config: SurfaceConfig, link: impl Into<Link>) {
    let mut link = link.into();
    let mut surface = Surface::new(config.clone());
    let mut events = server.engine.subscribe();
    let mut notices = server.notices();
    let Some(w) = world(&server, &config.device) else {
        tracing::warn!("Surface {}: there is no device called {}.", config.name, config.device);
        return;
    };
    let effects = surface.refresh_all(&w);
    drop(w);
    if !apply(&server, &mut surface, &link, effects).await {
        return;
    }
    let mut intro = format!("{} ready. {}", config.name, {
        let w = world(&server, &config.device);
        w.map(|w| surface.where_am_i(&w)).unwrap_or_default()
    });
    if surface.lacks_touch() {
        intro.push_str(&match surface.preview_key() {
            Some(key) => format!(". Hold {key}, and press another button to hear what it does."),
            None => {
                ". This surface has no touch sensing. Set a preview modifier in the config, to hear what buttons do."
                    .into()
            }
        });
    }
    say(&server, &config, intro, SayKind::Layer);
    loop {
        tokio::select! {
            input = link.recv() => {
                let Some(input) = input else { return };
                let Some(w) = world(&server, &config.device) else { continue };
                let effects = match input {
                    Incoming::Bytes(bytes) => {
                        let effects = surface.feed(&bytes, &w, now_ms());
                        // So a live test can tell a button that did nothing from one that never arrived.
                        if effects.is_empty() && is_press(&bytes) {
                            tracing::info!("[{}] a button did nothing: {}", config.name, hex(&bytes));
                        }
                        effects
                    }
                    Incoming::Event(e) => surface.handle(&e, &w, now_ms()),
                };
                drop(w);
                if !apply(&server, &mut surface, &link, effects).await {
                    return;
                }
            }
            n = notices.recv() => {
                let Ok(sb_sync::Message::Vars { values }) = n else { continue };
                let Some(w) = world(&server, &config.device) else { continue };
                // Conditional bindings may now apply or stop applying.
                let mut effects = if surface.is_conditional() { surface.refresh(&w) } else { Vec::new() };
                if let Some(name) = config.follow.as_deref()
                    && let Some(channel) = values.get(name).and_then(|v| v.as_f64())
                {
                    effects.extend(surface.follow_channel(channel as u32, &w));
                }
                drop(w);
                if !apply(&server, &mut surface, &link, effects).await {
                    return;
                }
            }
            e = events.recv() => {
                let effects = match e {
                    Ok(EngineEvent::Value { id, .. }) if id.device == config.device => {
                        world(&server, &config.device).map(|w| surface.param_changed(&id.path, &w)).unwrap_or_default()
                    }
                    Ok(EngineEvent::TreeChanged { device }) if device == config.device => {
                        world(&server, &config.device).map(|w| surface.refresh(&w)).unwrap_or_default()
                    }
                    Err(RecvError::Lagged(_)) => world(&server, &config.device).map(|w| surface.refresh(&w)).unwrap_or_default(),
                    Err(RecvError::Closed) => return,
                    _ => continue,
                };
                if !apply(&server, &mut surface, &link, effects).await {
                    return;
                }
            }
        }
    }
}

/// True for a note-on with a velocity, which is how most surfaces report a press.
fn is_press(bytes: &[u8]) -> bool {
    matches!(bytes, [status, _, velocity, ..] if status & 0xF0 == 0x90 && *velocity > 0)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

/// Carries out effects. Returns false if the surface's port has closed.
async fn apply(server: &Server, surface: &mut Surface, link: &Link, effects: Vec<Effect>) -> bool {
    let config = surface.config().clone();
    let mut open = true;
    for e in effects {
        match e {
            Effect::Feedback(f) => open &= link.send(surface, f),
            Effect::Say { text, kind } => say(server, &config, text, kind),
            Effect::SetVar { name, value } => server.set_var(&name, &value),
            Effect::Set { path, value } => {
                let Ok(id) = ParamId::new(&config.device, &path) else {
                    continue;
                };
                if let Some(why) = locked(server, &id) {
                    say(server, &config, why, SayKind::Action);
                    continue;
                }
                // The surface asked for its own second press, so confirm straight away.
                let r = match server.engine.set(&id, value.clone(), None).await {
                    Ok(Outcome::NeedsConfirm { token, .. }) => server.engine.set(&id, value, Some(&token)).await,
                    other => other,
                };
                if let Err(e) = r {
                    say(server, &config, e.to_string(), SayKind::Action);
                }
            }
            Effect::Trigger { path } => {
                let Ok(id) = ParamId::new(&config.device, &path) else {
                    continue;
                };
                if let Some(why) = locked(server, &id) {
                    say(server, &config, why, SayKind::Action);
                    continue;
                }
                let r = match server.engine.trigger(&id, None).await {
                    Ok(Outcome::NeedsConfirm { token, .. }) => server.engine.trigger(&id, Some(&token)).await,
                    other => other,
                };
                match r {
                    Ok(_) => say(server, &config, "Done.".into(), SayKind::Action),
                    Err(e) => say(server, &config, e.to_string(), SayKind::Action),
                }
            }
        }
    }
    open
}

/// Why the performance lock refuses this change, if it does.
fn locked(server: &Server, id: &ParamId) -> Option<String> {
    let def = server
        .engine
        .tree(&id.device)
        .ok()
        .and_then(|t| t.param(&id.path).cloned());
    let lockable = def.as_ref().is_some_and(|d| d.dangerous == sb_model::Danger::Lockable);
    if server.editor.lock().unwrap().allows(&id.to_string(), lockable) {
        return None;
    }
    let name = def.map_or_else(|| id.to_string(), |d| d.name);
    Some(format!("Locked. {name} cannot be changed."))
}

/// Speaks a line through a surface's announcer.
pub fn say(server: &Server, config: &SurfaceConfig, text: String, kind: SayKind) {
    let (category, priority, coalesce) = match kind {
        SayKind::Preview => (Category::Preview, Priority::Normal, true),
        SayKind::Layer => (Category::Layer, Priority::Normal, true),
        SayKind::Action => (Category::Action, Priority::High, false),
    };
    let mut a = Announcement::new(text, priority, category);
    a.target = match &config.announcer {
        Announcer::Client(c) => Target::Client(c.clone()),
        Announcer::User(u) => Target::User(u.clone()),
        Announcer::Server => Target::ServerAudio,
        Announcer::All => Target::All,
    };
    if coalesce {
        // A newer preview from the same surface replaces one not yet spoken, and cuts off the
        // one being spoken: moving between controls should not queue up old names.
        a.interrupt = true;
        a = a.coalesce(format!("surface-{}", config.id));
    }
    if a.target == Target::ServerAudio {
        tracing::info!("[{}] {}", config.name, a.text);
    }
    server.engine.announce(a);
}
