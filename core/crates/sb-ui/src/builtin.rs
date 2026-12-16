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
