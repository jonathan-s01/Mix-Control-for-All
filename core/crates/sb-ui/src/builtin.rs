// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Built-in dashboards. They are ordinary dashboards: copy one and change anything.

use serde_json::json;

use crate::node::{Bind, Dashboard, Node, NodeKind, Repeat, Screen, VarDecl, VarScope, View};
use crate::style::{NamedSize, Outline, SizeSpec, Style};

fn bind(target: &str) -> Bind {
    Bind {
        targets: vec![target.into()],
        ..Bind::default()
    }
}

fn control(id: &str, kind: NodeKind, label: &str, target: &str) -> Node {
    let mut n = Node::new(id, kind).labelled(label);
    n.bind = Some(bind(target));
    n
}

/// The traditional fader view for an X32: a control panel across the top for the selected
/// channel, over a bank of 8 strips per page. Everything is a node, so counts, sizes, what
/// scrolls and what stays can all be changed in the designer.
///
/// `device` is the device ID in the config, such as "x32-main".
pub fn traditional_faders(device: &str) -> Dashboard {
    let d = device;
    let ch = |leaf: &str| format!("{d}:ch/{{sel.channel:02}}/{leaf}");

    let mut panel = Node::new("panel", NodeKind::Group).labelled("Selected channel");
    panel.props.insert("direction".into(), json!("row"));
    let mut name = Node::new("sel-name", NodeKind::Display).labelled("Selected channel name");
    name.bind = Some(bind(&ch("name")));
    name.size = Some(SizeSpec::Named(NamedSize::Huge));
    let mut gain = control("gain", NodeKind::Knob, "Gain", &ch("gain"));
    gain.size = Some(SizeSpec::Named(NamedSize::Large));
    let mut phantom = control("phantom", NodeKind::Toggle, "Phantom power", &ch("phantom"));
    phantom.size = Some(SizeSpec::Named(NamedSize::Large));
    let mut polarity = control("polarity", NodeKind::Toggle, "Polarity invert", &ch("invert"));
    polarity.size = Some(SizeSpec::Named(NamedSize::Large));
    let mut lowcut = control("lowcut", NodeKind::Toggle, "Low cut", &ch("hpf/on"));
    lowcut.size = Some(SizeSpec::Named(NamedSize::Large));
    let mut eq = control("eq", NodeKind::EqGraph, "Equaliser", &ch("eq/on"));
    eq.bind = Some(Bind {
        targets: std::iter::once(ch("eq/on"))
            .chain((1..=4).flat_map(|b| ["type", "f", "g", "q"].map(|leaf| ch(&format!("eq/{b}/{leaf}")))))
            .collect(),
        ..Bind::default()
    });
    eq.size = Some(SizeSpec::Named(NamedSize::Huge));
    let mut comp = control("comp", NodeKind::DynamicsCurve, "Compressor", &ch("dyn/on"));
    comp.bind = Some(Bind {
        targets: ["on", "thr", "ratio", "knee", "mgain", "attack", "release"]
            .map(|l| ch(&format!("dyn/{l}")))
            .to_vec(),
        ..Bind::default()
    });
    comp.size = Some(SizeSpec::Named(NamedSize::Large));
    let mut gate = control("gate", NodeKind::DynamicsCurve, "Gate", &ch("gate/on"));
    gate.bind = Some(Bind {
        targets: ["on", "thr", "range", "attack", "hold", "release"]
            .map(|l| ch(&format!("gate/{l}")))
            .to_vec(),
        ..Bind::default()
    });
    gate.size = Some(SizeSpec::Named(NamedSize::Large));
    let mut scenes = control("scenes", NodeKind::SceneList, "Scenes", &format!("{d}:scene"));
    scenes.size = Some(SizeSpec::Named(NamedSize::Large));
    for n in [name, gain, phantom, polarity, lowcut, eq, comp, gate, scenes] {
        panel.children.push(n);
    }

    // One strip, stamped once per input channel and paged 8 at a time.
    let mut strip = Node::new("strip", NodeKind::Strip).labelled("Channel {item.number}, {item.name}");
    let mut b = bind(&format!("{d}:{{item.path}}/fader"));
    b.sets = Some("sel.channel".into());
    strip.bind = Some(b);
    strip.repeat = Some(Repeat {
        over: format!("{d}:group/inputs"),
        filter: None,
        per_page: Some(8),
    });
    strip.size = Some(SizeSpec::Named(NamedSize::Fill));
    strip.style = Style {
        outline: Some(Outline {
            width: Some(3.0),
            ..Outline::default()
        }),
        ..Style::default()
    };
    strip
        .props
        .insert("fader_scale".into(), json!([10, 5, 0, -5, -10, -20, -30, -40, -60]));
    strip.props.insert(
        "parts".into(),
        json!(["name", "number", "colour_bar", "pan", "mute", "solo", "fader", "meter"]),
    );

    let mut bank = Node::new("bank", NodeKind::Grid).labelled("Faders");
    bank.props.insert("columns".into(), json!(8));
    bank.props.insert("rows".into(), json!(1));
    bank.children.push(strip);

    let mut main = control(
        "main",
        NodeKind::Fader,
        "Main stereo level",
        &format!("{d}:main/st/fader"),
    );
    main.size = Some(SizeSpec::Named(NamedSize::Huge));

    let mut body = Node::new("body", NodeKind::Stack).labelled("Mix");
    body.props.insert("direction".into(), json!("row"));
    body.children.push(bank);
    body.children.push(main);

    let mut root = Node::new("root", NodeKind::Stack);
    root.props.insert("direction".into(), json!("column"));
    root.children.push(panel);
    root.children.push(body);

    Dashboard {
        version: 1,
        id: "traditional-faders".into(),
        name: "Traditional faders".into(),
        theme: Some("high-contrast-dark".into()),
        themes: vec![],
        styles: vec![],
        variables: vec![VarDecl {
            name: "sel.channel".into(),
            label: "Selected channel".into(),
            scope: VarScope::Screen,
            default: json!(1),
        }],
        screens: vec![Screen {
            id: "main".into(),
            name: "Mixer".into(),
            theme: None,
            clients: vec![],
            views: vec![View {
                id: "mix".into(),
                title: "Mix".into(),
                root,
                styles: vec![],
            }],
            styles: vec![],
        }],
        note: Some("Control panel on top for the selected channel, 8 faders per page below. Change anything.".into()),
    }
}

