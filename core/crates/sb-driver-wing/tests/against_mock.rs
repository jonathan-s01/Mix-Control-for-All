// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! WING driver tests against the fake WING. Mock-tested only: no real console has been tried.

use std::time::Duration;

use rosc::OscType;
use sb_driver_api::{DeviceConfig, Driver, DriverEvent, Health, MeterRequest, RefreshScope, Source};
use sb_driver_mock::{MockWing, MockWingOptions, WingValue};
use sb_driver_wing::{WingDriver, WingOptions};
use sb_model::{ParamKind, Value};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::{Instant, sleep, timeout};

fn fast() -> WingOptions {
    WingOptions {
        subscribe_interval: Duration::from_millis(200),
        heartbeat: Duration::from_millis(100),
        lost_after: Duration::from_millis(400),
        backoff: vec![Duration::from_millis(100), Duration::from_millis(200)],
        connect_timeout: Duration::from_millis(300),
        max_messages_per_second: 5000,
    }
}

async fn setup(o: MockWingOptions) -> (MockWing, WingDriver, UnboundedReceiver<DriverEvent>) {
    let mock = MockWing::start(o).await.unwrap();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut d = WingDriver::new(fast());
    let cfg = DeviceConfig {
        device_id: "wing".into(),
        address: mock.addr(),
        max_messages_per_second: None,
    };
    d.connect(&cfg, tx).await.unwrap();
    (mock, d, rx)
}

async fn wait_for(rx: &mut UnboundedReceiver<DriverEvent>, mut f: impl FnMut(&DriverEvent) -> bool) -> DriverEvent {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let e = timeout(left, rx.recv())
            .await
            .expect("timed out waiting for event")
            .expect("channel open");
        if f(&e) {
            return e;
        }
    }
}

