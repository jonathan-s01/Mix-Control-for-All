// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Companion's buttons with their own labels and colours, over its Satellite API.
//!
//! Whole pages are followed. Each button that has text becomes a trigger named after that
//! text, with a read-only state beside it: the background colour, which is how Companion
//! shows that something is on, live or wrong.
//!
//! This uses subscriptions, which are tied to a page, row and column, rather than posing as a
//! button surface. A surface shows whichever page someone last turned to, so a press could
//! land on a different button from the one that was read out.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use sb_driver_api::{
    Capabilities, DeviceConfig, Driver, DriverError, DriverEvent, EventSink, Health, LogLevel, MeterRequest,
    RefreshScope, Result, Source,
};
use sb_model::{Danger, Group, GroupKind, ParamDef, ParamKind, ParamTree, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use crate::{BACKOFF, Button};

/// Companion's Satellite port. It cannot be changed in Companion.
pub const DEFAULT_PORT: u16 = 16622;
/// Most buttons followed at once.
pub const MAX_BUTTONS: usize = 1024;
/// Companion hangs up after 5 seconds of silence.
const PING_EVERY: Duration = Duration::from_secs(2);
/// No answer to several pings means the connection is dead.
const SILENCE: Duration = Duration::from_secs(6);
/// Longest wait for the greeting, for the first states, and for a press to be confirmed.
const PATIENCE: Duration = Duration::from_secs(3);
/// How long a button is held.
const HOLD: Duration = Duration::from_millis(50);
/// Changes are passed on this often, so that a quick press or a flashing button is not a
/// stream of announcements.
const FLUSH_EVERY: Duration = Duration::from_millis(300);
/// A label that changes this many times, each within `LIVE_GAP` of the last, is showing
/// something live, such as a clock. Its button is then named by its place instead.
const LIVE_CHANGES: u32 = 4;
const LIVE_GAP: Duration = Duration::from_secs(10);
/// A button that goes back and forth between two colours this many times in a row, each within
/// `FLASH_GAP` of the last, is flashing. It is announced once as flashing, not at every change.
const FLASH_TURNS: u32 = 3;
const FLASH_GAP: Duration = Duration::from_secs(3);
/// Longest line accepted. Pictures are never asked for, so lines are short.
const MAX_LINE: usize = 64 * 1024;

/// Driver options from the config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SatelliteOptions {
    /// Companion pages to follow, from 1.
    pub pages: Vec<u32>,
    /// Rows on each page, from the top.
    pub rows: u32,
    /// Columns on each page, from the left.
    pub columns: u32,
    /// Buttons with a name of their own. These are always shown, even with no text, which is
    /// how a button that only has a picture gets a name.
    pub buttons: Vec<Button>,
}

impl Default for SatelliteOptions {
    fn default() -> Self {
        Self {
            pages: vec![1],
            rows: 4,
            columns: 8,
            buttons: Vec::new(),
        }
    }
}

/// Page, row and column.
type Place = (u32, u32, u32);

/// One followed button.
#[derive(Debug, Clone)]
struct Key {
    place: Place,
    path: String,
    given: Option<(String, bool)>,
    label: String,
    colour: &'static str,
    pressed: bool,
    changes: u32,
    changed_at: Option<Instant>,
    /// The colour before this one, and how often the two have taken turns.
    last_colour: &'static str,
    turns: u32,
    turned_at: Option<Instant>,
}

impl Key {
    /// The spoken name, or None for a button with nothing on it.
    fn name(&self) -> Option<String> {
        match &self.given {
            Some((name, _)) => Some(name.clone()),
            None if self.changes >= LIVE_CHANGES => Some(format!("Button at {}", self.spoken_place())),
            None if self.label.is_empty() => None,
            None => Some(self.label.clone()),
        }
    }

    fn spoken_place(&self) -> String {
        format!("row {}, column {}", self.place.1, self.place.2)
    }

    /// What the button shows apart from its name, for example "red" or "10:31, black".
    fn state(&self) -> Option<String> {
        if self.colour.is_empty() {
            return None;
        }
        let mut s = String::new();
        if !self.label.is_empty() && self.name().as_ref() != Some(&self.label) {
            s = format!("{}, ", self.label);
        }
        if self.flashing() {
            // Always in the same order, and with black last: it is the "off" half of a flash.
            let (mut a, mut b) = (self.colour, self.last_colour);
            if (a == "black", a) > (b == "black", b) {
                std::mem::swap(&mut a, &mut b);
            }
            s.push_str(&format!("flashing {a} and {b}"));
        } else {
            s.push_str(self.colour);
        }
        if self.pressed {
            s.push_str(", pressed");
        }
        Some(s)
    }

