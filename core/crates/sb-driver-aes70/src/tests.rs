// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

use std::time::Duration;

use sb_driver_api::{DeviceConfig, Driver, DriverEvent, Health, Source};
use sb_model::{ParamKind, Value};
use tokio::sync::mpsc;

use crate::fake::{FakeAes70, FakeObject, FakeValue};
use crate::{Aes70Driver, Aes70Options, Kind, ObjectSpec};

fn objects() -> Vec<FakeObject> {
    let mut gain = FakeObject::new(200, Kind::Gain, "Vocal gain");
    gain.container = 110;
    let mut mute = FakeObject::new(201, Kind::Mute, "Vocal mute");
    mute.container = 110;
    let mut sw = FakeObject::new(202, Kind::Switch, "Input source");
    sw.positions = vec!["Mic".into(), "Line".into(), "".into()];
    let mut delay = FakeObject::new(203, Kind::Delay, "Speaker delay");
    delay.label = "Front delay".into();
    let level = FakeObject::new(204, Kind::LevelSensor, "Output level");
    let name = FakeObject::new(205, Kind::Text, "Scene name");
    let pol = FakeObject::new(206, Kind::Polarity, "Phase");
    vec![gain, mute, sw, delay, level, name, pol]
}

async fn start() -> (FakeAes70, Aes70Driver, mpsc::UnboundedReceiver<DriverEvent>) {
    let fake = FakeAes70::start(objects(), vec![(110, 100, "Vocal".into())])
        .await
        .unwrap();
    let mut d = Aes70Driver::new(Aes70Options {
        poll_ms: 100,
        timeout_ms: 500,
        ..Default::default()
    });
    let (tx, rx) = mpsc::unbounded_channel();
    d.connect(
        &DeviceConfig {
            device_id: "d".into(),
            address: fake.addr(),
            max_messages_per_second: None,
        },
        tx,
    )
    .await
    .unwrap();
    (fake, d, rx)
}

async fn event_where(rx: &mut mpsc::UnboundedReceiver<DriverEvent>, f: impl Fn(&DriverEvent) -> bool) -> DriverEvent {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let e = rx.recv().await.expect("driver stopped");
            if f(&e) {
                return e;
            }
        }
    })
    .await
    .expect("event did not come")
}

#[tokio::test]
async fn walks_the_tree_and_names_things() {
    let (_f, d, _rx) = start().await;
    let t = d.tree();
    // The vocal block is a group under the device, and its objects are named by role.
    assert_eq!(t.group("b110").unwrap().name, "Vocal");
    assert_eq!(t.group("b110").unwrap().parent.as_deref(), Some("b100"));
    let gain = t.param("b110/o200").unwrap();
    assert_eq!(gain.name, "Vocal gain");
    assert_eq!(gain.kind, ParamKind::Level);
    assert_eq!(gain.range.unwrap().min, -80.0);
    assert_eq!(gain.range.unwrap().max, 10.0);
    // A label wins over a role.
    assert_eq!(t.param("b100/o203").unwrap().name, "Front delay");
    // The switch uses the device's names and fills in blanks.
    let sw = t.param("b100/o202").unwrap();
    let labels: Vec<_> = sw.options.iter().map(|o| o.label.as_str()).collect();
    assert_eq!(labels, ["Mic", "Line", "Position 3"]);
    assert!(t.param("b100/o204").unwrap().readonly);
}

#[tokio::test]
async fn reads_initial_values_in_display_units() {
    let (_f, d, _rx) = start().await;
    assert_eq!(d.value("b110/o200"), Some(Value::Number(-10.0)));
    // OCA state 2 is unmuted.
    assert_eq!(d.value("b110/o201"), Some(Value::Bool(false)));
    assert_eq!(d.value("b100/o202"), Some(Value::Enum("0".into())));
    assert_eq!(d.value("b100/o203"), Some(Value::Number(0.0)));
    assert_eq!(d.value("b100/o205"), Some(Value::Text(String::new())));
}

