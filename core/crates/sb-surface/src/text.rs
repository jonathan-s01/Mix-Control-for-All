// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Text mapping files: a plain-text way to write a surface's mapping that a person can read
//! aloud, edit in any text editor and share, with no JSON punctuation. It reads into the same
//! `SurfaceConfig` as the JSON form, and `to_text` writes one back, so the two always agree.
//!
//! ```text
//! # A comment.
//! surface nano
//! name Platform Nano
//! device x32-main
//! profile mackie strips=1
//! announcer all
//! preview shift
//! publish sel.channel
//! bank 32 channel
//!
//! layer base
//! name Channels
//!   fader* -> param ch/${nn}/mix/fader
//!   mute* -> param ch/${nn}/mix/on
//!   select* -> setvar sel.channel ${n}
//!
//! layer sends momentary key=f1
//! name Aux sends
//! bank 16 bus
//!   fader* -> param ch/${nn}/send/01 when {mode} == "show"
//! ```
//!
//! Lines before the first `layer` set up the surface; after a `layer` line, `name`, `bank` and
//! binding lines belong to that layer. Binding lines are `control -> action`, optionally
//! followed by `strip=N` and `when condition`. A condition is a dashboard expression: variables
//! go in braces, like `{mode}`, `{layer.sends}` or `{x32-main:ch/01/mix/on}`. Every mistake is reported with its line number
//! as a sentence that can be spoken.

use crate::config::{
    Action, Announcer, BankConfig, FeedbackRule, LayerConfig, LayerMode, ProfileConfig, SurfaceBinding, SurfaceConfig,
};