    fn flashing(&self) -> bool {
        self.turns >= FLASH_TURNS
    }

    /// Notices that a button has stopped flashing. Returns whether it had been.
    fn settle(&mut self, now: Instant) -> bool {
        let stopped = self.flashing() && self.turned_at.is_none_or(|t| now - t >= FLASH_GAP);
        if stopped {
            self.turns = 0;
        }
        stopped
    }

    fn update(&mut self, label: String, colour: &'static str, pressed: bool, now: Instant) {
        // The first label is not a change.
        if !self.colour.is_empty() && label != self.label {
            let soon = self.changed_at.is_some_and(|t| now - t < LIVE_GAP);
            self.changes = if soon { self.changes + 1 } else { 1 };
            self.changed_at = Some(now);
        }
        if !self.colour.is_empty() && colour != self.colour {
            let back = colour == self.last_colour && self.turned_at.is_some_and(|t| now - t < FLASH_GAP);
            self.turns = if back { self.turns + 1 } else { 0 };
            self.last_colour = self.colour;
            self.turned_at = Some(now);
        }
        self.label = label;
        self.colour = colour;
        self.pressed = pressed;
    }
}

/// The buttons to follow. Errors name the entry at fault.
fn keys(o: &SatelliteOptions) -> std::result::Result<Vec<Key>, String> {
    let mut out: Vec<Key> = Vec::new();
    let mut add = |place, path: String, given| {
        out.push(Key {
            place,
            path,
            given,
            label: String::new(),
            colour: "",
            pressed: false,
            changes: 0,
            changed_at: None,
            last_colour: "",
            turns: 0,
            turned_at: None,
        });
        if out.len() > MAX_BUTTONS {
            return Err(format!("It can follow at most {MAX_BUTTONS} buttons. Use fewer pages."));
        }
        Ok(())
    };
    let mut named = HashSet::new();
    let mut paths = HashSet::new();
    for b in &o.buttons {
        let (Ok(row), Ok(column)) = (u32::try_from(b.row), u32::try_from(b.column)) else {
            return Err(format!(
                "{}: Companion cannot report on buttons in rows or columns below 0.",
                b.name
            ));
        };
        if b.page == 0 {
            return Err(format!("{}: Companion pages start at 1.", b.name));
        }
        let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if b.id.is_empty() || !b.id.chars().all(ok) {
            return Err(format!(
                "{}: the ID can only use lowercase letters, digits and hyphens.",
                b.name
            ));
        }
        if !paths.insert(b.id.clone()) {
            return Err(format!("Two buttons have the ID {}.", b.id));
        }
        if !named.insert((b.page, row, column)) {
            return Err(format!("{}: another button is already at that place.", b.name));
        }
        add(
            (b.page, row, column),
            format!("button/{}", b.id),
            Some((b.name.clone(), b.confirm)),
        )?;
    }
    let mut pages = HashSet::new();
    for &page in &o.pages {
        if page == 0 {
            return Err("Companion pages start at 1.".into());
        }
        if !pages.insert(page) {
            continue;
        }
        for row in 0..o.rows {
            for column in 0..o.columns {
                if !named.contains(&(page, row, column)) {
                    add((page, row, column), format!("page-{page}/{row}-{column}"), None)?;
                }
            }
        }
    }
    Ok(out)
}

/// Checks the options without connecting.
pub fn check(o: &SatelliteOptions) -> std::result::Result<(), String> {
    keys(o).map(|_| ())
}

