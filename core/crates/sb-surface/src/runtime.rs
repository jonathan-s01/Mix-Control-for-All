// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A running surface: layers, banks, modifiers, preview, feedback and echo suppression
//! (spec 10.3 and 10.5). Pure logic: the caller feeds MIDI and parameter changes in, and
//! carries out the effects that come back.

use std::collections::{HashMap, HashSet};

use sb_model::{
    Danger, FormatOptions, ParamDef, ParamKind, ParamTree, StepSize, Value, position_of, speak_value, step_value,
    value_at,
};

use crate::config::{Action, BankConfig, ControlKind, LayerConfig, LayerMode, SurfaceConfig};
use crate::profile::{ControlInfo, Feedback, Input, InputEvent, Out, Profile};

/// Second activation window for confirm-mode parameters (spec 12).
pub const CONFIRM_MS: u64 = 3000;

/// What the surface's device looks like now.
pub trait World {
    /// The parameter tree.
    fn tree(&self) -> &ParamTree;
    /// A parameter's current value, if known.
    fn value(&self, path: &str) -> Option<Value>;
    /// A shared dashboard variable, if it has been set. Used by conditional bindings.
    fn var(&self, _name: &str) -> Option<Value> {
        None
    }
    /// The parameter path (on this surface's device) that a dashboard component is bound to
    /// now, if the dashboard is known.
    fn component_target(&self, _id: &str) -> Option<String> {
        None
    }
}

/// Lets a binding's condition read variables, layers, the bank and parameters.
struct CondEnv<'a> {
    surface: &'a Surface,
    world: &'a dyn World,
}

impl sb_ui::Env for CondEnv<'_> {
    fn get(&self, name: &str) -> Option<sb_ui::Value> {
        use sb_ui::Value as V;
        if name == "bank.start" {
            return Some(V::Num(f64::from(self.surface.bank_start())));
        }
        if let Some(id) = name.strip_prefix("layer.") {
            return self
                .surface
                .layers
                .iter()
                .find(|l| l.id == id)
                .map(|l| V::Bool(self.surface.layer_active(l)));
        }
        let v = match name.split_once(':') {
            Some((dev, path)) if dev == self.surface.config.device => self.world.value(path),
            Some(_) => None,
            None => self.world.var(name),
        }?;
        Some(match v {
            Value::Number(n) => V::Num(n),
            Value::Bool(b) => V::Bool(b),
            Value::Enum(t) | Value::Text(t) => V::Text(t),
            Value::Trigger => return None,
        })
    }
}

/// Whether a condition holds. A missing, unparsable or failing condition counts as false.
fn holds(cond: Option<&str>, surface: &Surface, world: &dyn World) -> bool {
    let Some(src) = cond else { return true };
    sb_ui::Expr::parse(src)
        .and_then(|e| e.eval_bool(&CondEnv { surface, world }))
        .unwrap_or(false)
}

/// What a spoken line is about, for routing and priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SayKind {
    /// A preview on touch: nothing changed.
    Preview,
    /// A layer or bank change, or where-am-I.
    Layer,
    /// The result of an action, or a safety prompt.
    Action,
}

/// Something for the caller to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Set a parameter on the surface's device.
    Set {
        /// Parameter path.
        path: String,
        /// New value.
        value: Value,
    },
    /// Fire a trigger.
    Trigger {
        /// Parameter path.
        path: String,
    },
    /// Speak through the surface's announcer.
    Say {
        /// Text.
        text: String,
        /// Kind.
        kind: SayKind,
    },
    /// Update the surface: motor, light or display.
    Feedback(Feedback),
    /// Set a shared dashboard variable. The value is text: a number, true or false, or words.
    SetVar {
        /// Variable name.
        name: String,
        /// New value.
        value: String,
    },
}

/// A binding resolved for the current layers and bank.
#[derive(Debug, Clone, PartialEq)]
struct Resolved {
    action: Action,
    /// For parameter actions: false if the rendered path does not exist on the device.
    exists: bool,
}

