// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Auto-panels (spec 9.4), built once in the core from a device's tree so every platform
//! shows the same pages in the same reading order.

use sb_model::{Danger, FormatOptions, GroupKind, ParamDef, ParamKind, ParamTree, Role, Value, speak_value};

/// What a strip's switch means, so the compact value says the right thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SwitchKind {
    /// A mute: "muted" needs attention.
    Mute,
    /// A send on switch: "send off" needs attention.
    SendOn,
}

/// One strip on a page.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Strip {
    /// Group path, for example ch/01, or ch/01/send/03 on a sends page.
    pub id: String,
    /// Name, for example "Vocal 1".
    pub name: String,
    /// Position, for example "channel 1".
    pub number_label: String,
    /// Level parameter path.
    pub fader: Option<String>,
    /// Switch parameter path (mute, or send on).
    pub toggle: Option<String>,
    /// What the switch means.
    pub switch_kind: SwitchKind,
    /// Solo parameter path.
    pub solo: Option<String>,
    /// Pan parameter path.
    pub pan: Option<String>,
    /// Name parameter path.
    pub name_param: Option<String>,
    /// For channel strips: the sends group, opened with "open sends".
    pub sends: Option<String>,
    /// Meter ID (the strip group path, for example ch/01) if the strip has a meter.
    pub meter: Option<String>,
}

/// The meter for a group path, if that kind of strip has one. VERIFY per driver: this
/// matches the X32 meter bank (spec 7.4).
pub fn meter_for(group: &str) -> Option<String> {
    let mut parts = group.split('/');
    let (cat, n) = (parts.next()?, parts.next()?);
    matches!(cat, "ch" | "auxin" | "fxrtn" | "bus" | "mtx" | "main").then(|| format!("{cat}/{n}"))
}

/// One page of strips.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Page {
    /// Stable ID, for example inputs or sends-bus-03.
    pub id: String,
    /// Heading, for example "Inputs" or "Sends to Drum wedge".
    pub title: String,
    /// Strips in reading order.
    pub strips: Vec<Strip>,
}

/// The live state of a strip, ready to show and speak.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct StripState {
    /// Accessibility label: name and number, for example "Vocal 1, channel 1".
    pub label: String,
    /// Accessibility value: level, then muted or send off, then soloed, for example
    /// "minus 6 dB, muted".
    pub value: String,
    /// Level in dB; None if unknown; negative infinity is off.
    pub level_db: Option<f64>,
    /// Fader position from 0 to 1 for drawing, if known.
    pub level_position: Option<f64>,
    /// True if muted, or the send is off.
    pub attention: bool,
    /// True if soloed.
    pub soloed: bool,
    /// Pan spoken, for example "left 30".
    pub pan: Option<String>,
}

fn singular(category: &str) -> &str {
    match category {
        "ch" => "channel",
        "auxin" => "aux in",
        "fxrtn" => "FX return",
        "bus" => "bus",
        "mtx" => "matrix",
        "dca" => "DCA",
        "mutegroup" => "mute group",
        _ => category,
    }
}

/// "channel 1" for ch/01, "main stereo" for main/st.
pub fn number_label(group: &str) -> String {
    match group {
        "main/st" => "main stereo".into(),
        "main/m" => "main mono".into(),
        g => match g.split_once('/') {
            Some((cat, n)) => match n.parse::<u32>() {
                Ok(n) => format!("{} {n}", singular(cat)),
                Err(_) => g.to_string(),
            },
            None => g.to_string(),
        },
    }
}

pub(crate) fn strip_for(tree: &ParamTree, group: &str) -> Option<Strip> {
    let g = tree.group(group)?;
    let role = |r: Role| g.roles.get(&r).cloned();
    Some(Strip {
        id: group.to_string(),
        name: g.name.clone(),
        number_label: number_label(group),
        fader: role(Role::Fader),
        toggle: role(Role::Mute),
        switch_kind: SwitchKind::Mute,
        solo: role(Role::Solo),
        pan: role(Role::Pan),
        name_param: role(Role::Name),
        sends: role(Role::Sends),
        meter: meter_for(group),
    })
}

fn strips_in(tree: &ParamTree, category: &str) -> Vec<Strip> {
    tree.children(Some(category))
        .filter_map(|g| strip_for(tree, &g.path))
        .collect()
}