fn tree_of(keys: &[Key]) -> ParamTree {
    let mut t = ParamTree::new();
    let mut seen: HashMap<(u32, String), u32> = HashMap::new();
    for k in keys.iter().filter(|k| k.given.is_none()) {
        if let Some(n) = k.name() {
            *seen.entry((k.place.0, n)).or_default() += 1;
        }
    }
    for k in keys {
        let Some(mut name) = k.name() else { continue };
        // Two buttons that say the same thing need their place as well.
        if k.given.is_none() && seen.get(&(k.place.0, name.clone())).is_some_and(|n| *n > 1) {
            name = format!("{name}, {}", k.spoken_place());
        }
        let group = k.path.split('/').next().unwrap_or_default();
        if t.group(group).is_none() {
            t.add_group(Group {
                path: group.into(),
                name: match k.given {
                    Some(_) => "Buttons".into(),
                    None => format!("Page {}", k.place.0),
                },
                kind: GroupKind::Device,
                parent: None,
                roles: BTreeMap::new(),
            });
        }
        let mut d = ParamDef::new(&k.path, ParamKind::Trigger, &name);
        if matches!(k.given, Some((_, true))) {
            d.dangerous = Danger::Confirm;
        }
        t.add_param(d);
        let mut d = ParamDef::new(state_path(&k.path), ParamKind::Text, format!("{name} state"));
        d.readonly = true;
        t.add_param(d);
    }
    t
}

fn state_path(path: &str) -> String {
    format!("{path}-state")
}

/// A line from Companion: the command, whether it is marked OK or ERROR, and its parameters.
#[derive(Debug, Default, PartialEq, Eq)]
struct Line {
    command: String,
    flags: Vec<String>,
    params: HashMap<String, String>,
}

impl Line {
    /// Words are split at spaces outside double quotes. A backslash takes the next character
    /// as it is.
    fn parse(line: &str) -> Self {
        let mut words = vec![String::new()];
        let mut quoted = false;
        let mut chars = line.trim_end_matches(['\r', '\n']).chars();
        while let Some(c) = chars.next() {
            let word = words.last_mut().expect("there is always one");
            match c {
                '\\' => word.extend(chars.next()),
                '"' => quoted = !quoted,
                ' ' if !quoted => words.push(String::new()),
                c => word.push(c),
            }
        }
        let mut out = Self::default();
        for (i, w) in words.into_iter().enumerate() {
            if i == 0 {
                out.command = w.to_uppercase();
            } else if let Some((k, v)) = w.split_once('=') {
                out.params.insert(k.to_uppercase(), v.to_string());
            } else if !w.is_empty() {
                out.flags.push(w);
            }
        }
        out
    }

    fn get(&self, key: &str) -> &str {
        self.params.get(key).map_or("", String::as_str)
    }

    fn is(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }

    fn truthy(&self, key: &str) -> bool {
        !matches!(self.get(key).to_lowercase().as_str(), "" | "0" | "false")
    }
}

/// A button's text on one line. Companion lets people write a line break as `\n`.
fn label(base64: &str) -> String {
    let bytes = data_encoding::BASE64.decode(base64.as_bytes()).unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes).replace("\\n", " ");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The everyday name of a colour written as #rrggbb.
fn colour_name(hex: &str) -> &'static str {
    let Some(n) = hex
        .strip_prefix('#')
        .filter(|h| h.len() == 6)
        .and_then(|h| u32::from_str_radix(h, 16).ok())
    else {
        return "unknown colour";
    };
    let [_, r, g, b] = n.to_be_bytes().map(f64::from);
    let max = r.max(g).max(b);
    let range = max - r.min(g).min(b);
    if max < 45.0 {
        return "black";
    }
    if range / max < 0.15 {
        return match max {
            m if m > 215.0 => "white",
            m if m > 110.0 => "grey",
            _ => "dark grey",
        };
    }
    let hue = 60.0
        * if max == r {
            ((g - b) / range).rem_euclid(6.0)
        } else if max == g {
            (b - r) / range + 2.0
        } else {
            (r - g) / range + 4.0
        };
    let dark = max < 140.0;
    match hue {
        h if !(15.0..345.0).contains(&h) => ["red", "dark red"][usize::from(dark)],
        h if h < 45.0 => ["orange", "brown"][usize::from(dark)],
        h if h < 70.0 => ["yellow", "dark yellow"][usize::from(dark)],
        h if h < 165.0 => ["green", "dark green"][usize::from(dark)],
        h if h < 200.0 => ["light blue", "dark turquoise"][usize::from(dark)],
        h if h < 255.0 => ["blue", "dark blue"][usize::from(dark)],
        h if h < 290.0 => ["purple", "dark purple"][usize::from(dark)],
        _ => ["pink", "dark pink"][usize::from(dark)],
    }
}

/// Reads lines, keeping a part line when a read is abandoned.
struct Lines {
    from: BufReader<OwnedReadHalf>,
    buf: Vec<u8>,
}