/// Reads a text mapping. Returns the config, or every problem found.
pub fn parse(text: &str) -> Result<SurfaceConfig, Vec<String>> {
    let mut errors = Vec::new();
    let mut cfg = SurfaceConfig {
        id: String::new(),
        name: String::new(),
        profile: ProfileConfig::default(),
        port: None,
        device: String::new(),
        announcer: Announcer::default(),
        bank: BankConfig::default(),
        layers: Vec::new(),
        preview_modifier: None,
        publish: None,
        follow: None,
        feedback: Vec::new(),
    };
    let mut seen_surface = false;
    for (i, raw) in text.lines().enumerate() {
        let n = i + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut err = |m: String| errors.push(format!("Line {n}: {m}"));
        if let Some(rest) = line.strip_prefix("feedback ") {
            match feedback(rest) {
                Ok(r) => cfg.feedback.push(r),
                Err(m) => err(m),
            }
            continue;
        }
        if line.contains("->") && !line.starts_with("layer ") {
            let Some(layer) = cfg.layers.last_mut() else {
                err("A binding needs a layer line above it, for example \"layer base\".".into());
                continue;
            };
            match binding(line) {
                Ok(b) => layer.bindings.push(b),
                Err(m) => err(m),
            }
            continue;
        }
        let (word, rest) = line
            .split_once(char::is_whitespace)
            .map_or((line, ""), |(a, b)| (a, b.trim()));
        let need = |what: &str| -> Result<(), String> {
            if rest.is_empty() {
                Err(format!("\"{word}\" needs {what} after it."))
            } else {
                Ok(())
            }
        };
        let r: Result<(), String> = (|| {
            match word {
                "surface" => {
                    need("an id, for example \"surface nano\"")?;
                    cfg.id = rest.to_string();
                    seen_surface = true;
                }
                "name" => {
                    need("a spoken name")?;
                    match cfg.layers.last_mut() {
                        Some(l) => l.name = rest.to_string(),
                        None => cfg.name = rest.to_string(),
                    }
                }
                "when" => {
                    need("a condition, for example \"when {mode} == \\\"show\\\"\"")?;
                    match cfg.layers.last_mut() {
                        Some(l) => l.when = Some(rest.to_string()),
                        None => return Err("A \"when\" line belongs under a layer line. For one binding, put when at the end of its line.".into()),
                    }
                }
                "device" => {
                    need("a device id")?;
                    cfg.device = rest.to_string();
                }
                "port" => {
                    need("part of the MIDI port name")?;
                    cfg.port = Some(rest.to_string());
                }
                "preview" => {
                    need("the control that holds preview, for example \"preview shift\"")?;
                    cfg.preview_modifier = Some(rest.to_string());
                }
                "publish" => {
                    need("a variable name")?;
                    cfg.publish = Some(rest.to_string());
                }
                "follow" => {
                    need("a variable name")?;
                    cfg.follow = Some(rest.to_string());
                }
                "profile" => cfg.profile = profile(rest)?,
                "announcer" => cfg.announcer = announcer(rest)?,
                "bank" => {
                    let b = bank(rest)?;
                    match cfg.layers.last_mut() {
                        Some(l) => l.bank = Some(b),
                        None => cfg.bank = b,
                    }
                }
                "layer" => {
                    need("an id, for example \"layer base\"")?;
                    let mut parts = rest.split_whitespace();
                    let id = parts.next().unwrap_or_default().to_string();
                    let mut layer = LayerConfig {
                        name: id.clone(),
                        id,
                        mode: LayerMode::Base,
                        key: None,
                        bank: None,
                        when: None,
                        bindings: Vec::new(),
                    };
                    for p in parts {
                        match p {
                            "base" => layer.mode = LayerMode::Base,
                            "momentary" => layer.mode = LayerMode::Momentary,
                            "latching" => layer.mode = LayerMode::Latching,
                            _ => match p.strip_prefix("key=") {
                                Some(k) if !k.is_empty() => layer.key = Some(k.to_string()),
                                _ => {
                                    return Err(format!(
                                        "\"{p}\" is not part of a layer line. Use base, momentary, latching, or key=control."
                                    ));
                                }
                            },
                        }
                    }
                    let missing = (layer.mode != LayerMode::Base && layer.key.is_none()).then(|| {
                        format!(
                            "Layer {} is {} but has no key. Add key= and the control that switches it.",
                            layer.id,
                            if layer.mode == LayerMode::Momentary {
                                "momentary"
                            } else {
                                "latching"
                            }
                        )
                    });
                    cfg.layers.push(layer);
                    if let Some(m) = missing {
                        return Err(m);
                    }
                }
                _ => {
                    return Err(format!(
                        "I do not know \"{word}\". Lines start with surface, name, device, port, profile, announcer, bank, preview, publish, follow, layer, when, or a binding written control -> action."
                    ));
                }
            }
            Ok(())
        })();
        if let Err(m) = r {
            err(m);
        }
    }
    if !seen_surface {
        errors.push("The file has no \"surface\" line. Start with \"surface\" and an id.".into());
    }
    if cfg.device.is_empty() && seen_surface {
        errors.push("The file has no \"device\" line. Say which device the surface controls.".into());
    }
    if cfg.name.is_empty() {
        cfg.name = cfg.id.clone();
    }
    for l in &cfg.layers {
        for b in &l.bindings {
            if let Some(w) = &b.when
                && let Err(e) = sb_ui::Expr::parse(w)
            {
                errors.push(format!(
                    "Layer {}, control {}: the condition \"{w}\" is not valid. {e}",
                    l.id, b.control
                ));
            }
        }
    }
    for l in &cfg.layers {
        if let Some(w) = &l.when
            && let Err(e) = sb_ui::Expr::parse(w)
        {
            errors.push(format!("Layer {}: the condition \"{w}\" is not valid. {e}", l.id));
        }
    }
    for r in &cfg.feedback {
        for (what, src) in [("condition", &r.when), ("light expression", &r.led)] {
            if let Some(src) = src
                && let Err(e) = sb_ui::Expr::parse(src)
            {
                errors.push(format!(
                    "Feedback for {}: the {what} \"{src}\" is not valid. {e}",
                    r.control
                ));
            }
        }
    }
    if errors.is_empty() { Ok(cfg) } else { Err(errors) }
}

fn kv(rest: &str, first_is_type: bool) -> (Option<&str>, Vec<(&str, &str)>) {
    let mut it = rest.split_whitespace();
    let ty = if first_is_type { it.next() } else { None };
    let pairs = it.filter_map(|p| p.split_once('=')).collect();
    (ty, pairs)
}

fn num(k: &str, v: &str) -> Result<u8, String> {
    v.parse()
        .map_err(|_| format!("{k} must be a whole number, not \"{v}\"."))
}

fn flag(k: &str, v: &str) -> Result<bool, String> {
    match v {
        "yes" | "true" | "on" => Ok(true),
        "no" | "false" | "off" => Ok(false),
        _ => Err(format!("{k} must be yes or no, not \"{v}\".")),
    }
}