/// One surface.
#[derive(Debug)]
pub struct Surface {
    config: SurfaceConfig,
    profile: Profile,
    controls: Vec<ControlInfo>,
    layers: Vec<LayerConfig>,
    strips: u32,
    /// Where each bank is: the surface's own under None, and one for each layer that has its own.
    banks: HashMap<Option<String>, u32>,
    latched: HashSet<String>,
    held: HashSet<String>,
    touched: HashSet<String>,
    preview_held: bool,
    /// The control last described while the preview modifier was held, so moving one control
    /// describes it once rather than on every step.
    described: Option<String>,
    sent: HashMap<String, Value>,
    shown: HashMap<String, Out>,
    confirm: Option<(String, u64)>,
    /// Layers whose `when` condition is false right now.
    off: HashSet<String>,
    /// The strip last selected or touched. One-fader Mackie surfaces such as the Platform Nano
    /// move their fader between 8 strips and report it this way.
    focus: Option<u32>,
    fmt: FormatOptions,
}

impl Surface {
    /// A surface from its config. Layers default to the profile's.
    pub fn new(mut config: SurfaceConfig) -> Self {
        let profile = Profile::new(config.profile.clone());
        let controls = profile.controls().to_vec();
        let layers = if config.layers.is_empty() {
            config.preview_modifier = config.preview_modifier.or_else(|| profile.default_preview_modifier());
            profile.default_layers()
        } else {
            config.layers.clone()
        };
        // The bank is as wide as the faders; without faders, as wide as the knobs.
        let widest = |kinds: &[ControlKind]| {
            controls
                .iter()
                .filter(|c| kinds.contains(&c.kind))
                .filter_map(|c| strip_number(&c.id))
                .max()
        };
        let strips = widest(&[ControlKind::Fader])
            .or_else(|| profile.columns())
            .or_else(|| widest(&[ControlKind::Knob, ControlKind::Encoder]))
            .unwrap_or(1);
        Self {
            config,
            profile,
            controls,
            layers,
            strips,
            banks: HashMap::new(),
            latched: HashSet::new(),
            held: HashSet::new(),
            touched: HashSet::new(),
            preview_held: false,
            described: None,
            sent: HashMap::new(),
            shown: HashMap::new(),
            confirm: None,
            off: HashSet::new(),
            focus: None,
            fmt: FormatOptions::default(),
        }
    }

    /// True if any binding has a condition, so the owner should call `refresh` when shared
    /// variables change.
    pub fn is_conditional(&self) -> bool {
        !self.config.feedback.is_empty()
            || self.layers.iter().any(|l| l.when.is_some())
            || self.layers.iter().any(|l| {
                l.bindings
                    .iter()
                    .any(|b| b.when.is_some() || matches!(b.action, Action::Component { .. }))
            })
    }

    /// The config.
    pub fn config(&self) -> &SurfaceConfig {
        &self.config
    }

    /// The layers in use, lowest first.
    pub fn layers(&self) -> &[LayerConfig] {
        &self.layers
    }

    /// The controls.
    pub fn controls(&self) -> &[ControlInfo] {
        &self.controls
    }

    /// The first channel the strips show, counting from 1.
    pub fn bank_start(&self) -> u32 {
        self.offset(self.top()) + 1
    }

    /// The highest active layer.
    fn top(&self) -> usize {
        self.layers.iter().rposition(|l| self.layer_active(l)).unwrap_or(0)
    }

    /// The bank a layer uses: its own, or that of the nearest active layer below it that has
    /// one, or the surface's.
    fn bank_of(&self, layer: usize) -> (Option<String>, &BankConfig) {
        self.layers
            .iter()
            .take(layer + 1)
            .rev()
            .filter(|l| self.layer_active(l))
            .find_map(|l| l.bank.as_ref().map(|b| (Some(l.id.clone()), b)))
            .unwrap_or((None, &self.config.bank))
    }

    /// How many channels a layer's strips are past the first.
    fn offset(&self, layer: usize) -> u32 {
        self.banks.get(&self.bank_of(layer).0).copied().unwrap_or(0)
    }