impl Lines {
    async fn next(&mut self) -> Result<Line> {
        loop {
            let room = (MAX_LINE - self.buf.len()) as u64;
            let n = (&mut self.from).take(room).read_until(b'\n', &mut self.buf).await?;
            if self.buf.ends_with(b"\n") {
                let line = Line::parse(&String::from_utf8_lossy(&self.buf));
                self.buf.clear();
                return Ok(line);
            }
            if n == 0 {
                return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
            }
        }
    }
}

/// Replies still to come for a press, and where to say how it went.
struct Pending {
    id: String,
    left: u32,
    done: oneshot::Sender<std::result::Result<(), String>>,
}

struct State {
    keys: Vec<Key>,
    tree: Arc<ParamTree>,
    values: HashMap<String, Value>,
    dirty: bool,
    out: Option<mpsc::UnboundedSender<String>>,
    pending: Option<Pending>,
}

struct Shared {
    address: SocketAddr,
    sink: EventSink,
    state: Mutex<State>,
    pressing: tokio::sync::Mutex<()>,
}

struct Session {
    lines: Lines,
    writer: OwnedWriteHalf,
    out: mpsc::UnboundedReceiver<String>,
}

impl Shared {
    fn emit(&self, e: DriverEvent) {
        let _ = self.sink.send(e);
    }

    /// Connects, checks that Companion allows this, and reads every button once.
    async fn open(&self) -> Result<Session> {
        let late = |_| DriverError::NoResponse(self.address);
        let stream = tokio::time::timeout(PATIENCE, TcpStream::connect(self.address))
            .await
            .map_err(late)?
            .map_err(|_| DriverError::NoResponse(self.address))?;
        let _ = stream.set_nodelay(true);
        let (reader, mut writer) = stream.into_split();
        let mut lines = Lines {
            from: BufReader::new(reader),
            buf: Vec::new(),
        };
        tokio::time::timeout(PATIENCE, greeting(&mut lines))
            .await
            .map_err(late)??;

        let (tx, out) = mpsc::unbounded_channel();
        let (ask, mut waiting) = {
            let s = &mut *self.state.lock().unwrap();
            s.out = Some(tx);
            s.pending = None;
            let ids: Vec<String> = s.keys.iter().map(|k| id_of(k.place)).collect();
            let ask: String = ids
                .iter()
                .map(|id| format!("ADD-SUB SUBID=\"{id}\" LOCATION=\"{id}\" COLORS=hex TEXT=1\n"))
                .collect();
            (ask, ids.into_iter().collect::<HashSet<_>>())
        };
        writer.write_all(ask.as_bytes()).await?;
        // A button that never reports is not worth failing for: the rest still work.
        let until = Instant::now() + PATIENCE;
        while !waiting.is_empty() {
            let Ok(line) = tokio::time::timeout_at(until, lines.next()).await else {
                break;
            };
            let line = line?;
            self.handle(&line);
            if line.command == "SUB-STATE" || line.is("ERROR") {
                waiting.remove(line.get("SUBID"));
            }
        }
        if !waiting.is_empty() {
            self.emit(DriverEvent::Log(
                LogLevel::Warn,
                format!("Companion did not report on {} of the buttons.", waiting.len()),
            ));
        }
        self.flush();
        Ok(Session { lines, writer, out })
    }

    /// Follows changes until the connection is lost.
    async fn follow(&self, mut s: Session) -> DriverError {
        let mut ping = tokio::time::interval(PING_EVERY);
        let mut flush = tokio::time::interval(FLUSH_EVERY);
        let mut heard = Instant::now();
        loop {
            let sent = tokio::select! {
                line = s.lines.next() => {
                    match line {
                        Ok(l) => self.handle(&l),
                        Err(e) => return e,
                    }
                    heard = Instant::now();
                    continue;
                }
                Some(line) = s.out.recv() => s.writer.write_all(line.as_bytes()).await,
                _ = ping.tick() => {
                    if heard.elapsed() > SILENCE {
                        return DriverError::NoResponse(self.address);
                    }
                    s.writer.write_all(b"PING switchboard\n").await
                }
                _ = flush.tick() => {
                    self.flush();
                    continue;
                }
            };
            if let Err(e) = sent {
                return e.into();
            }
        }
    }