fn profile(rest: &str) -> Result<ProfileConfig, String> {
    let (ty, pairs) = kv(rest, true);
    let known = |allowed: &[&str]| -> Result<(), String> {
        for (k, _) in &pairs {
            if !allowed.contains(k) {
                return Err(format!(
                    "\"{k}\" is not a setting of this profile. Use {}.",
                    allowed.join(", ")
                ));
            }
        }
        Ok(())
    };
    match ty {
        Some("mackie") => {
            known(&["strips", "touch", "master"])?;
            let mut p = ProfileConfig::default();
            if let ProfileConfig::MackieControl { strips, touch, master } = &mut p {
                for (k, v) in pairs {
                    match k {
                        "strips" => *strips = num(k, v)?,
                        "touch" => *touch = flag(k, v)?,
                        _ => *master = flag(k, v)?,
                    }
                }
            }
            Ok(p)
        }
        Some("streamdeck") => {
            known(&["columns", "rows", "knobs"])?;
            let (mut columns, mut rows, mut knobs) = (5, 3, 0);
            for (k, v) in pairs {
                match k {
                    "columns" => columns = num(k, v)?,
                    "rows" => rows = num(k, v)?,
                    _ => knobs = num(k, v)?,
                }
            }
            Ok(ProfileConfig::StreamDeck { columns, rows, knobs })
        }
        Some("generic") => Err("Generic MIDI profiles list every control, so write them in the JSON form.".into()),
        _ => Err("The profile is mackie or streamdeck, for example \"profile mackie strips=8\".".into()),
    }
}

fn announcer(rest: &str) -> Result<Announcer, String> {
    let mut it = rest.split_whitespace();
    match (it.next(), it.next()) {
        (Some("all"), None) => Ok(Announcer::All),
        (Some("server"), None) => Ok(Announcer::Server),
        (Some("client"), Some(id)) => Ok(Announcer::Client(id.into())),
        (Some("user"), Some(id)) => Ok(Announcer::User(id.into())),
        _ => Err("The announcer is all, server, client and an id, or user and an id.".into()),
    }
}

fn bank(rest: &str) -> Result<BankConfig, String> {
    let mut it = rest.split_whitespace();
    let count = it
        .next()
        .and_then(|c| c.parse().ok())
        .ok_or("\"bank\" needs a count and a word, for example \"bank 32 channel\".")?;
    let noun = it.next().unwrap_or("channel").to_string();
    Ok(BankConfig { count, noun })
}

fn feedback(rest: &str) -> Result<FeedbackRule, String> {
    let usage = "A feedback line is \"feedback control led condition\" or \"feedback control text words with {variables}\", then optionally \"when condition\".";
    let (rest, when) = match rest.split_once(" when ") {
        Some((a, w)) => (a.trim(), Some(w.trim().to_string())),
        None => (rest.trim(), None),
    };
    let mut it = rest.splitn(3, char::is_whitespace);
    let (Some(control), Some(kind), Some(body)) = (it.next(), it.next(), it.next()) else {
        return Err(usage.into());
    };
    let body = body.trim().to_string();
    match kind {
        "led" => Ok(FeedbackRule {
            control: control.into(),
            when,
            led: Some(body),
            text: None,
        }),
        "text" => Ok(FeedbackRule {
            control: control.into(),
            when,
            led: None,
            text: Some(body),
        }),
        _ => Err(usage.into()),
    }
}

fn binding(line: &str) -> Result<SurfaceBinding, String> {
    let (control, rest) = line.split_once("->").unwrap_or((line, ""));
    let control = control.trim();
    if control.is_empty() {
        return Err("A binding starts with the control it is for, then ->.".into());
    }
    let (rest, when) = match rest.split_once(" when ") {
        Some((a, w)) => (a.trim(), Some(w.trim().to_string())),
        None => (rest.trim(), None),
    };
    if when.as_deref() == Some("") {
        return Err("\"when\" needs a condition after it.".into());
    }
    // Pull out strip=N, which can sit anywhere after the action word.
    let mut strip = None;
    let mut words = Vec::new();
    for w in rest.split_whitespace() {
        match w.strip_prefix("strip=") {
            Some(n) => strip = Some(n.parse().map_err(|_| format!("strip must be a number, not \"{n}\"."))?),
            None => words.push(w),
        }
    }
    let arg = |what: &str| -> Result<String, String> {
        if words.len() < 2 {
            Err(format!("\"{}\" needs {what}.", words[0]))
        } else {
            Ok(words[1..].join(" "))
        }
    };
    let action = match words.first().copied() {
        None => {
            return Err(
                "After -> say what the control does: param, component, speak, bank, whereami or setvar.".into(),
            );
        }
        Some("param") => Action::Param {
            target: arg("a parameter path")?,
        },
        Some("component") => Action::Component {
            id: arg("a dashboard node id")?,
        },
        Some("speak") => Action::Speak {
            target: arg("a parameter path")?,
        },
        Some("bank") => Action::Bank {
            by: arg("a number of channels")?
                .parse()
                .map_err(|_| "\"bank\" needs a whole number, for example \"bank -8\".".to_string())?,
        },
        Some("whereami") => Action::WhereAmI,
        Some("setvar") => {
            if words.len() < 3 {
                return Err("\"setvar\" needs a variable name and a value, for example \"setvar mode show\".".into());
            }
            Action::SetVar {
                name: words[1].into(),
                value: words[2..].join(" "),
            }
        }
        Some(other) => {
            return Err(format!(
                "\"{other}\" is not an action. Use param, component, speak, bank, whereami or setvar."
            ));
        }
    };
    Ok(SurfaceBinding {
        control: control.into(),
        strip,
        when,
        action,
    })
}