    /// True if the surface cannot preview on touch, so previews need the modifier.
    pub fn lacks_touch(&self) -> bool {
        !self.controls.iter().any(|c| c.touch)
    }

    /// The spoken place of the button that previews others, if there is one.
    pub fn preview_key(&self) -> Option<String> {
        self.config.preview_modifier.as_deref().map(|id| self.position(id))
    }

    /// The MIDI bytes for a piece of feedback.
    pub fn midi_for(&self, f: &Feedback) -> Vec<u8> {
        self.profile.encode(f).iter().flat_map(|m| m.encode()).collect()
    }

    /// Feeds bytes from the surface.
    pub fn feed(&mut self, bytes: &[u8], world: &dyn World, now_ms: u64) -> Vec<Effect> {
        let events = self.profile.decode(bytes);
        let mut out = Vec::new();
        for e in events {
            out.extend(self.handle(&e, world, now_ms));
        }
        out
    }

    /// Handles one input.
    pub fn handle(&mut self, e: &InputEvent, world: &dyn World, now_ms: u64) -> Vec<Effect> {
        let mut out = self.sync_conditions(world);
        out.extend(self.handle_inner(e, world, now_ms));
        out
    }

    /// Re-reads every layer's condition. Returns spoken notices for layers that just turned on
    /// or off. Layers with no condition are never touched.
    fn sync_conditions(&mut self, world: &dyn World) -> Vec<Effect> {
        let mut out = Vec::new();
        if self.layers.iter().all(|l| l.when.is_none()) {
            return out;
        }
        let layers = self.layers.clone();
        for l in layers.iter().filter(|l| l.when.is_some()) {
            let ok = holds(l.when.as_deref(), self, world);
            let was_off = self.off.contains(&l.id);
            if ok && was_off {
                self.off.remove(&l.id);
                say(&mut out, format!("{} layer available", l.name), SayKind::Layer);
            } else if !ok && !was_off {
                self.off.insert(l.id.clone());
                say(&mut out, format!("{} layer unavailable", l.name), SayKind::Layer);
            }
        }
        out
    }

    fn handle_inner(&mut self, e: &InputEvent, world: &dyn World, now_ms: u64) -> Vec<Effect> {
        let mut out = Vec::new();
        let id = e.control.as_str();
        // Layer keys.
        if let Some(layer) = self
            .layers
            .iter()
            .find(|l| l.mode != LayerMode::Base && l.key.as_deref() == Some(id))
            .cloned()
        {
            if self.preview_held && e.input == Input::Press {
                let state = if self.layer_active(&layer) { "on" } else { "off" };
                say(
                    &mut out,
                    format!("{}, {} layer, {state}", self.position(id), layer.name),
                    SayKind::Preview,
                );
                return out;
            }
            let changed = match (layer.mode, &e.input) {
                (LayerMode::Momentary, Input::Press) => self.held.insert(layer.id.clone()),
                (LayerMode::Momentary, Input::Unpress) => self.held.remove(&layer.id),
                (LayerMode::Latching, Input::Press) => {
                    if !self.latched.remove(&layer.id) {
                        self.latched.insert(layer.id.clone());
                    }
                    true
                }
                _ => false,
            };
            if changed {
                let text = if self.layer_active(&layer) {
                    self.where_am_i(world)
                } else {
                    format!("{} off. {}", layer.name, self.where_am_i(world))
                };
                say(&mut out, text, SayKind::Layer);
                out.extend(self.refresh(world));
            }
            return out;
        }
        // The preview modifier.
        if self.config.preview_modifier.as_deref() == Some(id) {
            match e.input {
                Input::Press => self.preview_held = true,
                Input::Unpress => self.preview_held = false,
                _ => {}
            }
            self.described = None;
            if self.profile.labels_buttons() {
                out.extend(self.feedback_for(id, world));
            }
            return out;
        }
        if matches!(e.input, Input::Touch | Input::Press)
            && (id.starts_with("select") || id.starts_with("fader"))
            && let Some(n) = strip_number(id)
        {
            self.focus = Some(n);
            if let Some(var) = &self.config.publish {
                out.push(Effect::SetVar {
                    name: var.clone(),
                    value: (self.offset(self.top()) + n).to_string(),
                });
            }
        }
        let resolved = self.resolve(id, world);
        // Describe mode: while the modifier is held, moving a fader or turning a knob says what
        // it is and changes nothing, so a surface with no touch sensing is still explorable.
        if self.preview_held && matches!(e.input, Input::Position(_) | Input::Turn(_)) {
            if self.described.as_deref() != Some(id) {
                self.described = Some(id.to_string());
                say(&mut out, self.preview(id, resolved.as_ref(), world), SayKind::Preview);
            }
            return out;
        }
        match &e.input {
            Input::Touch => {
                self.touched.insert(id.to_string());
                say(&mut out, self.preview(id, resolved.as_ref(), world), SayKind::Preview);
            }
            Input::Release => {
                self.touched.remove(id);
                // Snap the motor to where the value really is.
                self.shown.remove(id);
                out.extend(self.feedback_for(id, world));
            }
            Input::Press if self.preview_held => {
                say(&mut out, self.preview(id, resolved.as_ref(), world), SayKind::Preview);
            }
            Input::Unpress => {}
            input => {
                let Some(r) = resolved else {
                    // Silence would leave a blind user guessing whether the press arrived.
                    if *input == Input::Press {
                        say(&mut out, format!("{}, not used", self.position(id)), SayKind::Preview);
                    }
                    return out;
                };
                self.act(id, &r, input, world, now_ms, &mut out);
            }
        }
        out
    }