    fn handle(&self, l: &Line) {
        let s = &mut *self.state.lock().unwrap();
        match l.command.as_str() {
            "SUB-STATE" => {
                if let Some(k) = s.keys.iter_mut().find(|k| id_of(k.place) == l.get("SUBID")) {
                    let colour = colour_name(l.get("COLOR"));
                    k.update(label(l.get("TEXT")), colour, l.truthy("PRESSED"), Instant::now());
                    s.dirty = true;
                }
            }
            "SUB-PRESS" => {
                let Some(mut p) = s.pending.take_if(|p| p.id == l.get("SUBID")) else {
                    return;
                };
                p.left = p.left.saturating_sub(1);
                if l.is("ERROR") {
                    let _ = p.done.send(Err(l.get("MESSAGE").to_string()));
                } else if p.left == 0 {
                    let _ = p.done.send(Ok(()));
                } else {
                    s.pending = Some(p);
                }
            }
            "ADD-SUB" if l.is("ERROR") => self.emit(DriverEvent::Log(
                LogLevel::Warn,
                format!(
                    "Companion refused to report on button {}: {}.",
                    l.get("SUBID"),
                    l.get("MESSAGE")
                ),
            )),
            _ => {}
        }
    }

    /// Passes on what changed since the last time: names first, then values.
    fn flush(&self) {
        let s = &mut *self.state.lock().unwrap();
        let now = Instant::now();
        for k in &mut s.keys {
            s.dirty |= k.settle(now);
        }
        if !std::mem::take(&mut s.dirty) {
            return;
        }
        let tree = tree_of(&s.keys);
        let mut changed = Vec::new();
        for k in &s.keys {
            let path = state_path(&k.path);
            let Some(state) = k.state().filter(|_| tree.param(&path).is_some()) else {
                s.values.remove(&path);
                continue;
            };
            let value = Value::Text(state);
            if s.values.get(&path) != Some(&value) {
                s.values.insert(path.clone(), value.clone());
                changed.push((path, value));
            }
        }
        if tree != *s.tree {
            s.tree = Arc::new(tree);
            self.emit(DriverEvent::TreeChanged);
        }
        for (path, value) in changed {
            self.emit(DriverEvent::ValueChanged {
                path,
                value,
                source: Source::Device,
            });
        }
    }

    /// Presses and lets go of a button once, and waits for Companion to confirm both.
    async fn press(&self, place: Place) -> Result<()> {
        let _one_at_a_time = self.pressing.lock().await;
        let id = id_of(place);
        let (done, answer) = oneshot::channel();
        let out = {
            let mut s = self.state.lock().unwrap();
            let out = s.out.clone().ok_or(DriverError::NotConnected)?;
            s.pending = Some(Pending {
                id: id.clone(),
                left: 2,
                done,
            });
            out
        };
        let send = |down: u8| {
            out.send(format!("SUB-PRESS SUBID=\"{id}\" PRESSED={down}\n"))
                .map_err(|_| DriverError::NotConnected)
        };
        send(1)?;
        tokio::time::sleep(HOLD).await;
        send(0)?;
        match tokio::time::timeout(PATIENCE, answer).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(why))) => Err(DriverError::BadValue(format!("Companion refused the press: {why}."))),
            _ => Err(DriverError::NoResponse(self.address)),
        }
    }
}

fn id_of((page, row, column): Place) -> String {
    format!("{page}/{row}/{column}")
}

/// Reads Companion's greeting and checks that it offers subscriptions.
async fn greeting(lines: &mut Lines) -> Result<()> {
    let too_old = || DriverError::BadValue("Reading button labels needs Companion 4.3 or later.".into());
    loop {
        let l = lines.next().await?;
        match l.command.as_str() {
            "BEGIN" => {
                let mut v = l.get("APIVERSION").split('.').map(|n| n.parse::<u32>().unwrap_or(0));
                // Subscriptions came with version 1.10 of the API. CAPS only comes from then on.
                if (v.next().unwrap_or(0), v.next().unwrap_or(0)) < (1, 10) {
                    return Err(too_old());
                }
            }
            "CAPS" if l.truthy("SUBSCRIPTIONS") => return Ok(()),
            "CAPS" => {
                return Err(DriverError::BadValue(
                    "Companion does not allow its buttons to be read yet. In Companion's settings, under \
                     Satellite, turn on Button Subscriptions API."
                        .into(),
                ));
            }
            _ => {}
        }
    }
}

