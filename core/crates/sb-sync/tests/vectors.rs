// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Writes spec/vectors/values.json: how the core speaks, parses and steps values. Clients that
//! cannot link the core, such as the web client, run the same cases against their own code.
//!
//! The test fails when the file is out of date. To write it again:
//! UPDATE_VECTORS=1 cargo test -p sb-sync --test vectors

use std::path::Path;

use sb_model::{
    EnumOption, FormatOptions, ParamDef, ParamKind, Range, StepSize, Steps, ToggleLabels, Unit, Value, parse_entry,
    speak_meter, speak_value, step_value,
};
use sb_sync::value_to_json;
use serde_json::{Value as Json, json};

fn def(kind: ParamKind, name: &str, unit: Unit, range: Option<(f64, f64)>) -> ParamDef {
    let mut d = ParamDef::new(format!("test/{}", name.to_lowercase()), kind, name);
    d.unit = unit;
    d.range = range.map(|(min, max)| Range { min, max });
    d
}

fn defs() -> Vec<ParamDef> {
    use ParamKind::*;
    let mut fader = def(Level, "Fader", Unit::Db, Some((-90.0, 10.0)));
    fader.has_off = true;
    fader.off_step_up = Some(-60.0);
    let mut send = def(Level, "Send", Unit::Db, Some((-90.0, 10.0)));
    send.has_off = true;
    let trim = def(Level, "Trim", Unit::Db, Some((-18.0, 18.0)));
    let mut pan = def(Number, "Pan", Unit::Pan, Some((-100.0, 100.0)));
    pan.steps = Some(Steps {
        fine: 2.0,
        coarse: 10.0,
    });
    let percent = def(Number, "Dimmer", Unit::Percent, Some((0.0, 100.0)));
    let hz = def(Number, "Frequency", Unit::Hz, Some((20.0, 20000.0)));
    let ms = def(Number, "Delay", Unit::Ms, Some((0.0, 500.0)));
    let gain = def(Number, "Gain", Unit::Db, Some((-12.0, 60.0)));
    let mut plain = def(Number, "Count", Unit::None, Some((0.0, 5.0)));
    plain.steps = Some(Steps { fine: 0.5, coarse: 2.0 });
    let free = def(Number, "Free", Unit::None, None);
    let mut mute = def(Toggle, "Mute", Unit::None, None);
    mute.toggle_labels = Some(ToggleLabels {
        on: "muted".into(),
        off: "unmuted".into(),
    });
    let bare = def(Toggle, "Switch", Unit::None, None);
    let mut colour = def(Color, "Colour", Unit::None, None);
    colour.options = [("RD", "red"), ("GN", "green"), ("BL", "Blue")]
        .map(|(k, l)| EnumOption {
            key: k.into(),
            label: l.into(),
        })
        .to_vec();
    let mut empty = def(Enum, "Empty", Unit::None, None);
    empty.options = vec![];
    let mut name = def(Text, "Name", Unit::None, None);
    name.max_len = Some(6);
    let mut status = def(Text, "Status", Unit::None, None);
    status.readonly = true;
    let recall = def(Trigger, "Recall", Unit::None, None);
    let meter = def(Meter, "Meter", Unit::Db, None);
    vec![
        fader, send, trim, pan, percent, hz, ms, gain, plain, free, mute, bare, colour, empty, name, status, recall,
        meter,
    ]
}

fn values(d: &ParamDef) -> Vec<Value> {
    match d.kind {
        ParamKind::Level | ParamKind::Number | ParamKind::Meter => {
            let mut v: Vec<Value> = [
                0.0, -0.04, 0.04, 0.25, 0.35, 0.5, -0.5, 1.0, 4.0, -5.99, -12.5, -12.45, -60.0, -89.53, -89.6, -90.0,
                10.0, 9.8, 30.0, -30.0, 99.95, 100.0, -100.0, 440.0, 1234.56, 20000.0,
            ]
            .into_iter()
            .filter(|n| d.range.is_none_or(|r| (r.min..=r.max).contains(n)))
            .map(Value::Number)
            .collect();
            if d.has_off {
                v.push(Value::Number(f64::NEG_INFINITY));
            }
            v
        }
        ParamKind::Toggle => vec![Value::Bool(true), Value::Bool(false)],
        ParamKind::Enum | ParamKind::Color => ["RD", "GN", "BL", "??"].map(|k| Value::Enum(k.into())).to_vec(),
        ParamKind::Text => ["", "Vocal"].map(|k| Value::Text(k.into())).to_vec(),
        ParamKind::Trigger => vec![],
    }
}