/// Builds the auto-panel pages for a device (spec 9.4).
pub fn pages(tree: &ParamTree) -> Vec<Page> {
    let mut out = Vec::new();
    let mut page = |id: &str, title: &str, strips: Vec<Strip>| {
        if !strips.is_empty() {
            out.push(Page {
                id: id.into(),
                title: title.into(),
                strips,
            });
        }
    };
    page("inputs", "Inputs", strips_in(tree, "ch"));
    let mut aux = strips_in(tree, "auxin");
    aux.extend(strips_in(tree, "fxrtn"));
    page("aux-fx", "Aux and FX", aux);
    page("buses", "Buses", strips_in(tree, "bus"));
    page("matrix", "Matrix", strips_in(tree, "mtx"));
    page("main", "Main", strips_in(tree, "main"));
    page("dca", "DCAs", strips_in(tree, "dca"));
    // Mute groups: a switch only.
    let groups: Vec<Strip> = tree
        .children(Some("mutegroup"))
        .map(|g| Strip {
            id: g.path.clone(),
            name: g.name.clone(),
            number_label: number_label(&g.path),
            fader: None,
            toggle: tree
                .params_under(&g.path)
                .find(|p| p.kind == ParamKind::Toggle)
                .map(|p| p.path.clone()),
            switch_kind: SwitchKind::Mute,
            solo: None,
            pan: None,
            name_param: None,
            sends: None,
            meter: None,
        })
        .collect();
    page("mute-groups", "Mute groups", groups);
    // Sends on fader: one page per bus, every input's send to it.
    for bus in tree.children(Some("bus")) {
        let n = bus.path.rsplit('/').next().unwrap_or("");
        let mut strips = Vec::new();
        for src in ["ch", "auxin", "fxrtn"] {
            for g in tree.children(Some(src)) {
                let send = format!("{}/send/{n}", g.path);
                let level = format!("{send}/level");
                if tree.param(&level).is_none() {
                    continue;
                }
                strips.push(Strip {
                    id: send.clone(),
                    name: g.name.clone(),
                    number_label: number_label(&g.path),
                    fader: Some(level),
                    toggle: Some(format!("{send}/on")).filter(|p| tree.param(p).is_some()),
                    switch_kind: SwitchKind::SendOn,
                    solo: None,
                    pan: None,
                    name_param: None,
                    sends: None,
                    meter: meter_for(&g.path),
                });
            }
        }
        page(
            &format!("sends-{}", bus.path.replace('/', "-")),
            &format!("Sends to {}", bus.name),
            strips,
        );
    }
    out
}

/// How to show a control that is not part of a strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ControlStyle {
    /// A level or number, moved in steps.
    Slider,
    /// On or off.
    Toggle,
    /// An action.
    Button,
    /// One of a list of options.
    Choice,
    /// Text that can be changed.
    Text,
    /// Something to read only.
    Reading,
}

/// One control of a device that is not a mixer, such as a light or a Companion button.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DeviceControl {
    /// Parameter path.
    pub path: String,
    /// Spoken name.
    pub name: String,
    /// How to show it.
    pub style: ControlStyle,
    /// Names of the options, for a choice.
    pub options: Vec<String>,
    /// It asks before it acts.
    pub confirm: bool,
}

/// Controls under one heading.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ControlSection {
    /// Stable ID: the group path.
    pub id: String,
    /// Heading.
    pub title: String,
    /// Controls in reading order.
    pub controls: Vec<DeviceControl>,
}

/// A page for one top-level group of a device that is not a mixer, such as "Lights".
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ControlPage {
    /// Stable ID, for example group-light.
    pub id: String,
    /// Title.
    pub title: String,
    /// Sections in reading order.
    pub sections: Vec<ControlSection>,
}

fn control_for(p: &ParamDef) -> DeviceControl {
    DeviceControl {
        path: p.path.clone(),
        name: p.name.clone(),
        style: match p.kind {
            ParamKind::Trigger => ControlStyle::Button,
            _ if p.readonly => ControlStyle::Reading,
            ParamKind::Level | ParamKind::Number => ControlStyle::Slider,
            ParamKind::Toggle => ControlStyle::Toggle,
            ParamKind::Enum | ParamKind::Color => ControlStyle::Choice,
            ParamKind::Text => ControlStyle::Text,
            ParamKind::Meter => ControlStyle::Reading,
        },
        options: p.options.iter().map(|o| o.label.clone()).collect(),
        confirm: p.dangerous != Danger::None,
    }
}