#[tokio::test]
async fn sets_use_the_objects_own_method_and_units() {
    let (f, d, _rx) = start().await;
    d.set("b110/o200", Value::Number(-3.5)).await.unwrap();
    assert_eq!(f.value(200), Some(FakeValue::Num(-3.5)));
    d.set("b110/o201", Value::Bool(true)).await.unwrap();
    assert_eq!(f.value(201), Some(FakeValue::Byte(1)));
    d.set("b100/o206", Value::Bool(true)).await.unwrap();
    assert_eq!(f.value(206), Some(FakeValue::Byte(2)));
    d.set("b100/o202", Value::Enum("1".into())).await.unwrap();
    assert_eq!(f.value(202), Some(FakeValue::Pos(1)));
    // Delay is milliseconds here and seconds on the wire.
    d.set("b100/o203", Value::Number(250.0)).await.unwrap();
    assert_eq!(f.value(203), Some(FakeValue::Num(0.25)));
    d.set("b100/o205", Value::Text("Sunday".into())).await.unwrap();
    assert_eq!(f.value(205), Some(FakeValue::Text("Sunday".into())));
    assert_eq!(d.value("b110/o200"), Some(Value::Number(-3.5)));
}

#[tokio::test]
async fn sets_are_clamped_and_checked() {
    let (f, d, _rx) = start().await;
    d.set("b110/o200", Value::Number(50.0)).await.unwrap();
    assert_eq!(f.value(200), Some(FakeValue::Num(10.0)));
    assert!(d.set("b110/o200", Value::Bool(true)).await.is_err());
    assert!(d.set("b100/o204", Value::Number(1.0)).await.is_err());
    assert!(d.set("b100/o999", Value::Number(1.0)).await.is_err());
}

#[tokio::test]
async fn follows_changes_made_on_the_device() {
    let (f, d, mut rx) = start().await;
    f.inject(200, FakeValue::Num(-20.0));
    let e = event_where(&mut rx, |e| matches!(e, DriverEvent::ValueChanged { path, source: Source::Device, value: Value::Number(v) } if path == "b110/o200" && *v == -20.0)).await;
    assert_eq!(
        e,
        DriverEvent::ValueChanged {
            path: "b110/o200".into(),
            value: Value::Number(-20.0),
            source: Source::Device
        }
    );
    assert_eq!(d.value("b110/o200"), Some(Value::Number(-20.0)));
    f.inject(201, FakeValue::Byte(1));
    event_where(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, value: Value::Bool(true), .. } if path == "b110/o201"),
    )
    .await;
}

#[tokio::test]
async fn falls_back_to_the_older_subscription_call() {
    let fake = FakeAes70::start(objects(), vec![(110, 100, "Vocal".into())])
        .await
        .unwrap();
    fake.refuse_v2_subscriptions(true);
    let mut d = Aes70Driver::new(Aes70Options::default());
    let (tx, mut rx) = mpsc::unbounded_channel();
    d.connect(
        &DeviceConfig {
            device_id: "d".into(),
            address: fake.addr(),
            max_messages_per_second: None,
        },
        tx,
    )
    .await
    .unwrap();
    fake.inject(200, FakeValue::Num(-1.0));
    event_where(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, .. } if path == "b110/o200"),
    )
    .await;
}

#[tokio::test]
async fn polls_what_it_cannot_subscribe_to() {
    let fake = FakeAes70::start(objects(), vec![(110, 100, "Vocal".into())])
        .await
        .unwrap();
    fake.refuse_all_subscriptions(true);
    let mut d = Aes70Driver::new(Aes70Options {
        poll_ms: 100,
        ..Default::default()
    });
    let (tx, mut rx) = mpsc::unbounded_channel();
    d.connect(
        &DeviceConfig {
            device_id: "d".into(),
            address: fake.addr(),
            max_messages_per_second: None,
        },
        tx,
    )
    .await
    .unwrap();
    fake.inject(200, FakeValue::Num(-33.0));
    // No notification will come, so only polling can find this out. The injected change is
    // visible to the poller because the fake keeps the value.
    event_where(&mut rx, |e| matches!(e, DriverEvent::ValueChanged { path, value: Value::Number(v), .. } if path == "b110/o200" && *v == -33.0)).await;
}

