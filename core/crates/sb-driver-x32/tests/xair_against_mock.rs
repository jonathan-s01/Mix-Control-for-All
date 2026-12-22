// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! X Air driver tests against the fake X Air. Mock-tested only: no real mixer has been tried.

use std::time::Duration;

use rosc::OscType;
use sb_driver_api::{DeviceConfig, Driver, DriverEvent, Health, MeterRequest, RefreshScope, Source};
use sb_driver_mock::{MockXAir, MockXAirOptions};
use sb_driver_x32::{X32Driver, X32Options, XAirModel, fader_law};
use sb_model::{ParamKind, Value};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::{Instant, sleep, timeout};

fn fast() -> X32Options {
    X32Options {
        xremote_interval: Duration::from_millis(200),
        heartbeat: Duration::from_millis(100),
        lost_after: Duration::from_millis(400),
        backoff: vec![Duration::from_millis(100), Duration::from_millis(200)],
        connect_timeout: Duration::from_millis(300),
        max_messages_per_second: 5000,
        meter_renew: Duration::from_millis(300),
    }
}

async fn setup(o: MockXAirOptions) -> (MockXAir, X32Driver, UnboundedReceiver<DriverEvent>) {
    let mock = MockXAir::start(o).await.unwrap();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut d = X32Driver::xair(fast(), XAirModel::Xr18);
    let cfg = DeviceConfig {
        device_id: "xr18".into(),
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
async fn connects_with_xinfo_and_loads_everything() {
    let (_mock, d, _rx) = setup(MockXAirOptions {
        demo_names: true,
        ..Default::default()
    })
    .await;
    assert_eq!(d.kind(), "xair");
    assert_eq!(d.info().unwrap().model, "XR18");
    assert_eq!(d.info().unwrap().firmware, "1.17");
    d.refresh(RefreshScope::All).await.unwrap();
    let readable = d
        .tree()
        .params()
        .iter()
        .filter(|p| p.kind != ParamKind::Trigger)
        .count();
    assert!(d.wait_idle(Duration::from_millis(150), Duration::from_secs(5)).await);
    assert_eq!(d.loaded_count(), readable, "every parameter loaded");
    assert_eq!(d.value("ch/01/fader"), Some(Value::Number(0.0)));
    assert_eq!(d.value("main/st/fader"), Some(Value::Number(0.0)));
    assert_eq!(d.tree().param("ch/01/fader").unwrap().name, "Vocal 1 fader");
    assert_eq!(d.tree().param("main/st/fader").unwrap().name, "Main fader");
}

#[tokio::test]
async fn sets_reach_the_mixer_at_x_air_addresses() {
    let (mock, d, mut rx) = setup(MockXAirOptions::default()).await;
    d.set("bus/02/fader", Value::Number(-6.0)).await.unwrap();
    let e = wait_for(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, .. } if path == "bus/02/fader"),
    )
    .await;
    assert!(matches!(
        e,
        DriverEvent::ValueChanged {
            source: Source::Local,
            ..
        }
    ));
    until(|| mock.get("/bus/2/mix/fader") == Some(vec![OscType::Float(fader_law::db_to_wire(-6.0))])).await;

    d.set("main/st/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.get("/lr/mix/on") == Some(vec![OscType::Int(0)])).await;

    d.set("ch/05/send/03/level", Value::Number(-10.0)).await.unwrap();
    until(|| mock.get("/ch/05/mix/03/level") == Some(vec![OscType::Float(fader_law::db_to_wire(-10.0))])).await;

    d.set("ch/05/send/07/on", Value::Bool(false)).await.unwrap();
    until(|| mock.get("/ch/05/mix/07/on") == Some(vec![OscType::Int(0)])).await;

    d.set("fxrtn/02/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.get("/rtn/2/mix/on") == Some(vec![OscType::Int(0)])).await;

    d.set("dca/3/fader", Value::Number(0.0)).await.unwrap();
    until(|| mock.get("/dca/3/fader") == Some(vec![OscType::Float(fader_law::db_to_wire(0.0))])).await;

    d.set("ch/03/gain", Value::Number(24.0)).await.unwrap();
    until(|| mock.get("/headamp/03/gain") == Some(vec![OscType::Float(0.5)])).await;
    d.set("ch/03/phantom", Value::Bool(true)).await.unwrap();
    until(|| mock.get("/headamp/03/phantom") == Some(vec![OscType::Int(1)])).await;

    d.set("ch/03/name", Value::Text("Lead".into())).await.unwrap();
    wait_for(&mut rx, |e| matches!(e, DriverEvent::TreeChanged)).await;
    assert_eq!(d.tree().param("ch/03/mute").unwrap().name, "Lead mute");
    until(|| mock.get("/ch/03/config/name") == Some(vec![OscType::String("Lead".into())])).await;
}

#[tokio::test]
async fn remote_changes_arrive_and_snapshots_recall() {
    let (mock, d, mut rx) = setup(MockXAirOptions::default()).await;
    until(|| mock.subscriber_count() == 1).await;
    mock.surface_set("/ch/02/mix/on", vec![OscType::Int(0)]).await;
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

    d.trigger("scene/005/recall").await.unwrap();
    until(|| mock.recalled_scenes() == vec![5]).await;
}

#[tokio::test]
async fn smaller_models_have_fewer_strips() {
    let tree = X32Driver::xair(fast(), XAirModel::Xr12).tree();
    assert!(tree.param("ch/12/fader").is_some());
    assert!(tree.param("ch/13/fader").is_none());
    assert!(tree.param("bus/02/fader").is_some());
    assert!(tree.param("bus/03/fader").is_none());
}

#[tokio::test]
async fn meters_are_not_offered_yet_and_loss_is_detected() {
    let (mock, d, mut rx) = setup(MockXAirOptions::default()).await;
    assert!(!d.capabilities().meters);
    assert!(d.meters(MeterRequest::Start(vec![])).await.is_err());
    mock.set_online(false);
    wait_for(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Lost))).await;
    mock.set_online(true);
    wait_for(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Connected))).await;
}