/// Pages for whatever the strip pages and the scene list do not cover: one for each top-level
/// group. Controls that are alone in their group come first, under the page's own title, so
/// that a list of plugs is not a list of headings. Groups with several controls follow, each
/// under its own heading.
pub fn control_pages(tree: &ParamTree) -> Vec<ControlPage> {
    const STRIPS: [&str; 8] = ["ch", "auxin", "fxrtn", "bus", "mtx", "main", "dca", "mutegroup"];
    let mut out = Vec::new();
    for top in tree.children(None) {
        if STRIPS.contains(&top.path.as_str()) || top.kind == GroupKind::SceneList {
            continue;
        }
        let mut first = ControlSection {
            id: top.path.clone(),
            title: top.name.clone(),
            controls: Vec::new(),
        };
        let mut rest = Vec::new();
        for g in std::iter::once(top).chain(tree.groups_under(&top.path).filter(|g| g.path != top.path)) {
            let controls: Vec<DeviceControl> = tree
                .params()
                .iter()
                .filter(|p| p.group == g.path)
                .map(control_for)
                .collect();
            if g.path == top.path || controls.len() == 1 {
                first.controls.extend(controls);
            } else if !controls.is_empty() {
                rest.push(ControlSection {
                    id: g.path.clone(),
                    title: g.name.clone(),
                    controls,
                });
            }
        }
        if !first.controls.is_empty() {
            rest.insert(0, first);
        }
        if !rest.is_empty() {
            out.push(ControlPage {
                id: format!("group-{}", top.path),
                title: top.name.clone(),
                sections: rest,
            });
        }
    }
    out
}

/// One channel's sends to every bus, for "open sends".
pub fn channel_sends(tree: &ParamTree, channel: &str) -> Option<Page> {
    let g = tree.group(channel)?;
    let strips: Vec<Strip> = tree
        .children(Some(&format!("{channel}/send")))
        .filter_map(|s| {
            let bus = s.path.rsplit('/').next()?;
            let bus_name = tree
                .group(&format!("bus/{bus}"))
                .map(|b| b.name.clone())
                .unwrap_or_else(|| format!("Bus {bus}"));
            Some(Strip {
                id: s.path.clone(),
                name: bus_name,
                number_label: number_label(&format!("bus/{bus}")),
                fader: Some(format!("{}/level", s.path)).filter(|p| tree.param(p).is_some()),
                toggle: Some(format!("{}/on", s.path)).filter(|p| tree.param(p).is_some()),
                switch_kind: SwitchKind::SendOn,
                solo: None,
                pan: None,
                name_param: None,
                sends: None,
                meter: meter_for(channel),
            })
        })
        .collect();
    Some(Page {
        id: format!("sends-of-{}", channel.replace('/', "-")),
        title: format!("{} sends", g.name),
        strips,
    })
}

/// What kind of control a channel strip parameter needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StripControlKind {
    /// A number stepped up and down: gain, threshold, frequency.
    Number,
    /// An on or off switch.
    Switch,
    /// One of a list of options, stepped through.
    Choice,
}

/// One channel strip control.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct StripControl {
    /// Parameter path.
    pub path: String,
    /// Short label inside its section, for example "Threshold".
    pub label: String,
    /// Kind.
    pub kind: StripControlKind,
    /// Spoken when the switch is on, for example "inverted". Empty for other kinds.
    pub on_text: String,
}

/// A section of a channel strip: preamp, gate, compressor, EQ and each EQ band.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct StripSection {
    /// ID.
    pub id: String,
    /// Heading, for example "Compressor".
    pub title: String,
    /// Controls in reading order.
    pub controls: Vec<StripControl>,
}

/// One EQ band for the EQ screen.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EqBandView {
    /// Band number from 1.
    pub index: u32,
    /// Spoken summary, for example "Band 1, parametric, 1 kilohertz, plus 3 dB, Q 1.4".
    pub summary: String,
    /// Type parameter path, empty if bands have a fixed type.
    pub type_path: String,
    /// Frequency parameter path.
    pub freq_path: String,
    /// Gain parameter path.
    pub gain_path: String,
    /// Width parameter path, empty if none.
    pub q_path: String,
    /// Frequency position 0 to 1 on the log axis, for drawing.
    pub x: f64,
    /// Gain in dB, for drawing.
    pub gain_db: f64,
}

/// The whole EQ of one strip: the same screen for every mixer.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EqView {
    /// On or off switch path, empty if none.
    pub on_path: String,
    /// True if the EQ is on.
    pub on: bool,
    /// One spoken description of the whole EQ.
    pub summary: String,
    /// Bands.
    pub bands: Vec<EqBandView>,
    /// Combined response in dB from 20 Hz to 20 kHz, log spaced, for drawing.
    pub curve: Vec<f64>,
}

