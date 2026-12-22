// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! SQ driver tests against the fake SQ. Mock-tested only: no real console has been tried.

use std::time::Duration;

use sb_driver_allenheath::{SqDriver, SqOptions};
use sb_driver_api::{DeviceConfig, Driver, DriverEvent, Health, MeterRequest, RefreshScope, Source};
use sb_driver_mock::{MockSq, MockSqOptions};
use sb_model::{ParamKind, Value};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::{Instant, sleep, timeout};

fn fast() -> SqOptions {
    SqOptions {
        midi_channel: 1,
        heartbeat: Duration::from_millis(100),
        lost_after: Duration::from_millis(1500),
        backoff: vec![Duration::from_millis(100), Duration::from_millis(200)],
        connect_timeout: Duration::from_millis(500),
        max_messages_per_second: 20000,
    }
}

async fn setup() -> (MockSq, SqDriver, UnboundedReceiver<DriverEvent>) {
    let mock = MockSq::start(MockSqOptions::default()).await.unwrap();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut d = SqDriver::new(fast());
    let cfg = DeviceConfig {
        device_id: "sq".into(),
        address: mock.addr(),
        max_messages_per_second: None,
    };
    d.connect(&cfg, tx).await.unwrap();
    (mock, d, rx)
}

async fn wait_for(rx: &mut UnboundedReceiver<DriverEvent>, mut f: impl FnMut(&DriverEvent) -> bool) -> DriverEvent {
    let deadline = Instant::now() + Duration::from_secs(3);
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
    let deadline = Instant::now() + Duration::from_secs(4);
    while !f() {
        assert!(Instant::now() < deadline, "condition not reached in time");
        sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn connects_and_loads_everything() {
    let (_mock, d, _rx) = setup().await;
    assert_eq!(d.kind(), "sq");
    d.refresh(RefreshScope::All).await.unwrap();
    let readable = d
        .tree()
        .params()
        .iter()
        .filter(|p| p.kind != ParamKind::Trigger)
        .count();
    assert!(d.wait_idle(Duration::from_millis(300), Duration::from_secs(15)).await);
    until(|| d.loaded_count() == readable).await;
    assert_eq!(d.value("ch/01/fader"), Some(Value::Number(0.0)));
    assert_eq!(d.value("ch/01/mute"), Some(Value::Bool(false)));
    assert_eq!(d.value("ch/01/pan"), Some(Value::Number(0.0)));
    assert_eq!(d.value("main/lr/fader"), Some(Value::Number(0.0)));
    assert_eq!(d.value("ch/01/send/01/level"), Some(Value::Number(-90.0)));
    assert_eq!(d.value("dca/01/mute"), Some(Value::Bool(false)));
}

#[tokio::test]
async fn connect_fails_cleanly_when_nothing_listens() {
    let mock = MockSq::start(MockSqOptions::default()).await.unwrap();
    let addr = mock.addr();
    drop(mock);
    sleep(Duration::from_millis(50)).await;
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut d = SqDriver::new(fast());
    let cfg = DeviceConfig {
        device_id: "sq".into(),
        address: addr,
        max_messages_per_second: None,
    };
    let err = d.connect(&cfg, tx).await.unwrap_err();
    assert!(err.to_string().contains("did not answer"));
}

#[tokio::test]
async fn sets_reach_the_console_in_its_own_numbers() {
    let (mock, d, mut rx) = setup().await;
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
    until(|| mock.get(0x40, 0x02) == (0x71 << 7) | 0x14).await;

    d.set("ch/03/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.get(0x00, 0x02) == 1).await;
    d.set("ch/03/pan", Value::Number(100.0)).await.unwrap();
    until(|| mock.get(0x50, 0x02) == 16383).await;
    d.set("main/lr/fader", Value::Number(-90.0)).await.unwrap();
    until(|| mock.get(0x4F, 0x00) == 0).await;
    d.set("ch/40/send/05/level", Value::Number(0.0)).await.unwrap();
    until(|| mock.get(0x44, 0x1C) == (0x76 << 7) | 0x5C).await;
    d.set("dca/02/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.get(0x02, 0x01) == 1).await;
    d.set("mutegroup/4/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.get(0x04, 0x03) == 1).await;
    d.set("aux/12/fader", Value::Number(5.0)).await.unwrap();
    until(|| mock.get(0x4F, 0x0C) == (0x7B << 7) | 0x2E).await;

    assert!(d.set("ch/03/mute", Value::Number(1.0)).await.is_err());
    assert!(d.set("ch/49/fader", Value::Number(0.0)).await.is_err());
    assert!(d.set("scene/001/recall", Value::Trigger).await.is_err());
}

#[tokio::test]
async fn changes_on_the_console_arrive() {
    let (mock, d, mut rx) = setup().await;
    until(|| mock.client_count() == 1).await;
    mock.surface_set(0x00, 0x44, 1);
    wait_for(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, value: Value::Bool(true), source: Source::Device } if path == "main/lr/mute"),
    )
    .await;
    mock.surface_set(0x40, 0x05, (0x64 << 7) | 0x16);
    let e = wait_for(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, .. } if path == "ch/06/fader"),
    )
    .await;
    let DriverEvent::ValueChanged { value, .. } = e else {
        unreachable!()
    };
    assert_eq!(value, Value::Number(-20.0));
    assert_eq!(d.value("ch/06/fader"), Some(Value::Number(-20.0)));
}

#[tokio::test]
async fn scenes_recall_by_bank_and_program() {
    let (mock, d, _rx) = setup().await;
    d.trigger("scene/156/recall").await.unwrap();
    d.trigger("scene/007/recall").await.unwrap();
    until(|| mock.recalled_scenes() == [156, 7]).await;
    assert!(d.trigger("ch/01/fader").await.is_err());
}

#[tokio::test]
async fn unplug_is_noticed_and_recovered_and_meters_are_not_offered() {
    let (mock, d, mut rx) = setup().await;
    assert!(!d.capabilities().meters);
    assert!(d.meters(MeterRequest::Start(vec![])).await.is_err());
    mock.set_online(false);
    wait_for(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Lost))).await;
    mock.set_online(true);
    wait_for(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Connected))).await;
    until(|| mock.client_count() == 1).await;
    // After reconnecting the driver reads everything again.
    mock.surface_set(0x00, 0x00, 1);
    wait_for(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, value: Value::Bool(true), .. } if path == "ch/01/mute"),
    )
    .await;
}