fn one_view(id: &str, name: &str, note: &str, vars: Vec<VarDecl>, root: Node) -> Dashboard {
    Dashboard {
        version: 1,
        id: id.into(),
        name: name.into(),
        theme: Some("high-contrast-dark".into()),
        themes: vec![],
        styles: vec![],
        variables: vars,
        screens: vec![Screen {
            id: "main".into(),
            name: name.into(),
            theme: None,
            clients: vec![],
            views: vec![View {
                id: "main".into(),
                title: name.into(),
                root,
                styles: vec![],
            }],
            styles: vec![],
        }],
        note: Some(note.into()),
    }
}

fn var(name: &str, label: &str, scope: VarScope, default: serde_json::Value) -> VarDecl {
    VarDecl {
        name: name.into(),
        label: label.into(),
        scope,
        default,
    }
}

fn big(mut n: Node, size: NamedSize) -> Node {
    n.size = Some(SizeSpec::Named(size));
    n
}

/// Focus: one channel with everything about it, very large.
pub fn focus(device: &str) -> Dashboard {
    let d = device;
    let ch = |leaf: &str| format!("{d}:ch/{{sel.channel:02}}/{leaf}");
    let mut root = Node::new("root", NodeKind::Stack);
    root.props.insert("direction".into(), json!("column"));
    let mut name = Node::new("name", NodeKind::Display).labelled("Channel name");
    name.bind = Some(bind(&ch("name")));
    root.children.push(big(name, NamedSize::Huge));
    let mut row = Node::new("row", NodeKind::Stack).labelled("Level and switches");
    row.props.insert("direction".into(), json!("row"));
    row.children.push(big(
        control("fader", NodeKind::Fader, "Level", &ch("fader")),
        NamedSize::Huge,
    ));
    row.children.push(big(
        control("mute", NodeKind::Toggle, "Mute", &ch("mute")),
        NamedSize::Huge,
    ));
    row.children
        .push(big(control("pan", NodeKind::Knob, "Pan", &ch("pan")), NamedSize::Large));
    root.children.push(row);
    let mut strip = Node::new("strip", NodeKind::Group).labelled("Channel strip");
    strip.props.insert("direction".into(), json!("row"));
    for (id, kind, label, leaf) in [
        ("gain", NodeKind::Knob, "Gain", "gain"),
        ("phantom", NodeKind::Toggle, "Phantom power", "phantom"),
        ("invert", NodeKind::Toggle, "Polarity invert", "invert"),
        ("hpf", NodeKind::Toggle, "Low cut", "hpf/on"),
    ] {
        strip
            .children
            .push(big(control(id, kind, label, &ch(leaf)), NamedSize::Large));
    }
    root.children.push(strip);
    let mut eq = control("eq", NodeKind::EqGraph, "Equaliser", &ch("eq/on"));
    eq.bind = Some(Bind {
        targets: std::iter::once(ch("eq/on"))
            .chain((1..=4).flat_map(|b| ["type", "f", "g", "q"].map(|leaf| ch(&format!("eq/{b}/{leaf}")))))
            .collect(),
        ..Bind::default()
    });
    root.children.push(big(eq, NamedSize::Huge));
    one_view(
        "focus",
        "Focus",
        "One channel, everything about it, very large. Change which channel with the selected channel variable.",
        vec![var("sel.channel", "Selected channel", VarScope::Screen, json!(1))],
        root,
    )
}