#[tokio::test]
async fn sensors_are_polled_and_cannot_be_set() {
    let (f, d, mut rx) = start().await;
    f.inject(204, FakeValue::Num(-12.0));
    event_where(&mut rx, |e| matches!(e, DriverEvent::ValueChanged { path, value: Value::Number(v), .. } if path == "b100/o204" && *v == -12.0)).await;
    assert_eq!(d.value("b100/o204"), Some(Value::Number(-12.0)));
}

#[tokio::test]
async fn reconnects_and_rereads_after_the_connection_drops() {
    let (f, d, mut rx) = start().await;
    f.drop_connections();
    event_where(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Lost))).await;
    f.inject(200, FakeValue::Num(-42.0));
    event_where(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Connected))).await;
    assert_eq!(d.value("b110/o200"), Some(Value::Number(-42.0)));
    // It works again, including subscriptions.
    d.set("b110/o200", Value::Number(-5.0)).await.unwrap();
    assert_eq!(f.value(200), Some(FakeValue::Num(-5.0)));
}

#[tokio::test]
async fn objects_can_be_named_in_the_config_for_devices_that_cannot_list_them() {
    let fake = FakeAes70::start(objects(), vec![]).await.unwrap();
    let mut d = Aes70Driver::new(Aes70Options {
        discover: false,
        objects: vec![ObjectSpec {
            ono: 200,
            class: Kind::Gain,
            name: Some("Lead vocal".into()),
        }],
        ..Default::default()
    });
    let (tx, _rx) = mpsc::unbounded_channel();
    d.connect(
        &DeviceConfig {
            device_id: "d".into(),
            address: fake.addr(),
            max_messages_per_second: None,
        },
        tx,
    )
    .await
    .unwrap();
    let t = d.tree();
    assert_eq!(t.params().len(), 1);
    assert_eq!(t.param("b100/o200").unwrap().name, "Lead vocal");
    assert_eq!(d.value("b100/o200"), Some(Value::Number(-10.0)));
}

#[tokio::test]
async fn a_device_that_is_not_there_gives_a_spoken_error() {
    let mut d = Aes70Driver::default();
    let (tx, _rx) = mpsc::unbounded_channel();
    let e = d
        .connect(
            &DeviceConfig {
                device_id: "d".into(),
                address: "127.0.0.1:1".parse().unwrap(),
                max_messages_per_second: None,
            },
            tx,
        )
        .await
        .unwrap_err();
    assert!(!e.to_string().is_empty());
}

#[test]
fn class_ids_match_by_prefix() {
    assert_eq!(Kind::from_class(&[1, 1, 1, 5]), Some(Kind::Gain));
    // A manufacturer subclass of gain is still a gain.
    assert_eq!(Kind::from_class(&[1, 1, 1, 5, 0xFFFF, 7]), Some(Kind::Gain));
    assert_eq!(Kind::from_class(&[1, 1, 2, 2, 1]), Some(Kind::LevelSensor));
    assert_eq!(Kind::from_class(&[1, 1, 3]), None);
}

#[tokio::test]
async fn a_device_that_goes_silent_is_reported_lost() {
    let (f, _d, mut rx) = start().await;
    f.go_silent(true);
    event_where(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Lost))).await;
}

#[tokio::test]
async fn disconnect_closes_the_socket() {
    let (f, mut d, _rx) = start().await;
    assert_eq!(f.open_connections(), 1);
    d.disconnect().await.unwrap();
    for _ in 0..50 {
        if f.open_connections() == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the device still sees a connection");
}