    fn act(&mut self, id: &str, r: &Resolved, input: &Input, world: &dyn World, now_ms: u64, out: &mut Vec<Effect>) {
        match (&r.action, input) {
            (Action::Bank { by }, Input::Press | Input::Turn(_)) => {
                let by = match input {
                    Input::Turn(t) => by.signum() * t,
                    _ => *by,
                };
                self.move_bank(by, world, out);
            }
            (Action::WhereAmI, Input::Press) => say(out, self.where_am_i(world), SayKind::Layer),
            (Action::SetVar { name, value }, Input::Press) => {
                let strip = strip_number(id).unwrap_or(1);
                out.push(Effect::SetVar {
                    name: name.clone(),
                    value: value.replace("${n}", &(self.offset(self.top()) + strip).to_string()),
                });
            }
            (Action::Speak { target }, Input::Press) => {
                let text = self
                    .describe(target, world)
                    .unwrap_or_else(|| "Nothing assigned".into());
                say(out, text, SayKind::Preview);
            }
            (Action::Param { target }, _) if r.exists => {
                let Some(def) = world.tree().param(target).cloned() else {
                    return;
                };
                let current = world.value(target);
                match input {
                    Input::Position(p) => {
                        if let Some(v) = value_at(&def, *p)
                            && current.as_ref() != Some(&v)
                        {
                            self.sent.insert(id.to_string(), v.clone());
                            out.push(Effect::Set {
                                path: target.clone(),
                                value: v,
                            });
                        }
                    }
                    Input::Turn(steps) => {
                        let Some(cur) = current else { return };
                        if let Some(v) = step_value(&def, &cur, *steps, StepSize::Fine)
                            && v != cur
                        {
                            let text = format!("{}, {}", label(&def, world.tree()), speak_value(&def, &v, self.fmt));
                            out.push(Effect::Set {
                                path: target.clone(),
                                value: v,
                            });
                            say(out, text, SayKind::Action);
                        }
                    }
                    Input::Press => {
                        if def.dangerous == Danger::Confirm && !self.confirmed(target, now_ms) {
                            say(
                                out,
                                format!("{}. Press again to confirm.", label(&def, world.tree())),
                                SayKind::Action,
                            );
                            return;
                        }
                        match def.kind {
                            ParamKind::Toggle => {
                                let on = current.and_then(|v| v.as_bool()).unwrap_or(false);
                                let v = Value::Bool(!on);
                                let text =
                                    format!("{}, {}", label(&def, world.tree()), speak_value(&def, &v, self.fmt));
                                out.push(Effect::Set {
                                    path: target.clone(),
                                    value: v,
                                });
                                say(out, text, SayKind::Action);
                            }
                            ParamKind::Trigger => out.push(Effect::Trigger { path: target.clone() }),
                            _ => {
                                if let Some(t) = self.describe(target, world) {
                                    say(out, t, SayKind::Preview);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            (Action::Param { .. }, Input::Press) => {
                say(out, format!("{}, nothing here", self.position(id)), SayKind::Preview)
            }
            _ => {}
        }
    }

    /// True if this is the second activation within the window; otherwise starts the window.
    fn confirmed(&mut self, path: &str, now_ms: u64) -> bool {
        if let Some((p, at)) = &self.confirm
            && p == path
            && now_ms.saturating_sub(*at) <= CONFIRM_MS
        {
            self.confirm = None;
            return true;
        }
        self.confirm = Some((path.to_string(), now_ms));
        false
    }

    /// A screen moved to this channel: bring it onto the strips if it is not already there.
    /// Does nothing when the channel is already shown, so a surface that published the channel
    /// itself is not moved again.
    pub fn follow_channel(&mut self, channel: u32, world: &dyn World) -> Vec<Effect> {
        let mut out = Vec::new();
        if channel == 0 || channel > self.config.bank.count {
            return out;
        }
        let first = self.banks.get(&None).copied().unwrap_or(0) + 1;
        if channel >= first && channel < first + self.strips {
            self.focus = Some(channel - self.banks.get(&None).copied().unwrap_or(0));
            return out;
        }
        let strips = self.strips.max(1);
        let start = ((channel - 1) / strips) * strips;
        let last = self.config.bank.count.saturating_sub(strips);
        self.banks.insert(None, start.min(last));
        self.focus = Some(channel - self.banks.get(&None).copied().unwrap_or(0));
        say(&mut out, self.bank_text(world), SayKind::Layer);
        out.extend(self.refresh(world));
        out
    }

    fn move_bank(&mut self, by: i32, world: &dyn World, out: &mut Vec<Effect>) {
        let top = self.top();
        let (key, bank) = self.bank_of(top);
        let now = self.offset(top);
        let last = bank.count.saturating_sub(self.strips);
        let next = (i64::from(now) + i64::from(by)).clamp(0, i64::from(last));
        let next = u32::try_from(next).unwrap_or(0);
        if next == now {
            let edge = if by < 0 { "first" } else { "last" };
            say(
                out,
                format!("Already at the {edge} {}. {}", bank.noun, self.bank_text(world)),
                SayKind::Layer,
            );
            return;
        }
        self.banks.insert(key, next);
        say(out, self.bank_text(world), SayKind::Layer);
        out.extend(self.refresh(world));
    }

    /// "Channels 9 to 16", or for one strip "Channel 9, Vocal 1".
    fn bank_text(&self, world: &dyn World) -> String {
        let (_, bank) = self.bank_of(self.top());
        let noun = &bank.noun;
        let first = self.bank_start();
        if self.strips == 1 {
            let name = self
                .controls
                .iter()
                .find(|c| matches!(c.kind, ControlKind::Fader) && strip_number(&c.id) == Some(1))
                .and_then(|c| self.resolve(&c.id, world))
                .and_then(|r| match r.action {
                    Action::Param { target } if r.exists => {
                        world.tree().param(&target).map(|d| strip_label(d, world.tree()))
                    }
                    _ => None,
                });
            let plain = format!("{} {first}", capital(noun));
            match name {
                // A default name like "Channel 2" would only repeat the number.
                Some(n) if !n.eq_ignore_ascii_case(&plain) => format!("{plain}, {n}"),
                _ => plain,
            }
        } else {
            let last = (first + self.strips - 1).min(bank.count);
            format!("{} {first} to {last}", capital(&plural(noun)))
        }
    }

    /// Speaks the active layers and bank (spec 10.5).
    pub fn where_am_i(&self, world: &dyn World) -> String {
        let names: Vec<&str> = self
            .layers
            .iter()
            .rev()
            .filter(|l| self.layer_active(l))
            .map(|l| l.name.as_str())
            .collect();
        let layers = match names.as_slice() {
            [] => String::new(),
            [one] => format!("{one}. "),
            [top, rest @ ..] => format!("{top}, over {}. ", rest.join(", ")),
        };
        let mut s = format!("{layers}{}", self.bank_text(world));
        // On a multi-strip bank, also name the strip last selected or touched.
        if self.strips > 1
            && let Some(f) = self.focus
            && let Some(r) = self.resolve(&format!("fader{f}"), world)
            && let Action::Param { target } = &r.action
            && r.exists
            && let Some(d) = world.tree().param(target)
        {
            s.push_str(&format!(". On {}", strip_label(d, world.tree())));
        }
        s
    }

    fn layer_active(&self, l: &LayerConfig) -> bool {
        if self.off.contains(&l.id) {
            return false;
        }
        match l.mode {
            LayerMode::Base => true,
            LayerMode::Momentary => self.held.contains(&l.id),
            LayerMode::Latching => self.latched.contains(&l.id),
        }
    }

    /// The binding for a control on the highest active layer that binds it.
    fn resolve(&self, control: &str, world: &dyn World) -> Option<Resolved> {
        for (i, l) in self
            .layers
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, l)| self.layer_active(l))
        {
            let Some(b) = l
                .bindings
                .iter()
                .find(|b| matches_control(&b.control, control) && holds(b.when.as_deref(), self, world))
            else {
                continue;
            };
            let strip = b.strip.or_else(|| strip_number(control)).unwrap_or(1);
            let n = self.offset(i) + strip;
            let count = self.bank_of(i).1.count;
            let render = |t: &str| t.replace("${nn}", &format!("{n:02}")).replace("${n}", &n.to_string());
            let (action, exists) = match &b.action {
                Action::Param { target } => {
                    let t = render(target);
                    let exists = n <= count || !target.contains("${");
                    let exists = exists && world.tree().param(&t).is_some();
                    (Action::Param { target: t }, exists)
                }
                Action::Component { id } => {
                    let t = world.component_target(&render(id));
                    let exists = t.as_deref().is_some_and(|t| world.tree().param(t).is_some());
                    (
                        Action::Param {
                            target: t.unwrap_or_default(),
                        },
                        exists,
                    )
                }
                Action::Speak { target } => (Action::Speak { target: render(target) }, true),
                other => (other.clone(), true),
            };
            return Some(Resolved { action, exists });
        }
        None
    }

    fn position(&self, id: &str) -> String {
        self.controls
            .iter()
            .find(|c| c.id == id)
            .map_or_else(|| id.to_string(), |c| c.position.clone())
    }

    /// "Fader 3, Vocal 1, minus 6 dB, muted" (spec 10.3).
    fn preview(&self, id: &str, r: Option<&Resolved>, world: &dyn World) -> String {
        let pos = self.position(id);
        let what = match r.map(|r| (&r.action, r.exists)) {
            Some((Action::Param { target } | Action::Speak { target }, true)) => self.describe(target, world),
            Some((Action::Bank { by }, _)) => Some(format!("moves {} by {by}", self.bank_of(self.top()).1.noun)),
            Some((Action::WhereAmI, _)) => Some("where am I".into()),
            _ => None,
        };
        match what {
            Some(w) => format!("{pos}, {w}"),
            None => format!("{pos}, nothing assigned"),
        }
    }

    /// What to print on a button, in lines: "Vocal 1", "muted".
    fn button_text(&self, r: Option<&Resolved>, world: &dyn World) -> String {
        match r.map(|r| (&r.action, r.exists)) {
            Some((Action::Param { target } | Action::Speak { target }, true)) => {
                let Some(def) = world.tree().param(target) else {
                    return String::new();
                };
                if def.kind == ParamKind::Trigger {
                    return def.name.clone();
                }
                let value = world
                    .value(target)
                    .map_or_else(|| "unknown".into(), |v| speak_value(def, &v, self.fmt));
                format!("{}\n{value}", strip_label(def, world.tree()))
            }
            Some((Action::Bank { by }, _)) => {
                let way = if *by < 0 { "Back" } else { "Next" };
                format!("{way}\n{}", by.unsigned_abs())
            }
            Some((Action::WhereAmI, _)) => "Where\nam I".into(),
            _ => String::new(),
        }
    }

    /// "Vocal 1, minus 6 dB, muted".
    fn describe(&self, path: &str, world: &dyn World) -> Option<String> {
        let tree = world.tree();
        let def = tree.param(path)?;
        let value = world
            .value(path)
            .map_or_else(|| "unknown".into(), |v| speak_value(def, &v, self.fmt));
        let mut s = format!("{}, {value}", label(def, tree));
        if is_fader(def)
            && let Some(m) = tree.param(&format!("{}/mute", def.group))
            && world.value(&m.path).and_then(|v| v.as_bool()) == Some(true)
        {
            s.push_str(", muted");
        }
        Some(s)
    }

    /// Feedback for every control, sent whether or not it changed. Use after connecting.
    pub fn refresh_all(&mut self, world: &dyn World) -> Vec<Effect> {
        self.shown.clear();
        self.refresh(world)
    }

    /// Feedback for every control that changed, for example after a bank or layer change.
    pub fn refresh(&mut self, world: &dyn World) -> Vec<Effect> {
        let mut out = self.sync_conditions(world);
        let ids: Vec<String> = self.controls.iter().map(|c| c.id.clone()).collect();
        out.extend(
            ids.iter()
                .flat_map(|id| self.feedback_for(id, world))
                .collect::<Vec<_>>(),
        );
        out
    }

    /// Feedback after a parameter changed on the device.
    pub fn param_changed(&mut self, path: &str, world: &dyn World) -> Vec<Effect> {
        let group = path.rsplit_once('/').map_or(path, |g| g.0);
        let ids: Vec<String> = self.controls.iter().map(|c| c.id.clone()).collect();
        let mut out = self.sync_conditions(world);
        for id in ids {
            let Some(Resolved {
                action: Action::Param { target } | Action::Speak { target },
                ..
            }) = self.resolve(&id, world)
            else {
                if self.config.feedback.iter().any(|r| matches_control(&r.control, &id)) {
                    out.extend(self.feedback_for(&id, world));
                }
                continue;
            };
            if target == path || target.rsplit_once('/').map(|g| g.0) == Some(group) {
                // Echo suppression (spec 10.5): the value this control just sent is not sent back.
                if target == path
                    && let Some(sent) = self.sent.get(&id)
                {
                    if world.value(path).as_ref() == Some(sent) {
                        continue;
                    }
                    self.sent.remove(&id);
                }
                out.extend(self.feedback_for(&id, world));
            }
        }
        out
    }

    /// Lets feedback rules override a control's light and text.
    fn apply_rules(&self, id: &str, outs: &mut Vec<Out>, world: &dyn World) {
        let env = CondEnv { surface: self, world };
        for rule in self
            .config
            .feedback
            .iter()
            .filter(|r| matches_control(&r.control, id) && holds(r.when.as_deref(), self, world))
        {
            if let Some(src) = &rule.led {
                let on = sb_ui::Expr::parse(src).and_then(|e| e.eval_bool(&env)).unwrap_or(false);
                outs.retain(|o| !matches!(o, Out::Led(_)));
                outs.push(Out::Led(on));
            }
            if let Some(t) = &rule.text {
                let text = sb_ui::interpolate(t, &env).unwrap_or_default();
                outs.retain(|o| !matches!(o, Out::Text(_)));
                outs.push(Out::Text(text));
            }
        }
    }

    fn feedback_for(&mut self, id: &str, world: &dyn World) -> Vec<Effect> {
        let Some(info) = self.controls.iter().find(|c| c.id == id).cloned() else {
            return vec![];
        };
        if !info.feedback {
            return vec![];
        }
        let mut outs = Vec::new();
        // Layer keys light while their layer is on.
        if let Some(l) = self
            .layers
            .iter()
            .find(|l| l.mode != LayerMode::Base && l.key.as_deref() == Some(id))
        {
            outs.push(Out::Led(self.layer_active(l)));
            if self.profile.labels_buttons() {
                outs.push(Out::Text(l.name.clone()));
            }
        } else if self.profile.labels_buttons() && self.config.preview_modifier.as_deref() == Some(id) {
            outs.push(Out::Led(self.preview_held));
            outs.push(Out::Text("Hear\nkey".into()));
        } else {
            let r = self.resolve(id, world);
            let target = match &r {
                Some(Resolved {
                    action: Action::Param { target },
                    exists: true,
                }) => world.tree().param(target).map(|d| (d.clone(), world.value(target))),
                _ => None,
            };
            match info.kind {
                ControlKind::Fader | ControlKind::Knob | ControlKind::Encoder => {
                    // While touched, the motor does not fight the finger.
                    if !self.touched.contains(id) {
                        let p = target
                            .as_ref()
                            .and_then(|(d, v)| v.as_ref().and_then(|v| position_of(d, v)))
                            .unwrap_or(0.0);
                        outs.push(Out::Position(p));
                    }
                    if info.kind == ControlKind::Encoder && self.profile.labels_buttons() {
                        outs.push(Out::Text(self.button_text(r.as_ref(), world)));
                    }
                    if info.kind == ControlKind::Fader {
                        let text = target
                            .as_ref()
                            .map(|(d, _)| strip_label(d, world.tree()))
                            .unwrap_or_default();
                        outs.push(Out::Text(text));
                    }
                }
                ControlKind::Button => {
                    let on = target.as_ref().is_some_and(|(d, v)| {
                        d.kind == ParamKind::Toggle && v.as_ref().and_then(Value::as_bool) == Some(true)
                    });
                    outs.push(Out::Led(on));
                    if self.profile.labels_buttons() {
                        outs.push(Out::Text(self.button_text(r.as_ref(), world)));
                    }
                }
                ControlKind::Jog => {}
            }
        }
        self.apply_rules(id, &mut outs, world);
        let mut effects = Vec::new();
        for o in outs {
            let key = match &o {
                Out::Text(_) => format!("{id}#text"),
                _ => id.to_string(),
            };
            if self.shown.get(&key) != Some(&o) {
                self.shown.insert(key, o.clone());
                effects.push(Effect::Feedback(Feedback {
                    control: id.to_string(),
                    out: o,
                }));
            }
        }
        effects
    }
}

fn say(out: &mut Vec<Effect>, text: String, kind: SayKind) {
    out.push(Effect::Say { text, kind });
}

/// The number at the end of a control ID: `fader3` is 3.
fn strip_number(id: &str) -> Option<u32> {
    let digits = id.len() - id.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 {
        return None;
    }
    id[id.len() - digits..].parse().ok()
}

fn matches_control(pattern: &str, id: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => id
            .strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())),
        None => pattern == id,
    }
}

fn is_fader(def: &ParamDef) -> bool {
    def.tags.iter().any(|t| t == "fader") || def.path.ends_with("/fader")
}

/// Faders are named by their strip ("Vocal 1"); everything else by its own name.
fn label(def: &ParamDef, tree: &ParamTree) -> String {
    if is_fader(def) {
        strip_label(def, tree)
    } else {
        def.name.clone()
    }
}

fn strip_label(def: &ParamDef, tree: &ParamTree) -> String {
    tree.group(&def.group)
        .map_or_else(|| def.name.clone(), |g| g.name.clone())
}

/// "channels", "buses", "matrices".
fn plural(noun: &str) -> String {
    if let Some(stem) = noun.strip_suffix("ix") {
        return format!("{stem}ices");
    }
    let es = ["s", "x", "ch", "sh"].iter().any(|e| noun.ends_with(e));
    format!("{noun}{}", if es { "es" } else { "s" })
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}