async fn until(mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while !f() {
        assert!(Instant::now() < deadline, "condition not reached in time");
        sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn connects_reads_info_and_loads_everything() {
    let (_mock, d, _rx) = setup(MockWingOptions {
        demo_names: true,
        ..Default::default()
    })
    .await;
    assert_eq!(d.kind(), "wing");
    let info = d.info().unwrap();
    assert_eq!(info.firmware, "3.0.5");
    assert_eq!(info.model, "ngc-full");
    d.refresh(RefreshScope::All).await.unwrap();
    let readable = d
        .tree()
        .params()
        .iter()
        .filter(|p| p.kind != ParamKind::Trigger)
        .count();
    assert!(d.wait_idle(Duration::from_millis(200), Duration::from_secs(10)).await);
    assert_eq!(d.loaded_count(), readable, "every parameter loaded");
    assert_eq!(d.value("ch/01/fader"), Some(Value::Number(0.0)));
    assert_eq!(d.value("ch/01/mute"), Some(Value::Bool(false)));
    assert_eq!(d.value("ch/01/send/01/level"), Some(Value::Number(-90.0)));
    assert_eq!(d.tree().param("ch/01/fader").unwrap().name, "Vocal 1 fader");
}

#[tokio::test]
async fn connect_fails_cleanly_when_nothing_answers() {
    let mock = MockWing::start(MockWingOptions::default()).await.unwrap();
    mock.set_online(false);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut d = WingDriver::new(fast());
    let cfg = DeviceConfig {
        device_id: "wing".into(),
        address: mock.addr(),
        max_messages_per_second: None,
    };
    let err = d.connect(&cfg, tx).await.unwrap_err();
    assert!(err.to_string().contains("did not answer"));
}

#[tokio::test]
async fn sets_use_real_units_and_reach_the_console() {
    let (mock, d, mut rx) = setup(MockWingOptions::default()).await;
    d.set("ch/03/fader", Value::Number(-6.0)).await.unwrap();
    let e = wait_for(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, .. } if path == "ch/03/fader"),
    )
    .await;
    assert!(matches!(
        e,
        DriverEvent::ValueChanged {
            source: Source::Local,
            ..
        }
    ));
    until(|| mock.get("/ch/3/fdr") == Some(WingValue::F(-6.0))).await;

    d.set("ch/03/fader", Value::Number(-90.0)).await.unwrap();
    until(|| mock.get("/ch/3/fdr") == Some(WingValue::F(-144.0))).await;

    d.set("ch/03/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.get("/ch/3/mute") == Some(WingValue::I(1))).await;

    d.set("bus/09/pan", Value::Number(-40.0)).await.unwrap();
    until(|| mock.get("/bus/9/pan") == Some(WingValue::F(-40.0))).await;

    d.set("ch/02/send/05/level", Value::Number(-12.5)).await.unwrap();
    until(|| mock.get("/ch/2/send/5/lvl") == Some(WingValue::F(-12.5))).await;
    d.set("ch/02/send/05/on", Value::Bool(true)).await.unwrap();
    until(|| mock.get("/ch/2/send/5/on") == Some(WingValue::I(1))).await;

    d.set("dca/16/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.get("/dca/16/mute") == Some(WingValue::I(1))).await;
    d.set("mutegroup/8/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.get("/mgrp/8/mute") == Some(WingValue::I(1))).await;

    d.set("main/01/color", Value::Enum("c7".into())).await.unwrap();
    until(|| mock.get("/main/1/col") == Some(WingValue::I(7))).await;

    d.set("ch/03/name", Value::Text("Lead".into())).await.unwrap();
    wait_for(&mut rx, |e| matches!(e, DriverEvent::TreeChanged)).await;
    assert_eq!(d.tree().param("ch/03/mute").unwrap().name, "Lead mute");
    until(|| mock.get("/ch/3/name") == Some(WingValue::S("Lead".into()))).await;

    assert!(d.set("ch/03/mute", Value::Number(1.0)).await.is_err());
    assert!(d.set("ch/41/fader", Value::Number(0.0)).await.is_err());
    assert!(d.set("scene/next/step", Value::Trigger).await.is_err());
}

#[tokio::test]
async fn remote_changes_arrive_and_subscription_stays_alive() {
    let (mock, _d, mut rx) = setup(MockWingOptions {
        subscribe_ttl: Duration::from_millis(500),
        ..Default::default()
    })
    .await;
    until(|| mock.subscriber_count() == 1).await;
    // Far longer than the subscription lasts: the driver must renew it.
    sleep(Duration::from_millis(1200)).await;
    assert_eq!(mock.subscriber_count(), 1);
    mock.surface_set("/ch/2/mute", WingValue::I(1)).await;
    let e = wait_for(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, .. } if path == "ch/02/mute"),
    )
    .await;
    let DriverEvent::ValueChanged { value, source, .. } = e else {
        unreachable!()
    };
    assert_eq!(value, Value::Bool(true));
    assert_eq!(source, Source::Device);
    mock.surface_set("/main/1/fdr", WingValue::F(-144.0)).await;
    wait_for(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, value: Value::Number(v), .. } if path == "main/01/fader" && *v <= -90.0),
    )
    .await;
}

#[tokio::test]
async fn scene_steps_send_the_index_then_the_action() {
    let (mock, d, _rx) = setup(MockWingOptions::default()).await;
    d.trigger("scene/next/step").await.unwrap();
    d.trigger("scene/previous/step").await.unwrap();
    until(|| mock.scene_actions() == ["GONEXT", "GOPREV"]).await;
    let got = mock.received();
    let idx = got
        .iter()
        .position(|m| m.addr == "/$ctl/lib/$actionidx" && m.args == vec![OscType::Int(0)])
        .expect("index set");
    let act = got
        .iter()
        .position(|m| m.addr == "/$ctl/lib/$action")
        .expect("action sent");
    assert!(idx < act);
    assert!(d.trigger("ch/01/fader").await.is_err());
}

#[tokio::test]
async fn unplug_is_noticed_and_recovered_and_meters_are_not_offered() {
    let (mock, d, mut rx) = setup(MockWingOptions::default()).await;
    assert!(!d.capabilities().meters);
    assert!(d.meters(MeterRequest::Start(vec![])).await.is_err());
    mock.set_online(false);
    wait_for(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Lost))).await;
    mock.set_online(true);
    wait_for(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Connected))).await;
    until(|| mock.subscriber_count() == 1).await;
}
