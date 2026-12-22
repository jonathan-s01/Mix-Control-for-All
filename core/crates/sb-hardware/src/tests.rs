// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

use sb_surface::{Feedback, Input, Out};

use crate::*;

fn ctl(id: &str, kind: ControlType, touch: bool) -> ControlDesc {
    ControlDesc {
        id: id.into(),
        kind,
        touch,
        feedback: true,
        display: false,
        place: None,
    }
}

fn sample() -> Descriptor {
    let faders = |serial: &str| BlockDesc {
        serial: serial.into(),
        name: "2 motorised faders".into(),
        controls: vec![ctl("f1", ControlType::Fader, true), ctl("f2", ControlType::Fader, true)],
    };
    Descriptor {
        version: PROTOCOL_VERSION,
        model: "Test column".into(),
        firmware: "0.0".into(),
        columns: vec![vec![
            faders("A1"),
            BlockDesc {
                serial: "A2".into(),
                name: "button".into(),
                controls: vec![ctl("b", ControlType::Button, true)],
            },
            faders("A3"),
        ]],
    }
}

#[test]
fn valid_descriptor_names_positions_by_physical_order() {
    let d = sample();
    assert_eq!(d.validate(), Ok(()));
    let c = d.controls();
    assert_eq!(c.len(), 5);
    assert_eq!(c[0].id, "c1b1.f1");
    assert_eq!(c[0].position, "Column 1, block 1, fader 1");
    assert_eq!(c[2].position, "Column 1, block 2, button");
    assert_eq!(c[4].position, "Column 1, block 3, fader 2");
    assert!(c.iter().all(|x| x.touch));
}

#[test]
fn touch_is_mandatory_and_ids_unique() {
    let mut d = sample();
    d.columns[0][1].controls[0].touch = false;
    assert_eq!(d.validate(), Err(DescriptorError::NoTouch("c1b2.b".into())));
    let mut d = sample();
    d.columns[0][0].controls.push(ctl("f1", ControlType::Knob, true));
    assert_eq!(d.validate(), Err(DescriptorError::Duplicate("c1b1.f1".into())));
    let mut d = sample();
    d.version = 9;
    assert_eq!(d.validate(), Err(DescriptorError::Version(9)));
}

#[test]
fn messages_round_trip_across_split_reads() {
    let msgs = vec![
        Device::Hello { descriptor: sample() },
        Device::Event {
            control: "c1b1.f1".into(),
            input: WireInput::Position { v: 0.5 },
        },
        Device::Alive { serial: "A1".into() },
    ];
    let bytes: Vec<u8> = msgs.iter().flat_map(|m| encode(m).unwrap()).collect();
    let mut dec = Decoder::new();
    let mut got = Vec::new();
    for chunk in bytes.chunks(7) {
        got.extend(dec.push::<Device>(chunk).into_iter().map(|r| r.unwrap()));
    }
    assert_eq!(got, msgs);
}

#[test]
fn unknown_message_types_are_ignored_not_fatal() {
    #[derive(serde::Serialize)]
    struct Future {
        t: &'static str,
        x: u32,
    }
    let mut bytes = encode(&Future {
        t: "from_the_future",
        x: 1,
    })
    .unwrap();
    bytes.extend(encode(&Device::Alive { serial: "A1".into() }).unwrap());
    let got: Vec<_> = Decoder::new()
        .push::<Device>(&bytes)
        .into_iter()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(got, vec![Device::Unknown, Device::Alive { serial: "A1".into() }]);
}

#[test]
fn oversize_frames_are_rejected_and_bad_bodies_skipped() {
    let mut dec = Decoder::new();
    let r = dec.push::<Device>(&[0xff, 0xff, 0xff, 0xff, 1, 2]);
    assert!(matches!(r[0], Err(FrameError::TooLarge(_))));
    let r = dec.push::<Device>(&[0, 0, 0, 1, 0xff]);
    assert!(matches!(r[0], Err(FrameError::Bad(_))));
    let r = dec.push::<Device>(&encode(&Device::Alive { serial: "x".into() }).unwrap());
    assert!(r[0].is_ok());
}

#[test]
fn events_and_feedback_convert_to_surface_types() {
    let e = Device::Event {
        control: "c1b1.f1".into(),
        input: WireInput::Position { v: 1.7 },
    };
    let ev = e.to_event().unwrap();
    assert_eq!(ev.control, "c1b1.f1");
    assert_eq!(ev.input, Input::Position(1.0));
    assert!(Device::Alive { serial: "x".into() }.to_event().is_none());
    let h = Host::from_feedback(&Feedback {
        control: "c1b2.b".into(),
        out: Out::Led(true),
    });
    assert_eq!(
        h,
        Host::Feedback {
            control: "c1b2.b".into(),
            out: WireOut::Led { on: true }
        }
    );
}

#[test]
fn silent_block_is_reported_once_by_position() {
    let d = sample();
    let mut l = Liveness::new(&d, 1000, 0);
    l.heard("A1", 900);
    l.heard("A3", 900);
    assert!(l.check(1000).is_empty());
    let f = l.check(1500);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].serial, "A2");
    assert_eq!(
        f[0].spoken,
        "Column 1, block 2 stopped responding, between block 1 and block 3"
    );
    assert!(l.check(2500).iter().all(|x| x.serial != "A2"));
    l.heard("A2", 2600);
    l.heard("A1", 2600);
    l.heard("A3", 2600);
    assert!(l.check(3000).is_empty());
    assert_eq!(l.check(4000).len(), 3);
}