/// A compressor or gate of one strip, for drawing its transfer curve.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DynamicsView {
    /// "compressor" or "gate".
    pub kind: String,
    /// Heading, for example "Compressor".
    pub title: String,
    /// On or off switch path, empty if none.
    pub on_path: String,
    /// True if it is on.
    pub on: bool,
    /// One spoken description, for example "Compressor on, threshold minus 20 dB, ratio 4 to 1".
    pub summary: String,
    /// Threshold in dB, for the marker.
    pub threshold_db: f64,
    /// Input levels in dB, evenly spaced from -60 to 0, for drawing.
    pub curve_in: Vec<f64>,
    /// Output level in dB for each input level.
    pub curve_out: Vec<f64>,
    /// Gain reduction meter path, empty when the device has none.
    pub gr_path: String,
    /// Its settings in reading order, the same rows as the channel strip screen.
    pub controls: Vec<StripControl>,
}

/// Number of points in an EQ curve.
pub const EQ_CURVE_POINTS: usize = 96;

/// Lowest input shown on a transfer curve, in dB.
pub const DYN_FLOOR_DB: f64 = -60.0;

fn kind_from(k: sb_panel::StripControlKind) -> StripControlKind {
    match k {
        sb_panel::StripControlKind::Number => StripControlKind::Number,
        sb_panel::StripControlKind::Switch => StripControlKind::Switch,
        sb_panel::StripControlKind::Choice => StripControlKind::Choice,
    }
}

fn controls_from(v: Vec<sb_panel::StripControl>) -> Vec<StripControl> {
    v.into_iter()
        .map(|c| StripControl {
            path: c.path,
            label: c.label,
            kind: kind_from(c.kind),
            on_text: c.on_text,
        })
        .collect()
}

/// The channel strip settings of one strip (preamp, high-pass, gate, compressor, EQ), as
/// sections in reading order. Empty when the device has none for this strip.
pub fn channel_strip(tree: &ParamTree, strip: &str) -> Vec<StripSection> {
    sb_panel::channel_strip(tree, strip)
        .into_iter()
        .map(|s| StripSection {
            id: s.id,
            title: s.title,
            controls: controls_from(s.controls),
        })
        .collect()
}

/// Builds the EQ view from the neutral parameter names. None if the strip has no EQ.
pub fn eq_view(
    tree: &ParamTree,
    strip: &str,
    value: &dyn Fn(&str) -> Option<Value>,
    fmt: FormatOptions,
) -> Option<EqView> {
    let v = sb_panel::eq_view(tree, strip, value, fmt)?;
    Some(EqView {
        on_path: v.on_path,
        on: v.on,
        summary: v.summary,
        bands: v
            .bands
            .into_iter()
            .map(|b| EqBandView {
                index: b.index,
                summary: b.summary,
                type_path: b.type_path,
                freq_path: b.freq_path,
                gain_path: b.gain_path,
                q_path: b.q_path,
                x: b.x,
                gain_db: b.gain_db,
            })
            .collect(),
        curve: v.curve,
    })
}

/// Builds the compressor (`section` "dyn") or gate ("gate") view of a strip. None if the strip
/// has no such section.
pub fn dynamics_view(
    tree: &ParamTree,
    strip: &str,
    section: &str,
    value: &dyn Fn(&str) -> Option<Value>,
    fmt: FormatOptions,
) -> Option<DynamicsView> {
    let v = sb_panel::dynamics_view(tree, strip, section, value, fmt)?;
    Some(DynamicsView {
        kind: v.kind,
        title: v.title,
        on_path: v.on_path,
        on: v.on,
        summary: v.summary,
        threshold_db: v.threshold_db,
        curve_in: v.curve_in,
        curve_out: v.curve_out,
        gr_path: v.gr_path,
        controls: controls_from(v.controls),
    })
}