/// Writes a config as a text mapping that `parse` reads back to the same config. Generic MIDI
/// profiles cannot be written as text, and give an error.
pub fn to_text(c: &SurfaceConfig) -> Result<String, String> {
    use std::fmt::Write;
    let mut s = String::new();
    let _ = writeln!(s, "surface {}\nname {}\ndevice {}", c.id, c.name, c.device);
    match &c.profile {
        ProfileConfig::MackieControl { strips, touch, master } => {
            let yn = |b: &bool| if *b { "yes" } else { "no" };
            let _ = writeln!(
                s,
                "profile mackie strips={strips} touch={} master={}",
                yn(touch),
                yn(master)
            );
        }
        ProfileConfig::StreamDeck { columns, rows, knobs } => {
            let _ = writeln!(s, "profile streamdeck columns={columns} rows={rows} knobs={knobs}");
        }
        ProfileConfig::Generic { .. } => return Err("Generic MIDI profiles cannot be written as text.".into()),
        ProfileConfig::Hardware { .. } => {
            return Err("Hardware profiles come from the device and cannot be written as text.".into());
        }
    }
    if let Some(p) = &c.port {
        let _ = writeln!(s, "port {p}");
    }
    let _ = match &c.announcer {
        Announcer::All => writeln!(s, "announcer all"),
        Announcer::Server => writeln!(s, "announcer server"),
        Announcer::Client(i) => writeln!(s, "announcer client {i}"),
        Announcer::User(i) => writeln!(s, "announcer user {i}"),
    };
    let _ = writeln!(s, "bank {} {}", c.bank.count, c.bank.noun);
    for (k, v) in [
        ("preview", &c.preview_modifier),
        ("publish", &c.publish),
        ("follow", &c.follow),
    ] {
        if let Some(v) = v {
            let _ = writeln!(s, "{k} {v}");
        }
    }
    for r in &c.feedback {
        let when = r.when.as_ref().map(|w| format!(" when {w}")).unwrap_or_default();
        if let Some(l) = &r.led {
            let _ = writeln!(s, "feedback {} led {l}{when}", r.control);
        }
        if let Some(t) = &r.text {
            let _ = writeln!(s, "feedback {} text {t}{when}", r.control);
        }
    }
    for l in &c.layers {
        let mode = match l.mode {
            LayerMode::Base => "base",
            LayerMode::Momentary => "momentary",
            LayerMode::Latching => "latching",
        };
        let key = l.key.as_ref().map(|k| format!(" key={k}")).unwrap_or_default();
        let _ = writeln!(s, "\nlayer {} {mode}{key}\nname {}", l.id, l.name);
        if let Some(w) = &l.when {
            let _ = writeln!(s, "when {w}");
        }
        if let Some(b) = &l.bank {
            let _ = writeln!(s, "bank {} {}", b.count, b.noun);
        }
        for b in &l.bindings {
            let act = match &b.action {
                Action::Param { target } => format!("param {target}"),
                Action::Component { id } => format!("component {id}"),
                Action::Speak { target } => format!("speak {target}"),
                Action::Bank { by } => format!("bank {by}"),
                Action::WhereAmI => "whereami".into(),
                Action::SetVar { name, value } => format!("setvar {name} {value}"),
            };
            let strip = b.strip.map(|n| format!(" strip={n}")).unwrap_or_default();
            let when = b.when.as_ref().map(|w| format!(" when {w}")).unwrap_or_default();
            let _ = writeln!(s, "  {} -> {act}{strip}{when}", b.control);
        }
    }
    Ok(s)
}