async fn run(shared: Arc<Shared>, first: Session) {
    let mut session = Some(first);
    let mut failures = 0;
    loop {
        let error = match session.take() {
            Some(s) => shared.follow(s).await,
            None => {
                tokio::time::sleep(BACKOFF[failures.min(BACKOFF.len()) - 1]).await;
                match shared.open().await {
                    Ok(s) => {
                        shared.emit(DriverEvent::Health(Health::Connected));
                        failures = 0;
                        session = Some(s);
                        continue;
                    }
                    Err(e) => e,
                }
            }
        };
        {
            let mut s = shared.state.lock().unwrap();
            s.out = None;
            s.pending = None;
        }
        // The reason is logged again if it is one the user can do something about.
        if failures == 0 {
            shared.emit(DriverEvent::Health(Health::Lost));
        }
        if failures == 0 || (failures == 1 && matches!(error, DriverError::BadValue(_))) {
            shared.emit(DriverEvent::Log(LogLevel::Error, error.to_string()));
        }
        failures += 1;
    }
}

/// The driver that follows Companion's pages.
pub struct SatelliteDriver {
    opts: SatelliteOptions,
    shared: Option<Arc<Shared>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl SatelliteDriver {
    /// A driver with these options.
    pub fn new(opts: SatelliteOptions) -> Self {
        Self {
            opts,
            shared: None,
            task: None,
        }
    }

    fn shared(&self) -> Result<&Arc<Shared>> {
        self.shared.as_ref().ok_or(DriverError::NotConnected)
    }

    fn stop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
        self.shared = None;
    }
}

#[async_trait]
impl Driver for SatelliteDriver {
    fn kind(&self) -> &'static str {
        "companion_buttons"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    async fn connect(&mut self, cfg: &DeviceConfig, sink: EventSink) -> Result<()> {
        self.stop();
        let keys = keys(&self.opts).map_err(DriverError::BadValue)?;
        let shared = Arc::new(Shared {
            address: cfg.address,
            sink,
            state: Mutex::new(State {
                tree: Arc::new(tree_of(&keys)),
                keys,
                values: HashMap::new(),
                dirty: false,
                out: None,
                pending: None,
            }),
            pressing: tokio::sync::Mutex::default(),
        });
        let first = shared.open().await?;
        shared.emit(DriverEvent::Health(Health::Connected));
        self.task = Some(tokio::spawn(run(shared.clone(), first)));
        self.shared = Some(shared);
        Ok(())
    }

    async fn disconnect(&mut self) -> Result<()> {
        self.stop();
        Ok(())
    }

    fn tree(&self) -> Arc<ParamTree> {
        match &self.shared {
            Some(s) => s.state.lock().unwrap().tree.clone(),
            None => Arc::new(keys(&self.opts).map(|k| tree_of(&k)).unwrap_or_default()),
        }
    }

    fn value(&self, path: &str) -> Option<Value> {
        self.shared.as_ref()?.state.lock().unwrap().values.get(path).cloned()
    }

    async fn set(&self, path: &str, _value: Value) -> Result<()> {
        self.shared()?;
        let tree = self.tree();
        let def = tree.param(path).ok_or_else(|| DriverError::UnknownParam(path.into()))?;
        Err(match def.kind {
            ParamKind::Trigger => DriverError::BadValue(format!("{} is an action and has no value.", def.name)),
            _ => DriverError::ReadOnly(def.name.clone()),
        })
    }

    async fn trigger(&self, path: &str) -> Result<()> {
        let shared = self.shared()?.clone();
        let place = {
            let s = shared.state.lock().unwrap();
            let def = s
                .tree
                .param(path)
                .ok_or_else(|| DriverError::UnknownParam(path.into()))?;
            s.keys
                .iter()
                .find(|k| k.path == path)
                .map(|k| k.place)
                .ok_or_else(|| DriverError::BadValue(format!("{} is not an action.", def.name)))?
        };
        // On its own task, so that the button is let go even if the caller gives up.
        tokio::spawn(async move { shared.press(place).await })
            .await
            .map_err(|e| std::io::Error::other(e).into())
            .and_then(|r| r)
    }

    async fn refresh(&self, _scope: RefreshScope) -> Result<()> {
        // Companion sends every change by itself.
        self.shared().map(|_| ())
    }

    async fn meters(&self, _req: MeterRequest) -> Result<()> {
        Err(DriverError::Unsupported("meters"))
    }
}

impl Drop for SatelliteDriver {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
#[path = "satellite_tests.rs"]
mod tests;