const TYPED: &[&str] = &[
    "0",
    "-6",
    "-6 dB",
    " -6dB ",
    "minus 6",
    "Minus 6.5 db",
    "+4",
    "plus 4",
    "4 %",
    "50 percent",
    "off",
    "OFF",
    "-inf",
    "minus infinity",
    "11",
    "-91",
    "1e1",
    ".5",
    "5.",
    "nan",
    "inf",
    "infinity",
    "",
    "  ",
    "-",
    "--6",
    "0x10",
    "1,5",
    "1_000",
    "centre",
    "Center",
    "c",
    "L30",
    "l 30",
    "left 30",
    "R100",
    "right 100",
    "right",
    "L130",
    "L-30",
    "-20",
    "440 Hz",
    "1.5 kHz",
    "2khz",
    "20 hertz",
    "250 ms",
    "3 milliseconds",
    "2.5",
    "muted",
    "Unmuted",
    "yes",
    "no",
    "true",
    "false",
    "on",
    "red",
    "BLUE",
    "gn",
    "rd",
    "purple",
    "Vocal",
    "Vocal 12",
    "  Bass  ",
    "naïve",
    "ééééééé",
    "٣",
];

fn build() -> Json {
    let normal = FormatOptions { short_form: false };
    let short = FormatOptions { short_form: true };
    let (mut speak, mut parse, mut step) = (vec![], vec![], vec![]);
    let defs = defs();
    for d in &defs {
        for v in values(d) {
            let j = value_to_json(&v);
            speak.push(json!({"def": d.name, "value": j, "text": speak_value(d, &v, normal),
                "short": speak_value(d, &v, short)}));
            for (size, label) in [(StepSize::Fine, "fine"), (StepSize::Coarse, "coarse")] {
                for steps in [1, -1, 3, -3, 0] {
                    // Wrapped in an array, because null alone already means off.
                    let to: Vec<Json> = step_value(d, &v, steps, size).iter().map(value_to_json).collect();
                    step.push(json!({"def": d.name, "value": j, "steps": steps, "size": label, "to": to}));
                }
            }
        }
        for t in TYPED {
            parse.push(match parse_entry(d, t) {
                Ok(v) => json!({"def": d.name, "typed": t, "value": value_to_json(&v)}),
                Err(e) => json!({"def": d.name, "typed": t, "error": e.0}),
            });
        }
    }
    let meter: Vec<Json> = [
        None,
        Some(-95.0),
        Some(-90.0),
        Some(-18.06),
        Some(-18.5),
        Some(-0.6),
        Some(-0.5),
        Some(-0.2),
        Some(0.0),
        Some(1.2),
    ]
    .into_iter()
    .map(|p| json!({"name": "Vocal 1", "peak": p, "text": speak_meter("Vocal 1", p)}))
    .collect();
    json!({
        "about": "Made by core/crates/sb-sync/tests/vectors.rs. Do not edit. null is off for levels. A step's 'to' is empty when nothing can be stepped.",
        "defs": defs, "speak": speak, "parse": parse, "step": step, "meter": meter,
    })
}

#[test]
fn value_vectors_are_up_to_date() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/vectors/values.json");
    let want = build();
    if std::env::var_os("UPDATE_VECTORS").is_some() {
        // One case per line keeps diffs readable.
        let mut s = String::from("{\n");
        let o = want.as_object().unwrap();
        for (i, (k, v)) in o.iter().enumerate() {
            s += &format!("{}: ", json!(k));
            match v.as_array() {
                Some(a) => {
                    let lines: Vec<String> = a.iter().map(Json::to_string).collect();
                    s += &format!("[\n{}\n]", lines.join(",\n"));
                }
                None => s += &v.to_string(),
            }
            s += if i + 1 < o.len() { ",\n" } else { "\n}\n" };
        }
        std::fs::write(&path, s).unwrap();
    }
    let have: Json = serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_default()).unwrap_or_default();
    assert!(
        have == want,
        "spec/vectors/values.json is out of date. Run UPDATE_VECTORS=1 cargo test -p sb-sync --test vectors"
    );
}