/// Sends on fader: every input's send to one bus, as a strip each, so a monitor mix can be set
/// at a glance. The bus is chosen by the `bus.n` variable.
pub fn sends_on_fader(device: &str) -> Dashboard {
    let d = device;
    let mut root = Node::new("root", NodeKind::Stack);
    root.props.insert("direction".into(), json!("column"));
    let mut pick = Node::new("bus", NodeKind::Selector).labelled("Mix bus");
    pick.bind = Some(Bind {
        sets: Some("bus.n".into()),
        targets: vec![],
        min: Some(1.0),
        max: Some(16.0),
        ..Bind::default()
    });
    pick.props.insert("noun".into(), json!("bus"));
    root.children.push(big(pick, NamedSize::Large));
    let mut strip = Node::new("send", NodeKind::Strip).labelled("Send from channel {item.number}, {item.name}");
    strip.bind = Some(bind(&format!("{d}:{{item.path}}/send/{{bus.n:02}}/level")));
    strip.repeat = Some(Repeat {
        over: format!("{d}:group/inputs"),
        filter: None,
        per_page: Some(8),
    });
    strip.size = Some(SizeSpec::Named(NamedSize::Fill));
    strip.props.insert("parts".into(), json!(["name", "number", "fader"]));
    let mut bank = Node::new("bank", NodeKind::Grid).labelled("Sends");
    bank.props.insert("columns".into(), json!(8));
    bank.children.push(strip);
    root.children.push(bank);
    root.children.push(big(
        control(
            "master",
            NodeKind::Fader,
            "Bus master",
            &format!("{d}:bus/{{bus.n:02}}/fader"),
        ),
        NamedSize::Huge,
    ));
    one_view(
        "sends-on-fader",
        "Sends on fader",
        "Every input's send to one bus. Choose the bus at the top.",
        vec![var("bus.n", "Mix bus", VarScope::Screen, json!(1))],
        root,
    )
}

/// Scenes and cues as big buttons.
pub fn scenes(device: &str) -> Dashboard {
    let mut root = Node::new("root", NodeKind::Stack);
    root.props.insert("direction".into(), json!("column"));
    root.children.push(big(
        control("scenes", NodeKind::SceneList, "Scenes", &format!("{device}:scene")),
        NamedSize::Huge,
    ));
    one_view(
        "scenes",
        "Scenes and cues",
        "Recall scenes with big buttons. Recall asks for confirmation.",
        vec![],
        root,
    )
}

/// A HUD for a hardware surface: what the surface is on, in large type, readable across a room.
/// Pair it with a surface that publishes `sel.channel`.
pub fn hud(device: &str) -> Dashboard {
    let d = device;
    let ch = |leaf: &str| format!("{d}:ch/{{sel.channel:02}}/{leaf}");
    let mut root = Node::new("root", NodeKind::Stack);
    root.props.insert("direction".into(), json!("column"));
    let mut num = Node::new("number", NodeKind::Indicator).labelled("Channel number");
    num.bind = Some(Bind {
        targets: vec!["{sel.channel}".into()],
        ..Bind::default()
    });
    root.children.push(big(num, NamedSize::Huge));
    let mut name = Node::new("name", NodeKind::Display).labelled("Channel name");
    name.bind = Some(bind(&ch("name")));
    root.children.push(big(name, NamedSize::Huge));
    let mut level = Node::new("level", NodeKind::Display).labelled("Level");
    level.bind = Some(bind(&ch("fader")));
    root.children.push(big(level, NamedSize::Huge));
    let mut mute = Node::new("mute", NodeKind::Indicator).labelled("Mute state");
    mute.bind = Some(bind(&ch("mute")));
    root.children.push(big(mute, NamedSize::Large));
    let mut meter = Node::new("meter", NodeKind::Meter).labelled("Level meter");
    meter.bind = Some(bind(&ch("meter")));
    root.children.push(big(meter, NamedSize::Large));
    one_view(
        "hud",
        "Surface HUD",
        "What the hardware surface is on, in large type. Give the surface publish: sel.channel in its config.",
        vec![var("sel.channel", "Selected channel", VarScope::Shared, json!(1))],
        root,
    )
}

/// IDs and names of the built-in dashboards, in the order to list them.
pub fn builtin_list() -> [(&'static str, &'static str, &'static str); 5] {
    [
        (
            "traditional-faders",
            "Traditional faders",
            "Control panel on top, 8 faders per page.",
        ),
        ("focus", "Focus", "One channel with everything about it, very large."),
        ("sends-on-fader", "Sends on fader", "Every input's send to one bus."),
        ("scenes", "Scenes and cues", "Big scene buttons."),
        ("hud", "Surface HUD", "Large readout of what a hardware surface is on."),
    ]
}

/// A built-in dashboard by ID, bound to a device such as "x32-main".
pub fn builtin(id: &str, device: &str) -> Option<Dashboard> {
    Some(match id {
        "traditional-faders" => traditional_faders(device),
        "focus" => focus(device),
        "sends-on-fader" => sends_on_fader(device),
        "scenes" => scenes(device),
        "hud" => hud(device),
        _ => return None,
    })
}