/// Computes the strip's label and value from current values.
pub fn strip_state(
    tree: &ParamTree,
    strip: &Strip,
    value: &dyn Fn(&str) -> Option<Value>,
    fmt: FormatOptions,
) -> StripState {
    let label = if strip.name.eq_ignore_ascii_case(&strip.number_label) {
        strip.name.clone()
    } else {
        format!("{}, {}", strip.name, strip.number_label)
    };
    let mut parts = Vec::new();
    let mut level_db = None;
    if let Some(f) = &strip.fader
        && let (Some(def), Some(v)) = (tree.param(f), value(f))
    {
        parts.push(speak_value(def, &v, fmt));
        level_db = v.as_number();
    }
    let switch_on = strip.toggle.as_deref().and_then(value).and_then(|v| v.as_bool());
    let attention = match (strip.switch_kind, switch_on) {
        (SwitchKind::Mute, Some(true)) => {
            parts.push("muted".into());
            true
        }
        (SwitchKind::SendOn, Some(false)) => {
            parts.push("send off".into());
            true
        }
        (SwitchKind::Mute, Some(false)) if strip.fader.is_none() => {
            parts.push("unmuted".into());
            false
        }
        _ => false,
    };
    let soloed = strip
        .solo
        .as_deref()
        .and_then(value)
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if soloed {
        parts.push("soloed".into());
    }
    let pan = strip
        .pan
        .as_deref()
        .and_then(|p| Some(speak_value(tree.param(p)?, &value(p)?, fmt)));
    if parts.is_empty() {
        parts.push("value not known yet".into());
    }
    StripState {
        label,
        value: parts.join(", "),
        level_db,
        level_position: level_db.map(position_for_db),
        attention,
        soloed,
        pan,
    }
}

/// A drawing position from 0 to 1 for a dB level, using the X32-style fader law shape.
/// For drawing only; the device's own law is applied in its driver.
pub fn position_for_db(db: f64) -> f64 {
    if db == f64::NEG_INFINITY || db <= -90.0 {
        0.0
    } else if db >= 10.0 {
        1.0
    } else if db >= -10.0 {
        (db + 30.0) / 40.0
    } else if db >= -30.0 {
        (db + 50.0) / 80.0
    } else if db >= -60.0 {
        (db + 70.0) / 160.0
    } else {
        (db + 90.0) / 480.0
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use sb_model::Group;

    use super::*;

    fn group(t: &mut ParamTree, path: &str, name: &str, parent: Option<&str>, kind: GroupKind) {
        t.add_group(Group {
            path: path.into(),
            name: name.into(),
            kind,
            parent: parent.map(Into::into),
            roles: BTreeMap::new(),
        });
    }

    fn param(t: &mut ParamTree, path: &str, kind: ParamKind, name: &str) {
        t.add_param(ParamDef::new(path, kind, name));
    }

    #[test]
    fn other_devices_get_a_page_for_each_group() {
        let mut t = ParamTree::new();
        group(&mut t, "ch", "Channels", None, GroupKind::Device);
        param(&mut t, "ch/x", ParamKind::Number, "Not here");
        group(&mut t, "scene", "Scenes", None, GroupKind::SceneList);
        param(&mut t, "scene/1", ParamKind::Trigger, "Not here");
        group(&mut t, "empty", "Empty", None, GroupKind::Device);
        group(&mut t, "light", "Lights", None, GroupKind::Device);
        for (g, name) in [("light/a", "Hall"), ("light/b", "Stage")] {
            group(&mut t, g, name, Some("light"), GroupKind::Device);
            param(&mut t, &format!("{g}/on"), ParamKind::Toggle, name);
        }
        param(&mut t, "light/a/level", ParamKind::Number, "Hall brightness");
        group(&mut t, "button", "Buttons", None, GroupKind::Device);
        let mut go = ParamDef::new("button/go", ParamKind::Trigger, "Go live");
        go.dangerous = Danger::Confirm;
        t.add_param(go);
        let mut state = ParamDef::new("button/go-state", ParamKind::Text, "Go live state");
        state.readonly = true;
        t.add_param(state);

        let pages = control_pages(&t);
        let shape: Vec<String> = pages
            .iter()
            .flat_map(|p| p.sections.iter().map(move |s| (p, s)))
            .map(|(p, s)| {
                let names: Vec<&str> = s.controls.iter().map(|c| c.name.as_str()).collect();
                format!("{}, {}: {}", p.id, s.title, names.join(", "))
            })
            .collect();
        assert_eq!(
            shape,
            [
                "group-light, Lights: Stage",
                "group-light, Hall: Hall, Hall brightness",
                "group-button, Buttons: Go live, Go live state",
            ]
        );
        let c = &pages[1].sections[0].controls;
        assert_eq!((c[0].style, c[0].confirm), (ControlStyle::Button, true));
        assert_eq!((c[1].style, c[1].confirm), (ControlStyle::Reading, false));
    }
}
